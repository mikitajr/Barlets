//! Software animation limited to a narrow ribbon and an antialiased rounded perimeter.
//! Playback events start/stop it. No audio capture, DSP or background polling.
use super::{Color, R, Surface, blend, over};
use crate::model::Effect;
use std::f32::consts::TAU;

pub struct EffectSpec {
    pub art: R,
    pub wave: Option<R>,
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
            rgb(h + 0.18, 13., 185.),
        ]
    } else {
        [
            rgb(h - 0.095, 72., 255.),
            rgb(h, 95., 255.),
            rgb(h + 0.185, 126., 255.),
        ]
    }
}
struct Edge {
    index: u32,
    base: u32,
    phase: f32,
    weight: f32,
}
struct Ribbon {
    start: usize,
    width: usize,
    height: usize,
    original: Vec<u32>,
}
pub(super) struct Layer {
    edges: Vec<Edge>,
    wave: Option<Ribbon>,
    colors: [Color; 3],
    highlight: Color,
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
    pub fn prepare_effect(&mut self, spec: EffectSpec, cover: Option<&[u8]>) {
        let mut edges = Vec::new();
        let pixels = self.pixels();
        if spec.style != Effect::Wave || spec.wave.is_none() {
            let a = spec.art;
            let rect = a.inset(-3).scaled(self.dpi);
            let scale = 96. / self.dpi as f32;
            let (hw, hh) = (a.2 as f32 * 0.5, a.3 as f32 * 0.5);
            for y in rect.top.max(0)..rect.bottom.min(self.h as i32) {
                for x in rect.left.max(0)..rect.right.min(self.w as i32) {
                    let dx = (x as f32 + 0.5) * scale - a.0 as f32 - hw;
                    let dy = (y as f32 + 0.5) * scale - a.1 as f32 - hh;
                    let u = dx.abs() - hw + 5.;
                    let v = dy.abs() - hh + 5.;
                    let d = (u.max(0.).powi(2) + v.max(0.).powi(2)).sqrt() + u.max(v).min(0.) - 5.;
                    let dist = (d - 0.87).abs();
                    if dist > 1.91 {
                        continue;
                    }
                    let weight = (1.34 - dist).clamp(0., 1.) * 0.89 + 0.11 * pulse(dist, 1.91);
                    if weight < 0.008 {
                        continue;
                    }
                    let index = y as usize * self.w + x as usize;
                    edges.push(Edge {
                        index: index as u32,
                        base: pixels[index],
                        phase: dy.atan2(dx) / TAU,
                        weight,
                    });
                }
            }
        }
        let wave = spec
            .wave
            .filter(|_| spec.style != Effect::Halo)
            .and_then(|r| {
                let rect = r.scaled(self.dpi);
                if rect.left < 0
                    || rect.top < 0
                    || rect.right > self.w as i32
                    || rect.bottom > self.h as i32
                {
                    return None;
                }
                let width = (rect.right - rect.left) as usize;
                let height = (rect.bottom - rect.top) as usize;
                if width < 2 || height < 2 {
                    return None;
                }
                let start = rect.top as usize * self.w + rect.left as usize;
                let mut original = Vec::with_capacity(width * height);
                for y in 0..height {
                    let offset = start + y * self.w;
                    original.extend_from_slice(&pixels[offset..offset + width]);
                }
                Some(Ribbon {
                    start,
                    width,
                    height,
                    original,
                })
            });
        self.effect = Some(Layer {
            edges,
            wave,
            colors: palette(cover, spec.accent, spec.light),
            highlight: if spec.light { 0x151930 } else { 0xffffff },
        });
    }
    pub fn play_effect(&mut self, frame: u32) {
        let Some(layer) = self.effect.take() else {
            return;
        };
        let stride = self.w;
        let dst = self.buf();
        let time = (frame % 120) as f32 / 120.;
        let phi = TAU * time;
        let colors = layer.colors;
        for dot in &layer.edges {
            // Two opposed highlights roll around the album, each with a soft trailing edge.
            let turn = (time - dot.phase).rem_euclid(1.);
            let other = (turn + 0.5).fract();
            let trail = |u: f32| {
                if u < 0.5 {
                    pulse(u, 0.36)
                } else {
                    pulse(1. - u, 0.057)
                }
            };
            let a = trail(turn);
            let b = trail(other);
            let head = pulse(turn.min(1. - turn), 0.033);
            let alpha = dot.weight * (0.14 + 0.86 * a.max(0.82 * b));
            let ink = blend(blend(colors[0], colors[2], b), layer.highlight, head * 0.72);
            dst[dot.index as usize] = over(dot.base, ink, (alpha * 255.).round() as u32);
        }
        if let Some(w) = &layer.wave {
            // The three harmonics return to their starting phases at the same time.
            // A glint follows the crest, fading out before it wraps to the left.
            let step = 10. / w.height as f32;
            let glint = (time * 2.).fract();
            for x in 0..w.width {
                let u = (x as f32 + 0.5) / w.width as f32;
                let edge = (u.min(1. - u) * 13.).min(1.);
                let env = (0.56 + 0.43 * (TAU * u - phi).cos()) * edge;
                let phase = u * TAU;
                let y1 = 5.
                    + env
                        * (2.25 * (phase * 2.7 - phi * 3.).sin()
                            + 0.93 * (phase * 5.2 + phi * 2.).sin());
                let y2 = 5. + (1.05 - env * 0.72) * edge * 2.24 * (phase * 2.3 + phi * 2.).sin();
                let tone = 0.5 + 0.5 * (TAU * u * 0.72 - phi).cos();
                let bead = pulse(u - glint, 0.046);
                let ink = blend(color_at(colors, tone), layer.highlight, 0.87 * bead);
                let back = color_at(colors, 1. - tone);
                let mut index = w.start + x;
                for y in 0..w.height {
                    let h = (y as f32 + 0.5) * step;
                    let a = (h - y1).abs();
                    let b = (h - y2).abs();
                    let core = (1.19 - a + bead * 0.7).clamp(0., 1.);
                    let shine = 0.26 * pulse(a, 3.8);
                    let under = 0.48 * (1.17 - b).clamp(0., 1.);
                    let base = w.original[y * w.width + x];
                    let second = over(base, back, (under * edge * 255.) as u32);
                    dst[index] = over(second, ink, ((core + shine).min(1.) * edge * 255.) as u32);
                    index += stride;
                }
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
