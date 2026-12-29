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
            for (i, (r, device, d, look)) in self.battery_tiles().enumerate() {
                let Some(b) = d.sample.battery else { continue };
                if !look.shine {
                    continue;
                }
                let color = equipment::charge_color(
                    t,
                    d,
                    self.cfg.profiles.threshold(device, self.cfg.low_level),
                    self.light_bar,
                );
                let tile = equipment::Tile::new(r, look);
                let offset = (i * 17 + 8) as u8;
                let strength = if self.light_bar { 0.42 } else { 0.70 };
                use crate::charge::Border;
                if look.border() != Border::Off && b.percent > 0 {
                    s.sheen_around(
                        tile.rim,
                        color,
                        bright,
                        strength,
                        offset,
                        look.border() == Border::Frame,
                    );
                } else if let Some(rail) = tile.rail {
                    if b.percent > 0 {
                        s.sheen(rail, Some(color), bright, strength, offset);
                    }
                } else if look.style == BatteryStyle::Fill {
                    if b.percent > 0 {
                        s.sheen(tile.rim, Some(color), bright, strength, offset);
                    }
                } else if tile.value.is_none() {
                    if b.percent > 0 {
                        s.sheen(tile.icon, Some(color), bright, strength, offset);
                    }
                } else if tile.icon.2 != 0 {
                    s.sheen(tile.icon, Some(t.ink), t.accent, 0.35, offset);
                } else if let Some((area, _)) = tile.value {
                    s.sheen(area, Some(color), bright, 0.35, offset);
                }
            }
        }
        s.shimmer(self.ambient_frame);
    }
}
