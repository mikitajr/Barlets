//! Per-application WASAPI session volume and peak metering on a dedicated MTA worker.
//! Targets only a verified, unambiguous audio session, never endpoint master or mute.
use super::{
    WheelSteps,
    master::adjust,
    percentage,
    wasapi::{Apartment, CONTEXT, consume as take_pwstr, process_image},
};
use crate::music::{self, Player};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::S_OK,
    Media::Audio::{
        AudioSessionStateActive, AudioSessionStateExpired, AudioSessionStateInactive,
        DEVICE_STATE_ACTIVE, Endpoints::IAudioMeterInformation, IAudioSessionControl2,
        IAudioSessionManager2, IMMDevice, IMMDeviceEnumerator, ISimpleAudioVolume, eRender,
    },
    System::Com::CLSCTX_ALL,
};
use windows_core::Interface;
const MAX_ENDPOINTS: u32 = 64;
const MAX_SESSIONS: i32 = 256;
const METER_REVERIFY: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum App {
    Native(Player),
    #[cfg(test)]
    SilentTestSession,
    Browser(&'static str),
}

impl App {
    fn is_valid(self) -> bool {
        match self {
            Self::Native(Player::Bandcamp | Player::Browser) => false,
            Self::Native(_) => true,
            #[cfg(test)]
            Self::SilentTestSession => true,
            Self::Browser(name) => matches!(
                name,
                "Brave"
                    | "Chrome"
                    | "Chromium"
                    | "Edge"
                    | "Firefox"
                    | "Opera"
                    | "Opera GX"
                    | "Vivaldi"
                    | "Yandex Browser"
                    | "Zen"
                    | "Arc"
                    | "Waterfox"
                    | "LibreWolf"
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SessionKey {
    endpoint_id: String,
    instance_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PinnedIdentity {
    app: App,
    key: SessionKey,
    pid: u32,
    was_active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Candidate<T> {
    key: SessionKey,
    pid: u32,
    active: bool,
    payload: T,
}

struct SessionHandle {
    endpoint: IMMDevice,
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
}

struct CachedMeter {
    pin: PinnedIdentity,
    handle: SessionHandle,
    meter: IAudioMeterInformation,
    verified_at: Instant,
}
impl CachedMeter {
    fn read(&self) -> Option<f32> {
        // SAFETY: all three interfaces refer to the same pinned session.
        // Query only its current scalar peak. No stream or buffer is opened.
        unsafe {
            if self.handle.control.GetState().ok()? != AudioSessionStateActive {
                return None;
            }
            if self.handle.volume.GetMute().ok()?.as_bool()
                || self.handle.volume.GetMasterVolume().ok()? == 0.
            {
                return Some(0.);
            }
            let value = self.meter.GetPeakValue().ok()?;
            (value.is_finite() && value >= 0.).then(|| value.min(1.))
        }
    }
}

enum Burst {
    Pinned { pin: PinnedIdentity, level: f32 },
    Failed(App),
}

struct Runtime {
    meter: Option<CachedMeter>,
    devices: IMMDeviceEnumerator,
    // Struct fields drop in declaration order. COM must outlive every interface above.
    _apartment: Apartment,
}

#[derive(Default)]
pub struct PlayerVolume {
    burst: Option<Burst>,
    runtime: Option<Runtime>,
}

impl PlayerVolume {
    fn runtime(&mut self) -> Option<&mut Runtime> {
        if self.runtime.is_none() {
            let (apartment, devices) = Apartment::open().ok()?;
            self.runtime = Some(Runtime {
                meter: None,
                devices,
                _apartment: apartment,
            });
        }
        self.runtime.as_mut()
    }

    pub fn apply(&mut self, app: App, steps: WheelSteps) -> Option<u8> {
        if !app.is_valid() {
            return None;
        }
        if matches!(&self.burst, Some(Burst::Failed(failed)) if *failed == app) {
            return None;
        }
        let previous = match self.burst.take() {
            Some(Burst::Pinned { pin, level }) if pin.app == app => Some((pin, level)),
            _ => None,
        };
        let Some(rt) = self.runtime() else {
            self.burst = Some(Burst::Failed(app));
            return None;
        };
        let outcome = match scan_candidates(&rt.devices, app, false) {
            ScanOutcome::Candidates(list) => apply_candidates(list, app, steps, previous),
            ScanOutcome::Uncertain => None,
            ScanOutcome::EnumeratorFailed => {
                self.runtime = None;
                self.burst = Some(Burst::Failed(app));
                return None;
            }
        };
        let Some((pin, level, pct)) = outcome else {
            if let Some(rt) = &mut self.runtime
                && rt.meter.as_ref().is_some_and(|m| m.pin.app == app)
            {
                rt.meter = None;
            }
            self.burst = Some(Burst::Failed(app));
            return None;
        };
        self.burst = Some(Burst::Pinned { pin, level });
        Some(pct)
    }

    /// Read-only session volume check. Works before `apply` and confirms the
    /// pinned session at the end of a burst without touching mute or endpoints.
    pub fn observe(&mut self, app: App) -> Option<u8> {
        if !app.is_valid() {
            return None;
        }
        let pinned = match &self.burst {
            Some(Burst::Failed(failed)) if *failed == app => return None,
            Some(Burst::Pinned { pin, .. }) if pin.app == app => Some(pin.clone()),
            _ => None,
        };
        let rt = self.runtime()?;
        let list = match scan_candidates(&rt.devices, app, false) {
            ScanOutcome::Candidates(list) => list,
            ScanOutcome::Uncertain => return None,
            ScanOutcome::EnumeratorFailed => {
                self.runtime = None;
                return None;
            }
        };
        let (pin, handle) = if let Some(pin) = pinned {
            let found = validate_pinned(&pin, list)?;
            (pin, found.payload)
        } else {
            let found = select_unique(list, false)?;
            let pin = PinnedIdentity {
                app,
                key: found.key,
                pid: found.pid,
                was_active: found.active,
            };
            (pin, found.payload)
        };
        // SAFETY: `handle` belongs to a validated session in this worker's MTA.
        let level = unsafe { handle.volume.GetMasterVolume() }.ok()?;
        let pct = percentage(level)?;
        still_same_session(&handle, &pin).then_some(pct)
    }

    pub fn finish(&mut self) {
        self.burst = None;
        if let Some(rt) = &mut self.runtime {
            rt.meter = None;
        }
    }

    /// Peak level in `0.0..=1.0` from `IAudioMeterInformation::GetPeakValue` on the
    /// verified active session. Caches the meter interface between samples.
    pub fn peak(&mut self, app: App) -> Option<f32> {
        if !app.is_valid() || matches!(self.burst, Some(Burst::Failed(f)) if f==app) {
            return None;
        }
        let pinned = match &self.burst {
            Some(Burst::Pinned { pin, .. }) if pin.app == app => Some(pin),
            _ => None,
        };
        let matches = |candidate: &PinnedIdentity| {
            candidate.app == app
                && pinned.is_none_or(|p| p.key == candidate.key && p.pid == candidate.pid)
        };
        if let Some(rt) = self.runtime.as_mut()
            && let Some(cache) = &rt.meter
            && matches(&cache.pin)
            && cache.verified_at.elapsed() < METER_REVERIFY
        {
            let value = cache.read();
            if value.is_none() {
                rt.meter = None;
            }
            return value;
        }
        let pinned = pinned.cloned();
        let rt = self.runtime()?;
        rt.meter = None;
        let list = match scan_candidates(&rt.devices, app, true) {
            ScanOutcome::Candidates(list) => list,
            ScanOutcome::Uncertain => return None,
            ScanOutcome::EnumeratorFailed => {
                self.runtime = None;
                return None;
            }
        };
        let found = select_unique(list, true)?;
        if pinned.is_some_and(|p| p.key != found.key || p.pid != found.pid) {
            return None;
        }
        let pin = PinnedIdentity {
            app,
            key: found.key,
            pid: found.pid,
            was_active: true,
        };
        if !still_same_session(&found.payload, &pin) {
            return None;
        }
        let meter = found
            .payload
            .control
            .cast::<IAudioMeterInformation>()
            .ok()?;
        let cache = CachedMeter {
            pin,
            meter,
            handle: found.payload,
            verified_at: Instant::now(),
        };
        let value = cache.read()?;
        rt.meter = Some(cache);
        Some(value)
    }
}

fn apply_candidates(
    list: Vec<Candidate<SessionHandle>>,
    app: App,
    steps: WheelSteps,
    previous: Option<(PinnedIdentity, f32)>,
) -> Option<(PinnedIdentity, f32, u8)> {
    let (pin, base, handle) = if let Some((mut pin, prev_level)) = previous {
        let found = validate_pinned(&pin, list)?;
        pin.was_active |= found.active;
        (pin, Some(prev_level), found.payload)
    } else {
        let found = select_unique(list, false)?;
        let pin = PinnedIdentity {
            app,
            key: found.key,
            pid: found.pid,
            was_active: found.active,
        };
        (pin, None, found.payload)
    };
    let next = adjust(
        base,
        steps,
        || still_same_session(&handle, &pin),
        // SAFETY: `handle` belongs to this worker's MTA; `CONTEXT` is static.
        || unsafe { handle.volume.GetMasterVolume().ok() },
        |target| unsafe { handle.volume.SetMasterVolume(target, &CONTEXT).ok() },
    )?;
    let pct = percentage(next)?;
    Some((pin, next, pct))
}

fn dedup_candidates<T>(raw: Vec<Candidate<T>>) -> Option<Vec<Candidate<T>>> {
    let mut unique: Vec<Candidate<T>> = Vec::with_capacity(raw.len());
    for item in raw {
        if let Some(existing) = unique.iter().find(|c| c.key == item.key) {
            if existing.pid != item.pid || existing.active != item.active {
                return None;
            }
            continue;
        }
        unique.push(item);
    }
    Some(unique)
}

fn select_unique<T>(raw: Vec<Candidate<T>>, active_only: bool) -> Option<Candidate<T>> {
    let candidates = dedup_candidates(raw)?;
    let active_count = candidates.iter().filter(|c| c.active).count();
    if active_count == 1 {
        return candidates.into_iter().find(|c| c.active);
    }
    if active_count > 1 || active_only || candidates.len() != 1 {
        return None;
    }
    candidates.into_iter().next()
}

fn validate_pinned<T>(pin: &PinnedIdentity, raw: Vec<Candidate<T>>) -> Option<Candidate<T>> {
    let candidates = dedup_candidates(raw)?;
    if candidates.iter().any(|c| c.key != pin.key && c.active) {
        return None;
    }
    let total = candidates.len();
    let found = candidates
        .into_iter()
        .find(|c| c.key == pin.key && c.pid == pin.pid)?;
    if !pin.was_active && !found.active && total != 1 {
        return None;
    }
    Some(found)
}

fn is_zune_package(dir: &str) -> bool {
    const PREFIX: &[u8] = b"microsoft.zunemusic_";
    const SUFFIX: &[u8] = b"__8wekyb3d8bbwe";
    let bytes = dir.as_bytes();
    bytes.len() > PREFIX.len() + SUFFIX.len()
        && bytes[..PREFIX.len()].eq_ignore_ascii_case(PREFIX)
        && bytes[bytes.len() - SUFFIX.len()..].eq_ignore_ascii_case(SUFFIX)
}

fn identify_image(path: &str) -> Option<App> {
    let mut parts = path.rsplit(['\\', '/']);
    let file = parts.next()?;
    let mut dirs = parts.filter(|s| !s.is_empty());
    let stem_len = file.len().checked_sub(4)?;
    if !file.as_bytes()[stem_len..].eq_ignore_ascii_case(b".exe") {
        return None;
    }
    let stem = &file[..stem_len];
    if stem.is_empty() || stem.contains('!') {
        return None;
    }
    if stem.eq_ignore_ascii_case("opera")
        && dirs
            .by_ref()
            .take(2)
            .any(|d| d.eq_ignore_ascii_case("opera gx"))
    {
        return Some(App::Browser("Opera GX"));
    }
    if stem.eq_ignore_ascii_case("browser")
        && dirs
            .by_ref()
            .take(2)
            .any(|d| d.eq_ignore_ascii_case("yandexbrowser"))
    {
        return Some(App::Browser("Yandex Browser"));
    }
    if stem.eq_ignore_ascii_case("microsoft.media.player") {
        return Some(App::Native(Player::MediaPlayer));
    }
    if stem.eq_ignore_ascii_case("music.ui") && dirs.by_ref().take(2).any(is_zune_package) {
        return Some(App::Native(Player::MediaPlayer));
    }
    if stem.eq_ignore_ascii_case("tidalplayer") {
        return Some(App::Native(Player::Tidal));
    }
    if let Some(player) = music::native(file) {
        let app = App::Native(player);
        return app.is_valid().then_some(app);
    }
    music::browser(file).map(App::Browser)
}

enum ScanOutcome {
    Candidates(Vec<Candidate<SessionHandle>>),
    Uncertain,
    EnumeratorFailed,
}

fn identify_process(pid: u32) -> Option<App> {
    #[cfg(test)]
    if pid == std::process::id() {
        return Some(App::SilentTestSession);
    }
    process_image(pid).and_then(|path| identify_image(&path))
}

fn scan_candidates(devices: &IMMDeviceEnumerator, app: App, active_only: bool) -> ScanOutcome {
    // SAFETY: `devices` belongs to the owning MTA on this worker thread.
    let Ok(endpoints) = (unsafe { devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) })
    else {
        return ScanOutcome::EnumeratorFailed;
    };
    let Ok(endpoint_count) = (unsafe { endpoints.GetCount() }) else {
        return ScanOutcome::Uncertain;
    };
    if endpoint_count > MAX_ENDPOINTS {
        return ScanOutcome::Uncertain;
    }
    let mut matches = Vec::new();
    let mut pids: Vec<(u32, Option<App>)> = Vec::new();
    for index in 0..endpoint_count {
        // SAFETY: bounded index on `endpoints`; transient removal skips the device.
        let Ok(endpoint) = (unsafe { endpoints.Item(index) }) else {
            continue;
        };
        if unsafe { endpoint.GetState() }.ok() != Some(DEVICE_STATE_ACTIVE) {
            continue;
        }
        let Some(endpoint_id) = (unsafe { endpoint.GetId() })
            .ok()
            .and_then(|p| unsafe { take_pwstr(p) })
        else {
            continue;
        };
        let Ok(manager) = (unsafe { endpoint.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) })
        else {
            continue;
        };
        let Ok(enumerator) = (unsafe { manager.GetSessionEnumerator() }) else {
            continue;
        };
        let Ok(session_count) = (unsafe { enumerator.GetCount() }) else {
            return ScanOutcome::Uncertain;
        };
        if !(0..=MAX_SESSIONS).contains(&session_count) {
            return ScanOutcome::Uncertain;
        }
        for i in 0..session_count {
            let Ok(control) = (unsafe { enumerator.GetSession(i) })
                .and_then(|s| s.cast::<IAudioSessionControl2>())
            else {
                continue;
            };
            let Ok(state) = (unsafe { control.GetState() }) else {
                continue;
            };
            if state == AudioSessionStateExpired {
                continue;
            }
            let active = if state == AudioSessionStateActive {
                true
            } else if state == AudioSessionStateInactive {
                false
            } else {
                return ScanOutcome::Uncertain;
            };
            if active_only && !active {
                continue;
            }
            let sys = unsafe { control.IsSystemSoundsSession() };
            if sys == S_OK || sys.is_err() {
                continue;
            }
            let Ok(pid) = (unsafe { control.GetProcessId() }) else {
                continue;
            };
            if pid == 0 {
                continue;
            }
            let resolved = if let Some((_, cached)) = pids.iter().find(|(seen, _)| *seen == pid) {
                *cached
            } else {
                let found = identify_process(pid);
                pids.push((pid, found));
                found
            };
            if resolved != Some(app) {
                continue;
            }
            let Some(instance_id) = (unsafe { control.GetSessionInstanceIdentifier() })
                .ok()
                .and_then(|p| unsafe { take_pwstr(p) })
            else {
                if unsafe { control.GetState() } == Ok(AudioSessionStateExpired) {
                    continue;
                }
                return ScanOutcome::Uncertain;
            };
            let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                if unsafe { control.GetState() } == Ok(AudioSessionStateExpired) {
                    continue;
                }
                return ScanOutcome::Uncertain;
            };
            matches.push(Candidate {
                key: SessionKey {
                    endpoint_id: endpoint_id.clone(),
                    instance_id,
                },
                pid,
                active,
                payload: SessionHandle {
                    endpoint: endpoint.clone(),
                    control,
                    volume,
                },
            });
        }
    }
    ScanOutcome::Candidates(matches)
}

fn still_same_session(handle: &SessionHandle, pin: &PinnedIdentity) -> bool {
    // SAFETY: `handle` interfaces live in the current worker's MTA.
    unsafe {
        if handle.endpoint.GetState().ok() != Some(DEVICE_STATE_ACTIVE) {
            return false;
        }
        if handle
            .endpoint
            .GetId()
            .ok()
            .and_then(|p| take_pwstr(p))
            .as_deref()
            != Some(pin.key.endpoint_id.as_str())
        {
            return false;
        }
        let Ok(state) = handle.control.GetState() else {
            return false;
        };
        if state != AudioSessionStateActive && state != AudioSessionStateInactive {
            return false;
        }
        let sys = handle.control.IsSystemSoundsSession();
        if sys == S_OK || sys.is_err() {
            return false;
        }
        if handle.control.GetProcessId().ok() != Some(pin.pid) {
            return false;
        }
        if handle
            .control
            .GetSessionInstanceIdentifier()
            .ok()
            .and_then(|p| take_pwstr(p))
            .as_deref()
            != Some(pin.key.instance_id.as_str())
        {
            return false;
        }
    }
    identify_process(pin.pid) == Some(pin.app)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(endpoint: &str, instance: &str) -> SessionKey {
        SessionKey {
            endpoint_id: endpoint.to_owned(),
            instance_id: instance.to_owned(),
        }
    }

    fn candidate(endpoint: &str, instance: &str, pid: u32, active: bool, tag: u8) -> Candidate<u8> {
        Candidate {
            key: key(endpoint, instance),
            pid,
            active,
            payload: tag,
        }
    }

    fn steps(deltas: &[i32]) -> WheelSteps {
        let mut s = WheelSteps::default();
        for &d in deltas {
            s.push(d);
        }
        s
    }

    #[test]
    #[ignore = "Requires a shared Windows audio endpoint. Only writes to this test process's silent, nonpersistent session."]
    fn silent_session_tracks_the_requested_gain_without_touching_master_or_mute() {
        use windows::Win32::{
            Media::Audio::{
                AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_NOPERSIST, IAudioClient, IAudioRenderClient,
            },
            System::Com::{CoCreateGuid, CoTaskMemFree},
        };
        let (_apt, devices) = Apartment::open().unwrap();
        let (endpoint, _) = super::super::wasapi::default_endpoint(&devices, eRender).unwrap();
        let mut master = super::super::MasterVolume::default();
        let output = master.observe().unwrap();
        let mut mixer = PlayerVolume::default();
        // SAFETY: all interfaces belong to this MTA. Only silent frames
        // are submitted, and the fixture cannot survive the test process.
        unsafe {
            let client: IAudioClient = endpoint.Activate(CLSCTX_ALL, None).unwrap();
            let format = client.GetMixFormat().unwrap();
            let id = CoCreateGuid().unwrap();
            let result = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_NOPERSIST,
                30_000_000,
                0,
                format,
                Some(&id),
            );
            CoTaskMemFree(Some(format.cast()));
            result.unwrap();
            let volume: ISimpleAudioVolume = client.GetService().unwrap();
            let renderer: IAudioRenderClient = client.GetService().unwrap();
            let count = client.GetBufferSize().unwrap();
            let _ = renderer.GetBuffer(count).unwrap();
            renderer
                .ReleaseBuffer(count, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)
                .unwrap();
            client.Start().unwrap();
            let app = App::SilentTestSession;
            let orig = percentage(volume.GetMasterVolume().unwrap()).unwrap();
            let mute = volume.GetMute().unwrap();
            assert_eq!(mixer.observe(app), Some(orig));
            let started = Instant::now();
            let mut expected = orig;
            for batch in [&[-17][..], &[-2, -2], &[6], &[-70, 8, 2], &[100, -3]] {
                expected = steps(batch).preview(expected);
                assert_eq!(mixer.apply(app, steps(batch)), Some(expected));
                assert_eq!(mixer.observe(app), Some(expected));
                assert_eq!(
                    percentage(volume.GetMasterVolume().unwrap()),
                    Some(expected)
                );
                assert_eq!(volume.GetMute().unwrap(), mute);
            }
            eprintln!(
                "5 independent writes plus readbacks in {:?}",
                started.elapsed()
            );
            let started = Instant::now();
            for _ in 0..50 {
                assert_eq!(mixer.peak(app), Some(0.));
            }
            eprintln!("50 silent meter reads in {:?}", started.elapsed());
            mixer.finish();
            client.Stop().unwrap();
        }
        assert_eq!(master.observe(), Some(output));
    }

    #[test]
    fn canonical_identities_and_verified_aliases_match_exact_executables() {
        use Player::*;
        for (path, expected) in [
            (
                r"C:\Users\me\AppData\Roaming\Spotify\Spotify.exe",
                App::Native(Spotify),
            ),
            (
                r"C:\Users\Иван\AppData\Local\Programs\YandexMusic\Яндекс Музыка.EXE",
                App::Native(Yandex),
            ),
            (
                r"C:\Program Files\WindowsApps\AppleInc.AppleMusicWin_1.5_x64__nzyj5cx40ttqa\AppleMusic.exe",
                App::Native(Apple),
            ),
            (
                r"C:\Users\me\AppData\Local\Programs\youtube-music\YouTube Music.exe",
                App::Native(Youtube),
            ),
            (r"C:\Music\pear-desktop.exe", App::Native(Youtube)),
            (
                r"C:\Apps\SoundCloud\SoundCloud.exe",
                App::Native(Soundcloud),
            ),
            (r"C:\Apps\VK\VK Музыка.exe", App::Native(Vk)),
            (
                r"C:\Users\me\AppData\Local\Programs\deezer-desktop\Deezer.exe",
                App::Native(Deezer),
            ),
            (
                r"C:\Users\me\AppData\Local\TIDAL\app-2.38.0\TIDAL.exe",
                App::Native(Tidal),
            ),
            (
                r"C:\Users\me\AppData\Local\TIDAL\app-2.38.0\resources\TIDALPlayer.exe",
                App::Native(Tidal),
            ),
            (r"C:\Program Files\AIMP\AIMP.exe", App::Native(Aimp)),
            (r"C:\Program Files\VideoLAN\VLC\vlc.exe", App::Native(Vlc)),
            (
                r"C:\Program Files\foobar2000\foobar2000.exe",
                App::Native(Foobar),
            ),
            (
                r"C:\Program Files (x86)\Windows Media Player\wmplayer.exe",
                App::Native(MediaPlayer),
            ),
            (
                r"C:\Program Files\WindowsApps\Microsoft.ZuneMusic_11.2405.8.0_x64__8wekyb3d8bbwe\Microsoft.Media.Player.exe",
                App::Native(MediaPlayer),
            ),
            (
                r"C:\Program Files\WindowsApps\Microsoft.ZuneMusic_10.22091.10061.0_x64__8wekyb3d8bbwe\Music.UI.exe",
                App::Native(MediaPlayer),
            ),
            (
                r"C:\Program Files\WindowsApps\18496Starpine.Screenbox_0.14.0_x64__rm8wvch11q4my\Screenbox.exe",
                App::Native(Screenbox),
            ),
            (
                r"C:\Users\me\AppData\Local\Amazon Music\Amazon Music.exe",
                App::Native(Amazon),
            ),
            (
                r"C:\Program Files\MusicBee\MusicBee.exe",
                App::Native(MusicBee),
            ),
            (
                r"C:\Program Files (x86)\Winamp\winamp.exe",
                App::Native(Winamp),
            ),
            (
                r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
                App::Browser("Brave"),
            ),
            (
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                App::Browser("Chrome"),
            ),
            (
                r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                App::Browser("Edge"),
            ),
            (
                r"C:\Program Files\Mozilla Firefox\firefox.exe",
                App::Browser("Firefox"),
            ),
            (
                r"C:\Users\me\AppData\Local\Programs\Opera\opera.exe",
                App::Browser("Opera"),
            ),
            (
                r"C:\Users\me\AppData\Local\Programs\Opera GX\114.0.5282.123\opera.exe",
                App::Browser("Opera GX"),
            ),
            (
                r"C:\Users\me\AppData\Local\Programs\Opera GX\opera.exe",
                App::Browser("Opera GX"),
            ),
            (
                r"C:\Users\me\AppData\Local\Vivaldi\Application\vivaldi.exe",
                App::Browser("Vivaldi"),
            ),
            (
                r"C:\Users\me\AppData\Local\Yandex\YandexBrowser\Application\browser.exe",
                App::Browser("Yandex Browser"),
            ),
            (r"C:\Program Files\Zen Browser\zen.exe", App::Browser("Zen")),
        ] {
            assert_eq!(identify_image(path), Some(expected), "{path}");
            assert!(expected.is_valid(), "{expected:?}");
        }

        for rejected in [
            "",
            "Spotify",
            "YouTube",
            "YouTube Music",
            "YouTube - Brave",
            "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App",
            r"C:\Program Files\Spotify\Spotify.exe\",
            r"C:\Temp\Spotify.exe.exe",
            r"C:\Temp\Spotify.exe.bak",
            r"C:\Temp\appleinc.applemusicwin_nzyj5cx40ttqa!app.exe",
            r"C:\Apps\youtube-music-desktop-app-updater.exe",
            r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\131.0\msedgewebview2.exe",
            r"C:\Apps\BraveBrowserHelper.exe",
            r"C:\Apps\OtherBrowser\browser.exe",
            r"C:\Users\YandexBrowser\Downloads\Temp\App\browser.exe",
            r"C:\Apps\CustomPlayer\Music.UI.exe",
            r"C:\Windows\System32\svchost.exe",
            r"C:\Windows\System32\audiodg.exe",
            r"C:\Windows\explorer.exe",
        ] {
            assert_eq!(identify_image(rejected), None, "{rejected}");
        }

        assert_eq!(
            identify_image(r"C:\Users\Opera GX\Downloads\Temp\Other\opera.exe"),
            Some(App::Browser("Opera"))
        );
        assert!(!App::Native(Player::Browser).is_valid());
        assert!(!App::Native(Player::Bandcamp).is_valid());
        for bad_browser in [
            "",
            "YouTube",
            "YouTube Music",
            "Spotify",
            "Bandcamp",
            "brave.exe",
        ] {
            assert!(!App::Browser(bad_browser).is_valid(), "{bad_browser}");
        }
    }

    #[test]
    fn unique_active_wins_and_ambiguous_or_conflicting_sessions_are_rejected() {
        assert_eq!(select_unique::<u8>(Vec::new(), false), None);
        assert_eq!(select_unique::<u8>(Vec::new(), true), None);

        let playing = candidate("ep1", "s1", 100, true, 1);
        let paused_a = candidate("ep1", "s2", 100, false, 2);
        let paused_b = candidate("ep2", "s3", 200, false, 3);
        let playing_other = candidate("ep2", "s4", 200, true, 4);

        assert_eq!(
            select_unique(vec![playing.clone()], false).map(|c| c.payload),
            Some(1)
        );
        assert_eq!(
            select_unique(vec![playing.clone()], true).map(|c| c.payload),
            Some(1)
        );
        assert_eq!(
            select_unique(
                vec![paused_a.clone(), playing.clone(), paused_b.clone()],
                false
            )
            .map(|c| c.payload),
            Some(1),
            "unique active session overrides leftover inactive sessions"
        );
        assert_eq!(
            select_unique(vec![paused_a.clone()], false).map(|c| c.payload),
            Some(2),
            "paused playback falls back to a unique inactive session"
        );
        assert_eq!(
            select_unique(vec![paused_a.clone()], true),
            None,
            "peak metering requires an active session"
        );
        assert_eq!(
            select_unique(vec![playing.clone(), playing_other], false),
            None,
            "two active sessions across processes or endpoints conflict"
        );
        assert_eq!(
            select_unique(vec![paused_a.clone(), paused_b], false),
            None,
            "multiple inactive sessions without an active one are ambiguous"
        );
        assert_eq!(
            select_unique(vec![playing.clone(), playing.clone()], false).map(|c| c.payload),
            Some(1)
        );
        assert_eq!(
            select_unique(vec![playing, candidate("ep1", "s1", 999, true, 9)], false),
            None,
            "conflicting PID on the same instance key is uncertain"
        );
    }

    #[test]
    fn pinned_burst_holds_identity_composes_delayed_steps_and_rejects_takeover() {
        let active_pin = PinnedIdentity {
            app: App::Native(Player::Spotify),
            key: key("ep1", "s1"),
            pid: 410,
            was_active: true,
        };
        assert_eq!(
            validate_pinned(
                &active_pin,
                vec![
                    candidate("ep1", "s1", 410, false, 7),
                    candidate("ep1", "old", 410, false, 8),
                ]
            )
            .map(|c| c.payload),
            Some(7),
            "pausing mid-burst keeps the pinned session despite older inactive history"
        );
        assert_eq!(
            validate_pinned(
                &active_pin,
                vec![
                    candidate("ep1", "s1", 410, false, 7),
                    candidate("ep2", "s2", 410, true, 9),
                ]
            ),
            None,
            "takeover by a different active session invalidates the burst"
        );
        assert_eq!(
            validate_pinned(&active_pin, vec![candidate("ep1", "s1", 999, true, 7)]),
            None,
            "recycled or mismatched PID invalidates the burst"
        );

        let paused_pin = PinnedIdentity {
            was_active: false,
            ..active_pin.clone()
        };
        assert_eq!(
            validate_pinned(
                &paused_pin,
                vec![
                    candidate("ep1", "s1", 410, false, 7),
                    candidate("ep1", "s2", 410, false, 8),
                ]
            ),
            None,
            "a second inactive session appearing during a paused burst is ambiguous"
        );

        let mut stale_reads = [0.35, 0.35, 0.35].into_iter();
        let mut writes = Vec::new();
        let mut target = None;
        for batch in [&[4][..], &[4], &[5, -2]] {
            target = adjust(
                target,
                steps(batch),
                || true,
                || stale_reads.next(),
                |v| {
                    writes.push((v * 100.).round() as u8);
                    Some(())
                },
            );
        }
        assert_eq!(writes, [39, 43, 46]);
        assert_eq!(percentage(target.unwrap()), Some(46));
        assert_eq!(stale_reads.len(), 2, "initial read only once per burst");

        let exact = adjust(None, steps(&[5]), || true, || Some(0.426), |_| Some(())).unwrap();
        assert!((exact - 0.476).abs() < f32::EPSILON);
        assert_eq!(
            adjust(
                None,
                steps(&[0]),
                || true,
                || Some(0.426),
                |_| { panic!("redundant write") }
            ),
            Some(0.426)
        );
        let mut valid = [true, false].into_iter();
        assert_eq!(
            adjust(
                Some(0.5),
                steps(&[2]),
                || valid.next().unwrap(),
                || None,
                |_| Some(())
            ),
            None
        );
    }
}
