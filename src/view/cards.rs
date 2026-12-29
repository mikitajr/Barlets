use super::*;
pub(super) const FILTERS: [(&str, Action); 4] = [
    ("Все", Action::SetFilter(Filter::All)),
    ("Spotify", Action::SetFilter(Filter::Spotify)),
    ("Приложения", Action::SetFilter(Filter::NoBrowsers)),
    ("Браузеры", Action::SetFilter(Filter::Browsers)),
];
impl Ui {
    pub(super) fn player(&self, p: &mut Paint) {
        let t = p.t;
        let track = &self.track;
        p.header(Page::Media, "Медиа");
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
        self.art(p, R(19, 58, 64, 64));
        p.s.left(R(98, 66, 235, 24), title, 16, 600, t.ink);
        p.s.left(R(98, 92, 235, 21), artist, 13, 400, t.muted);
        for (x, a) in [
            (116, Transport::Previous),
            (178, Transport::Toggle),
            (240, Transport::Next),
        ] {
            p.transport(track, R(x - 20, 131, 40, 40), a);
        }
        if self.spotify_track() {
            self.star(p, R(296, 131, 40, 40));
        }
        let note = if !self.status.is_empty() {
            &self.status
        } else if self.demo {
            "Демонстрация · управление отключено"
        } else {
            "Источники воспроизведения"
        };
        p.s.left(R(18, 180, 323, 22), note, 12, 400, t.muted);
        p.segment(
            R(16, 210, 324, 36),
            &FILTERS,
            Action::SetFilter(self.cfg.filter),
        );
    }
}
