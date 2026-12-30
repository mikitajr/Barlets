use super::*;
use crate::{
    canvas::Profile,
    charge::{Border, Icon, Label, Look, Scope, Space, Weight},
    devices::DeviceState,
};
pub(super) const STYLES: [BatteryStyle; 12] = [
    BatteryStyle::Contour,
    BatteryStyle::Frame,
    BatteryStyle::Arc,
    BatteryStyle::Fill,
    BatteryStyle::Under,
    BatteryStyle::Cells,
    BatteryStyle::Dots,
    BatteryStyle::Side,
    BatteryStyle::Number,
    BatteryStyle::Stack,
    BatteryStyle::Bar,
    BatteryStyle::Ring,
];
pub(super) fn style_title(style: BatteryStyle) -> &'static str {
    match style {
        BatteryStyle::Contour => crate::tr!(charge_contour),
        BatteryStyle::Frame => crate::tr!(charge_frame),
        BatteryStyle::Arc => crate::tr!(charge_arc),
        BatteryStyle::Fill => crate::tr!(charge_fill),
        BatteryStyle::Under => crate::tr!(charge_under),
        BatteryStyle::Cells => crate::tr!(charge_cells),
        BatteryStyle::Dots => crate::tr!(charge_dots),
        BatteryStyle::Side => crate::tr!(charge_side),
        BatteryStyle::Number => crate::tr!(charge_number),
        BatteryStyle::Stack => crate::tr!(charge_stack),
        BatteryStyle::Bar => crate::tr!(charge_bar),
        BatteryStyle::Ring => crate::tr!(charge_ring),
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
    assert_eq!(state_label(device, 60), "Подключено по кабелю");
    assert_eq!(level(device), ("81%".into(), Some(81), true));
}
fn state_label(d: DeviceState, now: i64) -> String {
    let s = d.sample;
    if s.connection == Connection::Usb {
        return crate::tr!(charge_wired).into();
    }
    if let Some(b) = s.battery {
        let power = if b.charging {
            crate::tr!(charge_charging)
        } else {
            crate::tr!(charge_connected)
        };
        if let Some(mv) = s.mv {
            return crate::tr!(charge_estimated, power = power, mv = mv);
        }
        return power.to_string();
    }
    let status = match s.connection {
        Connection::Usb => "USB",
        Connection::Wireless => crate::tr!(charge_wireless),
        Connection::Absent => crate::tr!(charge_absent),
        Connection::NoLink => crate::tr!(charge_no_link),
        Connection::Unavailable => crate::tr!(charge_unavailable),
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
// The same geometry drives paint, hit testing and the optional sheen. Keep
// the symbol, gap and text slot fixed when adjusting space between devices.
fn inline_parts(look: Look) -> (i32, i32, i32) {
    let i = look.size as usize;
    let (diameter, gap) = if look.style == BatteryStyle::Ring {
        ([26, 24, 22][i], 3)
    } else {
        ([18, 16, 14][i], 1)
    };
    // Reserve room for «≈100%» even with the bold face and tight spacing.
    (diameter, gap, [37, 33, 33][i])
}
pub(super) fn unit(look: Look) -> i32 {
    let i = look.size as usize;
    use BatteryStyle::*;
    let (base, tight) = match look.style {
        Number | Bar | Ring => {
            let (symbol, gap, value) = inline_parts(look);
            let width = symbol + gap + value;
            (width + 6, width + 2)
        }
        Stack => ([54, 48, 44][i], [50, 44, 42][i]),
        Under | Cells | Dots => ([42, 34, 28][i], [32, 28, 24][i]),
        _ => ([42, 34, 28][i], [36, 30, 26][i]),
    };
    match look.space {
        Space::Tight => tight,
        Space::Normal => base,
        Space::Airy => base + 8,
    }
}

pub(super) fn icon_mark(device: Option<Peripheral>, icon: Icon) -> Mark {
    let choices = match device {
        Some(Peripheral::Mouse) => [
            Mark::Mouse,
            Mark::MouseSplit,
            Mark::MouseGame,
            Mark::MouseTrack,
        ],
        Some(Peripheral::Keyboard) => [
            Mark::Keyboard,
            Mark::KeysSmall,
            Mark::KeysLow,
            Mark::KeysPad,
        ],
        Some(Peripheral::Headset) => [Mark::Headphones, Mark::Studio, Mark::Headset, Mark::Buds],
        None => [Mark::Bluetooth, Mark::Game, Mark::Buds, Mark::AudioBox],
    };
    choices[icon as usize]
}

fn centered(cx: i32, cy: i32, s: i32) -> R {
    R(cx - s / 2, cy - s / 2, s, s)
}
pub(super) struct Tile {
    pub icon: R,
    pub rim: R,
    pub rail: Option<R>,
    pub value: Option<(R, i32)>,
}
impl Tile {
    pub fn new(r: R, look: Look) -> Self {
        use BatteryStyle::*;
        let R(x, y, w, _) = r;
        let i = look.size as usize;
        let side = look.style == Side;
        let fill = look.style == Fill;
        let edge = look.border() != Border::Off;
        let below = look.label() == Label::Below;
        let right = look.label() == Label::Right;
        let line = matches!(look.style, Under | Cells | Dots | Bar);
        let track_h = match look.weight {
            Weight::Fine => [3, 2, 2][i],
            Weight::Regular => [4, 3, 3][i],
            Weight::Bold => [5, 4, 4][i],
        };
        if right {
            let (diameter, gap, width) = inline_parts(look);
            let pad = (w - diameter - gap - width) / 2;
            let cy = y + if line { 16 } else { 20 };
            let rim = centered(x + pad + diameter / 2, cy, diameter);
            let icon = if edge {
                rim.inset(4 + i32::from(look.weight == Weight::Bold))
            } else {
                rim
            };
            let start = rim.0 + diameter + gap;
            return Self {
                icon,
                rim,
                rail: line.then_some(R(x + pad, y + 30, w - 2 * pad, track_h)),
                value: Some((R(start, cy - 11, width, 22), [13, 12, 11][i])),
            };
        }
        let cx = x + w / 2;
        let cy = y + if below {
            12
        } else if line {
            16
        } else {
            20
        };
        let limit = w - if side { 7 } else { 2 };
        let diameter = [32, 28, 24][i].min(limit).min(if below { 20 } else { 38 });
        let mx = cx - if side { 3 } else { 0 };
        let rim = centered(mx, cy, diameter);
        let mut size = if edge || fill {
            (diameter
                - (diameter / 3).clamp(6, 12)
                - i32::from(edge && look.weight == Weight::Bold))
            .clamp(10, 21)
        } else if below {
            [18, 16, 14][i]
        } else {
            [21, 18, 16][i]
        };
        size = size.min(limit);
        let rail = if line {
            let width = [28, 24, 20][i].min(w - 4);
            Some(R(cx - width / 2, y + 30, width, track_h))
        } else if side {
            let length = [24, 20, 18][i];
            let thickness = track_h.min(4);
            Some(R(x + w - 2 - thickness, cy - length / 2, thickness, length))
        } else {
            None
        };
        let value = below.then_some((R(x, y + 23, w, 16), [12, 11, 10][i]));
        Self {
            icon: centered(mx, cy, size),
            rim,
            rail,
            value,
        }
    }
}
pub(super) fn charge_color(t: Theme, d: DeviceState, low: u8, light: bool) -> Color {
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
fn caption_size(s: &Surface, text: &str, width: i32, mut size: i32, weight: i32) -> i32 {
    // Two digits and '%' fit every slot. Longer values can include ≈ or ~.
    // Measure those with the actual face and reserve a pixel for DPI rounding.
    if text.len() >= 4 {
        while size > 9 && s.text_width(text, size, weight) >= width {
            size -= 1;
        }
    }
    size
}
impl Ui {
    fn extra(&self) -> impl Iterator<Item = (Option<Peripheral>, DeviceState, &str)> {
        self.accessories
            .iter()
            .filter(|a| {
                self.cfg.battery
                    && self.cfg.bluetooth
                    && a.percent <= 100
                    && self.cfg.bluetooth_visible(a.key)
            })
            .take(8)
            .map(|a| {
                let mut sample = Sample::status(Connection::Wireless);
                sample.battery = Some(Battery {
                    percent: a.percent,
                    charging: false,
                });
                (None, DeviceState { sample, last: None }, a.name.as_str())
            })
    }
    fn equipment(&self) -> impl Iterator<Item = (Option<Peripheral>, DeviceState, &str)> {
        self.cfg
            .profiles
            .order()
            .into_iter()
            .map(|d| {
                (
                    Some(d),
                    self.devices.0[d as usize],
                    self.cfg.profiles.label(d),
                )
            })
            .chain(self.extra())
    }
    pub(super) fn devices_visible(
        &self,
    ) -> impl Iterator<Item = (Option<Peripheral>, DeviceState, &str)> {
        self.equipment().filter(|&(device, d, _)| {
            self.cfg.battery
                && device.is_none_or(|dev| self.cfg.enabled_devices[dev as usize])
                && d.sample.connection != Connection::Usb
                && (d.sample.battery.is_some() || (self.cfg.show_offline && d.present()))
        })
    }
    pub fn device_pages(&self) -> usize {
        (3 + self.extra().count()).div_ceil(3)
    }
    pub(super) fn battery_tiles(
        &self,
    ) -> impl Iterator<Item = (R, Option<Peripheral>, DeviceState, Look)> {
        self.devices_visible().scan(0, |left, (device, d, _)| {
            let look = self.cfg.look(Scope::from_device(device));
            let w = unit(look);
            let area = R(*left, 0, w, 40);
            *left += w;
            Some((area, device, d, look))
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
        for (mut r, device, d, look) in self.battery_tiles() {
            r.0 += x;
            let ink = charge_color(
                p.t,
                d,
                self.cfg.profiles.threshold(device, self.cfg.low_level),
                self.light_bar,
            );
            p.device_tile(r, device, d, look, ink);
        }
    }
    pub(super) fn device_card(&self, p: &mut Paint) {
        let mut t = p.t;
        t.accent = self.cfg.accent.rgb(self.cfg.light);
        p.header(crate::tr!(charge_devices));
        if self.probing {
            p.s.mark(R(W - 97, 16, 18, 18), Mark::Clock, t.dim)
        } else if self.cfg.battery {
            p.head_icon(
                R(W - 104, 9, 32, 32),
                Action::ReadDevices,
                Mark::Refresh,
                18,
            )
        }
        let pages = self.device_pages();
        let page = self.device_page % pages;
        if pages > 1 {
            let turn = R(159, 12, 70, 30);
            p.button(turn, Action::NextDevices, t.raised, 7);
            p.s.center(
                turn,
                &format!("{} / {}  ›", page + 1, pages),
                13,
                500,
                t.ink,
            );
        }
        for (i, (device, d, name)) in self.equipment().skip(page * 3).take(3).enumerate() {
            let y = 53 + i as i32 * 74;
            let on =
                device.is_none_or(|dev| self.cfg.enabled_devices[dev as usize]) && self.cfg.battery;
            let (value, pct, fresh) = level(d);
            let color = charge_color(
                t,
                d,
                self.cfg.profiles.threshold(device, self.cfg.low_level),
                self.cfg.light,
            );
            let ink = if on && (fresh || d.sample.connection == Connection::Usb) {
                t.ink
            } else {
                t.muted
            };
            p.rule(18, y - 2, W - 36);
            p.s.mark(
                R(18, y + 13, 24, 24),
                icon_mark(device, self.cfg.look(Scope::from_device(device)).icon),
                if on && fresh { color } else { t.dim },
            );
            p.s.left(R(54, y + 8, 218, 23), name, 14, 650, ink);
            p.s.right(
                R(273, y + 8, 65, 23),
                if on { &value } else { crate::tr!(charge_off) },
                15,
                700,
                if on && fresh { t.ink } else { t.dim },
            );
            let status = if device.is_none() {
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
                    self.cfg.look(Scope::from_device(device)).style == BatteryStyle::Cells,
                );
            }
        }
        let gallery = R(14, 286, W - 28, 38);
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
        if self.cfg.bluetooth && self.cfg.battery {
            let n = self.extra().count();
            let text = if self.probing {
                crate::tr!(charge_reading).to_owned()
            } else if n == 0 {
                crate::tr!(charge_no_data).into()
            } else {
                crate::tr!(charge_items, count = n)
            };
            p.s.center(R(15, 334, 326, 29), &text, 12, 500, t.dim);
        }
    }
}
impl Paint<'_> {
    pub(super) fn meter(&mut self, r: R, pct: u8, ink: Color, cells: bool) {
        let R(x, y, w, h) = r;
        let n = if cells { 5 } else { 1 };
        let bg = blend(self.t.bg, self.t.ink, 0.21);
        let width = if pct == 0 {
            0
        } else {
            (i32::from(pct) * w / 100).max(2)
        };
        for j in 0..n {
            let start = (w + 1) * j / n;
            let end = (w + 1) * (j + 1) / n - 1;
            self.s.fill(R(x + start, y, end - start, h), 2, bg);
            if width > start {
                self.s
                    .fill(R(x + start, y, (width.min(end) - start).max(0), h), 2, ink)
            }
        }
    }
    pub(super) fn device_tile(
        &mut self,
        r: R,
        device: Option<Peripheral>,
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
        let track = blend(t.bg, t.ink, 0.22);
        let charging = d.sample.battery.is_some_and(|b| b.charging);
        let (stroke, factor, weight) = match look.weight {
            Weight::Fine => (1.45, 0.86, 500),
            Weight::Regular => (2.1, 1., 600),
            Weight::Bold => (3., 1.24, 730),
        };
        let sym = icon_mark(device, look.icon);
        let tile = Tile::new(r, look);
        let edge = match look.border() {
            Border::Circle => Some(Profile::Circle),
            Border::Arc => Some(Profile::Open),
            Border::Frame => Some(Profile::Rounded),
            _ => None,
        };
        let fill = look.style == BatteryStyle::Fill;
        let mut lower = None;
        if let Some(v) = pct {
            if fill {
                let box_area = tile.rim;
                let at = box_area.1 as f32 + box_area.3 as f32 * (1. - f32::from(v) / 100.);
                self.s
                    .tank(box_area, box_area.2 / 3, track, Some((at, color)));
                let luma =
                    ((color >> 16) & 255) * 299 + ((color >> 8) & 255) * 587 + (color & 255) * 114;
                let inverse = if luma > 142_000 { 0x101013 } else { 0xffffff };
                lower = Some((at, inverse));
            }
            if let Some(profile) = edge {
                self.s.perimeter(tile.rim, stroke, profile, v, track, color);
            }
            if let Some(rail) = tile.rail {
                let R(left, top, width, height) = rail;
                match look.style {
                    BatteryStyle::Side => {
                        let at = top as f32 + height as f32 * (1. - f32::from(v) / 100.);
                        self.s.tank(rail, width, track, Some((at, color)));
                    }
                    BatteryStyle::Dots => {
                        let step = (width + 2) / 5;
                        let dot = height.min(step - 1);
                        let cx = left + width / 2;
                        for j in 0..5 {
                            let amount = (i32::from(v) * 5 - j * 100).clamp(0, 100);
                            let shade = if amount == 0 {
                                track
                            } else {
                                blend(track, color, (amount as f32 / 100.).max(0.35))
                            };
                            self.s.fill(
                                R(cx + step * (j - 2) - dot / 2, top, dot, dot),
                                dot,
                                shade,
                            );
                        }
                    }
                    _ => self.meter(rail, v, color, look.style == BatteryStyle::Cells),
                }
            }
        } else if tile.value.is_none() {
            // An unknown reading is never drawn as an empty battery.
            self.s.fill(R(x + w / 2 - 4, y + 32, 8, 2), 1, t.dim);
        }
        self.s.styled_mark(tile.icon, sym, icon, factor, lower);
        if let Some((area, size)) = tile.value {
            let ink = if live
                && (charging || color == t.warning || (edge.is_none() && tile.rail.is_none()))
            {
                color
            } else {
                icon
            };
            let caption = level(d).0;
            let size = caption_size(self.s, &caption, area.2, size, weight);
            if look.label() == Label::Right {
                self.s.left(area, &caption, size, weight, ink);
            } else {
                self.s.center(area, &caption, size, weight, ink);
            }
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
                1.55,
                color,
            );
        }
    }
}
#[cfg(test)]
mod customization_tests {
    use super::*;
    use crate::{charge::Change, model::Accent};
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
                        let tile = Tile::new(R(10, 20, w, 40), look);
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
                    let tile = Tile::new(R(0, 0, unit(look), 40), look);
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
                    let split = Tile::new(R(0, 0, w, h), look)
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
}
