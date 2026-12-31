//! Shared geometry for device and quota indicators. All coordinates are DIPs.
//! Previews, strip layout and the optional highlight use the same glyph and track.
use super::*;
use crate::{
    canvas::Profile,
    charge::{Border, Label, Look, Space, Weight},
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
#[derive(Clone, Copy)]
pub(super) struct Gauge {
    pub look: Look,
    brand: bool,
    value_width: i32,
}
impl Gauge {
    pub fn device(look: Look) -> Self {
        Self {
            look,
            brand: false,
            value_width: [37, 33, 33][look.size as usize],
        }
    }

    pub fn limit(look: Look) -> Self {
        Self {
            look,
            brand: true,
            value_width: if look.size == Density::Mini { 31 } else { 36 },
        }
    }

    /// Counts and balances have no denominator. Keep a legible value when
    /// the selected preset normally represents percentages as a graphic.
    pub fn amount(mut look: Look, len: usize) -> Self {
        if look.style != BatteryStyle::Stack {
            look.style = BatteryStyle::Number;
        }
        let mut gauge = Self::limit(look);
        let advance = if look.size == Density::Mini { 7 } else { 8 };
        gauge.value_width = gauge.value_width.max(len.min(20) as i32 * advance + 4);
        gauge
    }

    fn inline_parts(self) -> (i32, i32, i32) {
        let look = self.look;
        let i = look.size as usize;
        let (diameter, gap) = if look.style == BatteryStyle::Ring {
            if self.brand {
                ([28, 26, 24][i], 4)
            } else {
                ([26, 24, 22][i], 3)
            }
        } else if self.brand {
            ([20, 16, 16][i], [4, 3, 3][i])
        } else {
            ([18, 16, 14][i], 1)
        };
        (diameter, gap, self.value_width)
    }

    pub fn width(self) -> i32 {
        let look = self.look;
        let i = look.size as usize;
        use BatteryStyle::*;
        let (base, tight) = match look.style {
            Number | Bar | Ring => {
                let (symbol, gap, value) = self.inline_parts();
                let width = symbol + gap + value;
                let gutter = if self.brand && i == 0 { 10 } else { 6 };
                (width + gutter, width + 2)
            }
            Stack => (
                [54, 48, 44][i].max(self.value_width + 6),
                [50, 44, 42][i].max(self.value_width + 2),
            ),
            Under | Cells | Dots => ([42, 34, 28][i], [32, 28, 24][i]),
            _ if self.brand && i == 2 => (32, 26),
            _ => ([42, 34, 28][i], [36, 30, 26][i]),
        };
        match look.space {
            Space::Tight => tight,
            Space::Normal => base,
            Space::Airy => base + 8,
        }
    }

    pub fn tile(self, r: R) -> Tile {
        let look = self.look;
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
            let (diameter, gap, width) = self.inline_parts();
            let pad = (w - diameter - gap - width) / 2;
            let cy = y + if line { 16 } else { 20 };
            let rim = centered(x + pad + diameter / 2, cy, diameter);
            let icon = if edge {
                rim.inset(4 + i32::from(!self.brand && look.weight == Weight::Bold))
            } else {
                rim
            };
            let start = rim.0 + diameter + gap;
            return Tile {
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
        let mut size = if self.brand {
            // Keep the 100%-scale brand on an actual atlas size. This avoids
            // upscaling a 16 px mark to 18 px on every repaint.
            [20, 16, 16][i]
        } else if edge || fill {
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
            let thickness = track_h;
            Some(R(x + w - 2 - thickness, cy - length / 2, thickness, length))
        } else {
            None
        };
        let value = below.then_some((R(x, y + 23, w, 16), [12, 11, 10][i]));
        Tile {
            icon: centered(mx, cy, size),
            rim,
            rail,
            value,
        }
    }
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

pub(super) fn caption_size(s: &Surface, text: &str, width: i32, mut size: i32, weight: i32) -> i32 {
    // Two digits and '%' fit every slot. Longer values can include ≈ or ~.
    // Measure those with the actual face and reserve a pixel for DPI rounding.
    if text.len() >= 4 {
        while size > 9 && s.text_width(text, size, weight) >= width {
            size -= 1;
        }
    }
    size
}

impl Paint<'_> {
    pub(super) fn meter(&mut self, r: R, pct: u8, ink: Color, cells: bool) {
        let R(x, y, w, h) = r;
        let n = if cells { 5 } else { 1 };
        let bg = self.t.track_ink(blend(self.t.bg, self.t.ink, 0.21), ink);
        let width = if pct == 0 {
            0
        } else {
            (i32::from(pct) * w / 100).max(2)
        };
        for j in 0..n {
            let start = (w + 1) * j / n;
            let end = (w + 1) * (j + 1) / n - 1;
            self.s.indicator_box(R(x + start, y, end - start, h), 2, bg);
            if width > start {
                self.s
                    .indicator_box(R(x + start, y, (width.min(end) - start).max(0), h), 2, ink)
            }
        }
    }

    pub(super) fn indicator_track(
        &mut self,
        r: R,
        tile: &Tile,
        look: Look,
        pct: Option<u8>,
        color: Color,
    ) -> Option<(f32, Color)> {
        let R(x, y, w, _) = r;
        let t = self.t;
        let track = t.track_ink(blend(t.bg, t.ink, 0.22), color);
        let stroke = match look.weight {
            Weight::Fine => 1.45,
            Weight::Regular => 2.1,
            Weight::Bold => 3.,
        };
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
                    .level_box(box_area, box_area.2 / 3, track, Some((at, color)));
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
                        self.s.level_box(rail, width, track, Some((at, color)));
                    }
                    BatteryStyle::Dots => {
                        let step = (width + 2) / 5;
                        // Preserve the bold diameter and a gap in Mini.
                        let step = step.max(height + 1).min((w - height) / 4);
                        let dot = height.min(step);
                        let cx = left + width / 2;
                        for j in 0..5 {
                            let amount = (i32::from(v) * 5 - j * 100).clamp(0, 100);
                            let shade = if amount == 0 {
                                track
                            } else {
                                blend(track, color, (amount as f32 / 100.).max(0.35))
                            };
                            self.s.indicator_box(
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
            self.s
                .indicator_box(R(x + w / 2 - 4, y + 32, 8, 2), 1, t.dim);
        }

        lower
    }

    pub(super) fn indicator_caption(&mut self, tile: &Tile, look: Look, text: &str, ink: Color) {
        if let Some((area, size)) = tile.value {
            let weight = match look.weight {
                Weight::Fine => 500,
                Weight::Regular => 600,
                Weight::Bold => 730,
            };
            let size = caption_size(self.s, text, area.2, size, weight);
            if look.label() == Label::Right {
                self.s.left(area, text, size, weight, ink);
            } else {
                self.s.center(area, text, size, weight, ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_brand_sizes_keep_a_clear_caption_and_fit_every_limit_preset() {
        for style in STYLES {
            for weight in [Weight::Fine, Weight::Regular, Weight::Bold] {
                for space in [Space::Tight, Space::Normal, Space::Airy] {
                    let mut full = 0;
                    for size in [Density::Full, Density::Mini] {
                        let look = Look {
                            style,
                            weight,
                            space,
                            size,
                            ..Look::default()
                        };
                        let gauge = Gauge::limit(look);
                        let w = gauge.width();
                        if size == Density::Full {
                            full = w;
                        } else {
                            assert!(w < full, "{look:?}");
                        }
                        let tile = gauge.tile(R(0, 0, w, 40));
                        let contained = |R(x, y, width, height)| {
                            x >= 0 && y >= 0 && x + width <= w && y + height <= 40
                        };
                        assert!(contained(tile.icon) && contained(tile.rim), "{look:?}");
                        assert!(matches!(tile.icon.2, 16 | 20), "{look:?} {:?}", tile.icon);
                        if let Some(rail) = tile.rail {
                            assert!(contained(rail));
                            assert!(
                                tile.icon.0 + tile.icon.2 < rail.0
                                    || tile.icon.1 + tile.icon.3 < rail.1,
                                "{look:?} {:?} {rail:?}",
                                tile.icon
                            );
                        }
                        if let Some((caption, _)) = tile.value {
                            assert!(contained(caption));
                            assert!(
                                tile.icon.0 + tile.icon.2 < caption.0
                                    || tile.icon.1 + tile.icon.3 < caption.1
                            );
                        }
                    }
                }
            }
        }
    }
}
