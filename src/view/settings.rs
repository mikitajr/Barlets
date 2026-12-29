//! All preferences are in one scrollable canvas. Width and column breaks are in
//! logical pixels. Focus navigation uses the same translated rectangles as clicks.
use super::*;
use crate::{layout::Preset, model::Accent};

const COL: i32 = 368;
const PAD: i32 = 16;
const FULL: i32 = COL * 2 + PAD * 3;
const ALONE: i32 = COL + PAD * 2;
const LEFT: i32 = PAD;
const S: i32 = COL - 2 * PAD;

impl Paint<'_> {
    fn block(&mut self, r: R, title: &str, icon: Mark, on: Option<(Action, bool)>) {
        let t = self.t;
        let R(x, y, w, _) = r;
        self.rule(x + PAD, y, S);
        let tag = R(x + PAD, y + 15, 20, 20);
        let color = match icon {
            Mark::Power | Mark::Music | Mark::Dial => t.accent,
            _ => t.warning,
        };
        self.s.mark(tag, icon, color);
        self.s
            .left(R(x + 46, y + 10, w - 116, 30), title, 16, 650, t.ink);
        if let Some((action, value)) = on {
            self.switch(R(x + w - 68, y + 9, 52, 32), action, value)
        }
    }
    fn switch(&mut self, r: R, a: Action, value: bool) {
        let t = self.t;
        self.target(r, a);
        let x = r.0 + r.2 - 33;
        let y = r.1 + (r.3 - 18) / 2;
        let base = if value {
            t.accent
        } else {
            blend(t.raised, t.ink, 0.11)
        };
        self.s.fill(
            R(x, y, 33, 18),
            10,
            if self.hover == Some(a) {
                blend(base, t.ink, 0.22)
            } else {
                base
            },
        );
        self.s.fill(
            R(x + if value { 18 } else { 3 }, y + 3, 12, 12),
            7,
            if value { t.contrast } else { t.bg },
        );
    }
    fn check(&mut self, x: i32, y: i32, label: &str, a: Action, on: bool) {
        self.s.left(R(x, y, S - 50, 30), label, 13, 500, self.t.ink);
        self.switch(R(x, y, S, 30), a, on)
    }
    fn label(&mut self, x: i32, y: i32, label: &str) {
        self.s.left(R(x, y, 112, 30), label, 13, 500, self.t.muted);
    }
    pub(super) fn choices(&mut self, r: R, choices: &[(&str, Action)], active: Option<Action>) {
        let R(x, y, w, h) = r;
        let t = self.t;
        let n = choices.len() as i32;
        let bg = t.surface;
        self.s.fill(r, 8, bg);
        for (i, &(caption, a)) in choices.iter().enumerate() {
            let l = 3 + (w - 6) * i as i32 / n;
            let right = 3 + (w - 6) * (i as i32 + 1) / n;
            let rect = R(x + l, y + 3, right - l, h - 6);
            let chosen = active == Some(a);
            let fill = if chosen {
                blend(t.surface, t.accent, 0.13)
            } else {
                bg
            };
            self.button(rect, a, fill, 6);
            self.s.center(
                rect,
                caption,
                12,
                if chosen { 650 } else { 500 },
                if chosen { t.accent } else { t.dim },
            );
        }
    }
    fn row(&mut self, x: i32, y: i32, label: &str, choices: &[(&str, Action)], active: Action) {
        self.label(x, y, label);
        self.choices(R(x + 112, y, S - 112, 30), choices, Some(active))
    }
    fn density(&mut self, x: i32, y: i32, widget: Widget, active: Density) {
        let entries = [
            ("Полный", Action::Density(widget, Density::Full)),
            ("Плотный", Action::Density(widget, Density::Compact)),
            ("Мини", Action::Density(widget, Density::Mini)),
        ];
        self.row(x, y, "Размер", &entries, Action::Density(widget, active))
    }
    fn quota_layouts(&mut self, r: R, selected: crate::model::QuotaStyle) {
        use crate::model::QuotaStyle::*;
        let R(x, y, w, h) = r;
        let t = self.t;
        for (i, (style, name)) in [
            (Ink, "Строки"),
            (Slate, "Линии"),
            (Grid, "Деления"),
            (Pairs, "Пары"),
            (Paper, "Числа"),
        ]
        .into_iter()
        .enumerate()
        {
            let left = x + (w + 4) * i as i32 / 5;
            let rect = R(left, y, x + (w + 4) * (i + 1) as i32 / 5 - left - 4, h);
            let cx = left + rect.2 / 2;
            let on = selected == style;
            let (ink, bg) = if on {
                (t.accent, blend(t.surface, t.accent, 0.12))
            } else {
                (t.dim, t.surface)
            };
            self.button(rect, Action::QuotaLayout(style), bg, 8);
            for (j, pct) in [(0, 72), (1, 41)] {
                let row = y + 11 + j * 11;
                let highlight = if j == 1 && on { t.warning } else { ink };
                match style {
                    Ink | Paper => {
                        let (x2, v) = if style == Ink {
                            (cx - 19, cx + 3)
                        } else {
                            (cx + 1, cx - 19)
                        };
                        self.s.fill(R(x2, row + 2, 18, 4), 2, t.raised);
                        self.s.fill(R(x2, row + 2, 18 * pct / 100, 4), 2, highlight);
                        self.s
                            .right(R(v - 1, row - 3, 19, 14), &pct.to_string(), 10, 650, ink);
                    }
                    Slate => {
                        self.s.fill(R(cx - 19, row + 2, 38, 4), 2, t.raised);
                        self.s
                            .fill(R(cx - 19, row + 2, 38 * pct / 100, 4), 2, highlight);
                    }
                    Grid => {
                        for k in 0..10 {
                            self.s.fill(
                                R(cx - 19 + k * 4, row, 2, 7),
                                1,
                                if k * 10 < pct { highlight } else { t.raised },
                            );
                        }
                    }
                    Pairs => {
                        let x2 = cx - 21 + j * 22;
                        self.s
                            .center(R(x2, y + 8, 20, 16), &pct.to_string(), 10, 650, ink);
                        self.s.fill(R(x2 + 2, y + 25, 16, 3), 2, t.raised);
                        self.s
                            .fill(R(x2 + 2, y + 25, pct * 16 / 100, 3), 2, highlight);
                    }
                }
            }
            self.s.center(
                R(left, y + h - 25, rect.2, 20),
                name,
                12,
                600,
                if on { t.ink } else { t.muted },
            );
        }
    }
    fn text_button(&mut self, r: R, action: Action, label: &str) {
        let t = self.t;
        self.button(r, action, t.surface, 8);
        self.s.center(r, label, 13, 550, t.ink);
    }
}
impl Ui {
    fn narrow(&self) -> bool {
        self.max_width > 0 && self.max_width < FULL
    }
    fn provider_extra(&self) -> i32 {
        if self.providers().len() > 3 { 34 } else { 0 }
    }
    fn full_height(&self) -> i32 {
        (if self.narrow() { 1688 } else { 889 }) + self.provider_extra()
    }
    pub(super) fn settings_size(&self) -> (i32, i32) {
        let h = self.full_height();
        let limit = if self.max_height > 0 {
            self.max_height.min(h).max(170)
        } else {
            h
        };
        (if self.narrow() { ALONE } else { FULL }, limit)
    }
    pub fn max_scroll(&self) -> i32 {
        self.full_height() - self.settings_size().1
    }
    pub(super) fn options(&self, p: &mut Paint) {
        let t = p.t;
        let cfg = &self.cfg;
        let light = cfg.light;
        let (w, h) = self.settings_size();
        let single = self.narrow();
        let offset = -self.scroll.clamp(0, self.max_scroll());
        let brand_y = offset + 29;
        // Two readings, one mark. Echo the horizontal bars on the limits panel.
        p.s.fill(R(31, brand_y - 9, 24, 7), 4, t.accent);
        p.s.fill(R(31, brand_y + 2, 16, 7), 4, t.warning);
        p.s.left(R(63, offset + 9, 96, 38), "Barlets", 22, 750, t.ink);
        if !single {
            p.s.left(R(157, offset + 11, 130, 38), "Настройки", 14, 500, t.dim);
        }
        let eco = R(
            if single { 20 } else { w - 446 },
            offset + if single { 53 } else { 13 },
            184,
            32,
        );
        p.s.left(eco, "Энергосбережение", 13, 500, t.muted);
        p.switch(eco, Action::Eco, cfg.eco);
        p.choices(
            R(w - 231, offset + 13, 172, 32),
            &[
                ("Тёмная", Action::Light(false)),
                ("Светлая", Action::Light(true)),
            ],
            Some(Action::Light(light)),
        );
        p.head_icon(
            R(w - 55, offset + 13, 32, 32),
            Action::Close,
            Mark::Close,
            17,
        );
        let (left, right) = (LEFT, if single { LEFT } else { LEFT + COL + PAD });
        let top = offset + if single { 96 } else { 60 };
        let extra = self.provider_extra();
        let second = if single { top + 644 + extra } else { top };
        if !single {
            p.s.fill(R(w / 2, top + 2, 1, 753 + extra), 0, t.edge);
        }
        self.media_options(p, left, top);
        self.ai_options(p, left, top + 362);
        self.device_options(p, right, second);
        self.layout_options(p, right, second + 362);
        let y = second + 644 + if single { 0 } else { extra };
        self.speed_options(p, left, y);
        self.mixer_options(p, right, y + if single { 132 } else { 0 });
        let bottom = self.full_height() + offset - 49;
        p.rule(32, bottom - 13, w - 64);
        if !single {
            p.s.left(
                R(32, bottom, 474, 32),
                if !self.status.is_empty() {
                    &self.status
                } else if cfg.locked {
                    "Разблокируйте расположение, чтобы двигать виджеты"
                } else {
                    "Перетаскивайте на панели. Shift без привязки · Esc отмена"
                },
                12,
                500,
                t.dim,
            );
        } else {
            p.s.left(R(18, bottom, 134, 32), &self.status, 12, 500, t.muted);
        }
        p.text_button(
            R(w - 255, bottom, 150, 32),
            Action::Rescan,
            "Обновить список",
        );
        p.text_button(R(w - 95, bottom, 79, 32), Action::Quit, "Выйти");
        if self.max_scroll() > 0 {
            let thumb = ((h - 30) * h / self.full_height()).max(24);
            let y = 15 + (h - 30 - thumb) * -offset / self.max_scroll();
            p.s.fill(R(w - 9, y, 4, thumb), 2, blend(t.bg, t.muted, 0.55));
        }
    }
    pub(super) fn spotify_options(&self, p: &mut Paint) {
        let t = p.t;
        let green = t.accent;
        p.head_icon(
            R(10, 9, 32, 32),
            Action::Open(Page::Settings),
            Mark::Back,
            18,
        );
        p.s.left(R(48, 9, 246, 32), "Звезда Spotify", 19, 700, t.ink);
        p.head_icon(R(W - 40, 9, 32, 32), Action::Close, Mark::Close, 17);
        let busy = self.authorizing || self.saving || self.detecting_shortcut;
        let library = self.cfg.spotify_library;
        let mode = |p: &mut Paint, y, selected: bool| {
            let r = R(237, y, 91, 26);
            if selected {
                p.s.fill(r, 7, blend(t.surface, green, 0.12));
                p.s.center(r, "Выбрано", 12, 600, green);
            } else if !busy {
                p.text_button(r, Action::UseLibrary(!library), "Выбрать");
            }
        };
        p.rule(18, 50, W - 36);
        p.s.left(R(28, 60, 205, 26), "Горячая клавиша", 15, 600, t.ink);
        mode(p, 60, !library);
        let key = R(28, 93, 300, 32);
        if !busy {
            p.button(
                key,
                Action::RecordShortcut,
                blend(
                    t.raised,
                    t.accent,
                    if self.recording_shortcut { 0.22 } else { 0.02 },
                ),
                8,
            );
        }
        let label = self.cfg.chord().label();
        p.s.center(
            key,
            if self.recording_shortcut {
                "Нажмите сочетание · Esc для отмены"
            } else {
                &label
            },
            13,
            600,
            t.accent,
        );
        if !self.recording_shortcut {
            p.s.icon(R(297, 93, 25, 32), '\u{e70f}', 12, t.accent);
        }
        if !busy {
            for (x, w, action, label) in [
                (28, 92, Action::DetectShortcut, "Найти"),
                (126, 102, Action::PasteShortcut, "Вставить"),
                (234, 94, Action::ResetShortcut, "Сбросить"),
            ] {
                p.text_button(R(x, 132, w, 28), action, label);
            }
        } else {
            p.s.center(
                R(28, 132, 300, 28),
                if self.detecting_shortcut {
                    "Ищу команду в Spotify…"
                } else {
                    "Подождите…"
                },
                12,
                500,
                t.dim,
            );
        }
        p.s.left(
            R(28, 165, 302, 26),
            "Повторное нажатие снимет отметку",
            13,
            500,
            t.warning,
        );
        let button = R(28, 199, 300, 34);
        if self.spotify_track() && !busy && !self.recording_shortcut {
            let (fill, ink) = if library {
                (t.surface, t.ink)
            } else {
                (green, t.contrast)
            };
            p.button(button, Action::LikeHere, fill, 9);
            p.s.center(button, "Переключить отметку в Spotify", 13, 650, ink);
        } else {
            let tip = if self.recording_shortcut {
                "Ctrl или Alt и буква или цифра"
            } else if busy {
                "Проверка…"
            } else {
                "Включите трек в Spotify"
            };
            p.s.center(button, tip, 13, 500, t.dim);
        }
        if !self.has_spotify {
            p.s.left(
                R(16, 253, 326, 24),
                "Для входа нужен barlets-spotify.exe",
                13,
                500,
                t.dim,
            );
        } else {
            p.rule(18, 249, W - 36);
            p.s.left(R(28, 268, 202, 26), "Только добавлять", 15, 600, t.ink);
            if self.connected {
                mode(p, 268, library);
                p.s.left(R(28, 304, 139, 38), "Вход выполнен", 13, 600, green);
                if !busy {
                    p.text_button(
                        R(166, 306, 162, 34),
                        Action::SpotifyDisconnect,
                        "Выйти на этом ПК",
                    );
                }
            } else {
                p.s.left(
                    R(28, 295, 301, 21),
                    "Сохраняет трек через Spotify Web API.",
                    13,
                    500,
                    t.muted,
                );
                if !self.can_bind {
                    p.s.left(
                        R(28, 315, 301, 21),
                        "Укажите Redirect URI в кабинете.",
                        13,
                        500,
                        t.muted,
                    );
                    p.text_button(
                        R(28, 344, 142, 31),
                        Action::SpotifyDashboard,
                        "Кабинет Spotify",
                    );
                    p.text_button(
                        R(177, 344, 151, 31),
                        Action::SpotifyCallback,
                        "Копировать URI",
                    );
                } else {
                    p.s.left(
                        R(28, 320, 301, 21),
                        "Уже сохранённый трек останется в списке.",
                        13,
                        500,
                        t.muted,
                    );
                }
                let r = R(28, if self.can_bind { 365 } else { 388 }, 300, 38);
                if !busy {
                    p.button(r, Action::SpotifyLogin, blend(t.surface, t.accent, 0.13), 8);
                    p.s.center(
                        r,
                        if self.can_bind {
                            "Войти через Spotify"
                        } else {
                            "Вставить Client ID и войти"
                        },
                        13,
                        600,
                        t.accent,
                    );
                } else if self.authorizing {
                    p.s.center(r, "Завершите вход в браузере…", 13, 600, t.dim)
                }
            }
        }
        let notice = if !self.status.is_empty() {
            self.status.as_str()
        } else if !self.spotify_notice.is_empty() {
            self.spotify_notice.as_str()
        } else if self.demo {
            "Пример · команды отключены"
        } else if library {
            "Добавление через Spotify Web API"
        } else {
            "Сочетание активирует окно Spotify"
        };
        let y = self.size(Some(Page::Spotify)).1 - 39;
        p.s.left(R(18, y, 324, 26), notice, 12, 500, t.muted);
    }
    fn speed_options(&self, p: &mut Paint, x: i32, y: i32) {
        p.block(
            R(x, y, COL, 120),
            "Скорость сети",
            Mark::Dial,
            Some((Action::Speed, self.cfg.speed)),
        );
        p.text_button(
            R(x + 216, y + 10, 84, 29),
            Action::Open(Page::Speed),
            "Открыть",
        );
        let x = x + PAD;
        p.row(
            x,
            y + 47,
            "Трафик",
            &[
                ("До 12 МБ", Action::Extended(false)),
                ("До 40 МБ", Action::Extended(true)),
            ],
            Action::Extended(self.cfg.extended),
        );
        p.check(
            x,
            y + 80,
            "Последний замер на панели",
            Action::ShowRates,
            self.cfg.show_rates,
        );
    }
    fn mixer_options(&self, p: &mut Paint, x: i32, y: i32) {
        p.block(
            R(x, y, COL, 120),
            "Микшер",
            Mark::Mix,
            Some((Action::Mixer, self.cfg.mixer)),
        );
        p.text_button(
            R(x + 216, y + 10, 84, 29),
            Action::Open(Page::Mixer),
            "Открыть",
        );
        let x = x + PAD;
        p.row(
            x,
            y + 47,
            "Шаг колеса",
            &[
                ("1%", Action::AudioStep(1)),
                ("2%", Action::AudioStep(2)),
                ("5%", Action::AudioStep(5)),
                ("10%", Action::AudioStep(10)),
            ],
            Action::AudioStep(self.cfg.audio_step),
        );
        p.check(
            x,
            y + 80,
            "Только активные приложения",
            Action::ActiveOnly,
            self.cfg.active_only,
        );
    }
    fn media_options(&self, p: &mut Paint, x: i32, y: i32) {
        let c = &self.cfg;
        p.block(
            R(x, y, COL, 350),
            "Плеер",
            Mark::Music,
            Some((Action::Media, c.media)),
        );
        let x = x + PAD;
        p.choices(
            R(x, y + 47, S, 31),
            &cards::FILTERS,
            Some(Action::SetFilter(c.filter)),
        );
        p.density(x, y + 82, Widget::Player, c.density[0]);
        p.check(
            x,
            y + 115,
            "Подгонять ширину по названию",
            Action::FitTitle,
            c.fit_title,
        );
        p.row(
            x,
            y + 148,
            "До кнопок, px",
            &[
                ("0", Action::ControlGap(0)),
                ("4", Action::ControlGap(4)),
                ("8", Action::ControlGap(8)),
                ("16", Action::ControlGap(16)),
            ],
            Action::ControlGap(c.control_gap),
        );
        p.row(
            x,
            y + 181,
            "Ширина, px",
            &[
                ("96", Action::TitleLimit(96)),
                ("144", Action::TitleLimit(144)),
                ("200", Action::TitleLimit(200)),
            ],
            Action::TitleLimit(c.title_limit),
        );
        p.check(
            x,
            y + 214,
            "Оставить только кнопку паузы",
            Action::Simple,
            c.simple_controls,
        );
        p.row(
            x,
            y + 247,
            "Анимация",
            &[
                ("Выкл", Action::Motion(None)),
                ("Линия", Action::Motion(Some(Effect::Line))),
                ("Штрихи", Action::Motion(Some(Effect::Dashes))),
                ("Блик", Action::Motion(Some(Effect::Sweep))),
            ],
            Action::Motion(c.motion.then_some(c.effect)),
        );
        p.check(
            x,
            y + 280,
            "Цвета обложки",
            Action::Artwork,
            c.artwork_colors,
        );
        p.s.left(
            R(x, y + 311, 174, 26),
            "Избранное Spotify",
            13,
            500,
            p.t.ink,
        );
        let r = R(x + 176, y + 312, 160, 25);
        p.button(r, Action::Spotify, p.t.surface, 7);
        let label = c.chord().label();
        let mode = if c.spotify_library {
            if self.connected && self.has_spotify {
                "Только добавлять"
            } else {
                "Настроить вход"
            }
        } else {
            &label
        };
        p.s.center(
            r,
            mode,
            12,
            600,
            if c.spotify_library && self.connected {
                Accent::Mint.rgb(c.light)
            } else {
                p.t.accent
            },
        );
    }
    fn ai_options(&self, p: &mut Paint, x: i32, y: i32) {
        let t = p.t;
        let c = &self.cfg;
        p.block(
            R(x, y, COL, 270),
            "Лимиты AI",
            Mark::Limits,
            Some((Action::Ai, c.ai)),
        );
        let x = x + PAD;
        p.row(
            x,
            y + 47,
            "Показывать",
            &[
                ("5 часов", Action::SelectPriority(Priority::Short)),
                ("Неделя", Action::SelectPriority(Priority::Weekly)),
                ("Минимум", Action::SelectPriority(Priority::Lowest)),
            ],
            Action::SelectPriority(c.priority),
        );
        p.density(x, y + 82, Widget::Limits, c.density[1]);
        p.row(
            x,
            y + 117,
            "Обновлять",
            &[
                ("Вручную", Action::RefreshInterval(0)),
                ("10 мин", Action::RefreshInterval(10)),
                ("30 мин", Action::RefreshInterval(30)),
            ],
            Action::RefreshInterval(c.refresh_mins),
        );
        let providers = self.providers();
        let open = R(x + 200, y + 10, 84, 29);
        p.text_button(open, Action::Open(Page::Limits), "Открыть");
        if providers.is_empty() {
            p.s.left(
                R(x, y + 150, S, 20),
                "Клиенты пока не обнаружены",
                13,
                500,
                t.muted,
            );
            p.s.left(
                R(x, y + 170, S, 18),
                "Обновите список после установки",
                12,
                500,
                t.dim,
            );
        }
        let pages = providers.len().div_ceil(6).max(1);
        let page = self.provider_page % pages;
        if pages > 1 {
            let r = R(x + 125, y + 10, 70, 29);
            p.button(r, Action::NextProviders, t.raised, 7);
            p.s.center(r, &format!("{} / {}  ›", page + 1, pages), 13, 500, t.ink);
        }
        let total = providers.len();
        let count = total.clamp(1, 3) as i32;
        for (index, i) in providers.into_iter().skip(page * 6).take(6).enumerate() {
            let (id, name) = CLIENTS[i];
            let on = c.provider_visible(id);
            let col = index as i32 % count;
            let row = index as i32 / count;
            let left = x + (S + 6) * col / count;
            let rect = R(
                left,
                y + 155 + row * 34,
                x + (S + 6) * (col + 1) / count - left - 6,
                29,
            );
            p.button(
                rect,
                Action::ShowProvider(i),
                if on {
                    blend(t.surface, t.accent, 0.07)
                } else {
                    blend(t.surface, t.bg, 0.7)
                },
                7,
            );
            p.s.brand(R(left + 7, rect.1 + 7, 16, 16), id, c.light);
            p.s.left(
                R(left + 28, rect.1, rect.2 - 31, rect.3),
                name,
                12,
                if on { 600 } else { 500 },
                if on { t.ink } else { t.dim },
            );
            if on {
                p.s.fill(
                    R(left + 10, rect.1 + 27, rect.2 - 20, 2),
                    1,
                    blend(t.accent, t.surface, 0.25),
                )
            }
        }
        p.quota_layouts(
            R(x, y + 193 + if total > 3 { 34 } else { 0 }, S, 59),
            c.quota_style,
        );
    }
    fn device_options(&self, p: &mut Paint, x: i32, y: i32) {
        let t = p.t;
        let c = &self.cfg;
        p.block(
            R(x, y, COL, 350),
            "Устройства",
            Mark::Power,
            Some((Action::Battery, c.battery)),
        );
        let bt = R(x + 188, y + 10, 79, 29);
        p.button(
            bt,
            Action::Bluetooth,
            if c.bluetooth {
                blend(t.surface, t.accent, 0.13)
            } else {
                t.surface
            },
            7,
        );
        p.s.center(
            bt,
            "Bluetooth",
            12,
            600,
            if c.bluetooth { t.accent } else { t.muted },
        );
        if c.battery && !self.probing {
            p.head_icon(
                R(x + 270, y + 9, 30, 30),
                Action::ReadDevices,
                Mark::Refresh,
                16,
            );
        }
        let x = x + PAD;
        for dev in Peripheral::ALL {
            let i = dev as usize;
            let yy = y + 43 + i as i32 * 31;
            let enabled = c.enabled_devices[i];
            let d = self.devices.0[i];
            let ink = if enabled { t.ink } else { t.dim };
            p.s.peripheral(R(x, yy + 6, 18, 18), dev, ink);
            p.s.left(R(x + 27, yy, 200, 30), dev.label(), 13, 500, ink);
            let (value, _, live) = equipment::level(d);
            let color = if enabled && live {
                equipment::charge_color(t, d, c.low_level, c.light)
            } else {
                t.dim
            };
            p.s.right(
                R(x + 224, yy, 60, 30),
                if enabled { &value } else { "Выкл" },
                13,
                600,
                color,
            );
            p.switch(R(x, yy, S, 30), Action::Device(dev), enabled);
        }
        p.styles(R(x, y + 141, S, 52), c.style);
        p.density(x, y + 201, Widget::Battery, c.density[2]);
        p.row(
            x,
            y + 235,
            "Низкий заряд",
            &[
                ("10%", Action::Low(10)),
                ("20%", Action::Low(20)),
                ("30%", Action::Low(30)),
            ],
            Action::Low(c.low_level),
        );
        p.check(
            x,
            y + 269,
            "Тихое уведомление о низком заряде",
            Action::LowNotice,
            c.low_notice,
        );
        p.check(
            x,
            y + 303,
            "Показывать устройства без связи",
            Action::Offline,
            c.show_offline,
        );
    }
    fn layout_options(&self, p: &mut Paint, x: i32, y: i32) {
        let c = &self.cfg;
        p.block(R(x, y, COL, 270), "Панель задач", Mark::Layout, None);
        let x = x + PAD;
        p.label(x, y + 45, "Акцент");
        for (idx, accent) in Accent::ALL.into_iter().enumerate() {
            let r = R(x + 112 + idx as i32 * 45, y + 45, 42, 30);
            let color = accent.rgb(c.light);
            p.bare(r, Action::Accent(accent));
            p.s.fill(R(r.0 + 12, r.1 + 6, 18, 18), 9, color);
            if c.accent == accent {
                p.s.ring(R(r.0 + 8, r.1 + 2, 26, 26), 2, 1., color, color);
            }
        }
        p.row(
            x,
            y + 80,
            "Подложка",
            &[
                ("Нет", Action::Backdrop(Backdrop::Plain)),
                ("Мягкая", Action::Backdrop(Backdrop::Soft)),
                ("Цветная", Action::Backdrop(Backdrop::Tinted)),
            ],
            Action::Backdrop(c.backdrop),
        );
        let presets = [
            ("AI к плееру", Preset::MusicAndAi),
            ("По краям", Preset::Edges),
            ("Слева", Preset::Left),
            ("Справа", Preset::Right),
        ];
        let active = presets
            .iter()
            .find(|(_, v)| v.anchors() == c.positions)
            .map(|(_, v)| Action::Preset(*v));
        p.choices(
            R(x, y + 118, S, 32),
            &presets.map(|(label, v)| (label, Action::Preset(v))),
            active,
        );
        p.row(
            x,
            y + 157,
            "Интервал, px",
            &[
                ("2", Action::Gap(2)),
                ("4", Action::Gap(4)),
                ("8", Action::Gap(8)),
                ("12", Action::Gap(12)),
            ],
            Action::Gap(c.gap),
        );
        p.check(x, y + 193, "Закрепить расположение", Action::Lock, c.locked);
        p.check(
            x,
            y + 225,
            "Только значок в трее",
            Action::Tray,
            c.tray_only,
        );
    }
}
