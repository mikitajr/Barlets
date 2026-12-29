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
    pub(super) fn player(&self, p: &mut Paint) {
        let t = p.t;
        let track = &self.track;
        p.header(if track.name.is_empty() {
            "Медиа"
        } else {
            track.name
        });
        let music = self.cfg.music();
        let empty = if self.spotify_installed()
            && music.only(crate::music::Source::app(crate::music::Player::Spotify))
        {
            "Откройте Spotify"
        } else if self.cfg.filter == Filter::Browsers && !self.cfg.web_music {
            "Подключите браузер"
        } else if self.cfg.music_selection.is_some_and(|s| s.is_empty()) {
            "Выберите плеер"
        } else {
            "Включите музыку"
        };
        let title = if track.source.is_none() {
            empty
        } else if track.title.is_empty() {
            "Без названия"
        } else {
            &track.title
        };
        let artist = if track.source.is_none() {
            "Настройки в разделе «Источники»"
        } else if track.artist.is_empty() {
            if track.playing {
                "Воспроизводится"
            } else {
                "На паузе"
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
        self.art(p, art);
        p.s.left(R(106, 63, 231, 27), title, 17, 650, t.ink);
        p.s.left(R(106, 91, 231, 22), artist, 14, 500, t.dim);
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
        if self.spotify_track() {
            self.star(p, R(296, 131 + dy, 40, 40));
        }
        let note = if !self.status.is_empty() {
            &self.status
        } else if self.demo {
            "Управление в примере отключено"
        } else if self.spotify_track() && !self.cfg.spotify_library {
            if self.checking_liked {
                "Проверяем избранное…"
            } else if self.favorite == Favorite::Unknown && self.cfg.spotify_shortcut {
                "Клавиши меняют статус в избранном"
            } else {
                self.favorite.label()
            }
        } else {
            "Выбор источников"
        };
        let can_check = self.spotify_track()
            && !self.cfg.spotify_library
            && !self.demo
            && !self.saving
            && !self.checking_liked
            && self.status.is_empty();
        p.s.left(
            R(18, 180 + dy, if can_check { 279 } else { 323 }, 22),
            note,
            12,
            500,
            t.dim,
        );
        if can_check {
            p.head_icon(
                R(302, 177 + dy, 28, 28),
                Action::CheckLiked,
                Mark::Refresh,
                16,
            );
        }
        self.music_picker(p, R(16, 210 + dy, 324, 36));
    }
}
