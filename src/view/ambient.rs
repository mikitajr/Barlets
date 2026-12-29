use super::*;

impl Ui {
    pub(super) fn decorate(&self, s: &mut Surface, part: Widget, t: Theme, now: i64) {
        if self.cfg.eco || self.reduced || self.moving.is_some() {
            return;
        }
        let bright = if self.light_bar { 0x142440 } else { 0xffffff };
        if part == Widget::Limits {
            // The number and its baseline are untouched, even during refresh.
            let mut left = 0;
            for i in self.visible_providers().take(MAX_BADGES) {
                let x = match self.cfg.density[1] {
                    Density::Full => 5,
                    Density::Compact => 2,
                    Density::Mini => 8,
                };
                if self.snapshot(i).is_some_and(|s| s.fresh(now)) && self.badge(i, now).is_some() {
                    s.sheen(
                        R(left + x, 12, 16, 16),
                        None,
                        t.accent,
                        0.27,
                        (i * 14) as u8,
                    );
                }
                left += self.badge_width(i);
            }
        }
        if part == Widget::Battery {
            let style = self.cfg.style;
            let density = self.cfg.density[2];
            let unit = equipment::unit(style, density);
            for (i, (device, d, _)) in self.devices_visible().enumerate() {
                let Some(b) = d.sample.battery else { continue };
                let left = unit * i as i32;
                let color = equipment::charge_color(
                    t,
                    d,
                    self.cfg.profiles.threshold(device, self.cfg.low_level),
                    self.light_bar,
                );
                let offset = (i * 17 + 8) as u8;
                if style == BatteryStyle::Number {
                    let right = match density {
                        Density::Mini => unit,
                        Density::Compact => 19,
                        Density::Full => 25,
                    };
                    let ink = if b.charging && density == Density::Mini {
                        color
                    } else {
                        t.ink
                    };
                    s.sheen(R(left, 6, right, 28), Some(ink), t.accent, 0.35, offset);
                } else if b.percent > 0 {
                    let region = match style {
                        BatteryStyle::Ring => R(left, 4, unit.min(32), 32),
                        _ => R(left, 29, unit, 4),
                    };
                    s.sheen(
                        region,
                        Some(color),
                        bright,
                        if self.light_bar { 0.42 } else { 0.70 },
                        offset,
                    );
                }
            }
        }
        s.shimmer(self.ambient_frame);
    }
}
