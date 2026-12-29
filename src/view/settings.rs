//! A persistent navigation rail and one page of settings. Short monitors can scroll
//! through every row. Negative y coordinates keep focus order independent of the viewport.
use super::*;
use crate::{
    layout::Preset,
    model::{Accent, QuotaStyle},
};

mod charge;
mod music;
mod screens;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Detail {
    #[default]
    Main,
    Screens,
    Battery(crate::charge::Scope),
    Music,
    Sites,
}
impl Detail {
    pub fn parent(self) -> Self {
        if self == Self::Sites {
            Self::Music
        } else {
            Self::Main
        }
    }
    pub fn depth(self) -> u8 {
        match self {
            Self::Main => 0,
            Self::Sites => 2,
            _ => 1,
        }
    }
}

const FULL: i32 = 706;
const HEIGHT: i32 = 536;
const SIDE: i32 = 194;
const NARROW: i32 = 62;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(usize)]
pub enum Section {
    #[default]
    General,
    Player,
    Devices,
    Limits,
    Sound,
    Network,
    Alerts,
    App,
}
impl Section {
    pub const ALL: [Self; 8] = [
        Self::General,
        Self::Player,
        Self::Devices,
        Self::Limits,
        Self::Sound,
        Self::Network,
        Self::Alerts,
        Self::App,
    ];

    pub fn from_page(page: Page) -> Self {
        match page {
            Page::Strip(w) => Self::from_widget(w),
            Page::Limits => Self::Limits,
            Page::Media | Page::Spotify => Self::Player,
            Page::Mixer => Self::Sound,
            Page::Speed => Self::Network,
            Page::Battery => Self::Devices,
            Page::Settings => Self::General,
            Page::Notice => Self::Alerts,
        }
    }
    pub fn from_widget(w: Widget) -> Self {
        match w {
            Widget::Player => Self::Player,
            Widget::Battery => Self::Devices,
            Widget::Limits => Self::Limits,
            Widget::Mixer | Widget::Microphone => Self::Sound,
            Widget::Speed => Self::Network,
        }
    }
    fn info(self) -> (&'static str, Mark, Option<Page>) {
        match self {
            Self::General => ("Панель задач", Mark::Layout, None),
            Self::Player => ("Плеер", Mark::Music, Some(Page::Media)),
            Self::Devices => ("Устройства", Mark::Power, Some(Page::Battery)),
            Self::Limits => ("Лимиты AI", Mark::Limits, Some(Page::Limits)),
            Self::Sound => ("Звук", Mark::Mix, Some(Page::Mixer)),
            Self::Network => ("Скорость сети", Mark::Dial, Some(Page::Speed)),
            Self::Alerts => ("Уведомления", Mark::Bell, None),
            Self::App => ("Обновления", Mark::Download, None),
        }
    }
}

#[derive(Clone, Copy)]
struct Body {
    x: i32,
    y: i32,
    w: i32,
}
impl Body {
    fn row(self, dy: i32) -> R {
        R(self.x, self.y + dy, self.w, 36)
    }
    fn end(self, dy: i32, width: i32) -> R {
        R(self.x + self.w - width, self.y + dy, width, 36)
    }
    fn width(self) -> i32 {
        (self.w - 122).min(266)
    }
    fn text(self) -> i32 {
        if self.w < 380 { 13 } else { 14 }
    }
}
impl Paint<'_> {
    fn switch(&mut self, r: R, a: Action, value: bool) {
        self.target(r, a);
        let t = self.t;
        let x = r.0 + r.2 - 36;
        let y = r.1 + (r.3 - 20) / 2;
        let focus = self.hover == Some(a);
        let base = if value {
            t.accent
        } else {
            blend(t.raised, t.ink, 0.07)
        };
        if focus {
            self.s
                .fill(R(x - 3, y - 3, 42, 26), 13, blend(t.bg, t.ink, 0.22));
        }
        self.s.fill(R(x, y, 36, 20), 10, base);
        self.s.fill(
            R(x + if value { 19 } else { 3 }, y + 3, 14, 14),
            7,
            if value { t.contrast } else { t.bg },
        );
    }
    fn check(&mut self, b: Body, y: i32, label: &str, a: Action, on: bool) {
        self.s.left(
            R(b.x, b.y + y, b.w - 46, 36),
            label,
            b.text(),
            500,
            self.t.ink,
        );
        self.switch(b.row(y), a, on)
    }
    fn label(&mut self, b: Body, y: i32, label: &str) {
        self.s.left(
            R(b.x, b.y + y, b.w - b.width() - 6, 36),
            label,
            b.text(),
            500,
            self.t.ink,
        );
    }
    fn small(&mut self, b: Body, y: i32, label: &str) {
        self.s
            .left(R(b.x, b.y + y, b.w, 22), label, 12, 500, self.t.dim);
    }
    fn row(&mut self, b: Body, y: i32, label: &str, entries: &[(&str, Action)], active: Action) {
        self.label(b, y, label);
        self.choices(b.end(y, b.width()), entries, Some(active))
    }
    fn density(&mut self, b: Body, y: i32, w: Widget, active: Density) {
        self.row(
            b,
            y,
            "Размер",
            &[
                ("Полный", Action::Density(w, Density::Full)),
                ("Плотный", Action::Density(w, Density::Compact)),
                ("Мини", Action::Density(w, Density::Mini)),
            ],
            Action::Density(w, active),
        );
    }
    fn text_button(&mut self, r: R, a: Action, label: &str) {
        self.button(r, a, self.t.surface, r.3 / 2);
        self.s.center(r, label, 13, 550, self.t.ink);
    }
    pub(super) fn link(&mut self, r: R, a: Action, label: &str, icon: Mark) {
        self.button(r, a, self.t.surface, r.3 / 2);
        self.s
            .center(R(r.0 + 3, r.1, r.2 - 24, r.3), label, 13, 550, self.t.ink);
        self.s.mark(
            R(r.0 + r.2 - 26, r.1 + (r.3 - 16) / 2, 16, 16),
            icon,
            self.t.muted,
        );
    }
}

impl Ui {
    pub(super) fn settings_size(&self) -> (i32, i32) {
        let w = if self.max_width > 0 {
            self.max_width.clamp(404, FULL)
        } else {
            FULL
        };
        let h = if self.max_height > 0 {
            self.max_height.clamp(174, HEIGHT)
        } else {
            HEIGHT
        };
        (w, h)
    }
    pub fn settings_pane(&self) -> R {
        let (w, h) = self.settings_size();
        let side = if w < 624 { NARROW } else { SIDE };
        R(side + 8, 9, w - side - 17, h - 18)
    }
    pub fn max_scroll(&self) -> i32 {
        HEIGHT - self.settings_size().1
    }
    pub(super) fn options(&self, p: &mut Paint) {
        let (w, h) = self.settings_size();
        let side = if w < 624 { NARROW } else { SIDE };
        let pad = if w < 624 { 16 } else { 26 };
        let offset = -self.scroll.clamp(0, self.max_scroll());
        let b = Body {
            x: side + pad,
            y: offset,
            w: w - side - 2 * pad,
        };
        let t = p.t;
        let bg = blend(t.bg, t.surface, 0.64);
        p.s.fill(R(1, 1, side - 1, h - 2), 15, bg);
        p.s.fill(R(side - 18, 1, 18, h - 2), 0, bg);
        p.s.fill(R(side, 1, 1, h - 2), 0, blend(t.bg, t.edge, 0.63));
        let compact = side == NARROW;
        let mark_x = if compact { 19 } else { 25 };
        p.s.fill(R(mark_x, offset + 27, 24, 7), 4, t.ink);
        p.s.fill(R(mark_x, offset + 38, 16, 7), 4, t.dim);
        if !compact {
            p.s.left(R(59, offset + 16, 126, 40), "Barlets", 22, 750, t.ink);
        }
        let edge = if compact { 10 } else { 13 };
        for section in Section::ALL {
            let (title, icon, _) = section.info();
            let (top, step) = if compact { (62, 37) } else { (72, 42) };
            let y = offset + top + section as i32 * step;
            let rect = R(edge, y, side - edge * 2, step - 2);
            let action = Action::Tab(section);
            let chosen = self.section == section;
            let hover = p.hover == Some(action);
            let tone = if chosen || hover { t.ink } else { t.dim };
            p.target(rect, action);
            if chosen || hover {
                p.s.fill(
                    rect,
                    20,
                    blend(
                        bg,
                        t.ink,
                        if chosen && hover {
                            0.16
                        } else if chosen {
                            0.105
                        } else {
                            0.055
                        },
                    ),
                );
            }
            p.s.mark(
                R(if compact { 21 } else { 26 }, y + (rect.3 - 20) / 2, 20, 20),
                icon,
                tone,
            );
            if !compact {
                p.s.left(
                    R(57, y, 119, 40),
                    title,
                    14,
                    if chosen { 650 } else { 500 },
                    tone,
                );
            }
        }
        let y = offset + HEIGHT - 111;
        use crate::model::Appearance::{Dark, Light, System};
        let theme = self.cfg.appearance();
        if compact {
            let frame = R(12, y - 60, 38, 102);
            let rail = blend(t.bg, t.ink, 0.055);
            p.s.fill(frame, 19, blend(rail, t.ink, 0.072));
            p.s.fill(frame.inset(1), 18, rail);
            for (i, choice) in [Dark, Light, System].into_iter().enumerate() {
                let slot = R(15, frame.1 + 3 + 32 * i as i32, 32, 32);
                let action = Action::Theme(choice);
                p.target(slot, action);
                let ink = if theme == choice {
                    p.s.fill(slot, 16, t.accent);
                    t.contrast
                } else if p.hover == Some(action) {
                    p.s.fill(slot, 16, blend(rail, t.ink, 0.084));
                    t.ink
                } else {
                    t.muted
                };
                p.s.theme_glyph(slot, choice, ink);
            }
        } else {
            p.choices(
                R(13, y + 2, side - 26, 40),
                &[
                    ("", Action::Theme(Dark)),
                    ("", Action::Theme(Light)),
                    ("", Action::Theme(System)),
                ],
                Some(Action::Theme(theme)),
            );
        }
        let exit = R(edge, y + 48, side - edge * 2, 38);
        p.target(exit, Action::Quit);
        if p.hover == Some(Action::Quit) {
            p.s.fill(exit, 19, blend(bg, t.ink, 0.07));
        }
        p.s.mark(
            R(if compact { 22 } else { 26 }, y + 58, 18, 18),
            Mark::Exit,
            t.dim,
        );
        if !compact {
            p.s.left(R(57, y + 48, 120, 38), "Выйти из Barlets", 13, 500, t.dim);
        }
        let close = R(w - pad - 24, offset + 20, 32, 32);
        if self.detail != Detail::Main {
            p.head_icon(
                R(b.x - 5, offset + 20, 32, 32),
                Action::Detail(self.detail.parent()),
                Mark::Back,
                20,
            );
            let name = match self.detail {
                Detail::Battery(_) => "Вид заряда",
                Detail::Screens => "Экраны",
                Detail::Music => "Источники",
                Detail::Sites => "В браузере",
                Detail::Main => unreachable!(),
            };
            p.s.left(
                R(b.x + 34, offset + 16, b.w - 180, 40),
                name,
                if b.w < 360 { 18 } else { 22 },
                700,
                t.ink,
            );
            if self.detail == Detail::Music {
                p.text_button(
                    R(close.0 - 112, offset + 20, 104, 32),
                    Action::SetFilter(Filter::All),
                    "Выбрать все",
                );
            }
            if self.detail == Detail::Screens {
                p.text_button(
                    R(close.0 - 112, offset + 20, 104, 32),
                    Action::AllPrimary,
                    "Всё на 1",
                );
            }
            if let Detail::Battery(scope) = self.detail {
                let button = if scope == crate::charge::Scope::Common {
                    "Сбросить"
                } else {
                    "Как у всех"
                };
                p.text_button(
                    R(close.0 - 112, offset + 20, 104, 32),
                    Action::Tune(crate::charge::Change::Reset),
                    button,
                );
            }
        } else {
            let (title, _, page) = self.section.info();
            p.s.left(
                R(
                    b.x,
                    offset + 16,
                    b.w - if self.section == Section::Devices {
                        184
                    } else {
                        144
                    },
                    40,
                ),
                title,
                if w < 500 { 19 } else { 22 },
                700,
                t.ink,
            );
            if self.section == Section::General {
                p.link(
                    R(close.0 - 117, offset + 20, 105, 32),
                    Action::Detail(Detail::Screens),
                    "Экраны",
                    Mark::Right,
                );
            }
            if let Some(page) = page {
                let (caption, ww) = match page {
                    Page::Mixer => ("Микшер", 99),
                    Page::Speed => ("Замер", 87),
                    _ => ("Открыть", 103),
                };
                if page == Page::Battery && self.cfg.battery {
                    let r = R(close.0 - ww - 52, offset + 20, 32, 32);
                    if self.probing {
                        p.s.mark(r.inset(7), Mark::Clock, t.dim);
                    } else {
                        p.head_icon(r, Action::ReadDevices, Mark::Refresh, 18);
                    }
                }
                p.link(
                    R(close.0 - ww - 12, offset + 20, ww, 32),
                    Action::Open(page),
                    caption,
                    Mark::Open,
                );
            }
            if self.section == Section::App
                && self.program.helper
                && self.program.activity == crate::updates::Activity::Idle
            {
                p.link(
                    R(close.0 - 130, offset + 20, 118, 32),
                    Action::CheckNow,
                    "Проверить",
                    Mark::Refresh,
                );
            }
            if self.section == Section::Alerts {
                p.link(
                    R(close.0 - 114, offset + 20, 102, 32),
                    Action::TestNotice,
                    "Пример",
                    Mark::Bell,
                );
            }
        }
        p.head_icon(close, Action::Close, Mark::Close, 19);
        p.rule(b.x, offset + 68, b.w);
        match self.section {
            Section::General if self.detail == Detail::Screens => self.screen_options(p, b),
            Section::General => self.layout_options(p, b),
            Section::Player if self.detail == Detail::Music => self.music_options(p, b),
            Section::Player if self.detail == Detail::Sites => self.site_help(p, b),
            Section::Player => self.media_options(p, b),
            Section::Limits => self.ai_options(p, b),
            Section::Devices => self.device_options(p, b),
            Section::Sound => self.mixer_options(p, b),
            Section::Network => self.speed_options(p, b),
            Section::Alerts => self.alert_options(p, b),
            Section::App => self.app_options(p, b),
        }
        if !self.status.is_empty() {
            p.s.left(
                R(b.x, offset + 501, b.w, 25),
                &self.status,
                12,
                500,
                t.muted,
            );
        }
        if let Some(Action::Theme(choice)) = p.hover {
            let (label, idx) = match choice {
                Dark => ("Тёмная тема", 0),
                Light => ("Светлая тема", 1),
                System => ("Как в системе", 2),
            };
            if compact {
                let bubble = R(side + 4, y - 56 + idx * 32, 116, 29);
                p.s.finish();
                p.s.fill(bubble, 14, t.accent);
                p.s.center(bubble, label, 12, 600, t.contrast);
            } else {
                p.s.center(R(12, y - 20, side - 24, 20), label, 12, 550, t.dim);
            }
        }
        if self.max_scroll() > 0 {
            let thumb = ((h - 30) * h / HEIGHT).max(24);
            let y = 15 + (h - 30 - thumb) * -offset / self.max_scroll();
            p.s.fill(R(w - 8, y, 3, thumb), 2, blend(t.bg, t.ink, 0.35));
        }
    }
    fn app_options(&self, p: &mut Paint, b: Body) {
        use crate::updates::{Activity, Check, Version};
        let u = self.program;
        let t = p.t;
        let x = b.x;
        let y = b.y;
        let w = b.w;
        let slim = w < 380;
        let can_check = u.helper && u.activity == Activity::Idle;
        let can_configure = u.helper && matches!(u.activity, Activity::Idle | Activity::Checking);
        let offer = u.record.offer().filter(|_| can_check);
        let (mark, headline, alert) = match (u.helper, u.activity, u.record.status) {
            (false, _, _) => (Mark::Package, "Нет модуля обновлений".into(), false),
            (_, Activity::Checking, _) => (Mark::Refresh, "Проверяем выпуск…".into(), false),
            (_, Activity::Downloading, _) => {
                (Mark::Download, "Загружаем обновление…".into(), false)
            }
            (_, Activity::Started, _) => (Mark::Package, "Устанавливаем обновление…".into(), false),
            (_, _, Check::Waiting) => (Mark::Clock, "Проверок пока не было".into(), false),
            (_, _, Check::Release(v)) if offer.is_some() => {
                (Mark::Download, format!("Доступна версия {v}"), false)
            }
            (_, _, Check::Release(_)) => (Mark::Done, "Установлена последняя версия".into(), false),
            (_, _, Check::RolledBack(_)) => (Mark::Back, "Возвращена рабочая версия".into(), true),
            (_, _, Check::Offline) => (Mark::Globe, "Нет связи с GitHub".into(), true),
            (_, _, Check::Unpublished) => (Mark::Package, "Нет доступного выпуска".into(), false),
            (_, _, Check::Invalid) => (Mark::Shield, "Выпуск не прошёл проверку".into(), true),
            (_, _, Check::Failed) => (Mark::Refresh, "Не удалось обновить Barlets".into(), true),
        };
        let row = if slim && offer.is_some() { 129 } else { 100 };
        p.s.fill(R(x, y + 88, w, row), 16, t.surface);
        p.s.mark(
            R(x + 17, y + 88 + if row > 100 { 24 } else { 34 }, 30, 30),
            mark,
            if alert { t.warning } else { t.ink },
        );
        let ty = y + if row > 100 { 103 } else { 112 };
        let avail = w - if !slim && offer.is_some() { 200 } else { 76 };
        p.s.left(
            R(x + 61, ty, avail, 28),
            &headline,
            if slim { 14 } else { 16 },
            660,
            t.ink,
        );
        let stamp = if !u.helper {
            "Нет файла barlets-update.exe".into()
        } else if self.demo {
            "Пример данных".into()
        } else if let Some(time) = u
            .record
            .last
            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
        {
            format!(
                "Проверка  {}",
                time.with_timezone(&chrono::Local).format("%d.%m   %H:%M")
            )
        } else {
            "Стабильный канал".into()
        };
        p.s.left(R(x + 61, ty + 28, avail, 20), &stamp, 12, 520, t.dim);
        if offer.is_some() {
            let (action, label) = if u.managed() {
                (Action::InstallUpdate, "Обновить")
            } else {
                (Action::OpenRelease, "К выпуску")
            };
            let r = if slim {
                R(x + 16, y + 168, w - 32, 34)
            } else {
                R(x + w - 129, y + 120, 113, 36)
            };
            p.button(r, action, t.accent, 18);
            p.s.center(r, label, 13, 650, t.contrast);
        }
        let base = 103 + row;
        if can_configure {
            p.check(
                b,
                base,
                "Проверять каждые 30 минут",
                Action::UpdateChecks,
                self.cfg.check_updates,
            );
            if u.managed() {
                p.check(
                    b,
                    base + 48,
                    "Обновлять автоматически",
                    Action::Automatic(!self.cfg.auto_install),
                    self.cfg.auto_install,
                );
                let hint = if self.cfg.auto_install {
                    if slim {
                        "Barlets сам обновится и перезапустится."
                    } else {
                        "При выходе версии Barlets обновится и перезапустится."
                    }
                } else if self.cfg.check_updates {
                    "Установку запускает кнопка «Обновить»."
                } else {
                    "Проверка и установка вручную."
                };
                p.small(b, base + 89, hint);
            } else {
                p.small(b, base + 44, "Откройте Barlets.exe из полного комплекта.");
            }
        } else if u.helper {
            p.small(b, base, "Проверим подпись и перезапустим Barlets.");
            p.small(b, base + 24, "Настройки сохранятся.");
        } else {
            p.small(b, base, "Восстановите Barlets из установщика");
            p.small(b, base + 24, "или распакуйте архив полностью.");
        }
        p.rule(x, y + 360, w);
        p.s.left(
            R(x, y + 377, w - 110, 29),
            &format!("Barlets {}", Version::current()),
            17,
            670,
            t.ink,
        );
        p.link(
            R(x + w - 96, y + 377, 96, 32),
            Action::Releases,
            "GitHub",
            Mark::Open,
        );
        p.small(
            b,
            406,
            if u.installed {
                "Стабильный канал для Windows x64"
            } else {
                "Переносная версия для Windows x64"
            },
        );
        p.s.mark(R(x, y + 453, 19, 19), Mark::Shield, t.muted);
        p.s.left(
            R(x + 28, y + 445, w - 28, 35),
            if slim {
                "Проверка подписи и целостности"
            } else {
                "Проверка подписи выпуска и целостности файлов"
            },
            12,
            520,
            t.muted,
        );
    }
    fn alert_options(&self, p: &mut Paint, b: Body) {
        use crate::notice::Corner;
        let c = &self.cfg;
        let t = p.t;
        p.check(
            b,
            85,
            "Низкий заряд устройств",
            Action::LowNotice,
            c.low_notice,
        );
        p.row(
            b,
            133,
            "Время показа",
            &[
                ("5 сек", Action::NoticeDuration(5)),
                ("8 сек", Action::NoticeDuration(8)),
                ("15 сек", Action::NoticeDuration(15)),
            ],
            Action::NoticeDuration(c.notice_secs),
        );
        p.rule(b.x, b.y + 192, b.w);
        p.s.left(b.row(204), "Угол экрана", 17, 650, t.ink);
        // A live miniature monitor and four text buttons. All have keyboard targets.
        let small = b.w < 386;
        let width = if small { 0 } else { (b.w * 39 / 100).min(188) };
        let top = b.y + 249;
        if !small {
            let frame = R(b.x, top, width, 110);
            p.s.fill(frame, 13, blend(t.edge, t.dim, 0.2));
            p.s.fill(frame.inset(2), 11, t.surface);
            p.s.fill(R(b.x + width / 2 - 24, top + 116, 48, 4), 2, t.edge);
            p.s.fill(R(b.x + width / 2 - 7, top + 108, 14, 9), 0, t.edge);
            let x = if c.corner.right() {
                b.x + width - 73
            } else {
                b.x + 9
            };
            let y = if c.corner.bottom() { top + 66 } else { top + 9 };
            p.s.fill(R(x, y, 64, 35), 8, t.accent);
            p.s.mark(R(x + 6, y + 5, 15, 15), Mark::Low, t.contrast);
            p.s.fill(R(x + 25, y + 10, 29, 4), 2, t.contrast);
            p.s.fill(
                R(x + 7, y + 24, 50, 4),
                2,
                blend(t.accent, t.contrast, 0.22),
            );
            p.s.fill(R(x + 7, y + 24, 13, 4), 2, t.warning);
        }
        let x = if small { b.x } else { b.x + width + 18 };
        let step = (b.x + b.w - x + 6) / 2;
        for (i, (corner, label)) in Corner::ALL
            .into_iter()
            .zip([
                "Слева вверху",
                "Справа вверху",
                "Слева внизу",
                "Справа внизу",
            ])
            .enumerate()
        {
            let r = R(
                x + (i as i32 % 2) * step,
                top + 6 + (i as i32 / 2) * 54,
                step - 6,
                43,
            );
            let on = c.corner == corner;
            let act = Action::NoticeCorner(corner);
            p.button(
                r,
                act,
                if on {
                    if p.hover == Some(act) {
                        blend(t.accent, t.bg, 0.2)
                    } else {
                        t.accent
                    }
                } else {
                    t.surface
                },
                22,
            );
            p.s.center(
                r,
                label,
                if step < 128 { 12 } else { 13 },
                if on { 640 } else { 500 },
                if on { t.contrast } else { t.muted },
            );
        }
        p.rule(b.x, b.y + 393, b.w);
        p.s.left(
            R(b.x, b.y + 408, b.w - 132, 35),
            &format!("Общий порог {}%", c.low_level),
            b.text(),
            550,
            t.ink,
        );
        p.link(
            b.end(408, 128),
            Action::GoTo(Section::Devices),
            "Устройства",
            Mark::Right,
        );
        p.check(
            b,
            451,
            "Обновление Barlets",
            Action::ReleaseNotice,
            c.release_notice,
        );
        if !c.check_updates && c.release_notice && self.status.is_empty() {
            p.small(b, 494, "Автопроверка обновлений выключена.");
        }
    }
    fn layout_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        p.s.left(b.row(79), "Расположение", b.text(), 550, t.ink);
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
        if active.is_none() {
            p.s.right(b.end(79, 142), "Вручную", 13, 500, t.dim);
        }
        p.choices(
            b.row(119),
            &presets.map(|(label, v)| (label, Action::Preset(v))),
            active,
        );
        p.row(
            b,
            171,
            "Отступы",
            &[
                ("2 px", Action::Gap(2)),
                ("4 px", Action::Gap(4)),
                ("8 px", Action::Gap(8)),
                ("12 px", Action::Gap(12)),
            ],
            Action::Gap(c.gap),
        );
        p.label(
            b,
            223,
            if b.w < 400 {
                "Цвет"
            } else {
                "Цвет индикаторов"
            },
        );
        let colors = Accent::ALL;
        let gap = (b.width() / colors.len() as i32).min(42);
        for (i, color) in colors.iter().enumerate() {
            let x = b.x + b.w - gap * (colors.len() - i) as i32;
            let r = R(x, b.y + 223, gap, 36);
            let ink = color.rgb(c.light);
            p.target(r, Action::Accent(*color));
            let x = x + gap / 2;
            let y = b.y + 241;
            if p.hover == Some(Action::Accent(*color)) {
                p.s.fill(R(x - 15, y - 15, 30, 30), 15, t.raised);
            }
            p.s.fill(R(x - 11, y - 11, 22, 22), 11, ink);
            if *color == c.accent {
                p.s.mark(R(x - 7, y - 7, 14, 14), Mark::Check, t.contrast);
            }
        }
        p.rule(b.x, b.y + 281, b.w);
        p.check(b, 300, "Закрепить расположение", Action::Lock, c.locked);
        p.check(b, 350, "Только значок в трее", Action::Tray, c.tray_only);
        p.check(b, 400, "Энергосбережение", Action::Eco, c.eco);
        if self.status.is_empty() {
            let note = if c.eco {
                "Опрос раз в 3 минуты, без анимаций"
            } else if c.locked {
                "Снимите блокировку для перетаскивания"
            } else if b.w < 400 {
                "Shift без привязки, Esc для отмены"
            } else {
                "Перетаскивайте виджеты на панели. Shift без привязки, Esc для отмены"
            };
            p.small(b, 459, note);
        }
    }
    fn media_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        p.check(b, 80, "Показывать на панели", Action::Media, c.media);
        self.music_picker(p, b.row(122));
        p.density(b, 165, Widget::Player, c.density[0]);
        p.check(
            b,
            207,
            if c.density[Widget::Player as usize] == Density::Compact {
                "Ширина по названию"
            } else {
                "Ширина по треку и исполнителю"
            },
            Action::FitTitle,
            c.fit_title,
        );
        p.row(
            b,
            249,
            if c.fit_title {
                "Предел текста"
            } else {
                "Ширина"
            },
            &[
                ("96 px", Action::TitleLimit(96)),
                ("144 px", Action::TitleLimit(144)),
                ("200 px", Action::TitleLimit(200)),
            ],
            Action::TitleLimit(c.title_limit),
        );
        p.row(
            b,
            291,
            if c.fit_title {
                "К отступу 10%"
            } else {
                "До кнопок"
            },
            &[
                ("0 px", Action::ControlGap(0)),
                ("4 px", Action::ControlGap(4)),
                ("8 px", Action::ControlGap(8)),
                ("16 px", Action::ControlGap(16)),
            ],
            Action::ControlGap(c.control_gap),
        );
        p.check(
            b,
            333,
            "Оставить только кнопку паузы",
            Action::Simple,
            c.simple_controls,
        );
        p.row(
            b,
            375,
            "Анимация",
            &[
                ("Выкл", Action::Motion(None)),
                ("Свет", Action::Motion(Some(Effect::Light))),
                ("Ритм", Action::Motion(Some(Effect::Rhythm))),
                ("Блик", Action::Motion(Some(Effect::Sweep))),
            ],
            Action::Motion(c.motion.then_some(c.effect)),
        );
        p.check(
            b,
            417,
            "Свечение в цвет обложки",
            Action::Artwork,
            c.artwork_colors,
        );
        if !self.spotify_installed() {
            return;
        }
        p.s.left(
            R(b.x, b.y + 460, b.w - 170, 36),
            "Избранное Spotify",
            b.text(),
            500,
            p.t.ink,
        );
        let label = c.chord().label();
        let mode = if c.spotify_library {
            if self.connected && self.has_spotify {
                "Только добавлять"
            } else {
                "Настроить вход"
            }
        } else if c.spotify_shortcut {
            &label
        } else {
            "Кнопка плеера"
        };
        p.link(b.end(460, 166), Action::Spotify, mode, Mark::Right);
    }
    fn profile_controls(&self, p: &mut Paint, b: Body, draft: &crate::devices::DeviceDraft) {
        let t = p.t;
        let y = b.y + 305;
        let reset = if b.w < 360 { 87 } else { 113 };
        let r = R(b.x, y, b.w - reset - 10, 38);
        let focus = draft.typing || p.hover == Some(Action::Rename);
        p.target(r, Action::Rename);
        p.s.fill(
            r,
            19,
            if focus {
                blend(t.ink, t.bg, 0.42)
            } else {
                t.edge
            },
        );
        p.s.fill(r.inset(1), 18, t.surface);
        p.s.mark(R(b.x + 12, y + 11, 16, 16), Mark::Edit, t.dim);
        let field = R(b.x + 36, y, r.2 - 47, 38);
        let text = draft.name.text();
        let size = b.text();
        let mut shown = text;
        if draft.typing && !draft.name.selected() {
            while !shown.is_empty() && p.s.text_width(shown, size, 500) > field.2 - 5 {
                shown = &shown[shown.chars().next().unwrap().len_utf8()..];
            }
        }
        let length = p.s.text_width(shown, size, 500).min(field.2 - 4);
        if draft.typing && draft.name.selected() {
            p.s.fill(R(field.0 - 2, y + 7, length + 5, 24), 5, t.accent);
        }
        if draft.typing && !draft.name.selected() {
            p.s.fill(R(field.0 + length + 1, y + 10, 1, 18), 0, t.ink);
        }
        if shown.is_empty() {
            p.s.left(
                R(field.0 + 5, y, field.2 - 5, 38),
                draft.device.label(),
                size,
                500,
                t.dim,
            );
        } else {
            p.s.left(
                field,
                shown,
                size,
                500,
                if draft.typing && draft.name.selected() {
                    t.contrast
                } else {
                    t.ink
                },
            );
        }
        p.text_button(
            b.end(306, reset),
            Action::DefaultName,
            if b.w < 360 {
                "Сброс"
            } else {
                "Сбросить имя"
            },
        );
        p.row(
            b,
            353,
            "Позиция",
            &[
                ("1", Action::Rank(0)),
                ("2", Action::Rank(1)),
                ("3", Action::Rank(2)),
            ],
            Action::Rank(draft.rank),
        );
        p.row(
            b,
            399,
            "Низкий заряд",
            &[
                (
                    if b.w >= 360 { "Общий" } else { "Общ." },
                    Action::DeviceLow(None),
                ),
                ("10%", Action::DeviceLow(Some(10))),
                ("20%", Action::DeviceLow(Some(20))),
                ("30%", Action::DeviceLow(Some(30))),
            ],
            Action::DeviceLow(draft.low),
        );
        let y = 456;
        if b.w >= 380 {
            p.s.left(
                R(b.x, b.y + y, b.w - 208, 36),
                &format!("Общий порог {}%", self.cfg.low_level),
                12,
                500,
                t.dim,
            );
        }
        let apply = b.end(y, 105);
        p.text_button(
            R(apply.0 - 99, apply.1, 89, 36),
            Action::CancelDevice,
            "Отмена",
        );
        p.button(
            apply,
            Action::ApplyDevice,
            if p.hover == Some(Action::ApplyDevice) {
                blend(t.accent, t.bg, 0.15)
            } else {
                t.accent
            },
            18,
        );
        p.s.center(apply, "Готово", 14, 650, t.contrast);
    }
    fn device_options(&self, p: &mut Paint, b: Body) {
        if let Detail::Battery(scope) = self.detail {
            self.charge_options(p, b, scope);
            return;
        }
        let t = p.t;
        let c = &self.cfg;
        p.check(b, 80, "Показывать на панели", Action::Battery, c.battery);
        for (rank, device) in c.profiles.order().into_iter().enumerate() {
            let i = device as usize;
            let row = b.row(123 + rank as i32 * 39);
            let d = self.devices.0[i];
            let enabled = c.enabled_devices[i];
            let ink = if enabled { t.ink } else { t.dim };
            let (value, _, live) = equipment::level(d);
            let color = if enabled && live {
                equipment::charge_color(
                    t,
                    d,
                    c.profiles.threshold(Some(device), c.low_level),
                    c.light,
                )
            } else {
                t.dim
            };
            let edit = Action::EditDevice(device);
            let active = self
                .device_draft
                .as_ref()
                .is_some_and(|item| item.device == device);
            let editable = R(b.x - 6, row.1, b.w - 43, 36);
            p.target(editable, edit);
            if active || p.hover == Some(edit) {
                p.s.fill(
                    editable,
                    18,
                    if active {
                        blend(t.surface, t.ink, 0.08)
                    } else {
                        t.surface
                    },
                );
            }
            p.s.mark(
                R(b.x + 3, row.1 + 8, 20, 20),
                equipment::icon_mark(
                    Some(device),
                    self.cfg.look(crate::charge::Scope::Device(device)).icon,
                ),
                ink,
            );
            p.s.left(
                R(b.x + 33, row.1, b.w - 187, 36),
                c.profiles.label(device),
                b.text(),
                500,
                ink,
            );
            p.s.right(
                R(b.x + b.w - 151, row.1, 58, 36),
                if enabled { &value } else { "Выкл" },
                13,
                600,
                color,
            );
            p.s.mark(
                R(b.x + b.w - 77, row.1 + 10, 16, 16),
                if active { Mark::Up } else { Mark::Edit },
                if active || p.hover == Some(edit) {
                    t.ink
                } else {
                    t.dim
                },
            );
            p.switch(
                b.end(123 + rank as i32 * 39, 42),
                Action::Device(device),
                enabled,
            );
        }
        p.check(
            b,
            243,
            "Устройства Bluetooth",
            Action::Bluetooth,
            c.bluetooth,
        );
        p.rule(b.x, b.y + 292, b.w);
        if let Some(draft) = &self.device_draft {
            self.profile_controls(p, b, draft);
            return;
        }
        p.quick_styles(b.row(305), c.style);
        p.density(b, 348, Widget::Battery, c.density[2]);
        p.row(
            b,
            391,
            "Низкий заряд",
            &[
                ("10%", Action::Low(10)),
                ("20%", Action::Low(20)),
                ("30%", Action::Low(30)),
            ],
            Action::Low(c.low_level),
        );
        p.s.left(
            R(b.x, b.y + 433, b.w - 124, 36),
            "Уведомления",
            b.text(),
            500,
            t.ink,
        );
        p.link(
            b.end(433, 120),
            Action::GoTo(Section::Alerts),
            if c.low_notice {
                "Включены"
            } else {
                "Выключены"
            },
            Mark::Right,
        );
        p.check(
            b,
            470,
            "Показывать устройства без связи",
            Action::Offline,
            c.show_offline,
        );
    }
    fn ai_options(&self, p: &mut Paint, b: Body) {
        use QuotaStyle::*;
        let t = p.t;
        let c = &self.cfg;
        p.check(b, 80, "Показывать на панели", Action::Ai, c.ai);
        p.row(
            b,
            125,
            "Остаток",
            &[
                ("5 часов", Action::SelectPriority(Priority::Short)),
                ("Неделя", Action::SelectPriority(Priority::Weekly)),
                ("Минимум", Action::SelectPriority(Priority::Lowest)),
            ],
            Action::SelectPriority(c.priority),
        );
        p.density(b, 170, Widget::Limits, c.density[1]);
        p.row(
            b,
            215,
            "Обновление",
            &[
                ("Вручную", Action::RefreshInterval(0)),
                ("10 мин", Action::RefreshInterval(10)),
                ("30 мин", Action::RefreshInterval(30)),
            ],
            Action::RefreshInterval(c.refresh_mins),
        );
        p.s.left(b.row(258), "Вид окна лимитов", b.text(), 500, t.ink);
        p.choices(
            b.row(296),
            &[
                ("Строки", Ink),
                ("Линии", Slate),
                ("Деления", Grid),
                ("Пары", Pairs),
                ("Числа", Paper),
            ]
            .map(|(label, v)| (label, Action::QuotaLayout(v))),
            Some(Action::QuotaLayout(c.quota_style)),
        );
        p.rule(b.x, b.y + 349, b.w);
        let providers = self.providers();
        let pages = providers.len().div_ceil(3).max(1);
        let page = self.provider_page % pages;
        p.s.left(
            R(b.x, b.y + 357, b.w - 175, 36),
            "Источники",
            15,
            650,
            t.ink,
        );
        if pages > 1 {
            let turn = b.end(357, 195);
            p.text_button(
                R(turn.0, turn.1, 69, 32),
                Action::NextProviders,
                &format!("{} / {}  ›", page + 1, pages),
            );
        }
        p.link(b.end(357, 116), Action::Rescan, "Обновить", Mark::Refresh);
        if providers.is_empty() {
            p.small(b, 416, "Клиенты пока не обнаружены");
            p.small(b, 441, "После установки обновите список");
        }
        for (row, i) in providers.into_iter().skip(page * 3).take(3).enumerate() {
            let (id, name) = CLIENTS[i];
            let on = c.provider_visible(id);
            let r = b.row(396 + 36 * row as i32);
            p.s.brand(R(r.0, r.1 + 8, 20, 20), id, c.light);
            p.s.left(
                R(r.0 + 31, r.1, r.2 - 193, 36),
                name,
                b.text(),
                550,
                if on { t.ink } else { t.dim },
            );
            let status = match self.snapshot(i) {
                Some(s) if !s.fresh(p.now) => "Устарело".into(),
                Some(s) => match p.now.saturating_sub(s.captured).max(0) / 60 {
                    0 => "Сейчас".into(),
                    n => format!("{n} мин назад"),
                },
                None if self.commands.get(i) == Some(&true) => "Ждём ответ".into(),
                None => "Нет данных".into(),
            };
            p.s.right(R(r.0 + r.2 - 158, r.1, 105, 36), &status, 12, 500, t.dim);
            p.switch(r, Action::ShowProvider(i), on);
        }
    }
    fn mixer_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        p.check(b, 85, "Микшер на панели задач", Action::Mixer, c.mixer);
        p.row(
            b,
            136,
            "Шаг колеса",
            &[
                ("1%", Action::AudioStep(1)),
                ("2%", Action::AudioStep(2)),
                ("5%", Action::AudioStep(5)),
                ("10%", Action::AudioStep(10)),
            ],
            Action::AudioStep(c.audio_step),
        );
        p.check(
            b,
            187,
            "Только активные приложения",
            Action::ActiveOnly,
            c.active_only,
        );
        p.rule(b.x, b.y + 245, b.w);
        p.s.left(b.row(261), "Микрофон", 18, 650, t.ink);
        let y = b.y + 310;
        if let Some(mic) = &self.audio.mic {
            let tone = if mic.muted { t.warning } else { t.ink };
            p.s.mark(
                R(b.x, y + 11, 26, 26),
                if mic.muted { Mark::MicOff } else { Mark::Mic },
                tone,
            );
            p.s.left(
                R(b.x + 41, y, b.w - 169, 24),
                &mic.name,
                b.text(),
                600,
                t.ink,
            );
            p.s.left(
                R(b.x + 41, y + 24, b.w - 169, 21),
                if mic.muted {
                    "Звук выключен"
                } else {
                    "Звук включён"
                },
                13,
                500,
                tone,
            );
            let r = b.end(315, 116);
            if self.mic_pending {
                p.s.center(r, "Проверка…", 13, 500, t.muted);
            } else {
                let action = Action::Mute(mic.id);
                p.button(
                    r,
                    action,
                    if p.hover == Some(action) {
                        blend(t.accent, t.bg, 0.12)
                    } else {
                        t.accent
                    },
                    18,
                );
                p.s.center(
                    r,
                    if mic.muted {
                        "Включить"
                    } else {
                        "Выключить"
                    },
                    13,
                    650,
                    t.contrast,
                );
            }
        } else {
            p.s.mark(R(b.x, y + 11, 26, 26), Mark::Mic, t.dim);
            p.s.left(
                R(b.x + 41, y, b.w - 41, 44),
                if self.loading_audio {
                    "Ищем микрофон…"
                } else {
                    "Микрофон по умолчанию недоступен"
                },
                b.text(),
                500,
                t.dim,
            );
        }
        p.check(
            b,
            379,
            "Отдельная кнопка микрофона",
            Action::Microphone,
            c.microphone,
        );
        p.small(b, 428, "Одно нажатие меняет состояние микрофона");
        p.small(b, 450, "по умолчанию для приложений Windows.");
    }
    fn speed_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        p.check(b, 85, "Показывать на панели", Action::Speed, c.speed);
        p.check(
            b,
            136,
            "Значения вместо значка",
            Action::ShowRates,
            c.show_rates,
        );
        p.row(
            b,
            187,
            "Трафик",
            &[
                ("До 12 МБ", Action::Extended(false)),
                ("До 40 МБ", Action::Extended(true)),
            ],
            Action::Extended(c.extended),
        );
        p.rule(b.x, b.y + 238, b.w);
        self.history_table(p, Page::Settings, b.row(252));
    }
    pub(super) fn spotify_options(&self, p: &mut Paint) {
        let t = p.t;
        let primary = t.accent;
        p.head_icon(
            R(10, 9, 32, 32),
            Action::Open(Page::Settings),
            Mark::Back,
            18,
        );
        p.s.left(R(48, 9, 246, 32), "Избранное Spotify", 19, 700, t.ink);
        p.head_icon(R(W - 40, 9, 32, 32), Action::Close, Mark::Close, 17);
        let busy = self.authorizing || self.saving || self.detecting_shortcut;
        let library = self.cfg.spotify_library;
        let mode = |p: &mut Paint, y, selected: bool| {
            let r = R(237, y, 91, 26);
            if selected {
                p.s.fill(r, 13, blend(t.surface, primary, 0.12));
                p.s.center(r, "Выбрано", 12, 600, primary);
            } else if !busy {
                p.text_button(r, Action::UseLibrary(!library), "Выбрать");
            }
        };
        p.rule(18, 50, W - 36);
        let keys = self.cfg.spotify_shortcut;
        p.choices(
            R(20, 59, 316, 34),
            &[
                ("Кнопка плеера", Action::LocalKeys(false)),
                ("Клавиши", Action::LocalKeys(true)),
            ],
            (!library).then_some(Action::LocalKeys(keys)),
        );
        if keys {
            let key = R(28, 99, 300, 31);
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
                    "Нажмите сочетание или Esc для отмены"
                } else {
                    &label
                },
                13,
                600,
                t.accent,
            );
            if !self.recording_shortcut {
                p.s.mark(R(300, 101, 16, 16), Mark::Edit, t.accent);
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
                "Повторный клик уберёт трек из избранного",
                13,
                500,
                t.warning,
            );
        } else {
            p.s.left(
                R(28, 102, 300, 24),
                "Через приложение Spotify",
                15,
                650,
                t.ink,
            );
            p.s.left(
                R(28, 127, 300, 22),
                "Сверяем название трека и исполнителя",
                13,
                500,
                t.muted,
            );
            p.s.left(
                R(28, 154, 198, 32),
                if self.checking_liked {
                    "Проверка…"
                } else {
                    self.favorite.label()
                },
                13,
                550,
                if self.favorite == Favorite::Unconfirmed {
                    t.warning
                } else {
                    t.muted
                },
            );
            if self.spotify_track() && !busy && !self.checking_liked && !library {
                p.text_button(R(229, 155, 99, 30), Action::CheckLiked, "Проверить");
            }
        }
        let button = R(28, 199, 300, 34);
        if self.spotify_track() && !busy && !self.recording_shortcut && !library {
            let title = if keys {
                "Отправить сочетание"
            } else if self.favorite == Favorite::Saved {
                "Убрать из избранного"
            } else {
                "Добавить в избранное"
            };
            p.button(button, Action::LikeHere, primary, 17);
            p.s.center(button, title, 13, 650, t.contrast);
        } else {
            let tip = if library {
                "Выберите локальный способ выше"
            } else if self.recording_shortcut {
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
                p.s.left(R(28, 304, 139, 38), "Вход выполнен", 13, 600, primary);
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
                    p.button(
                        r,
                        Action::SpotifyLogin,
                        blend(t.surface, t.accent, 0.13),
                        19,
                    );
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
            "Команды в примере отключены"
        } else if library {
            "Добавление через Spotify Web API"
        } else if keys && self.cfg.spotify_key.is_empty() {
            "Стандарт Spotify. Проверьте свои клавиши"
        } else if keys {
            "Сочетание активирует окно Spotify"
        } else {
            "Вход в Barlets не требуется"
        };
        let y = self.size(Some(Page::Spotify)).1 - 39;
        p.s.left(R(18, y, 324, 26), notice, 12, 500, t.muted);
    }
}
