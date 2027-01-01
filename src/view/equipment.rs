use super::indicators::{Gauge, style_title};
#[cfg(test)]
use super::indicators::{STYLES, caption_size};
use super::*;
#[cfg(test)]
use crate::charge::{Label, Space};
use crate::{
    charge::{Border, Icon, Look, Scope},
    devices::{DeviceKind, DeviceSlot, DeviceState},
};

#[derive(Clone, Copy)]
pub(super) enum ItemKind {
    Primary(Peripheral),
    Extra(u64, DeviceKind),
    Bluetooth(u64),
}

impl ItemKind {
    pub(super) fn primary(self) -> Option<Peripheral> {
        match self {
            Self::Primary(p) => Some(p),
            _ => None,
        }
    }
    pub(super) fn kind(self) -> Option<DeviceKind> {
        match self {
            Self::Primary(p) => Some(DeviceKind::from_peripheral(p)),
            Self::Extra(_, k) => Some(k),
            Self::Bluetooth(_) => None,
        }
    }
    pub(super) fn glance(self) -> Glance {
        match self {
            Self::Primary(p) => Glance::Device(p),
            Self::Extra(k, _) => Glance::ExtraDevice(k),
            Self::Bluetooth(k) => Glance::Bluetooth(k),
        }
    }
    pub(super) fn scope(self) -> Scope {
        match self {
            Self::Primary(p) => Scope::Device(p),
            Self::Extra(_, k) => match k.primary() {
                Some(p) => Scope::Device(p),
                None => Scope::Common,
            },
            Self::Bluetooth(_) => Scope::Common,
        }
    }
}

pub(super) fn level(d: DeviceState) -> (String, Option<u8>, bool) {
    match d.display() {
        Display::Live(b) => {
            let prefix = if d.sample.mv.is_some() { "≈" } else { "" };
            (format!("{prefix}{}%", b.percent), Some(b.percent), true)
        }
        _ if d.sample.connection == Connection::Usb => ("USB".into(), None, false),
        Display::LastKnown(v) => (format!("~{v}%"), Some(v), false),
        Display::Unknown => ("—".into(), None, false),
    }
}
#[test]
fn usb_label_describes_the_connection_even_with_an_old_wireless_reading() {
    let mut device = DeviceState {
        sample: Sample::status(Connection::Usb),
        last: None,
    };
    assert_eq!(state_label(device, 60), "Подключено по кабелю");
    device.last = Some(crate::devices::LastReading {
        percent: 40,
        mv: None,
        seen: 10,
    });
    assert_eq!(state_label(device, 60), "Подключено по кабелю");
    assert_eq!(level(device), ("USB".into(), None, false));
    device.sample.battery = Some(Battery {
        percent: 81,
        charging: true,
    });
    assert_eq!(state_label(device, 60), "Заряжается");
    assert_eq!(level(device), ("81%".into(), Some(81), true));
    device.sample.battery = Some(Battery {
        percent: 100,
        charging: false,
    });
    assert_eq!(state_label(device, 60), "Подключено по кабелю");
    assert_eq!(level(device), ("100%".into(), Some(100), true));
}
pub(super) fn state_label(d: DeviceState, now: i64) -> String {
    let s = d.sample;
    if let Some(b) = s.battery {
        let power = if b.charging {
            crate::tr!(charge_charging)
        } else if s.connection == Connection::Usb {
            crate::tr!(charge_wired)
        } else {
            crate::tr!(charge_connected)
        };
        if let Some(mv) = s.mv {
            return crate::tr!(charge_estimated, power = power, mv = mv);
        }
        return power.to_string();
    }
    if s.connection == Connection::Usb {
        return crate::tr!(charge_wired).into();
    }
    let status = match s.connection {
        Connection::Usb => "USB",
        Connection::Wireless => crate::tr!(charge_wireless),
        Connection::Absent => crate::tr!(charge_absent),
        Connection::NoLink => crate::tr!(charge_no_link),
        Connection::Unavailable | Connection::Detected => crate::tr!(charge_unavailable),
    };
    if let Some(last) = d.last {
        let min = now.saturating_sub(last.seen).max(0) / 60;
        let age = match min {
            0 => crate::tr!(charge_recent).into(),
            1..=59 => crate::tr!(charge_minutes, count = min),
            60..=1439 => crate::tr!(charge_hours, count = min / 60),
            _ => crate::tr!(charge_days, count = min / 1440),
        };
        crate::tr!(charge_last, status = status, age = age)
    } else if s.connection == Connection::NoLink {
        crate::tr!(charge_no_receiver).into()
    } else {
        status.into()
    }
}
pub(super) fn unit(look: Look) -> i32 {
    Gauge::device(look).width()
}

pub(super) fn icon_mark(device: Option<Peripheral>, icon: Icon) -> Mark {
    kind_icon_mark(device.map(DeviceKind::from_peripheral), icon)
}

pub(super) fn kind_icon_mark(kind: Option<DeviceKind>, icon: Icon) -> Mark {
    let choices = match kind {
        Some(DeviceKind::Mouse) => [
            Mark::Mouse,
            Mark::MouseSplit,
            Mark::MouseGame,
            Mark::MouseTrack,
        ],
        Some(DeviceKind::Keyboard) => [
            Mark::Keyboard,
            Mark::KeysSmall,
            Mark::KeysLow,
            Mark::KeysPad,
        ],
        Some(DeviceKind::Headset) => [Mark::Headphones, Mark::Studio, Mark::Headset, Mark::Buds],
        Some(DeviceKind::Controller) => [Mark::Game, Mark::Game, Mark::Game, Mark::Game],
        None => [Mark::Bluetooth, Mark::Game, Mark::Buds, Mark::AudioBox],
    };
    choices[icon as usize]
}

pub(super) fn charge_color(t: Theme, d: DeviceState, low: u8, light: bool) -> Color {
    if let (Some(palette), Some(b)) = (t.levels, d.sample.battery) {
        return palette.ink(b.percent);
    }
    match d.sample.battery {
        Some(b) if b.charging => {
            if light {
                0x008661
            } else {
                0x58ecc4
            }
        }
        Some(b) if b.percent <= low => t.warning,
        Some(_) => t.accent,
        None => t.dim,
    }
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
                ItemKind::Bluetooth(a.key),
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
            ItemKind::Bluetooth(_) => true,
        }
    }
    pub(super) fn item_threshold(&self, item: ItemKind) -> u8 {
        match item {
            ItemKind::Primary(dev) => self.cfg.profiles.threshold(Some(dev), self.cfg.low_level),
            ItemKind::Extra(key, _) => self.cfg.profiles.extra_threshold(key, self.cfg.low_level),
            ItemKind::Bluetooth(_) => self.cfg.low_level,
        }
    }
    pub(super) fn devices_visible(&self) -> impl Iterator<Item = (ItemKind, DeviceState, &str)> {
        self.equipment().filter(|&(item, d, _)| {
            self.cfg.battery
                && self.item_enabled(item)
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
    pub(super) fn charge(&self, p: &mut Paint, x: i32) {
        let width = self.battery_width();
        if width == 0 {
            return;
        }
        p.bare(R(x, 0, width, 40), Action::Open(Page::Battery));
        for (mut r, item, d, look) in self.battery_tiles() {
            r.0 += x;
            p.hits.3.push((r, item.glance()));
            let ink = charge_color(p.t, d, self.item_threshold(item), self.light_bar);
            p.device_tile_kind(r, item.kind(), d, look, ink);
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
        let turn = R(W - 76 - width - 64, 10, 60, 30);
        let title_width = if pages > 1 {
            turn.0 - 23
        } else {
            W - 100 - width
        };
        let title = crate::tr!(charge_devices);
        p.header("");
        let size = super::indicators::caption_size(p.s, title, title_width, 19, 700);
        p.s.left(R(18, 9, title_width, 32), title, size, 700, t.ink);
        if self.cfg.battery {
            self.refresh_button(
                p,
                R(W - 74 - width, 9, width, 32),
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
            let (value, pct, fresh) = level(d);
            let color = charge_color(t, d, self.item_threshold(item), self.cfg.light);
            let ink = if on && (fresh || d.sample.connection == Connection::Usb) {
                t.ink
            } else {
                t.muted
            };
            p.rule(18, y - 2, W - 36);
            p.s.mark(
                R(18, y + 13, 24, 24),
                kind_icon_mark(item.kind(), self.cfg.look(item.scope()).icon),
                if on && fresh { color } else { t.dim },
            );
            p.s.left(R(54, y + 8, 218, 23), name, 14, 650, ink);
            p.s.right(
                R(273, y + 8, 65, 23),
                if on { &value } else { crate::tr!(charge_off) },
                15,
                700,
                if on && fresh {
                    if t.levels.is_some() { color } else { t.ink }
                } else {
                    t.dim
                },
            );
            let status = if matches!(item, ItemKind::Bluetooth(_)) {
                crate::tr!(charge_windows).to_string()
            } else if on {
                state_label(d, p.now)
            } else {
                crate::tr!(charge_disabled).into()
            };
            p.s.left(R(54, y + 30, 284, 20), &status, 12, 500, t.dim);
            if let Some(v) = pct.filter(|_| on) {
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
        d: DeviceState,
        look: Look,
        color: Color,
    ) {
        self.device_tile_kind(r, device.map(DeviceKind::from_peripheral), d, look, color);
    }

    pub(super) fn device_tile_kind(
        &mut self,
        r: R,
        kind: Option<DeviceKind>,
        d: DeviceState,
        look: Look,
        color: Color,
    ) {
        let R(x, y, w, _) = r;
        let t = self.t;
        let (pct, live) = match d.display() {
            Display::Live(b) => (Some(b.percent.min(100)), true),
            Display::LastKnown(v) => (Some(v.min(100)), false),
            Display::Unknown => (None, false),
        };
        let icon = if live { t.ink } else { t.dim };
        let charging = d.sample.battery.is_some_and(|b| b.charging);
        // The indicator preset adjusts this glyph relative to the app-wide weight.
        let factor = look.weight.icon_stroke() * self.s.icon_weight();
        let tile = Gauge::device(look).tile(r);
        let lower = self.indicator_track(r, &tile, look, pct, color);
        self.s.styled_mark(
            tile.icon,
            kind_icon_mark(kind, look.icon),
            icon,
            factor,
            lower,
        );
        if tile.value.is_some() {
            let ink = if live
                && (t.levels.is_some()
                    || charging
                    || color == t.warning
                    || (look.border() == Border::Off && tile.rail.is_none()))
            {
                color
            } else {
                icon
            };
            self.indicator_caption(&tile, look, &level(d).0, ink);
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
        assert_eq!(state_label(ui.devices.0[0], 60), "Заряжается");
        // Full on USB cable -> still visible on taskbar with 100%, menu says "Подключено по кабелю"
        ui.devices.0[0].sample.battery = Some(Battery {
            percent: 100,
            charging: false,
        });
        assert_eq!(ui.devices_visible().count(), 2);
        assert_eq!(state_label(ui.devices.0[0], 60), "Подключено по кабелю");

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
            kind_icon_mark(Some(DeviceKind::Controller), Icon::default()),
            Mark::Game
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
