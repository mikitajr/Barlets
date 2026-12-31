//! Round tapered LED matrix backdrop with a traveling aurora equalizer.
use super::{Color, LOOP, Layer, behind, blend, color_at, contrast, smooth};

const ROWS: usize = 6;
const SLOTS: usize = 3;
const BAR: f32 = 12.6;
const CENTERS: [f32; SLOTS] = [1.6, 5.2, 9.0];
const STAGGER: [f32; SLOTS] = [0., 0.44, 0.20];
const SYNC: [f32; SLOTS] = [0., 0.37, 0.71];

fn decay_pulse(phase: f32) -> f32 {
    let u = phase.rem_euclid(1.);
    if u < 0.16 {
        smooth(u / 0.16)
    } else {
        let d = 1. - (u - 0.16) / 0.84;
        d * d * (0.55 + 0.45 * d)
    }
}

impl Layer {
    /// Precompute DPI-aligned syncopated dot columns and per-slot row geometry.
    pub(super) fn init_dots(&mut self, colors: [Color; 3], light: bool, scale: f32) {
        let h = self.height;
        let width = self.columns.len();
        self.samples.clear();
        if h <= 2 || width == 0 {
            return;
        }
        self.samples.reserve(2 * SLOTS * h + width);
        let h_dip = h as f32 * scale;
        let margin = (h_dip * 0.12).max(scale * 1.5);
        let pitch = (h_dip - 2. * margin).max(scale) / 5.44;
        let radius = (pitch * 0.325).clamp(0.01, 1.74);
        for &stagger in &STAGGER {
            let base_y = h_dip - margin - stagger * pitch;
            for row in 0..h {
                if row == 0 || row + 1 >= h {
                    self.samples.extend_from_slice(&[255, 255]);
                    continue;
                }
                let y = (row as f32 + 0.5) * scale;
                let idx = ((base_y - y) / pitch).round() as i32;
                if (0..ROWS as i32).contains(&idx) {
                    let dy = (y - (base_y - idx as f32 * pitch)).abs();
                    if dy < radius {
                        let ratio = dy / radius;
                        let dy2 = (ratio * ratio * 255.).round().clamp(0., 254.) as u8;
                        self.samples.extend_from_slice(&[idx as u8, dy2]);
                        continue;
                    }
                }
                self.samples.extend_from_slice(&[255, 255]);
            }
        }
        let span = (width as f32 * scale).max(1.);
        let (warm_peak, warm_body, peak_mix, body_mix) = if light {
            (0x9e430c, 0x7a4b2a, 0.34, 0.16)
        } else {
            (0xffe0a8, 0xffcba4, 0.38, 0.24)
        };
        let mut cached = (-1f32, [0; 2]);
        for (i, col) in self.columns.iter_mut().enumerate() {
            let x = (i as f32 + 0.5) * scale;
            let bar = (x / BAR).floor();
            let local = x - bar * BAR;
            let (slot, center_x) = if local < 3.4 {
                (0usize, bar * BAR + CENTERS[0])
            } else if local < 7.1 {
                (1, bar * BAR + CENTERS[1])
            } else if local < 11.6 {
                (2, bar * BAR + CENTERS[2])
            } else {
                (0, (bar + 1.) * BAR + CENTERS[0])
            };
            let dx = (x - center_x).abs();
            col.visible = 0..0;
            if dx >= radius {
                col.gain = 0;
                col.cap = 1.;
                self.samples.push(0);
                continue;
            }
            if (center_x - cached.0).abs() > 0.01 {
                let pos = (center_x / span).clamp(0., 1.);
                let near = color_at(colors, 1. - 0.35 * pos);
                let far = color_at(colors, 0.12 + 0.72 * pos);
                cached = (
                    center_x,
                    [
                        contrast(blend(near, warm_peak, peak_mix), light),
                        contrast(blend(far, warm_body, body_mix), light),
                    ],
                );
            }
            let ratio = dx / radius;
            col.cap = ratio * ratio;
            col.phase = center_x;
            col.tint = cached.1;
            self.samples.push(slot as u8);
        }
    }

    /// Render the LED dot matrix for one frame without heap allocations.
    pub(super) fn draw_dots(
        &mut self,
        pixels: &mut [u32],
        stride: usize,
        frame: u32,
        level: Option<u8>,
    ) {
        let h = self.height;
        let width = self.columns.len();
        let lut_len = 2 * SLOTS * h;
        if h <= 2 || self.samples.len() < lut_len + width {
            return;
        }
        let step = ((frame % LOOP) + (self.offset % LOOP)) % LOOP;
        let turn = step as f32 / LOOP as f32;
        let t = std::f32::consts::TAU * turn;
        let meter = level.map(|v| f32::from(v.min(100)) * 0.01);
        for (x, col) in self.columns.iter_mut().enumerate() {
            if col.gain < 128 {
                continue;
            }
            let slot = usize::from(self.samples[lut_len + x]).min(SLOTS - 1);
            let sync = SYNC[slot];
            let cx = col.phase;
            let drift = 0.5 + 0.5 * (cx * 0.048 - t).sin();
            let cross = 0.5 + 0.5 * (cx * 0.083 + 2. * t + 1.1).sin();
            let beat_a = decay_pulse(cx * 0.021 - 2. * turn + sync);
            let beat_b = decay_pulse(cx * 0.053 + 3. * turn + sync * 1.7);
            let eq = 0.40 * drift + 0.38 * beat_a + 0.22 * beat_b;
            let wave = 0.08 + 0.72 * drift + 0.24 * cross;
            let (energy, floor, crest, crown, trail_gain, spark_gain) = match meter {
                None => {
                    let floor = wave * 0.78;
                    let crest = (floor + 1.80 + 2.45 * eq).min(4.82);
                    (0.88 + 0.05 * beat_a, floor, crest, 1.26, 0.56, 0.42)
                }
                Some(norm) => {
                    let s = norm.sqrt();
                    let lift = s * (1.44 - 0.44 * s);
                    let shaped = 0.62 * s + 0.38 * norm;
                    let floor = wave * shaped * (0.28 + 0.44 * shaped);
                    let span = (1.85 + 2.75 * eq) * shaped + 0.65 * eq * (1. - shaped);
                    let crest = (floor + 0.40 + span).min(5.);
                    (
                        0.24 + 0.76 * lift,
                        floor,
                        crest,
                        0.95 + 0.57 * lift,
                        0.18 + 0.48 * lift,
                        0.76 * shaped * shaped,
                    )
                }
            };
            let spark_row = 1.2 + 3.5 * cross;
            let span_y = (crest - floor).max(0.8);
            let mut dots = [(0f32, 0f32); ROWS];
            for (k, dot) in dots.iter_mut().enumerate() {
                let kf = k as f32;
                let dc = kf - crest;
                let ds = kf - spark_row;
                let crest_glow = smooth(1. - (dc * dc) / crown);
                let spark = spark_gain * beat_b * smooth(1. - (ds * ds) / 0.82);
                let peak = (energy * crest_glow.max(spark)).clamp(0., 1.);
                let rise = ((kf - floor) / span_y).clamp(0., 1.);
                let shimmer = 0.90 + 0.10 * (cx * 0.07 + 2. * t + kf * 0.9).sin();
                let low = smooth((kf - floor + 0.55) / 0.95);
                let high = smooth((crest - kf + 0.30) / 1.05);
                let body = trail_gain * low * high * (0.74 + 0.26 * rise) * shimmer;
                *dot = (peak, body.clamp(0., 0.68));
            }
            let row_lut = &self.samples[slot * 2 * h..(slot + 1) * 2 * h];
            let base = &self.foreground[x * h..(x + 1) * h];
            let prev = col.visible.clone();
            let mut lit_start = usize::MAX;
            let mut lit_end = 0usize;
            for row in 1..h - 1 {
                let fg = base[row];
                if fg >> 24 == 255 {
                    continue;
                }
                let idx = usize::from(row_lut[row * 2]);
                if idx >= ROWS {
                    continue;
                }
                let (peak, body) = dots[idx];
                let u = 1. - col.cap - f32::from(row_lut[row * 2 + 1]) * (1. / 255.);
                let (a, b) = if u > 0. && (peak > 0.0019 || body > 0.0019) {
                    let s = u * u * (3. - 2. * u);
                    let lens = s * (2. - s);
                    (
                        (peak * lens * 255.).round() as u32,
                        (body * lens * 255.).round() as u32,
                    )
                } else {
                    (0, 0)
                };
                if a + b > 0 {
                    pixels[(self.top + row) * stride + self.left + x] =
                        behind(fg, col.gain.into(), col.tint, a, b);
                    lit_start = lit_start.min(row);
                    lit_end = row + 1;
                } else if prev.contains(&row) {
                    pixels[(self.top + row) * stride + self.left + x] = fg;
                }
            }
            col.visible = if lit_end == 0 {
                0..0
            } else {
                lit_start..lit_end
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Effect, EffectSpec, R, Surface};

    fn dots_spec(art: R, light: bool) -> EffectSpec {
        EffectSpec {
            art,
            style: Effect::Dots,
            accent: 0x68dcff,
            light,
        }
    }

    fn alpha_sum(pixels: &[u32]) -> u64 {
        pixels.iter().map(|&p| u64::from(p >> 24)).sum()
    }

    #[test]
    fn calm_demo_and_saturated_peaks_scale_visibility_and_clamp_cleanly() {
        for dpi in [96, 144, 192] {
            for light in [false, true] {
                let cap = if light { 68 } else { 72 };
                let mut s = Surface::new(240, 40, dpi).unwrap();
                let (w, h) = s.size();
                s.clear(0);
                s.prepare_effect(dots_spec(R(3, 3, 34, 34), light), None);
                for frame in (0..120).step_by(15) {
                    s.play_effect(frame);
                    let legacy = s.pixels().to_vec();
                    s.play_effect_levels(frame, &[None]);
                    assert_eq!(s.pixels(), legacy);
                    let demo_sum = alpha_sum(s.pixels());
                    let demo_peaks = s.pixels().iter().filter(|&&p| p >> 24 > 51).count();

                    s.play_effect_levels(frame, &[Some(0)]);
                    let calm_sum = alpha_sum(s.pixels());
                    assert!(calm_sum > 0 && calm_sum < demo_sum);
                    assert!(s.pixels().iter().all(|&p| p >> 24 <= 36));

                    s.play_effect_levels(frame, &[Some(100)]);
                    let full = s.pixels().to_vec();
                    let full_sum = alpha_sum(&full);
                    let full_peaks = full.iter().filter(|&&p| p >> 24 > 51).count();
                    assert!(demo_sum < full_sum);
                    assert!(demo_peaks < full_peaks && full_peaks < w * h / 10);
                    for &p in &full {
                        let a = p >> 24;
                        assert!(a <= cap);
                        assert!([0, 8, 16].iter().all(|shift| (p >> shift) & 255 <= a));
                    }
                    if dpi == 96 {
                        let visible = (58..218)
                            .filter(|&x| full[x..].iter().step_by(w).any(|&p| p >> 24 > 51))
                            .count();
                        assert!(visible >= 60, "light={light}, frame={frame}: {visible}");
                    }

                    s.play_effect_levels(frame, &[Some(255)]);
                    assert_eq!(s.pixels(), full);
                }

                if dpi == 96 {
                    s.play_effect_levels(24, &[Some(100)]);
                    let buf = s.pixels();
                    let separated_cols = (60..210)
                        .filter(|&x| {
                            let mut lit = 0usize;
                            let mut gaps = 0usize;
                            let mut prev_lit = false;
                            for y in 1..h - 1 {
                                let on = buf[y * w + x] >> 24 > 8;
                                if on && !prev_lit {
                                    lit += 1;
                                } else if !on && prev_lit {
                                    gaps += 1;
                                }
                                prev_lit = on;
                            }
                            lit >= 2 && gaps >= 2
                        })
                        .count();
                    assert!(separated_cols >= 20);
                    let separated_rows = (4..h - 4)
                        .filter(|&y| {
                            let row = &buf[y * w + 60..y * w + 210];
                            row.iter().any(|&p| p >> 24 > 24) && row.iter().any(|&p| p >> 24 == 0)
                        })
                        .count();
                    assert!(separated_rows >= 12);
                }
            }
        }
    }

    #[test]
    fn old_peaks_clear_on_decay_and_preserve_cover_edges_opaque_ink_and_loop() {
        for dpi in [96, 120, 192] {
            let art = R(4, 4, 30, 30);
            let paint_static = |s: &mut Surface| {
                s.clear(0);
                s.fill(art, 6, 0xd9483b);
                s.fill(R(52, 8, 48, 22), 7, 0xf2f4f8);
                s.fill(R(118, 12, 56, 16), 8, 0x8a94a6);
            };

            let mut s = Surface::new(220, 40, dpi).unwrap();
            paint_static(&mut s);
            let still = s.pixels().to_vec();
            let (w, h) = s.size();
            let left = art.scaled(dpi).right as usize;
            s.prepare_effect(dots_spec(art, false), None);

            s.play_effect_levels(0, &[Some(100)]);
            let start = s.pixels().to_vec();
            s.play_effect_levels(19, &[Some(250)]);
            s.play_effect_levels(45, &[Some(0)]);

            let mut fresh = Surface::new(220, 40, dpi).unwrap();
            paint_static(&mut fresh);
            fresh.prepare_effect(dots_spec(art, false), None);
            fresh.play_effect_levels(45, &[Some(0)]);
            assert_eq!(s.pixels(), fresh.pixels(), "stale peak at {dpi} dpi");

            for (i, &p) in s.pixels().iter().enumerate() {
                let x = i % w;
                let y = i / w;
                if x < left || y == 0 || y == h - 1 || still[i] >> 24 == 255 {
                    assert_eq!(p, still[i]);
                }
            }

            for frame in [63, 119, 120] {
                s.play_effect_levels(frame, &[Some(100)]);
            }
            assert_eq!(s.pixels(), start, "loop seam at {dpi} dpi");
        }
    }

    #[test]
    fn grouped_layers_consume_peaks_in_layer_order_without_bleed() {
        for dpi in [96, 120, 144, 192] {
            let mut strip = Surface::new(320, 44, dpi).unwrap();
            strip.clear(0);
            let mut expected = vec![0; strip.pixels().len()];
            let (w, _) = strip.size();
            let cases = [(6, 128, 73u32, Some(0u8)), (176, 136, 19, Some(220))];
            for (x, width, offset, level) in cases {
                let area = R(x, 4, width, 36);
                strip.prepare_effect_in(area, dots_spec(R(x + 4, 8, 28, 28), false), None, offset);
                let mut single = Surface::new(width, 36, dpi).unwrap();
                single.clear(0);
                single.prepare_effect(dots_spec(R(4, 4, 28, 28), false), None);
                single.play_effect_levels(29 + offset % 120, &[level]);
                let r = area.scaled(dpi);
                let (sw, sh) = single.size();
                for (y, row) in single.pixels().chunks_exact(sw).enumerate() {
                    if y == 0 || y == sh - 1 {
                        assert!(row.iter().all(|&p| p == 0));
                    }
                    let start = (r.top as usize + y) * w + r.left as usize;
                    expected[start..start + sw].copy_from_slice(row);
                }
            }
            strip.play_effect_levels(91, &[Some(100), Some(0)]);
            strip.play_effect_levels(29, &[cases[0].3, cases[1].3]);
            assert_eq!(strip.pixels(), expected, "layer mismatch at {dpi} dpi");
        }
    }
}
