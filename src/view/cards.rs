use super::*;
fn clock(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}
impl Ui {
    pub(super) fn track_brand(&self) -> Option<crate::music::Player> {
        self.track.source?;
        crate::music::Player::from_label(self.track.name)
    }
    pub(super) fn player_caption(&self) -> &'static str {
        self.track_brand()
            .map_or(self.track.name, crate::music::Player::caption)
    }
    fn can_copy_track(&self) -> bool {
        self.track.source.is_some()
            && self
                .track
                .title
                .chars()
                .any(|c| !c.is_whitespace() && !c.is_control())
    }
    pub fn track_credit(&self, revision: u64) -> Option<String> {
        if self.track.revision != revision || !self.can_copy_track() {
            return None;
        }
        let mut line = String::new();
        for part in [&self.track.artist, &self.track.title] {
            for (i, word) in part
                .split(|c: char| c.is_control() || c.is_whitespace())
                .filter(|w| !w.is_empty())
                .enumerate()
            {
                if i > 0 {
                    line.push(' ');
                } else if !line.is_empty() {
                    line.push_str(" — ");
                }
                line.push_str(word);
            }
        }
        Some(line)
    }
    pub(super) fn player(&self, p: &mut Paint) {
        let t = p.t;
        let track = &self.track;
        let label = if track.name.is_empty() {
            crate::tr!(music_media)
        } else {
            self.player_caption()
        };
        if track.cover.is_some()
            && let Some(player) = self.track_brand()
        {
            p.s.player_brand(R(18, 14, 22, 22), player, self.cfg.light);
            p.header_at(label, 48);
        } else {
            p.header(label);
        }
        let music = self.cfg.music();
        let empty = if self.spotify_installed()
            && music.only(crate::music::Source::app(crate::music::Player::Spotify))
        {
            crate::tr!(music_open_spotify)
        } else if self.cfg.filter == crate::model::Filter::Browsers && !self.cfg.web_music {
            crate::tr!(music_connect_browser)
        } else if self.cfg.music_selection.is_some_and(|s| s.is_empty()) {
            crate::tr!(music_pick_player)
        } else {
            crate::tr!(music_play)
        };
        let title = if track.source.is_none() {
            empty
        } else if track.title.is_empty() {
            crate::tr!(music_untitled)
        } else {
            &track.title
        };
        let artist = if track.source.is_none() {
            crate::tr!(music_source_help)
        } else if track.artist.is_empty() {
            if track.playing {
                crate::tr!(music_is_playing)
            } else {
                crate::tr!(music_is_paused)
            }
        } else {
            &track.artist
        };
        let art = R(19, 53, 72, 72);
        if self.cfg.artwork_colors
            && let Some(data) = track.cover.as_ref()
        {
            p.s.glow(art, data, t.accent, self.cfg.light);
        }
        self.art(p, art, self.cfg.light);
        p.s.left(R(106, 63, 231, 27), title, 17, 650, t.ink);
        let artist_size = if track.source.is_none() { 13 } else { 14 };
        p.s.left(R(106, 91, 231, 22), artist, artist_size, 500, t.dim);
        let dy = if let Some(line) = self.timeline {
            let at = self
                .preview_time
                .unwrap_or_else(|| line.elapsed(self.clock_ms, track.playing));
            let x = (316.0 * at as f64 / line.total_ms.max(1) as f64)
                .round()
                .clamp(0., 316.) as i32;
            let seek = Action::Seek(track.revision);
            let enabled = line.seek.is_some() && track.seekable;
            p.s.fill(R(20, 140, 317, 6), 2, t.edge);
            p.s.fill(R(20, 140, x, 6), 2, t.accent);
            if enabled {
                p.target(R(20, 131, 317, 24), seek);
                let radius = if p.hover == Some(seek) || self.preview_time.is_some() {
                    6
                } else {
                    4
                };
                p.s.fill(
                    R(20 + x - radius, 143 - radius, radius * 2, radius * 2),
                    radius,
                    t.accent,
                );
            }
            p.s.left(R(19, 150, 90, 19), &clock(at), 12, 500, t.muted);
            p.s.right(R(248, 150, 89, 19), &clock(line.total_ms), 12, 500, t.muted);
            44
        } else {
            0
        };
        for (x, a) in [
            (116, Transport::Previous),
            (178, Transport::Toggle),
            (240, Transport::Next),
        ] {
            p.transport(track, R(x - 20, 131 + dy, 40, 40), a);
        }
        let copy = Action::CopyTrack(track.revision);
        if self.can_copy_track() {
            let r = R(20, 131 + dy, 40, 40);
            p.bare(r, copy);
            p.s.mark(
                r.inset(10),
                Mark::Copy,
                if p.hover == Some(copy) {
                    t.accent
                } else {
                    t.muted
                },
            );
        }
        if self.spotify_track() {
            self.star(p, R(296, 131 + dy, 40, 40));
        }
        let note = if !self.status.is_empty() {
            &self.status
        } else if p.hover == Some(copy) {
            crate::tr!(music_copy_track)
        } else if self.demo {
            crate::tr!(music_demo)
        } else if self.spotify_track() && !self.cfg.spotify_library {
            if self.checking_liked {
                crate::tr!(music_checking)
            } else if self.favorite == Favorite::Unknown && self.cfg.spotify_shortcut {
                crate::tr!(music_shortcut)
            } else {
                self.favorite.label()
            }
        } else {
            crate::tr!(music_source_choice)
        };
        let can_check = self.spotify_track()
            && !self.cfg.spotify_library
            && !self.demo
            && !self.saving
            && self.status.is_empty();
        let expanded = self.refreshes.showing(Action::CheckLiked);
        p.s.left(
            R(
                18,
                180 + dy,
                if can_check && expanded {
                    198
                } else if can_check {
                    279
                } else {
                    323
                },
                22,
            ),
            note,
            12,
            500,
            t.dim,
        );
        if can_check {
            let width = if expanded { 110 } else { 28 };
            self.refresh_button(
                p,
                R(330 - width, 177 + dy, width, 28),
                Action::CheckLiked,
                expanded.then_some(crate::tr!(cfg_check)),
                self.checking_liked,
            );
        }
        self.music_picker(p, R(16, 210 + dy, 324, 36));
    }
}
