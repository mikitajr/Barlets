//! Decorative player backgrounds. Derive colors from the cover, never sample audio.
use super::{Color, R, Surface, blend, over};
use crate::model::Effect;
use std::sync::Arc;

mod silk_prism;

pub struct EffectSpec<'a> {
    pub art: R,
    /// A leading transport also needs a backdrop when the title is hidden.
    pub leading_controls: bool,
    pub style: Effect,
    pub accent: Color,
    pub light: bool,
    /// Keep the exact artwork that was drawn, even if a pending track update
    /// replaces it before the next animation frame.
    pub art_image: Option<&'a Arc<Vec<u8>>>,
    pub freeze_cover_interior: bool,
    pub protect: [Option<R>; 2],
}

impl<'a> EffectSpec<'a> {
    pub fn new(art: R, style: Effect, accent: Color, light: bool) -> Self {
        Self {
            art,
            leading_controls: false,
            style,
            accent,
            light,
            art_image: None,
            freeze_cover_interior: false,
            protect: [None, None],
        }
    }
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
            rgb(h - 0.056, 86., 255.),
            rgb(h, 104., 255.),
            rgb(second, 118., 255.),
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
    } else if !light && luma < 170. {
        blend(ink, 0xffffff, (170. - luma) / (255. - luma))
    } else {
        ink
    }
}

/// Cached player segment. Its pristine foreground follows the DIB row order.
pub(super) struct Layer {
    slot: usize,
    write_left: usize,
    left: usize,
    top: usize,
    width: usize,
    height: usize,
    offset: u32,
    foreground: Vec<u32>,
    columns: Vec<Column>,
    style: Effect,
    samples: Vec<u8>,
    silk_prism: Option<silk_prism::SilkPrism>,
    cover_breath: Option<silk_prism::CoverBreath>,
}

struct Column {
    phase: f32,
    seed: f32,
    tint: [Color; 2],
    gain: u16,
    cap: f32,
    visible_from: usize,
}

#[derive(Clone, Copy)]
struct Drive {
    amp: f32,
    gain: f32,
    live: f32,
}

fn drive_for(level: Option<u8>) -> Drive {
    match level {
        None => Drive {
            amp: 0.88,
            gain: 1.,
            live: 0.92,
        },
        Some(lvl) => {
            let u = f32::from(lvl) / 100.;
            let s = u.sqrt();
            let lift = s * (1.44 - 0.44 * s);
            Drive {
                amp: 0.13 + 0.87 * (0.62 * s + 0.38 * u),
                gain: 0.21 + 0.79 * lift,
                live: 0.14 + 0.86 * lift,
            }
        }
    }
}

fn smooth(t: f32) -> f32 {
    let v = t.clamp(0., 1.);
    v * v * (3. - 2. * v)
}

/// Asymmetric periodic beat in `0..=1`: brisk elastic upstroke over `attack`
/// of the cycle, followed by a smooth natural release to zero at the seam.
fn strike(phase: f32, attack: f32) -> f32 {
    let u = phase.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
    if u < attack {
        smooth(u / attack)
    } else {
        let decay = 1. - (u - attack) / (1. - attack);
        decay * decay * (0.62 + 0.38 * decay)
    }
}

/// Peak-hold envelope and glow `(height, glow)` lingering above a releasing bar.
fn peak_hold(phase: f32, attack: f32) -> (f32, f32) {
    let u = phase.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
    if u < attack {
        (smooth(u / attack), 0.)
    } else {
        let r = (u - attack) / (1. - attack);
        let hold = smooth(1. - (r - 0.12).max(0.) / 0.88);
        let glow = smooth(r / 0.07) * smooth(1. - r / 0.66);
        (hold, glow)
    }
}

const LOOP: u32 = 120;
const MAX_LAYERS: usize = 16;
const STEPS: usize = 8;

/// Signed-distance vertical profiles for `Effect::Rhythm`, sampled at 1/8 physical pixel
/// around `h * STEPS`. Normalize the vertical axis to 40 units so bars rise cleanly from
/// the bottom edge while leaving the top border clear.
fn samples(style: Effect, h: usize) -> Vec<u8> {
    debug_assert_eq!(style, Effect::Rhythm);
    let span = 2 * h * STEPS;
    let center = (h * STEPS) as f32;
    let scale = 40. / h as f32;
    let aa = 0.45 + 0.45 * scale;
    let mut out = Vec::with_capacity(2 * span);
    for slice in 0..2 {
        for i in 0..span {
            let d = (i as f32 - center) / STEPS as f32 * scale;
            let v = match slice {
                0 => {
                    // Rounded bar top with a bright crown tapering down the grounded stem.
                    smooth(0.5 + d / (2. * aa)) * (0.66 + 0.34 * smooth(1. - (d - 0.9) / 6.2))
                }
                _ => {
                    // Crisp floating peak-hold tick.
                    smooth(1. - d.abs() / (1.05 + 0.40 * scale))
                }
            };
            out.push((255. * v.clamp(0., 1.)).round() as u8);
        }
    }
    out
}

struct Sampler {
    offset: usize,
    limit: isize,
    base: isize,
    step: isize,
}

impl Sampler {
    fn new(slice: usize, h: usize, y: f32, spread: f32) -> Self {
        let span = 2 * h * STEPS;
        let density = h as f32 / 40.;
        let step_f = (STEPS as f32 / spread) * 16.;
        Self {
            offset: slice * span,
            limit: span as isize - 1,
            base: ((h * STEPS) as f32 * 16. + (0.5 - y * density) * step_f).round() as isize + 8,
            step: step_f.round() as isize,
        }
    }

    #[inline(always)]
    fn at(&self, samples: &[u8], row: usize) -> u32 {
        let idx = ((self.base + row as isize * self.step) >> 4).clamp(0, self.limit) as usize;
        u32::from(samples[self.offset + idx])
    }
}

#[derive(Default)]
struct BarShape {
    top: f32,
    tick: f32,
    tick_gain: u32,
}

/// Integer time harmonics join seamlessly at the 120-frame loop.
fn bar_shape(col: &Column, t: f32, drive: Drive) -> BarShape {
    let x = col.phase;
    let bar = col.seed;
    let skew = x + 0.42 * (x * 1.3).cos();
    let band_a = 0.5 + 0.5 * (skew * 1.35 + 0.3).sin();
    let band_b = 0.5 + 0.5 * (x * 2.7 - 0.9).sin();
    let grain = 0.5 + 0.5 * (bar * 2.39996 + 0.7).sin();
    let cluster = 0.32 + 0.68 * (0.52 * band_a + 0.30 * band_b + 0.18 * grain);

    let phi1 = 1.45 * x + 0.85 * (bar * 1.7).sin();
    let phi2 = -2.1 * x + 1.15 * bar;
    let p2 = strike(2. * t - phi1, 0.19);
    let p3 = strike(3. * t + phi2, 0.17);
    let p4 = strike(4. * t - 0.8 * x - 0.6 * bar, 0.22);
    let w3 = 0.32 + 0.36 * grain;
    let (lead, sub) = if w3 > 0.5 { (p3, p2) } else { (p2, p3) };
    let pulse = 0.74 * lead.max(0.82 * p4) + 0.26 * sub;

    let (h2, g2) = peak_hold(2. * t - phi1, 0.19);
    let (h3, g3) = peak_hold(3. * t + phi2, 0.17);
    let (hold_pulse, hold_glow) = if w3 > 0.5 { (h3, g3) } else { (h2, g2) };

    let span_scale = drive.amp * (0.68 + 0.32 * drive.live);
    let floor_h = 3.0 + drive.amp * 3.6;
    let energy = cluster * (0.24 + 0.76 * pulse);
    let bar_h = floor_h + 30.2 * span_scale * energy;
    let raw_top = (40.0 - bar_h).clamp(4.8, 36.4);

    let peak_energy = cluster * (0.24 + 0.76 * hold_pulse.max(pulse));
    let peak_h = floor_h + 30.2 * span_scale * peak_energy + 1.3 + 1.3 * drive.live;
    let raw_tick = (40.0 - peak_h).clamp(3.0, raw_top - 1.5);
    let sep = ((raw_top - raw_tick - 1.35) / 1.8).clamp(0., 1.);
    let live_mix = 0.35 + 0.65 * drive.live;
    let cluster_mix = 0.35 + 0.65 * cluster;
    let tick_gain = (250. * hold_glow * sep * live_mix * cluster_mix).round() as u32;

    BarShape {
        top: raw_top,
        tick: raw_tick,
        tick_gain,
    }
}

/// Composite the two tints below the original premultiplied glyphs. The
/// rear layer only contributes where the leading one lets light through.
fn behind(base: u32, gain: u32, tint: [Color; 2], front: u32, back: u32) -> u32 {
    let gain = gain * (255 - (base >> 24));
    let back = ((255 - front) * back + 128) >> 8;
    let a = (gain * front + (1 << 23)) >> 24;
    let b = (gain * back + (1 << 23)) >> 24;
    let [near, far] = tint;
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
    /// Paint one representative frame into the settings card, before its
    /// labels and transport controls. No playback layer survives the draw.
    pub(crate) fn effect_sample(
        &mut self,
        area: R,
        spec: EffectSpec<'_>,
        cover: Option<&[u8]>,
        background: Color,
    ) {
        let r = area.scaled(self.dpi);
        if !self.effects.is_empty()
            || r.left < 0
            || r.right > self.w as i32
            || r.top < 0
            || r.bottom > self.h as i32
            || r.right <= r.left
            || r.bottom <= r.top
        {
            return;
        }
        // The taskbar renderer draws *behind* a transparent foreground.
        // Flatten it back onto the solid card before painting the text.
        self.clear_region(area, 0);
        self.prepare_effect_in(area, spec, cover, 0);
        self.play_effect_levels(72, &[Some(73)]);
        self.effects.clear();
        let stride = self.w;
        let pixels = self.buf();
        for y in r.top as usize..r.bottom as usize {
            let row = y * stride;
            for pixel in &mut pixels[row + r.left as usize..row + r.right as usize] {
                let inv = 255 - (*pixel >> 24);
                let mut value = 0xff000000;
                for shift in [0, 8, 16] {
                    let bg = (background >> shift) & 255;
                    let fg = (*pixel >> shift) & 255;
                    value |= (fg + (bg * inv + 127) / 255).min(255) << shift;
                }
                *pixel = value;
            }
        }
    }

    pub fn prepare_effect(&mut self, spec: EffectSpec<'_>, cover: Option<&[u8]>) {
        self.effects.clear();
        let bounds = super::RECT {
            left: 0,
            top: 0,
            right: self.w as i32,
            bottom: self.h as i32,
        };
        self.add_effect(0, bounds, spec, cover, 0);
    }

    /// Append a playing segment after drawing the static foreground of all
    /// players. Both rectangles are absolute DIPs, and offset is in frames.
    pub fn prepare_effect_in(
        &mut self,
        area: R,
        spec: EffectSpec<'_>,
        cover: Option<&[u8]>,
        offset: u32,
    ) {
        self.prepare_player_effect(self.effects.len(), area, spec, cover, offset);
    }

    /// Keep a stable player index even if some cells have no layer.
    pub(crate) fn prepare_player_effect(
        &mut self,
        slot: usize,
        area: R,
        spec: EffectSpec<'_>,
        cover: Option<&[u8]>,
        offset: u32,
    ) {
        self.add_effect(slot, area.scaled(self.dpi), spec, cover, offset);
    }

    fn add_effect(
        &mut self,
        slot: usize,
        area: super::RECT,
        spec: EffectSpec<'_>,
        cover: Option<&[u8]>,
        offset: u32,
    ) {
        let seg_left = area.left.max(0) as usize;
        let right = area.right.clamp(0, self.w as i32) as usize;
        let left = if spec.leading_controls {
            seg_left.min(right)
        } else {
            area.left
                .max(spec.art.scaled(self.dpi).right)
                .clamp(0, right as i32) as usize
        };
        let top = area.top.max(0) as usize;
        let bottom = area.bottom.clamp(0, self.h as i32) as usize;
        let has_art_img = spec
            .art_image
            .is_some_and(|b| b.len() == super::cover::COVER_SIDE * super::cover::COVER_SIDE * 4);
        let write_left = if has_art_img {
            seg_left.min(left)
        } else {
            left
        };
        // Reject overlapping writes. A later frame must never restore stale
        // foreground on top of a neighbor's animation.
        if right <= write_left
            || bottom <= top + 2
            || self.effects.len() >= MAX_LAYERS
            || self.effects.iter().any(|e| {
                write_left < e.left + e.width
                    && right > e.write_left
                    && top < e.top + e.height
                    && bottom > e.top
            })
        {
            return;
        }
        // Most surfaces contain one player. The default Vec growth policy
        // would reserve four whole animation states even for a single cover.
        self.effects.reserve_exact(1);
        let colors = palette(cover, spec.accent, spec.light).map(|c| contrast(c, spec.light));
        let seg_area = super::RECT {
            left: seg_left as i32,
            top: top as i32,
            right: right as i32,
            bottom: bottom as i32,
        };
        let cover_breath = silk_prism::CoverBreath::new(
            seg_area,
            left,
            spec.art,
            self.dpi,
            colors,
            spec.light,
            spec.art_image,
            spec.freeze_cover_interior,
            spec.protect,
            self.pixels(),
            self.w,
        );
        let (width, height) = (right - left, bottom - top);
        if width == 0 {
            if let Some(cover_breath) = cover_breath {
                self.effects.push(Layer {
                    slot,
                    write_left,
                    left,
                    top,
                    width: 0,
                    height,
                    offset: offset % LOOP,
                    foreground: Vec::new(),
                    columns: Vec::new(),
                    style: spec.style,
                    samples: Vec::new(),
                    silk_prism: None,
                    cover_breath: Some(cover_breath),
                });
            }
            return;
        }
        let stride = self.w;
        let pixels = self.pixels();
        let mut foreground = Vec::with_capacity(width * height);
        for row in top..bottom {
            let start = row * stride + left;
            foreground.extend_from_slice(&pixels[start..start + width]);
        }

        if matches!(spec.style, Effect::Silk | Effect::Prism) {
            let clamped = super::RECT {
                left: left as i32,
                top: top as i32,
                right: right as i32,
                bottom: bottom as i32,
            };
            let x_offset_dip = left.saturating_sub(seg_left) as f32 * (96.0 / self.dpi as f32);
            let state = silk_prism::SilkPrism::new(
                clamped,
                x_offset_dip,
                self.dpi,
                colors,
                spec.light,
                spec.style,
            );
            self.effects.push(Layer {
                slot,
                write_left,
                left,
                top,
                width,
                height,
                offset: offset % LOOP,
                foreground,
                columns: Vec::new(),
                style: spec.style,
                samples: Vec::new(),
                silk_prism: Some(state),
                cover_breath,
            });
            return;
        }

        let scale = 96. / self.dpi as f32;
        let span = width as f32 * scale;
        let fade = (span * 0.3).min(23.);
        let cycles = (span / 126.).clamp(0.7, 4.);
        let level = if spec.light { 68. } else { 72. };
        let mut columns = Vec::with_capacity(width);
        for col in 0..width {
            let x = (col as f32 + 0.5) * scale;
            let bar = (x / 4.).floor();
            let center = (bar + 0.5) * 4.;
            let d = (x - center).abs();
            let radius = 1.18;
            let (at, seed, coverage, cap) = (
                center,
                bar,
                (0.5 + (radius - d) / scale).clamp(0., 1.),
                radius - (radius * radius - d * d).max(0.).sqrt(),
            );
            let gain = smooth(x / fade) * smooth((span - x) / fade) * coverage * level;
            let position = x / span;
            let tint = [
                color_at(colors, position),
                color_at(colors, 1. - 0.32 * position),
            ];
            columns.push(Column {
                phase: std::f32::consts::TAU * cycles * at / span,
                seed,
                tint,
                cap,
                visible_from: height,
                gain: (gain * 256.).round() as u16,
            });
        }
        let layer = Layer {
            slot,
            write_left,
            left,
            top,
            width,
            height,
            offset: offset % LOOP,
            foreground,
            columns,
            style: spec.style,
            samples: samples(spec.style, height),
            silk_prism: None,
            cover_breath,
        };
        self.effects.push(layer);
    }

    /// The frame update never allocates, reshapes text, or touches the cover.
    pub fn play_effect(&mut self, frame: u32) {
        self.play_effect_levels(frame, &[]);
    }

    /// Advance prepared visualizers by one frame, optionally scaling each
    /// prepared layer by a smooth app-specific peak in `0..=100`.
    pub fn play_effect_levels(&mut self, frame: u32, levels: &[Option<u8>]) {
        self.mix_player_effects(frame, levels, &[]);
    }

    pub(crate) fn mix_player_effects(&mut self, frame: u32, levels: &[Option<u8>], opacity: &[u8]) {
        let stride = self.w;
        let mut layers = std::mem::take(&mut self.effects);
        let pixels = self.buf();
        let step = frame % LOOP;
        for layer in &mut layers {
            let level = levels
                .get(layer.slot)
                .copied()
                .flatten()
                .map(|v| v.min(100));
            layer.draw(pixels, stride, step, level);
            if let Some(&gain) = opacity.get(layer.slot)
                && gain < 255
            {
                layer.fade(pixels, stride, gain);
            }
        }
        self.effects = layers;
    }
}

// Interpolate all four premultiplied components, including alpha. Each
// multiply uses two disjoint 16-bit lanes. Both endpoints are bit-exact.
fn mix(base: u32, active: u32, gain: u8) -> u32 {
    let a = u32::from(gain) + u32::from(gain >> 7);
    let pair = |b: u32, c: u32| {
        const MASK: u32 = 0xff00ff;
        (((b & MASK) * (256 - a) + (c & MASK) * a + 0x800080) >> 8) & MASK
    };
    pair(base, active) | (pair(base >> 8, active >> 8) << 8)
}

impl Layer {
    fn fade(&self, pixels: &mut [u32], stride: usize, gain: u8) {
        // Existing pristine foreground, no second bitmap and no extra pass
        // during steady-state playback. The cover owns only its left portion.
        if let Some(cb) = &self.cover_breath {
            cb.fade(pixels, stride, gain);
        }
        if self.width == 0 {
            return;
        }
        for (row, base) in self.foreground.chunks_exact(self.width).enumerate() {
            let start = (self.top + row) * stride + self.left;
            for (dst, &src) in pixels[start..start + self.width].iter_mut().zip(base) {
                *dst = mix(src, *dst, gain);
            }
        }
    }

    fn draw(&mut self, pixels: &mut [u32], stride: usize, frame: u32, level: Option<u8>) {
        let step = (frame + self.offset) % LOOP;
        if let Some(cb) = &self.cover_breath {
            cb.restore_overlap(pixels, stride);
        }
        if self.width > 0 {
            if let Some(sp) = &self.silk_prism {
                sp.draw(
                    self.style,
                    pixels,
                    stride,
                    self.left,
                    self.top,
                    &self.foreground,
                    step,
                    level,
                );
            } else {
                self.draw_rhythm(pixels, stride, step, level);
            }
        }
        if let Some(cb) = &mut self.cover_breath {
            cb.draw(pixels, stride, step, level);
        }
    }

    fn draw_rhythm(&mut self, pixels: &mut [u32], stride: usize, step: u32, level: Option<u8>) {
        let t = std::f32::consts::TAU * step as f32 / LOOP as f32;
        let drive = drive_for(level);
        let drive_gain = (drive.gain * 256.).round() as u32;
        let h = self.height;
        let density = h as f32 / 40.;
        let mut last_bar = -1.;
        let mut beat = BarShape::default();
        for (x, col) in self.columns.iter_mut().enumerate() {
            if col.gain < 128 {
                continue;
            }
            let base = &self.foreground[x..];
            let col_gain = (u32::from(col.gain) * drive_gain + 128) >> 8;
            if col_gain < 128 {
                for row in col.visible_from..h {
                    pixels[(self.top + row) * stride + self.left + x] = base[row * self.width];
                }
                col.visible_from = h;
                continue;
            }
            // The waveform belongs to a logical bar. Only the cap, tint
            // and pixel coverage vary between columns in that bar.
            if col.seed != last_bar {
                beat = bar_shape(col, t, drive);
                last_bar = col.seed;
            }
            let top_y = beat.top + col.cap;
            let tick_y = beat.tick + col.cap;
            let high = if beat.tick_gain > 0 {
                top_y.min(tick_y)
            } else {
                top_y
            };
            let low = high - (1.8 + 40. / h as f32);
            let visible = ((low * density - 0.5).floor().max(1.) as usize).min(h);
            let start = visible.min(col.visible_from);
            col.visible_from = visible;
            let top = Sampler::new(0, h, top_y, 1.);
            let tick = Sampler::new(1, h, tick_y, 1.);
            for row in start..h {
                let fg = base[row * self.width];
                let a = top.at(&self.samples, row);
                let b = if beat.tick_gain == 0 {
                    0
                } else {
                    (tick.at(&self.samples, row) * beat.tick_gain + 128) >> 8
                };
                pixels[(self.top + row) * stride + self.left + x] = if a + b == 0 {
                    fg
                } else {
                    behind(fg, col_gain, col.tint, a, b)
                };
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn spec(art: R, style: Effect, light: bool) -> EffectSpec<'static> {
        EffectSpec::new(art, style, 0x68dcff, light)
    }

    #[test]
    fn breathing_uses_the_tracks_shared_image_and_releases_it_with_the_layer() {
        let mut s = Surface::new(220, 40, 120).unwrap();
        s.clear(0);
        let art = Arc::new([50, 120, 240, 255u8].repeat(80 * 80));
        let weak = Arc::downgrade(&art);
        let mut config = spec(R(4, 3, 34, 34), Effect::Prism, false);
        config.art_image = Some(&art);
        s.prepare_effect(config, Some(&art));
        assert_eq!(Arc::strong_count(&art), 2);
        drop(art);
        s.play_effect(37);
        assert!(weak.upgrade().is_some());
        s.clear(0);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn adjacent_players_match_independent_frames_and_leave_the_paused_slot_alone() {
        for dpi in [96, 120, 144, 192] {
            let mut strip = Surface::new(356, 48, dpi).unwrap();
            strip.clear(0);
            let mut expected = vec![0; strip.pixels().len()];
            let (w, _) = strip.size();
            for (x, width, style, offset) in [
                (4, 176, Effect::Silk, 0),
                (212, 56, Effect::Rhythm, 19),
                (268, 84, Effect::Prism, u32::MAX),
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
                    if y == 0 || (style != Effect::Rhythm && y == sh - 1) {
                        assert!(row.iter().all(|&p| p == 0));
                    } else if style == Effect::Rhythm && y == sh - 1 {
                        assert!(row.iter().any(|&p| p != 0));
                    }
                    let start = (r.top as usize + y) * w + r.left as usize;
                    expected[start..start + sw].copy_from_slice(row);
                }
            }
            for area in [R(-16, 0, 8, 40), R(350, 8, -8, 40), R(0, 0, 12, 0)] {
                strip.prepare_effect_in(area, spec(R::default(), Effect::Prism, true), None, 1);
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
            for style in [Effect::Silk, Effect::Rhythm, Effect::Prism] {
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

    #[test]
    fn play_effect_levels_maps_by_prepared_layer_and_falls_back_cleanly() {
        let dpi = 96;
        let mut strip = Surface::new(356, 48, dpi).unwrap();
        strip.clear(0);
        let slots = [
            (4, 112, Effect::Rhythm, 7, Some(0u8)),
            (132, 108, Effect::Silk, 23, None),
            (248, 104, Effect::Prism, 91, Some(100)),
        ];
        // Rejected off-screen area before valid layers must not shift prepared layer offsets.
        strip.prepare_effect_in(
            R(-20, 0, 8, 40),
            spec(R::default(), Effect::Silk, false),
            None,
            3,
        );
        let mut expected = vec![0u32; strip.pixels().len()];
        let (w, _) = strip.size();
        for (x, width, style, offset, level) in slots {
            let area = R(x, 4, width, 36);
            strip.prepare_effect_in(area, spec(R(x + 4, 8, 28, 28), style, false), None, offset);
            let mut single = Surface::new(width, 36, dpi).unwrap();
            single.clear(0);
            single.prepare_effect(spec(R(4, 4, 28, 28), style, false), None);
            match level {
                Some(v) => single.play_effect_levels(43 + offset, &[Some(v)]),
                None => single.play_effect(43 + offset),
            }
            let r = area.scaled(dpi);
            let (sw, _) = single.size();
            for (y, row) in single.pixels().chunks_exact(sw).enumerate() {
                let start = (r.top as usize + y) * w + r.left as usize;
                expected[start..start + sw].copy_from_slice(row);
            }
        }
        strip.play_effect_levels(11, &[Some(100), Some(0), Some(0), Some(50)]);
        strip.play_effect_levels(43, &[Some(0), None, Some(180)]);
        assert_eq!(strip.pixels(), expected);

        let mut fallback = Surface::new(160, 40, dpi).unwrap();
        fallback.clear(0);
        fallback.prepare_effect(spec(R(4, 4, 32, 32), Effect::Prism, false), None);
        fallback.play_effect(29);
        let by_default = fallback.pixels().to_vec();
        fallback.play_effect_levels(29, &[]);
        assert_eq!(fallback.pixels(), by_default);
        fallback.play_effect_levels(29, &[None]);
        assert_eq!(fallback.pixels(), by_default);
    }

    #[test]
    fn smooth_peak_levels_scale_from_calm_zero_to_pronounced_high_in_all_styles() {
        let mut s = Surface::new(240, 40, 96).unwrap();
        for light in [false, true] {
            for style in [Effect::Rhythm, Effect::Silk, Effect::Prism] {
                s.clear(0);
                s.prepare_effect(spec(R(3, 3, 34, 34), style, light), None);
                let mut measure = |lvl: u8| {
                    let mut energy = 0u64;
                    let mut max_alpha = 0u32;
                    let mut active_rows = 0usize;
                    for frame in [0, 17, 46, 83] {
                        s.play_effect_levels(frame, &[Some(lvl)]);
                        assert!(s.pixels()[..240].iter().all(|&p| p == 0));
                        if style != Effect::Rhythm {
                            assert!(s.pixels()[240 * 39..].iter().all(|&p| p == 0));
                        } else if lvl >= 45 {
                            assert!(s.pixels()[240 * 39..].iter().any(|&p| p >> 24 >= 12));
                        }
                        for (row_idx, row) in s.pixels().chunks_exact(240).enumerate() {
                            if row.iter().any(|&p| p >> 24 >= 12) {
                                active_rows += 1;
                            }
                            let _ = row_idx;
                        }
                        for &p in s.pixels() {
                            let a = p >> 24;
                            energy += u64::from(a);
                            max_alpha = max_alpha.max(a);
                        }
                    }
                    (energy, max_alpha, active_rows)
                };
                let (e0, a0, rows0) = measure(0);
                let (e45, _, rows45) = measure(45);
                let (e100, a100, rows100) = measure(100);
                assert!(
                    e0 > 0 && a0 <= 38,
                    "{style:?} light={light}: e0={e0}, a0={a0}"
                );
                assert!(e45 > e0 * 2, "{style:?} light={light}: e45={e45}, e0={e0}");
                assert!(
                    e100 > e45 && e100 >= e0 * 5,
                    "{style:?} light={light}: e100={e100}, e45={e45}, e0={e0}"
                );
                assert!(
                    rows100 > rows45 && rows45 > rows0,
                    "{style:?} light={light}: rows {rows0} -> {rows45} -> {rows100}"
                );
                assert!(a100 <= 72, "{style:?} light={light}: a100={a100}");
            }
        }
    }

    #[test]
    fn foreground_glyphs_and_premultiplied_channels_stay_valid_across_level_swings() {
        let mut s = Surface::new(200, 40, 120).unwrap();
        let (w, h) = s.size();
        {
            let dst = s.buf();
            for y in 0..h {
                for x in 0..w {
                    dst[y * w + x] = match (x + y) % 11 {
                        0 => 0xffffffff,
                        1 => 0x80405060,
                        2 => 0x20081014,
                        _ => 0,
                    };
                }
            }
        }
        let baseline = s.pixels().to_vec();
        for style in [Effect::Rhythm, Effect::Silk, Effect::Prism] {
            s.buf().copy_from_slice(&baseline);
            s.prepare_effect(spec(R(4, 4, 28, 28), style, false), None);
            for (frame, lvl) in [(5, Some(100)), (38, Some(0)), (77, None), (113, Some(0))] {
                s.play_effect_levels(frame, &[lvl]);
                for (&orig, &px) in baseline.iter().zip(s.pixels()) {
                    let [b, g, r, a] = px.to_le_bytes();
                    assert!(
                        r <= a && g <= a && b <= a,
                        "{style:?}: invalid premul {px:#010x}"
                    );
                    if orig >> 24 == 255 {
                        assert_eq!(px, orig);
                    }
                    if px == orig {
                        continue;
                    }
                    assert!(a >= (orig >> 24) as u8);
                }
            }
        }
    }

    #[test]
    fn rhythm_columns_remain_distinct_rounded_bars_with_asymmetric_clusters() {
        let mut s = Surface::new(240, 40, 96).unwrap();
        s.clear(0);
        s.prepare_effect(spec(R(3, 3, 34, 34), Effect::Rhythm, false), None);
        s.play_effect(14);
        let col_peaks: Vec<u32> = (60..212)
            .map(|x| {
                s.pixels()[x..]
                    .iter()
                    .step_by(240)
                    .map(|p| p >> 24)
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let separated_gaps = col_peaks.iter().filter(|&&a| a <= 18).count();
        let crisp_cores = col_peaks.iter().filter(|&&a| a > 51).count();
        assert!(
            separated_gaps >= 28,
            "expected distinct bar gaps, got {separated_gaps}"
        );
        assert!(
            crisp_cores >= 56,
            "expected crisp bar cores, got {crisp_cores}"
        );

        // Grounded upward columns put substantially more luminous weight below midline than near top,
        // and bar tops vary organically across clusters rather than sitting at one flat height.
        let upper_energy: u64 = s.pixels()[240..240 * 14]
            .iter()
            .map(|p| u64::from(p >> 24))
            .sum();
        let lower_energy: u64 = s.pixels()[240 * 20..240 * 36]
            .iter()
            .map(|p| u64::from(p >> 24))
            .sum();
        assert!(
            lower_energy > upper_energy * 3 / 2,
            "upper={upper_energy}, lower={lower_energy}"
        );

        let bar_tops: Vec<usize> = (60..212)
            .step_by(4)
            .filter_map(|x| {
                (0..4)
                    .map(|dx| x + dx)
                    .filter_map(|cx| (1..39).find(|&y| s.pixels()[y * 240 + cx] >> 24 > 36))
                    .min()
            })
            .collect();
        let min_top = *bar_tops.iter().min().unwrap();
        let max_top = *bar_tops.iter().max().unwrap();
        assert!(
            max_top >= min_top + 6,
            "flat bar tops: {min_top}..={max_top}"
        );
    }

    #[test]
    fn mid_level_96dpi_peach_cover_keeps_perceptible_area_crests_and_distinct_flows() {
        let mut peach_cover = [148u8, 182, 248, 255].repeat(360);
        peach_cover.extend([24u8, 18, 112, 255].repeat(240));
        let luma = |px: u32| {
            let [b, g, r, _] = px.to_le_bytes().map(u32::from);
            (54 * r + 183 * g + 19 * b) / 256
        };

        let mut s = Surface::new(240, 40, 96).unwrap();
        let mut silk_frame = Vec::new();
        let mut prism_frame = Vec::new();
        for style in [Effect::Silk, Effect::Rhythm, Effect::Prism] {
            s.clear(0);
            s.prepare_effect(spec(R(3, 3, 34, 34), style, false), Some(&peach_cover));
            s.play_effect_levels(24, &[Some(30)]);

            let buf = s.pixels();
            let area = buf.iter().filter(|&&p| luma(p) >= 16).count();
            let has_luma =
                |x: usize, min: u32| buf[x..].iter().step_by(240).any(|&p| luma(p) >= min);
            let crest_cols = (58..218).filter(|&x| has_luma(x, 30)).count();
            let red_crest_cols = (58..118).filter(|&x| has_luma(x, 28)).count();

            assert!(area >= 420, "{style:?}: perceptible area={area}");
            assert!(crest_cols >= 48, "{style:?}: crest_cols={crest_cols}");
            assert!(
                red_crest_cols >= 16,
                "{style:?}: red_crest_cols={red_crest_cols}"
            );

            if style == Effect::Silk {
                silk_frame = buf.to_vec();
            } else if style == Effect::Prism {
                prism_frame = buf.to_vec();
            }
        }
        let diverged = silk_frame
            .iter()
            .zip(&prism_frame)
            .filter(|&(&a, &b)| (a >> 24).abs_diff(b >> 24) >= 14)
            .count();
        assert!(
            diverged >= 520,
            "silk/prism mid-level divergence={diverged}"
        );
    }

    #[test]
    fn silk_and_prism_have_wide_smooth_top_and_bottom_vertical_fade() {
        let mut s = Surface::new(240, 40, 96).unwrap();
        for light in [false, true] {
            for style in [Effect::Silk, Effect::Prism] {
                s.clear(0);
                s.prepare_effect(spec(R(3, 3, 34, 34), style, light), None);
                let mut row_max = [0u32; 40];
                for frame in (0..120).step_by(6) {
                    s.play_effect_levels(frame, &[Some(100)]);
                    let buf = s.pixels();
                    for (y, slot) in row_max.iter_mut().enumerate() {
                        let m = buf[y * 240 + 48..y * 240 + 220]
                            .iter()
                            .map(|&p| p >> 24)
                            .max()
                            .unwrap_or(0);
                        *slot = (*slot).max(m);
                    }
                }
                assert_eq!(row_max[0], 0, "{style:?} top edge");
                assert_eq!(row_max[39], 0, "{style:?} bottom edge");
                assert!(
                    row_max[1] <= 4 && row_max[38] <= 4,
                    "{style:?} near edge: {row_max:?}"
                );
                let mid = row_max[18..=21].iter().copied().max().unwrap();
                assert!(mid >= 56, "{style:?} light={light} mid={mid}");
                assert!(
                    row_max[5] * 100 <= mid * 35 && row_max[34] * 100 <= mid * 35,
                    "{style:?} light={light}: row5={} row34={} mid={mid}",
                    row_max[5],
                    row_max[34]
                );
            }
        }
    }

    #[test]
    fn player_fades_are_exact_reversible_and_ignore_empty_neighbor_slots() {
        let cover = Arc::new([212u8, 118, 52, 255].repeat(80 * 80));
        for dpi in [96, 144, 192] {
            for style in [Effect::Silk, Effect::Prism, Effect::Rhythm] {
                let mut s = Surface::new(214, 40, dpi).unwrap();
                s.clear(0);
                let art = R(3, 3, 34, 34);
                let progress = R(5, 37, 30, 2);
                s.art(art, &cover);
                s.fill(progress, 1, 0xf1edfc);
                s.mark(R(148, 9, 22, 22), super::super::Mark::Headphones, 0xededed);
                let base = s.pixels().to_vec();
                let mut spec = EffectSpec::new(art, style, 0x68dcff, false);
                spec.art_image = Some(&cover);
                spec.protect[0] = Some(progress);
                s.prepare_player_effect(2, R(0, 0, 214, 40), spec, Some(&cover), 37);
                let levels = [Some(0), None, Some(93)];
                s.mix_player_effects(17, &levels, &[0, 0, 255]);
                let active = s.pixels().to_vec();
                assert!(active != base);
                for a in [182, 63, 139, 0, 1, 214, 255] {
                    s.mix_player_effects(17, &levels, &[255, 0, a]);
                    for (&pixel, (&rest, &full)) in s.pixels().iter().zip(base.iter().zip(&active))
                    {
                        assert_eq!(pixel, mix(rest, full, a), "{style:?}, {dpi} dpi, alpha {a}");
                        if a == 0 {
                            assert_eq!(pixel, rest);
                        }
                        if a == 255 {
                            assert_eq!(pixel, full);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn all_three_effects_breathe_cover_in_rhythm_without_comet_rim() {
        let cover_bgra = Arc::new([120u8, 175, 245, 255].repeat(80 * 80));
        let art = R(3, 3, 34, 34);
        let progress = R(5, 37, 30, 2);
        let styles = [Effect::Silk, Effect::Prism, Effect::Rhythm];

        let mut cover_snapshots: Vec<Vec<u32>> = Vec::new();
        for style in styles {
            let mut s = Surface::new(240, 40, 96).unwrap();
            s.clear(0);
            s.art(art, &cover_bgra);
            s.fill(progress, 1, 0xffffff);
            let mut spec = EffectSpec::new(art, style, 0x68dcff, false);
            spec.art_image = Some(&cover_bgra);
            spec.protect = [Some(progress), None];
            s.prepare_effect(spec, Some(&cover_bgra));

            // Silence (`Some(0)`): cover stays completely steady across frames (no spinning comet or glare).
            s.play_effect_levels(0, &[Some(0)]);
            let cover_slice = |buf: &[u32], max_x: usize| -> Vec<u32> {
                (0..40)
                    .flat_map(|y| buf[y * 240..y * 240 + max_x].iter().copied())
                    .collect()
            };
            let silent0 = cover_slice(s.pixels(), 35);
            for frame in [29, 73] {
                s.play_effect_levels(frame, &[Some(0)]);
                assert_eq!(
                    cover_slice(s.pixels(), 35),
                    silent0,
                    "{style:?}: cover moved at silence on frame {frame}"
                );
            }

            // Rhythm response: cover + aura alpha energy increases monotonically with audio peak.
            let cover_energy = |buf: &[u32]| -> u64 {
                (1..39)
                    .flat_map(|y| buf[y * 240..y * 240 + 37].iter())
                    .map(|&p| u64::from(p >> 24))
                    .sum()
            };
            s.play_effect_levels(18, &[Some(0)]);
            let e0 = cover_energy(s.pixels());
            s.play_effect_levels(18, &[Some(50)]);
            let e50 = cover_energy(s.pixels());
            s.play_effect_levels(18, &[Some(100)]);
            let e100 = cover_energy(s.pixels());
            assert!(
                e50 > e0 && e100 > e50,
                "{style:?}: expected monotonic cover breath energy {e0} < {e50} < {e100}"
            );

            // Capture cover pixels left of `art.right - 2` at (frame=18, level=100) for cross-style identity.
            cover_snapshots.push(cover_slice(s.pixels(), 35));

            // Top border stays clear; Silk/Prism leave bottom row clear while Rhythm grounds flush.
            assert!(s.pixels()[..240].iter().all(|&p| p == 0));
            if style == Effect::Rhythm {
                assert!(s.pixels()[240 * 39..240 * 39 + 37].iter().all(|&p| p == 0));
                assert!(s.pixels()[240 * 39 + 37..].iter().any(|&p| p >> 24 >= 12));
            } else {
                assert!(s.pixels()[240 * 39..].iter().all(|&p| p == 0));
            }
            assert_eq!(s.pixels()[37 * 240 + 18], 0xffffffff);

            // Shrinking back from peak 100 to 0 leaves zero ghost trail in overlap zone.
            s.play_effect_levels(45, &[Some(0)]);
            let after_decay = s.pixels().to_vec();
            let mut fresh = Surface::new(240, 40, 96).unwrap();
            fresh.clear(0);
            fresh.art(art, &cover_bgra);
            fresh.fill(progress, 1, 0xffffff);
            let mut fresh_spec = EffectSpec::new(art, style, 0x68dcff, false);
            fresh_spec.art_image = Some(&cover_bgra);
            fresh_spec.protect = [Some(progress), None];
            fresh.prepare_effect(fresh_spec, Some(&cover_bgra));
            fresh.play_effect_levels(45, &[Some(0)]);
            assert_eq!(
                after_decay,
                fresh.pixels(),
                "{style:?}: stale overlap pixels after peak decay"
            );

            // Seamless loop when level is None.
            s.play_effect_levels(0, &[None]);
            let loop_start = s.pixels().to_vec();
            s.play_effect_levels(120, &[None]);
            assert_eq!(s.pixels(), loop_start, "{style:?}: loop seam mismatch");
        }

        // All four effects render the exact same clean breathing cover (no Prism comet rim).
        for (idx, style) in styles.iter().enumerate().skip(1) {
            assert_eq!(
                cover_snapshots[idx], cover_snapshots[0],
                "{style:?} cover diverged from Silk"
            );
        }

        // `freeze_cover_interior = true` preserves the temporary volume overlay inside the cover.
        let mut s = Surface::new(240, 40, 96).unwrap();
        s.clear(0);
        s.fill(art, 6, 0x224466);
        let mut frozen = EffectSpec::new(art, Effect::Prism, 0x68dcff, false);
        frozen.art_image = Some(&cover_bgra);
        frozen.freeze_cover_interior = true;
        s.prepare_effect(frozen, Some(&cover_bgra));
        s.play_effect_levels(24, &[Some(100)]);
        assert_eq!(s.pixels()[20 * 240 + 20], 0xff224466);
    }
}
