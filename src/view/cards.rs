use super::*;
pub(super) const FILTERS: [(&str, Action); 4] = [
    ("Все", Action::SetFilter(Filter::All)),
    ("Spotify", Action::SetFilter(Filter::Spotify)),
    ("Приложения", Action::SetFilter(Filter::NoBrowsers)),
    ("Браузеры", Action::SetFilter(Filter::Browsers)),
];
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
        p.header(
            Page::Media,
            if track.name.is_empty() {
                "Медиа"
            } else {
                track.name
            },
        );
        let empty = if self.cfg.filter == Filter::Spotify {
            "Откройте Spotify"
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
            "Или измените фильтр ниже"
        } else if track.artist.is_empty() {
            if track.playing {
                "Воспроизводится"
            } else {
                "На паузе"
            }
        } else {
            &track.artist
        };
        let art = R(19, 56, 66, 66);
        if self.cfg.artwork_colors
            && let Some(data) = track.cover.as_ref()
        {
            p.s.glow(art, data, t.accent, self.cfg.light);
        }
        self.art(p, art);
        p.s.left(R(98, 66, 235, 24), title, 16, 600, t.ink);
        p.s.left(R(98, 92, 235, 21), artist, 13, 400, t.muted);
        let dy = if let Some(line) = self.timeline {
            let at = self
                .preview_time
                .unwrap_or_else(|| line.elapsed(self.clock_ms, track.playing));
            let x = (316.0 * at as f64 / line.total_ms.max(1) as f64)
                .round()
                .clamp(0., 316.) as i32;
            let seek = Action::Seek(track.revision);
            let enabled = line.seek.is_some() && track.seekable;
            p.s.fill(R(20, 141, 317, 4), 2, t.edge);
            p.s.fill(R(20, 141, x, 4), 2, t.accent);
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
        if track.toggle {
            p.s.fill(
                R(157, 130 + dy, 42, 42),
                21,
                blend(t.surface, t.accent, 0.22),
            );
        }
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
            "Демонстрация · управление отключено"
        } else if self.spotify_track() && !self.cfg.spotify_library {
            "Звезда · повторное нажатие снимет отметку"
        } else {
            "Источники воспроизведения"
        };
        p.s.left(R(18, 180 + dy, 323, 22), note, 12, 400, t.muted);
        p.segment(
            R(16, 210 + dy, 324, 36),
            &FILTERS,
            Action::SetFilter(self.cfg.filter),
        );
    }
}
