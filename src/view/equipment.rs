use super::indicators::{Gauge, style_title};
#[cfg(test)]
use super::indicators::{STYLES, caption_size};
use super::*;
#[cfg(test)]
use crate::charge::{Label, Space};
use crate::{
    charge::{Border, Look, Scope},
    devices::{DeviceKind, DeviceSlot, DeviceState},
};

#[derive(Clone, Copy)]
pub(super) enum ItemKind {
    Primary(Peripheral),
    Extra(u64, DeviceKind),
    Bluetooth(u64, DeviceFamily),
}

impl ItemKind {
    pub(super) fn primary(self) -> Option<Peripheral> {
        match self {
            Self::Primary(p) => Some(p),
            _ => None,
        }
    }
    pub(super) fn family(self) -> DeviceFamily {
        match self {
            Self::Primary(p) => DeviceFamily::from_kind(Some(DeviceKind::from_peripheral(p))),
            Self::Extra(_, kind) => DeviceFamily::from_kind(Some(kind)),
            Self::Bluetooth(_, family) => family,
        }
    }
    pub(super) fn glance(self) -> Glance {
        match self {
            Self::Primary(p) => Glance::Device(p),
            Self::Extra(k, _) => Glance::ExtraDevice(k),
            Self::Bluetooth(k, _) => Glance::Bluetooth(k),
        }
    }
    pub(super) fn scope(self) -> Scope {
        match self {
            Self::Primary(p) => Scope::Device(p),
            Self::Extra(_, k) => match k.primary() {
                Some(p) => Scope::Device(p),
                None => Scope::Common,
            },
            Self::Bluetooth(_, _) => Scope::Bluetooth,
        }
    }
}

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// Presentation only. Remembered percentages never become live samples
/// or carry a charging flag, even while the indicator stays bright.
#[derive(Clone, Copy)]
pub(super) struct Charge {
    pub(super) percent: Option<u8>,
    connection: Connection,
    charging: bool,
    mv: Option<u16>,
    age: Option<i64>,
}

pub(super) fn charge_at(d: DeviceState, now: i64) -> Charge {
    let s = d.sample;
    let saved = d.last.filter(|last| {
        s.battery.is_none() && d.present() && s.connection != Connection::Usb && last.seen <= now
    });
    Charge {
        percent: s
            .battery
            .map(|b| b.percent)
            .or_else(|| saved.map(|v| v.percent)),
        connection: s.connection,
        charging: s.battery.is_some_and(|b| b.charging),
        mv: s.mv.or_else(|| saved.and_then(|v| v.mv)),
        age: saved.map(|v| now.saturating_sub(v.seen)),
    }
}

impl Charge {
    pub(super) fn bright(self) -> bool {
        self.percent.is_some() && self.age.is_none_or(|age| age <= HOUR)
    }

    fn refresh_in(self, show_age: bool) -> Option<i64> {
        let age = self.age?;
        if age <= HOUR {
            return Some(HOUR + 1 - age);
        }
        let unit = if age < DAY { HOUR } else { DAY };
        show_age.then_some(unit - age % unit)
    }

    pub(super) fn caption(self) -> String {
        if let Some(percent) = self.percent {
            let prefix = if !self.bright() {
                "~"
            } else if self.mv.is_some() {
                "≈"
            } else {
                ""
            };
            format!("{prefix}{percent}%")
        } else if self.connection == Connection::Usb {
            "USB".into()
        } else {
            "—".into()
        }
    }

    pub(super) fn status(self, compact: bool) -> String {
        if let Some(age) = self.age
            && age > HOUR
        {
            let elapsed = if age < DAY {
                crate::tr!(charge_hours, count = age / HOUR)
            } else {
                crate::tr!(charge_days, count = age / DAY)
            };
            return crate::tr!(charge_last, age = elapsed);
        }
        let status = if self.charging {
            crate::tr!(charge_charging)
        } else if self.connection == Connection::Usb {
            crate::tr!(charge_wired)
        } else if self.age.is_some() {
            crate::tr!(charge_wireless)
        } else if self.percent.is_some() {
            crate::tr!(charge_connected)
        } else {
            match self.connection {
                Connection::Wireless => crate::tr!(charge_wireless),
                Connection::Absent => crate::tr!(charge_absent),
                Connection::NoLink => crate::tr!(charge_no_reading),
                _ => crate::tr!(charge_unavailable),
            }
        };
        if !compact && let Some(mv) = self.mv {
            return crate::tr!(charge_estimated, power = status, mv = mv);
        }
        status.into()
    }

    pub(super) fn color(self, t: Theme, low: u8, light: bool) -> Color {
        let Some(percent) = self.percent.filter(|_| self.bright()) else {
            return t.dim;
        };
        if let Some(palette) = t.levels {
            palette.ink(percent)
        } else if self.charging {
            if light { 0x008661 } else { 0x58ecc4 }
        } else if percent <= low {
            t.warning
        } else {
            t.accent
        }
    }
}
#[test]
fn usb_label_describes_the_connection_even_with_an_old_wireless_reading() {
    let mut device = DeviceState {
        sample: Sample::status(Connection::Usb),
        last: None,
    };
    assert_eq!(charge_at(device, 60).status(false), "Подключено по кабелю");
    device.last = Some(crate::devices::LastReading {
        percent: 40,
        mv: None,
        seen: 10,
    });
    assert_eq!(charge_at(device, 60).status(false), "Подключено по кабелю");
    let shown = charge_at(device, 60);
    assert_eq!(shown.caption(), "USB");
    assert_eq!(shown.percent, None);
    assert!(!shown.bright());
    device.sample.battery = Some(Battery {
        percent: 81,
        charging: true,
    });
    assert_eq!(charge_at(device, 60).status(false), "Заряжается");
    let shown = charge_at(device, 60);
    assert_eq!(shown.caption(), "81%");
    assert_eq!(shown.percent, Some(81));
    assert!(shown.bright());
    device.sample.battery = Some(Battery {
        percent: 100,
        charging: false,
    });
    assert_eq!(charge_at(device, 60).status(false), "Подключено по кабелю");
    let shown = charge_at(device, 60);
    assert_eq!(shown.caption(), "100%");
    assert_eq!(shown.percent, Some(100));
    assert!(shown.bright());
}
pub(super) fn unit(look: Look) -> i32 {
    Gauge::device(look).width()
}

impl Ui {
    pub(super) fn visible_bluetooth(
        &self,
    ) -> impl Iterator<Item = &crate::devices::bluetooth::Accessory> {
        self.accessories
            .iter()
            .filter(|a| {
                self.cfg.battery
                    && self.cfg.bluetooth
                    && a.percent <= 100
                    && self.cfg.bluetooth_visible(a.key)
            })
            .take(8)
    }
    fn extra(&self) -> impl Iterator<Item = (ItemKind, DeviceState, &str)> {
        self.visible_bluetooth().map(|a| {
            let mut sample = Sample::status(Connection::Wireless);
            sample.battery = Some(Battery {
                percent: a.percent,
                charging: false,
            });
            (
                ItemKind::Bluetooth(a.key, DeviceFamily::accessory(&a.name)),
                DeviceState { sample, last: None },
                a.name.as_str(),
            )
        })
    }
    /// A profile supplies order and preferences, never evidence of hardware.
    pub(super) fn detected_devices(&self) -> impl Iterator<Item = Peripheral> + '_ {
        self.cfg
            .profiles
            .order()
            .into_iter()
            .filter(|&device| self.cfg.battery && self.devices.0[device as usize].present())
    }
    pub(super) fn detected_slots(&self) -> Vec<(DeviceSlot, DeviceKind, DeviceState)> {
        let mut out = Vec::new();
        for p in self.detected_devices() {
            out.push((
                DeviceSlot::Primary(p),
                DeviceKind::from_peripheral(p),
                self.devices.0[p as usize],
            ));
        }
        if self.cfg.battery {
            for e in &self.devices.1 {
                if e.state.present() {
                    out.push((DeviceSlot::Extra(e.key), e.kind, e.state));
                }
            }
        }
        out
    }
    fn equipment(&self) -> impl Iterator<Item = (ItemKind, DeviceState, &str)> {
        let primary = self.detected_devices().map(|d| {
            (
                ItemKind::Primary(d),
                self.devices.0[d as usize],
                self.cfg
                    .profiles
                    .reported_label(d, &self.devices.0[d as usize].sample),
            )
        });
        let extras = self
            .devices
            .1
            .iter()
            .filter(|e| self.cfg.battery && e.state.present())
            .map(|e| {
                (
                    ItemKind::Extra(e.key, e.kind),
                    e.state,
                    self.cfg
                        .profiles
                        .extra_label(e.key, e.kind, &e.state.sample),
                )
            });
        primary.chain(extras).chain(self.extra())
    }
    pub(super) fn item_enabled(&self, item: ItemKind) -> bool {
        match item {
            ItemKind::Primary(dev) => self.cfg.enabled_devices[dev as usize],
            ItemKind::Extra(key, _) => self.cfg.extra_device_visible(key),
            ItemKind::Bluetooth(_, _) => true,
        }
    }
    pub(super) fn item_threshold(&self, item: ItemKind) -> u8 {
        match item {
            ItemKind::Primary(dev) => self.cfg.profiles.threshold(Some(dev), self.cfg.low_level),
            ItemKind::Extra(key, _) => self.cfg.profiles.extra_threshold(key, self.cfg.low_level),
            ItemKind::Bluetooth(_, _) => self.cfg.low_level,
        }
    }
    pub(super) fn devices_visible(&self) -> impl Iterator<Item = (ItemKind, DeviceState, &str)> {
        self.devices_enabled()
            .filter(|(_, d, _)| self.cfg.show_battery(d.sample.battery.map(|b| b.percent)))
    }

    /// The settings preview remains useful even while the smart threshold
    /// hides every charged device on the taskbar.
    pub(super) fn devices_enabled(&self) -> impl Iterator<Item = (ItemKind, DeviceState, &str)> {
        self.equipment().filter(|&(item, d, _)| {
            self.item_enabled(item)
                && !(d.sample.connection == Connection::Usb && d.sample.battery.is_none())
                && (d.sample.battery.is_some() || (self.cfg.show_offline && d.present()))
        })
    }
    pub fn device_pages(&self) -> usize {
        self.equipment().count().div_ceil(3).max(1)
    }
    pub(super) fn inventory_status(&self) -> &'static str {
        if !self.cfg.battery {
            crate::tr!(cfg_show_battery)
        } else if self.probing {
            crate::tr!(cfg_reading)
        } else if self.cfg.bluetooth && !self.accessories.is_empty() {
            crate::tr!(cfg_bluetooth)
        } else {
            crate::tr!(cfg_no_equipment)
        }
    }
    fn gallery_y(&self) -> i32 {
        // Keep the frame still when paging through a partially filled last page.
        64 + self.equipment().count().clamp(1, 3) as i32 * 74
    }
    fn bluetooth_footer(&self) -> bool {
        self.extra().next().is_some()
    }
    pub(super) fn device_card_height(&self) -> i32 {
        self.gallery_y() + if self.bluetooth_footer() { 88 } else { 58 }
    }
    pub(super) fn battery_tiles(&self) -> impl Iterator<Item = (R, ItemKind, DeviceState, Look)> {
        self.devices_visible().scan(0, |left, (item, d, _)| {
            let look = self.cfg.look(item.scope());
            let w = unit(look);
            let area = R(*left, 0, w, 40);
            *left += w;
            Some((area, item, d, look))
        })
    }
    pub fn battery_width(&self) -> i32 {
        self.battery_tiles().map(|(r, ..)| r.2).sum()
    }

    /// Only the first color change matters on the strip. A visible time
    /// label also needs updating at each subsequent hour or day boundary.
    pub fn charge_refresh_in(
        &self,
        now: i64,
        strip: bool,
        page: Option<Page>,
        glance: Option<&Glance>,
    ) -> Option<i64> {
        let card = page == Some(Page::Battery);
        let settings = page == Some(Page::Settings)
            && matches!(self.section, Section::Devices | Section::Panel);
        let indicator = settings || (strip && self.cfg.show_offline && self.cfg.show_battery(None));
        if !self.cfg.battery || !(indicator || card) {
            return None;
        }
        self.equipment()
            .enumerate()
            .filter_map(|(i, (item, d, _))| {
                if d.last.is_none() || d.sample.battery.is_some() || !self.item_enabled(item) {
                    return None;
                }
                let show_age =
                    (card && i / 3 == self.device_page) || glance == Some(&item.glance());
                if !(show_age || indicator) {
                    return None;
                }
                charge_at(d, now).refresh_in(show_age)
            })
            .min()
    }

    pub(super) fn charge(&self, p: &mut Paint, x: i32) {
        let width = self.battery_width();
        if width == 0 {
            return;
        }
        p.target(R(x, 0, width, 40), Action::Open(Page::Battery));
        for (mut r, item, d, look) in self.battery_tiles() {
            r.0 += x;
            p.hits.3.push((r, item.glance()));
            let charge = charge_at(d, p.now);
            let ink = charge.color(p.t, self.item_threshold(item), self.light_bar);
            p.device_tile_mark(r, item.family().mark(&self.cfg), charge, look, ink);
        }
    }
    pub(super) fn device_card(&self, p: &mut Paint) {
        let mut t = p.t;
        t.accent = self.cfg.accent.rgb(self.cfg.light);
        let pages = self.device_pages();
        let page = self.device_page % pages;
        let refresh = Action::ReadDevices;
        let expanded = self.refreshes.showing(refresh);
        let width = if expanded { 108 } else { 32 };
        let turn = R(W - 78 - width - 64, 10, 60, 30);
        let title_width = if pages > 1 {
            turn.0 - 23
        } else {
            W - 102 - width
        };
        let title = crate::tr!(charge_devices);
        p.header("");
        let size = super::indicators::caption_size(p.s, title, title_width, 19, 700);
        p.s.left(R(18, 9, title_width, 32), title, size, 700, t.ink);
        if self.cfg.battery {
            self.refresh_button(
                p,
                R(W - 76 - width, 9, width, 32),
                refresh,
                expanded.then_some(crate::tr!(cfg_refresh)),
                self.probing,
            );
        }
        if pages > 1 {
            p.button(turn, Action::NextDevices, t.raised, 7);
            p.s.center(
                turn,
                &format!("{} / {}  ›", page + 1, pages),
                13,
                500,
                t.ink,
            );
        }
        for (i, (item, d, name)) in self.equipment().skip(page * 3).take(3).enumerate() {
            let y = 53 + i as i32 * 74;
            let on = self.item_enabled(item) && self.cfg.battery;
            let charge = charge_at(d, p.now);
            let value = charge.caption();
            let color = charge.color(t, self.item_threshold(item), self.cfg.light);
            let ink = if on && (charge.bright() || d.sample.connection == Connection::Usb) {
                t.ink
            } else {
                t.muted
            };
            p.rule(18, y - 2, W - 36);
            p.s.mark(
                R(18, y + 13, 24, 24),
                item.family().mark(&self.cfg),
                if on { color } else { t.dim },
            );
            let name = if self.cfg.private_view() {
                item.family().title()
            } else {
                name
            };
            p.s.left(R(54, y + 8, 218, 23), name, 14, 650, ink);
            p.s.right(
                R(273, y + 8, 65, 23),
                if on { &value } else { crate::tr!(charge_off) },
                15,
                700,
                if on && charge.bright() {
                    if t.levels.is_some() { color } else { t.ink }
                } else {
                    t.dim
                },
            );
            let status = if matches!(item, ItemKind::Bluetooth(_, _)) {
                crate::tr!(charge_windows).to_string()
            } else if on {
                charge.status(false)
            } else {
                crate::tr!(charge_disabled).into()
            };
            p.s.left(R(54, y + 30, 284, 20), &status, 12, 500, t.dim);
            if let Some(v) = charge.percent.filter(|_| on) {
                p.meter(
                    R(54, y + 54, 284, 6),
                    v,
                    color,
                    self.cfg.look(item.scope()).style == BatteryStyle::Cells,
                );
            }
        }
        if self.equipment().next().is_none() {
            p.rule(18, 51, W - 36);
            if self.cfg.battery && self.cfg.bluetooth && !self.accessories.is_empty() {
                p.link(
                    R(57, 75, W - 114, 36),
                    Action::Detail(Detail::Bluetooth),
                    crate::tr!(cfg_bluetooth),
                    Mark::Right,
                );
            } else {
                p.s.center(
                    R(15, 62, W - 30, 62),
                    self.inventory_status(),
                    13,
                    550,
                    t.muted,
                );
            }
        }
        let gallery = R(14, self.gallery_y(), W - 28, 38);
        p.button(
            gallery,
            Action::Detail(Detail::Battery(Scope::Common)),
            t.surface,
            19,
        );
        p.s.left(
            R(28, gallery.1, 154, 38),
            crate::tr!(charge_gallery),
            13,
            600,
            t.ink,
        );
        p.s.right(
            R(184, gallery.1, W - 234, 38),
            style_title(self.cfg.style),
            13,
            500,
            t.muted,
        );
        p.s.mark(R(W - 42, gallery.1 + 11, 16, 16), Mark::Right, t.muted);
        if self.bluetooth_footer() {
            let text = crate::tr!(charge_items, count = self.extra().count());
            p.s.center(R(15, gallery.1 + 48, 326, 29), &text, 12, 500, t.dim);
        }
    }
}
impl Paint<'_> {
    pub(super) fn device_tile(
        &mut self,
        r: R,
        device: Option<Peripheral>,
        charge: Charge,
        look: Look,
        color: Color,
    ) {
        let family = DeviceFamily::from_scope(Scope::from_device(device));
        self.device_tile_mark(r, family.mark(self.cfg), charge, look, color);
    }

    pub(super) fn device_tile_mark(
        &mut self,
        r: R,
        mark: Mark,
        charge: Charge,
        look: Look,
        color: Color,
    ) {
        let R(x, y, w, _) = r;
        let t = self.t;
        let pct = charge.percent.map(|v| v.min(100));
        let icon = if charge.bright() { t.ink } else { t.dim };
        let charging = charge.charging;
        // The indicator preset adjusts this glyph relative to the app-wide weight.
        let factor = look.weight.icon_stroke() * self.s.icon_weight();
        let tile = Gauge::device(look).tile(r);
        let lower = self.indicator_track(r, &tile, look, pct, color);
        self.s.styled_mark(tile.icon, mark, icon, factor, lower);
        if tile.value.is_some() {
            let ink = if charge.bright()
                && (t.levels.is_some()
                    || charging
                    || color == t.warning
                    || (look.border() == Border::Off && tile.rail.is_none()))
            {
                color
            } else {
                icon
            };
            self.indicator_caption(&tile, look, &charge.caption(), ink);
        }
        if charging && tile.value.is_none() {
            let mx = x + w - 6;
            self.s.fill(R(mx - 5, y + 2, 11, 13), 5, t.bg);
            self.s.line(
                &[
                    (mx as f32 + 1.5, (y + 4) as f32),
                    ((mx - 2) as f32, (y + 9) as f32),
                    ((mx + 2) as f32, (y + 9) as f32),
                    ((mx - 1) as f32, (y + 13) as f32),
                ],
                1.55 * self.s.icon_weight(),
                color,
            );
        }
    }
}
#[cfg(test)]
mod customization_tests {
    use super::*;
    use crate::{
        charge::{Change, Weight},
        model::Accent,
    };
    const SIZES: [Density; 3] = [Density::Full, Density::Compact, Density::Mini];
    const SPACES: [Space; 3] = [Space::Tight, Space::Normal, Space::Airy];

    #[test]
    fn sleeping_mouse_keeps_the_same_taskbar_pixels_through_the_first_hour() {
        let seen = 100_000;
        let mut ui = Ui::demo(seen + 12);
        ui.reduced = true; // Compare the base glyph and meter independently of shimmer.
        ui.cfg.enabled_devices = [true, false, false];
        ui.cfg.bluetooth = false;
        ui.cfg.show_offline = true;
        let page = Some(Page::Strip(Widget::Battery));
        let live = ui.devices.0[0].sample;
        for (dpi, light, dynamic) in [(96, false, true), (144, true, false)] {
            ui.light_bar = light;
            ui.cfg.level_colors = dynamic;
            for style in [BatteryStyle::Number, BatteryStyle::Ring] {
                ui.cfg.style = style;
                let (w, h) = ui.size(page);
                let draw = |ui: &Ui, age| {
                    let mut s = Surface::new(w, h, dpi).unwrap();
                    ui.draw(&mut s, page, seen + age, None);
                    s
                };
                ui.devices.0[0].sample = live;
                let awake = draw(&ui, 0);
                ui.devices.0[0].sample = Sample::status(Connection::NoLink);
                for age in [0, 5, 3599, 3600] {
                    assert!(
                        awake.pixels() == draw(&ui, age).pixels(),
                        "{dpi} {style:?} {age}"
                    );
                }
                assert!(awake.pixels() != draw(&ui, 3601).pixels());
            }
        }
    }

    #[test]
    fn sleeping_mouse_only_reports_the_last_reading_after_an_hour() {
        let mut d = Ui::demo(112).devices.0[0];
        d.sample = Sample::status(Connection::NoLink);
        assert_eq!(
            charge_at(d, 3700).status(false),
            crate::tr!(charge_wireless)
        );
        assert_eq!(charge_at(d, 3701).status(false), "Данные 1 ч назад");
        assert_eq!(charge_at(d, 7300).status(false), "Данные 2 ч назад");
        assert_eq!(charge_at(d, 86_500).status(false), "Данные 1 дн. назад");
        crate::i18n::set_language(crate::i18n::Language::En);
        assert_eq!(charge_at(d, 3701).status(false), "Last reading 1 h ago");
    }

    #[test]
    fn sleeping_mouse_clock_only_wakes_for_a_visible_change() {
        let mut ui = Ui::demo(112);
        ui.cfg.show_offline = true;
        ui.cfg.set_smart(Widget::Battery, false);
        let card = Some(Page::Battery);
        let mouse = Glance::Device(Peripheral::Mouse);
        let other = Glance::Device(Peripheral::Headset);
        assert_eq!(ui.charge_refresh_in(100, true, card, None), None);
        ui.devices.0[0].sample = Sample::status(Connection::NoLink);
        assert_eq!(ui.charge_refresh_in(100, false, None, None), None);
        assert_eq!(ui.charge_refresh_in(105, true, None, None), Some(3596));
        assert_eq!(ui.charge_refresh_in(3700, true, None, None), Some(1));
        assert_eq!(ui.charge_refresh_in(3701, true, None, None), None);
        assert_eq!(ui.charge_refresh_in(3701, true, None, Some(&other)), None);
        assert_eq!(
            ui.charge_refresh_in(3701, true, None, Some(&mouse)),
            Some(3599)
        );
        assert_eq!(ui.charge_refresh_in(7299, false, card, None), Some(1));
        assert_eq!(ui.charge_refresh_in(86_499, false, card, None), Some(1));
        assert_eq!(ui.charge_refresh_in(86_500, false, card, None), Some(DAY));
        ui.cfg.show_offline = false;
        assert_eq!(ui.charge_refresh_in(3700, true, None, None), None);
        assert_eq!(ui.charge_refresh_in(3700, false, card, None), Some(1));
        ui.cfg.enabled_devices[0] = false;
        assert_eq!(ui.charge_refresh_in(3700, true, card, None), None);
    }

    #[test]
    fn sleeping_mouse_preserves_a_real_zero_but_never_invents_power_or_presence() {
        let mut book = DeviceBook::default();
        let mut samples = [Sample::default(); 3];
        samples[0] = Sample::status(Connection::Wireless);
        samples[0].battery = Some(Battery {
            percent: 0,
            charging: true,
        });
        book.observe(samples, 100);
        let history = book.history();
        book = DeviceBook::from_history(history, 101);
        assert_eq!(charge_at(book.0[0], 101).percent, None);
        samples[0] = Sample::status(Connection::NoLink);
        for time in [102, 3699, 3700, 3701] {
            book.observe(samples, time);
            let charge = charge_at(book.0[0], time);
            assert_eq!(charge.percent, Some(0));
            assert_eq!(charge.bright(), time <= 3700);
            assert!(!charge.charging);
            assert_eq!(book.history(), history);
            assert!(book.0[0].sample.battery.is_none());
        }
        assert_eq!(charge_at(book.0[0], 99).percent, None);
        samples[0] = Sample::status(Connection::Wireless);
        samples[0].battery = Some(Battery {
            percent: 73,
            charging: false,
        });
        book.observe(samples, 3900);
        let awake = charge_at(book.0[0], 3900);
        assert_eq!(awake.caption(), "73%");
        assert_eq!(awake.status(false), crate::tr!(charge_connected));
        assert_eq!(awake.refresh_in(true), None);
    }

    #[test]
    fn sleeping_secondary_device_uses_its_own_time_even_without_a_primary() {
        let mut ui = Ui::demo(112);
        let mut state = ui.devices.0[0];
        state.sample = Sample::status(Connection::NoLink);
        ui.devices.0 = Default::default();
        ui.devices.1.push(crate::devices::ExtraDevice {
            key: 56,
            kind: DeviceKind::Controller,
            state,
        });
        assert_eq!(
            ui.charge_refresh_in(3700, false, Some(Page::Battery), None),
            Some(1)
        );
        let empty = charge_at(
            DeviceState {
                last: None,
                ..state
            },
            3701,
        );
        assert_eq!(empty.caption(), "—");
        assert_eq!(empty.status(false), crate::tr!(charge_no_reading));
        assert_eq!(empty.refresh_in(true), None);
    }

    #[test]
    fn charge_labels_fit_every_style_and_do_not_overlap_the_rail() {
        for style in STYLES {
            for size in SIZES {
                for space in SPACES {
                    for weight in [Weight::Fine, Weight::Regular, Weight::Bold] {
                        let look = Look {
                            style,
                            size,
                            space,
                            weight,
                            ..Look::default()
                        };
                        let w = unit(look);
                        let tile = Gauge::device(look).tile(R(10, 20, w, 40));
                        let inside = |R(x, y, width, height)| {
                            width > 0
                                && height > 0
                                && x >= 10
                                && y >= 20
                                && x + width <= w + 10
                                && y + height <= 60
                        };
                        assert!(inside(tile.icon) && inside(tile.rim), "{look:?}");
                        assert_eq!(tile.value.is_some(), look.label() != Label::Off);
                        if let Some(rail) = tile.rail {
                            assert!(inside(rail), "{look:?} {rail:?}");
                        }
                        if let Some((r, _)) = tile.value {
                            assert!(inside(r));
                            if let Some(rail) = tile.rail {
                                assert!(r.1 + r.3 <= rail.1, "{look:?} {rail:?} {r:?}");
                            }
                            if look.label() == Label::Right {
                                let gap = r.0 - tile.rim.0 - tile.rim.2;
                                assert_eq!(gap, if style == BatteryStyle::Ring { 3 } else { 1 });
                            } else {
                                assert!(tile.icon.1 + tile.icon.3 <= r.1);
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn even_estimated_full_charge_fits_in_tight_slots() {
        for dpi in [96, 120, 144, 168, 192] {
            let surface = Surface::new(80, 40, dpi).unwrap();
            for size in SIZES {
                for style in [
                    BatteryStyle::Number,
                    BatteryStyle::Bar,
                    BatteryStyle::Ring,
                    BatteryStyle::Stack,
                ] {
                    let look = Look {
                        style,
                        size,
                        space: Space::Tight,
                        ..Look::default()
                    };
                    let tile = Gauge::device(look).tile(R(0, 0, unit(look), 40));
                    let (r, pt) = tile.value.unwrap();
                    for text in ["0%", "88%", "100%", "~100%", "≈100%"] {
                        for weight in [500, 600, 730] {
                            let font = caption_size(&surface, text, r.2, pt, weight);
                            assert!(
                                font >= 10 && surface.text_width(text, font, weight) < r.2,
                                "{look:?} {text} {font} {weight} at {dpi} dpi in {r:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn number_ink_stays_next_to_the_device_across_scales_and_spacing() {
        let mut ui = Ui::demo(0);
        ui.cfg.bluetooth = false;
        ui.cfg.enabled_devices = [true, false, false];
        ui.cfg.style = BatteryStyle::Number;
        ui.reduced = true;
        let page = Some(Page::Strip(Widget::Battery));
        for dpi in [96, 120, 144, 192] {
            for size in SIZES {
                ui.cfg.adjust(Scope::Common, Change::Size(size));
                for space in SPACES {
                    ui.cfg.adjust(Scope::Common, Change::Space(space));
                    let look = ui.cfg.look(Scope::Common);
                    let (w, h) = ui.size(page);
                    let mut surface = Surface::new(w, h, dpi).unwrap();
                    let split = Gauge::device(look)
                        .tile(R(0, 0, w, h))
                        .value
                        .unwrap()
                        .0
                        .scaled(dpi)
                        .left as usize;
                    for (percent, mv) in [(7, None), (83, None), (100, None), (100, Some(4000))] {
                        let sample = &mut ui.devices.0[0].sample;
                        sample.connection = Connection::Wireless;
                        sample.battery = Some(Battery {
                            percent,
                            charging: false,
                        });
                        sample.mv = mv;
                        ui.draw(&mut surface, page, 0, None);
                        let (stride, _) = surface.size();
                        let painted = |&x: &usize| {
                            surface
                                .pixels()
                                .chunks_exact(stride)
                                .any(|row| row[x] >> 24 > 48)
                        };
                        let edge = (0..split).rev().find(painted).expect("visible device");
                        let first = (split..stride).find(painted).expect("visible percentage");
                        assert!(
                            first - edge - 1 <= crate::canvas::px(6, dpi) as usize,
                            "{look:?}, {dpi} dpi, {percent}% {mv:?}, gap {}",
                            first - edge - 1
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn level_colors_follow_the_remaining_charge_instead_of_the_notification_threshold() {
        let mut ui = Ui::demo(0);
        ui.reduced = true;
        ui.cfg.level_colors = true;
        ui.cfg.accent = Accent::Rose;
        ui.cfg.enabled_devices = [true, false, false];
        ui.cfg.bluetooth = false;
        ui.cfg.style = BatteryStyle::Bar;
        let page = Some(Page::Strip(Widget::Battery));
        for light in [false, true] {
            ui.light_bar = light;
            let (w, h) = ui.size(page);
            let mut s = Surface::new(w, h, 144).unwrap();
            for charging in [true, false] {
                for percent in [11, 19, 20, 25, 30, 39, 40, 69, 70, 100] {
                    ui.devices.0[0].sample.battery = Some(Battery { percent, charging });
                    ui.cfg.low_level = 10;
                    ui.draw(&mut s, page, 0, None);
                    let before = s.pixels().to_vec();
                    ui.cfg.low_level = 30;
                    ui.draw(&mut s, page, 0, None);
                    assert!(before == s.pixels(), "at {percent}%, charging={charging}");
                }
            }
        }
    }

    #[test]
    fn every_live_preset_uses_the_selected_accent() {
        let mut ui = Ui::demo(0);
        ui.reduced = true;
        ui.cfg.enabled_devices = [true, false, false];
        ui.cfg.bluetooth = false;
        ui.devices.0[0].sample.battery = Some(Battery {
            percent: 68,
            charging: false,
        });
        let page = Some(Page::Strip(Widget::Battery));
        for light in [false, true] {
            ui.light_bar = light;
            for style in STYLES {
                ui.cfg.style = style;
                let (w, h) = ui.size(page);
                let mut surface = Surface::new(w, h, 96).unwrap();
                ui.cfg.accent = Accent::Blue;
                ui.draw(&mut surface, page, 0, None);
                let blue = surface.pixels().to_vec();
                ui.cfg.accent = Accent::Rose;
                ui.draw(&mut surface, page, 0, None);
                assert_ne!(blue.as_slice(), surface.pixels(), "{style:?} {light}");
            }
        }
    }

    #[test]
    fn usb_charging_and_extra_controllers_render_and_paginate_cleanly() {
        let mut ui = Ui::demo(0);
        ui.cfg.bluetooth = false;
        // Primary keyboard is on USB with no battery reading -> hidden from taskbar
        assert_eq!(ui.devices_visible().count(), 2);
        // Plug mouse into USB charging with live % -> stays visible on taskbar & shows "Заряжается"
        ui.devices.0[0].sample = Sample {
            connection: Connection::Usb,
            product: None,
            model: crate::devices::ModelName::from_product("ATK A9 ULTRA MAX 2.0"),
            battery: Some(Battery {
                percent: 81,
                charging: true,
            }),
            mv: None,
        };
        assert_eq!(ui.devices_visible().count(), 2);
        assert_eq!(charge_at(ui.devices.0[0], 60).status(false), "Заряжается");
        // Full on USB cable -> still visible on taskbar with 100%, menu says "Подключено по кабелю"
        ui.devices.0[0].sample.battery = Some(Battery {
            percent: 100,
            charging: false,
        });
        assert_eq!(ui.devices_visible().count(), 2);
        assert_eq!(
            charge_at(ui.devices.0[0], 60).status(false),
            "Подключено по кабелю"
        );

        // Add an extra controller -> 4 total detected devices -> 2 pages & Game icon
        ui.devices.1.push(crate::devices::ExtraDevice {
            key: 0x1234,
            kind: DeviceKind::Controller,
            state: DeviceState {
                sample: Sample {
                    connection: Connection::Wireless,
                    product: None,
                    model: crate::devices::ModelName::from_product("DualSense"),
                    battery: Some(Battery {
                        percent: 75,
                        charging: false,
                    }),
                    mv: None,
                },
                last: None,
            },
        });
        assert_eq!(
            DeviceFamily::Controller.mark(&ui.cfg),
            Mark::Device(DeviceFamily::Controller, DeviceGlyph::Classic)
        );
        assert_eq!(ui.devices_visible().count(), 3);
        assert_eq!(ui.device_pages(), 2);
        ui.section = Section::Devices;
        let (w, h) = ui.size(Some(Page::Settings));
        let mut s = Surface::new(w, h, 96).unwrap();
        let hits = ui.draw(&mut s, Some(Page::Settings), 0, None);
        assert!(hits.contains(Action::NextDevices));
        assert!(hits.contains(Action::EditDevice(Peripheral::Mouse)));
        ui.device_page = 1;
        let hits2 = ui.draw(&mut s, Some(Page::Settings), 0, None);
        assert!(hits2.contains(Action::EditExtraDevice(0x1234)));
        assert!(hits2.contains(Action::ExtraDevice(0x1234)));
    }
}
