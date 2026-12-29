use crate::model::{Filter, Kind};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Track {
    pub source: Option<Kind>,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
    pub revision: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Previous,
    Toggle,
    Next,
}
impl Track {
    pub fn allows(&self, revision: u64, action: Transport) -> bool {
        self.source.is_some()
            && self.revision == revision
            && match action {
                Transport::Previous => self.previous,
                Transport::Toggle => self.toggle,
                Transport::Next => self.next,
            }
    }
}
pub fn clean(s: &str) -> String {
    let mut t = String::new();
    let mut spacing = false;
    for c in s.chars().take(160) {
        if c.is_control() || c.is_whitespace() {
            spacing = true;
            continue;
        }
        if spacing && !t.is_empty() {
            t.push(' ');
        }
        spacing = false;
        t.push(c);
    }
    t
}

use crate::model::{Candidate, choose, kind};
use std::sync::Arc;
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::Result,
};
type Notify = Arc<dyn Fn() + Send + Sync>;
struct Runtime(std::marker::PhantomData<std::rc::Rc<()>>);
impl Runtime {
    fn new() -> Result<Self> {
        // Called only on the dedicated MTA worker. The !Send guard outlives all WinRT objects.
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self(Default::default()))
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}
struct Watched {
    session: Session,
    playback: i64,
    metadata: i64,
    kind: Kind,
}
impl Watched {
    fn new(session: Session, signal: Notify) -> Result<Self> {
        let kind = kind(&session.SourceAppUserModelId()?.to_string_lossy());
        let notify = signal.clone();
        let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            notify();
            Ok(())
        }))?;
        let metadata = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            signal();
            Ok(())
        }));
        match metadata {
            Ok(metadata) => Ok(Self {
                session,
                playback,
                metadata,
                kind,
            }),
            Err(err) => {
                let _ = session.RemovePlaybackInfoChanged(playback);
                Err(err)
            }
        }
    }
}
impl Drop for Watched {
    fn drop(&mut self) {
        let _ = self.session.RemovePlaybackInfoChanged(self.playback);
        let _ = self.session.RemoveMediaPropertiesChanged(self.metadata);
    }
}

pub struct Watch {
    mgr: Manager,
    changed: i64,
    current: i64,
    notify: Notify,
    items: Vec<Watched>,
    active: Option<Session>,
    last: Track,
    _runtime: Runtime,
}
impl Watch {
    pub fn new(notify: Notify) -> Result<Self> {
        let runtime = Runtime::new()?;
        let mgr = Manager::RequestAsync()?.join()?;
        let call = notify.clone();
        let changed = mgr.SessionsChanged(&TypedEventHandler::new(move |_, _| {
            call();
            Ok(())
        }))?;
        let call = notify.clone();
        let current = mgr.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            call();
            Ok(())
        }));
        let current = match current {
            Ok(token) => token,
            Err(e) => {
                let _ = mgr.RemoveSessionsChanged(changed);
                return Err(e);
            }
        };
        Ok(Self {
            mgr,
            changed,
            current,
            notify,
            items: Vec::new(),
            active: None,
            last: Track::default(),
            _runtime: runtime,
        })
    }
    fn select(&mut self, filter: Filter) -> Result<(Option<Session>, Track)> {
        let list = self.mgr.GetSessions()?;
        let current = self.mgr.GetCurrentSession().ok();
        let mut old = std::mem::take(&mut self.items);
        let mut choices = Vec::new();
        for index in 0..list.Size()?.min(128) {
            let Ok(session) = list.GetAt(index) else {
                continue;
            };
            let Ok(info) = session.GetPlaybackInfo() else {
                continue;
            };
            let item = if let Some(i) = old.iter().position(|w| w.session == session) {
                old.swap_remove(i)
            } else if let Ok(w) = Watched::new(session, self.notify.clone()) {
                w
            } else {
                continue;
            };
            choices.push(Candidate {
                kind: item.kind,
                playing: info.PlaybackStatus()? == Status::Playing,
                current: current.as_ref() == Some(&item.session),
            });
            self.items.push(item);
        }
        let Some(i) = choose(filter, &choices) else {
            return Ok((None, Track::default()));
        };
        let selected = &self.items[i];
        let session = &selected.session;
        let props = session.TryGetMediaPropertiesAsync()?.join()?;
        let controls = session.GetPlaybackInfo()?.Controls()?;
        Ok((
            Some(session.clone()),
            Track {
                source: Some(selected.kind),
                title: clean(&props.Title()?.to_string_lossy()),
                artist: clean(&props.Artist()?.to_string_lossy()),
                playing: choices[i].playing,
                toggle: controls.IsPlayPauseToggleEnabled()?,
                previous: controls.IsPreviousEnabled()?,
                next: controls.IsNextEnabled()?,
                revision: 0,
            },
        ))
    }
    pub fn refresh(&mut self, filter: Filter) -> Result<Track> {
        let (active, mut track) = self.select(filter)?;
        track.revision = self.last.revision;
        if active != self.active || track != self.last {
            track.revision = track.revision.wrapping_add(1);
        }
        self.active = active;
        self.last = track.clone();
        Ok(track)
    }
    pub fn control(&mut self, filter: Filter, revision: u64, action: Transport) -> Result<bool> {
        if !self.refresh(filter)?.allows(revision, action) {
            return Ok(false);
        }
        let Some(s) = self.active.as_ref() else {
            return Ok(false);
        };
        match action {
            Transport::Previous => s.TrySkipPreviousAsync()?.join(),
            Transport::Toggle => s.TryTogglePlayPauseAsync()?.join(),
            Transport::Next => s.TrySkipNextAsync()?.join(),
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.mgr.RemoveCurrentSessionChanged(self.current);
        let _ = self.mgr.RemoveSessionsChanged(self.changed);
    }
}

#[test]
#[ignore = "reads the active Windows session list, without sending controls"]
fn live_media_probe() {
    let mut w = Watch::new(Arc::new(|| {})).unwrap();
    for f in [
        Filter::All,
        Filter::Spotify,
        Filter::NoBrowsers,
        Filter::Browsers,
    ] {
        let t = w.refresh(f).unwrap();
        println!(
            "{f:?}: source={:?} playing={} metadata={} supports_play_pause={}",
            t.source,
            t.playing,
            !t.title.is_empty(),
            t.toggle
        );
        if f == Filter::Spotify {
            assert!(matches!(t.source, None | Some(Kind::Spotify)))
        }
    }
    for i in &w.items {
        println!("session kind {:?}", i.kind);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn can_only_control_unchanged_supported_sessions() {
        let mut t = Track {
            revision: 12,
            source: Some(Kind::Spotify),
            toggle: true,
            ..Default::default()
        };
        assert!(t.allows(12, Transport::Toggle));
        assert!(!t.allows(13, Transport::Toggle));
        assert!(!t.allows(12, Transport::Next));
        t.source = None;
        assert!(!t.allows(12, Transport::Toggle));
    }
    #[test]
    fn metadata_is_bounded_and_cannot_break_layout() {
        assert_eq!(clean("  Song \n   Name\t"), "Song Name");
        assert_eq!(clean(&"界".repeat(300)).chars().count(), 160);
    }
}
