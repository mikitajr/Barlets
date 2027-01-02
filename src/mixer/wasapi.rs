//! All Core Audio objects belong to one non-UI MTA thread. No samples are captured.
use super::{
    Channel, Edit, Icon, Id, Label, Output, OutputRequest, Outputs, Snapshot, SwitchResult, Value,
    app_icon::{IconCache, Icons},
    notify::{PKEY_DEVICE_FRIENDLY_NAME, Sinks},
    percentage, policy,
};
use std::{
    hash::{BuildHasher, RandomState},
    marker::PhantomData,
    rc::Rc,
    sync::Arc,
};
use windows::Win32::{
    Foundation::{CloseHandle, S_OK},
    Media::Audio::{
        AudioSessionStateActive, AudioSessionStateExpired, DEVICE_STATE_ACTIVE, EDataFlow,
        Endpoints::IAudioEndpointVolume, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
        IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator, eCapture, eMultimedia,
        eRender,
    },
    System::{
        Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize, STGM_READ,
            StructuredStorage::{PropVariantClear, PropVariantToStringAlloc},
        },
        Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
};
use windows_core::{GUID, Interface, PWSTR, Result};

pub(super) const CONTEXT: GUID = GUID::from_u128(0x6261726c_6574_4d69_9865_724576743031);

pub(super) struct Apartment(PhantomData<Rc<()>>);
impl Apartment {
    pub(super) fn open() -> Result<(Self, IMMDeviceEnumerator)> {
        // SAFETY: callers own a fresh thread. !Send keeps this guard in the MTA.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let apartment = Self(PhantomData);
        let devices = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
        Ok((apartment, devices))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        // Paired with a successful CoInitializeEx, including S_FALSE, on this thread.
        unsafe { CoUninitialize() };
    }
}

// SAFETY: only pass strings returned as owned task-allocated PWSTRs by Core Audio.
pub(super) unsafe fn consume(ptr: PWSTR) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let text = unsafe { ptr.to_string() }.ok();
    unsafe { CoTaskMemFree(Some(ptr.0.cast())) };
    text.filter(|s| !s.is_empty())
}

fn friendly_name(device: &IMMDevice) -> Option<String> {
    // All values returned by GetValue, including conversion failures, must be cleared.
    unsafe {
        let properties = device.OpenPropertyStore(STGM_READ).ok()?;
        let mut v = properties.GetValue(&PKEY_DEVICE_FRIENDLY_NAME).ok()?;
        let name = PropVariantToStringAlloc(&v).ok().and_then(|p| consume(p));
        let _ = PropVariantClear(&mut v);
        name
    }
}
fn app_label(ctrl: &IAudioSessionControl2, icons: &mut Icons) -> Option<(String, Option<Icon>)> {
    // Obtain a short label and icon only for the process owning this audio session.
    let pid = unsafe { ctrl.GetProcessId() }.ok().filter(|&p| p != 0)?;
    let path = process_image(pid)?;
    let name = std::path::Path::new(&path).file_stem()?.to_str()?.trim();
    if name.is_empty() {
        return None;
    }
    let mut name = name.to_owned();
    if let Some(first) = name.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    Some((name, icons.get(&path)))
}

pub(super) fn process_image(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut size = buffer.len() as u32;
    // The local buffer has exactly size UTF16 units. Close the handle on both paths.
    let result = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    result.ok()?;
    String::from_utf16(buffer.get(..size as usize)?).ok()
}

struct Session {
    id: Id,
    name: String,
    label: Label,
    icon: Option<Icon>,
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
}
struct Device {
    id: Id,
    key: String,
    name: String,
    volume: IAudioEndpointVolume,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioScope {
    pub render: bool,
    pub capture: bool,
    pub sessions: bool,
}

pub struct Audio {
    scope: AudioScope,
    devices: IMMDeviceEnumerator,
    output: Option<Device>,
    mic: Option<Device>,
    manager: Option<IAudioSessionManager2>,
    apps: Vec<Session>,
    icons: IconCache,
    sinks: Sinks,
    keys: RandomState,
    // Struct fields drop in declaration order. COM must outlive every interface above.
    _apartment: Apartment,
}

pub(super) fn default_endpoint(
    devices: &IMMDeviceEnumerator,
    flow: EDataFlow,
) -> Option<(IMMDevice, String)> {
    // SAFETY: device IDs are unique strings owned by the caller.
    unsafe {
        let dev = devices.GetDefaultAudioEndpoint(flow, eMultimedia).ok()?;
        if dev.GetState().ok()? != DEVICE_STATE_ACTIVE {
            return None;
        }
        let key = consume(dev.GetId().ok()?)?;
        Some((dev, key))
    }
}

fn confirmed_mute(
    requested: Option<bool>,
    mut same_device: impl FnMut() -> bool,
    mut read: impl FnMut() -> Option<bool>,
    write: impl FnOnce(bool) -> bool,
) -> Option<bool> {
    let next = match requested {
        Some(mute) => mute,
        None => !read()?,
    };
    (same_device() && write(next) && read() == Some(next) && same_device()).then_some(next)
}

fn microphone_mute(
    devices: &IMMDeviceEnumerator,
    key: &str,
    volume: &IAudioEndpointVolume,
    requested: Option<bool>,
) -> Option<bool> {
    // A replacement default rejects the operation. Only the retained capture
    // interface can receive this write, never a freshly resolved replacement.
    confirmed_mute(
        requested,
        || default_endpoint(devices, eCapture).is_some_and(|(_, current)| current == key),
        || Some(unsafe { volume.GetMute().ok()?.as_bool() }),
        |mute| unsafe { volume.SetMute(mute, &CONTEXT).is_ok() },
    )
}

fn speaker_mute(
    devices: &IMMDeviceEnumerator,
    key: &str,
    volume: &IAudioEndpointVolume,
    requested: Option<bool>,
) -> Option<bool> {
    // Mute is independent of master volume and per-app ISimpleAudioVolume.
    // Never alter MasterVolumeLevelScalar or any session volume here.
    confirmed_mute(
        requested,
        || default_endpoint(devices, eRender).is_some_and(|(_, current)| current == key),
        || Some(unsafe { volume.GetMute().ok()?.as_bool() }),
        |mute| unsafe { volume.SetMute(mute, &CONTEXT).is_ok() },
    )
}

impl Audio {
    /// Called only on an explicit shortcut, on a fresh MTA thread. Never keep
    /// capture state alive just for a hotkey, or infer success from the write.
    pub fn toggle_microphone_once() -> Option<bool> {
        // Reverse local drop order keeps the MTA alive through the final release.
        let (_apartment, devices) = Apartment::open().ok()?;
        let (endpoint, key) = default_endpoint(&devices, eCapture)?;
        // No stream, property store or notifications for a one-shot command.
        let volume = unsafe { endpoint.Activate(CLSCTX_ALL, None) }.ok()?;
        microphone_mute(&devices, &key, &volume, None)
    }
    pub fn microphone(&self, target: Id, requested: Option<bool>) -> Option<bool> {
        let mic = self.mic.as_ref().filter(|d| d.id == target)?;
        microphone_mute(&self.devices, &mic.key, &mic.volume, requested)
    }
    pub fn speaker(&self, target: Id, requested: Option<bool>) -> Option<bool> {
        let out = self.output.as_ref().filter(|d| d.id == target)?;
        speaker_mute(&self.devices, &out.key, &out.volume, requested)
    }
    pub fn open_scoped(scope: AudioScope, wake: Arc<dyn Fn(bool) + Send + Sync>) -> Result<Self> {
        let (apartment, devices) = Apartment::open()?;
        let sinks = Sinks::new(scope, wake);
        unsafe { devices.RegisterEndpointNotificationCallback(&sinks.device)? };
        let mut audio = Self {
            scope,
            devices,
            output: None,
            mic: None,
            manager: None,
            apps: Vec::new(),
            icons: IconCache::default(),
            sinks,
            keys: RandomState::new(),
            _apartment: apartment,
        };
        audio.rebind();
        Ok(audio)
    }
    fn default_device(&self, flow: EDataFlow) -> Option<(IMMDevice, String)> {
        default_endpoint(&self.devices, flow)
    }
    // Never transport a Windows endpoint key to a window, cache or log.
    // The random identity scope is shared with the volume binding, not persisted.
    fn playback(&self) -> (Outputs, Vec<String>) {
        let mut list = Outputs::default();
        let mut keys = Vec::new();
        if !self.scope.sessions {
            return (list, keys);
        }
        // SAFETY: enumerate active render endpoints only, in the owning MTA.
        // Removal between Count, Item and GetId just omits the missing row.
        unsafe {
            if let Ok(devices) = self
                .devices
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            {
                for i in 0..devices.GetCount().unwrap_or(0).min(256) {
                    let Ok(device) = devices.Item(i) else {
                        continue;
                    };
                    if device.GetState().ok() != Some(DEVICE_STATE_ACTIVE) {
                        continue;
                    }
                    let Some(key) = device.GetId().ok().and_then(|v| consume(v)) else {
                        continue;
                    };
                    let name = friendly_name(&device)
                        .filter(|n| !n.trim().is_empty())
                        .map(|s| {
                            s.trim()
                                .chars()
                                .filter(|c| !c.is_control())
                                .take(160)
                                .collect::<String>()
                        })
                        .unwrap_or_default();
                    let id = Id(self.keys.hash_one((eRender.0, &key)));
                    list.entries.push(Output { id, name });
                    keys.push(key);
                }
            }
        }
        list.current = self
            .default_device(eRender)
            .map(|(_, key)| Id(self.keys.hash_one((eRender.0, &key))));
        (list, keys)
    }
    pub fn outputs(&self) -> Outputs {
        self.playback().0
    }
    pub fn switch_output(&self, req: OutputRequest) -> SwitchResult {
        let (live, keys) = self.playback();
        if !live.accepts(req) {
            return SwitchResult::Changed;
        }
        let Some((_, key)) = live
            .entries
            .iter()
            .zip(&keys)
            .find(|(output, _)| output.id == req.target)
        else {
            return SwitchResult::Changed;
        };
        match policy::select(key) {
            None => SwitchResult::Unsupported,
            Some(true)
                if self
                    .default_device(eRender)
                    .is_some_and(|(_, new)| new == *key) =>
            {
                SwitchResult::Applied
            }
            Some(_) => SwitchResult::Failed,
        }
    }
    fn endpoint(&self, flow: EDataFlow) -> Option<(IMMDevice, Device)> {
        let (dev, key) = self.default_device(flow)?;
        let name = friendly_name(&dev)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_default();
        let id = Id(self.keys.hash_one((flow.0, &key)));
        // SAFETY: Activate returns the requested typed COM interface. No audio stream opens.
        let volume: IAudioEndpointVolume = unsafe { dev.Activate(CLSCTX_ALL, None) }.ok()?;
        unsafe {
            // A pinned button must never present an unobserved microphone.
            volume
                .RegisterControlChangeNotify(&self.sinks.volume)
                .ok()?;
        }
        Some((
            dev,
            Device {
                id,
                key,
                name,
                volume,
            },
        ))
    }
    pub fn refresh_capture(&mut self) {
        if !self.scope.capture {
            return;
        }
        // A one-shot command can finish after the panel has changed scope.
        // Reconcile capture without tearing down unrelated playback sessions.
        if let Some(mic) = &self.mic
            && self
                .default_device(eCapture)
                .is_some_and(|(_, key)| key == mic.key)
        {
            return;
        }
        if let Some(old) = self.mic.take() {
            // SAFETY: unregister this exact endpoint/callback pair in its MTA.
            unsafe {
                let _ = old.volume.UnregisterControlChangeNotify(&self.sinks.volume);
            }
        }
        self.mic = self.endpoint(eCapture).map(|p| p.1);
    }
    pub fn refresh_render(&mut self) {
        if !self.scope.render {
            return;
        }
        if let Some(output) = &self.output
            && self
                .default_device(eRender)
                .is_some_and(|(_, key)| key == output.key)
        {
            return;
        }
        if self.scope.sessions {
            self.rebind();
            return;
        }
        if let Some(old) = self.output.take() {
            // SAFETY: unregister this exact endpoint/callback pair in its MTA.
            unsafe {
                let _ = old.volume.UnregisterControlChangeNotify(&self.sinks.volume);
            }
        }
        self.output = self.endpoint(eRender).map(|p| p.1);
    }
    fn disconnect(&mut self) {
        // SAFETY: these are precisely the associated callback instances. A device may
        // already be invalid. Release every other subscription even on disconnection.
        unsafe {
            if let Some(mgr) = self.manager.take() {
                let _ = mgr.UnregisterSessionNotification(&self.sinks.created);
            }
            for app in self.apps.drain(..) {
                let _ = app
                    .control
                    .UnregisterAudioSessionNotification(&self.sinks.session);
            }
            for device in [self.output.take(), self.mic.take()].into_iter().flatten() {
                let _ = device
                    .volume
                    .UnregisterControlChangeNotify(&self.sinks.volume);
            }
        }
    }
    pub fn rebind(&mut self) {
        self.disconnect();
        if self.scope.capture {
            self.mic = self.endpoint(eCapture).map(|p| p.1);
        }
        if !self.scope.render {
            return;
        }
        let endpoint = self.endpoint(eRender);
        let Some((device, output)) = endpoint else {
            return;
        };
        self.output = Some(output);
        if !self.scope.sessions {
            return;
        }
        let mut icons = Icons::new(&mut self.icons);
        // SAFETY: register before retrieving the count, as required by Core Audio.
        // Session volume interfaces are held only while the panel remains open.
        unsafe {
            let Ok(mgr) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                return;
            };
            let _ = mgr.RegisterSessionNotification(&self.sinks.created);
            self.manager = Some(mgr.clone());
            let Ok(list) = mgr.GetSessionEnumerator() else {
                return;
            };
            let Some(output) = self.output.as_ref() else {
                return;
            };
            for i in 0..list.GetCount().unwrap_or_default() {
                let Ok(control) = list
                    .GetSession(i)
                    .and_then(|s| s.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                let Ok(state) = control.GetState() else {
                    continue;
                };
                if state == AudioSessionStateExpired {
                    continue;
                }
                let Some(instance) = control
                    .GetSessionInstanceIdentifier()
                    .ok()
                    .and_then(|s| consume(s))
                else {
                    continue;
                };
                let id = Id(self.keys.hash_one((&output.key, &instance)));
                if self.apps.iter().any(|a| a.id == id) {
                    continue;
                }
                let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                    continue;
                };
                // IsSystemSoundsSession reports S_FALSE for normal apps, also a success HRESULT.
                let (label, name, icon) = if control.IsSystemSoundsSession() == S_OK {
                    (Label::SystemSounds, String::new(), None)
                } else if let Some((name, icon)) = app_label(&control, &mut icons) {
                    (Label::Named, name, icon)
                } else {
                    (Label::App, String::new(), None)
                };
                let _ = control.RegisterAudioSessionNotification(&self.sinks.session);
                self.apps.push(Session {
                    id,
                    name,
                    label,
                    icon,
                    control,
                    volume,
                });
            }
        }
        self.apps
            .sort_by(|a, b| (a.label, &a.name, a.id.0).cmp(&(b.label, &b.name, b.id.0)));
        for i in (1..self.apps.len()).rev() {
            let n = self.apps[..i]
                .iter()
                .rev()
                .take_while(|a| a.label == self.apps[i].label && a.name == self.apps[i].name)
                .count();
            if n > 0 {
                self.apps[i].name.push_str(&format!(" ({})", n + 1));
            }
        }
    }
    pub fn snapshot(&self) -> Snapshot {
        // SAFETY: an app can close between two calls. Omit only that entry if it does.
        unsafe {
            let endpoint = |d: &Device, mic: bool| {
                Some(Channel {
                    id: d.id,
                    name: d.name.clone(),
                    label: if !d.name.is_empty() {
                        Label::Named
                    } else if mic {
                        Label::Microphone
                    } else {
                        Label::Output
                    },
                    icon: None,
                    muted: d.volume.GetMute().ok()?.as_bool(),
                    active: true,
                    volume: if mic {
                        0
                    } else {
                        percentage(d.volume.GetMasterVolumeLevelScalar().ok()?)?
                    },
                })
            };
            let sessions = self
                .apps
                .iter()
                .filter_map(|s| {
                    let state = s.control.GetState().ok()?;
                    if state == AudioSessionStateExpired {
                        return None;
                    }
                    Some(Channel {
                        id: s.id,
                        name: s.name.clone(),
                        label: s.label,
                        icon: s.icon.clone(),
                        active: state == AudioSessionStateActive,
                        volume: percentage(s.volume.GetMasterVolume().ok()?)?,
                        muted: s.volume.GetMute().ok()?.as_bool(),
                    })
                })
                .collect();
            Snapshot {
                output: self.output.as_ref().and_then(|d| endpoint(d, false)),
                mic: self.mic.as_ref().and_then(|d| endpoint(d, true)),
                sessions,
            }
        }
    }
    /// Reject changes made against an old default device or an expired session.
    /// No label- or PID-based fallback, even if a different session looks the same.
    pub fn apply(&self, edit: Edit) -> bool {
        if self.mic.as_ref().is_some_and(|d| d.id == edit.target) {
            return match edit.value {
                Value::Mute(mute) => self.microphone(edit.target, Some(mute)).is_some(),
                Value::Level(_) => false,
            };
        }
        let Some(device) = self.output.as_ref() else {
            return false;
        };
        if self
            .default_device(eRender)
            .is_none_or(|(_, key)| key != device.key)
        {
            return false;
        }
        let scalar = |v: u8| f32::from(v.min(100)) / 100.;
        // SAFETY: use only the retained instance and borrowed event context. Mute is
        // independent of volume and this interface never changes microphone gain.
        unsafe {
            if edit.target == device.id {
                return match edit.value {
                    Value::Mute(b) => self.speaker(edit.target, Some(b)).is_some(),
                    Value::Level(v) => device
                        .volume
                        .SetMasterVolumeLevelScalar(scalar(v), &CONTEXT)
                        .is_ok(),
                };
            }
            let Some(app) = self.apps.iter().find(|a| a.id == edit.target) else {
                return false;
            };
            if !app
                .control
                .GetState()
                .is_ok_and(|s| s != AudioSessionStateExpired)
            {
                return false;
            }
            match edit.value {
                Value::Mute(b) => app.volume.SetMute(b, &CONTEXT).is_ok(),
                Value::Level(v) => app.volume.SetMasterVolume(scalar(v), &CONTEXT).is_ok(),
            }
        }
    }
}
impl Drop for Audio {
    fn drop(&mut self) {
        // Callback never touches self, so a concurrent notification may finish safely.
        unsafe {
            let _ = self
                .devices
                .UnregisterEndpointNotificationCallback(&self.sinks.device);
        }
        self.disconnect();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn queued_microphone_button_requires_the_same_default_before_and_after_the_write() {
        for (start, end, readback, expected, writes) in [
            (false, true, true, None, 0),
            (true, false, true, None, 1),
            (true, true, false, None, 1),
            (true, true, true, Some(true), 1),
        ] {
            let mut bound = [start, end].into_iter();
            let mut count = 0;
            let result = confirmed_mute(
                Some(true),
                || bound.next().unwrap(),
                || Some(readback),
                |mute| {
                    assert!(mute);
                    count += 1;
                    true
                },
            );
            assert_eq!(result, expected);
            assert_eq!(count, writes);
        }
    }

    #[test]
    fn microphone_shortcut_requires_matching_confirmation_and_never_guesses() {
        for (start, ok, end, result) in [
            (None, true, Some(true), None),
            (Some(false), true, Some(true), Some(true)),
            (Some(true), true, Some(false), Some(false)),
            (Some(true), false, Some(false), None),
            (Some(false), true, None, None),
            (Some(true), true, Some(true), None),
        ] {
            let mut reads = [start, end].into_iter();
            let mut count = 0;
            let response = confirmed_mute(
                None,
                || true,
                || reads.next().unwrap(),
                |mute| {
                    count += 1;
                    assert_eq!(Some(!mute), start);
                    ok
                },
            );
            assert_eq!(response, result);
            assert_eq!(count, usize::from(start.is_some()));
        }
    }

    use super::*;
    #[test]
    #[ignore = "read-only Windows audio probe, requires an interactive desktop"]
    fn read_audio_without_opening_streams() {
        std::thread::spawn(|| {
            let mut mic = Audio::open_scoped(
                AudioScope {
                    render: false,
                    capture: true,
                    sessions: false,
                },
                Arc::new(|_| {}),
            )
            .unwrap();
            for _ in 0..2 {
                let state = mic.snapshot();
                assert!(mic.outputs().entries.is_empty());
                assert!(
                    state.sessions.is_empty() && state.output.is_none() && mic.manager.is_none()
                );
                eprintln!("mic_only capture={} empty_output=true", state.mic.is_some());
                mic.rebind();
            }
        })
        .join()
        .unwrap();
        std::thread::spawn(|| {
            let mut speaker = Audio::open_scoped(
                AudioScope {
                    render: true,
                    capture: false,
                    sessions: false,
                },
                Arc::new(|_| {}),
            )
            .unwrap();
            for _ in 0..2 {
                let state = speaker.snapshot();
                assert!(speaker.outputs().entries.is_empty());
                assert!(
                    state.sessions.is_empty() && state.mic.is_none() && speaker.manager.is_none()
                );
                speaker.rebind();
            }
        })
        .join()
        .unwrap();
        std::thread::spawn(|| {
            let mut audio = Audio::open_scoped(
                AudioScope {
                    render: true,
                    capture: true,
                    sessions: true,
                },
                Arc::new(|_| {}),
            )
            .unwrap();
            let state = audio.snapshot();
            let list = audio.outputs();
            let available = super::super::policy::available();
            eprintln!(
                "render_endpoints={} selected_known={} switch_interface={available}",
                list.entries.len(),
                list.current.is_some()
            );
            assert_eq!(state.output.as_ref().map(|c| c.id), list.current);
            assert!(
                list.entries
                    .iter()
                    .any(|entry| Some(entry.id) == list.current)
            );
            assert!(
                list.entries
                    .iter()
                    .enumerate()
                    .all(|(i, entry)| !entry.display_name(i + 1).is_empty()
                        && state.mic.as_ref().is_none_or(|mic| mic.id != entry.id))
            );
            assert_eq!(list, audio.outputs());
            eprintln!(
                "output={} microphone={} sessions={} icons={} active={} spotify={} browser={}",
                state.output.is_some(),
                state.mic.is_some(),
                state.sessions.len(),
                state.sessions.iter().filter(|s| s.icon.is_some()).count(),
                state.sessions.iter().filter(|a| a.active).count(),
                state.sessions.iter().any(|a| a.name == "Spotify"),
                state
                    .sessions
                    .iter()
                    .any(|a| matches!(a.name.as_str(), "Brave" | "Chrome" | "Msedge" | "Firefox"))
            );
            assert!(state.output.is_some());
            for ch in &state.sessions {
                assert!(!ch.name.contains(['\\', '/']) && ch.volume <= 100);
            }
            audio.rebind();
            assert_eq!(
                audio.snapshot().output.map(|c| c.id),
                state.output.map(|c| c.id)
            );
        })
        .join()
        .unwrap();
    }
}
