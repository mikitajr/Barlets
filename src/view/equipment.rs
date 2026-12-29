use super::*;
use crate::devices::DeviceState;

pub(super) const STYLES: [(BatteryStyle, &str); 5] = [
    (BatteryStyle::Under, "Линия"),
    (BatteryStyle::Cells, "Деления"),
    (BatteryStyle::Number, "Число"),
    (BatteryStyle::Bar, "Шкала"),
    (BatteryStyle::Ring, "Кольцо"),
];
pub(super) fn level(d: DeviceState) -> (String, Option<u8>, bool) {
    match d.display() {
        Display::Live(b) => {
            let prefix = if d.sample.mv.is_some() { "≈" } else { "" };
            (format!("{prefix}{}%", b.percent), Some(b.percent), true)
        }
        Display::LastKnown(v) => (format!("~{v}%"), Some(v), false),
        Display::Unknown if d.sample.connection == Connection::Usb => ("USB".into(), None, false),
        Display::Unknown => ("—".into(), None, false),
    }
}
fn state_label(d: DeviceState, now: i64) -> String {
    let s = d.sample;
    if let Some(b) = s.battery {
        let power = if b.charging {
            "Заряжается"
        } else if s.connection == Connection::Usb {
            "По кабелю"
        } else {
            "Подключено"
        };
        if let Some(mv) = s.mv {
            return format!("{power} · {mv} мВ · оценка");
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
        format!("{status} · было {age} назад")
    } else if s.connection == Connection::Usb {
        "По кабелю · заряд по Fn + Пробел".into()
    } else if s.connection == Connection::NoLink {
        "Приёмник подключён · нет связи".into()
    } else {
        status.into()
    }
}
pub(super) fn unit(style: BatteryStyle, density: Density) -> i32 {
    match style {
        BatteryStyle::Under | BatteryStyle::Cells => [42, 34, 28][density as usize],
        BatteryStyle::Ring => [80, 64, 32][density as usize],
        BatteryStyle::Bar | BatteryStyle::Number => [74, 62, 46][density as usize],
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
    pub(super) fn battery_width(&self) -> i32 {
        self.devices_visible().count() as i32 * unit(self.cfg.style, self.cfg.density[2])
    }
    pub(super) fn charge(&self, p: &mut Paint, x: i32) {
        let width = self.battery_width();
        if width == 0 {
            return;
        }
        p.bare(R(x, 0, width, 40), Action::Open(Page::Battery));
        let density = self.cfg.density[2];
        let w = unit(self.cfg.style, density);
        for (i, (device, d, _)) in self.devices_visible().enumerate() {
            let rect = R(x + w * i as i32, 0, w, 40);
            let ink = charge_color(
                p.t,
                d,
                self.cfg.profiles.threshold(device, self.cfg.low_level),
                self.light_bar,
            );
            p.device_tile(rect, device, d, self.cfg.style, density, ink);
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
            p.equipment_icon(
                R(18, y + 13, 24, 24),
                device,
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
                "Bluetooth · данные Windows".to_string()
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
                    self.cfg.style == BatteryStyle::Cells,
                );
            }
        }
        p.choices(
            R(14, 286, 328, 38),
            &STYLES.map(|(style, label)| (label, Action::Style(style))),
            Some(Action::Style(self.cfg.style)),
        );
        if self.cfg.bluetooth && self.cfg.battery {
            let n = self.extra().count();
            let text = if self.probing {
                "Получаем данные Bluetooth…".to_owned()
            } else if n == 0 {
                "Bluetooth · Windows не передала заряд".into()
            } else {
                format!("Bluetooth · устройств с зарядом {n}")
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
    fn equipment_icon(&mut self, r: R, device: Option<Peripheral>, ink: Color) {
        if let Some(device) = device {
            self.s.peripheral(r, device, ink);
            return;
        }
        let R(x, y, w, h) = r;
        let points = [
            (0.23, 0.25),
            (0.76, 0.74),
            (0.5, 0.95),
            (0.5, 0.05),
            (0.76, 0.26),
            (0.23, 0.75),
        ]
        .map(|(a, b)| (x as f32 + a * w as f32, y as f32 + b * h as f32));
        self.s.line(&points, (w as f32 * 0.095).max(1.35), ink);
    }
    fn device_tile(
        &mut self,
        r: R,
        device: Option<Peripheral>,
        d: DeviceState,
        style: BatteryStyle,
        density: Density,
        color: Color,
    ) {
        let R(x, y, w, _) = r;
        let t = self.t;
        let (label, pct, fresh) = level(d);
        let icon = if fresh || d.sample.connection == Connection::Usb {
            t.ink
        } else {
            t.dim
        };
        let small = density != Density::Full;
        let mini = density == Density::Mini;
        let charging = d.sample.battery.is_some_and(|b| b.charging);
        let value_color = if charging { color } else { icon };
        match style {
            BatteryStyle::Under | BatteryStyle::Cells => {
                let size = if mini {
                    16
                } else if small {
                    18
                } else {
                    20
                };
                let bar = if mini {
                    20
                } else if small {
                    24
                } else {
                    28
                };
                self.equipment_icon(
                    R(x + (w - size) / 2, y + 16 - size / 2, size, size),
                    device,
                    icon,
                );
                if let Some(v) = pct {
                    self.meter(
                        R(x + (w - bar) / 2, y + 29, bar, if small { 3 } else { 4 }),
                        v,
                        color,
                        style == BatteryStyle::Cells,
                    );
                } else if d.sample.connection == Connection::Usb {
                    self.s.center(R(x, y + 24, w, 14), "USB", 10, 600, t.muted);
                } else {
                    self.s.fill(R(x + w / 2 - 4, y + 29, 8, 2), 1, t.dim);
                }
                if charging {
                    self.s
                        .icon(R(x + w - 12, y + 4, 12, 13), '\u{e945}', 11, color);
                }
            }
            BatteryStyle::Ring => {
                let diameter = if mini {
                    28
                } else if small {
                    20
                } else {
                    24
                };
                let a = if mini {
                    (w - diameter) / 2
                } else if small {
                    1
                } else {
                    4
                };
                let rect = R(x + a, y + 20 - diameter / 2, diameter, diameter);
                self.equipment_icon(rect.inset(if small { 4 } else { 5 }), device, icon);
                if let Some(v) = pct {
                    self.s.ring(rect, 2, v as f32 / 100., t.raised, color);
                }
                if !mini {
                    self.s.center(
                        R(x + a + diameter, y, w - a - diameter, 40),
                        &label,
                        if small { 11 } else { 13 },
                        600,
                        value_color,
                    );
                }
            }
            BatteryStyle::Number | BatteryStyle::Bar => {
                let scale = style == BatteryStyle::Bar;
                let cy = y + if scale { 17 } else { 20 };
                let start = if mini {
                    0
                } else if small {
                    19
                } else {
                    25
                };
                if !mini {
                    let sz = if small { 16 } else { 19 };
                    self.equipment_icon(R(x + start - sz, cy - sz / 2, sz, sz), device, icon);
                }
                self.s.center(
                    R(x + start, cy - 11, w - start, 22),
                    &label,
                    if small { 11 } else { 13 },
                    600,
                    value_color,
                );
                if scale && let Some(v) = pct {
                    self.meter(R(x + 5, y + 29, w - 10, 3), v, color, false);
                }
            }
        }
    }
}
