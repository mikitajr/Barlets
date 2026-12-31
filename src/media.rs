use crate::{
    model::Kind,
    music::{self, Player, Policy, Source, Sources},
};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Track {
    pub source: Option<Kind>,
    /// Derived only from the OS session identity. An extension supplies a
    /// site, which cannot identify the browser's Windows mixer session.
    pub audio_app: Option<crate::mixer::App>,
    /// Current 0..=100 site gain only when that site also supports changing it.
    pub site_volume: Option<u8>,
    pub name: &'static str,
    pub cover: Option<Arc<Vec<u8>>>,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub previous: bool,
    pub toggle: bool,
    pub seekable: bool,
    pub next: bool,
    /// Stable for this session, independent of title, artwork and playback state.
    pub session_id: u64,
    pub revision: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Previous,
    Toggle,
    Next,
    Seek(i64, i64),
    Volume(u8),
}
/// The local accessibility worker compares these fields with the active player.
#[derive(Clone)]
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
        self.session_id == other.session_id
            && self.source == other.source
            && self.audio_app == other.audio_app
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
                Transport::Volume(v) => {
                    v <= 100
                        && self.site_volume.is_some()
                        && self.audio_app.is_none()
                        && music::web::is_web(revision)
                }
            }
    }
}
pub fn clean(s: &str) -> String {
    clean_chars(s.chars())
}
fn clean_utf16(s: &[u16]) -> String {
    clean_chars(
        char::decode_utf16(s.iter().copied()).map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER)),
    )
}
fn clean_chars(chars: impl Iterator<Item = char>) -> String {
    let mut t = String::new();
    let mut spacing = false;
    for c in chars.take(160) {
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
    atomic::{AtomicBool, AtomicU64, Ordering},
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
fn player_for(id: &str, multiple: bool) -> Option<(Player, &'static str)> {
    if let Some(player) = music::native(id) {
        return Some((player, player.name()));
    }
    // A native browser session identifies the browser, never a site or tab.
    if multiple {
        return music::browser(id).map(|name| (Player::Browser, name));
    }
    None
}
fn accepted_media(player: Player, media: Option<MediaPlaybackType>) -> bool {
    match media {
        Some(MediaPlaybackType::Image) => false,
        Some(MediaPlaybackType::Video) => player == Player::Browser,
        _ => true,
    }
}
fn playable(player: Player, status: Status, media: Option<MediaPlaybackType>) -> Option<bool> {
    if !accepted_media(player, media) {
        return None;
    }
    match status {
        Status::Playing => Some(true),
        Status::Paused => Some(false),
        _ => None,
    }
}
fn playback(player: Player, info: &Playback) -> Option<bool> {
    playable(
        player,
        info.PlaybackStatus().ok()?,
        info.PlaybackType().and_then(|v| v.Value()).ok(),
    )
}
#[derive(Debug, PartialEq, Eq)]
enum NativeAction {
    Play,
    Pause,
    Toggle,
    Previous,
    Next,
    Seek(i64),
}
fn play_action(playing: bool, toggle: bool, play: bool, pause: bool) -> Option<NativeAction> {
    match (playing, toggle, play, pause) {
        (_, true, _, _) => Some(NativeAction::Toggle),
        (true, _, _, true) => Some(NativeAction::Pause),
        (false, _, true, _) => Some(NativeAction::Play),
        _ => None,
    }
}
fn supported_action(playing: bool, controls: &Controls) -> Option<NativeAction> {
    play_action(
        playing,
        controls.IsPlayPauseToggleEnabled().unwrap_or(false),
        controls.IsPlayEnabled().unwrap_or(false),
        controls.IsPauseEnabled().unwrap_or(false),
    )
}

/// Never reuse a command revision, even if an old selection comes back, the
/// worker restarts or two sessions report identical metadata. Web IDs use bit 63.
fn native_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    assert!(id < 1 << 63);
    id
}

/// Compare the complete UTF-16 fields before display normalization and the
/// 160-character limit. Keep only a local comparison key, never the raw text.
fn metadata_key(title: &[u16], artist: &[u16]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    (title, artist).hash(&mut hash);
    hash.finish()
}

#[derive(Clone)]
struct Snapshot {
    track: Track,
    metadata: u64,
}

#[derive(Default)]
struct Published {
    entries: Vec<Snapshot>,
}
impl Published {
    fn publish(&mut self, next: Result<Vec<Snapshot>>) -> Result<()> {
        // A failed snapshot must invalidate every previous command.
        let old = std::mem::take(&mut self.entries);
        self.entries = next?;
        for entry in &mut self.entries {
            entry.track.revision = old
                .iter()
                .find(|other| {
                    other.metadata == entry.metadata && entry.track.same_transport(&other.track)
                })
                .map_or_else(native_id, |other| other.track.revision);
        }
        Ok(())
    }
    fn tracks(&self) -> impl Iterator<Item = &Track> {
        self.entries.iter().map(|entry| &entry.track)
    }
    fn first(&self) -> Option<&Track> {
        self.entries.first().map(|e| &e.track)
    }
    fn get(&self, revision: u64) -> Option<&Track> {
        self.tracks().find(|t| t.revision == revision)
    }
    fn watches(&self, session_id: u64, revisions: &[u64]) -> bool {
        self.tracks()
            .any(|t| t.session_id == session_id && revisions.contains(&t.revision))
    }
}

/// Prefer playing, then the Windows default, then the last published order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Candidate {
    paused: bool,
    background: bool,
    previous: usize,
    index: usize,
    name: &'static str,
}

fn choose(
    mut choices: Vec<Candidate>,
    multiple: bool,
    mut read: impl FnMut(usize) -> Option<Snapshot>,
) -> Vec<Snapshot> {
    let mut tracks: Vec<Snapshot> = Vec::new();
    choices.sort_unstable();
    for candidate in choices {
        // Skip expensive metadata and artwork for duplicates, but allow a
        // fallback if a better-ranked session was closing or had no title.
        if tracks
            .iter()
            .any(|entry| entry.track.name == candidate.name)
        {
            continue;
        }
        if let Some(track) = read(candidate.index) {
            tracks.push(track);
            if !multiple || tracks.len() == music::MAX_SESSIONS {
                break;
            }
        }
    }
    tracks
}

enum Refresh {
    Events,
    Fresh,
    Check(u64),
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
    id: u64,
    name: &'static str,
    progress: Option<(i64, Notify)>,
    playback: i64,
    metadata: i64,
    metadata_dirty: Arc<AtomicBool>,
    player: Player,
}
impl Watched {
    fn new(session: Session, player: Player, name: &'static str, signal: Notify) -> Result<Self> {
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
                id: native_id(),
                name,
                progress: None,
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
    fn position(&mut self, signal: Option<&Notify>) {
        if let (Some((_, old)), Some(new)) = (&self.progress, signal)
            && Arc::ptr_eq(old, new)
        {
            return;
        }
        if let Some((token, _)) = self.progress.take() {
            let _ = self.session.RemoveTimelinePropertiesChanged(token);
        }
        if let Some(signal) = signal {
            let callback = signal.clone();
            if let Ok(token) = self
                .session
                .TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    callback();
                    Ok(())
                }))
            {
                self.progress = Some((token, signal.clone()));
            }
        }
    }
}
impl Drop for Watched {
    fn drop(&mut self) {
        self.position(None);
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
    mgr: Manager,
    changed: i64,
    current: i64,
    notify: Notify,
    items: Vec<Watched>,
    seen: Sources,
    selected: Published,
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
            seen: Default::default(),
            selected: Published::default(),
            _runtime: runtime,
        })
    }
    pub fn sources(&self) -> Sources {
        self.seen
    }
    fn select(&mut self, filter: Policy, mode: Refresh) -> Result<Vec<Snapshot>> {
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
            let Some((player, name)) = session
                .SourceAppUserModelId()
                .ok()
                .and_then(|id| player_for(&id.to_string_lossy(), filter.multiple))
            else {
                continue;
            };
            let source = Source::app(player);
            self.seen.include(source);
            if !filter.allows(source) {
                continue;
            }
            // Session equality uses COM identity. A replacement with the same
            // app ID, title or artist must get a new ID and subscriptions.
            let item = if let Some(i) = old
                .iter()
                .position(|w| w.player == player && w.name == name && w.session == session)
            {
                old.swap_remove(i)
            } else if let Ok(w) = Watched::new(session, player, name, self.notify.clone()) {
                w
            } else {
                continue;
            };
            // Listen to inactive apps too. They can start without changing the
            // system default or replacing their Windows session.
            if let Some(playing) = item
                .session
                .GetPlaybackInfo()
                .ok()
                .and_then(|info| playback(player, &info))
            {
                choices.push(Candidate {
                    paused: !playing,
                    background: current.as_ref() != Some(&item.session),
                    previous: self
                        .selected
                        .tracks()
                        .position(|t| t.session_id == item.id)
                        .unwrap_or(usize::MAX),
                    index: self.items.len(),
                    name,
                });
            }
            self.items.push(item);
        }

        Ok(choose(choices, filter.multiple, |i| {
            self.read_track(&self.items[i], &mode)
        }))
    }
    fn read_track(&self, item: &Watched, mode: &Refresh) -> Option<Snapshot> {
        let session = &item.session;
        let old = self
            .selected
            .entries
            .iter()
            .find(|e| e.track.session_id == item.id);
        let force = match mode {
            Refresh::Events => false,
            Refresh::Fresh => true,
            Refresh::Check(id) => *id == item.id,
        };
        // Consume before reading, so an event racing the async call stays
        // pending. Only published tracks cache metadata. After any failed read
        // this session drops out of that cache and retries on its next event.
        let dirty = item.metadata_dirty.swap(false, Ordering::AcqRel);
        let (title, artist, cover, metadata) = if let Some(entry) = old
            && !dirty
            && !force
        {
            (
                entry.track.title.clone(),
                entry.track.artist.clone(),
                entry.track.cover.clone(),
                entry.metadata,
            )
        } else {
            let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
            let raw_title = props.Title().ok()?;
            let title = clean_utf16(&raw_title);
            if title.is_empty()
                || !accepted_media(
                    item.player,
                    props.PlaybackType().and_then(|v| v.Value()).ok(),
                )
            {
                return None;
            }
            let raw_artist = props.Artist().unwrap_or_default();
            let artist = clean_utf16(&raw_artist);
            let metadata = metadata_key(&raw_title, &raw_artist);
            let cover = if let Some(entry) = old
                && !dirty
                && entry.metadata == metadata
            {
                entry.track.cover.clone()
            } else {
                art(&props).ok().flatten().map(Arc::new)
            };
            (title, artist, cover, metadata)
        };
        let info = session.GetPlaybackInfo().ok()?;
        let playing = playback(item.player, &info)?;
        let mut track = Track {
            source: Some(match item.player {
                Player::Spotify => Kind::Spotify,
                Player::Browser => Kind::Browser,
                _ => Kind::App,
            }),
            audio_app: Some(match item.player {
                Player::Browser => crate::mixer::App::Browser(item.name),
                player => crate::mixer::App::Native(player),
            }),
            session_id: item.id,
            title,
            artist,
            name: item.name,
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
        Some(Snapshot { track, metadata })
    }
    fn update(&mut self, filter: Policy, mode: Refresh) -> Result<()> {
        let next = self.select(filter, mode);
        let result = self.selected.publish(next);
        for item in &mut self.items {
            if item.progress.is_some() && !self.selected.tracks().any(|t| t.session_id == item.id) {
                item.position(None);
            }
        }
        result
    }
    pub fn refresh_tracks(&mut self, filter: Policy) -> Result<Vec<Track>> {
        self.update(filter, Refresh::Events)?;
        Ok(self.selected.tracks().cloned().collect())
    }
    pub fn refresh(&mut self, filter: impl Into<Policy>) -> Result<Track> {
        self.update(filter.into(), Refresh::Fresh)?;
        Ok(self.selected.first().cloned().unwrap_or_default())
    }
    /// Subscribe only for visible desktop timelines, sampling after binding
    /// so opening a card immediately reflects seeks made while it was hidden.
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
        for item in &mut self.items {
            item.position(None);
        }
    }
    pub fn watch_position(&mut self, signal: Notify) {
        if let Some(track) = self.selected.first() {
            self.watch_positions(&[track.revision], signal);
        } else {
            self.stop_position();
        }
    }
    pub fn watch_positions(&mut self, revisions: &[u64], signal: Notify) {
        for item in &mut self.items {
            let visible = self.selected.watches(item.id, revisions);
            item.position(visible.then_some(&signal));
        }
    }
    pub fn timeline(&self) -> Option<Timeline> {
        self.timeline_for(self.selected.first()?.revision)
    }
    pub fn timeline_for(&self, revision: u64) -> Option<Timeline> {
        let id = self.selected.get(revision)?.session_id;
        let item = self.items.iter().find(|i| i.id == id)?;
        Timeline::for_session(&item.session)
    }
    /// Re-enumerate, force fresh metadata and controls for the requested
    /// session and reject a pending change. Never fall back to the new leader.
    fn verify(&mut self, filter: Policy, revision: u64) -> Result<Option<(&Watched, &Track)>> {
        let Some(id) = self.selected.get(revision).map(|t| t.session_id) else {
            return Ok(None);
        };
        self.update(filter, Refresh::Check(id))?;
        let Some(track) = self.selected.get(revision).filter(|t| t.session_id == id) else {
            return Ok(None);
        };
        Ok(self
            .items
            .iter()
            .find(|i| i.id == id && !i.metadata_dirty.load(Ordering::Acquire))
            .map(|item| (item, track)))
    }
    pub fn confirm_spotify(&mut self, filter: Policy, revision: u64) -> Result<bool> {
        Ok(self
            .verify(filter, revision)?
            .is_some_and(|(_, track)| track.can_select()))
    }
    pub fn control(&mut self, filter: Policy, revision: u64, action: Transport) -> Result<bool> {
        let Some((item, track)) = self.verify(filter, revision)? else {
            return Ok(false);
        };
        if !track.allows(revision, action) {
            return Ok(false);
        }
        let s = &item.session;
        let info = s.GetPlaybackInfo()?;
        let controls = info.Controls()?;
        if playback(item.player, &info) != Some(track.playing) {
            return Ok(false);
        }
        let command = match action {
            Transport::Previous if controls.IsPreviousEnabled()? => NativeAction::Previous,
            Transport::Next if controls.IsNextEnabled()? => NativeAction::Next,
            Transport::Toggle => {
                let Some(command) = supported_action(track.playing, &controls) else {
                    return Ok(false);
                };
                command
            }
            Transport::Seek(pos, total) if controls.IsPlaybackPositionEnabled()? => {
                let Some(ticks) =
                    Timeline::for_session(s).and_then(|line| line.request(pos, total))
                else {
                    return Ok(false);
                };
                NativeAction::Seek(ticks)
            }
            _ => return Ok(false),
        };
        // Any of the capability or timeline queries above may have raced a
        // change to the underlying song. Do not send an action to its successor.
        if item.metadata_dirty.load(Ordering::Acquire) {
            return Ok(false);
        }
        match command {
            NativeAction::Play => s.TryPlayAsync()?.join(),
            NativeAction::Pause => s.TryPauseAsync()?.join(),
            NativeAction::Toggle => s.TryTogglePlayPauseAsync()?.join(),
            NativeAction::Previous => s.TrySkipPreviousAsync()?.join(),
            NativeAction::Next => s.TrySkipNextAsync()?.join(),
            NativeAction::Seek(ticks) => s.TryChangePlaybackPositionAsync(ticks)?.join(),
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.stop_position();
        let _ = self.mgr.RemoveCurrentSessionChanged(self.current);
        let _ = self.mgr.RemoveSessionsChanged(self.changed);
    }
}

#[test]
#[ignore = "read-only Windows session count, known app labels and control capabilities"]
fn live_media_probe() {
    use crate::model::Filter;
    let mut watch = Watch::new(Arc::new(|| {})).unwrap();
    let mut audio = crate::mixer::PlayerVolume::default();
    let mut filter = Policy::from(Filter::All);
    for multiple in [false, true] {
        filter.multiple = multiple;
        let tracks = watch.refresh_tracks(filter).unwrap();
        println!(
            "multiple={multiple} matched={} selected={}",
            watch.items.len(),
            tracks.len()
        );
        assert!(tracks.len() <= if multiple { music::MAX_SESSIONS } else { 1 });
        let visible: Vec<_> = tracks.iter().map(|t| t.revision).collect();
        watch.watch_positions(&visible, Arc::new(|| {}));
        let bindings = watch.items.iter().filter(|w| w.progress.is_some()).count();
        let mut verified = 0;
        for track in &tracks {
            let line = watch.timeline_for(track.revision);
            if watch.verify(filter, track.revision).unwrap().is_some() {
                verified += 1;
            }
            println!(
                "{} kind={:?} toggle={} previous={} next={} timeline={} seek={}",
                track.name,
                track.source,
                track.toggle,
                track.previous,
                track.next,
                line.is_some(),
                track.seekable && line.is_some_and(|v| v.seek.is_some())
            );
            if let Some(app) = track.audio_app {
                let start = std::time::Instant::now();
                let bound = audio.observe(app).is_some();
                let bind_ms = start.elapsed().as_millis();
                let meter = audio.peak(app).is_some();
                let mut count = 0;
                let start = std::time::Instant::now();
                if meter {
                    for _ in 0..50 {
                        if audio.peak(app).is_some() {
                            count += 1;
                        }
                    }
                }
                println!(
                    "{app:?} gain={bound} bind={bind_ms}ms meter={meter} reads={count} total_us={}",
                    start.elapsed().as_micros()
                );
            }
            assert!(track.session_id != 0 && track.revision != 0);
            assert!(multiple || track.source != Some(Kind::Browser));
        }
        println!("timeline subscriptions={bindings} reverified sessions={verified}");
        watch.stop_position();
        assert!(watch.items.iter().all(|i| i.progress.is_none()));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_only_plays_or_pauses_music() {
        assert_eq!(
            playable(
                Player::Spotify,
                Status::Playing,
                Some(MediaPlaybackType::Music)
            ),
            Some(true)
        );
        assert_eq!(playable(Player::Spotify, Status::Paused, None), Some(false));
        assert_eq!(
            playable(
                Player::Spotify,
                Status::Playing,
                Some(MediaPlaybackType::Video)
            ),
            None
        );
        assert_eq!(
            playable(
                Player::Spotify,
                Status::Playing,
                Some(MediaPlaybackType::Image)
            ),
            None
        );
        for state in [
            Status::Closed,
            Status::Stopped,
            Status::Changing,
            Status::Opened,
        ] {
            assert_eq!(playable(Player::Spotify, state, None), None);
        }
    }
    #[test]
    fn individual_play_and_pause_capabilities_are_directional() {
        assert_eq!(
            play_action(false, false, true, false),
            Some(NativeAction::Play)
        );
        assert_eq!(
            play_action(true, false, false, true),
            Some(NativeAction::Pause)
        );
        assert_eq!(play_action(false, false, false, true), None);
        assert_eq!(play_action(true, false, true, false), None);
        assert_eq!(
            play_action(true, true, false, false),
            Some(NativeAction::Toggle)
        );
    }
    fn song(session_id: u64, name: &'static str) -> Snapshot {
        Snapshot {
            metadata: 1,
            track: Track {
                session_id,
                source: Some(if name == "Spotify" {
                    Kind::Spotify
                } else {
                    Kind::App
                }),
                name,
                toggle: true,
                title: "Day".into(),
                artist: "Aria".into(),
                cover: Some(Arc::new(vec![1])),
                ..Default::default()
            },
        }
    }
    #[test]
    fn independent_sessions_never_accept_another_players_command() {
        let spotify = song(native_id(), "Spotify");
        let apple = song(native_id(), "Apple Music");
        let mut current = Published::default();
        current
            .publish(Ok(vec![spotify.clone(), apple.clone()]))
            .unwrap();
        let a = current.entries[0].track.revision;
        let b = current.entries[1].track.revision;
        assert_ne!(a, b);
        assert!(a > 0 && b > 0 && a.max(b) < 1 << 63);
        assert!(!current.entries[1].track.allows(a, Transport::Toggle));
        assert!(!current.entries[0].track.allows(b, Transport::Toggle));
        current
            .publish(Ok(vec![apple.clone(), spotify.clone()]))
            .unwrap();
        assert_eq!(current.get(a).unwrap().session_id, spotify.track.session_id);
        assert_eq!(current.get(b).unwrap().session_id, apple.track.session_id);
        assert!(current.watches(spotify.track.session_id, &[a]));
        assert!(!current.watches(apple.track.session_id, &[a]));
        assert!(current.watches(apple.track.session_id, &[a, b]));
        assert!(!current.watches(apple.track.session_id, &[]));
        let mut other_worker = Published::default();
        other_worker.publish(Ok(vec![spotify])).unwrap();
        assert!(other_worker.get(a).is_none());
    }
    #[test]
    fn failed_refresh_clears_the_active_session_and_invalidates_old_commands() {
        let old = song(native_id(), "Spotify");
        let mut current = Published::default();
        current.publish(Ok(vec![old.clone()])).unwrap();
        let revision = current.entries[0].track.revision;
        for _ in 0..2 {
            assert!(current.publish(Err(windows::core::Error::empty())).is_err());
            assert!(current.entries.is_empty());
        }
        current.publish(Ok(vec![old])).unwrap();
        assert!(!current.entries[0].track.allows(revision, Transport::Toggle));
    }
    #[test]
    fn fresh_art_does_not_invalidate_controls_but_switching_the_session_does() {
        let mut updated = song(native_id(), "Spotify");
        let mut current = Published::default();
        current.publish(Ok(vec![updated.clone()])).unwrap();
        let original = current.entries[0].track.revision;
        updated.track.cover = Some(Arc::new(vec![2]));
        current.publish(Ok(vec![updated.clone()])).unwrap();
        assert_eq!(
            current.get(original).unwrap().cover.as_deref().unwrap(),
            &[2]
        );
        updated.track.session_id = native_id();
        current.publish(Ok(vec![updated])).unwrap();
        assert!(current.get(original).is_none());
    }
    #[test]
    fn playback_and_metadata_changes_retire_stale_revisions_even_on_return() {
        let id = native_id();
        let mut updated = song(id, "Spotify");
        let mut current = Published::default();
        current.publish(Ok(vec![updated.clone()])).unwrap();
        let mut old = vec![current.entries[0].track.revision];
        for change in 0..6 {
            match change {
                0 => updated.track.playing = true,
                1 => updated.track.playing = false,
                2 => updated.track.title = "Evening".into(),
                3 => updated.track.toggle = false,
                4 => updated.track.source = Some(Kind::App),
                _ => current.publish(Ok(vec![])).unwrap(),
            }
            current.publish(Ok(vec![updated.clone()])).unwrap();
            assert_eq!(current.entries[0].track.session_id, id);
            assert!(!current.watches(id, &old));
            assert!(old.iter().all(|&revision| current.get(revision).is_none()));
            old.push(current.entries[0].track.revision);
        }
    }
    #[test]
    fn ranking_reads_only_the_best_valid_session_per_app_and_keeps_distinct_browsers() {
        let names = [
            "Spotify",
            "Brave",
            "Apple Music",
            "Spotify",
            "Chrome",
            "Brave",
        ];
        let choices = names
            .iter()
            .enumerate()
            .map(|(index, name)| Candidate {
                paused: index == 2,
                background: index != 3,
                previous: if index == 5 { 0 } else { usize::MAX },
                index,
                name,
            })
            .collect::<Vec<_>>();
        let mut reads = Vec::new();
        let mut read = |i: usize| {
            reads.push(i);
            (i != 3).then(|| song(i as u64 + 1, names[i]))
        };
        let single = choose(choices.clone(), false, &mut read);
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].track.name, "Brave");
        let many = choose(choices, true, &mut read);
        assert_eq!(
            many.iter().map(|s| s.track.name).collect::<Vec<_>>(),
            ["Brave", "Spotify", "Chrome", "Apple Music"]
        );
        assert_eq!(reads, [3, 5, 3, 5, 0, 4, 2]);
    }
    #[test]
    fn cap_prevents_reading_metadata_for_excess_apps() {
        let names = [
            "Spotify",
            "Brave",
            "Chrome",
            "Apple Music",
            "Deezer",
            "TIDAL",
            "VLC",
            "Firefox",
            "AIMP",
        ];
        let choices = names
            .iter()
            .enumerate()
            .map(|(index, name)| Candidate {
                paused: false,
                background: false,
                previous: usize::MAX,
                index,
                name,
            })
            .collect();
        let selected = choose(choices, true, |i| {
            assert!(i < music::MAX_SESSIONS);
            Some(song(native_id(), names[i]))
        });
        assert_eq!(selected.len(), music::MAX_SESSIONS);
    }
    #[test]
    fn only_known_opted_in_browsers_can_surface_video() {
        assert_eq!(player_for("brave.exe", false), None);
        assert_eq!(
            player_for("brave.exe", true),
            Some((Player::Browser, "Brave"))
        );
        assert_eq!(player_for("unknown.exe", true), None);
        assert_eq!(
            player_for("AppleMusic.exe", true),
            Some((Player::Apple, "Apple Music"))
        );
        assert!(accepted_media(
            Player::Browser,
            Some(MediaPlaybackType::Video)
        ));
        assert!(!accepted_media(
            Player::Browser,
            Some(MediaPlaybackType::Image)
        ));
        assert!(!accepted_media(Player::Vlc, Some(MediaPlaybackType::Video)));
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
    fn native_commands_distinguish_titles_with_the_same_display_prefix() {
        let prefix = "A".repeat(160);
        let first = format!("{prefix} 1");
        let second = format!("{prefix} 2");
        assert_eq!(clean(&first), clean(&second));
        let mut current = Published::default();
        let mut entry = song(native_id(), "Spotify");
        entry.track.title = clean(&first);
        entry.metadata = metadata_key(&first.encode_utf16().collect::<Vec<_>>(), &[]);
        current.publish(Ok(vec![entry.clone()])).unwrap();
        let revision = current.first().unwrap().revision;
        entry.metadata = metadata_key(&second.encode_utf16().collect::<Vec<_>>(), &[]);
        current.publish(Ok(vec![entry])).unwrap();
        assert!(current.get(revision).is_none());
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
