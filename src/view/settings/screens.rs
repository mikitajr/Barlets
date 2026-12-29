//! Per-widget placement is independent of whether the source is enabled.
use super::*;
use crate::screens::{NoticeScreen, Route, Screen};

impl Ui {
    pub(super) fn screen_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let c = &self.cfg;
        let narrow = b.w < 386;
        let [first, second] = self.displays;
        for screen in Screen::ALL {
            let i = screen as usize;
            let info = self.displays[i];
            let title = if i == 0 {
                "Основной"
            } else if !info.connected() {
                "Второй"
            } else {
                info.side(first)
            };
            let status = if !info.connected() {
                "Не подключён".into()
            } else if !info.taskbar {
                "Нет панели".into()
            } else if narrow {
                format!("{} × {}", info.width, info.height)
            } else {
                format!(
                    "{} × {}   {}%",
                    info.width,
                    info.height,
                    (info.dpi * 100 + 48) / 96
                )
            };
            let width = (b.w - 8) / 2;
            let r = R(b.x + i as i32 * (width + 8), b.y + 80, width, 62);
            let action = Action::Screen(screen);
            let selected = self.selected_screen == screen;
            let bg = if selected { t.raised } else { t.surface };
            let bg = if p.hover == Some(action) {
                blend(bg, t.ink, 0.07)
            } else {
                bg
            };
            p.s.fill(r, 16, bg);
            p.target(r, action);
            let ink = if selected { t.accent } else { t.muted };
            let x = r.0 + if narrow { 9 } else { 14 };
            let y = r.1 + 16;
            let display = R(x, y, 34, 24);
            p.s.fill(display, 6, ink);
            if !selected {
                p.s.fill(display.inset(2), 4, bg)
            }
            p.s.center(
                display,
                if i == 0 { "1" } else { "2" },
                13,
                700,
                if selected { t.contrast } else { ink },
            );
            p.s.fill(R(x + 15, y + 23, 4, 5), 1, ink);
            p.s.fill(R(x + 9, y + 27, 16, 2), 1, ink);
            let l = x + if narrow { 42 } else { 48 };
            let w = r.0 + width - l - 6;
            p.s.left(R(l, r.1 + 9, w, 23), title, b.text() + 1, 650, t.ink);
            p.s.left(
                R(l, r.1 + 31, w, 21),
                &status,
                12,
                500,
                if info.taskbar { t.muted } else { t.dim },
            );
        }
        let rows = [
            (Widget::Player, "Плеер", Mark::Music, c.media),
            (Widget::Limits, "Лимиты AI", Mark::Limits, c.ai),
            (Widget::Battery, "Заряд", Mark::Power, c.battery),
            (Widget::Speed, "Скорость", Mark::Dial, c.speed),
            (Widget::Mixer, "Микшер", Mark::Mix, c.mixer),
            (Widget::Microphone, "Микрофон", Mark::Mic, c.microphone),
        ];
        for (i, (widget, label, mark, enabled)) in rows.into_iter().enumerate() {
            let y = 155 + 37 * i as i32;
            let a = |v| Action::Route(widget, v);
            let link = Action::GoTo(Section::from_widget(widget));
            let ink = if enabled { t.ink } else { t.dim };
            let r = R(b.x, b.y + y, b.w - b.width() - 4, 34);
            p.target(r, link);
            let over = p.hover == Some(link);
            if over {
                p.s.fill(r, 12, t.surface)
            }
            p.s.mark(
                R(b.x + 3, b.y + y + 8, 18, 18),
                mark,
                if enabled { t.muted } else { t.dim },
            );
            p.s.left(
                R(b.x + 28, b.y + y, b.w - b.width() - 32, 34),
                label,
                b.text(),
                500,
                ink,
            );
            if !narrow && b.w - b.width() >= 176 && !enabled {
                p.s.right(
                    R(b.x, b.y + y, b.w - b.width() - 12, 34),
                    "выкл",
                    12,
                    500,
                    t.dim,
                )
            }
            p.choices(
                R(b.x + b.w - b.width(), b.y + y, b.width(), 34),
                &[
                    ("1", a(Route::Primary)),
                    ("2", a(Route::Secondary)),
                    ("Оба", a(Route::Both)),
                ],
                Some(a(c.screens.route(widget))),
            );
        }
        let n = Action::NoticeScreen;
        p.s.mark(R(b.x + 3, b.y + 388, 18, 18), Mark::Bell, t.muted);
        p.s.left(
            R(b.x + 28, b.y + 379, b.w - b.width() - 32, 36),
            if narrow {
                "Оповещения"
            } else {
                "Уведомления"
            },
            b.text(),
            500,
            t.ink,
        );
        p.choices(
            b.end(379, b.width()),
            &[
                ("1", n(NoticeScreen::Primary)),
                ("2", n(NoticeScreen::Secondary)),
                ("Курсор", n(NoticeScreen::Cursor)),
            ],
            Some(n(c.screens.notice)),
        );
        p.rule(b.x, b.y + 426, b.w);
        let target = self.selected_screen;
        let caption = if target == Screen::Primary {
            "Раскладка экрана 1"
        } else {
            "Раскладка экрана 2"
        };
        p.s.left(R(b.x, b.y + 430, b.w, 28), caption, b.text(), 600, t.ink);
        let choices = [
            ("AI к плееру", Preset::MusicAndAi),
            ("По краям", Preset::Edges),
            ("Слева", Preset::Left),
            ("Справа", Preset::Right),
        ];
        let active = choices
            .iter()
            .find(|(_, preset)| preset.anchors() == c.positions_for(target))
            .map(|(_, preset)| Action::ScreenPreset(*preset));
        if active.is_none() {
            p.s.right(R(b.x, b.y + 430, b.w, 28), "Вручную", 12, 500, t.dim)
        }
        p.choices(
            b.row(459),
            &choices.map(|(title, preset)| (title, Action::ScreenPreset(preset))),
            active,
        );
        if self.status.is_empty() {
            let hint = if !second.connected() {
                "Без второго экрана виджеты появятся на первом."
            } else if !second.taskbar {
                "Второй экран без панели. Виджеты пока на первом."
            } else if c.tray_only {
                "Включён режим «Только в трее»."
            } else if narrow {
                "Выбери экран сверху, чтобы сменить раскладку."
            } else {
                "Выбери экран сверху, чтобы изменить его раскладку."
            };
            p.small(b, 502, hint);
        }
    }
}
