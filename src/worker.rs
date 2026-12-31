//! Blocking sources and explicit imports, never run in a window callback.
mod browser;
mod hardware;
pub(crate) mod master;
mod mixer;
pub(crate) mod peaks;
mod playback;
mod traffic;
use barlets::{
    devices::{DeviceBook, History, Sample},
    media::{Timeline, Track, Transport, Watch},
    music::{self, Policy, web::Link},
};
pub use mixer::Mixer;
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver as Rx, Sender},
    },
    thread,
    time::Duration,
};
pub use traffic::Traffic;
use windows_sys::Win32::{
    System::Threading::CREATE_NO_WINDOW,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const WAKE: u32 = WM_APP + 10;
pub enum Update {
    Devices(
        HardwareBinding,
        [Sample; 3],
        Vec<barlets::devices::bluetooth::Accessory>,
        bool,
    ),
    Speed(barlets::speed::Event),
    Download(usize, barlets::download::Event),
    DownloadPaste(usize, Option<String>),
    DownloadService(crate::download_control::Message),
    DownloadFolder(
        barlets::view::DownloadAction,
        Result<Option<std::path::PathBuf>, barlets::download::Error>,
    ),
    Traffic(usize, Option<barlets::traffic::Rates>),
    Mixer(usize, u64, barlets::mixer::Snapshot, bool),
    MicResult(Option<bool>),
    Master(u64, Option<u8>, bool),
    PlayerLevel(u64, u64, Option<u8>, bool),
    Outputs(
        usize,
        u64,
        barlets::mixer::Outputs,
        Option<barlets::mixer::SwitchResult>,
    ),
    Music(MediaBinding, Vec<playback::Song>),
    Players(MediaBinding, music::Sources, Link),
    Inventory(music::Inventory),
    WebFailure(MediaBinding, u64),
    Progress(MediaBinding, u64, Option<Timeline>),
    SeekFailed(MediaBinding, u64, std::time::Instant),
    Reported(barlets::usage::Submission),
    Message(barlets::i18n::Key),
    Refreshed(bool),
    CheckedAccounts,
    Quotas(Vec<barlets::quota::Snapshot>),
    Release(crate::updater::Task, barlets::updates::Reply),
    Discovered(Vec<&'static str>, [bool; 2]),
    DesktopFavorite(crate::spotify::local::Reply),

    Shortcut(MediaBinding, u64, bool),
}
#[derive(Clone)]
pub struct Relay {
    hwnd: usize,
    tx: Sender<Update>,
}
impl Relay {
    pub fn channel(hwnd: usize) -> (Self, Rx<Update>) {
        let (tx, rx) = mpsc::channel();
        (Self { hwnd, tx }, rx)
    }
    pub(super) fn post(&self, event: Update) -> bool {
        // Only a wake-up crosses the window boundary. No memory address is sent to Win32.
        self.tx.send(event).is_ok() && unsafe { PostMessageW(self.hwnd as _, WAKE, 0, 0) != 0 }
    }
    pub fn discover_players(&self) -> bool {
        let relay = self.clone();
        thread::Builder::new()
            .name("music-list".into())
            .spawn(move || {
                relay.post(Update::Inventory(music::detect()));
            })
            .is_ok()
    }

    pub fn desktop_favorite(&self, request: crate::spotify::local::Request) {
        let relay = self.clone();
        let id = request.id;
        let revision = request.revision;
        let task = request.task;
        if thread::Builder::new()
            .name("spotify-button".into())
            .spawn(move || {
                relay.post(Update::DesktopFavorite(crate::spotify::local::run(request)));
            })
            .is_err()
        {
            self.post(Update::DesktopFavorite(crate::spotify::local::Reply {
                id,
                revision,
                task,
                outcome: task.result(crate::spotify::local::Outcome::Unavailable),
            }));
        }
    }

    pub fn load_quotas(&self) -> bool {
        let relay = self.clone();
        thread::Builder::new()
            .name("quota-cache".into())
            .spawn(move || {
                relay.post(Update::Quotas(barlets::storage::snapshots()));
            })
            .is_ok()
    }
    pub fn discover(&self) -> bool {
        let relay = self.clone();
        thread::Builder::new()
            .name("ai-list".into())
            .spawn(move || {
                relay.post(Update::Discovered(
                    barlets::sources::detect(),
                    barlets::sources::automatic(),
                ));
            })
            .is_ok()
    }
    pub fn refresh(&self, providers: Vec<&'static str>, check_switch: bool) -> bool {
        let relay = self.clone();
        thread::Builder::new()
            .name("quota-read".into())
            .spawn(move || {
                // An explicit refresh takes priority. A card-open probe is
                // dispensable if another request is already in progress.
                static CLIENT: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let _guard = if check_switch {
                    let Ok(g) = CLIENT.try_lock() else {
                        relay.post(Update::CheckedAccounts);
                        return;
                    };
                    g
                } else {
                    CLIENT.lock().unwrap_or_else(|e| e.into_inner())
                };
                // Sequential helpers keep the CLI memory peaks from overlapping.
                let mut ok = true;
                for provider in providers {
                    ok &= std::env::current_exe()
                        .ok()
                        .and_then(|path| {
                            Command::new(path.with_file_name("barlets-feed.exe"))
                                .args([
                                    if check_switch {
                                        "--check-switch"
                                    } else if provider == "codex" {
                                        "--sync"
                                    } else {
                                        "--refresh"
                                    },
                                    provider,
                                ])
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .creation_flags(CREATE_NO_WINDOW)
                                .status()
                                .ok()
                        })
                        .is_some_and(|s| s.success());
                }
                relay.post(if check_switch {
                    Update::CheckedAccounts
                } else {
                    Update::Refreshed(ok)
                });
            })
            .is_ok()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MediaBinding {
    filter: Policy,
    epoch: u64,
}
impl MediaBinding {
    fn new(filter: impl Into<Policy>) -> Self {
        let filter = filter.into();
        use std::sync::atomic::AtomicU64;
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            filter,
            epoch: NEXT.fetch_add(1, Ordering::Relaxed),
        }
    }
    fn select(&mut self, filter: impl Into<Policy>) -> bool {
        let filter = filter.into();
        if self.filter == filter {
            return false;
        }
        *self = Self::new(filter);
        true
    }
}
use playback::announce;
fn select_site(native: &Track, web: &Track, was_site: bool) -> bool {
    // Keep a paused web track selectable if the desktop app was already idle.
    native.source.is_none() || (!native.playing && (web.playing || was_site))
}
fn correct_browser_time(before: Option<Timeline>, next: Option<Timeline>, playing: bool) -> bool {
    match (before, next) {
        (Some(a), Some(b)) => {
            a.total_ms != b.total_ms
                || a.rate_milli != b.rate_milli
                || a.seek != b.seek
                || a.elapsed(b.updated_ms, playing).abs_diff(b.at_ms)
                    > if playing { 1250 } else { 0 }
        }
        _ => before != next,
    }
}
enum MediaCommand {
    Web,
    Card(bool),
    Position,
    Changed,
    Filter(MediaBinding),
    Control(u64, Transport, std::time::Instant),
    ConfirmSpotify(u64),
    Stop,
}
pub struct Media {
    pub binding: MediaBinding,
    cmd: Sender<MediaCommand>,
    visible: bool,
}
impl Media {
    pub fn start(out: Relay, initial: Policy) -> Self {
        Self::spawn(out, initial, music::web::PORT, |notify| {
            Watch::new(notify).ok()
        })
    }
    fn spawn(
        out: Relay,
        initial: Policy,
        port: u16,
        open: fn(Arc<dyn Fn() + Send + Sync>) -> Option<Watch>,
    ) -> Self {
        let binding = MediaBinding::new(initial);
        let (cmd, rx) = mpsc::channel();
        let signal = cmd.clone();
        let progress = cmd.clone();
        let web_signal = cmd.clone();
        thread::spawn(move || {
            let queued = Arc::new(AtomicBool::new(false));
            let pending = queued.clone();
            let callback = Arc::new(move || {
                if !pending.swap(true, Ordering::Relaxed) {
                    let _ = signal.send(MediaCommand::Changed);
                }
            });
            let mut watch = open(callback.clone());
            if watch.is_none() {
                out.post(Update::Message(barlets::i18n::Key::app_no_sessions));
            }
            let moving = Arc::new(AtomicBool::new(false));
            let queue = moving.clone();
            let position = Arc::new(move || {
                if !queue.swap(true, Ordering::Relaxed) {
                    let _ = progress.send(MediaCommand::Position);
                }
            });
            let browser_pending = Arc::new(AtomicBool::new(false));
            let queue = browser_pending.clone();
            let browser_changed: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                if !queue.swap(true, Ordering::Relaxed) {
                    let _ = web_signal.send(MediaCommand::Web);
                }
            });
            let mut web: Option<browser::Bridge> = None;
            let mut was_on = false;
            let mut card = false;
            let mut resync = false;
            let mut key = binding;
            let mut previous = None;
            let mut devices = None;
            let mut refresh = true;
            let mut native = Vec::new();
            let mut old_lines = [None; music::MAX_SESSIONS];
            'sessions: loop {
                let filter = key.filter;
                if was_on != filter.browser {
                    was_on = filter.browser;
                    web = if was_on {
                        browser::Bridge::create(port, browser_changed.clone())
                    } else {
                        None
                    };
                }
                if refresh {
                    native = watch
                        .as_mut()
                        .and_then(|w| w.refresh_tracks(filter).ok())
                        .unwrap_or_default();
                }
                refresh = false;
                let state = web.as_ref().map_or_else(
                    || browser::Snapshot {
                        link: if filter.browser {
                            Link::Busy
                        } else {
                            Link::Off
                        },
                        ..Default::default()
                    },
                    |w| w.view(filter),
                );
                let sources = (
                    key,
                    watch
                        .as_ref()
                        .map(Watch::sources)
                        .unwrap_or_default()
                        .merge(state.sources),
                    state.link,
                );
                if devices != Some(sources) {
                    devices = Some(sources);
                    if !out.post(Update::Players(key, sources.1, sources.2)) {
                        break;
                    }
                }
                let tracks = playback::select(&previous, key, &native, &state.songs);
                let current = |revision: u64| tracks.iter().any(|t| t.revision == revision);
                if let Some(revision) = state.failed.filter(|r| current(*r)) {
                    out.post(Update::WebFailure(key, revision));
                }
                let changed = announce(&mut previous, key, &tracks);
                if changed || resync {
                    resync = false;
                    if let Some(w) = &mut watch {
                        if card {
                            let mut ids = [0; music::MAX_SESSIONS];
                            for (id, t) in ids.iter_mut().zip(&tracks) {
                                *id = t.revision;
                            }
                            w.watch_positions(&ids[..tracks.len()], position.clone());
                        } else {
                            w.stop_position();
                        }
                    }
                    let mut songs = Vec::new();
                    for (i, &track) in tracks.iter().enumerate() {
                        let revision = track.revision;
                        let line = if music::web::is_web(revision) {
                            state
                                .songs
                                .iter()
                                .find(|(t, _)| t.revision == revision)
                                .and_then(|s| s.1)
                        } else {
                            watch.as_ref().and_then(|w| w.timeline_for(revision))
                        };
                        old_lines[i] = line;
                        if changed {
                            songs.push((track.clone(), line));
                        } else if !out.post(Update::Progress(key, revision, line)) {
                            break 'sessions;
                        }
                    }
                    if changed && !out.post(Update::Music(key, songs)) {
                        break;
                    }
                } else if card {
                    for (web_track, line) in &state.songs {
                        let revision = web_track.revision;
                        if let Some(i) = tracks.iter().position(|t| t.revision == revision)
                            && correct_browser_time(old_lines[i], *line, web_track.playing)
                        {
                            old_lines[i] = *line;
                            if !out.post(Update::Progress(key, revision, *line)) {
                                break 'sessions;
                            }
                        }
                    }
                }
                let next = loop {
                    match rx.recv() {
                        Ok(MediaCommand::Position) => {
                            moving.store(false, Ordering::Relaxed);
                            if card && let Some(w) = &watch {
                                for (i, t) in tracks.iter().enumerate() {
                                    if music::web::is_web(t.revision) {
                                        continue;
                                    }
                                    let line = w.timeline_for(t.revision);
                                    if line != old_lines[i] {
                                        old_lines[i] = line;
                                        if !out.post(Update::Progress(key, t.revision, line)) {
                                            break 'sessions;
                                        }
                                    }
                                }
                            }
                        }
                        other => break other,
                    }
                };
                match next {
                    Ok(MediaCommand::Position) => unreachable!(),
                    Ok(MediaCommand::Card(visible)) => {
                        card = visible;
                        resync = card;
                        if !card && let Some(w) = &mut watch {
                            w.stop_position();
                        }
                    }
                    Ok(MediaCommand::Web) => {
                        browser_pending.store(false, Ordering::Relaxed);
                    }
                    Ok(MediaCommand::Changed) => {
                        queued.store(false, Ordering::Relaxed);
                        refresh = true;
                    }
                    Ok(MediaCommand::ConfirmSpotify(request)) => {
                        let matches = current(request)
                            && !music::web::is_web(request)
                            && watch.as_mut().is_some_and(|w| {
                                w.confirm_spotify(filter, request).unwrap_or(false)
                            });
                        refresh = true;
                        out.post(Update::Shortcut(key, request, matches));
                    }
                    Ok(MediaCommand::Control(request, action, issued)) => {
                        let site = music::web::is_web(request);
                        let sent = current(request)
                            && if site {
                                web.as_ref()
                                    .is_some_and(|s| s.control(filter, request, action))
                            } else {
                                refresh = true;
                                watch.as_mut().is_some_and(|w| {
                                    w.control(filter, request, action).unwrap_or(false)
                                })
                            };
                        if !sent && matches!(action, Transport::Seek(..)) {
                            out.post(Update::SeekFailed(key, request, issued));
                        } else if !sent && !matches!(action, Transport::Volume(_)) {
                            out.post(Update::Message(barlets::i18n::Key::app_media_unavailable));
                        } else if sent && !site && matches!(action, Transport::Seek(_, _)) {
                            out.post(Update::Progress(
                                key,
                                request,
                                watch.as_ref().and_then(|w| w.timeline_for(request)),
                            ));
                        }
                    }
                    Ok(MediaCommand::Filter(next)) => {
                        key = next;
                        refresh = true;
                        if watch.is_none() {
                            watch = open(callback.clone());
                        }
                    }
                    Ok(MediaCommand::Stop) | Err(_) => break,
                }
            }
        });
        Self {
            cmd,
            binding,
            visible: false,
        }
    }
    pub fn show_timeline(&mut self, visible: bool) {
        if self.visible != visible && self.cmd.send(MediaCommand::Card(visible)).is_ok() {
            self.visible = visible;
        }
    }
    pub fn recheck_position(&self) {
        let _ = self.cmd.send(MediaCommand::Position);
    }
    pub fn check_spotify(&self, revision: u64) -> bool {
        self.cmd
            .send(MediaCommand::ConfirmSpotify(revision))
            .is_ok()
    }
    pub fn control(&self, id: u64, a: Transport) -> Option<std::time::Instant> {
        let issued = std::time::Instant::now();
        self.cmd.send(MediaCommand::Control(id, a, issued)).ok()?;
        Some(issued)
    }
    pub fn filter(&mut self, f: Policy) {
        if self.binding.select(f) {
            let _ = self.cmd.send(MediaCommand::Filter(self.binding));
        }
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        let _ = self.cmd.send(MediaCommand::Stop);
    }
}

/// The keyboard can be enumerated over USB even on firmware which does not
/// export a level. Do not query such a device every minute.
const KEYBOARD_RETRY: u32 = 900;
fn poll_mask(enabled: [bool; 3], keyboard_missed_seconds: Option<u32>) -> [bool; 3] {
    let mut mask = enabled;
    mask[1] &= keyboard_missed_seconds.is_none_or(|s| s >= KEYBOARD_RETRY);
    mask
}
/// The receiver wakes in short windows. Retry only after an actual failed radio read,
/// paced by its own response deadline, with a pause between two groups. Never repeat a
/// cable query, a backoff sample or a successful reading.
fn radio_delay(probed: bool, sample: Sample, retry: u8) -> Option<Duration> {
    if !probed
        || sample.battery.is_some()
        || sample.connection != barlets::devices::Connection::NoLink
        || retry >= 11
    {
        return None;
    }
    Some(Duration::from_millis(if retry == 5 { 2430 } else { 18 }))
}
fn pause_keyboard(sample: Sample) -> bool {
    sample.battery.is_none() && sample.connection != barlets::devices::Connection::NoLink
}
fn should_write(previous: History, current: History) -> bool {
    previous
        .iter()
        .zip(current.iter())
        .any(|(before, after)| match (before, after) {
            (Some(a), Some(b)) => {
                a.percent != b.percent || b.seen.saturating_sub(a.seen) >= 600 || b.seen < a.seen
            }
            _ => before != after,
        })
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Probes {
    pub hid: [bool; 3],
    pub bluetooth: bool,
}
impl Probes {
    fn idle(self) -> bool {
        !self.bluetooth && !self.hid.contains(&true)
    }
    fn identify_only(self, inventory: bool) -> [bool; 3] {
        self.hid.map(|active| inventory && !active)
    }
    pub fn from_settings(cfg: &barlets::storage::Settings) -> Self {
        Self {
            hid: cfg.enabled_devices,
            bluetooth: cfg.bluetooth,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HardwareBinding {
    id: usize,
    probes: Probes,
}
impl HardwareBinding {
    fn new(probes: Probes) -> Self {
        use std::sync::atomic::AtomicUsize;
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            probes,
        }
    }
}

enum HardwareRequest {
    Refresh(HardwareBinding),
    Configure(HardwareBinding),
}
pub struct Hardware {
    cmd: Sender<HardwareRequest>,
    pub binding: HardwareBinding,
}
impl Hardware {
    pub fn start(out: Relay, initial: Probes, mut book: DeviceBook, store: bool) -> Self {
        use std::time::Instant;
        let (cmd, rx) = mpsc::channel();
        let binding = HardwareBinding::new(initial);
        thread::spawn(move || {
            let mut current = binding;
            let mut enabled = initial;
            let mut missed: Option<Instant> = None;
            let mut allow_burst = true;
            let mut inventory = true;
            let mut written = book.history();
            'poll: loop {
                let mask = poll_mask(
                    enabled.hid,
                    missed.map(|at| at.elapsed().as_secs().min(u32::MAX as u64) as u32),
                );
                let burst = allow_burst
                    || book.0[1].sample.connection != barlets::devices::Connection::NoLink;
                allow_burst = false;
                let identify = enabled.identify_only(inventory);
                inventory = false;
                let pending_hid = hardware::Pending::discover(mask, identify);
                let (mut accessories, bluetooth_complete) = if enabled.bluetooth {
                    barlets::devices::bluetooth::read()
                } else {
                    (Vec::new(), true)
                };
                let mut samples = pending_hid.finish();
                if mask[1] {
                    missed = pause_keyboard(samples[1]).then(Instant::now);
                }
                // A scheduled telemetry pass leaves muted devices and a
                // keyboard in backoff alone. An inventory pass replaces them.
                for i in 0..samples.len() {
                    if !mask[i] && !identify[i] {
                        samples[i] = book.0[i].sample;
                    }
                }
                let mut publish = true;
                let mut retry = 0;
                let mut pending = loop {
                    let delay = radio_delay(mask[1] && burst, samples[1], retry);
                    if publish {
                        book.observe(samples, now());
                        let history = book.history();
                        if store
                            && should_write(written, history)
                            && barlets::storage::save("devices", &history).is_ok()
                        {
                            written = history;
                        }
                        // Publish the mouse and headset before any retries. Clone Bluetooth
                        // names only when the radio is missing and a second result is possible.
                        if !out.post(Update::Devices(
                            current,
                            samples,
                            if delay.is_some() {
                                accessories.clone()
                            } else {
                                std::mem::take(&mut accessories)
                            },
                            bluetooth_complete,
                        )) {
                            return;
                        }
                    }
                    if enabled.idle() {
                        match rx.recv() {
                            Ok(req) => break req,
                            Err(_) => return,
                        }
                    }
                    match rx.recv_timeout(delay.unwrap_or(Duration::from_secs(60))) {
                        Ok(req) => break req,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) if delay.is_none() => continue 'poll,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // A new connection, configuration or shutdown can interrupt every pause.
                            let next = hardware::Pending::start([false, true, false]).finish()[1];
                            publish = next != samples[1];
                            samples[1] = next;
                            missed = pause_keyboard(next).then(Instant::now);
                            retry += 1;
                        }
                    }
                };
                // Coalesce bursts of USB plug and power notifications. Only actual refreshes
                // clear the failure backoff. A change to the mouse alone must not wake the keyboard.
                inventory = true;
                let deadline = Instant::now() + Duration::from_millis(650);
                loop {
                    match pending {
                        HardwareRequest::Refresh(next) => {
                            current = next;
                            missed = None;
                            allow_burst = true;
                        }
                        HardwareRequest::Configure(next) => {
                            if enabled.hid[1] != next.probes.hid[1] {
                                missed = None;
                                allow_burst = true;
                            }
                            current = next;
                            enabled = next.probes;
                        }
                    }
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    match rx.recv_timeout(remaining.min(Duration::from_millis(300))) {
                        Ok(v) => pending = v,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                    }
                }
            }
        });
        Self { cmd, binding }
    }
    pub fn configure(&mut self, enabled: Probes) -> bool {
        if self.binding.probes == enabled {
            return false;
        }
        self.binding = HardwareBinding::new(enabled);
        self.cmd
            .send(HardwareRequest::Configure(self.binding))
            .is_ok()
    }
    pub fn refresh(&mut self) -> bool {
        // A delayed periodic pass must not acknowledge a newer manual scan.
        let next = HardwareBinding::new(self.binding.probes);
        if self.cmd.send(HardwareRequest::Refresh(next)).is_err() {
            return false;
        }
        self.binding = next;
        true
    }
}
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The transfer process only exists between pressing Start and a result or cancellation.
/// Cancelling drops the WinHTTP session even if a blocking receive has not timed out yet.
pub struct SpeedJob {
    interrupt: Sender<()>,
    task: Option<thread::JoinHandle<()>>,
}
impl SpeedJob {
    pub fn start(out: Relay, extended: bool) -> Self {
        use barlets::speed::{Event, Failure};
        use std::io::{BufRead, BufReader, Read};
        let (interrupt, events) = mpsc::channel();
        let wake = interrupt.clone();
        let task = thread::spawn(move || {
            let result = (|| {
                let exe = std::env::current_exe()
                    .map_err(|_| Failure::Unavailable)?
                    .with_file_name("barlets-speed.exe");
                let mut child = Command::new(exe)
                    .arg(if extended { "--extended" } else { "--quick" })
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .stdout(Stdio::piped())
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
                    .map_err(|_| Failure::Unavailable)?;
                let Some(pipe) = child.stdout.take() else {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(Failure::Unavailable);
                };
                let quit = Arc::new(AtomicBool::new(false));
                let stop = quit.clone();
                let updates = out.clone();
                let reader = thread::spawn(move || {
                    let result = (|| {
                        // At most 22 requests plus one byte-count signal per 180 ms
                        // for 42 seconds. Bound malformed or runaway output as well.
                        for line in BufReader::new(pipe.take(64 * 1024)).lines().take(512) {
                            let line = line.map_err(|_| Failure::Invalid)?;
                            match serde_json::from_str::<Event>(&line)
                                .map_err(|_| Failure::Invalid)?
                            {
                                Event::Finished(result) => return result,
                                ev => {
                                    if !updates.post(Update::Speed(ev)) {
                                        return Err(Failure::Cancelled);
                                    }
                                }
                            }
                        }
                        Err(Failure::Unavailable)
                    })();
                    stop.store(true, Ordering::Release);
                    let _ = wake.send(());
                    result
                });
                let reason = events.recv_timeout(Duration::from_secs(46));
                let done = quit.load(Ordering::Acquire);
                // EOF or a malformed result may also wake the reader. A broken helper
                // must never hold up cancellation or the window's shutdown.
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::System::Threading::WaitForSingleObject;
                // SAFETY: the parent keeps the child process handle alive through wait().
                if !done || unsafe { WaitForSingleObject(child.as_raw_handle(), 250) } != 0 {
                    let _ = child.kill();
                }
                let _ = child.wait();
                let data = reader.join().unwrap_or(Err(Failure::Unavailable));
                if !done {
                    return Err(if reason.is_err() {
                        Failure::TimedOut
                    } else {
                        Failure::Cancelled
                    });
                }
                data
            })();
            out.post(Update::Speed(Event::Finished(result)));
        });
        Self {
            interrupt,
            task: Some(task),
        }
    }
    pub fn cancel(&self) {
        let _ = self.interrupt.send(());
    }
}
impl Drop for SpeedJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}
#[cfg(test)]
mod player_input_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use barlets::devices::LastReading;
    use barlets::model::Filter;

    #[test]
    fn disabled_hardware_is_identified_without_being_polled() {
        let probes = Probes {
            hid: [false, true, false],
            bluetooth: false,
        };
        assert_eq!(probes.identify_only(true), [true, false, true]);
        assert_eq!(probes.identify_only(false), [false; 3]);
        assert!(!probes.idle());
        let off = Probes {
            hid: [false; 3],
            bluetooth: false,
        };
        assert!(off.idle());
        assert_eq!(off.identify_only(true), [true; 3]);
    }
    #[test]
    fn delayed_hardware_reply_cannot_match_a_restored_selection() {
        let a = Probes {
            hid: [true; 3],
            bluetooth: true,
        };
        let b = Probes {
            bluetooth: false,
            ..a
        };
        let (cmd, _rx) = mpsc::channel();
        let initial = HardwareBinding::new(a);
        let mut h = Hardware {
            cmd,
            binding: initial,
        };
        assert!(!h.configure(a));
        assert!(h.configure(b));
        assert!(h.configure(a));
        assert_ne!(h.binding, initial);
        let last = h.binding;
        assert!(h.refresh());
        assert_ne!(last, h.binding);
    }
    #[test]
    fn unavailable_windows_media_does_not_disable_browser_playback() {
        let (out, rx) = Relay::channel(0);
        let mut policy = Policy::from(Filter::All);
        policy.browser = true;
        let mut media = Media::spawn(out, policy, 0, |_| None);
        let next = || loop {
            match rx.recv_timeout(Duration::from_secs(3)).unwrap() {
                Update::Players(key, _, link) => break (key, link),
                Update::Message(_) | Update::Music(..) => {}
                _ => panic!("unexpected update"),
            }
        };
        assert_eq!(next(), (media.binding, Link::Listening));
        media.filter(Filter::All.into());
        assert_eq!(next(), (media.binding, Link::Off));
        media.filter(policy);
        assert_eq!(next(), (media.binding, Link::Listening));
    }
    #[test]
    fn pausing_on_the_web_keeps_controls_on_the_song_that_was_playing() {
        use barlets::model::Kind;
        let mut desktop = Track {
            source: Some(Kind::Spotify),
            ..Default::default()
        };
        let mut site = Track {
            source: Some(Kind::Browser),
            playing: true,
            ..Default::default()
        };
        assert!(select_site(&desktop, &site, false));
        site.playing = false;
        assert!(select_site(&desktop, &site, true));
        assert!(!select_site(&desktop, &site, false));
        desktop.playing = true;
        assert!(!select_site(&desktop, &site, true));
        site.playing = true;
        assert!(!select_site(&desktop, &site, false));
        assert!(select_site(&Track::default(), &site, false));
    }
    #[test]
    fn changing_filter_republishes_unmodified_tracks_and_invalidates_old_replies() {
        let mut last = None;
        let mut active = MediaBinding::new(Filter::All);
        let mut other = active;
        let song = Track {
            revision: 7,
            title: "Track".into(),
            ..Default::default()
        };
        assert!(announce(&mut last, active, &[&song]));
        assert!(!announce(&mut last, active, &[&song]));
        assert!(active.select(Filter::Spotify));
        assert_ne!(other, active);
        assert!(announce(&mut last, active, &[&song]));
        assert!(!active.select(Filter::Spotify));
        assert!(!announce(&mut last, active, &[&song]));
        assert!(active.select(Filter::All));
        assert_ne!(active, other);
        assert!(announce(&mut last, active, &[&song]));
        other = MediaBinding::new(Filter::All);
        assert_ne!(active, other);
    }
    #[test]
    fn receiver_can_wake_without_a_usb_reconnect() {
        use barlets::devices::Connection::*;
        assert!(!pause_keyboard(Sample::status(NoLink)));
        assert!(pause_keyboard(Sample::status(Usb)));
        assert!(pause_keyboard(Sample::status(Absent)));
    }
    #[test]
    fn native_position_subscription_follows_the_card_once_per_transition() {
        let (cmd, rx) = mpsc::channel();
        let mut media = Media {
            cmd,
            binding: MediaBinding::new(Filter::All),
            visible: false,
        };
        for open in [false, true, true, false, false, true] {
            media.show_timeline(open);
        }
        for expected in [true, false, true] {
            assert!(matches!(rx.try_recv(),Ok(MediaCommand::Card(v)) if v==expected));
        }
        assert!(rx.try_recv().is_err());
    }
    #[test]
    fn timeline_rate_changes_correct_the_player_clock_even_if_position_matches() {
        let line = Timeline {
            at_ms: 1000,
            total_ms: 92000,
            updated_ms: 5300,
            rate_milli: 1000,
            seek: None,
        };
        let next = Timeline {
            rate_milli: 1500,
            ..line
        };
        assert!(correct_browser_time(Some(line), Some(next), true));
        assert!(!correct_browser_time(Some(line), Some(line), true));
    }
    #[test]
    fn rainy_backoff_only_retries_an_awake_radio_plan_and_is_bounded() {
        use barlets::devices::Connection::*;
        for connection in [Usb, Absent, Unavailable, Wireless] {
            assert_eq!(radio_delay(true, Sample::status(connection), 1), None);
        }
        let no = Sample::status(NoLink);
        assert!(radio_delay(false, no, 0).is_none());
        assert!(radio_delay(true, no, 0).is_some());
        assert!(radio_delay(true, no, 5).unwrap() >= Duration::from_secs(2));
        assert!(radio_delay(true, no, 10).is_some());
        assert!(radio_delay(true, no, 11).is_none());
    }
    #[test]
    fn missing_keyboard_has_backoff_and_does_not_suspend_other_devices() {
        assert_eq!(poll_mask([true; 3], Some(120)), [true, false, true]);
        assert_eq!(poll_mask([true; 3], Some(900)), [true; 3]);
        assert_eq!(poll_mask([true, false, true], None), [true, false, true]);
    }
    #[test]
    fn history_is_throttled_but_new_levels_are_saved() {
        let entry = |percent, seen| {
            [
                Some(LastReading {
                    percent,
                    seen,
                    mv: None,
                }),
                None,
                None,
            ]
        };
        let first = entry(20, 1000);
        assert!(should_write([None; 3], first));
        assert!(!should_write(first, entry(20, 1599)));
        assert!(should_write(first, entry(20, 1600)));
        assert!(should_write(first, entry(19, 1001)));
    }
    #[test]
    fn rejected_volume_steps_do_not_raise_global_unavailable_notice() {
        let (out, rx) = Relay::channel(0);
        let media = Media::spawn(out, Filter::All.into(), 0, |_| None);
        loop {
            match rx.recv_timeout(Duration::from_secs(3)).unwrap() {
                Update::Music(key, songs) => {
                    assert_eq!(key, media.binding);
                    assert!(songs.is_empty());
                    break;
                }
                Update::Message(_) | Update::Players(..) => {}
                _ => panic!("unexpected startup update"),
            }
        }
        let stale_web = (1u64 << 63) | 77;
        assert!(media.control(stale_web, Transport::Volume(48)).is_some());
        assert!(media.control(9, Transport::Volume(32)).is_some());
        let seek_at = media
            .control(stale_web, Transport::Seek(1000, 5000))
            .unwrap();
        assert!(media.control(stale_web, Transport::Toggle).is_some());
        match rx.recv_timeout(Duration::from_secs(3)).unwrap() {
            Update::SeekFailed(key, rev, issued) => {
                assert_eq!((key, rev, issued), (media.binding, stale_web, seek_at));
            }
            _ => panic!("expected seek failure without a preceding volume notice"),
        }
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            Update::Message(_)
        ));
        assert!(rx.try_recv().is_err());
    }
}
