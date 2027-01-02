//! Capture-session metadata only. No stream is opened and no audio is inspected.
//! COM objects live in a dedicated MTA while microphone Smart mode is enabled.
use super::{Host, Relay, Update, Widget};
use std::{
    marker::PhantomData,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::PROPERTYKEY,
    Media::Audio::{
        AudioSessionDisconnectReason, AudioSessionState, AudioSessionStateActive,
        AudioSessionStateExpired, DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole,
        IAudioSessionControl, IAudioSessionEvents, IAudioSessionEvents_Impl, IAudioSessionManager2,
        IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDeviceEnumerator,
        IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, eCapture,
    },
    System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    },
};
use windows_core::{GUID, PCWSTR};
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

pub(super) const T_MIC_RECENT: usize = 48;
const GRACE: Duration = Duration::from_secs(5 * 60);
// Recheck only when a read/notification registration failed; healthy idle sleeps.
const RETRY: Duration = Duration::from_secs(15);
const TOPOLOGY: u8 = 1;
const STATE: u8 = 2;
const ACTIVE_SEEN: u8 = 4;

/// The UI receives only an aggregate, a monotonic timestamp and an observer epoch.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Event {
    epoch: u64,
    active: bool,
    last_active: Option<Instant>,
}

#[derive(Default)]
pub(super) struct Control {
    epoch: u64,
    observer: Option<Observer>,
    recent: Recent,
    shown: bool,
}

impl Control {
    fn stop(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.observer = None;
        self.recent = Recent::default();
    }

    fn accept(&mut self, event: Event) -> bool {
        if self.observer.is_none() || event.epoch != self.epoch {
            return false;
        }
        self.recent.apply(event);
        true
    }
}

#[derive(Default)]
struct Recent {
    active: bool,
    last_active: Option<Instant>,
}
impl Recent {
    fn visible(&self, now: Instant) -> bool {
        self.active
            || self
                .last_active
                .is_some_and(|at| now.saturating_duration_since(at) < GRACE)
    }

    fn remaining(&self, now: Instant) -> Option<Duration> {
        if self.active {
            return None;
        }
        self.last_active
            .map(|at| GRACE.saturating_sub(now.saturating_duration_since(at)))
            .filter(|left| !left.is_zero())
    }

    fn apply(&mut self, event: Event) {
        self.active = event.active;
        // A late/stale snapshot cannot move the monotonic grace deadline back.
        self.last_active = self.last_active.max(event.last_active);
    }
}

impl Host {
    /// Call when settings/profile state changes. Returns whether packing changed.
    pub(super) fn sync_mic_activity(&mut self) -> bool {
        let enabled = self.ui.cfg.smart(Widget::Microphone)
            && (!self.mode.isolated() || self.mode.sample_meters());
        if enabled != self.mic_activity.observer.is_some() {
            self.mic_activity.stop();
            if enabled {
                self.mic_activity.observer =
                    Observer::start(self.tx.clone(), self.mic_activity.epoch);
            }
        }
        self.arm_mic_recent(Instant::now())
    }

    pub(super) fn mic_activity_event(&mut self, event: Event) -> bool {
        if !self.mic_activity.accept(event) {
            return false;
        }
        self.arm_mic_recent(Instant::now())
    }

    pub(super) fn mic_recent(&self) -> bool {
        self.mic_activity.recent.visible(Instant::now())
    }

    /// WM_TIMER(T_MIC_RECENT): Win32 timers repeat, so disarm before handling.
    pub(super) fn tick_mic_recent(&mut self) -> bool {
        self.arm_mic_recent(Instant::now())
    }

    fn arm_mic_recent(&mut self, now: Instant) -> bool {
        // The control window remains valid for the lifetime of Host.
        unsafe { KillTimer(self.control.raw, T_MIC_RECENT) };
        if let Some(left) = self.mic_activity.recent.remaining(now) {
            // Round up: sub-millisecond truncation must not expire grace early.
            let ms = left
                .as_millis()
                .saturating_add(1)
                .clamp(1, u32::MAX as u128) as u32;
            if unsafe { SetTimer(self.control.raw, T_MIC_RECENT, ms, None) } == 0 {
                // No reliable expiry wake is available; hide stale grace now.
                self.mic_activity.recent.last_active = None;
            }
        }
        let visible = self.mic_activity.recent.visible(now);
        let changed = self.mic_activity.shown != visible;
        self.mic_activity.shown = visible;
        changed
    }
}

struct Observer {
    tx: Sender<Request>,
}
impl Observer {
    fn start(out: Relay, epoch: u64) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let wake = Wake {
            tx: tx.clone(),
            flags: Arc::new(AtomicU8::new(0)),
        };
        thread::Builder::new()
            .name("mic-metadata".into())
            .spawn(move || observe(out, epoch, rx, wake))
            .ok()?;
        Some(Self { tx })
    }
}
impl Drop for Observer {
    fn drop(&mut self) {
        // Never join a COM/RPC thread from the UI; Stop wakes its blocking receive.
        let _ = self.tx.send(Request::Stop);
    }
}

// Core Audio invokes session callbacks in the MTA. Both ends are in that same
// process-wide MTA; this wrapper is never exposed to the UI or an STA.
struct MtaSession(IAudioSessionControl);
// SAFETY: created only by OnSessionCreated on the audio MTA and consumed/dropped
// within that same MTA. The COM reference is cloned before callback return.
unsafe impl Send for MtaSession {}

enum Request {
    Wake,
    Created(u64, MtaSession),
    Stop,
}
#[derive(Clone)]
struct Wake {
    tx: Sender<Request>,
    flags: Arc<AtomicU8>,
}
impl Wake {
    fn signal(&self, flags: u8) {
        if self.flags.fetch_or(flags, Ordering::AcqRel) == 0 {
            let _ = self.tx.send(Request::Wake);
        }
    }
}

struct Apartment(PhantomData<Rc<()>>);
impl Apartment {
    fn open() -> windows_core::Result<Self> {
        // A fresh worker thread; successful S_FALSE also requires CoUninitialize.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self(PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Session {
    control: IAudioSessionControl,
    sink: IAudioSessionEvents,
    registered: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        if self.registered {
            // Owner thread only, outside callbacks, before releasing the sink.
            let _ = unsafe { self.control.UnregisterAudioSessionNotification(&self.sink) };
        }
    }
}
struct Endpoint {
    manager: IAudioSessionManager2,
    created: IAudioSessionNotification,
    registered: bool,
}
impl Drop for Endpoint {
    fn drop(&mut self) {
        if self.registered {
            let _ = unsafe { self.manager.UnregisterSessionNotification(&self.created) };
        }
    }
}
struct Audio {
    devices: IMMDeviceEnumerator,
    device_sink: IMMNotificationClient,
    device_registered: bool,
    endpoints: Vec<Endpoint>,
    sessions: Vec<Session>,
    generation: u64,
    degraded: bool,
    wake: Wake,
}
impl Audio {
    fn open(wake: Wake) -> windows_core::Result<Self> {
        let devices: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        let device_sink: IMMNotificationClient = DeviceSink { wake: wake.clone() }.into();
        let device_registered =
            unsafe { devices.RegisterEndpointNotificationCallback(&device_sink) }.is_ok();
        let mut audio = Self {
            devices,
            device_sink,
            device_registered,
            endpoints: Vec::new(),
            sessions: Vec::new(),
            generation: 0,
            degraded: !device_registered,
            wake,
        };
        audio.rebind();
        Ok(audio)
    }

    fn add_session(&mut self, control: IAudioSessionControl) {
        if self
            .sessions
            .iter()
            .any(|session| session.control == control)
        {
            return;
        }
        let sink: IAudioSessionEvents = SessionSink {
            wake: self.wake.clone(),
        }
        .into();
        let registered = unsafe { control.RegisterAudioSessionNotification(&sink) }.is_ok();
        self.degraded |= !registered;
        self.sessions.push(Session {
            control,
            sink,
            registered,
        });
    }

    fn rebind(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.endpoints.clear();
        self.sessions.clear();
        self.degraded = !self.device_registered;
        // All active capture endpoints, including non-default communication mics.
        let Ok(devices) = (unsafe {
            self.devices
                .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
        }) else {
            self.degraded = true;
            return;
        };
        let Ok(count) = (unsafe { devices.GetCount() }) else {
            self.degraded = true;
            return;
        };
        for index in 0..count {
            let endpoint = unsafe { devices.Item(index) }.and_then(|device| unsafe {
                device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
            });
            let Ok(manager) = endpoint else {
                self.degraded = true;
                continue;
            };
            let created: IAudioSessionNotification = CreatedSink {
                tx: self.wake.tx.clone(),
                generation: self.generation,
            }
            .into();
            let registered = unsafe { manager.RegisterSessionNotification(&created) }.is_ok();
            self.degraded |= !registered;
            let enumeration = unsafe { manager.GetSessionEnumerator() };
            // Register before GetCount: this call enables session-created callbacks.
            if let Ok(enumeration) = enumeration {
                match unsafe { enumeration.GetCount() } {
                    Ok(count) => {
                        for index in 0..count {
                            match unsafe { enumeration.GetSession(index) } {
                                Ok(control) => self.add_session(control),
                                Err(_) => self.degraded = true,
                            }
                        }
                    }
                    Err(_) => self.degraded = true,
                }
            } else {
                self.degraded = true;
            }
            self.endpoints.push(Endpoint {
                manager,
                created,
                registered,
            });
        }
    }

    fn active(&mut self) -> bool {
        let mut active = false;
        let mut failed = false;
        self.sessions
            .retain(|session| match unsafe { session.control.GetState() } {
                Ok(state) => {
                    active |= state == AudioSessionStateActive;
                    state != AudioSessionStateExpired
                }
                Err(_) => {
                    failed = true;
                    false
                }
            });
        self.degraded |= failed;
        active
    }
}
impl Drop for Audio {
    fn drop(&mut self) {
        // Unregister every callback before releasing objects or COM apartment.
        self.endpoints.clear();
        self.sessions.clear();
        if self.device_registered {
            let _ = unsafe {
                self.devices
                    .UnregisterEndpointNotificationCallback(&self.device_sink)
            };
        }
    }
}

fn observe(out: Relay, epoch: u64, rx: Receiver<Request>, wake: Wake) {
    let Ok(_apartment) = Apartment::open() else {
        return;
    };
    let mut audio = Audio::open(wake.clone()).ok();
    let mut last = Event {
        epoch,
        active: false,
        last_active: None,
    };
    loop {
        let flags = wake.flags.swap(0, Ordering::AcqRel);
        if flags & TOPOLOGY != 0
            && let Some(audio) = &mut audio
        {
            audio.rebind();
        }
        let now = Instant::now();
        let active = audio.as_mut().is_some_and(Audio::active);
        let mut next = Event {
            epoch,
            active,
            last_active: last.last_active,
        };
        if active != last.active || (!active && flags & ACTIVE_SEEN != 0) {
            next.last_active = Some(now);
        }
        if (next.active != last.active || next.last_active != last.last_active)
            && !out.post(Update::MicActivity(next))
        {
            break;
        }
        last = next;
        let degraded = audio.as_ref().is_none_or(|audio| audio.degraded);
        let request = if degraded {
            match rx.recv_timeout(RETRY) {
                Ok(request) => request,
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(audio) = &mut audio {
                        audio.rebind();
                    } else {
                        audio = Audio::open(wake.clone()).ok();
                    }
                    continue;
                }
            }
        } else {
            let Ok(request) = rx.recv() else { break };
            request
        };
        match request {
            Request::Stop => break,
            Request::Wake => {}
            Request::Created(generation, session) => {
                if let Some(audio) = &mut audio
                    && generation == audio.generation
                {
                    audio.add_session(session.0);
                }
            }
        }
    }
    // Drop queued MTA references while this apartment is still initialized.
    drop(audio);
    while rx.try_recv().is_ok() {}
    drop(rx);
}

#[windows::core::implement(IMMNotificationClient)]
struct DeviceSink {
    wake: Wake,
}
impl IMMNotificationClient_Impl for DeviceSink_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows_core::Result<()> {
        self.wake.signal(TOPOLOGY);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows_core::Result<()> {
        self.wake.signal(TOPOLOGY);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows_core::Result<()> {
        self.wake.signal(TOPOLOGY);
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        _: ERole,
        _: &PCWSTR,
    ) -> windows_core::Result<()> {
        if flow == eCapture {
            self.wake.signal(TOPOLOGY);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> windows_core::Result<()> {
        Ok(())
    }
}

#[windows::core::implement(IAudioSessionNotification)]
struct CreatedSink {
    tx: Sender<Request>,
    generation: u64,
}
impl IAudioSessionNotification_Impl for CreatedSink_Impl {
    fn OnSessionCreated(
        &self,
        session: windows_core::Ref<'_, IAudioSessionControl>,
    ) -> windows_core::Result<()> {
        if let Some(session) = session.cloned() {
            // AddRef is required to retain the supplied session after this call.
            let _ = self
                .tx
                .send(Request::Created(self.generation, MtaSession(session)));
        }
        Ok(())
    }
}

#[windows::core::implement(IAudioSessionEvents)]
struct SessionSink {
    wake: Wake,
}
impl IAudioSessionEvents_Impl for SessionSink_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> windows_core::Result<()> {
        Ok(())
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> windows_core::Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(
        &self,
        _: f32,
        _: windows_core::BOOL,
        _: *const GUID,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn OnChannelVolumeChanged(
        &self,
        _: u32,
        _: *const f32,
        _: u32,
        _: *const GUID,
    ) -> windows_core::Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> windows_core::Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, state: AudioSessionState) -> windows_core::Result<()> {
        self.wake.signal(
            STATE
                | if state == AudioSessionStateActive {
                    ACTIVE_SEEN
                } else {
                    0
                },
        );
        Ok(())
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> windows_core::Result<()> {
        self.wake.signal(TOPOLOGY);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Subscribe once to the real Core Audio metadata interfaces. No stream, device name or activity log."]
    fn probe_capture_metadata_only() {
        let _apartment = Apartment::open().unwrap();
        let (tx, _rx) = mpsc::channel();
        let wake = Wake {
            tx,
            flags: Arc::new(AtomicU8::new(0)),
        };
        let now = Instant::now();
        let mut audio = Audio::open(wake).unwrap();
        std::hint::black_box(audio.active());
        eprintln!(
            "capture metadata registered={} ready={} init_us={}",
            audio.device_registered,
            !audio.degraded,
            now.elapsed().as_micros()
        );
        assert!(audio.device_registered);
    }

    fn event(active: bool, at: Option<Instant>) -> Event {
        Event {
            epoch: 1,
            active,
            last_active: at,
        }
    }

    #[test]
    fn unknown_and_never_used_do_not_show() {
        assert!(!Recent::default().visible(Instant::now()));
    }

    #[test]
    fn grace_expires_at_exactly_five_minutes() {
        let at = Instant::now();
        let mut recent = Recent::default();
        recent.apply(event(false, Some(at)));
        assert!(recent.visible(at + GRACE - Duration::from_nanos(1)));
        assert_eq!(recent.remaining(at), Some(GRACE));
        assert!(!recent.visible(at + GRACE));
        assert_eq!(recent.remaining(at + GRACE), None);
    }

    #[test]
    fn active_sessions_have_no_expiry_timer() {
        let at = Instant::now();
        let mut recent = Recent::default();
        recent.apply(event(true, Some(at)));
        assert!(recent.visible(at + GRACE * 2));
        assert_eq!(recent.remaining(at), None);
        let stopped = at + GRACE * 2;
        recent.apply(event(false, Some(stopped)));
        assert!(recent.visible(stopped + GRACE - Duration::from_nanos(1)));
        assert!(!recent.visible(stopped + GRACE));
    }

    #[test]
    fn short_activity_pulses_survive_coalesced_inactive_readback() {
        let at = Instant::now();
        let mut recent = Recent::default();
        recent.apply(event(false, Some(at)));
        assert!(recent.visible(at));
        recent.apply(event(false, None));
        assert!(recent.visible(at + Duration::from_secs(299)));
    }

    #[test]
    fn older_timestamps_cannot_shorten_grace() {
        let at = Instant::now();
        let mut recent = Recent::default();
        recent.apply(event(false, Some(at + Duration::from_secs(10))));
        recent.apply(event(false, Some(at)));
        assert!(recent.visible(at + GRACE));
    }

    #[test]
    fn stopped_or_replaced_observer_events_cannot_resurrect_visibility() {
        let at = Instant::now();
        let (tx, rx) = mpsc::channel();
        let mut control = Control {
            epoch: 2,
            observer: Some(Observer { tx }),
            ..Control::default()
        };
        assert!(!control.accept(event(true, Some(at))));
        assert!(!control.recent.visible(at));
        assert!(control.accept(Event {
            epoch: 2,
            active: true,
            last_active: Some(at)
        }));
        assert!(control.recent.visible(at));
        control.stop();
        assert!(matches!(rx.try_recv(), Ok(Request::Stop)));
        assert!(!control.recent.visible(at));
        assert!(!control.accept(Event {
            epoch: 2,
            active: true,
            last_active: Some(at)
        }));
    }

    #[test]
    fn wake_bursts_coalesce_and_preserve_activity_bit() {
        let (tx, rx) = mpsc::channel();
        let wake = Wake {
            tx,
            flags: Arc::new(AtomicU8::new(0)),
        };
        wake.signal(TOPOLOGY);
        wake.signal(STATE | ACTIVE_SEEN);
        wake.signal(STATE);
        assert!(matches!(rx.try_recv(), Ok(Request::Wake)));
        assert!(rx.try_recv().is_err());
        assert_eq!(
            wake.flags.swap(0, Ordering::AcqRel),
            TOPOLOGY | STATE | ACTIVE_SEEN
        );
        wake.signal(STATE);
        assert!(matches!(rx.try_recv(), Ok(Request::Wake)));
    }
}
