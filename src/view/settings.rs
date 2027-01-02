//! A persistent navigation rail and one page of settings. Short monitors can scroll
//! through every row. Negative y coordinates keep focus order independent of the viewport.
use super::*;
use crate::model::{Accent, QuotaStyle};

mod accounts;
mod appearance;
pub use accounts::{ACCOUNT_ROWS, AccountAction, AccountEdit, AccountPanel};
mod daylight;
mod display;
mod downloads;
mod flags;
mod gallery;
mod hardware;
mod header;
mod hotkeys;
mod music;
mod player;
mod releases;
mod screens;
pub(super) mod widget;
mod workspaces;
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Detail {
    #[default]
    Main,
    Screens,
    Profiles,
    Visibility,
    Widget(Widget),
    Daylight,
    Battery(crate::charge::Scope),
    DeviceIcons(DeviceFamily, Option<crate::charge::Scope>),
    LimitStyle(Option<usize>),
    Accounts,
    Bluetooth,
    History,
    Release(crate::updates::Release),
    Music,
    PlayerLook,
}
impl Detail {
    pub fn parent(self) -> Self {
        match self {
            Self::DeviceIcons(_, Some(scope)) => Self::Battery(scope),
            Self::Daylight => Self::Widget(Widget::Brightness),
            _ => Self::Main,
        }
    }
    pub fn depth(self) -> u8 {
        match self {
            Self::Main | Self::PlayerLook => 0,
            Self::DeviceIcons(_, Some(_)) | Self::Daylight => 2,
            _ => 1,
        }
    }
}

const FULL: i32 = 706;
const HEIGHT: i32 = 536;
const SIDE: i32 = 194;
const NARROW: i32 = 62;
pub(super) fn sidebar_width(w: i32) -> i32 {
    if w < 624 { NARROW } else { SIDE }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(usize)]
pub enum Section {
    #[default]
    Panel,
    Appearance,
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
    pub const ALL: [Self; 10] = [
        Self::Panel,
        Self::Appearance,
        Self::Player,
        Self::Devices,
        Self::Limits,
        Self::Sound,
        Self::Network,
        Self::Downloads,
        Self::Hotkeys,
        Self::General,
    ];
    /// Keep Ctrl+1…9 stable for users of the old rail. Ctrl+0 opens updates.
    pub fn numbered(index: usize) -> Option<Self> {
        Self::ALL
            .into_iter()
            .filter(|s| *s != Self::Appearance)
            .nth(index)
    }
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
            Page::Settings | Page::Brightness | Page::Timers | Page::System => Self::Panel,
            Page::Notice => Self::Alerts,
        }
    }
    pub fn from_widget(w: Widget) -> Self {
        match w {
            Widget::Player => Self::Player,
            Widget::Battery => Self::Devices,
            Widget::Limits => Self::Limits,
            Widget::Mixer | Widget::Speaker | Widget::Microphone => Self::Sound,
            Widget::Speed => Self::Network,
            Widget::Downloads => Self::Downloads,
            Widget::Brightness | Widget::Timers | Widget::System => Self::Panel,
        }
    }
    fn info(self) -> (&'static str, Mark, Option<Page>) {
        match self {
            Self::Panel => (crate::tr!(nav_panel), Mark::Layout, None),
            Self::Appearance => (crate::tr!(nav_appearance), Mark::Appearance, None),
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
    fn group(&mut self, b: Body, y: i32, label: &str) {
        self.s
            .left(R(b.x, b.y + y, b.w, 24), label, 13, 630, self.t.muted);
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
    /// Draw a light secondary button without taking away any of its hit area.
    fn tool(&mut self, r: R, a: Action) {
        self.target(r, a);
        let inset = (r.3 - 28).max(0) / 2;
        let bg = blend(
            self.t.bg,
            self.t.ink,
            if self.hover == Some(a) { 0.13 } else { 0.062 },
        );
        self.s
            .fill(R(r.0, r.1 + inset, r.2, r.3 - 2 * inset), 12, bg);
    }
    fn text_button(&mut self, r: R, a: Action, label: &str) {
        self.tool(r, a);
        let font = indicators::caption_size(self.s, label, r.2 - 12, 13, 570);
        self.s.center(r, label, font, 570, self.t.ink);
    }
    pub(super) fn link(&mut self, r: R, a: Action, label: &str, icon: Mark) {
        self.tool(r, a);
        let font = indicators::caption_size(self.s, label, r.2 - 30, 13, 550).max(11);
        self.s
            .center(R(r.0 + 3, r.1, r.2 - 24, r.3), label, font, 550, self.t.ink);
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
        let side = sidebar_width(w);
        R(side + 8, 9, w - side - 17, h - 18)
    }
    pub fn max_scroll(&self) -> i32 {
        self.content_height() - self.settings_size().1
    }
    fn content_height(&self) -> i32 {
        match (self.section, self.detail) {
            (Section::Hotkeys, Detail::Main) => hotkeys::CONTENT_HEIGHT,
            (Section::Panel, Detail::Main) => display::PANEL_HEIGHT,
            (_, Detail::Screens) => screens::CONTENT_HEIGHT,
            (Section::Limits, Detail::Main) if self.cfg.ai => {
                HEIGHT + (self.providers().len().min(PROVIDERS_PER_PAGE) as i32 * 47 - 141).max(0)
            }
            _ => HEIGHT,
        }
    }

    /// Sidebar navigation starts at the top. A contextual link lands on
    /// the setting the user just asked for, without changing its value.
    pub fn link_target(&self, destination: Section) -> Option<Action> {
        match (self.section, destination) {
            (Section::Sound, Section::Hotkeys) => Some(Action::RecordHotkey(
                crate::shortcut::HotkeyAction::Microphone,
            )),
            (Section::Alerts, Section::Devices) if self.cfg.battery => Some(Action::LowNotice),
            (Section::Player, Section::Panel) => Some(Action::Media),
            (Section::Devices, Section::Panel) => Some(Action::Battery),
            _ => None,
        }
    }

    pub fn link_scroll(&self, target: Action) -> i32 {
        let h = self.settings_size().1;
        if h == self.content_height() {
            return 0;
        }
        let bottom = match target {
            Action::Media => display::WIDGET_Y + 36,
            Action::Battery => display::WIDGET_Y + 2 * display::ROW_STEP + 36,
            Action::RecordHotkey(hotkey) => 85 + (hotkey as i32 + 1) * 52,
            Action::LowNotice => self.device_preferences_top(self.detected_slots().len()) + 81,
            // Tool shortcuts land on the last group of the panel.
            _ => return self.max_scroll(),
        };
        (bottom + 14 - h).clamp(0, self.max_scroll())
    }
    fn sidebar(&self, p: &mut Paint, side: i32, h: i32, offset: i32) {
        let t = p.t;
        let bg = blend(t.bg, t.surface, 0.64);
        // Keep the rail accessible when the content scrolls. A very short
        // work area falls back to the original scrollable rail, preserving
        // comfortable pointer targets and keyboard access.
        const PIN_AT: i32 = 384;
        let (height, top) = if h >= PIN_AT {
            (h, 0)
        } else {
            (HEIGHT, offset.max(h - HEIGHT))
        };
        let space =
            |short: i32, tall: i32| short + (tall - short) * (height - PIN_AT) / (HEIGHT - PIN_AT);
        let brand = space(48, 66);
        let gap = space(8, 18);
        let rows = height - brand - 2 * gap - space(10, 24);
        let row = |index: i32| rows * index / Section::ALL.len() as i32;
        let y0 = top + brand;
        let compact = side == NARROW;
        let logo = top + (brand - 66) / 2
            - if compact && crate::storage::PREVIEW {
                8
            } else {
                0
            };
        let mark_x = if compact { 19 } else { 25 };
        p.s.fill(R(mark_x, logo + 27, 24, 7), 4, t.ink);
        p.s.fill(R(mark_x, logo + 38, 16, 7), 4, t.dim);
        if !compact {
            p.s.left(R(59, logo + 16, 126, 40), "Barlets", 22, 750, t.ink);
        }
        if crate::storage::PREVIEW {
            let tag = if compact {
                R(5, y0 - 20, side - 10, 17)
            } else {
                R(138, logo + 22, 50, 30)
            };
            p.s.center(tag, "Preview", 11, 600, t.dim);
        }
        let edge = if compact { 10 } else { 13 };
        for (index, section) in Section::ALL.into_iter().enumerate() {
            let (title, icon, _) = section.info();
            let i = index as i32;
            let group = i32::from(i >= 2) + i32::from(i >= 8);
            let y = y0 + row(i) + gap * group;
            let rect = R(edge, y, side - edge * 2, row(i + 1) - row(i) - 3);
            let action = Action::Tab(section);
            let chosen = self.section.parent().unwrap_or(self.section) == section;
            let hover = p.hover == Some(action);
            let tone = if chosen || hover { t.ink } else { t.dim };
            p.target(rect, action);
            if chosen || hover {
                p.s.fill(
                    rect,
                    13,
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
        for y in [row(2), row(8) + gap] {
            p.s.fill(
                R(edge + 6, y0 + y + gap / 2 - 2, side - 2 * edge - 12, 1),
                0,
                blend(bg, t.ink, 0.095),
            );
        }
    }

    pub(super) fn options(&self, p: &mut Paint) {
        let (w, h) = self.settings_size();
        let side = sidebar_width(w);
        let pad = if w < 624 { 16 } else { 26 };
        let offset = -self.scroll.clamp(0, self.max_scroll());
        let b = Body {
            x: side + pad,
            y: offset,
            w: w - side - 2 * pad,
        };
        let t = p.t;
        self.sidebar(p, side, h, offset);
        // Keep close, back and page actions available on high-DPI displays.
        // At tiny heights use the whole viewport for content instead.
        let pinned = h >= 288 && self.max_scroll() > 0;
        let toolbar = if pinned { Body { y: 0, ..b } } else { b };
        self.settings_header(p, toolbar, w - pad - 24);
        let top = if self.detail.indicator_link().is_some() {
            60
        } else {
            69
        };
        if pinned {
            p.hits.5 = Some((p.hits.0.len(), top));
            // A cached slider must also stay below the header as it moves.
            p.slide = p.slide.filter(|s| s.frame.1 >= top);
        }
        let header = (pinned && offset < 0).then(|| {
            let area = R(side + 1, 0, w - side - 1, top);
            (area, p.s.save_region(area))
        });
        match self.detail {
            Detail::Battery(scope) => self.charge_options(p, b, scope),
            Detail::DeviceIcons(family, origin) => self.device_icons(p, b, family, origin),
            Detail::LimitStyle(provider) => self.limit_options(p, b, provider),
            Detail::Screens => self.screen_options(p, b),
            Detail::Profiles => self.profile_options(p, b),
            Detail::Visibility => self.visibility_options(p, b),
            Detail::Widget(w) => self.widget_options(p, b, w),
            Detail::Daylight => self.daylight_options(p, b),
            Detail::Music => self.music_options(p, b),
            Detail::Bluetooth => self.bluetooth_options(p, b),
            Detail::Accounts => self.account_options(p, b),
            Detail::History => self.download_history(p, b),
            Detail::Release(release) => self.release_details(p, b, release),
            Detail::Main | Detail::PlayerLook => match self.section {
                Section::General => self.general_options(p, b),
                Section::Player => self.media_options(p, b),
                Section::Limits => self.ai_options(p, b),
                Section::Panel => self.display_options(p, b),
                Section::Appearance => self.appearance_options(p, b),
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
                R(b.x, offset + self.content_height() - 35, b.w, 25),
                &self.status,
                12,
                500,
                t.muted,
            );
        }
        if let Some((area, saved)) = header {
            p.s.restore_region(area, &saved);
        }
        if self.section == Section::General && self.detail == Detail::Main && self.language_menu {
            self.languages(p, b, w, h);
        }
        if self.max_scroll() > 0 && !self.language_menu {
            let edge = p.hits.5.map_or(top, |(_, height)| height);
            // Bound the masks to the content column to keep the sidebar,
            // window rim and fixed controls pixel-identical while scrolling.
            if pinned && offset < 0 {
                p.s.fade_list_edge(R(b.x - 6, edge, b.w + 12, 9), t.bg, true);
            }
            if pinned && -offset < self.max_scroll() {
                p.s.fade_list_edge(R(b.x - 6, h - 16, b.w + 12, 16), t.bg, false);
            }
            let start = if pinned { edge + 8 } else { 15 };
            let span = h - start - 15;
            let thumb = (span * span / (span + self.max_scroll())).max(24);
            let y = start + (span - thumb) * -offset / self.max_scroll();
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
        p.row(
            b,
            86,
            crate::tr!(cfg_show_time),
            &[
                (crate::tr!(cfg_seconds_5), Action::NoticeDuration(5)),
                (crate::tr!(cfg_seconds_8), Action::NoticeDuration(8)),
                (crate::tr!(cfg_seconds_15), Action::NoticeDuration(15)),
            ],
            Action::NoticeDuration(c.notice_secs),
        );
        p.rule(b.x, b.y + 138, b.w);
        let desc = |corner| match corner {
            Corner::TopLeft => crate::tr!(cfg_top_left),
            Corner::TopRight => crate::tr!(cfg_top_right),
            Corner::BottomLeft => crate::tr!(cfg_bottom_left),
            Corner::BottomRight => crate::tr!(cfg_bottom_right),
        };
        let chosen = match p.hover {
            Some(Action::NoticeCorner(corner)) => corner,
            _ => c.corner,
        };
        let row = b.row(149);
        p.s.left(
            R(row.0, row.1, row.2 / 2, 36),
            crate::tr!(cfg_corner),
            b.text(),
            550,
            t.ink,
        );
        p.s.right(
            R(row.0 + row.2 / 2, row.1, row.2 / 2, 36),
            desc(chosen),
            13,
            550,
            t.muted,
        );

        // These are the four actual click targets. Even the compact layout
        // has room to show a desktop with the alert in the chosen corner.
        let w = (b.w - 26).min(304);
        let frame = R(b.x + (b.w - w) / 2, b.y + 196, w, 140);
        let mid = frame.0 + w / 2;
        p.s.fill(R(mid - 6, frame.1 + 138, 12, 10), 2, t.edge);
        p.s.fill(R(mid - 27, frame.1 + 147, 54, 4), 2, t.edge);
        p.s.fill(frame, 15, blend(t.bg, t.ink, 0.27));
        p.s.fill(frame.inset(2), 13, t.surface);
        p.s.fill(
            R(frame.0 + 4, frame.1 + 117, w - 8, 19),
            9,
            blend(t.bg, t.ink, 0.10),
        );
        for n in -2..=2 {
            p.s.fill(
                R(mid + 13 * n - 4, frame.1 + 122, 8, 8),
                3,
                if n == 0 { t.ink } else { t.dim },
            );
        }
        for corner in Corner::ALL {
            let action = Action::NoticeCorner(corner);
            let x = if corner.right() {
                frame.0 + w - 101
            } else {
                frame.0 + 12
            };
            let y = if corner.bottom() {
                frame.1 + 68
            } else {
                frame.1 + 12
            };
            let preview = R(x, y, 89, 37);
            let hit = R(x - 6, y - 6, 101, 49);
            p.target(hit, action);
            let active = c.corner == corner;
            let hover = p.hover == Some(action);
            let bg = if active {
                t.accent
            } else {
                blend(t.surface, t.ink, if hover { 0.19 } else { 0.075 })
            };
            p.s.fill(preview, 9, bg);
            let ink = if active {
                t.contrast
            } else if hover {
                t.ink
            } else {
                t.dim
            };
            if active || hover {
                p.s.mark(R(x + 8, y + 5, 16, 16), Mark::Low, ink);
                p.s.fill(R(x + 30, y + 11, 48, 4), 2, ink);
                p.s.fill(R(x + 9, y + 25, 70, 4), 2, blend(bg, ink, 0.23));
                p.s.fill(
                    R(x + 9, y + 25, 14, 4),
                    2,
                    if active { t.warning } else { ink },
                );
            } else {
                p.s.fill(R(x + 17, y + 14, 55, 3), 1, blend(bg, ink, 0.49));
                p.s.fill(R(x + 17, y + 21, 34, 3), 1, blend(bg, ink, 0.36));
            }
        }
        p.rule(b.x, b.y + 369, b.w);
        let r = b.row(387);
        let link = Action::GoTo(Section::Devices);
        p.target(r, link);
        if p.hover == Some(link) {
            p.s.fill(r, 12, t.surface);
        }
        let label = crate::tr!(cfg_low_devices);
        let font = indicators::caption_size(p.s, label, r.2 - 85, b.text(), 500);
        p.s.left(R(r.0, r.1, r.2 - 85, r.3), label, font, 500, t.ink);
        let level = if c.low_notice && c.battery {
            format!("{}%", c.low_level)
        } else {
            crate::tr!(cfg_off).into()
        };
        p.s.right(R(r.0 + r.2 - 82, r.1, 56, r.3), &level, 13, 550, t.dim);
        p.s.mark(R(r.0 + r.2 - 17, r.1 + 10, 16, 16), Mark::Right, t.muted);
        if c.release_notice_available(self.program) {
            p.check(
                b,
                439,
                crate::tr!(cfg_update_notification),
                Action::ReleaseNotice,
                c.release_notice,
            );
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
    fn profile_controls(&self, p: &mut Paint, b: Body, draft: &crate::devices::DeviceDraft) {
        let t = p.t;
        let y = b.y + 305;
        let reset = if b.w < 360 { 87 } else { 113 };
        let r = R(b.x, y, b.w - reset - 10, 38);
        let focus = draft.typing || p.hover == Some(Action::Rename);
        if !self.cfg.private_view() {
            p.target(r, Action::Rename);
        }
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
        let text = if self.cfg.private_view() {
            crate::tr!(space_hidden)
        } else {
            draft.name.text()
        };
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
        if !self.cfg.private_view() {
            p.text_button(
                b.end(306, reset),
                Action::DefaultName,
                if b.w < 360 {
                    crate::tr!(cfg_clear)
                } else {
                    crate::tr!(cfg_reset_name)
                },
            );
        }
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
    fn device_preferences_top(&self, total: usize) -> i32 {
        let pages = total.div_ceil(3).max(1);
        let rows = (total - (self.device_page % pages) * 3).min(3) + usize::from(pages > 1);
        let empty = total == 0 && (!self.cfg.bluetooth || self.accessories.is_empty());
        82 + (rows + usize::from(empty)) as i32 * 44 + (307 - 243)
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
        let rows = slots.len().saturating_sub(page * 3).min(3) as i32;
        for (rank, (slot, kind, d)) in slots.iter().copied().skip(page * 3).take(3).enumerate() {
            let row = b.row(82 + rank as i32 * 44);
            let (enabled, threshold, edit, toggle) = match slot {
                crate::devices::DeviceSlot::Primary(device) => (
                    c.enabled_devices[device as usize],
                    c.profiles.threshold(Some(device), c.low_level),
                    Action::EditDevice(device),
                    Action::Device(device),
                ),
                crate::devices::DeviceSlot::Extra(key) => (
                    c.extra_device_visible(key),
                    c.profiles.extra_threshold(key, c.low_level),
                    Action::EditExtraDevice(key),
                    Action::ExtraDevice(key),
                ),
            };
            let ink = if enabled { t.ink } else { t.dim };
            let charge = equipment::charge_at(d, p.now);
            let value = charge.caption();
            let color = if enabled {
                charge.color(t, threshold, c.light)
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
                DeviceFamily::from_kind(Some(kind)).mark(&self.cfg),
                ink,
            );
            let label = if c.private_view() {
                DeviceFamily::from_kind(Some(kind)).title()
            } else {
                c.profiles.slot_label(slot, kind, &d.sample)
            };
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
        }
        if rows == 0 && (!c.bluetooth || self.accessories.is_empty()) {
            p.s.left(b.row(82), self.inventory_status(), 13, 500, t.muted);
        }
        let b = b.shifted(self.device_preferences_top(slots.len()) - 307);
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
                crate::tr!(cfg_show_inactive),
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
            use crate::insights::Command;
            p.check(
                b,
                185,
                crate::tr!(insight_forecast_setting),
                Action::Insight(Command::ToggleForecast),
                c.quota_forecast,
            );
            p.check(
                b,
                229,
                crate::tr!(insight_alert_setting),
                Action::Insight(Command::ToggleAlerts),
                c.reset_alerts,
            );
            p.rule(b.x, b.y + 288, b.w);
            b.shifted(96)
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
        for (i, (title, device, busy, family, finding, missing)) in [
            (
                crate::tr!(cfg_speaker),
                self.audio.output.as_ref(),
                self.speaker_busy(),
                DeviceFamily::Speaker,
                crate::tr!(cfg_finding_speaker),
                crate::tr!(cfg_missing_speaker),
            ),
            (
                crate::tr!(cfg_mic),
                self.audio.mic.as_ref(),
                self.mic_busy(),
                DeviceFamily::Microphone,
                crate::tr!(cfg_finding_mic),
                crate::tr!(cfg_missing_mic),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let b = b.shifted(194 + i as i32 * 142);
            p.rule(b.x, b.y, b.w);
            let area = R(b.x, b.y + 14, b.w - 132, 34);
            let font = indicators::caption_size(p.s, title, area.2, 15, 640);
            p.s.left(area, title, font, 640, t.ink);
            if i == 0 {
                p.link(
                    b.end(13, 116),
                    Action::Outputs(true),
                    crate::tr!(audio_output),
                    Mark::Right,
                );
            } else {
                p.link(
                    b.end(13, 138),
                    Action::GoTo(Section::Hotkeys),
                    crate::tr!(cfg_hotkeys),
                    Mark::Right,
                );
            }
            let tile = R(b.x, b.y + 64, 40, 40);
            let mark = family.mark(c);
            let icons = Action::Detail(Detail::DeviceIcons(family, None));
            p.target(tile, icons);
            let hot = p.hover == Some(icons);
            let Some(device) = device else {
                if hot {
                    p.s.fill(tile, 13, t.surface);
                }
                p.s.mark(tile.inset(9), mark, if hot { t.ink } else { t.dim });
                p.s.left(
                    R(b.x + 52, b.y + 62, b.w - 52, 44),
                    if self.loading_audio { finding } else { missing },
                    b.text(),
                    500,
                    t.dim,
                );
                continue;
            };
            let ink = if device.muted { t.warning } else { t.muted };
            let bg = blend(t.bg, ink, if hot { 0.2 } else { 0.1 });
            p.s.fill(tile, 13, bg);
            if device.muted {
                p.s.muted_device(tile.inset(9), mark, t.warning, Some(bg));
            } else {
                p.s.mark(tile.inset(9), mark, t.ink);
            }
            let x = b.x + 52;
            let name = if c.private_view() {
                std::borrow::Cow::Borrowed(title)
            } else {
                device.display_name()
            };
            let text = R(x, b.y + 59, b.w - 166, 24);
            let font = indicators::caption_size(p.s, &name, text.2, b.text(), 600).max(12);
            p.s.left(text, &name, font, 600, t.ink);
            let desc = R(x, b.y + 83, text.2, 21);
            if i == 0 && !device.muted {
                p.s.left(desc, &format!("{}%", device.volume), 12, 580, t.muted);
                let track = R(x + 44, b.y + 92, (text.2 - 52).min(125), 4);
                p.s.fill(track, 2, t.edge);
                let value = (track.2 * i32::from(device.volume.min(100)) + 50) / 100;
                if value > 0 {
                    p.s.fill(R(track.0, track.1, value, track.3), 2, t.ink);
                }
            } else {
                let state = if device.muted {
                    crate::tr!(cfg_muted)
                } else {
                    crate::tr!(cfg_unmuted)
                };
                let state = if i == 0 {
                    format!("{state}   {}%", device.volume)
                } else {
                    state.into()
                };
                p.s.left(desc, &state, 12, 550, ink);
            }
            let button = b.end(66, 102);
            if busy {
                let label = crate::tr!(cfg_checking_mic);
                p.s.center(
                    button,
                    label,
                    indicators::caption_size(p.s, label, button.2, 13, 500),
                    500,
                    t.muted,
                );
            } else {
                p.text_button(
                    button,
                    Action::Mute(device.id),
                    if device.muted {
                        crate::tr!(cfg_unmute)
                    } else {
                        crate::tr!(cfg_mute)
                    },
                );
            }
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
