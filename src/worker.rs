//! Blocking sources and explicit imports, never run in a window callback.
use barlets::{
    devices::{Reading, Receiver},
    media::{Selection, Track, Transport, Watch},
    model::Filter,
};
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
    Battery(Option<Reading>),
    Music(Track),
    Message(&'static str),
    Refreshed(bool),
    Favorite(Selection, Option<i32>),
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
    fn post(&self, event: Update) -> bool {
        // Only a wake-up crosses the window boundary. No memory address is sent to Win32.
        self.tx.send(event).is_ok() && unsafe { PostMessageW(self.hwnd as _, WAKE, 0, 0) != 0 }
    }
    pub fn favorite(&self, request: Selection) {
        let relay = self.clone();
        thread::spawn(move || {
            let code = save_song(&request);
            relay.post(Update::Favorite(request, code));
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
enum MediaCommand {
    Changed,
    Filter(Filter),
    Control(u64, Transport),
    Stop,
}
pub struct Media {
    cmd: Sender<MediaCommand>,
}
impl Media {
    pub fn start(out: Relay, initial: Filter) -> Self {
        let (cmd, rx) = mpsc::channel();
        let signal = cmd.clone();
        thread::spawn(move || {
            let queued = Arc::new(AtomicBool::new(false));
            let pending = queued.clone();
            let callback = Arc::new(move || {
                if !pending.swap(true, Ordering::Relaxed) {
                    let _ = signal.send(MediaCommand::Changed);
                }
            });
            let Ok(mut watch) = Watch::new(callback) else {
                out.post(Update::Message("Нет доступа к медиасессиям"));
                return;
            };
            let mut filter = initial;
            let mut previous = None;
            loop {
                let track = watch.refresh(filter).unwrap_or_default();
                if previous.as_ref() != Some(&track) {
                    previous = Some(track.clone());
                    if !out.post(Update::Music(track)) {
                        break;
                    }
                }
                match rx.recv() {
                    Ok(MediaCommand::Changed) => queued.store(false, Ordering::Relaxed),
                    Ok(MediaCommand::Control(revision, action)) => {
                        if !watch.control(filter, revision, action).unwrap_or(false) {
                            out.post(Update::Message("Источник сменился или команда недоступна"));
                        }
                    }
                    Ok(MediaCommand::Filter(next)) => filter = next,
                    Ok(MediaCommand::Stop) | Err(_) => break,
                }
            }
        });
        Self { cmd }
    }
    pub fn control(&self, id: u64, a: Transport) {
        let _ = self.cmd.send(MediaCommand::Control(id, a));
    }
    pub fn filter(&self, f: Filter) {
        let _ = self.cmd.send(MediaCommand::Filter(f));
    }
}
impl Drop for Media {
    fn drop(&mut self) {
        let _ = self.cmd.send(MediaCommand::Stop);
    }
}

pub struct Mouse {
    cmd: Sender<()>,
}
impl Mouse {
    pub fn start(out: Relay) -> Self {
        let (cmd, rx) = mpsc::channel();
        thread::spawn(move || {
            loop {
                let result = Receiver::find().and_then(|r| r.read()).ok();
                if !out.post(Update::Battery(result)) {
                    break;
                }
                match rx.recv_timeout(Duration::from_secs(60)) {
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Ok(()) => {
                        thread::sleep(Duration::from_millis(350));
                        while rx.try_recv().is_ok() {}
                    }
                    _ => {}
                }
            }
        });
        Self { cmd }
    }
    pub fn refresh(&self) {
        let _ = self.cmd.send(());
    }
}
