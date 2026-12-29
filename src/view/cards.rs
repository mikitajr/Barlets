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
        p.s.fill(R(18, 65, 356, 124), 19, t.surface);
        let source = match track.source {
            Some(Kind::Spotify) => "Spotify",
            Some(Kind::Browser) => "Браузер",
            Some(Kind::App) => "Приложение",
            None => "Нет сессии",
        };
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
        // Abstract equalizer graphic, independent of track contents and audio samples.
        p.s.fill(R(33, 81, 92, 92), 16, 0x453262);
        let values = [23, 38, 61, 44, 21, 32, 55, 37, 18, 26, 46, 57, 38];
        for i in 0..9 {
            let offset = if track.playing && self.cfg.motion {
                (self.frame % 13) as usize
            } else {
                0
            };
            let h = values[(i + offset) % 13];
            let c = match i {
                0..=2 => LILAC,
                3..=5 => LIME,
                _ => PEACH,
            };
            p.s.fill(R(47 + i as i32 * 7, 127 - h / 2, 4, h), 2, c);
        }
        p.s.left(R(143, 84, 210, 21), source, 13, 600, t.lime);
        p.s.left(R(142, 106, 210, 31), title, 21, 700, t.ink);
        p.s.left(R(143, 139, 210, 22), artist, 14, 450, t.muted);
        for (x, a, ok, icon) in [
            (112, Transport::Previous, track.previous, '\u{e892}'),
            (
                196,
                Transport::Toggle,
                track.toggle,
                if track.playing {
                    '\u{e769}'
                } else {
                    '\u{e768}'
                },
            ),
            (280, Transport::Next, track.next, '\u{e893}'),
        ] {
            let r = if a == Transport::Toggle { 28 } else { 21 };
            let rect = R(x - r, 231 - r, r * 2, r * 2);
            let active = a == Transport::Toggle && ok;
            if ok {
                p.button(
                    rect,
                    Action::Control(a),
                    if active { t.lime } else { t.surface },
                    r,
                )
            } else {
                p.s.fill(rect, r, t.surface);
            }
            p.s.icon(
                rect,
                icon,
                if active { 22 } else { 17 },
                if active {
                    t.contrast
                } else if ok {
                    t.ink
                } else {
                    t.dim
                },
            );
        }
        if track.source == Some(Kind::Spotify) && !track.title.is_empty() {
            let r = R(330, 210, 40, 42);
            if !self.saving && !self.saved {
                p.button(r, Action::Star, t.bg, 15);
            }
            p.s.icon(
                r,
                if self.saved { '\u{e735}' } else { '\u{e734}' },
                20,
                if self.saved { t.peach } else { t.muted },
            );
        }
        let note = if !self.status.is_empty() {
            &self.status
        } else if self.demo {
            "Пример · команды плеера отключены"
        } else {
            "Фильтр источников"
        };
        p.s.left(R(21, 262, 354, 24), note, 13, 550, t.muted);
        p.segment(
            R(18, 293, 356, 42),
            &FILTERS,
            Action::SetFilter(self.cfg.filter),
        );
    }
    pub(super) fn device_card(&self, p: &mut Paint) {
        let t = p.t;
        let (value, pct, fresh) = self.level();
        let shade = if fresh {
            if pct.is_some_and(|x| x <= 20) {
                PEACH
            } else {
                MINT
            }
        } else {
            t.surface
        };
        let ink = if fresh { TEXT } else { t.muted };
        p.header(Page::Battery, "Устройства");
        p.s.fill(R(18, 65, 356, 155), 19, shade);
        p.s.left(R(38, 80, 211, 26), "Беспроводная мышь", 16, 650, ink);
        p.s.left(R(36, 105, 193, 65), &value, 48, 700, ink);
        let status = match self.battery {
            Display::Live(b) if b.charging => "Заряжается".into(),
            Display::Live(_) => "Подключена".into(),
            Display::LastKnown(_) => self
                .battery_at
                .map(|at| format!("Было {} мин назад", ((p.now - at) / 60).max(0)))
                .unwrap_or_else(|| "Нет связи".into()),
            Display::Unknown => "Нет данных с приёмника".into(),
        };
        p.s.left(R(39, 174, 225, 25), &status, 14, 500, ink);
        p.s.ring(
            R(247, 89, 106, 106),
            10,
            pct.unwrap_or_default() as f32 / 100.,
            blend(shade, ink, 0.17),
            ink,
        );
        p.s.icon(R(247, 89, 106, 106), '\u{e962}', 38, ink);
        p.s.left(R(22, 231, 342, 26), "Индикатор на панели", 14, 550, t.muted);
        p.segment(
            R(18, 266, 356, 44),
            &[
                ("Кольцо", Action::Style(BatteryStyle::Ring)),
                ("Шкала", Action::Style(BatteryStyle::Bar)),
                ("Число", Action::Style(BatteryStyle::Number)),
            ],
            Action::Style(self.cfg.style),
        );
    }
    pub(super) fn options(&self, p: &mut Paint) {
        let t = p.t;
        let c = &self.cfg;
        p.header(Page::Settings, "Настройки");
        p.segment(
            R(18, 63, 356, 42),
            &[
                ("Тёмная", Action::Light(false)),
                ("Светлая", Action::Light(true)),
            ],
            Action::Light(c.light),
        );
        p.s.left(R(22, 116, 345, 22), "Что показывать", 14, 600, t.muted);
        p.s.fill(R(18, 144, 356, 129), 16, t.surface);
        for (i, (label, a, page, on, color)) in [
            (
                "Заряд мыши",
                Action::Battery,
                Page::Battery,
                c.battery,
                t.sky,
            ),
            ("Лимиты AI", Action::Ai, Page::Limits, c.ai, t.lilac),
            ("Медиа", Action::Media, Page::Media, c.media, t.peach),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 146 + i as i32 * 42;
            if on {
                p.button(R(24, y, 273, 39), Action::Open(page), t.surface, 9);
                p.s.icon(R(263, y, 24, 39), '\u{e76c}', 12, t.dim);
            }
            p.s.fill(R(35, y + 15, 10, 10), 5, if on { color } else { t.dim });
            p.s.left(
                R(59, y, 204, 39),
                label,
                15,
                600,
                if on { t.ink } else { t.dim },
            );
            toggle(p, y, a, on);
        }
        p.s.left(
            R(22, 286, 226, 28),
            "Анимация при проигрывании",
            14,
            500,
            t.ink,
        );
        toggle(p, 281, Action::Motion, c.motion);
        p.s.left(R(22, 321, 277, 28), "Только значок в трее", 14, 500, t.ink);
        toggle(p, 316, Action::Tray, c.tray_only);
        p.s.left(R(22, 357, 350, 21), "Источники медиа", 14, 600, t.muted);
        p.segment(R(18, 384, 356, 42), &FILTERS, Action::SetFilter(c.filter));
        let status = if !self.status.is_empty() {
            &self.status
        } else if self.demo {
            "Демонстрация · изменения не сохраняются"
        } else {
            "Тяните за точки слева, чтобы перенести панель"
        };
        p.s.left(R(22, 431, 354, 24), status, 13, 450, t.dim);
        let reset = R(18, 461, 219, 34);
        p.button(reset, Action::ResetPosition, t.surface, 11);
        p.s.center(reset, "Сбросить положение", 14, 600, t.ink);
        let quit = R(247, 461, 127, 34);
        p.button(quit, Action::Quit, t.surface, 11);
        p.s.center(quit, "Выйти", 14, 600, t.peach);
    }
}
fn toggle(p: &mut Paint, y: i32, action: Action, on: bool) {
    let t = p.t;
    let r = R(310, y + 3, 54, 33);
    p.target(r, action);
    let color = if on { t.lime } else { t.raised };
    p.s.fill(
        R(316, y + 9, 40, 22),
        11,
        if p.hover == Some(action) {
            blend(color, t.ink, 0.2)
        } else {
            color
        },
    );
    p.s.fill(
        R(if on { 337 } else { 319 }, y + 12, 16, 16),
        8,
        if on { t.contrast } else { t.muted },
    );
}
