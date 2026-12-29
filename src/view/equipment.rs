use super::*;
use crate::{
    canvas::Profile,
    charge::{Border, Icon, Label, Look, Scope, Space, Weight},
    devices::DeviceState,
};
pub(super) const STYLES: [(BatteryStyle, &str); 12] = [
    (BatteryStyle::Contour, "Контур"),
    (BatteryStyle::Frame, "Рамка"),
    (BatteryStyle::Arc, "Дуга"),
    (BatteryStyle::Fill, "Заливка"),
    (BatteryStyle::Under, "Линия"),
    (BatteryStyle::Cells, "Деления"),
    (BatteryStyle::Dots, "Точки"),
    (BatteryStyle::Side, "Сбоку"),
    (BatteryStyle::Number, "Число"),
    (BatteryStyle::Stack, "Снизу"),
    (BatteryStyle::Bar, "Шкала"),
    (BatteryStyle::Ring, "Кольцо"),
];
pub(super) fn style_title(style: BatteryStyle) -> &'static str {
    STYLES
        .iter()
        .find(|pair| pair.0 == style)
        .map_or("", |pair| pair.1)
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
        return "Подключено по кабелю".into();
    }
    if let Some(b) = s.battery {
        let power = if b.charging {
            "Заряжается"
        } else {
            "Подключено"
        };
        if let Some(mv) = s.mv {
            return format!("{power}  {mv} мВ (оценка)");
        }
        return power.to_string();
    }
    let status = match s.connection {
        Connection::Usb => "USB",
        Connection::Wireless => "По радио",
        Connection::Absent => "Не найдено",
        Connection::NoLink => "Нет связи",
        Connection::Unavailable => "Нет ответа",
    };
    if let Some(last) = d.last {
        let min = now.saturating_sub(last.seen).max(0) / 60;
        let age = match min {
            0 => "меньше минуты".into(),
            1..=59 => format!("{min} мин"),
            60..=1439 => format!("{} ч", min / 60),
            _ => format!("{} дн.", min / 1440),
        };
        format!("{status}, данные {age} назад")
    } else if s.connection == Connection::NoLink {
        "Нет связи с приёмником".into()
    } else {
        status.into()
    }
}
// The same logical geometry drives paint, hit testing and the optional sheen.
// The left-hand symbol and the percentage each have a reserved area. Moving
// a label never stretches the battery rail over its text.
pub(super) fn unit(look: Look) -> i32 {
    let i = look.size as usize;
    let (base, tight) = match look.label() {
        Label::Right
            if matches!(look.style, BatteryStyle::Number | BatteryStyle::Bar)
                && look.border() == Border::Off =>
        {
            ([74, 62, 46][i], [68, 58, 42][i])
        }
        Label::Right => ([84, 74, 68][i], [80, 70, 64][i]),
        Label::Below => ([54, 48, 44][i], [50, 44, 42][i]),
        _ if look.style == BatteryStyle::Ring && look.size == Density::Mini => (32, 30),
        _ if matches!(
            look.style,
            BatteryStyle::Under | BatteryStyle::Cells | BatteryStyle::Dots
        ) && look.border() == Border::Off =>
        {
            ([42, 34, 28][i], [32, 28, 24][i])
        }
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
        let plain_number = matches!(look.style, Number | Bar) && !edge;
        let hidden = plain_number && look.size == Density::Mini && right;
        let line = matches!(look.style, Under | Cells | Dots | Bar);
        let full_line = look.style == Bar && right;
        let region = if !right {
            w
        } else if hidden {
            0
        } else if plain_number {
            [23, 19, 0][i]
        } else {
            [36, 30, 26][i]
        };
        let cx = x + region / 2;
        let height = if below { 23 } else { 40 };
        let track_h = match look.weight {
            Weight::Fine => [3, 2, 2][i],
            Weight::Regular => [4, 3, 3][i],
            Weight::Bold => [5, 4, 4][i],
        };
        let track_h = if below { track_h.min(3) } else { track_h };
        let lower = if line { if below { 4 } else { 7 } } else { 0 };
        let cy = y + (height - lower) / 2 + if below { 1 } else { 0 };
        let limit = (height - lower - 2)
            .min(region - if side { 7 } else { 2 })
            .max(0);
        let diameter = if look.style == Ring {
            [26, 24, 26][i]
        } else {
            [32, 28, 24][i]
        };
        let diameter = diameter.min(limit);
        let mx = cx - if side { 3 } else { 0 };
        let rim = centered(mx, cy, diameter);
        let mut size = if edge || fill {
            (diameter
                - (diameter / 3).clamp(6, 12)
                - i32::from(edge && look.weight == Weight::Bold))
            .clamp(10, 21)
        } else if (right && plain_number) || below {
            [18, 16, 14][i]
        } else {
            [21, 18, 16][i]
        };
        size = size.min(limit);
        let rail = if line {
            let width = if full_line {
                w - 10
            } else {
                [28, 24, 20][i].min(region - 4)
            };
            let at = if below { y + 20 } else { y + 30 };
            Some(R(
                if full_line { x + 5 } else { cx - width / 2 },
                at,
                width,
                track_h,
            ))
        } else if side {
            let length = [24, 20, 18][i].min(height - 5);
            let thickness = track_h.min(4);
            Some(R(
                x + region - 2 - thickness,
                cy - length / 2,
                thickness,
                length,
            ))
        } else {
            None
        };
        let value = if below {
            Some((R(x, y + 23, w, 16), [12, 11, 10][i]))
        } else if right {
            let at = if full_line { y + 16 } else { y + 20 };
            Some((R(x + region, at - 11, w - region, 22), [13, 11, 11][i]))
        } else {
            None
        };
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
impl Ui {
    fn extra(&self) -> impl Iterator<Item = (Option<Peripheral>, DeviceState, &str)> {
        self.accessories
            .iter()
            .filter(|a| self.cfg.battery && self.cfg.bluetooth && a.percent <= 100)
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
    pub(super) fn battery_width(&self) -> i32 {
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
        let t = p.t;
        p.header("Устройства");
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
                if on { &value } else { "Выкл" },
                15,
                700,
                if on && fresh { t.ink } else { t.dim },
            );
            let status = if device.is_none() {
                "Bluetooth (данные Windows)".to_string()
            } else if on {
                state_label(d, p.now)
            } else {
                "Опрос отключён".into()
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
        p.quick_styles(R(14, 286, 328, 38), self.cfg.style);
        if self.cfg.bluetooth && self.cfg.battery {
            let n = self.extra().count();
            let text = if self.probing {
                "Получаем данные Bluetooth…".to_owned()
            } else if n == 0 {
                "Нет данных о заряде Bluetooth".into()
            } else {
                format!("Устройства Bluetooth с зарядом ({n})")
            };
            p.s.center(R(15, 334, 326, 29), &text, 12, 500, t.dim);
        }
    }
}
impl Paint<'_> {
    pub(super) fn quick_styles(&mut self, r: R, current: BatteryStyle) {
        use BatteryStyle::*;
        let fourth = if matches!(current, Under | Contour | Cells) {
            Number
        } else {
            current
        };
        let all = if r.2 <= 356 { 74 } else { 103 };
        let choices = [Under, Contour, Cells, fourth].map(|s| (style_title(s), Action::Style(s)));
        self.choices(
            R(r.0, r.1, r.2 - all - 7, r.3),
            &choices,
            Some(Action::Style(current)),
        );
        self.link(
            R(r.0 + r.2 - all, r.1, all, r.3),
            Action::Detail(Detail::Battery(Scope::Common)),
            "Все 12",
            Mark::Right,
        );
    }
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
        let mut pen = icon;
        if let Some(v) = pct {
            if fill {
                let box_area = if edge.is_some() {
                    tile.rim.inset(if tile.rim.2 < 22 { 3 } else { 4 })
                } else {
                    tile.rim
                };
                let at = box_area.1 as f32 + box_area.3 as f32 * (1. - f32::from(v) / 100.);
                self.s
                    .tank(box_area, box_area.2 / 3, track, Some((at, color)));
                let luma =
                    ((color >> 16) & 255) * 299 + ((color >> 8) & 255) * 587 + (color & 255) * 114;
                let inverse = if luma > 142_000 { 0x101013 } else { 0xffffff };
                lower = Some((at, inverse));
            } else if tile.rail.is_none() && tile.value.is_none() && edge.is_none() {
                // Both label and border hidden: the icon itself becomes a level gauge.
                pen = blend(t.bg, t.ink, 0.32);
                let at = tile.icon.1 as f32 + tile.icon.3 as f32 * (1. - f32::from(v) / 100.);
                lower = Some((at, color));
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
        let mut glyph = tile.icon;
        if fill && edge.is_some() && glyph.2 > 12 {
            glyph = glyph.inset(1);
        }
        self.s.styled_mark(glyph, sym, pen, factor, lower);
        if let Some((area, size)) = tile.value {
            let ink = if live
                && (charging || color == t.warning || (edge.is_none() && tile.rail.is_none()))
            {
                color
            } else {
                icon
            };
            let caption = level(d).0;
            let size = if caption.len() > 4 && self.s.text_width(&caption, size, weight) > area.2 {
                size - 1
            } else {
                size
            };
            self.s.center(area, &caption, size, weight, ink);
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
    #[test]
    fn charge_labels_fit_every_style_and_do_not_overlap_the_rail() {
        let mut combinations = 0;
        for (style, _) in STYLES {
            for size in [Density::Full, Density::Compact, Density::Mini] {
                for border in [Border::Off, Border::Circle, Border::Arc, Border::Frame] {
                    for label in [Label::Off, Label::Right, Label::Below] {
                        for space in [Space::Tight, Space::Normal, Space::Airy] {
                            for weight in [Weight::Fine, Weight::Regular, Weight::Bold] {
                                let look = Look {
                                    style,
                                    size,
                                    border,
                                    label,
                                    space,
                                    weight,
                                    ..Look::default()
                                };
                                let w = unit(look);
                                let tile = Tile::new(R(10, 20, w, 40), look);
                                let inside = |R(x, y, width, height)| {
                                    x >= 10 && y >= 20 && x + width <= w + 10 && y + height <= 60
                                };
                                assert!(inside(tile.icon) && inside(tile.rim), "{look:?}");
                                assert_eq!(tile.value.is_some(), label != Label::Off);
                                if let Some(rail) = tile.rail {
                                    assert!(inside(rail), "{look:?} {rail:?}");
                                }
                                if let Some((r, _)) = tile.value {
                                    assert!(inside(r));
                                    assert!(r.2 >= 38, "{look:?} {r:?}");
                                    if let Some(rail) = tile.rail {
                                        let clear = rail.0 + rail.2 <= r.0
                                            || rail.1 + rail.3 <= r.1
                                            || r.1 + r.3 <= rail.1;
                                        assert!(clear, "{look:?} {rail:?} {r:?}");
                                    }
                                }
                                combinations += 1;
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(combinations, 3888);
    }
}
