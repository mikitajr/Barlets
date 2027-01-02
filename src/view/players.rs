//! Selection belongs to the detail card. Playback rank never moves its controls.
use super::{Track, Ui};
use crate::media::Timeline;
type Song = (Track, Option<Timeline>);

/// An earlier observation of the same track cannot supersede a later one.
/// Seeks may move the position backwards. A wall clock adjustment must also
/// allow a session to publish again instead of pinning it to a future stamp.
fn older(current: Option<Timeline>, next: Option<Timeline>, now: i64) -> bool {
    matches!((current, next), (Some(last), Some(new))
        if last.updated_ms <= now && new.updated_ms < last.updated_ms)
}

impl Ui {
    pub fn set_player_seek_previews(&mut self, previews: Vec<(u64, u64, Timeline)>) {
        self.player_motion.seek_previews = previews;
    }

    /// The card drag takes priority over an outstanding wheel target. Grouped
    /// cells otherwise read only the preview belonging to their own revision.
    pub(super) fn player_position(&self, track: &Track, line: Timeline) -> i64 {
        if track.revision == self.track.revision
            && let Some(at) = self.preview_time
        {
            return at;
        }
        self.player_motion
            .seek_previews
            .iter()
            .find(|(session, revision, _)| {
                *session == track.session_id && *revision == track.revision
            })
            .map_or_else(
                || line.elapsed(self.clock_ms, track.playing),
                |(_, _, target)| target.elapsed(self.clock_ms, track.playing),
            )
    }

    pub fn player_tracks(&self) -> impl Iterator<Item = &Track> {
        std::iter::once(&self.track)
            .filter(|t| self.players.is_empty() && t.source.is_some())
            .chain(self.players.iter().map(|(track, _)| track))
    }

    pub fn player_by_id(&self, id: u64) -> Option<(&Track, Option<Timeline>)> {
        if self.players.is_empty() {
            return (self.track.session_id == id && self.track.source.is_some())
                .then_some((&self.track, self.timeline));
        }
        self.players
            .iter()
            .find(|(t, _)| t.session_id == id)
            .map(|(t, line)| (t, *line))
    }

    /// Keep a focused session through title and artwork changes. The worker
    /// provides an empty list when no allowed session exists.
    pub fn bind_players(&mut self, mut songs: Vec<Song>) -> Song {
        // A refresh of one session also carries snapshots of its neighbors.
        for (track, line) in &mut songs {
            if let Some((old, progress)) = self.player_by_id(track.session_id)
                && old.revision == track.revision
                && older(progress, *line, self.clock_ms)
            {
                *line = progress;
            }
        }
        if songs.len() <= 1 {
            self.players = Vec::new();
            return songs.pop().unwrap_or_default();
        }
        let pos = songs
            .iter()
            .position(|(t, _)| t.session_id == self.track.session_id)
            .unwrap_or_default();
        self.players = songs;
        self.players[pos].clone()
    }

    pub fn select_player(&mut self, session_id: u64) -> bool {
        let Some((track, timeline)) = self.player_by_id(session_id) else {
            return false;
        };
        self.track = track.clone();
        self.timeline = timeline;
        self.preview_time = None;
        true
    }

    pub fn update_timeline(&mut self, revision: u64, line: Option<Timeline>) -> bool {
        let selected = self.track.source.is_some() && self.track.revision == revision;
        if !self.players.is_empty() {
            let Some((_, last)) = self
                .players
                .iter_mut()
                .find(|(t, _)| t.revision == revision)
            else {
                return false;
            };
            if *last == line || older(*last, line, self.clock_ms) {
                return false;
            }
            *last = line;
        } else if !selected || self.timeline == line || older(self.timeline, line, self.clock_ms) {
            return false;
        }
        if selected {
            self.timeline = line;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        canvas::Surface,
        layout::Widget,
        media::Transport,
        model::Kind,
        view::{Action, Page},
    };
    fn song(id: u64, rev: u64) -> Song {
        let mut ui = Ui::demo(1000);
        ui.track.session_id = id;
        ui.track.revision = rev;
        ui.track.source = Some(if id == 1 {
            Kind::Spotify
        } else {
            Kind::Browser
        });
        ui.track.name = if id == 1 { "Spotify" } else { "Browser" };
        ui.timeline.as_mut().unwrap().at_ms = 100 * rev as i64;
        (ui.track, ui.timeline)
    }
    #[test]
    fn wheel_previews_follow_only_their_own_session_revision() {
        let mut ui = Ui::default();
        (ui.track, ui.timeline) = ui.bind_players(vec![song(2, 10), song(3, 11)]);
        ui.clock_ms = 1_000_000;
        let (track, line) = ui.player_by_id(3).unwrap();
        let track = track.clone();
        let line = line.unwrap();
        let target = Timeline {
            at_ms: 55_000,
            updated_ms: ui.clock_ms,
            ..line
        };
        ui.set_player_seek_previews(vec![(3, 11, target)]);
        assert_eq!(ui.player_position(&track, line), 55_000);
        assert_ne!(ui.player_position(&ui.track, ui.timeline.unwrap()), 55_000);
        let mut changed = track.clone();
        changed.revision += 1;
        assert_eq!(
            ui.player_position(&changed, line),
            line.elapsed(ui.clock_ms, changed.playing)
        );
        assert!(ui.select_player(3));
        ui.preview_time = Some(22_000);
        assert_eq!(ui.player_position(&ui.track, line), 22_000);
    }
    #[test]
    fn selection_is_independent_of_order_and_seeks_are_scoped_to_revisions() {
        let mut ui = Ui::default();
        (ui.track, ui.timeline) = ui.bind_players(vec![song(2, 10), song(3, 11), song(4, 12)]);
        assert!(ui.select_player(3));
        assert_eq!(ui.timeline, song(3, 11).1);
        assert!(ui.update_timeline(10, None));
        assert_eq!(ui.timeline, song(3, 11).1);
        assert!(ui.player_by_id(2).unwrap().1.is_none());
        assert!(!ui.select_player(88));
        assert_eq!(ui.track.session_id, 3);
        (ui.track, ui.timeline) = ui.bind_players(vec![song(2, 10), song(3, 13)]);
        assert_eq!(ui.track.revision, 13);
        assert!(!ui.update_timeline(11, None));
        assert_eq!(
            ui.player_tracks().map(|t| t.session_id).collect::<Vec<_>>(),
            [2, 3]
        );
        (ui.track, ui.timeline) = ui.bind_players(vec![song(2, 10)]);
        assert!(ui.players.is_empty());
        assert_eq!(ui.player_tracks().count(), 1);
        (ui.track, ui.timeline) = ui.bind_players(vec![]);
        assert_eq!(ui.player_tracks().count(), 0);
    }
    #[test]
    fn a_late_progress_sample_cannot_move_a_session_back_but_an_actual_seek_can() {
        let mut ui = Ui {
            clock_ms: 20_000,
            ..Ui::default()
        };
        let mut current = song(1, 11);
        let mut last = current.1.unwrap();
        last.updated_ms = 9_000;
        last.at_ms = 14_000;
        current.1 = Some(last);
        (ui.track, ui.timeline) = ui.bind_players(vec![current.clone(), song(2, 12)]);
        let old = Timeline {
            at_ms: 900,
            updated_ms: 8_000,
            ..last
        };
        assert!(!ui.update_timeline(11, Some(old)));
        current.1 = Some(old);
        (ui.track, ui.timeline) = ui.bind_players(vec![current.clone(), song(2, 13)]);
        assert_eq!(ui.timeline, Some(last));
        let seek = Timeline {
            updated_ms: 10_000,
            ..old
        };
        assert!(ui.update_timeline(11, Some(seek)));
        (ui.track, ui.timeline) = ui.bind_players(vec![current]);
        assert_eq!(ui.timeline, Some(seek));
        assert!(!ui.update_timeline(11, Some(old)));
        (ui.track, ui.timeline) = ui.bind_players(vec![song(1, 14)]);
        assert_eq!(ui.timeline, song(1, 14).1);
    }
    #[test]
    fn one_group_gives_every_visible_session_its_own_actions() {
        let page = Some(Page::Strip(Widget::Player));
        let mut ui = Ui::demo(1_000);
        ui.cfg.multiple_players = true;
        for count in 2..=crate::music::MAX_SESSIONS as u64 {
            (ui.track, ui.timeline) =
                ui.bind_players((1..=count).map(|id| song(id, id + 40)).collect());
            let w = ui.size(page).0;
            assert!(w <= 460);
            for dpi in [96, 120, 144, 192] {
                let mut s = Surface::new(w, 40, dpi).unwrap();
                let hits = ui.draw(&mut s, page, 1_000, None);
                for id in 1..=count {
                    assert!(
                        hits.contains(Action::OpenPlayer(id)),
                        "missing {id} of {count}"
                    );
                    assert!(hits.contains(Action::PlayerControl(id + 40, Transport::Toggle)));
                    if count <= 4 {
                        assert!(hits.contains(Action::PlayerControl(id + 40, Transport::Previous)));
                        assert!(hits.contains(Action::PlayerControl(id + 40, Transport::Next)));
                    }
                }
                assert!(!hits.contains(Action::Control(Transport::Toggle)));
                for x in 0..w {
                    let cells = hits.0.iter().filter(|(r, _)| r.hit(x, 20)).count();
                    assert_eq!(cells, 1, "{count} players at {x} of {w}");
                }
            }
        }
    }
}
