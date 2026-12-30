//! Decorative player backgrounds. Derive colors from the cover, never sample audio.
use super::{Color, R, Surface, blend, over};
use crate::model::Effect;

pub struct EffectSpec {
    pub art: R,
    pub style: Effect,
    pub accent: Color,
    pub light: bool,
}
fn rgb(hue: f32, low: f32, high: f32) -> Color {
    let channel = |offset: f32| {
        let k = (hue * 6. + offset).rem_euclid(6.);
        let c = (k.min(4. - k)).clamp(0., 1.);
        (high - (high - low) * c).round() as u32
    };
    (channel(5.) << 16) | (channel(3.) << 8) | channel(1.)
}
fn hue(r: f32, g: f32, b: f32) -> (f32, f32) {
    let high = r.max(g).max(b);
    let span = high - r.min(g).min(b);
    if span < 1. {
        return (0., 0.);
    }
    let h = if high == r {
        (g - b) / span
    } else if high == g {
        2. + (b - r) / span
    } else {
        4. + (r - g) / span
    };
    ((h / 6.).rem_euclid(1.), span)
}
fn palette(cover: Option<&[u8]>, accent: u32, light: bool) -> [Color; 3] {
    // Weighted hue bins retain vibrant details without letting dark or white margins win.
    // Called on a full draw only. The tiny sampled histogram never leaves this process.
    let mut bins = [0f32; 24];
    if let Some(bgra) = cover {
        for px in bgra.chunks_exact(4).step_by(13) {
            if px[3] < 100 {
                continue;
            }
            let (h, s) = hue(px[2] as f32, px[1] as f32, px[0] as f32);
            if s >= 18. {
                bins[((h * 24.).round() as usize) % 24] += s * s;
            }
        }
    }
    let top = (0..24)
        .max_by(|&a, &b| bins[a].total_cmp(&bins[b]))
        .unwrap_or(0);
    // A neutral cover on a white-accent panel must not be interpreted as red.
    let spread = hue(
        (accent >> 16) as f32,
        ((accent >> 8) & 255) as f32,
        (accent & 255) as f32,
    )
    .1;
    if bins[top] <= 11000. && spread < 18. {
        return if light {
            [0x395270, 0x405775, 0x687a90]
        } else {
            [0xbdd5fa, 0xe1e7f2, 0xf1edff]
        };
    }
    let h = if bins[top] > 11000. {
        top as f32 / 24.
    } else {
        hue(
            (accent >> 16) as f32,
            ((accent >> 8) & 255) as f32,
            (accent & 255) as f32,
        )
        .0
    };
    if light {
        [
            rgb(h - 0.09, 12., 162.),
            rgb(h, 4., 180.),
            rgb(h + 0.056, 13., 185.),
        ]
    } else {
        [
            rgb(h - 0.056, 72., 255.),
            rgb(h, 95., 255.),
            rgb(h + 0.066, 126., 255.),
        ]
    }
}

/// Preserve the original premultiplied glyphs and controls for compositing.
/// Only the narrow patch to the right of the cover is cached, once per redraw.
pub(super) struct Layer {
    left: usize,
    foreground: Vec<u32>,
    columns: Vec<Column>,
    style: Effect,
    bands: Vec<u8>,
}

struct Column {
    phase: f32,
    tint: Color,
    gain: [u16; 2],
    cap: f32,
    visible: std::ops::Range<usize>,
}

fn smooth(t: f32) -> f32 {
    let v = t.clamp(0., 1.);
    v * v * (3. - 2. * v)
}

/// Cache the small set of possible vertical profiles. At 1/8 DIP per
/// step the crest moves a quarter of a pixel even at 200% scaling.
const STEPS: usize = 8;
fn bands(style: Effect, h: usize, scale: f32) -> Vec<u8> {
    let mut samples = Vec::with_capacity(32 * STEPS * h);
    for step in 0..32 * STEPS {
        let top = step as f32 / STEPS as f32;
        for row in 0..h {
            let y = (row as f32 + 0.5) * scale;
            let v = match style {
                Effect::Light => smooth((y - top) / 1.4 + 0.5) * smooth((38. - y) / (38. - top)),
                Effect::Rhythm => smooth(0.5 + (y.min(40. - y) - top) / 1.7),
                Effect::Sweep => smooth(0.5 + (y - top) / 1.6) * smooth(1. - (y - top) / 8.),
            };
            samples.push((255. * v + 0.5) as u8);
        }
    }
    samples
}

/// Vertical profiles for two waves, or a single meter bar, in DIPs.
/// Integer harmonics in time make the 120-frame loop continuous.
fn profile(style: Effect, x: f32, t: f32) -> (f32, f32) {
    match style {
        Effect::Light => {
            let near = 18. + 6. * (x - t).sin() + 3. * (2.3 * x - 2. * t + 1.4).sin();
            let far = 15. + 6.5 * (1.3 * x + t + 0.6).sin() + 2.5 * (2.8 * x + 2. * t).sin();
            (near, far)
        }
        Effect::Rhythm => {
            let beat = 0.54 * (x - 3. * t).sin()
                + 0.29 * (2.3 * x + 4. * t).sin()
                + 0.17 * (8.7 * x - 5. * t).sin();
            let half = 2. + 14. * beat.abs();
            (20. - half, 20. - half)
        }
        Effect::Sweep => {
            let a = 19. + 7. * (0.82 * x - t).sin() + 2. * (2.1 * x - 2. * t).sin();
            let b = 21. + 6. * (1.23 * x + t + 0.6).sin() + 2. * (2.6 * x + 2. * t).sin();
            (a, 40. - b)
        }
    }
}

/// Draw *behind* a pixel. Opaque areas are invariant, and the original
/// antialias coverage determines how much background is visible at an edge.
fn behind(base: u32, tint: Color, opacity: u32) -> u32 {
    let a = (opacity * (255 - (base >> 24)) + 127) / 255;
    let rb = (((tint & 0xff00ff) * a + 0x800080) >> 8) & 0xff00ff;
    let g = (((tint & 0x00ff00) * a + 0x008000) >> 8) & 0x00ff00;
    base + (a << 24) + rb + g
}

fn color_at(p: [Color; 3], t: f32) -> Color {
    if t < 0.5 {
        blend(p[0], p[1], t * 2.)
    } else {
        blend(p[1], p[2], (t - 0.5) * 2.)
    }
}
impl Surface {
    /// Soft diffuse light underneath the artwork. Drawing the cover afterwards masks
    /// the middle. It never follows the perimeter or changes brightness on a timer.
    pub fn glow(&mut self, art: R, cover: &[u8], accent: Color, light: bool) {
        let R(x, y, w, h) = art;
        let ink = palette(Some(cover), accent, light)[1];
        let bounds = art.inset(-7).scaled(self.dpi);
        let (width, height) = (self.w, self.h);
        let scale = 96. / self.dpi as f32;
        let dst = self.buf();
        for row in bounds.top.max(0)..bounds.bottom.min(height as i32) {
            let v = ((row as f32 + 0.5) * scale - y as f32 - h as f32 * 0.57) / (h as f32 * 0.70);
            for col in bounds.left.max(0)..bounds.right.min(width as i32) {
                let u =
                    ((col as f32 + 0.5) * scale - x as f32 - w as f32 * 0.54) / (w as f32 * 0.70);
                let dist = u * u + v * v;
                if dist < 1. {
                    let i = row as usize * width + col as usize;
                    let edge = (row
                        .min(height as i32 - 1 - row)
                        .min(col)
                        .min(width as i32 - 1 - col) as f32
                        + 0.5)
                        * scale;
                    let fade = (edge / 3.5).clamp(0., 1.);
                    dst[i] = over(
                        dst[i],
                        ink,
                        ((1. - dist) * fade * if light { 82. } else { 100. }) as u32,
                    );
                }
            }
        }
    }
    pub fn prepare_effect(&mut self, spec: EffectSpec, cover: Option<&[u8]>) {
        let left = spec.art.scaled(self.dpi).right.clamp(0, self.w as i32) as usize;
        let width = self.w - left;
        if width == 0 || self.h == 0 {
            self.effect = None;
            return;
        }
        let colors = palette(cover, spec.accent, spec.light);
        let scale = 96. / self.dpi as f32;
        let span = width as f32 * scale;
        let fade = (span * 0.35).min(26.);
        let cycles = (span / 108.).clamp(1.05, 4.);
        let level = if spec.light { 39. } else { 51. };
        let mix = match spec.style {
            Effect::Light => 0.58,
            Effect::Rhythm => 1.,
            Effect::Sweep => 0.54,
        };
        let mut columns = Vec::with_capacity(width);
        let mut foreground = Vec::with_capacity(width * self.h);
        for col in 0..width {
            let x = (col as f32 + 0.5) * scale;
            // Keep bars on the same grid at fractional DPI. Cache their
            // horizontal edge coverage along with the feathered strip ends.
            let (at, coverage, cap) = if spec.style == Effect::Rhythm {
                let center = ((x / 4.5).floor() + 0.5) * 4.5;
                let d = (x - center).abs();
                let radius = 1.34;
                (
                    center,
                    (0.5 + (radius - d) / scale).clamp(0., 1.),
                    radius - (radius * radius - d * d).max(0.).sqrt(),
                )
            } else {
                (x, 1., 0.)
            };
            let gain = smooth(x / fade) * smooth((span - x) / fade) * coverage * level;
            columns.push(Column {
                phase: std::f32::consts::TAU * cycles * at / span,
                tint: color_at(colors, x / span),
                cap,
                visible: 0..0,
                gain: [
                    (gain * mix * 256.).round() as u16,
                    (gain * (1. - mix) * 256.).round() as u16,
                ],
            });
            foreground.extend(self.pixels()[left + col..].iter().step_by(self.w));
        }
        self.effect = Some(Layer {
            left,
            foreground,
            columns,
            style: spec.style,
            bands: bands(spec.style, self.h, scale),
        });
    }

    /// The frame update never allocates, reshapes text, or touches the cover.
    pub fn play_effect(&mut self, frame: u32) {
        let Some(mut layer) = self.effect.take() else {
            return;
        };
        let t = std::f32::consts::TAU * (frame % 120) as f32 / 120.;
        let (w, h) = self.size();
        let density = self.dpi as f32 / 96.;
        let pixels = self.buf();
        let band = |top: f32| {
            let step = ((top * STEPS as f32).round() as usize).min(32 * STEPS - 1);
            &layer.bands[step * h..(step + 1) * h]
        };
        for (x, col) in layer.columns.iter_mut().enumerate() {
            let [a, b] = col.gain.map(u32::from);
            if a + b < 128 {
                continue;
            }
            let (top, back) = profile(layer.style, col.phase, t);
            let top = top + col.cap;
            let near = band(top);
            let far = band(back);
            let base = &layer.foreground[x * h..(x + 1) * h];
            // Touch only the new bands and their previous footprint. The
            // extra DIP covers antialiasing and the rounded profile index.
            let (low, high) = match layer.style {
                Effect::Light => (top.min(back), 38.),
                Effect::Rhythm => (top, 40. - top),
                Effect::Sweep => (top.min(32. - back), (top + 8.).max(40. - back)),
            };
            let visible =
                ((low - 1.) * density) as usize..(((high + 1.) * density).ceil() as usize).min(h);
            let start = visible.start.min(col.visible.start);
            let end = visible.end.max(col.visible.end);
            col.visible = visible;
            for row in start..end {
                let fg = base[row];
                let other = if layer.style == Effect::Sweep {
                    h - row - 1
                } else {
                    row
                };
                let opacity = (a * u32::from(near[row]) + b * u32::from(far[other]) + 32768) >> 16;
                pixels[row * w + layer.left + x] = if opacity == 0 {
                    fg
                } else {
                    behind(fg, col.tint, opacity)
                };
            }
        }
        self.effect = Some(layer);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_colors_ignore_black_and_follow_the_dominant_hue() {
        let plain = palette(None, 0x68dcff, false);
        assert_eq!(plain, palette(Some(&[0; 400]), 0x68dcff, false));
        let red = palette(Some(&[0, 0, 240, 255].repeat(500)), 0x68dcff, false);
        assert_ne!(red, plain);
        assert!(red[1] >> 16 > 220 && (red[1] & 255) < 145);
    }
}
