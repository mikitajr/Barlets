//! Moving highlights are a small list of cached ink pixels. The foreground
//! colour moves, but neither an indicator's value nor its coverage ever changes.
use super::{Color, R, Surface, blend};

#[derive(Default)]
pub(super) struct Sheen {
    points: Vec<Point>,
    turn: u8,
}

// A surface has at most 16 million pixels. Store the phase in the low
// byte of its position, leaving 24 bits for the index and no struct padding.
const _: () = assert!(super::MAX_SURFACE_PIXELS <= 1 << 24);
struct Point {
    position: u32,
    base: u32,
    lit: u32,
}

impl Point {
    fn new(index: usize, base: u32, lit: u32, delay: u8) -> Self {
        debug_assert!(index < super::MAX_SURFACE_PIXELS as usize);
        Self {
            position: (index as u32) << 8 | u32::from(delay),
            base,
            lit,
        }
    }

    fn index(&self) -> usize {
        (self.position >> 8) as usize
    }

    fn color(&self, turn: u8) -> u32 {
        let phase = turn.wrapping_sub(self.position as u8) & 63;
        let k = u64::from(GLOW[phase as usize]);
        // Separate B, R and G into 16-bit lanes. Their weights sum to
        // 256, so even 255 * 256 + 128 cannot carry into the next lane.
        const LANES: u64 = 0xff_00ff_00ff;
        let spread = |rgb: u32| {
            let v = u64::from(rgb);
            (v | (v << 24)) & LANES
        };
        let sum = spread(self.base) * (256 - k) + spread(self.lit) * k + 0x80_0080_0080;
        let rgb = (sum >> 8) & LANES;
        (self.base & 0xff00_0000) | (rgb | (rgb >> 24)) as u32
    }
}

const fn curve() -> [u8; 64] {
    let mut result = [0; 64];
    let mut i = 0;
    while i < 64 {
        // Smooth peak followed by a much wider, dimmer shoulder.
        let d = (i as i32 - 32).abs();
        let k = 32 - d;
        let x = if d >= 15 { 0 } else { 15 - d };
        result[i] = ((k * k * (96 - 2 * k) * 40) / 32768 + x * x * (45 - 2 * x) * 215 / 3375) as u8;
        i += 1;
    }
    result
}
const GLOW: [u8; 64] = curve();
fn distance(a: u32, b: u32) -> u32 {
    [0u32, 8, 16]
        .into_iter()
        .map(|k| ((a >> k) & 255).abs_diff((b >> k) & 255))
        .max()
        .unwrap_or_default()
}
impl Surface {
    pub fn has_sheen(&self) -> bool {
        !self.sheen.points.is_empty()
    }
    pub(super) fn reset_sheen(&mut self) {
        self.sheen.points.clear();
        self.sheen.turn = 255;
    }
    /// An ink mask limits the highlight to the coloured part of a battery.
    /// A brand mark has multiple colours, so exclude its flat backdrop instead.
    pub(crate) fn sheen(
        &mut self,
        r: R,
        ink: Option<Color>,
        tint: Color,
        intensity: f32,
        offset: u8,
    ) {
        self.predict_sheen(r, ink, tint, intensity, offset, None)
    }
    pub(crate) fn sheen_around(
        &mut self,
        r: R,
        ink: Color,
        tint: Color,
        intensity: f32,
        offset: u8,
        rounded: bool,
    ) {
        self.predict_sheen(r, Some(ink), tint, intensity, offset, Some(rounded))
    }
    fn predict_sheen(
        &mut self,
        r: R,
        ink: Option<Color>,
        tint: Color,
        intensity: f32,
        offset: u8,
        orbit: Option<bool>,
    ) {
        let area = r.scaled(self.dpi);
        let x0 = area.left.clamp(0, self.w as i32) as usize;
        let x1 = area.right.clamp(0, self.w as i32) as usize;
        let y0 = area.top.clamp(0, self.h as i32) as usize;
        let y1 = area.bottom.clamp(0, self.h as i32) as usize;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let mut layer = std::mem::take(&mut self.sheen);
        let src = self.pixels();
        let backdrop = src[y0 * self.w + x0];
        for y in y0..y1 {
            for x in x0..x1 {
                let i = y * self.w + x;
                let base = src[i];
                let a = base >> 24;
                if a < 24 {
                    continue;
                }
                let premul = |color| blend(0, color, a as f32 / 255.);
                let keep = match ink {
                    Some(color) => distance(base, premul(color)) <= 42,
                    None => a.abs_diff(backdrop >> 24) > 24 || distance(base, backdrop) > 30,
                };
                if !keep {
                    continue;
                }
                let delay = if let Some(square) = orbit {
                    // Evaluate the angle once while building the mask. Skip the
                    // centre glyph, including when both the icon and rim are white.
                    let dx = x as f32 + 0.5 - (area.left + area.right) as f32 / 2.;
                    let dy = y as f32 + 0.5 - (area.top + area.bottom) as f32 / 2.;
                    let radius = (area.right - area.left) as f32 / 2.;
                    let edge = if square { radius * 0.44 } else { 0. };
                    let d = (dx.abs() - edge).max(0.).hypot((dy.abs() - edge).max(0.));
                    if d < radius - edge - 3.45 * self.dpi as f32 / 96. {
                        continue;
                    }
                    ((dx.atan2(-dy) / std::f32::consts::TAU + 1.) * 64.) as u8
                } else {
                    ((x - x0) * 30 / (x1 - x0) + (y - y0) * 4 / (y1 - y0)) as u8
                };
                let target = premul(tint);
                // White-on-white (or black-on-black) has no headroom for a glint.
                // Keep the crest at the selected colour, cool the resting state gently.
                // Derive both from the original ink, so there is no drift between frames.
                let (base, lit) = if distance(base, target) * 255 <= 48 * a {
                    let grey = if (base >> 8) & 255 > a / 2 {
                        0x667287
                    } else {
                        0x98a1b0
                    };
                    let rest = blend(base, premul(grey), intensity.min(0.32));
                    ((base & 0xff000000) | rest, base)
                } else {
                    (base, blend(base, target, intensity))
                };
                if (base & 0xffffff) == (lit & 0xffffff) {
                    continue;
                }
                layer
                    .points
                    .push(Point::new(i, base, lit, delay.wrapping_add(offset)));
            }
        }
        self.sheen = layer;
    }
    /// No text layout, path drawing, timer work or allocation in the frame update.
    pub fn shimmer(&mut self, frame: u32) -> bool {
        let turn = (frame & 63) as u8;
        if self.sheen.turn == turn || !self.has_sheen() {
            return false;
        }
        let mut layer = std::mem::take(&mut self.sheen);
        layer.turn = turn;
        let pixels = self.buf();
        let mut dirty = false;
        for pt in &layer.points {
            let next = pt.color(turn);
            let pixel = &mut pixels[pt.index()];
            dirty |= *pixel != next;
            *pixel = next;
        }
        self.sheen = layer;
        dirty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_points_match_the_scalar_blend_for_every_phase() {
        assert_eq!(std::mem::size_of::<Point>(), 12);
        let mut seed = 0x2744_8a61u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed
        };
        for index in [
            0,
            1,
            255,
            256,
            65_536,
            super::super::MAX_SURFACE_PIXELS as usize - 1,
        ] {
            for delay in 0..=u8::MAX {
                let (base, lit) = match delay {
                    0 => (0, 0xffff_ffff),
                    1 => (0xffff_ffff, 0),
                    2 => (0xffff_00ff, 0x0000_ff00),
                    3 => (0xffff_ffff, 0xffff_ffff),
                    _ => (next(), next()),
                };
                let point = Point::new(index, base, lit, delay);
                assert_eq!(point.index(), index);
                for turn in 0..64u8 {
                    let k = u32::from(GLOW[(turn.wrapping_sub(delay) & 63) as usize]);
                    let mut expected = base & 0xff00_0000;
                    for shift in [0, 8, 16] {
                        let a = (base >> shift) & 255;
                        let b = (lit >> shift) & 255;
                        expected |= ((a * (256 - k) + b * k + 128) >> 8) << shift;
                    }
                    assert_eq!(point.color(turn), expected);
                }
            }
        }
    }

    #[test]
    fn rejects_surfaces_that_exceed_the_pixel_budget_after_scaling() {
        assert!(Surface::new(8192, 8192, 768).is_none());
        assert!(Surface::new(4001, 4000, 96).is_none());
    }
}
