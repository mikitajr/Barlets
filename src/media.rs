use crate::model::{Filter, Kind};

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
    pub next: bool,
    pub revision: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Previous,
    Toggle,
    Next,
}
/// The optional save adapter receives only these fields over a pipe, never the cover or session.
#[derive(serde::Serialize)]
pub struct Selection {
    title: String,
    artist: String,
}
impl Selection {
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
}
impl Timeline {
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
        Self::new(
            p.Position().ok()?.Duration / 10_000,
            p.StartTime().ok()?.Duration / 10_000,
            p.EndTime().ok()?.Duration / 10_000,
            stamp,
            rate,
        )
    }
}
#[cfg(test)]
mod position_tests {
    use super::*;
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
        println!("timeline available={}", w.timeline().is_some());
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
    if kind == Kind::Spotify {
        return "Spotify";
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
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
        BitmapTransform, ColorManagementMode, ExifOrientationMode,
    };
    let stream = props.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size == 0 || size > 5 * 1024 * 1024 {
        return Ok(None);
    }
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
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
