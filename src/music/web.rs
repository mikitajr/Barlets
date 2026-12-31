//! Read the documented player fields in WebNowPlaying protocol revision 3.
//! Keep only bounded music state in memory. An omitted field preserves its
//! value and a single U+0001 clears it. No URL is fetched by Barlets.
use super::{MAX_SESSIONS, Policy, Source, Sources};
use crate::{
    media::{SeekRange, Timeline, Track, Transport, clean},
    model::Kind,
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

pub const PORT: u16 = 43187;
pub const GUIDE: &str = "https://wnp.keifufu.dev/extension/getting-started";
pub const EXTENSION: &str =
    "https://chromewebstore.google.com/detail/webnowplaying/jfakgfcdgpghbbefmdfjkbdlibjgnbli";
const WEB: u64 = 1 << 63;
const MAX_PLAYERS: usize = 16;
pub fn is_web(revision: u64) -> bool {
    revision & WEB != 0
}
// An extension may reuse its player ID after removal or reconnection. Keep our
// session keys and command revisions distinct even across bridge restarts.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    WEB | NEXT.fetch_add(1, Ordering::Relaxed)
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    Off,
    Listening,
    Connected,
    Busy,
}
#[derive(Clone)]
struct Entry {
    id: u32,
    source: Source,
    track: Track,
    at: Option<i64>,
    total: i64,
    updated: i64,
    active: u64,
    state: u8,
    muted: bool,
    volume: Option<u8>,
    can_set_volume: bool,
}
impl Entry {
    fn new(id: u32, source: Source) -> Self {
        Self {
            id,
            source,
            track: Track {
                session_id: next_id(),
                source: Some(Kind::Browser),
                name: source.player.name(),
                ..Default::default()
            },
            at: None,
            total: 0,
            updated: 0,
            active: 0,
            state: 2,
            muted: false,
            volume: None,
            can_set_volume: false,
        }
    }
    fn timeline(&self) -> Option<Timeline> {
        if self.total < 1000 {
            return None;
        }
        Some(Timeline {
            at_ms: self.at?.min(self.total),
            total_ms: self.total,
            updated_ms: self.updated,
            rate_milli: 1000,
            seek: if self.track.seekable {
                SeekRange::new(0, self.total, 0, self.total)
            } else {
                None
            },
        })
    }
    fn update(&mut self, fields: [&str; 26], now: i64, cover: Option<Arc<Vec<u8>>>) -> Option<()> {
        let text = |s: &str| clean(&s.replace("\\|", "|"));
        let old = self.track.clone();
        let old_state = self.state;
        let t = &mut self.track;
        if !fields[2].is_empty() {
            t.title = text(fields[2]);
        }
        if !fields[3].is_empty() {
            t.artist = text(fields[3]);
        }
        if !fields[5].is_empty() {
            t.cover = if fields[5] == "\x01" { None } else { cover };
        }
        // The extension can fill in the artist after playback has started.
        // Only a new title starts a fresh position anchor.
        if t.title != old.title {
            self.at = Some(0);
            self.updated = now;
        }
        if !fields[6].is_empty() {
            self.state = match fields[6] {
                "0" => 0,
                "1" => 1,
                "2" => 2,
                _ => return None,
            };
            t.playing = self.state == 0;
            if old.playing && !t.playing {
                let delta = now.saturating_sub(self.updated).clamp(0, self.total);
                self.at = self.at.map(|at| (at + delta).min(self.total));
            }
            if old.playing != t.playing {
                self.updated = now;
            }
        }
        if !fields[7].is_empty() {
            self.at = seconds(fields[7]);
            self.updated = now;
        }
        if !fields[8].is_empty() {
            self.total = seconds(fields[8]).unwrap_or(0);
        }
        if !fields[9].is_empty() {
            self.volume = volume(fields[9]);
            self.muted = self.volume == Some(0);
        }
        for (index, flag) in [
            (15, &mut t.toggle),
            (16, &mut t.previous),
            (17, &mut t.next),
            (18, &mut t.seekable),
            (19, &mut self.can_set_volume),
        ] {
            if !fields[index].is_empty() {
                *flag = fields[index] == "1";
            }
        }
        t.site_volume = self.volume.filter(|_| self.can_set_volume);
        if !fields[25].is_empty() {
            self.active = fields[25].parse().unwrap_or_default();
        }
        if self.state != old_state || !t.same_transport(&old) || t.revision == 0 {
            t.revision = next_id();
        }
        Some(())
    }
}
fn volume(v: &str) -> Option<u8> {
    v.parse::<f64>()
        .ok()
        .filter(|v| (0.0..=100.).contains(v))
        .map(|v| v.round() as u8)
}
fn seconds(v: &str) -> Option<i64> {
    v.parse::<f64>()
        .ok()
        .filter(|v| (0.0..=604800.).contains(v))
        .map(|v| (v * 1000.).round() as i64)
}
fn split(data: &str) -> Option<[&str; 26]> {
    if data.len() > 65_536 {
        return None;
    }
    let mut fields = [""; 26];
    let mut n = 0;
    let mut start = 0;
    let bytes = data.as_bytes();
    for (i, c) in bytes.iter().enumerate() {
        if *c == b'|' && (i == 0 || bytes[i - 1] != b'\\') {
            *fields.get_mut(n)? = &data[start..i];
            n += 1;
            start = i + 1;
        }
    }
    (n == 26 && start == data.len()).then_some(fields)
}
#[derive(Default)]
pub struct Session {
    entries: Vec<Entry>,
    // A site that is still loading first sends the extension's empty default
    // player. Keep only its ID until it supplies an explicit music site name.
    loading: Vec<u32>,
    pending: Option<(u32, Vec<u8>)>,
}
impl Session {
    pub fn sources(&self) -> Sources {
        let mut found = Sources::default();
        for entry in &self.entries {
            found.include(entry.source);
        }
        found
    }
    // Both publishing and routing use the same bounded list. With at most
    // 16 entries, a scan per site avoids sorting or allocating for commands.
    fn selected(&self, policy: Policy) -> impl Iterator<Item = &Entry> {
        let mut seen = Sources::default();
        std::iter::from_fn(move || {
            let row = self
                .entries
                .iter()
                .filter(|e| {
                    !seen.has(e.source)
                        && policy.allows(e.source)
                        && e.state != 2
                        && !e.track.title.is_empty()
                })
                .max_by_key(|e| (e.track.playing, e.track.playing && !e.muted, e.active, e.id))?;
            seen.include(row.source);
            Some(row)
        })
        .take(if policy.multiple { MAX_SESSIONS } else { 1 })
    }
    pub fn select(&self, policy: Policy) -> Option<(Track, Option<Timeline>)> {
        let row = self.selected(policy).next()?;
        Some((row.track.clone(), row.timeline()))
    }
    pub fn selections(&self, policy: Policy) -> Vec<(Track, Option<Timeline>)> {
        self.selected(policy)
            .map(|row| (row.track.clone(), row.timeline()))
            .collect()
    }
    pub fn picture(&mut self, bytes: &[u8]) {
        self.pending = None;
        if bytes.len() <= 12
            || bytes.len() > 4 * 1024 * 1024
            || !bytes[4..].starts_with(b"\x89PNG\r\n\x1a\n")
        {
            return;
        }
        self.pending = Some((
            u32::from_le_bytes(bytes[..4].try_into().unwrap()),
            bytes[4..].to_vec(),
        ))
    }
    pub fn ingest(&mut self, line: &str, now: i64) -> bool {
        let Some((verb, rest)) = line.split_once(' ') else {
            return false;
        };
        let (key, data) = rest.split_once(' ').unwrap_or((rest, ""));
        let Ok(id) = key.parse::<u32>() else {
            return false;
        };
        match verb {
            "2" => {
                self.pending = None;
                self.loading.retain(|p| *p != id);
                let previous = self.entries.len();
                self.entries.retain(|p| p.id != id);
                return self.entries.len() != previous;
            }
            "0" | "1" => {}
            _ => return false,
        }
        let cover = self.pending.take().filter(|p| p.0 == id);
        let old = self
            .entries
            .iter()
            .position(|p| p.id == id)
            .map(|pos| self.entries.swap_remove(pos));
        let loading = self.loading.iter().position(|p| *p == id);
        let Some(fields) = split(data) else {
            self.loading.retain(|p| *p != id);
            return old.is_some();
        };
        if !fields[0].is_empty() && fields[0].parse() != Ok(id) {
            self.loading.retain(|p| *p != id);
            return old.is_some();
        }
        if let Some(index) = loading {
            if verb == "1" && fields[1].is_empty() {
                return false;
            }
            self.loading.swap_remove(index);
        }
        let added = verb == "0" || loading.is_some();
        if fields[1] == "\x01" && (added || old.is_some()) && self.loading.len() < MAX_PLAYERS {
            self.loading.push(id);
            return old.is_some();
        }
        let mut row = if added {
            let Some(name) = super::web(fields[1]) else {
                return old.is_some();
            };
            if self.entries.len() >= MAX_PLAYERS {
                return false;
            }
            Entry::new(id, Source::site(name))
        } else {
            let Some(old) = old else {
                return false;
            };
            if !fields[1].is_empty() && super::web(fields[1]) != Some(old.source.player) {
                return true;
            }
            old
        };
        // Position-only heartbeats are redundant while our timeline projection
        // matches. Preserve the last anchor so cumulative drift eventually wins.
        if [1, 2, 3, 5, 6, 8, 15, 16, 17, 18, 19, 25]
            .iter()
            .all(|&i| fields[i].is_empty())
            && !added
            && (fields[9].is_empty()
                || if row.can_set_volume {
                    volume(fields[9]) == row.volume
                } else {
                    (volume(fields[9]) == Some(0)) == row.muted
                })
        {
            if !fields[9].is_empty() {
                row.volume = volume(fields[9]);
            }
            let projected = row.timeline().map(|t| t.elapsed(now, row.track.playing));
            // A stream can have a position but no usable duration. Save its
            // latest sample without waking the worker for an invisible line.
            if row.total < 1000 && !fields[7].is_empty() {
                row.at = seconds(fields[7]);
                row.updated = now;
                self.entries.push(row);
                return false;
            }
            let jitter = if row.track.playing { 1250 } else { 0 };
            if fields[7].is_empty()
                || projected
                    .zip(seconds(fields[7]))
                    .is_some_and(|(a, b)| a.abs_diff(b) <= jitter)
            {
                self.entries.push(row);
                return false;
            }
        }
        let picture = cover
            .filter(|_| !matches!(fields[5], "" | "\x01"))
            .and_then(|(_, bytes)| crate::media::web_art(&bytes).ok().flatten().map(Arc::new));
        if row.update(fields, now, picture).is_some() {
            self.entries.push(row);
        }
        true
    }
    pub fn command(
        &self,
        policy: Policy,
        revision: u64,
        action: Transport,
        event: u32,
    ) -> Option<String> {
        let e = self
            .selected(policy)
            .find(|e| e.track.allows(revision, action))?;
        let code = match action {
            Transport::Volume(value) => format!("4 {value}"),
            Transport::Previous => "1".into(),
            Transport::Next => "2".into(),
            Transport::Toggle => format!("0 {}", u8::from(e.track.playing)),
            Transport::Seek(position, total) => {
                let t = e.timeline()?;
                if t.total_ms != total || t.clamp_position(position)? != position {
                    return None;
                }
                format!("3 {}", position / 1000)
            }
        };
        Some(format!("{} {event} {code}", e.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Filter, music::Player};
    fn message(id: u32, name: &str, title: &str) -> String {
        format!(
            "0 {id} {id}|{name}|{title}|Aria|Dawn|\\u|0|12.5|180|70|0|1|0|1|3|1|1|1|1|0|0|0|0|55|62|60|"
        )
    }
    fn change(id: u32, key: usize, text: &str) -> String {
        let mut fields = [""; 26];
        fields[key] = text;
        format!("1 {id} {}|", fields.join("|"))
    }
    fn policy() -> Policy {
        Policy {
            browser: true,
            ..Filter::All.into()
        }
    }
    fn multi() -> Policy {
        Policy {
            multiple: true,
            ..policy()
        }
    }
    #[test]
    fn selections_rank_unique_sites_and_reject_hidden_controls() {
        let mut s = Session::default();
        s.ingest(&message(1, "Spotify", "A"), 0);
        let spotify = s.select(policy()).unwrap().0;
        for (id, name) in [
            (2, "Apple Music"),
            (3, "Deezer"),
            (4, "SoundCloud"),
            (5, "TIDAL"),
            (6, "VK"),
            (7, "Bandcamp"),
            (8, "Yandex Music"),
            (9, "YouTube Music"),
            (10, "YouTube Music"),
            (11, "YouTube"),
        ] {
            s.ingest(&message(id, name, &id.to_string()), 1);
        }
        s.ingest(&change(10, 9, "0"), 2);
        s.ingest(&change(2, 25, "100"), 3);
        let songs = s.selections(multi());
        assert_eq!(
            songs
                .iter()
                .map(|(t, _)| t.title.as_str())
                .collect::<Vec<_>>(),
            ["2", "9", "8", "7", "6", "5", "4", "3"]
        );
        assert_eq!(s.selections(policy()), songs[..1]);
        assert!(
            s.command(multi(), spotify.revision, Transport::Next, 1)
                .is_none()
        );
        let mut allowed = Sources::default();
        allowed.include(Source::site(Player::Spotify));
        let only = Policy {
            chosen: allowed,
            ..multi()
        };
        assert_eq!(s.selections(only)[0].0, spotify);
        assert!(
            s.command(only, songs[0].0.revision, Transport::Toggle, 2)
                .is_none()
        );
        let off = Policy {
            browser: false,
            ..multi()
        };
        assert!(s.selections(off).is_empty());
        assert!(
            s.command(off, songs[0].0.revision, Transport::Toggle, 3)
                .is_none()
        );
    }
    #[test]
    fn only_the_top_tab_for_each_site_can_receive_controls() {
        let mut s = Session::default();
        s.ingest(&message(1, "Spotify", "A"), 0);
        let spotify = s.select(policy()).unwrap().0.revision;
        s.ingest(&message(2, "Apple Music", "B"), 1);
        let apple = s.select(policy()).unwrap().0.revision;
        assert!(s.command(policy(), spotify, Transport::Next, 1).is_none());
        assert_eq!(
            s.command(multi(), spotify, Transport::Next, 2).as_deref(),
            Some("1 2 2")
        );
        s.ingest(&message(3, "Spotify", "C"), 2);
        assert!(s.command(multi(), spotify, Transport::Next, 3).is_none());
        assert_eq!(
            s.command(multi(), apple, Transport::Toggle, 4).as_deref(),
            Some("2 4 0 1")
        );
        s.ingest(&change(3, 9, "0"), 3);
        assert_eq!(
            s.command(multi(), spotify, Transport::Seek(6000, 180000), 5)
                .as_deref(),
            Some("1 5 3 6")
        );
        s.ingest(&change(1, 17, "0"), 4);
        assert!(s.command(multi(), spotify, Transport::Next, 6).is_none());
        s.ingest("2 2", 5);
        assert!(s.command(multi(), apple, Transport::Toggle, 7).is_none());
    }
    #[test]
    fn a_session_survives_track_changes_but_never_a_reused_extension_id() {
        let mut s = Session::default();
        s.ingest(&message(7, "Spotify", "A"), 0);
        let first = s.select(policy()).unwrap().0;
        assert!(is_web(first.session_id));
        assert_ne!(first.session_id, first.revision);
        s.ingest(&change(7, 2, "B"), 1);
        let second = s.select(policy()).unwrap().0;
        assert_eq!(first.session_id, second.session_id);
        assert_ne!(first.revision, second.revision);
        assert!(
            s.command(multi(), first.revision, Transport::Toggle, 1)
                .is_none()
        );
        s.ingest("2 7", 2);
        s.ingest(&message(7, "Spotify", "B"), 3);
        let replacement = s.select(policy()).unwrap().0;
        assert_ne!(replacement.session_id, first.session_id);
        assert!(
            s.command(multi(), second.revision, Transport::Toggle, 2)
                .is_none()
        );
    }
    #[test]
    fn a_loading_page_can_identify_its_music_player_later() {
        let mut s = Session::default();
        let loading = "0 9 9|\x01|\x01|\x01|\x01|\x01|2|0|0|100|0|1|0|0|1|0|0|0|0|0|0|0|0|10|10|0|";
        assert!(!s.ingest(loading, 0));
        assert!(s.sources().is_empty());
        assert!(!s.ingest(&change(9, 2, "Unidentified"), 0));
        let ready = "1 9 |Spotify|Song|Artist|||0|15|160|||||||1|||||||||11|11|";
        assert!(s.ingest(ready, 1));
        let (song, _) = s.select(policy()).unwrap();
        assert_eq!(song.name, "Spotify");
        assert!(song.playing && song.toggle && !song.previous);
        assert!(s.ingest(&change(9, 1, "\x01"), 2));
        assert!(s.select(policy()).is_none());
        assert!(s.ingest(ready, 3));
        assert!(
            s.command(policy(), song.revision, Transport::Toggle, 1)
                .is_none()
        );
        s.ingest("2 9", 4);
        assert!(!s.ingest(ready, 5));
        assert!(s.select(policy()).is_none());
        s.ingest(loading, 6);
        s.ingest(&change(9, 1, "YouTube"), 7);
        assert!(!s.ingest(ready, 8));
        assert!(s.sources().is_empty());
    }
    #[test]
    fn an_audible_music_site_outweighs_a_more_recent_muted_site() {
        let mut s = Session::default();
        s.ingest(&message(1, "Spotify", "A"), 0);
        s.ingest(&message(2, "SoundCloud", "B"), 1);
        let old = s.select(policy()).unwrap().0;
        assert_eq!(old.title, "B");
        assert!(s.ingest(&change(2, 9, "0"), 2));
        assert_eq!(s.select(policy()).unwrap().0.title, "A");
        assert!(
            s.command(policy(), old.revision, Transport::Next, 1)
                .is_none()
        );
        assert!(!s.ingest(&change(1, 9, "12"), 3));
        assert!(s.ingest(&change(2, 9, "1"), 4));
        assert_eq!(s.select(policy()).unwrap().0.title, "B");
        s.ingest(&change(2, 6, "1"), 5);
        s.ingest(&change(1, 9, "0"), 6);
        assert_eq!(s.select(policy()).unwrap().0.title, "A");
    }
    #[test]
    fn late_artist_info_and_duplicate_state_do_not_restart_the_song() {
        let mut s = Session::default();
        s.ingest(&message(3, "Apple Music", "A"), 0);
        s.ingest(&change(3, 3, "Updated artist"), 1500);
        s.ingest(&change(3, 6, "0"), 2500);
        s.ingest(&change(3, 6, "1"), 3500);
        assert_eq!(s.select(policy()).unwrap().1.unwrap().at_ms, 16000);
        s.ingest(&change(3, 2, "B"), 4500);
        assert_eq!(s.select(policy()).unwrap().1.unwrap().at_ms, 0);
    }
    #[test]
    fn stopping_and_restarting_a_paused_song_invalidates_old_commands() {
        let mut s = Session::default();
        s.ingest(&message(3, "Apple Music", "A"), 0);
        s.ingest(&change(3, 6, "1"), 100);
        let rev = s.select(policy()).unwrap().0.revision;
        s.ingest(&change(3, 6, "2"), 200);
        assert!(s.select(policy()).is_none());
        s.ingest(&change(3, 6, "1"), 300);
        assert!(s.command(policy(), rev, Transport::Next, 1).is_none());
    }
    #[test]
    fn a_stream_without_duration_keeps_position_silently_until_a_duration_arrives() {
        let mut s = Session::default();
        s.ingest(&message(1, "SoundCloud", "Stream"), 0);
        s.ingest(&change(1, 8, "0"), 500);
        for i in 1..=30 {
            assert!(!s.ingest(&change(1, 7, &i.to_string()), i * 1000));
        }
        assert!(s.select(policy()).unwrap().1.is_none());
        assert!(s.ingest(&change(1, 8, "90"), 30000));
        assert_eq!(s.select(policy()).unwrap().1.unwrap().at_ms, 30000);
    }
    #[test]
    fn a_bad_position_disables_seeking_until_a_valid_sample_arrives() {
        let mut s = Session::default();
        s.ingest(&message(1, "Spotify", "A"), 0);
        let rev = s.select(policy()).unwrap().0.revision;
        for invalid in ["NaN", "Infinity", "-1", "605000"] {
            assert!(s.ingest(&change(1, 7, invalid), 100));
            assert!(s.select(policy()).unwrap().1.is_none());
            assert!(
                s.command(policy(), rev, Transport::Seek(2000, 180000), 1)
                    .is_none()
            );
            assert!(s.ingest(&change(1, 7, "0"), 200));
            assert_eq!(s.select(policy()).unwrap().1.unwrap().at_ms, 0);
            assert!(
                s.command(policy(), rev, Transport::Seek(2000, 180000), 2)
                    .is_some()
            );
        }
    }
    #[test]
    fn only_supported_music_players_are_stored() {
        let mut session = Session::default();
        for name in [
            "YouTube",
            "YouTube Embeds",
            "Netflix",
            "Kinopoisk",
            "Twitch",
            "Other",
        ] {
            session.ingest(&message(9, name, "video"), 0);
            session.ingest(&change(9, 2, "partial"), 1);
            assert!(session.sources().is_empty());
            assert!(session.select(policy()).is_none());
        }
        session.ingest(&message(9, "YouTube Music", r"Rain \| Shine"), 30);
        assert!(session.sources().has(Source::site(Player::Youtube)));
        assert!(session.select(Filter::All.into()).is_none());
        let (song, t) = session.select(policy()).unwrap();
        assert_eq!(song.title, "Rain | Shine");
        assert!(song.playing && song.previous && song.toggle && song.next && song.seekable);
        assert!(!song.can_select());
        assert_eq!(t.unwrap().at_ms, 12500);
        let rev = song.revision;
        assert!(is_web(rev));
        assert_eq!(
            session
                .command(policy(), rev, Transport::Toggle, 3)
                .as_deref(),
            Some("9 3 0 1")
        );
        assert_eq!(
            session
                .command(policy(), rev, Transport::Next, 4)
                .as_deref(),
            Some("9 4 2")
        );
        assert_eq!(
            session
                .command(policy(), rev, Transport::Seek(36000, 180000), 5)
                .as_deref(),
            Some("9 5 3 36")
        );
        assert!(
            session
                .command(policy(), rev, Transport::Seek(500000, 180000), 5)
                .is_none()
        );
        session.ingest(&change(9, 7, "13"), 500);
        assert_eq!(session.select(policy()).unwrap().0.revision, rev);
        session.ingest(&change(9, 2, "new song"), 600);
        assert!(
            session
                .command(policy(), rev, Transport::Previous, 6)
                .is_none()
        );
        session.ingest(&change(9, 1, "YouTube"), 610);
        assert!(session.sources().is_empty());
    }
    #[test]
    fn only_a_capable_connected_site_with_a_known_volume_accepts_wheel_targets() {
        let mut s = Session::default();
        assert!(s.ingest(&message(9, "YouTube Music", "Song"), 0));
        let t = s.select(policy()).unwrap().0;
        assert!(t.audio_app.is_none());
        assert_eq!(t.site_volume, None);
        assert!(
            s.command(policy(), t.revision, Transport::Volume(95), 2)
                .is_none()
        );
        assert!(s.ingest(&change(9, 19, "1"), 1));
        let t = s.select(policy()).unwrap().0;
        assert_eq!(t.site_volume, Some(70));
        assert_eq!(
            s.command(policy(), t.revision, Transport::Volume(68), 3)
                .as_deref(),
            Some("9 3 4 68")
        );
        assert!(
            s.command(policy(), t.revision, Transport::Volume(105), 4)
                .is_none()
        );
        assert!(s.ingest(&change(9, 9, "68"), 3));
        assert_eq!(s.select(policy()).unwrap().0.site_volume, Some(68));
        assert_eq!(s.select(policy()).unwrap().0.revision, t.revision);
        assert!(!s.ingest(&change(9, 9, "68"), 4));
        for v in ["nan", "101", "-2", "garbage"] {
            s.ingest(&change(9, 9, v), 5);
            assert!(
                s.command(policy(), t.revision, Transport::Volume(38), 6)
                    .is_none()
            );
        }
        assert!(s.ingest(&change(9, 9, "0"), 6));
        assert_eq!(s.select(policy()).unwrap().0.site_volume, Some(0));
        assert!(s.ingest("2 9", 7));
        assert!(
            s.command(policy(), t.revision, Transport::Volume(2), 7)
                .is_none()
        );
    }
    #[test]
    fn continuous_timing_updates_do_not_wake_the_media_thread() {
        let mut s = Session::default();
        assert!(s.ingest(&message(1, "YouTube Music", "Song"), 0));
        for n in 1..=90 {
            assert!(!s.ingest(&change(1, 7, &(12 + n).to_string()), n * 1000));
        }
        assert!(s.ingest(&change(1, 7, "127"), 91000));
        assert_eq!(s.select(policy()).unwrap().1.unwrap().at_ms, 127000);
        assert!(s.ingest(&change(1, 6, "1"), 91500));
        assert!(!s.ingest(&change(1, 7, "127.5"), 92000));
        assert!(s.ingest(&change(1, 7, "55"), 93000));
        assert!(s.ingest(&change(1, 25, "2000"), 94000));
    }
    #[test]
    fn timer_ticks_do_not_steal_the_active_music_site() {
        let mut s = Session::default();
        for (id, name) in [(1, "Spotify"), (2, "YouTube Music")] {
            s.ingest(&message(id, name, "Song"), 0);
        }
        let rev = s.select(policy()).unwrap().0.revision;
        for i in 1..=8 {
            s.ingest(&change(1 + i % 2, 7, "13"), 500);
            assert_eq!(s.select(policy()).unwrap().0.revision, rev);
        }
        s.ingest(&change(1, 25, "91"), 750);
        assert_eq!(s.select(policy()).unwrap().0.name, "Spotify");
    }
    #[test]
    fn binary_pngs_are_scoped_to_the_advertised_music_player() {
        let mut s = Session::default();
        let mut bytes = 7u32.to_le_bytes().to_vec();
        {
            let mut enc = png::Encoder::new(&mut bytes, 4, 4);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header()
                .unwrap()
                .write_image_data(&[207, 82, 37, 255].repeat(16))
                .unwrap();
        }
        s.picture(&bytes);
        s.ingest(&message(7, "YouTube", "Ignored"), 0);
        assert!(s.select(policy()).is_none());
        s.picture(&bytes);
        s.ingest(&message(9, "SoundCloud", "Ocean"), 1);
        assert!(s.select(policy()).unwrap().0.cover.is_none());
        s.picture(&bytes);
        s.ingest(&message(7, "Apple Music", "Rain"), 2);
        s.ingest(&change(7, 25, "88"), 3);
        let art = s.select(policy()).unwrap().0.cover.unwrap();
        assert_eq!(art.len(), 80 * 80 * 4);
        assert_eq!(&art[..4], &[37, 82, 207, 255]);
        let rev = s.select(policy()).unwrap().0.revision;
        s.ingest(&change(7, 5, "\x01"), 4);
        assert!(s.select(policy()).unwrap().0.cover.is_none());
        assert!(s.command(policy(), rev, Transport::Next, 1).is_some());
        s.picture(&bytes);
        s.ingest("2 7", 5);
        s.ingest(&message(7, "Apple Music", "New"), 6);
        s.ingest(&change(7, 25, "99"), 7);
        assert!(s.select(policy()).unwrap().0.cover.is_none());
    }
    #[test]
    fn simultaneous_players_filter_transports_and_clear_on_disconnect() {
        let mut s = Session::default();
        s.ingest(&message(1, "Spotify", "Song"), 0);
        s.ingest(&message(2, "SoundCloud", "Ocean"), 1);
        s.ingest(&change(2, 25, "81"), 2);
        s.ingest(&change(2, 17, "0"), 3);
        let (t, _) = s.select(policy()).unwrap();
        assert_eq!(t.name, "SoundCloud");
        assert!(
            s.command(policy(), t.revision, Transport::Next, 1)
                .is_none()
        );
        let mut cfg = crate::storage::Settings {
            web_music: true,
            ..Default::default()
        };
        let desktop = Source::app(Player::Spotify);
        let website = Source::site(Player::Spotify);
        let mut available = s.sources();
        available.include(desktop);
        cfg.toggle_all_sources();
        cfg.toggle_available_source(desktop, available);
        assert!(cfg.music().only(desktop));
        assert!(s.select(cfg.music()).is_none());
        assert!(
            s.command(cfg.music(), t.revision, Transport::Toggle, 2)
                .is_none()
        );
        cfg.toggle_available_source(website, available);
        assert!(cfg.music().allows(desktop));
        assert_eq!(s.select(cfg.music()).unwrap().0.name, "Spotify");
        cfg.toggle_available_source(desktop, available);
        assert!(cfg.music().only(website));
        assert!(
            s.command(cfg.music(), t.revision, Transport::Toggle, 2)
                .is_none()
        );
        assert!(!s.select(cfg.music()).unwrap().0.can_select());
        s.ingest("2 2", 100);
        assert_eq!(s.select(policy()).unwrap().0.name, "Spotify");
        s.ingest("2 1", 200);
        assert!(s.select(policy()).is_none());
    }
    #[test]
    fn empty_missing_and_malformed_web_fields_fail_closed() {
        let mut s = Session::default();
        for packet in [
            "",
            "2",
            "0 2 bogus",
            "1 5 ",
            "0 x x|Spotify|bad|",
            "4 1",
            "0 1 1|YouTube Music|song|",
        ] {
            s.ingest(packet, 0);
        }
        assert!(s.sources().is_empty());
        s.ingest(&message(2, "Apple Music", "Rain"), 0);
        let rev = s.select(policy()).unwrap().0.revision;
        s.ingest(&change(2, 3, "\x01"), 50);
        assert_eq!(s.select(policy()).unwrap().0.artist, "");
        s.ingest(&change(2, 6, "12"), 100);
        assert!(s.select(policy()).is_none());
        assert!(s.command(policy(), rev, Transport::Toggle, 2).is_none());
        s.ingest(&message(2, "YouTube Music", "Song"), 0);
        s.ingest("0 2 2|YouTube|bad", 0);
        assert!(s.select(policy()).is_none());
    }
}
