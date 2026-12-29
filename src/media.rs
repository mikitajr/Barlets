use crate::{
    model::{Filter, Kind},
    music::{self, Policy, Source, Sources},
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
            progress: None,
            changed,
            current,
            notify,
            items: Vec::new(),
            seen: Default::default(),
            active: None,
            last: Track::default(),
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
        let mut old = std::mem::take(&mut self.items);
        let mut choices = Vec::new();
        let mut inactive = Vec::new();
        for index in 0..list.Size()?.min(128) {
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
            // A player can switch from a movie to a song without replacing its
            // Windows session. Keep its change subscription, never its metadata.
            if player.video_capable()
                && info
                    .PlaybackType()
                    .and_then(|t| t.Value())
                    .is_ok_and(|t| t == windows::Media::MediaPlaybackType::Video)
            {
                inactive.push(item);
                continue;
            }
            choices.push(Candidate {
                kind: item.kind,
                playing: info.PlaybackStatus()? == Status::Playing,
                current: current.as_ref() == Some(&item.session),
            });
            self.items.push(item);
        }
        self.items.append(&mut inactive);
        let Some(i) = choose(Filter::All, &choices) else {
            return Ok((None, Track::default()));
        };
        let selected = &self.items[i];
        let session = &selected.session;
        let props = session.TryGetMediaPropertiesAsync()?.join()?;
        let controls = session.GetPlaybackInfo()?.Controls()?;
        let title = clean(&props.Title()?.to_string_lossy());
        let artist = clean(&props.Artist()?.to_string_lossy());
        let same = self.active.as_ref() == Some(session)
            && self.last.title == title
            && self.last.artist == artist;
        let cover = if same {
            self.last.cover.clone()
        } else {
            art(&props).ok().flatten().map(Arc::new)
        };
        let name = source_name(
            &session.SourceAppUserModelId()?.to_string_lossy(),
            selected.kind,
        );
        Ok((
            Some(session.clone()),
            Track {
                source: Some(selected.kind),
                title,
                artist,
                name,
                cover,
                playing: choices[i].playing,
                toggle: controls.IsPlayPauseToggleEnabled()?,
                seekable: controls.IsPlaybackPositionEnabled().unwrap_or(false),
                previous: controls.IsPreviousEnabled()?,
                next: controls.IsNextEnabled()?,
                revision: 0,
            },
        ))
    }
    pub fn refresh(&mut self, filter: impl Into<Policy>) -> Result<Track> {
        let (active, mut track) = self.select(filter.into())?;
        track.revision = self.last.revision;
        if active != self.active || track != self.last {
            track.revision = track.revision.wrapping_add(1);
        }
        self.active = active;
        self.last = track.clone();
        Ok(track)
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
        if self.progress.as_ref().map(|(v, _)| v) == self.active.as_ref() {
            return;
        }
        self.unbind_position();
        if let Some(s) = self.active.as_ref()
            && let Ok(token) = s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                signal();
                Ok(())
            }))
        {
            self.progress = Some((s.clone(), token));
        }
    }
    pub fn timeline(&self) -> Option<Timeline> {
        Timeline::for_session(self.active.as_ref()?)
    }
    pub fn control(&mut self, filter: Policy, revision: u64, action: Transport) -> Result<bool> {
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

fn art_size(w: u32, h: u32, bytes: u64) -> bool {
    (1..=4096).contains(&w)
        && (1..=4096).contains(&h)
        && w * h <= 8_000_000
        && (1..=5 * 1024 * 1024).contains(&bytes)
}
fn source_name(id: &str, kind: Kind) -> &'static str {
    if let Some(player) = music::native(id) {
        return player.name();
    }
    let key = id
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    for (name, label) in [
        ("brave", "Brave"),
        ("firefox", "Firefox"),
        ("msedge", "Edge"),
        ("chrome", "Chrome"),
        ("opera", "Opera"),
        ("vivaldi", "Vivaldi"),
        ("yandex", "Яндекс Браузер"),
        ("vlc", "VLC"),
        ("foobar", "foobar2000"),
    ] {
        if key.starts_with(name) {
            return label;
        }
    }
    if kind == Kind::Browser {
        "Браузер"
    } else {
        "Плеер"
    }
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
fn labels_browser_without_claiming_a_site() {
    assert_eq!(source_name("Brave", Kind::Browser), "Brave");
    assert_eq!(source_name("unknown", Kind::Browser), "Браузер");
    assert_eq!(source_name("Spotify.exe", Kind::Spotify), "Spotify");
}
