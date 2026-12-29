//! Blocking sources and explicit imports, never run in a window callback.
mod browser;
mod mixer;
use barlets::{
    devices::{DeviceBook, History, Sample, poll_devices},
    media::{Selection, Timeline, Track, Transport, Watch},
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
use windows_sys::Win32::{
    System::Threading::CREATE_NO_WINDOW,
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub const WAKE: u32 = WM_APP + 10;
pub enum Update {
    Devices(
        Probes,
        [Sample; 3],
        Vec<barlets::devices::bluetooth::Accessory>,
    ),
    Speed(barlets::speed::Event),
    Mixer(usize, u64, barlets::mixer::Snapshot, bool),
    Outputs(
        usize,
        u64,
        barlets::mixer::Outputs,
        Option<barlets::mixer::SwitchResult>,
    ),
    Music(MediaBinding, Track, Option<Timeline>),
    Players(MediaBinding, music::Sources, Link),
    Inventory(music::Inventory),
    WebFailure(MediaBinding, u64),
    Progress(MediaBinding, u64, Option<Timeline>),
    Message(&'static str),
    Refreshed(bool),
    Release(crate::updater::Task, barlets::updates::Reply),
    Discovered(Vec<&'static str>, [bool; 2]),
    Favorite(Selection, Option<i32>),
    DesktopFavorite(crate::spotify::local::Reply),
    SpotifyAccount(bool, Option<i32>),
    DetectedShortcut(usize, Option<barlets::shortcut::Chord>),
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
    pub fn discover_players(&self) {
        let relay = self.clone();
        let _ = thread::Builder::new()
            .name("music-list".into())
            .spawn(move || {
                relay.post(Update::Inventory(music::detect()));
            });
    }
    pub fn detect_spotify_key(&self, epoch: usize) {
        let relay = self.clone();
        thread::spawn(move || {
            relay.post(Update::DetectedShortcut(epoch, crate::spotify::discover()));
        });
    }
    pub fn account(&self, client: Option<String>) {
        let relay = self.clone();
        thread::spawn(move || {
            let login = client.is_some();
            let code = std::env::current_exe().ok().and_then(|path| {
                let mut cmd = Command::new(path.with_file_name("barlets-spotify.exe"));
                if let Some(id) = client {
                    cmd.args(["connect", id.as_str()]);
                } else {
                    cmd.arg("disconnect");
                }
                cmd.stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .ok()?
                    .code()
            });
            relay.post(Update::SpotifyAccount(login, code));
        });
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
                outcome: crate::spotify::local::Outcome::Unavailable,
            }));
        }
    }
    pub fn favorite(&self, request: Selection) {
        let relay = self.clone();
        thread::spawn(move || {
            let code = save_song(&request);
            relay.post(Update::Favorite(request, code));
        });
    }
    pub fn discover(&self) {
        let relay = self.clone();
        thread::spawn(move || {
            relay.post(Update::Discovered(
                barlets::sources::detect(),
                barlets::sources::automatic(),
            ));
        });
    }
    pub fn refresh(&self, providers: Vec<&'static str>) {
        let relay = self.clone();
        thread::spawn(move || {
            // Sequential helpers keep the CLI memory peaks from overlapping.
            let mut ok = true;
            for provider in providers {
                ok &= std::env::current_exe()
                    .ok()
                    .and_then(|path| {
                        Command::new(path.with_file_name("barlets-feed.exe"))
                            .args(["--refresh", provider])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .creation_flags(CREATE_NO_WINDOW)
                            .status()
                            .ok()
                    })
                    .is_some_and(|s| s.success());
            }
            relay.post(Update::Refreshed(ok));
        });
    }
}
fn save_song(request: &Selection) -> Option<i32> {
    let program = std::env::current_exe()
        .ok()?
        .with_file_name("barlets-spotify.exe");
    let mut child = Command::new(program)
        .arg("save")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    // Close stdin before waiting for the helper to finish parsing the bounded payload.
    let sent = child
        .stdin
        .take()
        .is_some_and(|stdin| serde_json::to_writer(stdin, request).is_ok());
    let result = child.wait().ok()?;
    if sent { result.code() } else { None }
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
// Switching filters clears the UI selection. Publish again even when two filters
// select the same track, and reject events queued by the previous worker.
fn announce(
    previous: &mut Option<(MediaBinding, Track)>,
    binding: MediaBinding,
    track: &Track,
) -> bool {
    if previous
        .as_ref()
        .is_some_and(|(key, last)| *key == binding && last == track)
    {
        return false;
    }
    *previous = Some((binding, track.clone()));
    true
}
fn select_site(native: &Track, web: &Track, was_site: bool) -> bool {
    // Keep a paused web track selectable if the desktop app was already idle.
    native.source.is_none() || (!native.playing && (web.playing || was_site))
}
fn correct_browser_time(before: Option<Timeline>, next: Option<Timeline>, playing: bool) -> bool {
    match (before, next) {
        (Some(a), Some(b)) => {
            a.total_ms != b.total_ms
                || a.seek != b.seek
                || a.elapsed(b.updated_ms, playing).abs_diff(b.at_ms)
                    > if playing { 1250 } else { 0 }
        }
        _ => before != next,
    }
}
enum MediaCommand {
    Web,
    Position,
    Changed,
    Filter(MediaBinding),
    Control(u64, Transport),
    ConfirmSpotify(u64),
    Stop,
}
pub struct Media {
    pub binding: MediaBinding,
    cmd: Sender<MediaCommand>,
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
                out.post(Update::Message("Нет доступа к медиасессиям"));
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
            let mut key = binding;
            let mut previous = None;
            let mut devices = None;
            let mut refresh = true;
            let mut native = Track::default();
            let mut old_line: Option<Timeline> = None;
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
                        .and_then(|w| w.refresh(filter).ok())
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
                let was_site = previous
                    .as_ref()
                    .is_some_and(|(k, t): &(MediaBinding, Track)| {
                        *k == key && music::web::is_web(t.revision)
                    });
                let song = state
                    .song
                    .filter(|(t, _)| select_site(&native, t, was_site));
                let site = song.is_some();
                let (track, position_web) = song.unwrap_or_else(|| (native.clone(), None));
                let revision = track.revision;
                if site && state.failed == Some(revision) {
                    out.post(Update::WebFailure(key, revision));
                }
                if announce(&mut previous, key, &track) {
                    let line = if site {
                        if let Some(w) = &mut watch {
                            w.stop_position();
                        }
                        position_web
                    } else {
                        watch.as_mut().and_then(|w| {
                            w.watch_position(position.clone());
                            w.timeline()
                        })
                    };
                    old_line = line;
                    if !out.post(Update::Music(key, track, line)) {
                        break;
                    }
                } else if site && correct_browser_time(old_line, position_web, track.playing) {
                    old_line = position_web;
                    if !out.post(Update::Progress(key, revision, position_web)) {
                        break;
                    }
                }
                let next = loop {
                    match rx.recv() {
                        Ok(MediaCommand::Position) => {
                            moving.store(false, Ordering::Relaxed);
                            if !site
                                && !out.post(Update::Progress(
                                    key,
                                    revision,
                                    watch.as_ref().and_then(Watch::timeline),
                                ))
                            {
                                break 'sessions;
                            }
                        }
                        other => break other,
                    }
                };
                match next {
                    Ok(MediaCommand::Position) => unreachable!(),
                    Ok(MediaCommand::Web) => {
                        browser_pending.store(false, Ordering::Relaxed);
                    }
                    Ok(MediaCommand::Changed) => {
                        queued.store(false, Ordering::Relaxed);
                        refresh = true;
                    }
                    Ok(MediaCommand::ConfirmSpotify(request)) => {
                        let matches = !site
                            && request == revision
                            && watch
                                .as_mut()
                                .and_then(|w| w.refresh(filter).ok())
                                .is_some_and(|t| t.revision == request && t.can_select());
                        refresh = true;
                        out.post(Update::Shortcut(key, request, matches));
                    }
                    Ok(MediaCommand::Control(request, action)) => {
                        let sent = request == revision
                            && if site {
                                web.as_ref()
                                    .is_some_and(|s| s.control(filter, request, action))
                            } else {
                                refresh = true;
                                watch.as_mut().is_some_and(|w| {
                                    w.control(filter, request, action).unwrap_or(false)
                                })
                            };
                        if !sent {
                            out.post(Update::Message("Источник сменился или команда недоступна"));
                        } else if !site && matches!(action, Transport::Seek(_, _)) {
                            out.post(Update::Progress(
                                key,
                                request,
                                watch.as_ref().and_then(Watch::timeline),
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
        Self { cmd, binding }
    }
    pub fn check_spotify(&self, revision: u64) -> bool {
        self.cmd
            .send(MediaCommand::ConfirmSpotify(revision))
            .is_ok()
    }
    pub fn control(&self, id: u64, a: Transport) {
        let _ = self.cmd.send(MediaCommand::Control(id, a));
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
/// cable query, a backoff sample, a successful reading or a request in energy-saving mode.
fn radio_delay(probed: bool, sample: Sample, retry: u8, eco: bool) -> Option<Duration> {
    if !probed
        || eco
        || sample.battery.is_some()
        || sample.connection != barlets::devices::Connection::NoLink
        || retry >= 11
    {
        return None;
    }
    Some(Duration::from_millis(if retry == 5 { 2430 } else { 18 }))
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
    pub fn from_settings(cfg: &barlets::storage::Settings) -> Self {
        Self {
            hid: cfg.enabled_devices,
            bluetooth: cfg.bluetooth,
        }
    }
}
enum HardwareRequest {
    Refresh,
    Configure(Probes, bool),
}
pub struct Hardware {
    cmd: Sender<HardwareRequest>,
    enabled: Probes,
    eco: bool,
}
impl Hardware {
    pub fn start(
        out: Relay,
        initial: Probes,
        economy: bool,
        mut book: DeviceBook,
        store: bool,
    ) -> Self {
        use std::time::Instant;
        let (cmd, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut enabled = initial;
            let mut eco = economy;
            let mut missed: Option<Instant> = None;
            let mut written = book.history();
            'poll: loop {
                let mask = poll_mask(
                    enabled.hid,
                    missed.map(|at| at.elapsed().as_secs().min(u32::MAX as u64) as u32),
                );
                let mut samples = poll_devices(mask);
                if mask[1] {
                    missed = samples[1].battery.is_none().then(Instant::now);
                } else if enabled.hid[1] {
                    samples[1] = book.0[1].sample;
                }
                let mut accessories = if enabled.bluetooth {
                    barlets::devices::bluetooth::read()
                } else {
                    Vec::new()
                };
                let mut publish = true;
                let mut retry = 0;
                let mut pending = loop {
                    let delay = radio_delay(mask[1], samples[1], retry, eco);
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
                            enabled,
                            samples,
                            if delay.is_some() {
                                accessories.clone()
                            } else {
                                std::mem::take(&mut accessories)
                            },
                        )) {
                            return;
                        }
                    }
                    match rx.recv_timeout(delay.unwrap_or(Duration::from_secs(if eco {
                        180
                    } else {
                        60
                    }))) {
                        Ok(req) => break req,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) if delay.is_none() => continue 'poll,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // A new connection, configuration or shutdown can interrupt every pause.
                            let next = poll_devices([false, true, false])[1];
                            publish = next != samples[1];
                            samples[1] = next;
                            missed = next.battery.is_none().then(Instant::now);
                            retry += 1;
                        }
                    }
                };
                // Coalesce bursts of USB plug and power notifications. Only actual refreshes
                // clear the failure backoff. A change to the mouse alone must not wake the keyboard.
                loop {
                    match pending {
                        HardwareRequest::Refresh => missed = None,
                        HardwareRequest::Configure(next, value) => {
                            if enabled.hid[1] != next.hid[1] {
                                missed = None
                            }
                            enabled = next;
                            eco = value;
                        }
                    }
                    match rx.recv_timeout(Duration::from_millis(300)) {
                        Ok(v) => pending = v,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(mpsc::RecvTimeoutError::Timeout) => break,
                    }
                }
            }
        });
        Self {
            cmd,
            enabled: initial,
            eco: economy,
        }
    }
    pub fn configure(&mut self, enabled: Probes, eco: bool) {
        if self.enabled != enabled || self.eco != eco {
            self.enabled = enabled;
            self.eco = eco;
            let _ = self.cmd.send(HardwareRequest::Configure(enabled, eco));
        }
    }
    pub fn refresh(&self) {
        let _ = self.cmd.send(HardwareRequest::Refresh);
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
mod tests {
    use super::*;
    use barlets::devices::LastReading;
    use barlets::model::Filter;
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
        assert!(announce(&mut last, active, &song));
        assert!(!announce(&mut last, active, &song));
        assert!(active.select(Filter::Spotify));
        assert_ne!(other, active);
        assert!(announce(&mut last, active, &song));
        assert!(!active.select(Filter::Spotify));
        assert!(!announce(&mut last, active, &song));
        assert!(active.select(Filter::All));
        assert_ne!(active, other);
        assert!(announce(&mut last, active, &song));
        other = MediaBinding::new(Filter::All);
        assert_ne!(active, other);
    }
    #[test]
    fn rainy_backoff_only_retries_an_awake_radio_plan_and_is_bounded() {
        use barlets::devices::Connection::*;
        for connection in [Usb, Absent, Unavailable, Wireless] {
            assert_eq!(
                radio_delay(true, Sample::status(connection), 1, false),
                None
            );
        }
        let no = Sample::status(NoLink);
        assert!(radio_delay(false, no, 0, false).is_none());
        assert!(radio_delay(true, no, 0, true).is_none());
        assert!(radio_delay(true, no, 0, false).is_some());
        assert!(radio_delay(true, no, 5, false).unwrap() >= Duration::from_secs(2));
        assert!(radio_delay(true, no, 10, false).is_some());
        assert!(radio_delay(true, no, 11, false).is_none());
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
}
