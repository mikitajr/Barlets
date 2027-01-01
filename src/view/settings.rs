//! A persistent navigation rail and one page of settings. Short monitors can scroll
//! through every row. Negative y coordinates keep focus order independent of the viewport.
use super::*;
use crate::model::{Accent, QuotaStyle};

mod accounts;
pub use accounts::{ACCOUNT_ROWS, AccountAction, AccountEdit, AccountPanel};
mod display;
mod downloads;
mod flags;
mod gallery;
mod hotkeys;
mod music;
mod releases;
mod screens;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Detail {
    #[default]
    Main,
    Screens,
    Battery(crate::charge::Scope),
    LimitStyle(Option<usize>),
    Accounts,
    Bluetooth,
    History,
    Release(crate::updates::Release),
    Music,
}
impl Detail {
    pub fn parent(self) -> Self {
        Self::Main
    }
    pub fn depth(self) -> u8 {
        match self {
            Self::Main => 0,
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
    Panel,
    Player,
    Devices,
    Limits,
    Sound,
    Network,
    Downloads,
    Hotkeys,
    General,
    Alerts,
    App,
}
impl Section {
    /// The last two destinations open from General and share its navigation item.
    pub const ALL: [Self; 9] = [
        Self::Panel,
        Self::Player,
        Self::Devices,
        Self::Limits,
        Self::Sound,
        Self::Network,
        Self::Downloads,
        Self::Hotkeys,
        Self::General,
    ];
    pub fn parent(self) -> Option<Self> {
        matches!(self, Self::App | Self::Alerts).then_some(Self::General)
    }

    pub fn from_page(page: Page) -> Self {
        match page {
            Page::Strip(w) => Self::from_widget(w),
            Page::Limits => Self::Limits,
            Page::Media => Self::Player,
            Page::Mixer => Self::Sound,
            Page::Speed => Self::Network,
            Page::Downloads => Self::Downloads,
            Page::Battery => Self::Devices,
            Page::Settings => Self::Panel,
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
            Widget::Downloads => Self::Downloads,
        }
    }
    fn info(self) -> (&'static str, Mark, Option<Page>) {
        match self {
            Self::Panel => (crate::tr!(nav_panel), Mark::Layout, None),
            Self::General => (crate::tr!(nav_general), Mark::Settings, None),
            Self::Player => (crate::tr!(cfg_player), Mark::Music, Some(Page::Media)),
            Self::Devices => (crate::tr!(cfg_devices), Mark::Power, Some(Page::Battery)),
            Self::Limits => (crate::tr!(cfg_limits), Mark::Limits, Some(Page::Limits)),
            Self::Sound => (crate::tr!(cfg_audio), Mark::Mix, Some(Page::Mixer)),
            Self::Network => (crate::tr!(nav_network), Mark::Dial, Some(Page::Speed)),
            Self::Downloads => (crate::tr!(dl_title), Mark::Folder, Some(Page::Downloads)),
            Self::Hotkeys => (crate::tr!(cfg_hotkeys), Mark::Keyboard, None),
            Self::Alerts => (crate::tr!(cfg_alerts), Mark::Bell, None),
            Self::App => (crate::tr!(cfg_updates), Mark::Download, None),
        }
    }
}

#[derive(Clone, Copy)]
struct Body {
    x: i32,
    y: i32,
    w: i32,
}
#[test]
fn device_labels_fit_a_narrow_card_in_all_languages() {
    use crate::i18n::{self, Language};
    let previous = i18n::language();
    for dpi in [96, 120, 144, 192] {
        let surface = Surface::new(340, 48, dpi).unwrap();
        let body = Body { x: 0, y: 0, w: 310 };
        for language in Language::ALL {
            i18n::set_language(language);
            for (name, value) in [
                ("HyperX Cloud Core Wireless", "52%"),
                ("Беспроводная мышь", "≈100%"),
                ("Rainy75", crate::tr!(cfg_off)),
            ] {
                let (label, pt, level) = body.device_fields(&surface, 0, name, value);
                assert!(label.0 + label.2 + 4 <= level.0 && level.0 + level.2 <= body.w - 77);
                assert!(
                    surface.text_width(name, pt, 500) <= label.2,
                    "{language:?} {dpi} {name} pt={pt} w={}",
                    label.2
                );
                assert!(surface.text_width(value, 13, 600) <= level.2);
            }
        }
    }
    i18n::set_language(previous);
}
impl Body {
    fn device_fields(self, s: &Surface, y: i32, name: &str, value: &str) -> (R, i32, R) {
        let narrow = self.w < 380;
        let x = self.x + if narrow { 29 } else { 33 };
        let right = self.x + self.w - if narrow { 78 } else { 93 };
        let width = (s.text_width(value, 13, 600) + 1).clamp(23, 72);
        let level = R(right - width, y, width, 36);
        let label = R(x, y, (level.0 - x - 6).max(0), 36);
        let size = if s.text_width(name, self.text(), 500) > label.2 {
            12
        } else {
            self.text()
        };
        (label, size, level)
    }
    fn shifted(self, dy: i32) -> Self {
        Self {
            y: self.y + dy,
            ..self
        }
    }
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
    fn check(&mut self, b: Body, y: i32, label: &str, a: Action, on: bool) {
        self.check_in(b.row(y), b.text(), label, a, on)
    }
    fn check_in(&mut self, row: R, size: i32, label: &str, a: Action, on: bool) {
        self.s.left(
            R(row.0, row.1, row.2 - 46, row.3),
            label,
            size,
            500,
            self.t.ink,
        );
        self.switch(row, a, on)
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
        if crate::storage::PREVIEW {
            let tag = if compact {
                R(5, offset + 44, side - 10, 17)
            } else {
                R(138, offset + 22, 50, 30)
            };
            p.s.center(tag, "Preview", 11, 600, t.dim);
        }
        let edge = if compact { 10 } else { 13 };
        for (index, section) in Section::ALL.into_iter().enumerate() {
            let (title, icon, _) = section.info();
            let y = offset
                + if index < 7 {
                    70 + index as i32 * 44
                } else {
                    415 + (index as i32 - 7) * 46
                };
            let step = 42;
            let rect = R(edge, y, side - edge * 2, step - 2);
            let action = Action::Tab(section);
            let chosen = self.section.parent().unwrap_or(self.section) == section;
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
                    R(57, y, 119, rect.3),
                    title,
                    indicators::caption_size(p.s, title, 119, 14, 650),
                    if chosen { 650 } else { 500 },
                    tone,
                );
            }
        }
        p.s.fill(
            R(edge + 6, offset + 394, side - 2 * edge - 12, 1),
            0,
            blend(bg, t.ink, 0.095),
        );
        let close = R(w - pad - 24, offset + 20, 32, 32);
        if self.detail != Detail::Main {
            p.head_icon(
                R(b.x - 5, offset + 20, 32, 32),
                Action::Detail(self.detail.parent()),
                Mark::Back,
                20,
            );
            let name = match self.detail {
                Detail::Battery(_) => crate::tr!(charge_gallery),
                Detail::LimitStyle(_) => crate::tr!(limit_gallery),
                Detail::Accounts => crate::tr!(cfg_profiles),
                Detail::Bluetooth => "Bluetooth",
                Detail::Screens => crate::tr!(cfg_displays),
                Detail::Music => crate::tr!(cfg_sources),
                Detail::History => crate::tr!(dl_history),
                Detail::Release(_) => crate::tr!(release_notes),
                Detail::Main => unreachable!(),
            };
            let refresh = match self.detail {
                Detail::Accounts if self.commands.iter().any(|v| *v) => {
                    Some((Action::Refresh(usize::MAX), self.refreshing))
                }
                Detail::Music => Some((Action::RefreshMusic, false)),
                Detail::Bluetooth if self.cfg.battery && self.cfg.bluetooth => {
                    Some((Action::ReadDevices, self.probing))
                }
                Detail::History if !self.download_panel.confirming => Some((
                    Action::Download(DownloadAction::RefreshHistory),
                    self.download_panel.loading,
                )),
                _ => None,
            };
            if let Some((action, blocked)) = refresh {
                self.refresh_button(
                    p,
                    R(close.0 - 128, offset + 20, 118, 32),
                    action,
                    Some(crate::tr!(cfg_rescan_list)),
                    blocked,
                );
            }
            let title_w = b.w
                - if refresh.is_some() {
                    200
                } else if matches!(
                    self.detail,
                    Detail::Battery(_) | Detail::LimitStyle(_) | Detail::Screens
                ) {
                    180
                } else {
                    72
                };
            let name = if self.detail == Detail::History && p.s.text_width(name, 16, 700) > title_w
            {
                crate::tr!(history_title)
            } else {
                name
            };
            let font =
                indicators::caption_size(p.s, name, title_w, if b.w < 360 { 18 } else { 22 }, 700);
            p.s.left(
                R(b.x + 34, offset + 16, title_w, 40),
                name,
                font,
                700,
                t.ink,
            );
            if self.detail == Detail::Screens {
                p.text_button(
                    R(close.0 - 112, offset + 20, 104, 32),
                    Action::AllPrimary,
                    crate::tr!(cfg_primary),
                );
            }
            if matches!(self.detail, Detail::Battery(_) | Detail::LimitStyle(_)) {
                let button = if matches!(
                    self.detail,
                    Detail::Battery(crate::charge::Scope::Common) | Detail::LimitStyle(None)
                ) {
                    crate::tr!(cfg_reset)
                } else {
                    crate::tr!(cfg_inherit)
                };
                p.text_button(
                    R(close.0 - 112, offset + 20, 104, 32),
                    Action::Tune(crate::charge::Change::Reset),
                    button,
                );
            }
        } else {
            let (title, _, page) = self.section.info();
            let profiles = self.section == Section::Limits && self.offers_accounts();
            let reserved = if self.section == Section::Hotkeys {
                if b.w < 380 { 94 } else { 151 }
            } else if self.section == Section::Devices || profiles {
                if b.w < 405 { 188 } else { 264 }
            } else {
                144
            };
            let compact_displays = self.section == Section::Panel && self.can_back && b.w < 360;
            let inset = if self.section.parent().is_some() {
                p.head_icon(
                    R(b.x - 5, offset + 20, 32, 32),
                    Action::GoTo(Section::General),
                    Mark::Back,
                    20,
                );
                36
            } else if self.can_back {
                p.head_icon(
                    R(b.x - 5, offset + 20, 32, 32),
                    Action::Back,
                    Mark::Back,
                    20,
                );
                36
            } else {
                0
            };
            let reserved = if self.section == Section::Panel {
                if compact_displays { 128 } else { 207 }
            } else {
                reserved
            };
            let area = R(b.x + inset, offset + 16, b.w - reserved - inset, 40);
            let font =
                indicators::caption_size(p.s, title, area.2, if w < 500 { 19 } else { 22 }, 700);
            p.s.left(area, title, font, 700, t.ink);
            if self.section == Section::Panel {
                let width = if compact_displays { 32 } else { 111 };
                let x = close.0 - width - 10;
                let toggle = R(x - 73, offset + 18, 62, 36);
                p.s.mark(
                    R(toggle.0, toggle.1 + 9, 18, 18),
                    if self.cfg.locked {
                        Mark::Lock
                    } else {
                        Mark::Unlock
                    },
                    if self.cfg.locked { t.ink } else { t.dim },
                );
                p.switch(toggle, Action::Lock, self.cfg.locked);
                if compact_displays {
                    p.head_icon(
                        R(x, offset + 20, 32, 32),
                        Action::Detail(Detail::Screens),
                        Mark::Layout,
                        18,
                    );
                } else {
                    p.link(
                        R(x, offset + 20, 111, 32),
                        Action::Detail(Detail::Screens),
                        crate::tr!(cfg_displays),
                        Mark::Right,
                    );
                }
            }
            if let Some(page) = page {
                let (caption, ww) = match page {
                    Page::Mixer => (crate::tr!(cfg_mixer), 99),
                    Page::Speed => (crate::tr!(cfg_test), 87),
                    _ => (crate::tr!(cfg_open), 103),
                };
                let compact_open = (page == Page::Battery || profiles) && b.w < 405;
                let width = if compact_open { 32 } else { ww };
                if profiles {
                    p.link(
                        R(close.0 - width - 132, offset + 20, 111, 32),
                        Action::Detail(Detail::Accounts),
                        crate::tr!(cfg_profiles),
                        Mark::Right,
                    );
                }
                if page == Page::Battery && self.cfg.battery {
                    self.refresh_button(
                        p,
                        R(close.0 - width - 137, offset + 20, 118, 32),
                        Action::ReadDevices,
                        Some(crate::tr!(cfg_rescan_list)),
                        self.probing,
                    );
                }
                let r = R(close.0 - width - 12, offset + 20, width, 32);
                if compact_open {
                    p.head_icon(r, Action::Open(page), Mark::Open, 17);
                } else {
                    p.link(r, Action::Open(page), caption, Mark::Open);
                }
            }
            if self.section == Section::App && self.program.configurable() {
                self.refresh_button(
                    p,
                    R(close.0 - 130, offset + 20, 118, 32),
                    Action::CheckNow,
                    Some(crate::tr!(cfg_check)),
                    self.program.activity != crate::updates::Activity::Idle,
                );
            }
            if self.section == Section::Alerts {
                p.link(
                    R(close.0 - 114, offset + 20, 102, 32),
                    Action::TestNotice,
                    crate::tr!(cfg_preview),
                    Mark::Bell,
                );
            }
        }
        p.head_icon(close, Action::Close, Mark::Close, 19);
        if !matches!(self.detail, Detail::Battery(_) | Detail::LimitStyle(_)) {
            p.rule(b.x, offset + 68, b.w);
        }
        match self.detail {
            Detail::Battery(scope) => self.charge_options(p, b, scope),
            Detail::LimitStyle(provider) => self.limit_options(p, b, provider),
            Detail::Screens => self.screen_options(p, b),
            Detail::Music => self.music_options(p, b),
            Detail::Bluetooth => self.bluetooth_options(p, b),
            Detail::Accounts => self.account_options(p, b),
            Detail::History => self.download_history(p, b),
            Detail::Release(release) => self.release_details(p, b, release),
            Detail::Main => match self.section {
                Section::General => self.general_options(p, b),
                Section::Player => self.media_options(p, b),
                Section::Limits => self.ai_options(p, b),
                Section::Panel => self.display_options(p, b),
                Section::Devices => self.device_options(p, b),
                Section::Sound => self.mixer_options(p, b),
                Section::Hotkeys => self.hotkey_options(p, b),
                Section::Network => self.speed_options(p, b),
                Section::Downloads => self.download_options(p, b),
                Section::Alerts => self.alert_options(p, b),
                Section::App => self.app_options(p, b),
            },
        }
        if !self.status.is_empty() && self.detail.indicator_link().is_none() {
            p.s.left(
                R(b.x, offset + 501, b.w, 25),
                &self.status,
                12,
                500,
                t.muted,
            );
        }
        if self.section == Section::General && self.detail == Detail::Main && self.language_menu {
            self.languages(p, b, w, h);
        }
        if self.max_scroll() > 0 && !self.language_menu {
            let thumb = ((h - 30) * h / HEIGHT).max(24);
            let y = 15 + (h - 30 - thumb) * -offset / self.max_scroll();
            p.s.fill(R(w - 8, y, 3, thumb), 2, blend(t.bg, t.ink, 0.35));
        }
    }
    fn app_options(&self, p: &mut Paint, b: Body) {
        use crate::updates::{Activity, Check};
        let u = self.program;
        let t = p.t;
        let x = b.x;
        let y = b.y;
        let w = b.w;
        let slim = w < 380;
        // A local preview deliberately has no release helper. Keep simulated
        // updates available in the gallery and real repair advice in stable.
        let preview = crate::storage::PREVIEW && !u.helper;
        let can_check = u.helper && u.activity == Activity::Idle;
        let can_configure = u.configurable();
        let offer = u.record.offer().filter(|_| can_check);
        let (mark, headline, alert) = match (u.helper, u.activity, u.record.status) {
            (false, _, _) if preview => (Mark::Package, crate::tr!(release_preview).into(), false),
            (false, _, _) => (Mark::Package, crate::tr!(cfg_helper_missing).into(), false),
            (_, Activity::Checking, _) => (Mark::Refresh, crate::tr!(cfg_checking).into(), false),
            (_, Activity::Downloading, _) if self.defer_install => {
                (Mark::Clock, crate::tr!(cfg_deferred).into(), false)
            }
            (_, Activity::Downloading, _) => {
                (Mark::Download, crate::tr!(cfg_downloading).into(), false)
            }
            (_, Activity::Started, _) => (Mark::Package, crate::tr!(cfg_installing).into(), false),
            (_, _, Check::Waiting) => (Mark::Clock, crate::tr!(cfg_unchecked).into(), false),
            (_, _, Check::Release(v)) if offer.is_some() => {
                (Mark::Download, crate::tr!(cfg_available, v = v), false)
            }
            (_, _, Check::Release(_)) => (Mark::Done, crate::tr!(cfg_current).into(), false),
            (_, _, Check::Ahead(v)) => (Mark::Done, crate::tr!(cfg_ahead, v = v), false),
            (_, _, Check::RolledBack(_)) => (Mark::Back, crate::tr!(cfg_rolled_back).into(), true),
            (_, _, Check::Offline) => (Mark::Globe, crate::tr!(cfg_offline).into(), true),
            (_, _, Check::Unpublished) => {
                (Mark::Package, crate::tr!(cfg_unpublished).into(), false)
            }
            (_, _, Check::Invalid) => (Mark::Shield, crate::tr!(cfg_invalid).into(), true),
            (_, _, Check::Failed) => (Mark::Refresh, crate::tr!(cfg_failed).into(), true),
        };
        let row = if slim && offer.is_some() { 129 } else { 100 };
        let icon_y = y + if row > 100 { 112 } else { 122 };
        p.s.fill(R(x, y + 88, w, row), 16, t.surface);
        p.s.mark(
            R(x + 17, icon_y, 30, 30),
            mark,
            if alert { t.warning } else { t.ink },
        );
        let stamp = if preview {
            Some(crate::tr!(cfg_preview_updates).into())
        } else if !u.helper {
            Some(crate::tr!(cfg_no_exe).into())
        } else if self.demo {
            Some(crate::tr!(cfg_example).into())
        } else {
            u.record
                .last
                .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
                .map(|time| {
                    crate::tr!(
                        cfg_last_check,
                        time = time
                            .with_timezone(&chrono::Local)
                            .format(crate::tr!(cfg_check_date))
                    )
                })
        };
        let ty = if stamp.is_none() {
            icon_y + 1
        } else {
            y + if row > 100 { 103 } else { 112 }
        };
        let avail = w - if !slim && offer.is_some() { 200 } else { 76 };
        p.s.left(
            R(x + 61, ty, avail, 28),
            &headline,
            if slim { 14 } else { 16 },
            660,
            t.ink,
        );
        if let Some(stamp) = stamp {
            p.s.left(R(x + 61, ty + 28, avail, 20), &stamp, 12, 520, t.dim);
        }
        if offer.is_some() {
            let (action, label) = if u.managed() {
                (Action::InstallUpdate, crate::tr!(cfg_update))
            } else {
                (Action::OpenRelease, crate::tr!(cfg_release))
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
        if preview {
            self.release_history(p, b, base);
            return;
        }
        if can_configure {
            p.check(
                b,
                base,
                crate::tr!(cfg_check_auto),
                Action::UpdateChecks,
                self.cfg.check_updates,
            );
            if !self.cfg.check_updates {
                self.release_history(p, b, base + 52);
                return;
            }
            if self.cfg.can_install_automatically(u) {
                p.check(
                    b,
                    base + 48,
                    crate::tr!(cfg_update_auto),
                    Action::Automatic,
                    self.cfg.auto_install,
                );
            } else {
                p.small(b, base + 44, crate::tr!(cfg_open_bundle));
            }
        } else if u.helper && u.managed() && u.activity == Activity::Downloading {
            if self.defer_install {
                p.small(b, base, crate::tr!(cfg_defer_finish));
                p.small(
                    b,
                    base + 24,
                    if self.cfg.auto_install {
                        crate::tr!(cfg_defer_retry)
                    } else {
                        crate::tr!(cfg_defer_manual)
                    },
                );
            } else {
                p.link(
                    b.row(base),
                    Action::DeferUpdate,
                    crate::tr!(cfg_defer),
                    Mark::Clock,
                );
                p.small(b, base + 51, crate::tr!(cfg_restart_after));
            }
        } else if u.helper {
            p.small(b, base, crate::tr!(cfg_verify_now));
            p.small(b, base + 24, crate::tr!(cfg_retain_settings));
        } else {
            p.small(b, base, crate::tr!(cfg_repair));
            p.small(b, base + 24, crate::tr!(cfg_extract));
        }
        self.release_history(p, b, base + 100);
    }
    fn alert_options(&self, p: &mut Paint, b: Body) {
        use crate::notice::Corner;
        let c = &self.cfg;
        let t = p.t;
        let b = b.shifted(-85);
        p.row(
            b,
            175,
            crate::tr!(cfg_show_time),
            &[
                (crate::tr!(cfg_seconds_5), Action::NoticeDuration(5)),
                (crate::tr!(cfg_seconds_8), Action::NoticeDuration(8)),
                (crate::tr!(cfg_seconds_15), Action::NoticeDuration(15)),
            ],
            Action::NoticeDuration(c.notice_secs),
        );
        p.rule(b.x, b.y + 230, b.w);
        p.s.left(b.row(244), crate::tr!(cfg_corner), 17, 650, t.ink);
        // A live miniature monitor and four text buttons. All have keyboard targets.
        let small = b.w < 386;
        let width = if small { 0 } else { (b.w * 39 / 100).min(188) };
        let top = b.y + 287;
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
                crate::tr!(cfg_top_left),
                crate::tr!(cfg_top_right),
                crate::tr!(cfg_bottom_left),
                crate::tr!(cfg_bottom_right),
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
        let b = b.shifted(52);
        p.rule(b.x, b.y + 392, b.w);
        p.link(
            R(b.x, b.y + 406, b.w, 37),
            Action::GoTo(Section::Devices),
            crate::tr!(cfg_low_devices),
            Mark::Right,
        );
        if c.release_notice_available(self.program) {
            p.check(
                b,
                452,
                crate::tr!(cfg_update_notification),
                Action::ReleaseNotice,
                c.release_notice,
            );
        }
    }
    fn media_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        self.music_picker(p, b.row(78));
        if c.media {
            self.player_display_options(p, b);
        } else {
            p.s.center(b.row(143), crate::tr!(music_player_off), 14, 550, p.t.dim);
            self.display_link(p, b, 183);
        }
    }

    fn player_display_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let buttons = c.player_buttons();
        let has_buttons = buttons.previous || buttons.play || buttons.next;
        self.player_sample(p, R(b.x, b.y + 122, b.w, 54), None);
        // Full-width switches need less height than the segmented controls.
        // Keep the gap slider above the status line even with every option on.
        let switch_row = |y| R(b.x, b.y + y, b.w, 32);
        p.check_in(
            switch_row(180),
            b.text(),
            crate::tr!(cfg_multiple_players),
            Action::MultiplePlayers,
            c.multiple_players,
        );
        p.check_in(
            switch_row(212),
            b.text(),
            crate::tr!(cfg_media_progress),
            Action::MediaProgress,
            c.media_progress,
        );
        self.player_line_choices(p, b.end(246, b.width()));
        p.label(b, 246, crate::tr!(player_text));
        self.button_options(p, b, 285);
        let y = 324;
        let choices = [
            (crate::tr!(cfg_off), Action::Motion(None)),
            (crate::tr!(cfg_silk), Action::Motion(Some(Effect::Silk))),
            (crate::tr!(cfg_prism), Action::Motion(Some(Effect::Prism))),
            (crate::tr!(cfg_rhythm), Action::Motion(Some(Effect::Rhythm))),
            (crate::tr!(charge_dots), Action::Motion(Some(Effect::Dots))),
        ];
        p.s.left(
            R(b.x, b.y + y, 64, 36),
            crate::tr!(cfg_backdrop),
            b.text(),
            500,
            p.t.ink,
        );
        p.choices(
            b.end(y, b.w - 68),
            &choices,
            Some(Action::Motion(c.motion.then_some(c.effect))),
        );
        // Cover colour also controls the static glow in the open player.
        p.check_in(
            switch_row(362),
            b.text(),
            crate::tr!(cfg_cover),
            Action::Artwork,
            c.artwork_colors,
        );
        if c.player_artist() || c.player_title() {
            p.check_in(
                switch_row(394),
                b.text(),
                crate::tr!(cfg_dynamic),
                Action::FitTitle,
                c.fit_title,
            );
            p.row(
                b,
                428,
                if c.fit_title {
                    crate::tr!(cfg_max_width)
                } else {
                    crate::tr!(cfg_width)
                },
                &[
                    ("96 px", Action::TitleLimit(96)),
                    ("144 px", Action::TitleLimit(144)),
                    ("200 px", Action::TitleLimit(200)),
                ],
                Action::TitleLimit(c.title_limit),
            );
            if c.fit_title && has_buttons {
                self.settings_slider(p, b, 464, Action::ControlGap(c.control_gap));
            }
        }
    }
    fn settings_slider(&self, p: &mut Paint, b: Body, y: i32, action: Action) {
        use crate::storage::{HOVER_STEP_MS, HOVER_STEPS};
        let t = p.t;
        let (label, value, maximum, width, space, text) = match action {
            Action::ControlGap(initial) => {
                let v = self.gap_preview.unwrap_or(initial).min(32);
                (crate::tr!(cfg_gap), v, 32, b.width(), 52, format!("{v} px"))
            }
            Action::HoverDelay(initial) => {
                let v = self
                    .hover_preview
                    .unwrap_or((initial / HOVER_STEP_MS) as u8)
                    .min(HOVER_STEPS);
                let caption = crate::tr!(speed_milliseconds, value = u16::from(v) * HOVER_STEP_MS);
                (
                    crate::tr!(cfg_hover_delay),
                    v,
                    HOVER_STEPS,
                    (b.w - 150).min(246),
                    66,
                    caption,
                )
            }
            _ => return,
        };
        let row = b.end(y, width);
        let caption = R(b.x, row.1, b.w - width - 6, 36);
        let pt = indicators::caption_size(p.s, label, caption.2, b.text(), 550);
        p.s.left(caption, label, pt, 550, t.ink);
        let track = R(row.0, row.1, row.2 - space, 36);
        let width = track.2 - 16;
        let maximum = i32::from(maximum);
        let pos = (width * i32::from(value) + maximum / 2) / maximum;
        let knob = track.0 + 8 + pos;
        p.target(track, action);
        p.s.fill(R(track.0 + 8, row.1 + 16, width, 4), 2, t.edge);
        if pos > 0 {
            p.s.fill(R(track.0 + 8, row.1 + 16, pos, 4), 2, t.ink);
        }
        let active = self.slider_focused
            || self.gap_preview.is_some()
            || self.hover_preview.is_some()
            || p.hover == Some(action);
        p.s.fill(
            R(knob - 8, row.1 + 10, 16, 16),
            8,
            if active { t.accent } else { t.ink },
        );
        if active {
            p.s.fill(R(knob - 3, row.1 + 15, 6, 6), 3, t.contrast);
        }
        p.s.right(b.end(y, space - 4), &text, 13, 600, t.ink);
    }
    fn button_options(&self, p: &mut Paint, b: Body, y: i32) {
        use crate::storage::MediaButton::{Next, Play, Previous};
        let options = self.cfg.player_buttons();
        let rail = b.end(y, b.width());
        let gap = 6;
        let width = (rail.2 + gap) / 3;
        p.label(b, y, crate::tr!(cfg_media_buttons));
        for (i, key) in [Previous, Play, Next].into_iter().enumerate() {
            let on = options.enabled(key);
            let ink = if on { p.t.contrast } else { p.t.muted };
            let background = if on { p.t.accent } else { p.t.surface };
            let r = R(rail.0 + i as i32 * width, rail.1 + 1, width - gap, 34);
            p.button(r, Action::MediaButton(key), background, 17);
            let transport = match key {
                Previous => Transport::Previous,
                Next => Transport::Next,
                Play => Transport::Toggle,
            };
            p.transport_glyph(r, transport, false, ink);
        }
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
            let placeholder = match draft.slot {
                crate::devices::DeviceSlot::Primary(dev) => {
                    self.devices.0[dev as usize].sample.label(dev)
                }
                crate::devices::DeviceSlot::Extra(key) => self
                    .devices
                    .extra(key)
                    .map(|e| e.state.sample.kind_label(e.kind))
                    .unwrap_or(""),
            };
            p.s.left(
                R(field.0 + 5, y, field.2 - 5, 38),
                placeholder,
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
                crate::tr!(cfg_clear)
            } else {
                crate::tr!(cfg_reset_name)
            },
        );
        let mut positions = [("", Action::Rank(0)); 3];
        let mut count = 0;
        for (index, device) in self.cfg.profiles.order().into_iter().enumerate() {
            if self.devices.0[device as usize].present() {
                positions[count] = (["1", "2", "3"][count], Action::Rank(index));
                count += 1;
            }
        }
        let mut b = b;
        if draft.primary().is_some() && count > 1 {
            p.row(
                b,
                353,
                crate::tr!(cfg_position),
                &positions[..count],
                Action::Rank(draft.rank),
            );
        } else {
            b.y -= 46;
        }
        let threshold = self.cfg.low_notice || !self.cfg.level_colors;
        if threshold {
            p.row(
                b,
                399,
                crate::tr!(cfg_low),
                &[
                    (
                        if b.w >= 360 {
                            crate::tr!(cfg_default)
                        } else {
                            crate::tr!(cfg_common)
                        },
                        Action::DeviceLow(None),
                    ),
                    ("10%", Action::DeviceLow(Some(10))),
                    ("20%", Action::DeviceLow(Some(20))),
                    ("30%", Action::DeviceLow(Some(30))),
                ],
                Action::DeviceLow(draft.low),
            );
        }
        let y = if threshold { 456 } else { 410 };
        if threshold && b.w >= 380 {
            p.s.left(
                R(b.x, b.y + y, b.w - 208, 36),
                &crate::tr!(cfg_level, level = self.cfg.low_level),
                12,
                500,
                t.dim,
            );
        }
        let apply = b.end(y, 105);
        p.text_button(
            R(apply.0 - 99, apply.1, 89, 36),
            Action::CancelDevice,
            crate::tr!(cfg_cancel),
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
        p.s.center(apply, crate::tr!(cfg_done), 14, 650, t.contrast);
    }
    fn device_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let c = &self.cfg;
        if !c.battery {
            let text = self.inventory_status();
            let font = indicators::caption_size(p.s, text, b.w, 14, 550);
            p.s.center(b.row(82), text, font, 550, t.muted);
            self.display_link(p, b, 126);
            return;
        }
        let slots = self.detected_slots();
        let pages = slots.len().div_ceil(3).max(1);
        let page = self.device_page % pages;
        let mut rows = 0;
        for (rank, (slot, kind, d)) in slots.iter().copied().skip(page * 3).take(3).enumerate() {
            rows += 1;
            let row = b.row(82 + rank as i32 * 44);
            let (enabled, threshold, edit, toggle, scope) = match slot {
                crate::devices::DeviceSlot::Primary(device) => (
                    c.enabled_devices[device as usize],
                    c.profiles.threshold(Some(device), c.low_level),
                    Action::EditDevice(device),
                    Action::Device(device),
                    crate::charge::Scope::Device(device),
                ),
                crate::devices::DeviceSlot::Extra(key) => (
                    c.extra_device_visible(key),
                    c.profiles.extra_threshold(key, c.low_level),
                    Action::EditExtraDevice(key),
                    Action::ExtraDevice(key),
                    kind.primary()
                        .map(crate::charge::Scope::Device)
                        .unwrap_or(crate::charge::Scope::Common),
                ),
            };
            let ink = if enabled { t.ink } else { t.dim };
            let (value, _, live) = equipment::level(d);
            let color = if enabled && live {
                equipment::charge_color(t, d, threshold, c.light)
            } else {
                t.dim
            };
            let active = self
                .device_draft
                .as_ref()
                .is_some_and(|item| item.slot == slot);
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
                equipment::kind_icon_mark(Some(kind), self.cfg.look(scope).icon),
                ink,
            );
            let label = c.profiles.slot_label(slot, kind, &d.sample);
            let level = if enabled { &value } else { crate::tr!(cfg_off) };
            let (name_rect, pt, level_rect) = b.device_fields(p.s, row.1, label, level);
            p.s.left(name_rect, label, pt, 500, ink);
            p.s.right(level_rect, level, 13, 600, color);
            let edit_right = if b.w < 380 { 72 } else { 77 };
            p.s.mark(
                R(b.x + b.w - edit_right, row.1 + 10, 16, 16),
                if active { Mark::Up } else { Mark::Edit },
                if active || p.hover == Some(edit) {
                    t.ink
                } else {
                    t.dim
                },
            );
            p.switch(b.end(82 + rank as i32 * 44, 42), toggle, enabled);
        }
        if pages > 1 {
            let turn = R(b.x + b.w - 69, b.y + 82 + rows * 44, 69, 32);
            p.text_button(
                turn,
                Action::NextDevices,
                &format!("{} / {}  ›", page + 1, pages),
            );
            rows += 1;
        }
        if rows == 0 && (!c.bluetooth || self.accessories.is_empty()) {
            p.s.left(b.row(82), self.inventory_status(), 13, 500, t.muted);
            rows += 1;
        }
        let b = b.shifted(82 + rows * 44 - 243);
        self.bluetooth_link(p, b);
        p.rule(b.x, b.y + 292, b.w);
        if let Some(draft) = &self.device_draft {
            self.profile_controls(p, b, draft);
            return;
        }
        p.check(
            b,
            307,
            crate::tr!(cfg_low_devices),
            Action::LowNotice,
            c.low_notice,
        );
        let threshold = c.low_notice || !c.level_colors;
        if threshold {
            p.row(
                b,
                352,
                if c.low_notice {
                    crate::tr!(cfg_threshold)
                } else {
                    crate::tr!(cfg_color_threshold)
                },
                &[
                    ("10%", Action::Low(10)),
                    ("20%", Action::Low(20)),
                    ("30%", Action::Low(30)),
                ],
                Action::Low(c.low_level),
            );
        }
        if c.enabled_devices.contains(&true) || !self.devices.1.is_empty() {
            p.check(
                b,
                if threshold { 397 } else { 352 },
                crate::tr!(cfg_show_disconnected),
                Action::Offline,
                c.show_offline,
            );
        }
    }
    fn ai_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let c = &self.cfg;
        let b = if c.ai {
            p.row(
                b,
                83,
                crate::tr!(cfg_remaining),
                &[
                    (
                        crate::tr!(cfg_five_hours),
                        Action::SelectPriority(Priority::Short),
                    ),
                    (
                        crate::tr!(cfg_week),
                        Action::SelectPriority(Priority::Weekly),
                    ),
                    (
                        crate::tr!(cfg_minimum),
                        Action::SelectPriority(Priority::Lowest),
                    ),
                ],
                Action::SelectPriority(c.priority),
            );
            p.row(
                b,
                136,
                crate::tr!(cfg_refresh),
                &[
                    (crate::tr!(cfg_manual), Action::RefreshInterval(0)),
                    (crate::tr!(cfg_mins_10), Action::RefreshInterval(10)),
                    (crate::tr!(cfg_mins_30), Action::RefreshInterval(30)),
                ],
                Action::RefreshInterval(c.refresh_mins),
            );
            p.rule(b.x, b.y + 192, b.w);
            b
        } else {
            b.shifted(-121)
        };
        let providers = self.providers();
        let pages = providers.len().div_ceil(PROVIDERS_PER_PAGE).max(1);
        let page = self.provider_page % pages;
        p.s.left(
            R(b.x, b.y + 204, b.w - 175, 36),
            crate::tr!(cfg_sources),
            15,
            650,
            t.ink,
        );
        if pages > 1 {
            let turn = b.end(204, 195);
            p.text_button(
                R(turn.0, turn.1, 69, 32),
                Action::NextProviders,
                &format!("{} / {}  ›", page + 1, pages),
            );
        }
        self.refresh_button(
            p,
            b.end(204, 116),
            Action::Rescan,
            Some(crate::tr!(cfg_rescan_list)),
            false,
        );
        if providers.is_empty() {
            p.small(b, 263, crate::tr!(cfg_no_clients));
            p.small(b, 288, crate::tr!(cfg_rescan));
        }
        for (row, i) in providers
            .into_iter()
            .skip(page * PROVIDERS_PER_PAGE)
            .take(PROVIDERS_PER_PAGE)
            .enumerate()
        {
            let (id, name) = CLIENTS[i];
            let on = c.provider_visible(id);
            let r = b.row(252 + 47 * row as i32);
            p.s.brand(R(r.0, r.1 + 8, 20, 20), id, c.light);
            p.s.left(
                R(r.0 + 31, r.1, r.2 - 193, 36),
                name,
                b.text(),
                550,
                if on { t.ink } else { t.dim },
            );
            let status = match self.snapshot(i) {
                Some(s) if !s.fresh(p.now) => crate::tr!(cfg_stale).into(),
                Some(s) => match p.now.saturating_sub(s.captured).max(0) / 60 {
                    0 => crate::tr!(cfg_now).into(),
                    n => crate::tr!(cfg_minutes_ago, n = n),
                },
                None if self.commands.get(i) == Some(&true) => crate::tr!(cfg_waiting).into(),
                None => crate::tr!(cfg_no_data).into(),
            };
            p.s.right(R(r.0 + r.2 - 158, r.1, 105, 36), &status, 12, 500, t.dim);
            p.switch(r, Action::ShowProvider(i), on);
        }
    }
    fn mixer_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        p.row(
            b,
            86,
            crate::tr!(cfg_wheel),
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
            143,
            crate::tr!(cfg_active_only),
            Action::ActiveOnly,
            c.active_only,
        );
        p.rule(b.x, b.y + 202, b.w);
        p.s.left(b.row(222), crate::tr!(cfg_mic), 18, 650, t.ink);
        let y = b.y + 274;
        if let Some(mic) = &self.audio.mic {
            let tone = if mic.muted { t.warning } else { t.ink };
            p.s.mark(
                R(b.x, y + 11, 26, 26),
                if mic.muted { Mark::MicOff } else { Mark::Mic },
                tone,
            );
            p.s.left(
                R(b.x + 41, y, b.w - 169, 24),
                &mic.display_name(),
                b.text(),
                600,
                t.ink,
            );
            p.s.left(
                R(b.x + 41, y + 24, b.w - 169, 21),
                if mic.muted {
                    crate::tr!(cfg_muted)
                } else {
                    crate::tr!(cfg_unmuted)
                },
                13,
                500,
                tone,
            );
            let r = b.end(279, 116);
            if self.mic_busy() {
                p.s.center(r, crate::tr!(cfg_checking_mic), 13, 500, t.muted);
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
                        crate::tr!(cfg_unmute)
                    } else {
                        crate::tr!(cfg_mute)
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
                    crate::tr!(cfg_finding_mic)
                } else {
                    crate::tr!(cfg_missing_mic)
                },
                b.text(),
                500,
                t.dim,
            );
        }
    }
    fn speed_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        use crate::storage::SpeedView::{Icon, Live, Result};
        let b = if c.speed {
            p.row(
                b,
                86,
                crate::tr!(cfg_indicator),
                &[
                    (crate::tr!(cfg_icon), Action::SpeedView(Icon)),
                    (crate::tr!(cfg_test), Action::SpeedView(Result)),
                    (crate::tr!(cfg_traffic), Action::SpeedView(Live)),
                ],
                Action::SpeedView(c.speed_view()),
            );
            b
        } else {
            b.shifted(-59)
        };
        p.row(
            b,
            145,
            crate::tr!(cfg_test_size),
            &[
                (crate::tr!(cfg_mb_12), Action::Extended(false)),
                (crate::tr!(cfg_mb_40), Action::Extended(true)),
            ],
            Action::Extended(c.extended),
        );
        p.rule(b.x, b.y + 205, b.w);
        self.history_table(p, Page::Settings, b.row(224));
    }
}
