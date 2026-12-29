//! Horizontal transport line and a static cover tint. One small cached pixel strip,
//! without album borders, audio analysis or resource allocations on an animation tick.
use super::{Color, R, Surface, blend, over};
use crate::model::Effect;

pub struct EffectSpec {
    pub line: R,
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

pub(super) struct Layer {
    start: usize,
    width: usize,
    height: usize,
    original: Vec<u32>,
    colors: [Color; 3],
    highlight: Color,
    style: Effect,
}
fn color_at(p: [Color; 3], t: f32) -> Color {
    if t < 0.5 {
        blend(p[0], p[1], t * 2.)
    } else {
        blend(p[1], p[2], (t - 0.5) * 2.)
    }
}
fn pulse(delta: f32, width: f32) -> f32 {
    let v = (1. - delta.abs() / width).max(0.);
    v * v * (3. - 2. * v)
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
        let r = spec.line.scaled(self.dpi);
        if r.left < 0 || r.top < 0 || r.right > self.w as i32 || r.bottom > self.h as i32 {
            return;
        }
        let width = (r.right - r.left) as usize;
        let height = (r.bottom - r.top) as usize;
        if width < 2 || height < 2 {
            return;
        }
        let start = r.top as usize * self.w + r.left as usize;
        let mut original = Vec::with_capacity(width * height);
        for row in 0..height {
            let i = start + row * self.w;
            original.extend_from_slice(&self.pixels()[i..i + width]);
        }
        self.effect = Some(Layer {
            start,
            width,
            height,
            original,
            style: spec.style,
            colors: palette(cover, spec.accent, spec.light),
            highlight: if spec.light { 0x151930 } else { 0xffffff },
        });
    }
    pub fn play_effect(&mut self, frame: u32, fraction: Option<f32>) {
        let Some(layer) = self.effect.take() else {
            return;
        };
        let stride = self.w;
        let dip = self.dpi as f32 / 96.;
        let dst = self.buf();
        let phase = (frame % 120) as f32 / 120.;
        let width = layer.width as f32;
        let progress = fraction
            .filter(|_| layer.style != Effect::Sweep)
            .map(|p| p.clamp(0., 1.));
        let end = progress.unwrap_or(1.) * width;
        let center = (phase * 1.48 - 0.24) * end.max(4.);
        let radius = if progress.is_none() {
            0.23 * width
        } else {
            (0.35 * end).max(5. * dip)
        };
        for x in 0..layer.width {
            let q = x as f32 + 0.5;
            let u = q / width;
            let pos = (end - q + 0.5).clamp(0., 1.);
            let glint = pulse(q - center, radius);
            let tint = blend(color_at(layer.colors, u), layer.highlight, glint * 0.57);
            let ink = if progress.is_some() {
                blend(0x858893, tint, pos)
            } else {
                tint
            };
            let intensity = if progress.is_some() {
                0.38 + pos * (0.39 + glint * 0.23)
            } else {
                0.25 + glint * 0.72
            };
            let edge = (q.min(width - q) / dip).clamp(0., 1.);
            let dash = if layer.style == Effect::Dashes {
                let n = (width / (7. * dip)).round().max(2.);
                let cell = width / n;
                ((cell - q % cell) - dip + 0.5).clamp(0., 1.)
            } else {
                1.
            };
            let mut index = layer.start + x;
            for y in 0..layer.height {
                let dy = (y as f32 + 0.5 - layer.height as f32 * 0.5).abs();
                let core = (dip + 0.5 - dy).clamp(0., 1.);
                let veil = pulse(dy, 2.7 * dip) * 0.23 * glint;
                let alpha = ((core + veil).min(1.) * edge * dash * intensity * 255.) as u32;
                dst[index] = over(layer.original[y * layer.width + x], ink, alpha);
                index += stride;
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
