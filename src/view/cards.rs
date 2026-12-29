use super::*;
const FILTERS: [(&str, Action); 4] = [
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
    pub(super) fn device_card(&self, p: &mut Paint) {
        let t = p.t;
        let (value, pct, fresh) = self.level();
        let ink = if fresh { t.ink } else { t.muted };
        p.header(Page::Battery, "Устройства");
        p.s.fill(R(16, 55, 324, 84), 8, t.surface);
        p.s.ring(
            R(29, 72, 48, 48),
            3,
            pct.unwrap_or_default() as f32 / 100.,
            t.raised,
            if fresh { t.accent } else { t.dim },
        );
        p.s.icon(R(29, 72, 48, 48), '\u{e962}', 24, ink);
        p.s.left(R(90, 73, 170, 24), "Беспроводная мышь", 14, 600, ink);
        p.s.right(R(260, 72, 65, 26), &value, 17, 600, ink);
        let status = match self.battery {
            Display::Live(b) if b.charging => "Заряжается".into(),
            Display::Live(_) => "Подключена".into(),
            Display::LastKnown(_) => self
                .battery_at
                .map(|at| format!("Было {} мин назад", ((p.now - at) / 60).max(0)))
                .unwrap_or_else(|| "Нет связи".into()),
            Display::Unknown => "Нет данных с приёмника".into(),
        };
        p.s.left(R(90, 98, 224, 20), &status, 13, 400, t.muted);
        p.s.left(R(19, 148, 300, 22), "Индикатор на панели", 13, 400, t.muted);
        p.segment(
            R(16, 176, 324, 36),
            &[
                ("Кольцо", Action::Style(BatteryStyle::Ring)),
                ("Шкала", Action::Style(BatteryStyle::Bar)),
                ("Число", Action::Style(BatteryStyle::Number)),
            ],
            Action::Style(self.cfg.style),
        );
    }
    pub(super) fn provider_settings(&self, p: &mut Paint) {
        let t = p.t;
        p.header(Page::Providers, "Лимиты AI");
        p.s.left(
            R(19, 50, 316, 22),
            "Показывать на панели задач",
            13,
            500,
            t.muted,
        );
        let ids = self.providers();
        let height = 38 * ids.len().max(1) as i32;
        p.s.fill(R(16, 80, 324, height), 8, t.surface);
        if ids.is_empty() {
            p.s.left(
                R(30, 80, 284, 38),
                "Нет подключённых клиентов",
                13,
                500,
                t.dim,
            );
        }
        for (index, i) in ids.into_iter().enumerate() {
            let (id, name) = CLIENTS[i];
            let y = 82 + 38 * index as i32;
            let on = self.cfg.provider_visible(id);
            p.s.brand(R(30, y + 9, 16, 16), id, self.cfg.light);
            p.s.left(
                R(56, y, 213, 33),
                name,
                14,
                500,
                if on { t.ink } else { t.dim },
            );
            toggle(p, y, Action::ShowProvider(i), on);
        }
        let y = 80 + height;
        p.s.left(
            R(19, y + 13, 318, 22),
            "Какой остаток показывать",
            13,
            500,
            t.muted,
        );
        p.segment(
            R(16, y + 41, 324, 36),
            &[
                ("5 часов", Action::SelectPriority(Priority::Short)),
                ("Неделя", Action::SelectPriority(Priority::Weekly)),
                ("Минимум", Action::SelectPriority(Priority::Lowest)),
            ],
            Action::SelectPriority(self.cfg.priority),
        );
        p.s.left(
            R(19, y + 84, 319, 20),
            match self.cfg.priority {
                Priority::Short => "Сначала 5 часов, если такой период доступен",
                Priority::Weekly => "Сначала неделя, если такой период доступен",
                Priority::Lowest => "Наименьший остаток среди активных лимитов",
            },
            12,
            500,
            t.muted,
        );
        let r = R(16, y + 118, 324, 33);
        p.button(r, Action::Open(Page::Limits), t.surface, 6);
        p.s.center(r, "Открыть все лимиты", 13, 600, t.ink);
    }
    pub(super) fn options(&self, p: &mut Paint) {
        let t = p.t;
        let c = &self.cfg;
        p.header(Page::Settings, "Настройки Barlets");
        p.segment(
            R(16, 53, 324, 36),
            &[
                ("Тёмные окна", Action::Light(false)),
                ("Светлые окна", Action::Light(true)),
            ],
            Action::Light(c.light),
        );
        p.s.left(R(19, 100, 310, 21), "На панели задач", 13, 400, t.muted);
        p.s.fill(R(16, 127, 324, 116), 8, t.surface);
        for (i, (label, a, page, on)) in [
            ("Заряд мыши", Action::Battery, Page::Battery, c.battery),
            ("Лимиты AI", Action::Ai, Page::Providers, c.ai),
            ("Плеер", Action::Media, Page::Media, c.media),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 129 + i as i32 * 38;
            if on {
                p.button(R(21, y, 245, 35), Action::Open(page), t.surface, 5);
                p.s.icon(R(230, y, 24, 35), '\u{e76c}', 11, t.dim);
            }
            p.s.left(
                R(30, y, 191, 35),
                label,
                14,
                500,
                if on { t.ink } else { t.dim },
            );
            toggle(p, y, a, on);
        }
        p.s.left(
            R(19, 251, 242, 32),
            "Анимация при воспроизведении",
            13,
            400,
            t.ink,
        );
        toggle(p, 250, Action::Motion, c.motion);
        p.s.left(R(19, 285, 240, 32), "Только значок в трее", 13, 400, t.ink);
        toggle(p, 284, Action::Tray, c.tray_only);
        p.s.left(R(19, 323, 310, 20), "Источники медиа", 13, 400, t.muted);
        p.segment(R(16, 349, 324, 36), &FILTERS, Action::SetFilter(c.filter));
        let rescan = R(16, 405, 197, 32);
        p.button(rescan, Action::Rescan, t.surface, 6);
        p.s.center(
            rescan,
            if self.status.is_empty() {
                "Обновить расположение"
            } else {
                &self.status
            },
            13,
            500,
            t.ink,
        );
        let quit = R(224, 405, 116, 32);
        p.button(quit, Action::Quit, t.surface, 6);
        p.s.center(quit, "Выйти", 13, 500, t.ink);
    }
}
fn toggle(p: &mut Paint, y: i32, action: Action, on: bool) {
    let t = p.t;
    let r = R(278, y, 53, 33);
    p.target(r, action);
    let color = if on { t.accent } else { t.raised };
    p.s.fill(
        R(289, y + 8, 36, 19),
        10,
        if p.hover == Some(action) {
            blend(color, t.ink, 0.2)
        } else {
            color
        },
    );
    p.s.fill(
        R(if on { 309 } else { 292 }, y + 11, 13, 13),
        7,
        if on { t.contrast } else { t.muted },
    );
}
