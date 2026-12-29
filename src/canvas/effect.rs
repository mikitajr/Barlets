//! Tiny precomputed artwork-only effects. Never sample audio or redraw the title.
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

struct Point {
    index: u32,
    base: Color,
    tint: Color,
    amplitude: u8,
    position: u8,
}
pub(super) struct Layer {
    points: Vec<Point>,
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
        let art = spec.art;
        let bounds = art.inset(-4).scaled(self.dpi);
        let R(x, y, w, h) = art;
        if w < 12 || h < 12 {
            return;
        }
        let colors = palette(cover, spec.accent, spec.light);
        let radius = super::cover_radius(art);
        let (half_x, half_y) = (w as f32 * 0.5, h as f32 * 0.5);
        let mut points = Vec::new();
        let scale = 96. / self.dpi as f32;
        // Cache only affected pixels. No hard contour or full-rectangle overlay.
        for row in bounds.top.max(0)..bounds.bottom.min(self.h as i32) {
            let v = (row as f32 + 0.5) * scale - y as f32 - half_y;
            for col in bounds.left.max(0)..bounds.right.min(self.w as i32) {
                let u = (col as f32 + 0.5) * scale - x as f32 - half_x;
                let dx = u.abs() - half_x + radius;
                let dy = v.abs() - half_y + radius;
                let edge =
                    (dx.max(0.).powi(2) + dy.max(0.).powi(2)).sqrt() + dx.max(dy).min(0.) - radius;
                let horizontal = (u * 0.5 / half_x + 0.5).clamp(0., 1.);
                let (gain, pos, tint) = match spec.style {
                    Effect::Light => {
                        // Warm light flows horizontally under the cover, rolling off
                        // both sides so it does not draw a frame around the artwork.
                        let fade = pulse(edge - 0.8, 4.0);
                        let boundary =
                            (row.min(self.h as i32 - row - 1).min(col) as f32 + 0.5) * scale;
                        let fade = fade * (boundary / 2.5).clamp(0., 1.);
                        let strength = 0.25 + 0.75 * (v / half_y * 0.6 + 0.55).clamp(0., 1.);
                        (
                            fade * strength * 136.,
                            horizontal * 255.,
                            color_at(colors, horizontal),
                        )
                    }
                    Effect::Sweep => {
                        let diag = ((u + v * 0.38) / (half_x * 2.85) + 0.5).clamp(0., 1.);
                        (
                            42. * (-edge * 0.7).clamp(0., 1.),
                            diag * 255.,
                            blend(colors[1], 0xffffff, 0.78),
                        )
                    }
                    Effect::Rhythm => {
                        // Five round-ended meter strokes stay inside the lower cover.
                        // Their timing is decorative; no audio stream is opened.
                        let column = (u / 3.8).round();
                        let across = (u - 3.8 * column).abs();
                        let rise = half_y - v - 3.5;
                        if column.abs() > 2. || !(-1.0..=9.0).contains(&rise) {
                            continue;
                        }
                        let mask = ((1.08 - across) / scale + 0.5).clamp(0., 1.)
                            * ((rise + 0.5) / scale + 0.5).clamp(0., 1.);
                        let lane = (column + 2.) * 32. + (rise * 3.).clamp(0., 31.);
                        (mask * 245., lane, blend(colors[2], 0xffffff, 0.8))
                    }
                };
                if gain >= 1. {
                    let index = row as usize * self.w + col as usize;
                    points.push(Point {
                        index: index as u32,
                        base: self.pixels()[index],
                        tint,
                        amplitude: gain as u8,
                        position: pos.round() as u8,
                    })
                }
            }
        }
        self.effect = Some(Layer {
            points,
            style: spec.style,
        });
    }
    pub fn play_effect(&mut self, frame: u32) {
        let Some(layer) = self.effect.take() else {
            return;
        };
        let cycle = (frame % 120) as f32 / 120.;
        let angle = std::f32::consts::TAU * cycle;
        let mut levels = [0u32; 256];
        let center = 0.5 - 0.59 * angle.cos();
        let beats: [f32; 5] = std::array::from_fn(|i| {
            let x = i as f32;
            4.7 + 2.25 * (angle * 5. - x * 1.35).sin() + 1.3 * (angle * 8. + x * 0.79).sin()
        });
        for (i, power) in levels.iter_mut().enumerate() {
            let u = i as f32 / 255.;
            let weight = match layer.style {
                Effect::Light => 0.12 + 0.88 * pulse(u - center, 0.47),
                Effect::Sweep => pulse(u - (cycle * 1.75 - 0.29), 0.23),
                Effect::Rhythm => {
                    ((beats[(i / 32).min(4)] - ((i % 32) as f32 / 3.)) * 1.5 + 0.5).clamp(0., 1.)
                }
            };
            *power = (weight * 256.) as u32;
        }
        let buf = self.buf();
        for spot in &layer.points {
            let alpha = (levels[spot.position as usize] * u32::from(spot.amplitude) + 128) >> 8;
            buf[spot.index as usize] = over(spot.base, spot.tint, alpha);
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
