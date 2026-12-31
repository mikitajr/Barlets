//! Taskbar appearance, language list and accessory selection.
use super::*;
use crate::i18n::Language;

impl Ui {
    pub(super) fn layout_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        let choice = c.language;
        let r = b.end(87, (b.w - 100).min(246));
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
        p.rule(b.x, b.y + 141, b.w);
        let modes = b.end(158, r.2);
        let label = R(b.x, modes.1, b.w - modes.2 - 8, modes.3);
        let name = crate::tr!(cfg_indicator_colors);
        p.s.left(
            label,
            if p.s.text_width(name, b.text(), 550) <= label.2 {
                name
            } else {
                crate::tr!(cfg_color)
            },
            b.text(),
            550,
            t.ink,
        );
        p.choices(
            modes,
            &[
                (crate::tr!(cfg_single_color), Action::LevelColors(false)),
                (crate::tr!(cfg_by_level), Action::LevelColors(true)),
            ],
            Some(Action::LevelColors(c.level_colors)),
        );

        let selected = if let Some(scale) = t.levels {
            let start = b.x + 19;
            let span = b.w - 38;
            for (n, label) in levels::TICKS {
                let x = start + (span * i32::from(n) + 50) / 100;
                p.s.center(R(x - 21, b.y + 206, 42, 23), label, 13, 600, scale.ink(n));
            }
            p.s.color_ramp(R(start - 4, b.y + 233, span + 8, 8), scale.stops());
            c.accent
        } else {
            let selected = if let Some(Action::Accent(color)) = p.hover {
                color
            } else {
                c.accent
            };
            let y = b.y + 224;
            let colors = Accent::ALL;
            let n = colors.len() as i32;
            for (i, color) in colors.into_iter().enumerate() {
                let left = b.x + i as i32 * b.w / n;
                let right = b.x + (i as i32 + 1) * b.w / n;
                let x = (left + right) / 2;
                let ink = color.rgb(c.light);
                p.target(R(left, y - 20, right - left, 40), Action::Accent(color));
                if color == c.accent {
                    p.s.fill(R(x - 16, y - 16, 32, 32), 16, ink);
                    p.s.fill(R(x - 14, y - 14, 28, 28), 14, t.bg);
                }
                let a = if color == selected { 12 } else { 11 };
                p.s.fill(R(x - a, y - a, 2 * a, 2 * a), a, ink);
                if color == c.accent {
                    p.s.mark(R(x - 7, y - 7, 14, 14), Mark::Check, t.contrast);
                }
            }
            selected
        };
        self.indicator_links(p, b, selected);
    }
    // Both pages share widget order, names, icons and settings.
    pub(super) fn widget_rows(&self) -> [(Widget, &'static str, Mark, bool); 7] {
        let c = &self.cfg;
        [
            (
                Widget::Player,
                crate::tr!(screen_player),
                Mark::Music,
                c.media,
            ),
            (
                Widget::Limits,
                crate::tr!(screen_limits),
                Mark::Limits,
                c.ai,
            ),
            (
                Widget::Battery,
                crate::tr!(screen_battery),
                Mark::Power,
                c.battery,
            ),
            (Widget::Speed, crate::tr!(screen_speed), Mark::Dial, c.speed),
            (Widget::Mixer, crate::tr!(screen_mixer), Mark::Mix, c.mixer),
            (
                Widget::Microphone,
                crate::tr!(screen_microphone),
                Mark::Mic,
                c.microphone,
            ),
            (
                Widget::Downloads,
                crate::tr!(dl_title),
                Mark::Download,
                c.downloads,
            ),
        ]
    }
    pub(super) fn display_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        // Keep a single leading column for all rows, including long labels.
        let indent = if b.w >= 380 { 31 } else { 0 };
        let width = (b.w - 164 - indent).clamp(159, 225);
        for (i, (widget, label, mark, enabled)) in self.widget_rows().into_iter().enumerate() {
            let action = match widget {
                Widget::Player => Action::Media,
                Widget::Limits => Action::Ai,
                Widget::Battery => Action::Battery,
                Widget::Mixer => Action::Mixer,
                Widget::Microphone => Action::Microphone,
                Widget::Speed => Action::Speed,
                Widget::Downloads => Action::Downloads,
            };
            let y = 81 + i as i32 * 48;
            let row = b.row(y);
            let ink = if enabled { t.ink } else { t.muted };
            let text_area = if enabled { b.w - width - 60 } else { b.w - 60 };
            if indent > 0 {
                p.s.mark(R(row.0 + 1, row.1 + 8, 20, 20), mark, ink);
            }
            let font = indicators::caption_size(p.s, label, text_area - indent, 14, 550);
            p.s.left(
                R(row.0 + indent, row.1, text_area - indent, 36),
                label,
                font,
                550,
                ink,
            );
            if enabled {
                let choices = [
                    (crate::tr!(cfg_full), Action::Density(widget, Density::Full)),
                    (
                        crate::tr!(cfg_compact),
                        Action::Density(widget, Density::Compact),
                    ),
                    (crate::tr!(cfg_mini), Action::Density(widget, Density::Mini)),
                ];
                let two = [choices[0], choices[2]];
                let list: &[_] = if matches!(widget, Widget::Player | Widget::Battery) {
                    &choices
                } else {
                    &two
                };
                p.choices(
                    R(row.0 + b.w - width - 56, row.1 + 1, width, 34),
                    list,
                    Some(Action::Density(widget, c.widget_size(widget))),
                );
            }
            p.switch(b.end(y, 42), action, enabled);
        }
        p.rule(b.x, b.y + 423, b.w);
        p.check(b, 435, crate::tr!(cfg_lock), Action::Lock, c.locked);
        if self.status.is_empty() {
            p.small(
                b,
                476,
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
        let y = (b.y + 129).min(h - height - 6).max(6);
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
        if c.bluetooth {
            p.target(target, action);
            if p.hover == Some(action) {
                p.s.fill(target, 18, t.surface);
            }
            p.s.mark(R(b.x + b.w - 77, r.1 + 10, 16, 16), Mark::Right, t.dim);
        }
        p.s.mark(R(b.x + 3, r.1 + 8, 20, 20), Mark::Bluetooth, t.ink);
        if c.bluetooth && !self.accessories.is_empty() {
            let count = self.accessories.iter().filter(|a| a.percent <= 100).count();
            p.s.right(
                R(b.x + b.w - 128, r.1, 43, 36),
                &count.to_string(),
                13,
                600,
                t.muted,
            );
        }
        p.s.left(
            R(b.x + 33, r.1, b.w - 128, 36),
            crate::tr!(cfg_bluetooth),
            b.text(),
            500,
            t.ink,
        );
        p.switch(b.end(243, 42), Action::Bluetooth, c.bluetooth);
    }

    pub(super) fn display_link(&self, p: &mut Paint, b: Body, y: i32) {
        p.link(
            R(b.x + (b.w - 176) / 2, b.y + y, 176, 36),
            Action::GoTo(Section::Display),
            crate::tr!(cfg_display),
            Mark::Right,
        );
    }

    pub(super) fn bluetooth_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        if !self.cfg.battery {
            p.s.center(b.row(82), crate::tr!(cfg_show_battery), 14, 550, t.muted);
            self.display_link(p, b, 126);
            return;
        }
        p.check(
            b,
            80,
            crate::tr!(cfg_bluetooth),
            Action::Bluetooth,
            self.cfg.bluetooth,
        );
        p.rule(b.x, b.y + 128, b.w);
        if !self.cfg.bluetooth || self.accessories.is_empty() {
            let text = if !self.cfg.bluetooth {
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
            let font = indicators::caption_size(p.s, text, b.w, 14, 550);
            p.s.center(b.row(264), text, font, 550, t.muted);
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
                if on {
                    t.levels.map_or(ink, |scale| scale.ink(d.percent))
                } else {
                    ink
                },
            );
            p.switch(b.end(y, 42), Action::BluetoothDevice(d.key), on);
        }
    }
}
