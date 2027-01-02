//! One on-demand transfer at a time. No clipboard monitor, saved URL history,
//! resident fetcher, credentials or background network polling.
mod audio;
pub mod edit;
pub mod external;
mod file;
pub mod folder;
pub mod history;
mod hls;
pub mod install;
mod mux;
mod net;
mod page;
mod pictures;
mod platforms;
pub mod proxy;
mod quality;
pub mod queue;
mod sites;
mod social;
mod telegram;
mod transfer;
pub use quality::Quality;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
pub use transfer::run;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Invalid,
    EngineMissing,
    NoLink,
    Proxy,
    Unsafe,
    Network,
    Timeout,
    Missing,
    Blocked,
    Unsupported,
    TooLarge,
    Incomplete,
    Cancelled,
    Disk,
    Folder,
    Busy,
}
impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::Invalid => crate::tr!(dl_invalid),
            Self::EngineMissing => crate::tr!(dl_engine_missing),
            Self::NoLink => crate::tr!(dl_direct_link),
            Self::Proxy => crate::tr!(dl_proxy_fail),
            Self::Unsafe => crate::tr!(dl_unsafe),
            Self::Network => crate::tr!(dl_offline),
            Self::Timeout => crate::tr!(dl_timeout),
            Self::Missing => crate::tr!(dl_missing),
            Self::Blocked => crate::tr!(dl_blocked),
            Self::Unsupported => crate::tr!(dl_unsupported),
            Self::TooLarge => crate::tr!(dl_too_large),
            Self::Incomplete => crate::tr!(dl_incomplete),
            Self::Cancelled => crate::tr!(dl_stopped),
            Self::Disk => crate::tr!(dl_disk),
            Self::Folder => crate::tr!(dl_folder),
            Self::Busy => crate::tr!(dl_busy),
        }
    }
}
#[derive(Debug, Default, PartialEq, Eq)]
struct Page {
    title: String,
    poster: Option<String>,
    items: Vec<String>,
}

#[derive(Default)]
pub struct Control {
    proxy: Option<proxy::Proxy>,
    quality: Quality,
    cancel: AtomicBool,
    paused: AtomicBool,
    lock: Mutex<()>,
    resume: Condvar,
}
impl Control {
    /// Captured once when a job is created; later composer edits cannot change it.
    pub fn with_quality(mut self, quality: Quality) -> Self {
        self.quality = quality;
        self
    }
    pub fn for_proxy(text: &str) -> Result<Self, Error> {
        let proxy = if text.is_empty() {
            None
        } else {
            Some(proxy::Proxy::parse(text).map_err(|_| Error::Proxy)?)
        };
        Ok(Self {
            proxy,
            ..Default::default()
        })
    }
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Release);
        self.pause(false);
    }
    pub fn pause(&self, paused: bool) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        self.paused.store(
            paused && !self.cancel.load(Ordering::Acquire),
            Ordering::Release,
        );
        if !paused {
            self.resume.notify_all()
        }
    }
    fn check(&self) -> Result<(), Error> {
        if self.paused.load(Ordering::Acquire) {
            let lock = self.lock.lock().unwrap_or_else(|e| e.into_inner());
            drop(
                self.resume
                    .wait_while(lock, |_| self.paused.load(Ordering::Acquire))
                    .unwrap_or_else(|e| e.into_inner()),
            );
        }
        if self.cancel.load(Ordering::Acquire) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}
pub fn validate(input: &str) -> Result<String, Error> {
    match net::normalize(input.trim()) {
        Err(Error::Unsupported) => Err(Error::Invalid),
        other => other,
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Idle,
    Resolving,
    Receiving,
    Paused,
    Stopping,
    Done,
    Failed(Error),
}
impl Stage {
    pub fn active(self) -> bool {
        matches!(
            self,
            Self::Resolving | Self::Receiving | Self::Paused | Self::Stopping
        )
    }
}
#[derive(Clone, Copy, Default, Debug)]
pub struct Progress {
    pub bytes: u64,
    pub total: Option<u64>,
    pub rate: u64,
    /// For multi-file and segmented downloads, weight completed items and
    /// the known fraction of the item currently transferring.
    pub fraction: Option<f32>,
    pub index: usize,
    pub count: usize,
}
/// In-memory cursor for the current gallery. Release the media URLs on
/// completion, on a new link, or when the user explicitly clears the card.
#[derive(Clone)]
pub struct Album {
    page: Arc<Page>,
    saved: usize,
    bytes: u64,
}
impl Album {
    fn progress(&self) -> Progress {
        Progress {
            count: self.page.items.len(),
            index: self.saved + 1,
            bytes: self.bytes,
            fraction: Some(self.saved as f32 / self.page.items.len() as f32),
            ..Default::default()
        }
    }
}
pub enum Event {
    Joining,
    Album(Album),
    Item {
        name: String,
        size: Option<u64>,
        index: usize,
        count: usize,
    },
    Artwork(Arc<Vec<u8>>),
    Progress(Progress),
    Saved(PathBuf, u64),
    Finished(Result<(), Error>),
}
#[derive(Default)]
pub struct State {
    pub link: edit::Line,
    pub stage: Stage,
    pub progress: Progress,
    pub name: String,
    pub file: Option<PathBuf>,
    pub file_size: u64,
    pub joining: bool,
    pub cover: Option<Arc<Vec<u8>>>,
    pub saved: usize,
    pub unread: bool,
    album: Option<Album>,
    pub folder_busy: bool,
    pub error: Option<Error>,
}
impl State {
    pub fn remaining(&self) -> Option<Album> {
        self.album
            .as_ref()
            .filter(|a| a.saved > 0 && a.saved < a.page.items.len())
            .cloned()
    }
    pub fn can_prefill(&self) -> bool {
        !self.folder_busy
            && !self.stage.active()
            && !self
                .album
                .as_ref()
                .is_some_and(|a| a.saved > 0 && a.saved < a.page.items.len())
    }

    /// Called only on the explicit Downloads hotkey. Stage the complete value
    /// before replacing anything, even the selection or a completed result.
    pub fn prefill_link(&mut self, input: &str) -> bool {
        if !self.can_prefill() {
            return false;
        }
        let text = input.trim();
        if text.len() > edit::LIMIT
            || text.chars().any(char::is_whitespace)
            || validate(text).is_err()
        {
            return false;
        }
        let mut link = edit::Line::default();
        if !link.replace(text) {
            return false;
        }
        *self = Self {
            link,
            ..Default::default()
        };
        true
    }

    pub fn edited(&mut self) {
        if matches!(self.stage, Stage::Failed(_)) {
            *self = Self {
                link: std::mem::take(&mut self.link),
                ..Default::default()
            };
        }
        self.error = None;
    }
    pub fn begin(&mut self) {
        if let Some(album) = self.remaining() {
            self.progress = album.progress();
            self.stage = Stage::Resolving;
            self.unread = false;
            self.error = None;
            self.name.clear();
            return;
        }
        *self = Self {
            link: std::mem::take(&mut self.link),
            stage: Stage::Resolving,
            ..Default::default()
        };
    }
    pub fn reset(&mut self) {
        if !self.stage.active() && !self.folder_busy {
            *self = Self::default();
        }
    }
    pub fn accept(&mut self, event: Event, visible: bool) {
        if self.stage == Stage::Done
            && let Event::Artwork(bytes) = &event
        {
            self.cover = Some(bytes.clone());
            return;
        }
        if !self.stage.active() {
            return;
        }
        match event {
            Event::Joining => {
                self.joining = true;
                self.progress.rate = 0;
            }
            Event::Album(plan) => self.album = Some(plan),
            Event::Item {
                name,
                size,
                index,
                count,
            } => {
                self.name = name;
                if self.stage == Stage::Resolving {
                    self.stage = Stage::Receiving;
                }
                self.progress.index = index;
                self.progress.count = count;
                if count == 1 {
                    self.progress.total = size
                }
            }
            Event::Artwork(bytes) => self.cover = Some(bytes),
            Event::Progress(p) => self.progress = p,
            Event::Saved(path, size) => {
                self.file_size = size;
                self.saved += 1;
                if let Some(a) = self.album.as_mut() {
                    a.saved = self.saved;
                    a.bytes = self.progress.bytes;
                }
                self.name = basename(&path);
                self.file = Some(path);
            }
            Event::Finished(result) => {
                self.unread = !visible;
                self.stage = match result {
                    Ok(()) if self.saved > 0 && self.remaining().is_none() => {
                        self.progress.fraction = Some(1.);
                        if self.joining {
                            self.progress.bytes = self.file_size;
                            self.progress.total = Some(self.file_size);
                        }
                        self.link = Default::default();
                        Stage::Done
                    }
                    Ok(()) => Stage::Failed(Error::Incomplete),
                    Err(e) => Stage::Failed(e),
                };
                if self.stage == Stage::Done || self.saved == 0 {
                    self.album = None;
                }
                self.progress.rate = 0;
            }
        }
    }
}
pub fn basename(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closing_menu_preserves_work_and_completion_requires_a_published_file() {
        let mut s = State::default();
        s.begin();
        s.accept(
            Event::Item {
                name: "day.mp4".into(),
                size: Some(384),
                index: 1,
                count: 1,
            },
            true,
        );
        s.reset();
        assert_eq!(s.stage, Stage::Receiving);
        s.accept(Event::Finished(Ok(())), false);
        assert!(s.unread);
        assert_eq!(s.stage, Stage::Failed(Error::Incomplete));
        s.begin();
        s.accept(Event::Saved("summer (1).mp4".into(), 8032), false);
        s.accept(Event::Finished(Ok(())), false);
        s.accept(Event::Finished(Err(Error::Network)), false);
        assert!(s.unread);
        assert_eq!(s.name, "summer (1).mp4");
        assert_eq!(s.stage, Stage::Done);
    }
    #[test]
    fn hotkey_prefills_just_one_link_without_starting_or_overwriting_a_transfer() {
        let mut state = State::default();
        assert!(state.link.replace("old draft"));
        state.link.point(3, false);
        for bad in [
            "",
            "  ",
            "user notes",
            "Visit https://example.org/a",
            "file:///test",
            "https://u:pass@example.org",
            "https://example.org/1 https://example.org/2",
            "https://example.org/1\nhttps://example.org/2",
            "https://example.org/1\tmore",
            "javascript:alert(1)",
            "https://",
            "https://example.org/#a\u{202e}b",
        ] {
            assert!(!state.prefill_link(bad), "{bad}");
            assert_eq!(state.link.value(), "old draft");
            assert_eq!(state.link.caret(), 3);
            assert_eq!(state.error, None);
        }
        assert!(!state.prefill_link(&format!("https://example.org/{}", "a".repeat(edit::LIMIT))));
        let url = "https://example.org/caf%C3%A9?v=1&size=2#chapter";
        assert!(state.prefill_link(&format!("  {url}\r\n")));
        assert_eq!(state.link.value(), url);
        assert_eq!(state.link.caret(), url.len());
        assert_eq!(state.stage, Stage::Idle);
        let next = "http://example.org/2";
        for stage in [
            Stage::Resolving,
            Stage::Receiving,
            Stage::Paused,
            Stage::Stopping,
        ] {
            state.stage = stage;
            assert!(!state.prefill_link(next));
            assert_eq!(state.stage, stage);
            assert_eq!(state.link.value(), url);
        }
        state.stage = Stage::Done;
        state.file = Some("old.mp4".into());
        state.folder_busy = true;
        assert!(!state.prefill_link(next));
        state.folder_busy = false;
        assert!(!state.prefill_link("not a link"));
        assert!(state.file.is_some());
        assert!(state.prefill_link(next));
        assert_eq!(state.link.value(), next);
        assert!(state.file.is_none());
        assert_eq!(state.stage, Stage::Idle);
    }
    #[test]
    fn cancelling_a_paused_job_wakes_it_and_prevents_reuse() {
        let control = Arc::new(Control::default());
        control.pause(true);
        let c = control.clone();
        let worker = std::thread::spawn(move || c.check());
        control.stop();
        assert_eq!(worker.join().unwrap(), Err(Error::Cancelled));
        control.pause(true);
        assert_eq!(control.check(), Err(Error::Cancelled));
    }
}
