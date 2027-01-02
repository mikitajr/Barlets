use super::*;
use crate::charge::{Border, Look};

impl indicators::Tile {
    /// Returns true for presets with a track, even when it is empty.
    /// This keeps a genuine zero still without lighting the glyph instead.
    pub(super) fn track_sheen(
        &self,
        s: &mut Surface,
        look: Look,
        color: Color,
        light: bool,
        offset: u8,
        nonempty: bool,
    ) -> bool {
        let bright = if light { 0x142440 } else { 0xffffff };
        let strength = if light { 0.42 } else { 0.70 };
        if look.border() != Border::Off {
            if nonempty {
                s.sheen_around(
                    self.rim,
                    color,
                    bright,
                    strength,
                    offset,
                    look.border() == Border::Frame,
                );
            }
        } else if let Some(rail) = self.rail {
            if nonempty {
                s.sheen(rail, Some(color), bright, strength, offset);
            }
        } else if look.style == BatteryStyle::Fill {
            if nonempty {
                s.sheen(self.rim, Some(color), bright, strength, offset);
            }
        } else {
            return false;
        }
        true
    }
}

impl Ui {
    pub(super) fn decorate(&self, s: &mut Surface, part: Widget, t: Theme, now: i64) {
        if self.reduced || self.moving.is_some() {
            return;
        }
        if part == Widget::Battery {
            for (i, (r, device, d, look)) in self.battery_tiles().enumerate() {
                // A sleeping receiver keeps its colors without keeping the
                // animation clock running on its own.
                let Some(b) = d.sample.battery else { continue };
                if !look.shine {
                    continue;
                }
                let color = equipment::charge_at(d, now).color(
                    t,
                    self.item_threshold(device),
                    self.light_bar,
                );
                let tile = indicators::Gauge::device(look).tile(r);
                let offset = (i * 17 + 8) as u8;
                if !tile.track_sheen(s, look, color, self.light_bar, offset, b.percent > 0) {
                    let shine = if t.levels.is_some() { color } else { t.accent };
                    s.sheen(tile.icon, Some(t.ink), shine, 0.35, offset);
                }
            }
        }
        s.shimmer(self.ambient_frame);
    }
}
