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
    let (accent_hue, spread) = hue(
        (accent >> 16) as f32,
        ((accent >> 8) & 255) as f32,
        (accent & 255) as f32,
    );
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
        accent_hue
    };
    // Let a distinct ink on the sleeve color the second ribbon. Ignore
    // neighboring bins and tiny details, e.g. lettering on a flat cover.
    let second = (0..bins.len())
        .filter(|&i| (3..=21).contains(&i.abs_diff(top)))
        .max_by(|&a, &b| bins[a].total_cmp(&bins[b]))
        .filter(|&i| bins[i] > 11000. && bins[i] >= bins[top] * 0.12)
        .map_or(h + 0.066, |i| i as f32 / 24.);
    if light {
        [
            rgb(h - 0.09, 12., 162.),
            rgb(h, 4., 180.),
            rgb(second, 13., 172.),
        ]
    } else {
        [
            rgb(h - 0.056, 72., 255.),
            rgb(h, 95., 255.),
            rgb(second, 112., 255.),
        ]
    }
}

// Keep saturated inks visible against the taskbar without raising opacity
// behind the song. Interpolating the corrected stops preserves their luma bound.
fn contrast(ink: Color, light: bool) -> Color {
    let [b, g, r, _] = ink.to_le_bytes().map(f32::from);
    let luma = (54. * r + 183. * g + 19. * b) / 256.;
    if light && luma > 116. {
        blend(ink, 0, (luma - 116.) / luma)
    } else if !light && luma < 144. {
        blend(ink, 0xffffff, (144. - luma) / (255. - luma))
    } else {
        ink
    }
}

/// Only cache the playing segment to the right of its cover. Its immutable
/// foreground is column-major, like the narrow spans updated on each frame.
pub(super) struct Layer {
    left: usize,
    top: usize,
    height: usize,
    offset: u32,
    foreground: Vec<u32>,
    columns: Vec<Column>,
    style: Effect,
    samples: Vec<u8>,
}

struct Column {
    phase: f32,
    tint: [Color; 2],
    gain: u16,
    cap: f32,
    visible: std::ops::Range<usize>,
}

fn smooth(t: f32) -> f32 {
    let v = t.clamp(0., 1.);
    v * v * (3. - 2. * v)
}

const LOOP: u32 = 120;
const MAX_LAYERS: usize = 16;
const STEPS: usize = 8;

/// One signed-distance profile per layer, sampled at 1/8 physical pixel.
/// Normalize the vertical axis to 40 units so shorter rows have the same
/// silhouette and leave both their top and bottom edges clear.
fn samples(style: Effect, h: usize) -> Vec<u8> {
    let scale = 40. / h as f32;
    (0..2 * h * STEPS)
        .map(|i| {
            let d = ((i as f32 / STEPS as f32 + 0.5) - h as f32) * scale;
            let v = match style {
                Effect::Light => {
                    // A distinct leading edge and a broader falloff below it.
                    0.43 * smooth(1. - d.abs() / 1.75)
                        + 0.57 * smooth((d + 1.75) / 1.75) * smooth(1. - d / 14.)
                }
                Effect::Rhythm => {
                    smooth(0.5 + d / (1.1 + 0.45 * scale))
                        * (0.66 + 0.34 * smooth(1. - (d - 0.8) / 2.3))
                }
                Effect::Sweep => {
                    0.68 * smooth(1. - d.abs() / 1.6)
                        + 0.32 * smooth(1. - d.abs() / 5.5)
                        + 0.32 * smooth(1. - (d - 3.1).abs() / 1.15)
                }
            };
            (255. * v).round() as u8
        })
        .collect()
}

/// Integer time harmonics join exactly at the loop. The wave's two crests
/// travel in the same direction at different speeds. The flow crosses back
/// through itself. Meter bars have a slower envelope and a shorter pulse.
fn profile(style: Effect, x: f32, t: f32) -> (f32, f32) {
    match style {
        Effect::Light => {
            let near = 16. + 7. * (x - t).sin() + 2.5 * (2.18 * x - 2. * t + 0.7).sin();
            let far = 15. + 7.5 * (0.82 * x - 2. * t + 2.6).sin() + 2. * (1.7 * x - 3. * t).sin();
            (near, far)
        }
        Effect::Rhythm => {
            let swell = 0.5 + 0.5 * (1.6 * x - 2. * t).sin();
            let pulse = 0.5 + 0.32 * (3.8 * x - 4. * t).sin() + 0.18 * (9.5 * x + 3. * t).sin();
            let half = 2. + (5. + 9. * swell) * (0.24 + 0.76 * pulse);
            (20. - half, 20. - half)
        }
        Effect::Sweep => {
            let near = 20. + 8. * (0.86 * x - t).sin() + 3. * (1.72 * x - 2. * t + 1.).sin();
            let far = 20. + 7. * (1.12 * x + t + 1.2).sin() + 2.5 * (1.57 * x + 2. * t).sin();
            (near, far)
        }
    }
}

/// Composite the two tints below the original premultiplied glyphs. The
/// rear ribbon only contributes where the leading one lets light through.
fn behind(base: u32, col: &Column, front: u32, back: u32) -> u32 {
    let gain = u32::from(col.gain) * (255 - (base >> 24));
    let back = ((255 - front) * back + 128) >> 8;
    let a = (gain * front + (1 << 23)) >> 24;
    let b = (gain * back + (1 << 23)) >> 24;
    let [near, far] = col.tint;
    let rb = (((near & 0xff00ff) * a + (far & 0xff00ff) * b + 0x800080) >> 8) & 0xff00ff;
    let g = (((near & 0x00ff00) * a + (far & 0x00ff00) * b + 0x008000) >> 8) & 0x00ff00;
    base + ((a + b) << 24) + rb + g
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
        self.effects.clear();
        let bounds = super::RECT {
            left: 0,
            top: 0,
            right: self.w as i32,
            bottom: self.h as i32,
        };
        self.add_effect(bounds, spec, cover, 0);
    }

    /// Append a playing segment after drawing the static foreground of all
    /// players. Both rectangles are absolute DIPs, and offset is in frames.
    pub fn prepare_effect_in(
        &mut self,
        area: R,
        spec: EffectSpec,
        cover: Option<&[u8]>,
        offset: u32,
    ) {
        self.add_effect(area.scaled(self.dpi), spec, cover, offset);
    }

    fn add_effect(
        &mut self,
        area: super::RECT,
        spec: EffectSpec,
        cover: Option<&[u8]>,
        offset: u32,
    ) {
        let left = area.left.max(spec.art.scaled(self.dpi).right).max(0) as usize;
        let right = area.right.clamp(0, self.w as i32) as usize;
        let top = area.top.max(0) as usize;
        let bottom = area.bottom.clamp(0, self.h as i32) as usize;
        // Reject overlapping writes. A later frame must never restore stale
        // foreground on top of a neighbor's animation.
        if right <= left
            || bottom <= top + 2
            || self.effects.len() >= MAX_LAYERS
            || self.effects.iter().any(|e| {
                left < e.left + e.columns.len()
                    && right > e.left
                    && top < e.top + e.height
                    && bottom > e.top
            })
        {
            return;
        }
        let (width, height) = (right - left, bottom - top);
        let colors = palette(cover, spec.accent, spec.light).map(|c| contrast(c, spec.light));
        let scale = 96. / self.dpi as f32;
        let span = width as f32 * scale;
        let fade = (span * 0.3).min(23.);
        let cycles = (span / 126.).clamp(0.7, 4.);
        let level = if spec.light { 68. } else { 72. };
        let mut columns = Vec::with_capacity(width);
        let mut foreground = Vec::with_capacity(width * height);
        let stride = self.w;
        let pixels = self.pixels();
        for col in 0..width {
            let x = (col as f32 + 0.5) * scale;
            // Keep each bar on a common DIP grid at fractional DPI. Its
            // cap follows the curvature of a circle at both ends.
            let (at, coverage, cap) = if spec.style == Effect::Rhythm {
                let center = ((x / 4.5).floor() + 0.5) * 4.5;
                let d = (x - center).abs();
                let radius = 1.32;
                (
                    center,
                    (0.5 + (radius - d) / scale).clamp(0., 1.),
                    radius - (radius * radius - d * d).max(0.).sqrt(),
                )
            } else {
                (x, 1., 0.)
            };
            let gain = smooth(x / fade) * smooth((span - x) / fade) * coverage * level;
            let position = x / span;
            let front = if spec.style == Effect::Rhythm {
                position
            } else {
                0.65 * position
            };
            columns.push(Column {
                phase: std::f32::consts::TAU * cycles * at / span,
                tint: [
                    color_at(colors, front),
                    color_at(colors, 1. - 0.24 * position),
                ],
                cap,
                visible: 0..0,
                gain: (gain * 256.).round() as u16,
            });
            let start = top * stride + left + col;
            foreground.extend(pixels[start..].iter().step_by(stride).take(height));
        }
        self.effects.push(Layer {
            left,
            top,
            height,
            offset: offset % LOOP,
            foreground,
            columns,
            style: spec.style,
            samples: samples(spec.style, height),
        });
    }

    /// The frame update never allocates, reshapes text, or touches the cover.
    pub fn play_effect(&mut self, frame: u32) {
        let stride = self.w;
        let mut layers = std::mem::take(&mut self.effects);
        let pixels = self.buf();
        for layer in &mut layers {
            layer.draw(pixels, stride, frame % LOOP);
        }
        self.effects = layers;
    }
}

impl Layer {
    fn draw(&mut self, pixels: &mut [u32], stride: usize, frame: u32) {
        let t = std::f32::consts::TAU * ((frame + self.offset) % LOOP) as f32 / LOOP as f32;
        let h = self.height;
        let density = h as f32 / 40.;
        let origin = |y: f32| h * STEPS - (y * density * STEPS as f32).round() as usize;
        for (x, col) in self.columns.iter_mut().enumerate() {
            if col.gain < 128 {
                continue;
            }
            let (near, far) = profile(self.style, col.phase, t);
            let near = near + col.cap;
            let front = origin(near);
            let rear = origin(far);
            let base = &self.foreground[x * h..(x + 1) * h];
            // Restore the old footprint as the new one moves through it.
            let (low, high) = match self.style {
                Effect::Light => (near.min(far) - 1.75, near.max(far) + 14.),
                Effect::Rhythm => (near - 1., 41. - near),
                Effect::Sweep => (near.min(far) - 5.5, near.max(far) + 5.5),
            };
            let visible = (low * density) as usize..(high * density).ceil() as usize;
            let start = visible.start.min(col.visible.start).max(1);
            let end = visible.end.max(col.visible.end).min(h - 1);
            col.visible = visible;
            for row in start..end {
                let fg = base[row];
                let (a, b) = if self.style == Effect::Rhythm {
                    let distance = row.min(h - row - 1);
                    (u32::from(self.samples[front + distance * STEPS]), 0)
                } else {
                    (
                        u32::from(self.samples[front + row * STEPS]),
                        u32::from(self.samples[rear + row * STEPS]) * 3 / 4,
                    )
                };
                pixels[(self.top + row) * stride + self.left + x] = if a + b == 0 {
                    fg
                } else {
                    behind(fg, col, a, b)
                };
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn spec(art: R, style: Effect, light: bool) -> EffectSpec {
        EffectSpec {
            art,
            style,
            light,
            accent: 0x68dcff,
        }
    }

    #[test]
    fn adjacent_players_match_independent_frames_and_leave_the_paused_slot_alone() {
        for dpi in [96, 120, 144, 192] {
            let mut strip = Surface::new(356, 48, dpi).unwrap();
            strip.clear(0);
            let mut expected = vec![0; strip.pixels().len()];
            let (w, _) = strip.size();
            for (x, width, style, offset) in [
                (4, 176, Effect::Light, 0),
                (212, 56, Effect::Rhythm, 19),
                (268, 84, Effect::Sweep, u32::MAX),
            ] {
                let area = R(x, 4, width, 36);
                strip.prepare_effect_in(
                    area,
                    spec(R(x + 4, 8, 28, 28), style, false),
                    None,
                    offset,
                );
                let mut single = Surface::new(width, 36, dpi).unwrap();
                single.clear(0);
                single.prepare_effect(spec(R(4, 4, 28, 28), style, false), None);
                single.play_effect(37 + offset % 120);
                let r = area.scaled(dpi);
                let (sw, sh) = single.size();
                assert!(single.pixels().iter().any(|&p| p != 0));
                for (y, row) in single.pixels().chunks_exact(sw).enumerate() {
                    if y == 0 || y == sh - 1 {
                        assert!(row.iter().all(|&p| p == 0));
                    }
                    let start = (r.top as usize + y) * w + r.left as usize;
                    expected[start..start + sw].copy_from_slice(row);
                }
            }
            for area in [R(-16, 0, 8, 40), R(350, 8, -8, 40), R(0, 0, 12, 0)] {
                strip.prepare_effect_in(area, spec(R::default(), Effect::Sweep, true), None, 1);
            }
            for frame in [u32::MAX, 119, 157] {
                strip.play_effect(frame);
            }
            assert!(
                strip.pixels() == expected,
                "crossed player boundary at {dpi} dpi"
            );
            strip.clear(0x01000000);
            strip.play_effect(60);
            assert!(strip.pixels().iter().all(|&p| p == 0x01000000));
        }
    }

    #[test]
    fn each_style_keeps_a_visible_crest_in_both_themes() {
        let mut s = Surface::new(240, 40, 96).unwrap();
        for light in [true, false] {
            for style in [Effect::Light, Effect::Rhythm, Effect::Sweep] {
                s.clear(0);
                s.prepare_effect(spec(R(3, 3, 34, 34), style, light), None);
                for frame in (0..120).step_by(5) {
                    s.play_effect(frame);
                    // Across the central 160 DIPs the most visible part of each
                    // shape should survive even at native size, between labels.
                    let visible = (58..218)
                        .filter(|&x| s.pixels()[x..].iter().step_by(240).any(|p| p >> 24 > 51))
                        .count();
                    assert!(
                        visible >= 60,
                        "{style:?}, light={light}, {frame}: {visible}"
                    );
                    // Keep the brighter peaks under 10% of the player area.
                    let peaks = s.pixels().iter().filter(|&&p| p >> 24 > 51).count();
                    assert!(peaks < 240 * 4, "{style:?}, {frame}: {peaks}");
                    assert!(s.pixels().iter().all(|p| p >> 24 <= 72));
                }
            }
        }
    }

    #[test]
    fn deep_blue_and_bright_yellow_crests_stand_out_on_their_matching_panels() {
        let mut s = Surface::new(240, 40, 96).unwrap();
        for (light, accent) in [(false, 0x0000ff), (true, 0xffff00)] {
            s.clear(0);
            s.prepare_effect(
                EffectSpec {
                    accent,
                    ..spec(R::default(), Effect::Rhythm, light)
                },
                None,
            );
            s.play_effect(0);
            // Sample the central bars over black or white. Check perceived
            // brightness, since equal alpha leaves deep blue nearly invisible.
            let visible = (60..180)
                .filter(|&x| {
                    s.pixels()[x..].iter().step_by(240).any(|p| {
                        let [b, g, r, a] = p.to_le_bytes().map(u32::from);
                        let luma = (54 * r + 183 * g + 19 * b) / 256;
                        let contrast = if light { a - luma } else { luma };
                        contrast >= 30
                    })
                })
                .count();
            assert!(visible >= 40, "light={light}: {visible}");
        }
    }

    #[test]
    fn two_tone_art_preserves_the_second_color_without_replacing_the_dominant_one() {
        let mut cover = [0, 0, 230, 255].repeat(500);
        cover.extend([240, 240, 0, 255].repeat(200));
        let [_, main, second] = palette(Some(&cover), 0xffffff, false);
        assert!(main >> 16 > (main & 255));
        assert!(second >> 16 < (second & 255));
    }

    #[test]
    fn cover_colors_ignore_black_and_follow_the_dominant_hue() {
        let plain = palette(None, 0x68dcff, false);
        assert_eq!(plain, palette(Some(&[0; 400]), 0x68dcff, false));
        let red = palette(Some(&[0, 0, 240, 255].repeat(500)), 0x68dcff, false);
        assert_ne!(red, plain);
        assert!(red[1] >> 16 > 220 && (red[1] & 255) < 145);
    }
}
