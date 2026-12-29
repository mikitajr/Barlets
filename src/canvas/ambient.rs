//! Moving highlights are a small list of cached ink pixels. The foreground
//! colour moves, but neither an indicator's value nor its coverage ever changes.
use super::{Color, R, Surface, blend};

#[derive(Default)]
pub(super) struct Sheen {
    points: Vec<Point>,
    turn: u8,
}

struct Point {
    index: u32,
    base: u32,
    lit: u32,
    delay: u8,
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
                let delay = ((x - x0) * 30 / (x1 - x0) + (y - y0) * 4 / (y1 - y0)) as u8;
                layer.points.push(Point {
                    index: i as u32,
                    base,
                    lit,
                    delay: delay.wrapping_add(offset),
                });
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
            let k = GLOW[(turn.wrapping_sub(pt.delay) & 63) as usize] as u32;
            let a = pt.base;
            let b = pt.lit;
            // Keep the original alpha and bounded premultiplied components.
            let rb = (((a & 0xff00ff) * (256 - k) + (b & 0xff00ff) * k + 0x800080) >> 8) & 0xff00ff;
            let g = (((a & 0x00ff00) * (256 - k) + (b & 0x00ff00) * k + 0x8000) >> 8) & 0x00ff00;
            let next = (a & 0xff000000) | rb | g;
            let pixel = &mut pixels[pt.index as usize];
            dirty |= *pixel != next;
            *pixel = next;
        }
        self.sheen = layer;
        dirty
    }
}
