use crate::{
    model::Kind,
    music::{self, Player, Policy, Source, Sources},
};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Track {
    pub source: Option<Kind>,
    pub name: &'static str,
    pub cover: Option<Arc<Vec<u8>>>,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub previous: bool,
    pub toggle: bool,
    pub seekable: bool,
    pub next: bool,
    pub revision: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Previous,
    Toggle,
    Next,
    Seek(i64, i64),
}
/// The optional save adapter receives only these fields over a pipe, never the cover or session.
#[derive(serde::Serialize)]
pub struct Selection {
    title: String,
    artist: String,
}
impl Selection {
    /// UIA exposes the title followed by the artist links in the player region.
    /// Require both fields, preserving order and punctuation. Never accept a
    /// prefix of a long title or an album version with the same artist.
    pub fn matches_links(&self, links: &[String]) -> bool {
        let Some((title, artists)) = links.split_first() else {
            return false;
        };
        let same = |full: &str, shown: &str| {
            full.chars().count() < 160 && !shown.is_empty() && clean(full) == shown
        };
        !artists.is_empty() && same(title, &self.title) && same(&artists.join(", "), &self.artist)
    }
    pub fn matches(&self, track: &Track) -> bool {
        track.can_select() && self.title == track.title && self.artist == track.artist
    }
}
impl Track {
    /// Artwork can arrive separately without changing the target of a click.
    pub(crate) fn same_transport(&self, other: &Self) -> bool {
        self.source == other.source
            && self.name == other.name
            && self.title == other.title
            && self.artist == other.artist
            && self.playing == other.playing
            && self.previous == other.previous
            && self.toggle == other.toggle
            && self.seekable == other.seekable
            && self.next == other.next
    }
    pub fn can_select(&self) -> bool {
        self.source == Some(Kind::Spotify)
            && !self.title.trim().is_empty()
            && !self.artist.trim().is_empty()
    }
    pub fn selection(&self) -> Option<Selection> {
        self.can_select().then(|| Selection {
            title: self.title.clone(),
            artist: self.artist.clone(),
        })
    }
    pub fn allows(&self, revision: u64, action: Transport) -> bool {
        self.source.is_some()
            && self.revision == revision
            && match action {
                Transport::Previous => self.previous,
                Transport::Toggle => self.toggle,
                Transport::Next => self.next,
                Transport::Seek(_, _) => self.seekable,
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

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use windows::Media::MediaPlaybackType;
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackControls as Controls,
        GlobalSystemMediaTransportControlsSessionPlaybackInfo as Playback,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::Result,
};
type Notify = Arc<dyn Fn() + Send + Sync>;
fn playable(status: Status, media: Option<MediaPlaybackType>) -> Option<bool> {
    if matches!(
        media,
        Some(MediaPlaybackType::Video | MediaPlaybackType::Image)
    ) {
        return None;
    }
    match status {
        Status::Playing => Some(true),
        Status::Paused => Some(false),
        _ => None,
    }
}
fn playback(info: &Playback) -> Option<bool> {
    playable(
        info.PlaybackStatus().ok()?,
        info.PlaybackType().and_then(|v| v.Value()).ok(),
    )
}
#[derive(Debug, PartialEq, Eq)]
enum PlayAction {
    Play,
    Pause,
    Toggle,
}
fn play_action(playing: bool, toggle: bool, play: bool, pause: bool) -> Option<PlayAction> {
    match (playing, toggle, play, pause) {
        (_, true, _, _) => Some(PlayAction::Toggle),
        (true, _, _, true) => Some(PlayAction::Pause),
        (false, _, true, _) => Some(PlayAction::Play),
        _ => None,
    }
}
fn supported_action(playing: bool, controls: &Controls) -> Option<PlayAction> {
    play_action(
        playing,
        controls.IsPlayPauseToggleEnabled().unwrap_or(false),
        controls.IsPlayEnabled().unwrap_or(false),
        controls.IsPauseEnabled().unwrap_or(false),
    )
}

struct Current<S> {
    session: Option<S>,
    track: Track,
}
impl<S: PartialEq> Current<S> {
    fn publish(&mut self, next: Result<(Option<S>, Track)>) -> Result<Track> {
        // A failed snapshot invalidates the previous session just like removal.
        // Keep the revision counter so a recovered session rejects old clicks.
        let ((active, mut track), error) = match next {
            Ok(pair) => (pair, None),
            Err(error) => ((None, Track::default()), Some(error)),
        };
        track.revision = self.track.revision;
        if active != self.session || !track.same_transport(&self.track) {
            track.revision = track.revision.wrapping_add(1);
        }
        self.session = active;
        self.track = track;
        match error {
            Some(error) => Err(error),
            None => Ok(self.track.clone()),
        }
    }
}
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
    metadata_dirty: Arc<AtomicBool>,
    player: Player,
}
impl Watched {
    fn new(session: Session, player: Player, signal: Notify) -> Result<Self> {
        let notify = signal.clone();
        let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            notify();
            Ok(())
        }))?;
        let metadata_dirty = Arc::new(AtomicBool::new(true));
        let dirty = metadata_dirty.clone();
        let metadata = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            dirty.store(true, Ordering::Release);
            signal();
            Ok(())
        }));
        match metadata {
            Ok(metadata) => Ok(Self {
                session,
                playback,
                metadata,
                metadata_dirty,
                player,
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

/// Timeline positions are carried separately from Track. A seek or the passage of time
/// must never invalidate a pending Play/Pause command or require decoding the cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timeline {
    pub at_ms: i64,
    pub total_ms: i64,
    pub updated_ms: i64,
    pub rate_milli: i32,
    pub seek: Option<SeekRange>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeekRange {
    start: i64,
    pub first: i64,
    pub last: i64,
}
impl SeekRange {
    pub fn new(start: i64, end: i64, minimum: i64, maximum: i64) -> Option<Self> {
        let first = minimum.max(start).checked_sub(start)?;
        let last = maximum.min(end).checked_sub(start)?;
        (first < last && last <= 7 * 86_400_000).then_some(Self { start, first, last })
    }
}

impl Timeline {
    pub fn at_x(self, x: i32, left: i32, width: i32) -> Option<i64> {
        let span = i64::from(width.saturating_sub(1).max(1));
        let offset = i64::from(x.saturating_sub(left)).clamp(0, span);
        self.clamp_position(self.total_ms.checked_mul(offset)? / span)
    }
    pub fn clamp_position(self, pos: i64) -> Option<i64> {
        let bounds = self.seek?;
        Some(pos.clamp(bounds.first, bounds.last))
    }
    /// Validate again on the current session, then return absolute 100-ns ticks.
    fn request(self, pos: i64, total: i64) -> Option<i64> {
        if self.total_ms != total || self.clamp_position(pos)? != pos {
            return None;
        }
        self.seek?.start.checked_add(pos)?.checked_mul(10_000)
    }
    fn new(position: i64, start: i64, end: i64, updated_ms: i64, rate: f64) -> Option<Self> {
        let total_ms = end.checked_sub(start)?;
        let at_ms = position.checked_sub(start)?;
        if !(1000..=7 * 86_400_000).contains(&total_ms)
            || !(0..=total_ms).contains(&at_ms)
            || !rate.is_finite()
            || !(0.0..=16.0).contains(&rate)
        {
            return None;
        }
        Some(Self {
            at_ms,
            total_ms,
            updated_ms,
            rate_milli: (rate * 1000.).round() as i32,
            seek: None,
        })
    }
    pub fn elapsed(self, ms: i64, playing: bool) -> i64 {
        let delta = if playing {
            ms.saturating_sub(self.updated_ms)
                .clamp(0, self.total_ms.saturating_mul(16))
        } else {
            0
        };
        (self
            .at_ms
            .saturating_add(delta.saturating_mul(self.rate_milli as i64) / 1000))
        .clamp(0, self.total_ms.max(0))
    }
    pub fn fraction(self, ms: i64, playing: bool) -> f32 {
        self.elapsed(ms, playing) as f32 / self.total_ms.max(1) as f32
    }
    fn for_session(s: &Session) -> Option<Self> {
        let p = s.GetTimelineProperties().ok()?;
        let rate = s
            .GetPlaybackInfo()
            .ok()?
            .PlaybackRate()
            .and_then(|r| r.Value())
            .unwrap_or(1.);
        let now = chrono::Utc::now().timestamp_millis();
        let filetime = p.LastUpdatedTime().ok()?.UniversalTime;
        let mut stamp = filetime / 10_000 - 11_644_473_600_000;
        // Some players publish an unset timestamp. Treat Position as a sample taken now.
        if stamp <= 0 || stamp > now || now - stamp > 7 * 86_400_000 {
            stamp = now
        }
        let start = p.StartTime().ok()?.Duration / 10_000;
        let end = p.EndTime().ok()?.Duration / 10_000;
        let mut line = Self::new(
            p.Position().ok()?.Duration / 10_000,
            start,
            end,
            stamp,
            rate,
        )?;
        if let (Ok(min), Ok(max)) = (p.MinSeekTime(), p.MaxSeekTime()) {
            line.seek = SeekRange::new(start, end, min.Duration / 10_000, max.Duration / 10_000);
        }
        Some(line)
    }
}
#[cfg(test)]
mod position_tests {
    use super::*;
    #[test]
    fn seek_uses_the_source_range_and_requires_the_same_duration_and_session() {
        let mut line = Timeline::new(7000, 1000, 31000, 5000, 1.5).unwrap();
        assert_eq!(line.request(19000, 30000), None);
        line.seek = SeekRange::new(1000, 31000, 3000, 26000);
        assert_eq!(line.request(19000, 30000), Some(20000 * 10000));
        assert_eq!(line.request(2000, 30000), Some(3000 * 10000));
        for (at, duration) in [(0, 30000), (26000, 30000), (10000, 30001), (-1, 30000)] {
            assert_eq!(line.request(at, duration), None);
        }
        assert_eq!(line.at_x(120, 10, 221), Some(15000));
        assert_eq!(line.at_x(-100, 10, 221), Some(2000));
        assert_eq!(line.at_x(9000, 10, 221), Some(25000));
        assert!(SeekRange::new(0, 20000, 0, 0).is_none());
        let action = Transport::Seek(2000, 30000);
        let mut track = Track {
            revision: 2,
            source: Some(Kind::Spotify),
            ..Default::default()
        };
        assert!(!track.allows(2, action));
        track.seekable = true;
        assert!(track.allows(2, action));
        assert!(!track.allows(3, action));
    }
    #[test]
    fn progress_follows_the_real_clock_seek_pause_and_playback_rate() {
        let t = Timeline::new(7000, 1000, 31000, 5000, 1.5).unwrap();
        assert_eq!(t.elapsed(0, true), 6000);
        assert_eq!(t.elapsed(15000, true), 21000);
        assert_eq!(t.elapsed(15000, false), 6000);
        assert_eq!(t.fraction(90000, true), 1.);
        assert!(Timeline::new(0, 0, 0, 0, 1.).is_none());
        assert!(Timeline::new(-8, 0, 80000, 0, 1.).is_none());
        assert!(Timeline::new(0, 0, 80000, 0, f64::NAN).is_none());
    }
}

pub struct Watch {
    progress: Option<(Session, i64)>,
    mgr: Manager,
    changed: i64,
    current: i64,
    notify: Notify,
    items: Vec<Watched>,
    seen: Sources,
    selected: Current<Session>,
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
            progress: None,
            changed,
            current,
            notify,
            items: Vec::new(),
            seen: Default::default(),
            selected: Current {
                session: None,
                track: Track::default(),
            },
            _runtime: runtime,
        })
    }
    pub fn sources(&self) -> Sources {
        self.seen
    }
    fn select(&mut self, filter: Policy) -> Result<(Option<Session>, Track)> {
        self.seen = Sources::default();
        let list = self.mgr.GetSessions()?;
        let current = self.mgr.GetCurrentSession().ok();
        let count = list.Size()?.min(128);
        let mut old = std::mem::take(&mut self.items);
        let mut choices = Vec::new();
        for index in 0..count {
            let Ok(session) = list.GetAt(index) else {
                continue;
            };
            let Some(player) = session
                .SourceAppUserModelId()
                .ok()
                .and_then(|id| music::native(&id.to_string_lossy()))
            else {
                // In particular, never infer a website from a browser name.
                continue;
            };
            let source = Source::app(player);
            self.seen.include(source);
            if !filter.allows(source) {
                continue;
            }
            let item = if let Some(i) = old
                .iter()
                .position(|w| w.session == session && w.player == player)
            {
                old.swap_remove(i)
            } else if let Ok(w) = Watched::new(session, player, self.notify.clone()) {
                w
            } else {
                continue;
            };
            // Keep listening to inactive players. They can start a song without
            // replacing their Windows session or changing the system default.
            if let Some(playing) = item
                .session
                .GetPlaybackInfo()
                .ok()
                .as_ref()
                .and_then(playback)
            {
                let is_current = current.as_ref() == Some(&item.session);
                let was_selected = self.selected.session.as_ref() == Some(&item.session);
                choices.push((!playing, !is_current, !was_selected, self.items.len()));
            }
            self.items.push(item);
        }

        // Try the best candidate first. One closing or uninitialized player
        // must not hide a second player that can supply a real song.
        choices.sort_unstable();
        for (_, _, _, index) in choices {
            let item = &self.items[index];
            if let Some(track) = self.read_track(item) {
                return Ok((Some(item.session.clone()), track));
            }
        }
        Ok((None, Track::default()))
    }
    fn read_track(&self, item: &Watched) -> Option<Track> {
        let session = &item.session;
        // Consume before the async read so an event racing it stays pending.
        let dirty = item.metadata_dirty.swap(false, Ordering::AcqRel);
        let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let title = clean(&props.Title().ok()?.to_string_lossy());
        if title.is_empty()
            || matches!(
                props.PlaybackType().and_then(|v| v.Value()).ok(),
                Some(MediaPlaybackType::Video | MediaPlaybackType::Image)
            )
        {
            return None;
        }
        let info = session.GetPlaybackInfo().ok()?;
        let playing = playback(&info)?;
        let artist = clean(&props.Artist().unwrap_or_default().to_string_lossy());
        let same = self.selected.session.as_ref() == Some(session)
            && self.selected.track.title == title
            && self.selected.track.artist == artist;
        let cover = if same && !dirty {
            self.selected.track.cover.clone()
        } else {
            art(&props).ok().flatten().map(Arc::new)
        };
        let mut track = Track {
            source: Some(if item.player == Player::Spotify {
                Kind::Spotify
            } else {
                Kind::App
            }),
            title,
            artist,
            name: item.player.name(),
            cover,
            playing,
            ..Default::default()
        };
        if let Ok(controls) = info.Controls() {
            track.toggle = supported_action(playing, &controls).is_some();
            track.seekable = controls.IsPlaybackPositionEnabled().unwrap_or(false);
            track.previous = controls.IsPreviousEnabled().unwrap_or(false);
            track.next = controls.IsNextEnabled().unwrap_or(false);
        }
        Some(track)
    }
    pub fn refresh(&mut self, filter: impl Into<Policy>) -> Result<Track> {
        let next = self.select(filter.into());
        let track = self.selected.publish(next);
        if self.progress.as_ref().map(|(v, _)| v) != self.selected.session.as_ref() {
            self.unbind_position();
        }
        track
    }
    /// Subscribe only for a visible desktop timeline, sampling after binding
    /// so opening the card immediately reflects seeks made while it was hidden.
    pub fn set_position_watch(&mut self, visible: bool, signal: Notify) -> Option<Timeline> {
        if visible {
            self.watch_position(signal);
            self.timeline()
        } else {
            self.stop_position();
            None
        }
    }
    pub fn stop_position(&mut self) {
        self.unbind_position();
    }
    fn unbind_position(&mut self) {
        if let Some((old, token)) = self.progress.take() {
            let _ = old.RemoveTimelinePropertiesChanged(token);
        }
    }
    pub fn watch_position(&mut self, signal: Notify) {
        if self.progress.as_ref().map(|(v, _)| v) == self.selected.session.as_ref() {
            return;
        }
        self.unbind_position();
        if let Some(s) = self.selected.session.as_ref()
            && let Ok(token) = s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                signal();
                Ok(())
            }))
        {
            self.progress = Some((s.clone(), token));
        }
    }
    pub fn timeline(&self) -> Option<Timeline> {
        Timeline::for_session(self.selected.session.as_ref()?)
    }
    pub fn control(&mut self, filter: Policy, revision: u64, action: Transport) -> Result<bool> {
        if !self.refresh(filter)?.allows(revision, action) {
            return Ok(false);
        }
        let Some(s) = self.selected.session.as_ref() else {
            return Ok(false);
        };
        match action {
            Transport::Previous => s.TrySkipPreviousAsync()?.join(),
            Transport::Toggle => {
                let info = s.GetPlaybackInfo()?;
                let playing = self.selected.track.playing;
                if playback(&info) != Some(playing) {
                    return Ok(false);
                }
                match supported_action(playing, &info.Controls()?) {
                    Some(PlayAction::Play) => s.TryPlayAsync()?.join(),
                    Some(PlayAction::Pause) => s.TryPauseAsync()?.join(),
                    Some(PlayAction::Toggle) => s.TryTogglePlayPauseAsync()?.join(),
                    None => Ok(false),
                }
            }
            Transport::Next => s.TrySkipNextAsync()?.join(),
            Transport::Seek(pos, total) => {
                let Some(ticks) = self.timeline().and_then(|line| line.request(pos, total)) else {
                    return Ok(false);
                };
                s.TryChangePlaybackPositionAsync(ticks)?.join()
            }
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.unbind_position();
        let _ = self.mgr.RemoveCurrentSessionChanged(self.current);
        let _ = self.mgr.RemoveSessionsChanged(self.changed);
    }
}

#[test]
#[ignore = "reads the active Windows session list, without sending controls"]
fn live_media_probe() {
    use crate::model::Filter;
    let mut w = Watch::new(Arc::new(|| {})).unwrap();
    for f in [
        Filter::All,
        Filter::Spotify,
        Filter::NoBrowsers,
        Filter::Browsers,
    ] {
        let t = w.refresh(f).unwrap();
        println!(
            "{f:?}: source={:?} playing={} metadata={} cover={} supports_play_pause={}",
            t.source,
            t.playing,
            !t.title.is_empty(),
            t.cover.is_some(),
            t.toggle
        );
        println!(
            "timeline available={} seekable={} bounds={}",
            w.timeline().is_some(),
            t.seekable,
            w.timeline().is_some_and(|l| l.seek.is_some())
        );
        if f == Filter::Spotify {
            assert!(matches!(t.source, None | Some(Kind::Spotify)))
        }
    }
    for i in &w.items {
        println!("session player {:?}", i.player);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_only_plays_or_pauses_music() {
        assert_eq!(
            playable(Status::Playing, Some(MediaPlaybackType::Music)),
            Some(true)
        );
        assert_eq!(playable(Status::Paused, None), Some(false));
        assert_eq!(
            playable(Status::Playing, Some(MediaPlaybackType::Video)),
            None
        );
        assert_eq!(
            playable(Status::Playing, Some(MediaPlaybackType::Image)),
            None
        );
        for state in [
            Status::Closed,
            Status::Stopped,
            Status::Changing,
            Status::Opened,
        ] {
            assert_eq!(playable(state, None), None);
        }
    }
    #[test]
    fn individual_play_and_pause_capabilities_are_directional() {
        assert_eq!(
            play_action(false, false, true, false),
            Some(PlayAction::Play)
        );
        assert_eq!(
            play_action(true, false, false, true),
            Some(PlayAction::Pause)
        );
        assert_eq!(play_action(false, false, false, true), None);
        assert_eq!(play_action(true, false, true, false), None);
        assert_eq!(
            play_action(true, true, false, false),
            Some(PlayAction::Toggle)
        );
    }
    fn current_song() -> Current<u32> {
        Current {
            session: Some(31),
            track: Track {
                revision: 12,
                source: Some(Kind::Spotify),
                toggle: true,
                title: "Day".into(),
                artist: "Aria".into(),
                cover: Some(Arc::new(vec![1])),
                ..Default::default()
            },
        }
    }
    #[test]
    fn failed_refresh_clears_the_active_session_and_invalidates_old_commands() {
        let mut current = current_song();
        let old = current.track.clone();
        for _ in 0..2 {
            assert!(current.publish(Err(windows::core::Error::empty())).is_err());
            assert!(current.session.is_none());
            assert_eq!(
                current.track,
                Track {
                    revision: 13,
                    ..Default::default()
                }
            );
        }
        let recovered = current.publish(Ok((Some(31), old))).unwrap();
        assert_eq!(recovered.revision, 14);
        assert!(!recovered.allows(12, Transport::Toggle));
        assert!(recovered.allows(14, Transport::Toggle));
    }
    #[test]
    fn fresh_art_does_not_invalidate_controls_but_switching_the_session_does() {
        let mut current = current_song();
        let mut updated = current.track.clone();
        updated.cover = Some(Arc::new(vec![2]));
        let song = current.publish(Ok((Some(31), updated))).unwrap();
        assert_eq!(song.cover.as_deref().unwrap(), &[2]);
        assert!(song.allows(12, Transport::Toggle));
        let other = current.publish(Ok((Some(9), song))).unwrap();
        assert!(!other.allows(12, Transport::Toggle));
    }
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

fn art_size(w: u32, h: u32, bytes: u64) -> bool {
    (1..=4096).contains(&w)
        && (1..=4096).contains(&h)
        && w * h <= 8_000_000
        && (1..=5 * 1024 * 1024).contains(&bytes)
}
fn art(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Result<Option<Vec<u8>>> {
    let stream = props.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size == 0 || size > 5 * 1024 * 1024 {
        return Ok(None);
    }
    decode_cover(
        windows::Graphics::Imaging::BitmapDecoder::CreateAsync(&stream)?.join()?,
        size,
    )
}
pub(crate) fn web_art(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    if bytes.len() < 24
        || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        || &bytes[12..16] != b"IHDR"
        || !art_size(
            u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
            u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
            bytes.len() as u64,
        )
    {
        return Ok(None);
    }
    let _runtime = Runtime::new()?;
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    decode_cover(
        BitmapDecoder::CreateWithIdAsync(BitmapDecoder::PngDecoderId()?, &stream)?.join()?,
        bytes.len() as u64,
    )
}
/// Only still-image signatures qualify for a public preview. The SMTC
/// dimensions and output budget apply to download covers as well.
pub(crate) fn remote_thumbnail(bytes: &[u8]) -> Result<Option<Vec<u8>>> {
    use windows::Graphics::Imaging::BitmapDecoder;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    if !(24..=2 * 1024 * 1024).contains(&bytes.len()) {
        return Ok(None);
    }
    let _runtime = Runtime::new()?;
    let id = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        BitmapDecoder::PngDecoderId()?
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        BitmapDecoder::JpegDecoderId()?
    } else if bytes.starts_with(b"GIF89a") || bytes.starts_with(b"GIF87a") {
        BitmapDecoder::GifDecoderId()?
    } else if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        BitmapDecoder::WebpDecoderId()?
    } else {
        return Ok(None);
    };
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    decode_cover(
        BitmapDecoder::CreateWithIdAsync(id, &stream)?.join()?,
        bytes.len() as u64,
    )
}

pub(crate) fn file_thumbnail(path: &std::path::Path) -> Result<Option<Vec<u8>>> {
    use windows::Storage::{
        FileProperties::{ThumbnailMode, ThumbnailType},
        StorageFile,
    };
    let mode = match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" | "bmp" | "png" | "webp" | "gif" | "avif" | "heic" | "heif" | "tiff" => {
            ThumbnailMode::PicturesView
        }
        "mp4" | "m4v" | "avi" | "mov" | "mkv" | "webm" | "ts" | "wmv" => ThumbnailMode::VideosView,
        "mp3" | "flac" | "m4a" | "aac" | "ogg" | "opus" | "wav" => ThumbnailMode::MusicView,
        _ => return Ok(None),
    };
    let _runtime = Runtime::new()?;
    let path = windows::core::HSTRING::from(path.as_os_str());
    let file = StorageFile::GetFileFromPathAsync(&path)?.join()?;
    let thumb = file
        .GetThumbnailAsyncOverloadDefaultOptions(mode, 160)?
        .join()?;
    if thumb.Type()? != ThumbnailType::Image {
        return Ok(None);
    }
    decode_cover(
        windows::Graphics::Imaging::BitmapDecoder::CreateAsync(&thumb)?.join()?,
        thumb.Size()?,
    )
}

fn decode_cover(
    decoder: windows::Graphics::Imaging::BitmapDecoder,
    size: u64,
) -> Result<Option<Vec<u8>>> {
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapBounds, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
        ColorManagementMode, ExifOrientationMode,
    };
    let w = decoder.PixelWidth()?;
    let h = decoder.PixelHeight()?;
    if !art_size(w, h, size) || w.max(h) > 4 * w.min(h) {
        return Ok(None);
    }
    let width = 80 * w / w.min(h);
    let height = 80 * h / w.min(h);
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(width)?;
    transform.SetScaledHeight(height)?;
    transform.SetBounds(BitmapBounds {
        X: (width - 80) / 2,
        Y: (height - 80) / 2,
        Width: 80,
        Height: 80,
    })?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?
        .DetachPixelData()?;
    Ok((pixels.len() == 80 * 80 * 4).then(|| pixels.to_vec()))
}

#[test]
fn rejects_broken_or_unbounded_art_before_decode() {
    assert!(art_size(640, 640, 10250));
    assert!(!art_size(0, 0, 320));
    assert!(!art_size(4096, 4096, 512));
    assert!(!art_size(32, 32, 20_000_000));
}
#[test]
fn browser_names_cannot_create_desktop_tracks() {
    assert_eq!(music::native("Brave"), None);
    assert_eq!(music::native("unknown"), None);
    assert_eq!(music::native("Spotify.exe"), Some(Player::Spotify));
}
