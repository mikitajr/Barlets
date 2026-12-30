//! One transient pair of opaque label strips. Slide the clip across pre-rendered
//! glyphs so the colour boundary is exact even in the middle of a letter.
use super::*;

pub(super) enum Layer {
    Segments(Strip),
    Switch {
        bounds: R,
        inks: [(Color, Color); 2],
        background: Vec<Color>,
    },
}
pub(super) struct Strip {
    x: usize,
    y: usize,
    w: usize,
    track: Vec<Color>,
    selected: Vec<Color>,
}
impl Surface {
    pub(crate) fn selector_fits(&self, bounds: R) -> bool {
        let r = bounds.scaled(self.dpi);
        r.left >= 0
            && r.top >= 0
            && r.right <= self.w as i32
            && r.bottom <= self.h as i32
            && r.right > r.left
            && r.bottom > r.top
            && (r.right - r.left) * (r.bottom - r.top) <= 256_000
    }

    pub(crate) fn selector_pixels(&mut self, bounds: R) -> Vec<Color> {
        self.finish();
        let r = bounds.scaled(self.dpi);
        let mut pixels = Vec::with_capacity(((r.right - r.left) * (r.bottom - r.top)) as usize);
        for y in r.top..r.bottom {
            let at = y as usize * self.w;
            pixels.extend_from_slice(&self.pixels()[at + r.left as usize..at + r.right as usize]);
        }
        pixels
    }

    pub(crate) fn cache_selector(&mut self, bounds: R, selected: Vec<Color>) {
        let r = bounds.scaled(self.dpi);
        self.pill = Some(Box::new(Layer::Segments(Strip {
            x: r.left as usize,
            y: r.top as usize,
            w: (r.right - r.left) as usize,
            track: self.selector_pixels(bounds),
            selected,
        })));
    }
    /// The switch uses the same transient timer as a segmented control. Cache
    /// only its 36 x 20 DIP background while moving, including hover color.
    pub(crate) fn toggle(
        &mut self,
        bounds: R,
        inks: [(Color, Color); 2],
        thumb: (f32, f32),
        animate: bool,
    ) {
        if animate {
            let background = self.selector_pixels(bounds);
            self.pill = Some(Box::new(Layer::Switch {
                bounds,
                inks,
                background,
            }));
        }
        self.paint_toggle(bounds, inks, thumb, None);
    }

    fn paint_toggle(
        &mut self,
        bounds: R,
        inks: [(Color, Color); 2],
        (left, right): (f32, f32),
        background: Option<&[Color]>,
    ) {
        let r = bounds.scaled(self.dpi);
        let width = (r.right - r.left) as usize;
        let progress = ((left + right) * 0.5 - bounds.0 as f32 - 10.) / 16.;
        let rail = blend(inks[0].0, inks[1].0, progress);
        let dot = blend(inks[0].1, inks[1].1, progress);
        let scale = self.dpi as f32 / 96.;
        let radius = (r.bottom - r.top) as f32 * 0.5;
        let small = 7. * scale;
        let stride = self.w;
        let height = self.h;
        let pixels = self.buf();
        for y in r.top.max(0)..r.bottom.min(height as i32) {
            let dy = (y - r.top) as f32 + 0.5 - radius;
            let dy2 = dy * dy;
            let at = y as usize * stride;
            for x in r.left.max(0)..r.right.min(stride as i32) {
                let col = x as f32 + 0.5;
                let coverage = |a: f32, b: f32, rad: f32| {
                    let dx = (a + rad - col).max(col - b + rad).max(0.);
                    (rad + 0.5 - (dx * dx + dy2).sqrt()).clamp(0., 1.)
                };
                let edge = coverage(r.left as f32, r.right as f32, radius);
                let knob = coverage(left * scale, right * scale, small);
                let pixel = &mut pixels[at + x as usize];
                let base = background.map_or(*pixel, |p| {
                    p[(y - r.top) as usize * width + (x - r.left) as usize]
                });
                *pixel = if edge <= 0. {
                    base
                } else {
                    0xff000000 | blend(base, blend(rail, dot, knob), edge)
                };
            }
        }
    }

    /// Only the two rounded ends require coverage calculations. Reuse whole
    /// spans of the cached labels in between. No fonts, paths or allocation per tick.
    pub fn step_selector(&mut self, thumb: (f32, f32)) -> bool {
        let Some(active) = self.pill.take() else {
            return false;
        };
        let layer = match &*active {
            Layer::Segments(layer) => layer,
            Layer::Switch {
                bounds,
                inks,
                background,
            } => {
                self.paint_toggle(*bounds, *inks, thumb, Some(background));
                self.pill = Some(active);
                return true;
            }
        };
        let scale = self.dpi as f32 / 96.;
        let stride = self.w;
        let dst = self.buf();
        let height = layer.track.len() / layer.w;
        let l =
            (thumb.0 * scale).clamp(layer.x as f32, (layer.x + layer.w) as f32) - layer.x as f32;
        let r =
            (thumb.1 * scale).clamp(layer.x as f32, (layer.x + layer.w) as f32) - layer.x as f32;
        let rad = (height as f32 / 2.).min((r - l) / 2.);
        for (y, (idle, on)) in layer
            .track
            .chunks_exact(layer.w)
            .zip(layer.selected.chunks_exact(layer.w))
            .enumerate()
        {
            let at = (layer.y + y) * stride + layer.x;
            let row = &mut dst[at..at + layer.w];
            row.copy_from_slice(idle);
            let one = (l + rad).ceil() as usize;
            let two = (r - rad).floor() as usize;
            if one < two {
                row[one..two].copy_from_slice(&on[one..two]);
            }
            let dy = (y as f32 + 0.5 - height as f32 / 2.).abs() - (height as f32 * 0.5 - rad);
            let dy2 = dy.max(0.).powi(2);
            let a = l.floor() as usize;
            let b = r.ceil() as usize;
            for x in (a..one).chain(two.max(one)..b) {
                let dx = (l + rad - (x as f32 + 0.5))
                    .max(x as f32 + 0.5 - (r - rad))
                    .max(0.);
                let coverage = rad + 0.5 - (dx * dx + dy2).sqrt();
                if coverage >= 1. {
                    row[x] = on[x]
                } else if coverage > 0. {
                    row[x] = 0xff000000 | blend(idle[x], on[x], coverage)
                }
            }
        }
        self.pill = Some(active);
        true
    }
}
