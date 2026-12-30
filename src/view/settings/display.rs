//! Taskbar appearance, language list and accessory selection.
use super::*;
use crate::{charge::Scope, devices::DeviceState, i18n::Language};

fn sample(percent: u8) -> DeviceState {
    let mut sample = Sample::status(Connection::Wireless);
    sample.battery = Some(Battery {
        percent,
        charging: false,
    });
    DeviceState { sample, last: None }
}
fn palette(accent: Accent, light: bool) -> Theme {
    Theme {
        accent: accent.rgb(light),
        ..theme(light)
    }
}

impl Ui {
    pub(super) fn layout_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        let choice = c.language;
        let r = b.end(92, (b.w - 100).min(246));
        p.s.left(
            R(b.x, r.1, b.w - r.2 - 6, r.3),
            crate::tr!(system_choose),
            b.text(),
            550,
            t.ink,
        );
        p.button(r, Action::LanguageMenu, t.surface, 18);
        flags::flag(p.s, R(r.0 + 13, r.1 + 10, 24, 16), choice);
        p.s.left(
            R(r.0 + 47, r.1, r.2 - 84, 36),
            choice.native_name(),
            13,
            600,
            t.ink,
        );
        p.s.mark(
            R(r.0 + r.2 - 28, r.1 + 10, 16, 16),
            if self.language_menu {
                Mark::Up
            } else {
                Mark::Down
            },
            t.muted,
        );
        p.rule(b.x, b.y + 152, b.w);
        let selected = if let Some(Action::Accent(color)) = p.hover {
            color
        } else {
            c.accent
        };
        let gap = ((b.w - 105) / 6).clamp(30, 42);
        let y = b.y + 195;
        p.s.left(
            R(b.x, y - 18, b.w - gap * 6 - 4, 36),
            if b.w < 389 {
                crate::tr!(cfg_color)
            } else {
                crate::tr!(cfg_indicator_colors)
            },
            b.text(),
            550,
            t.ink,
        );
        for (i, color) in Accent::ALL.into_iter().enumerate() {
            let r = R(b.x + b.w - gap * (6 - i as i32), y - 18, gap, 36);
            let x = r.0 + r.2 / 2;
            let ink = color.rgb(c.light);
            p.target(r, Action::Accent(color));
            if color == c.accent {
                p.s.fill(R(x - 15, y - 15, 30, 30), 15, ink);
                p.s.fill(R(x - 13, y - 13, 26, 26), 13, t.bg);
            }
            let a = if color == selected { 11 } else { 10 };
            p.s.fill(R(x - a, y - a, 2 * a, 2 * a), a, ink);
            if color == c.accent {
                p.s.mark(R(x - 7, y - 7, 14, 14), Mark::Check, t.contrast);
            }
        }
        // Use the effective window theme, including the live Windows preference.
        {
            let light = c.light;
            p.t = palette(selected, light);
            let area = R(b.x, b.y + 231, b.w, 80);
            p.t.bg = t.surface;
            p.s.fill(area, 18, p.t.bg);
            let y = area.1 + 20;
            let looks = Peripheral::ALL.map(|d| c.look(Scope::Device(d)));
            let width = looks.map(equipment::unit).iter().sum::<i32>();
            let count = if width + 170 <= b.w {
                2
            } else if width + 90 <= b.w {
                1
            } else {
                0
            };
            let mut x = b.x + (b.w - width - count * 68 - if count > 0 { 18 } else { 0 }) / 2;
            for (id, value) in [("codex", "86%"), ("claude", "48%")]
                .into_iter()
                .take(count as usize)
            {
                p.s.brand(R(x, y + 11, 18, 18), id, light);
                p.s.left(R(x + 23, y + 8, 43, 24), value, 13, 600, p.t.accent);
                x += 68;
            }
            if count > 0 {
                p.s.fill(R(x + 3, y + 10, 1, 20), 0, p.t.edge);
                x += 18;
            }
            for (i, d) in Peripheral::ALL.into_iter().enumerate() {
                let w = equipment::unit(looks[i]);
                p.device_tile(
                    R(x, y, w, 40),
                    Some(d),
                    sample([73, 92, 55][i]),
                    looks[i],
                    p.t.accent,
                );
                x += w;
            }
        }
        p.t = t;
        p.rule(b.x, b.y + 342, b.w);
        p.check(b, 368, crate::tr!(cfg_lock), Action::Lock, c.locked);
        if self.status.is_empty() {
            p.small(
                b,
                410,
                if c.locked {
                    crate::tr!(cfg_unlock)
                } else if p.s.text_width(crate::tr!(cfg_drag), 12, 500) > b.w - 4 {
                    crate::tr!(cfg_drag_short)
                } else {
                    crate::tr!(cfg_drag)
                },
            );
        }
    }
    pub(super) fn languages(&self, p: &mut Paint, b: Body, w: i32, h: i32) {
        let t = p.t;
        // A popup owns the hit map. No underlying toggle can fire through it.
        p.hits = Hits::default();
        p.s.finish();
        let short = h < 396;
        let rows = if short { 6 } else { 12 };
        let cols = 12 / rows;
        let step = ((h - 24) / rows).min(31);
        let width = if short {
            (w - 30).min(520)
        } else {
            (b.w - 100).clamp(237, 246)
        };
        let height = rows * step + 12;
        let x = (b.x + b.w - width).max(10).min(w - width - 10);
        let y = (b.y + 134).min(h - height - 6).max(6);
        let menu = R(x, y, width, height);
        p.s.fill(menu, 17, blend(t.bg, t.ink, 0.25));
        p.s.fill(menu.inset(1), 16, t.bg);
        for (i, option) in Language::ALL.into_iter().enumerate() {
            let item_w = (width - 12) / cols;
            let r = R(
                x + 6 + (i as i32 / rows) * item_w,
                y + 6 + (i as i32 % rows) * step,
                item_w,
                step,
            );
            let name = option.native_name();
            let action = Action::Language(option);
            let active = self.cfg.language == option;
            p.target(r, action);
            if active || p.hover == Some(action) {
                p.s.fill(
                    r,
                    12,
                    if p.hover == Some(action) {
                        t.raised
                    } else {
                        t.surface
                    },
                );
            }
            flags::flag(p.s, R(r.0 + 10, r.1 + (step - 16) / 2, 24, 16), option);
            p.s.left(
                R(r.0 + 43, r.1, r.2 - 71, r.3),
                name,
                13,
                if active { 650 } else { 500 },
                t.ink,
            );
            if active {
                p.s.mark(
                    R(r.0 + r.2 - 23, r.1 + (step - 15) / 2, 15, 15),
                    Mark::Check,
                    t.ink,
                );
            }
        }
    }
    pub(super) fn bluetooth_link(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let r = b.row(243);
        let target = R(r.0 - 6, r.1, b.w - 43, r.3);
        let t = p.t;
        let action = Action::Detail(Detail::Bluetooth);
        p.target(target, action);
        if p.hover == Some(action) {
            p.s.fill(target, 18, t.surface);
        }
        p.s.mark(R(b.x + 3, r.1 + 8, 20, 20), Mark::Bluetooth, t.ink);
        p.s.left(
            R(b.x + 33, r.1, b.w - 128, 36),
            crate::tr!(cfg_bluetooth),
            b.text(),
            500,
            t.ink,
        );
        p.s.mark(R(b.x + b.w - 77, r.1 + 10, 16, 16), Mark::Right, t.dim);
        p.switch(b.end(243, 42), Action::Bluetooth, c.bluetooth);
    }

    pub(super) fn bluetooth_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        p.check(
            b,
            80,
            crate::tr!(cfg_bluetooth),
            Action::Bluetooth,
            self.cfg.bluetooth,
        );
        p.rule(b.x, b.y + 128, b.w);
        if !self.cfg.bluetooth || !self.cfg.battery || self.accessories.is_empty() {
            let text = if !self.cfg.battery {
                crate::tr!(cfg_show_battery)
            } else if !self.cfg.bluetooth {
                crate::tr!(cfg_bt_off)
            } else if self.probing {
                crate::tr!(cfg_reading)
            } else {
                crate::tr!(cfg_empty)
            };
            p.s.mark(
                R(b.x + b.w / 2 - 16, b.y + 225, 32, 32),
                Mark::Bluetooth,
                t.dim,
            );
            p.s.center(b.row(264), text, 14, 550, t.muted);
            if self.cfg.bluetooth && self.cfg.battery && !self.probing {
                p.text_button(
                    R(b.x + b.w / 2 - 73, b.y + 310, 146, 36),
                    Action::ReadDevices,
                    crate::tr!(cfg_check),
                );
            }
            return;
        }
        for (i, d) in self
            .accessories
            .iter()
            .filter(|d| d.percent <= 100)
            .take(8)
            .enumerate()
        {
            let on = self.cfg.bluetooth_visible(d.key);
            let ink = if on { t.ink } else { t.dim };
            let y = 138 + 45 * i as i32;
            let r = b.row(y);
            p.s.mark(R(b.x + 4, r.1 + 9, 18, 18), Mark::Bluetooth, ink);
            p.s.left(R(b.x + 30, r.1, b.w - 145, 36), &d.name, b.text(), 550, ink);
            p.s.right(
                R(b.x + b.w - 110, r.1, 50, 36),
                &format!("{}%", d.percent),
                13,
                600,
                ink,
            );
            p.switch(b.end(y, 42), Action::BluetoothDevice(d.key), on);
        }
    }
    pub(super) fn gallery_link(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let area = R(b.x, b.y + 308, b.w, 79);
        let action = Action::Detail(Detail::Battery(Scope::Common));
        p.button(area, action, t.surface, 19);
        p.s.mark(
            R(area.0 + area.2 - 31, area.1 + 31, 17, 17),
            Mark::Right,
            t.muted,
        );
        let looks = Peripheral::ALL.map(|d| self.cfg.look(Scope::Device(d)));
        let total = looks.map(equipment::unit).iter().sum::<i32>();
        let count = if total + 193 <= b.w {
            3
        } else if equipment::unit(looks[0]) + equipment::unit(looks[1]) + 180 <= b.w {
            2
        } else {
            1
        };
        let mut x = b.x + b.w
            - 43
            - looks
                .iter()
                .take(count)
                .map(|look| equipment::unit(*look))
                .sum::<i32>();
        let caption_width = x - b.x - 18;
        p.s.left(
            R(b.x + 15, area.1 + 14, caption_width, 26),
            crate::tr!(cfg_indicators),
            16,
            650,
            t.ink,
        );
        p.s.left(
            R(b.x + 15, area.1 + 40, caption_width, 23),
            crate::tr!(cfg_gallery),
            13,
            500,
            t.muted,
        );
        p.t = palette(self.cfg.accent, self.cfg.light);
        p.t.bg = if p.hover == Some(action) {
            blend(t.surface, t.ink, 0.12)
        } else {
            t.surface
        };
        for (i, d) in Peripheral::ALL.into_iter().take(count).enumerate() {
            let w = equipment::unit(looks[i]);
            p.device_tile(
                R(x, area.1 + 20, w, 40),
                Some(d),
                sample([82, 55, 70][i]),
                looks[i],
                p.t.accent,
            );
            x += w;
        }
        p.t = t;
    }
}
