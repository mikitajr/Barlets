//! Silk (2D warped silk clouds) and Prism (diagonal glass caustics) backdrops with
//! wide C1 top/bottom vertical fade, plus shared rhythm-driven album cover breathing
//! used across all three player effects. All LUTs and per-layer geometry are prepared
//! once; frame updates allocate nothing.
use super::super::cover::{self, COVER_SIDE, Row, Sample, Tap};
use super::{Color, LOOP, R, blend, color_at, contrast, drive_for, smooth, strike};
use crate::model::Effect;
use std::{
    f32::consts::{PI, TAU},
    sync::{Arc, OnceLock},
};

const EXP_MAX: f32 = 6.0;
const EXP_LEN: usize = 256;
// Preserve the previous 160-row warp table's last guard row, including
// the unwarped fallback on very tall taskbars.
const WARP_END: usize = 159;

struct Luts {
    /// `exp(-x)` for `x in [0, EXP_MAX]`, scaled to `0..=256`.
    exp: [u16; EXP_LEN],
    /// `sin(2*pi*i/256)` in `[-1.0, 1.0]`.
    sin: [f32; 256],
    /// `(0.5 + 0.5 * sin(2*pi*i/256))^2.15` scaled to `0..=256`.
    ray1: [u16; 256],
    /// `(0.5 + 0.5 * sin(2*pi*i/256))^2.55` scaled to `0..=256`.
    ray2: [u16; 256],
    mix: [u8; 256],
}

fn luts() -> &'static Luts {
    static LUTS: OnceLock<Luts> = OnceLock::new();
    LUTS.get_or_init(|| {
        let mut exp = [0u16; EXP_LEN];
        for (i, slot) in exp.iter_mut().enumerate() {
            let x = i as f32 * EXP_MAX / (EXP_LEN - 1) as f32;
            *slot = ((-x).exp() * 256.0).round() as u16;
        }
        // Index 255 starts at exactly EXP_MAX. Clamp the tail to this zero.
        exp[255] = 0;
        let mut sin = [0f32; 256];
        let mut ray1 = [0u16; 256];
        let mut ray2 = [0u16; 256];
        for i in 0..256 {
            let angle = TAU * i as f32 / 256.0;
            let s = angle.sin();
            sin[i] = s;
            let w = 0.5 + 0.5 * s;
            ray1[i] = (w.powf(2.15) * 256.0).round() as u16;
            ray2[i] = (w.powf(2.55) * 256.0).round() as u16;
        }
        Luts {
            exp,
            sin,
            ray1,
            ray2,
            mix: ray2.map(|v| ((v as f32 / 256.) * 0.58 * 256.) as u8),
        }
    })
}

#[inline(always)]
fn exp_lut(l: &Luts, x: f32) -> u32 {
    debug_assert!(x >= 0.0);
    let index = ((x * (255.0 / EXP_MAX)) as i32).min(255) as u8;
    u32::from(l.exp[usize::from(index)])
}

#[inline(always)]
fn phase_idx(radians: f32) -> usize {
    debug_assert!(radians >= 0.0);
    ((radians * (256.0 / TAU)) as i32 & 255) as usize
}

/// Signed distance in DIP from `(px, py)` to rounded box centered at `(cx, cy)`
/// with half-extents `(hx, hy)` and corner radius `r`.
#[inline(always)]
fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let out = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - r
}

/// Premultiplied `top` over premultiplied `bottom`.
#[inline(always)]
fn over_premul(bottom: u32, top: u32) -> u32 {
    let ta = top >> 24;
    if ta == 0 {
        return bottom;
    }
    if ta == 255 {
        return top;
    }
    let inv = 255 - ta;
    let ba = bottom >> 24;
    let oa = ta + ((ba * inv + 127) / 255);
    let r = (((top >> 16) & 255) + ((((bottom >> 16) & 255) * inv + 127) / 255)).min(oa);
    let g = (((top >> 8) & 255) + ((((bottom >> 8) & 255) * inv + 127) / 255)).min(oa);
    let b = ((top & 255) + (((bottom & 255) * inv + 127) / 255)).min(oa);
    (oa << 24) | (r << 16) | (g << 8) | b
}

/// Composite a single RGB color at `alpha` (0..=255) strictly behind premultiplied `fg`.
#[inline(always)]
fn behind_color(fg: u32, color: Color, alpha: u32) -> u32 {
    if alpha == 0 {
        return fg;
    }
    let inv_fg = 255 - (fg >> 24);
    if inv_fg == 0 {
        return fg;
    }
    let a = (alpha * inv_fg + 127) / 255;
    if a == 0 {
        return fg;
    }
    let rb = (((color & 0xff00ff) * a + 0x0080_0080) >> 8) & 0xff00ff;
    let g = (((color & 0x00ff00) * a + 0x0000_8000) >> 8) & 0x00ff00;
    fg + (a << 24) + rb + g
}

#[inline(always)]
fn premul(color: Color, alpha: u32) -> u32 {
    if alpha == 0 {
        return 0;
    }
    let a = alpha.min(255);
    let r = ((((color >> 16) & 255) * a + 127) / 255).min(a);
    let g = ((((color >> 8) & 255) * a + 127) / 255).min(a);
    let b = (((color & 255) * a + 127) / 255).min(a);
    (a << 24) | (r << 16) | (g << 8) | b
}

// The sum of three fixed-point weights fits in 10 bits. Each weighted
// channel needs at most 18 bits (255 * 768), so all three fit in a u64.
const fn spread(color: Color) -> u64 {
    let c = color as u64;
    (c & 255) | ((c & 0xff00) << 12) | ((c & 0xff0000) << 24)
}

// For a denominator n <= 768 and numerator p <= 255*n, the rounding
// error p / 2^28 is strictly below 1/n. The integer quotient is exact.
const RECIP: [u32; 769] = {
    let mut r = [0; 769];
    let mut i = 1;
    while i < r.len() {
        r[i] = (1u32 << 28).div_ceil(i as u32);
        i += 1;
    }
    r
};
#[inline(always)]
fn normalize_rgb(sum: u64, weight: u32) -> Color {
    let reciprocal = u64::from(RECIP[weight as usize]);
    let channel = |v: u64| (((v & 0x3ffff) * reciprocal) >> 28) as u32;
    channel(sum) | (channel(sum >> 20) << 8) | (channel(sum >> 40) << 16)
}

fn cover_radius_dip(w: f32, h: f32) -> f32 {
    (w.min(h) * 0.225).clamp(4.0, 14.0)
}

/// Shared rhythm-driven breathing album cover + soft pulsing outer aura used across
/// all three player effects (`Silk`, `Prism`, `Rhythm`).
pub(super) struct CoverBreath {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    bg_left: usize,
    art_columns: std::ops::Range<usize>,
    scale: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
    columns: Vec<CoverColumn>,
    y_dip: Vec<f32>,
    v_taper: Vec<f32>,
    light: bool,
    aura_color: Color,
    art_image: Option<Arc<Vec<u8>>>,
    saved_fg: Vec<u32>,
    // Clip the progress indicator and badge against the original foreground.
    protect: [Option<(usize, usize, usize, usize)>; 2],
}

impl CoverBreath {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        seg_area: super::super::RECT,
        bg_left: usize,
        art: R,
        dpi: u32,
        colors: [Color; 3],
        light: bool,
        art_image: Option<&Arc<Vec<u8>>>,
        freeze_interior: bool,
        protect: [Option<R>; 2],
        surface_pixels: &[u32],
        stride: usize,
    ) -> Option<Self> {
        let img = art_image.filter(|b| b.len() == COVER_SIDE * COVER_SIDE * 4)?;
        if art.2 <= 0 || art.3 <= 0 || seg_area.bottom <= seg_area.top + 2 {
            return None;
        }
        let art_rect = art.scaled(dpi);
        if art_rect.right <= seg_area.left
            || art_rect.left >= seg_area.right
            || art_rect.bottom <= seg_area.top
            || art_rect.top >= seg_area.bottom
        {
            return None;
        }

        let scale = 96.0 / dpi as f32;
        let seg_w = (seg_area.right - seg_area.left) as usize;
        let seg_h = (seg_area.bottom - seg_area.top) as usize;
        let h_dip = seg_h as f32 * scale;
        let span_dip = seg_w as f32 * scale;
        let pad_px = (4.5 / scale).ceil() as i32;

        let cl = (art_rect.left - pad_px).clamp(seg_area.left, seg_area.right) as usize;
        let cr = (art_rect.right + pad_px).clamp(seg_area.left, seg_area.right) as usize;
        let ct = (art_rect.top - pad_px).clamp(seg_area.top + 1, seg_area.bottom - 1) as usize;
        let cb = (art_rect.bottom + pad_px).clamp(seg_area.top + 1, seg_area.bottom - 1) as usize;
        if cr <= cl || cb <= ct {
            return None;
        }

        let cx = ((art_rect.left - seg_area.left) + (art_rect.right - seg_area.left)) as f32
            * 0.5
            * scale;
        let cy =
            ((art_rect.top - seg_area.top) + (art_rect.bottom - seg_area.top)) as f32 * 0.5 * scale;
        let half_w = (art_rect.right - art_rect.left) as f32 * 0.5 * scale;
        let half_h = (art_rect.bottom - art_rect.top) as f32 * 0.5 * scale;
        let radius = cover_radius_dip(half_w * 2.0, half_h * 2.0);

        let cw = cr - cl;
        let ch = cb - ct;
        let mut columns = Vec::with_capacity(cw);
        for col in cl..cr {
            let dip = ((col as i32 - seg_area.left) as f32 + 0.5) * scale;
            let taper = smooth((dip - 0.5) / 1.8) * smooth((span_dip - 0.5 - dip) / 1.8);
            columns.push(CoverColumn {
                dip,
                taper,
                x: Tap::default(),
            });
        }
        let mut y_dip = Vec::with_capacity(ch);
        let mut v_taper = Vec::with_capacity(ch);
        for row in ct..cb {
            let yd = ((row as i32 - seg_area.top) as f32 + 0.5) * scale;
            y_dip.push(yd);
            v_taper.push(smooth((yd - 0.8) / 4.6) * smooth((h_dip - 0.8 - yd) / 4.6));
        }

        let prot_rects: [Option<(usize, usize, usize, usize)>; 2] = protect.map(|opt| {
            opt.map(|r| {
                let rr = r.scaled(dpi);
                (
                    rr.left.clamp(seg_area.left, seg_area.right) as usize,
                    rr.right.clamp(seg_area.left, seg_area.right) as usize,
                    rr.top.clamp(seg_area.top, seg_area.bottom) as usize,
                    rr.bottom.clamp(seg_area.top, seg_area.bottom) as usize,
                )
            })
        });

        let mut saved_fg = Vec::with_capacity(cw * ch);
        for row in ct..cb {
            let from = row * stride + cl;
            saved_fg.extend_from_slice(&surface_pixels[from..from + cw]);
        }

        Some(Self {
            left: cl,
            right: cr,
            top: ct,
            bottom: cb,
            bg_left,
            art_columns: art_rect.left.max(0) as usize..art_rect.right.max(0) as usize,
            scale,
            cx,
            cy,
            half_w,
            half_h,
            radius,
            columns,
            y_dip,
            v_taper,
            light,
            aura_color: contrast(colors[1], light),
            art_image: (!freeze_interior).then(|| Arc::clone(img)),
            saved_fg,
            protect: prot_rects,
        })
    }

    /// Restore clean static foreground across the narrow overlap strip (`bg_left..right`)
    /// before the backdrop draws so Rhythm never accumulates ghost trails as the cover shrinks.
    pub(super) fn restore_overlap(&self, pixels: &mut [u32], stride: usize) {
        let start = self.bg_left.max(self.left);
        if start >= self.right {
            return;
        }
        let cw = self.right - self.left;
        for row in self.top..self.bottom {
            let src = (row - self.top) * cw + start - self.left;
            let dst = row * stride + start;
            let len = self.right - start;
            pixels[dst..dst + len].copy_from_slice(&self.saved_fg[src..src + len]);
        }
    }

    pub(super) fn fade(&self, pixels: &mut [u32], stride: usize, gain: u8) {
        let width = self.right - self.left;
        let count = self.bg_left.min(self.right).saturating_sub(self.left);
        for (i, y) in (self.top..self.bottom).enumerate() {
            let start = y * stride + self.left;
            let src = &self.saved_fg[i * width..i * width + count];
            for (dst, &base) in pixels[start..start + count].iter_mut().zip(src) {
                *dst = super::mix(base, *dst, gain);
            }
        }
    }

    pub(super) fn draw(&mut self, pixels: &mut [u32], stride: usize, step: u32, level: Option<u8>) {
        let turn = step as f32 / LOOP as f32;
        let t = TAU * turn;
        let pulse = match level {
            Some(lvl) => {
                let u = f32::from(lvl.min(100)) / 100.0;
                let dynamic = u * (0.45 + 0.55 * u);
                let micro = 0.5 - 0.5 * (2.0 * t).cos();
                (dynamic * 0.88 + 0.12 * u * micro).clamp(0.0, 1.0)
            }
            None => (0.58 * strike(2.0 * t, 0.22) + 0.42 * (0.5 - 0.5 * (2.0 * t).cos()))
                .clamp(0.0, 1.0),
        };

        let has_img = self.art_image.is_some();
        let scale_k = if has_img { 0.982 + 0.054 * pulse } else { 1.0 };
        let half_w = self.half_w * scale_k;
        let half_h = self.half_h * scale_k;
        let rad = self.radius * scale_k;
        let aura_strength = if self.light {
            0.16 + 0.30 * pulse
        } else {
            0.18 + 0.38 * pulse
        };
        let cw = self.right - self.left;
        let dpi_px_per_dip = 1.0 / self.scale;
        // The source is shared with the track. Only the sample coordinates
        // change as the cover breathes. Compute those once per axis.
        let image = self.art_image.as_ref().map(|pixels| {
            for column in &mut self.columns {
                column.x = Tap::moving(column.dip, self.cx, half_w);
            }
            cover::rows(pixels)
        });

        for (ry, row) in (self.top..self.bottom).enumerate() {
            let yd = self.y_dip[ry];
            let v_taper = self.v_taper[ry];
            let row_off = ry * cw;
            let dst_row = row * stride;
            let y = Tap::moving(yd, self.cy, half_h);
            let rows = image.map(|data| y.rows(data));
            let line = &mut pixels[dst_row + self.left..dst_row + self.right];
            for (cx_i, (dst, column)) in line.iter_mut().zip(&self.columns).enumerate() {
                let col = self.left + cx_i;
                let xd = column.dip;
                let h_taper = column.taper;
                // The backdrop may start before the art. Do not retain the old
                // cover underneath a smaller frame or erase controls on its left.
                let backdrop = col >= self.bg_left && !self.art_columns.contains(&col);
                let mut out = if backdrop { *dst } else { 0 };
                let sd = sd_rounded_box(xd, yd, self.cx, self.cy, half_w, half_h, rad);

                if sd > -0.3 && sd < 4.2 {
                    let fall = (1.0 - sd.max(0.0) / 4.2).clamp(0.0, 1.0);
                    let aura_a =
                        (fall * fall * aura_strength * v_taper * h_taper * 255.0).round() as u32;
                    if aura_a > 0 {
                        let aura_px = premul(self.aura_color, aura_a);
                        out = if backdrop {
                            over_premul(aura_px, out)
                        } else {
                            over_premul(out, aura_px)
                        };
                    }
                }

                if let Some(rows) = rows {
                    let cov = (0.5 - sd * dpi_px_per_dip).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        out = sample_cover_bilinear(rows, column.x, y, sd, cov, out);
                    }
                } else if !backdrop {
                    // Active `cover_meter` overlay: keep original static foreground crisp.
                    let fg = self.saved_fg[row_off + cx_i];
                    if fg != 0 {
                        out = over_premul(out, fg);
                    }
                }

                *dst = out;
            }
            // Restore each protected pixel exactly once even if two rectangles overlap.
            let mut first = 0..0;
            for &(left, right, top, bottom) in self.protect.iter().flatten() {
                if !(top..bottom).contains(&row) {
                    continue;
                }
                let span = left.max(self.left)..right.min(self.right);
                for col in span.clone() {
                    if !first.contains(&col) {
                        let fg = self.saved_fg[row_off + col - self.left];
                        pixels[dst_row + col] = over_premul(pixels[dst_row + col], fg);
                    }
                }
                first = span;
            }
        }
    }
}

struct BackdropColumn {
    dip: f32,
    fade: u16,
    warp: u8,
}

pub(super) struct SilkPrism {
    width: usize,
    height: usize,
    h_dip: f32,
    bg_left_dip: f32,
    bg_span_dip: f32,
    light: bool,
    palette: [Color; 3],
    /// Wide smooth vertical bell envelope (`0..=256`), strictly `0` on row 0 and `height - 1`.
    v_bell: Vec<u16>,
    columns: Vec<BackdropColumn>,
    active: std::ops::Range<usize>,
    y_dip: Vec<f32>,
    // Each prism crest has just 256 possible colors for a given cover.
    prism: Option<Box<[Color; 256]>>,
}

impl SilkPrism {
    pub(super) fn new(
        area: super::super::RECT,
        x_offset_dip: f32,
        dpi: u32,
        colors: [Color; 3],
        light: bool,
        style: Effect,
    ) -> Self {
        let l = luts();
        let prism = (style == Effect::Prism).then(|| {
            Box::new(std::array::from_fn(|i| {
                let level = 0.5 + 0.5 * l.sin[(i + 35) & 255];
                color_at(colors, 0.10 + 0.72 * level)
            }))
        });
        let width = (area.right - area.left) as usize;
        let height = (area.bottom - area.top) as usize;
        let scale = 96.0 / dpi as f32;
        let h_dip = height as f32 * scale;
        let bg_span_dip = (width as f32 * scale).max(1.0);
        let span_dip = x_offset_dip + width as f32 * scale;

        // Wide smooth top/bottom vertical fade with broader vertical shoulders so
        // Silk and Prism read fuller vertically while dissolving cleanly at top/bottom.
        let mut v_bell = vec![0u16; height];
        let mut y_dip = vec![0f32; height];
        let denom = (h_dip - 2.0).max(1.0);
        for row in 0..height {
            let yd = (row as f32 + 0.5) * scale;
            y_dip[row] = yd;
            if row > 0 && row + 1 < height {
                let u = ((yd - 1.0) / denom).clamp(0.0, 1.0);
                let s = (PI * u).sin();
                let bell = 0.56 * s.powf(1.18) + 0.44 * s.powf(2.85);
                v_bell[row] = (bell * 256.0).round() as u16;
            }
        }

        let fade_in = (bg_span_dip * 0.22).clamp(6.0, 18.0);
        let fade_out = (bg_span_dip * 0.26).clamp(8.0, 24.0);
        let mut columns = Vec::with_capacity(width);
        for col in 0..width {
            let xd = x_offset_dip + (col as f32 + 0.5) * scale;
            let left_k = smooth((xd - x_offset_dip) / fade_in);
            let right_k = smooth((span_dip - 1.0 - xd) / fade_out);
            columns.push(BackdropColumn {
                dip: xd,
                fade: (left_k * right_k * 256.0).round() as u16,
                warp: phase_idx(xd * 0.042 + PI * 0.5) as u8,
            });
        }
        let start = columns.iter().position(|x| x.fade != 0).unwrap_or(0);
        let end = columns
            .iter()
            .rposition(|x| x.fade != 0)
            .map_or(0, |x| x + 1);

        Self {
            width,
            height,
            h_dip,
            bg_left_dip: x_offset_dip,
            bg_span_dip,
            light,
            palette: colors,
            v_bell,
            columns,
            active: start..end,
            y_dip,
            prism,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &self,
        style: Effect,
        pixels: &mut [u32],
        stride: usize,
        left: usize,
        top: usize,
        foreground: &[u32],
        step: u32,
        level: Option<u8>,
    ) {
        match style {
            Effect::Silk => self.draw_silk(pixels, stride, left, top, foreground, step, level),
            Effect::Prism => self.draw_prism(pixels, stride, left, top, foreground, step, level),
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_silk(
        &self,
        pixels: &mut [u32],
        stride: usize,
        left: usize,
        top: usize,
        foreground: &[u32],
        step: u32,
        level: Option<u8>,
    ) {
        let l = luts();
        let turn = step as f32 / LOOP as f32;
        let t = TAU * turn;
        let drive = drive_for(level);
        let max_alpha = if self.light { 68.0 } else { 72.0 };
        let shaped_gain = match level {
            None => drive.gain,
            Some(lvl) => {
                let u = f32::from(lvl) / 100.0;
                (drive.gain + 0.20 * (4.0 * u * (1.0 - u))).min(1.0)
            }
        };
        let cap_u = (max_alpha * shaped_gain).round() as u32;

        // 2D liquid domain-warped Gaussian silk clouds across the backdrop
        let bg_left_dip = self.bg_left_dip;
        let bg_span = self.bg_span_dip.max(16.0);
        let env = drive.amp;
        let size_k = 0.36 + 0.64 * env;
        let [p0, p1, p2] = self.palette.map(spread);

        // Exact integer harmonics of `t` (1*t, 2*t) ensure a zero-seam 120-frame loop.
        let s1 = t.sin();
        let b0x = bg_left_dip + bg_span * (0.24 + 0.13 * s1);
        let b0y = self.h_dip * (0.45 + 0.095 * (t + 0.4).cos());
        let b0rx = 1.0 / (bg_span * 0.275 * size_k).max(9.8);
        let b0ry = 1.0 / (self.h_dip * 0.135 * size_k).max(2.6);

        let b1x = bg_left_dip + bg_span * (0.52 + 0.14 * (t + 2.1).cos());
        let b1y = self.h_dip * (0.53 + 0.095 * (2.0 * t - 0.8).sin());
        let b1rx = 1.0 / (bg_span * 0.295 * size_k).max(10.8);
        let b1ry = 1.0 / (self.h_dip * 0.148 * size_k).max(2.8);

        let b2x = bg_left_dip + bg_span * (0.78 + 0.12 * (2.0 * t + 4.0).sin());
        let b2y = self.h_dip * (0.46 + 0.095 * (t + 1.5).sin());
        let b2rx = 1.0 / (bg_span * 0.275 * size_k).max(9.8);
        let b2ry = 1.0 / (self.h_dip * 0.135 * size_k).max(2.6);

        let t_shift = (turn * 256.0) as usize;
        let h = self.height;
        let dens_scale = (2.03 * (0.46 + 0.54 * drive.live)) / 256.0;

        // The shift on one axis depends only on the other coordinate.
        let strength: [u16; 769] = std::array::from_fn(|i| {
            if i < 8 {
                0
            } else {
                ((256 - exp_lut(l, i as f32 * dens_scale)) * cap_u) as u16
            }
        });
        let warp = 3.2 * drive.amp;
        let warp_y = l.sin.map(|v| warp * v);
        // Beyond two radii a Gaussian contributes at most 2/256.
        // Even all three together cannot reach the visibility cutoff of 8.
        let first = (b0y - 2. / b0ry).min(b1y - 2. / b1ry).min(b2y - 2. / b2ry) - warp;
        let last = (b0y + 2. / b0ry).max(b1y + 2. / b1ry).max(b2y + 2. / b2ry) + warp;
        for row in 1..h - 1 {
            let vf = u32::from(self.v_bell[row]);
            let range = self.active.clone();
            let start = (top + row) * stride + left;
            let source = &foreground[row * self.width..][range.clone()];
            let target = &mut pixels[start..][range.clone()];
            let yd = self.y_dip[row];
            if vf * cap_u < 128 || yd < first || yd > last {
                target.copy_from_slice(source);
                continue;
            }
            let offset = if row < WARP_END {
                5.5 * drive.amp * l.sin[(phase_idx(yd * 0.14) + t_shift) & 255]
            } else {
                0.0
            };
            for ((dst, &fg), x) in target.iter_mut().zip(source).zip(&self.columns[range]) {
                if fg >> 24 == 255 {
                    *dst = fg;
                    continue;
                }
                let wx = x.dip + offset;
                let wy = yd + warp_y[usize::from(x.warp).wrapping_sub(t_shift) & 255];
                let hf = u32::from(x.fade);
                let dx0 = (wx - b0x) * b0rx;
                let dy0 = (wy - b0y) * b0ry;
                let g0 = exp_lut(l, (dx0 * dx0 + dy0 * dy0) * 1.35);

                let dx1 = (wx - b1x) * b1rx;
                let dy1 = (wy - b1y) * b1ry;
                let g1 = exp_lut(l, (dx1 * dx1 + dy1 * dy1) * 1.35);

                let dx2 = (wx - b2x) * b2rx;
                let dy2 = (wy - b2y) * b2ry;
                let g2 = exp_lut(l, (dx2 * dx2 + dy2 * dy2) * 1.35);

                let w_sum = g0 + g1 + g2;
                let envelope = (vf * hf + 128) >> 8;
                let alpha = (u32::from(strength[w_sum as usize]) * envelope + (1 << 15)) >> 16;
                if alpha == 0 {
                    *dst = fg;
                    continue;
                }
                let rgb = p0 * u64::from(g0) + p1 * u64::from(g1) + p2 * u64::from(g2);
                let col_rgb = normalize_rgb(rgb, w_sum);
                *dst = behind_color(fg, col_rgb, alpha.min(cap_u));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_prism(
        &self,
        pixels: &mut [u32],
        stride: usize,
        left: usize,
        top: usize,
        foreground: &[u32],
        step: u32,
        level: Option<u8>,
    ) {
        let l = luts();
        let turn = step as f32 / LOOP as f32;
        let drive = drive_for(level);
        let max_alpha = if self.light { 68.0 } else { 72.0 };
        let (shaped_gain, fan) = match level {
            None => (1.0, None),
            Some(lvl) => {
                let u = f32::from(lvl) / 100.0;
                let g = (drive.gain + 0.14 * (4.0 * u * (1.0 - u))).min(1.0);
                (g, Some(0.44 + 0.62 * drive.amp))
            }
        };
        let cap_u = (max_alpha * shaped_gain).round() as u32;
        let t1 = (turn * 256.0) as usize;
        let t2 = (t1 * 2) & 255;
        let h = self.height;

        let half_dip = (self.h_dip * 0.5).max(1.0);
        let colors = self.prism.as_deref().expect("prepared prism palette");
        let cc = self.palette[2];
        // The row envelope is constant across the whole scanline. At its
        // upper bound the rounded alpha may still be zero for every pixel.
        for row in 1..h - 1 {
            let yd = self.y_dip[row];
            let vf = u32::from(if row == WARP_END {
                0
            } else if let Some(f) = fan.filter(|_| row < WARP_END) {
                let dy = ((yd - half_dip).abs() / half_dip - 0.20).max(0.0);
                (f32::from(self.v_bell[row]) * smooth(1.0 - dy / (0.86 * f).max(0.25))).round()
                    as u16
            } else {
                self.v_bell[row]
            });
            let range = self.active.clone();
            let start = (top + row) * stride + left;
            let source = &foreground[row * self.width..][range.clone()];
            let target = &mut pixels[start..][range.clone()];
            if vf * cap_u < 128 {
                target.copy_from_slice(source);
                continue;
            }
            let y1 = yd * 0.83;
            let y2 = yd * 0.88;
            for ((dst, &fg), x) in target.iter_mut().zip(source).zip(&self.columns[range]) {
                if fg >> 24 == 255 {
                    *dst = fg;
                    continue;
                }
                let u1 = x.dip * 0.56 + y1;
                let u2 = x.dip * 0.48 + y2;

                // Only the warped ray can start left of phase zero.
                let warp_idx = (phase_idx(u1 * 0.045) + t1) & 255;
                let warp = l.sin[warp_idx] * 0.52;
                let phi = u1 * 0.155 + warp;
                let raw = if phi < 0. {
                    (phi * (256. / TAU)).floor() as i32 as usize
                } else {
                    phase_idx(phi)
                };
                let p1_base = raw.wrapping_sub(t2) & 255;
                let p2_base = phase_idx(u2 * 0.112 + 1.9).wrapping_sub(t1) & 255;
                let r1 = u32::from(l.ray1[p1_base]);
                let r2 = u32::from(l.ray2[p2_base]);
                let intensity = ((r1 * 235 + r2 * 168) >> 8).min(256);
                let envelope = (vf * u32::from(x.fade) + 128) >> 8;
                let alpha = (intensity * envelope * cap_u + (1 << 15)) >> 16;
                *dst = if alpha == 0 {
                    fg
                } else {
                    let rgb =
                        super::super::blend_weight(colors[p1_base], cc, l.mix[p2_base].into());
                    behind_color(fg, rgb, alpha)
                };
            }
        }
    }
}

struct CoverColumn {
    dip: f32,
    taper: f32,
    x: Tap,
}

#[inline(always)]
fn sample_cover_bilinear(
    rows: (&Row, &Row),
    x: Tap,
    y: Tap,
    sd: f32,
    coverage: f32,
    behind: u32,
) -> u32 {
    let sample = Sample::new(rows, x, y);
    let mut rgb = sample.rgb;
    // Only the outer fraction of a DIP has a bevel. An opaque texel in
    // the interior also needs neither alpha interpolation nor compositing.
    if sd <= -0.86 {
        if coverage == 1.0 && sample.opaque() {
            return rgb | 0xff00_0000;
        }
    } else {
        let bevel = (0.86 - (-sd).max(0.0)).clamp(0.0, 1.0);
        let diagonal = 1.0 - (x.unit + y.unit);
        let tint = if diagonal > 0.0 { 0xffffff } else { 0 };
        rgb = blend(rgb, tint, bevel * diagonal.abs() * 0.40);
    }
    let value = sample.alpha(x, y);
    let gain = ((coverage * value).round() as u32).min(255);
    over_premul(behind, premul(rgb, gain))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn color_normalization_preserves_channel_boundaries() {
        for weight in 1..=768u32 {
            for c in 0..=255u32 {
                // Both ends of every quotient interval. All three sums
                // must round down independently even with a saturated neighbor.
                let lo = c * weight;
                let hi = ((c + 1) * weight - 1).min(255 * weight);
                let lanes =
                    u64::from(lo) | (u64::from(hi) << 20) | (u64::from(255 * weight - lo) << 40);
                assert_eq!(
                    normalize_rgb(lanes, weight),
                    ((255 - c) << 16) | (c << 8) | c
                );
            }
        }
        let colors = [0xff80ea, 0x405278, 0x38aeed];
        for i in 0..=256u32 {
            let [a, b, c] = colors.map(spread);
            let sum = a * u64::from(i) + b * u64::from(256 - i) + c * 256;
            let reference = [0, 8, 16]
                .into_iter()
                .map(|k| {
                    let [r, g, b] = colors.map(|v| (v >> k) & 255);
                    ((r * i + g * (256 - i) + b * 256) / 512) << k
                })
                .sum::<u32>();
            assert_eq!(normalize_rgb(sum, 512), reference);
        }
    }

    #[test]
    fn cloud_table_keeps_the_exact_cutoff_at_six() {
        let l = luts();
        for i in 0..=255 {
            let at = i as f32 * EXP_MAX / 255.;
            for x in [at.next_down().max(0.), at, at.next_up()] {
                let previous = if x >= EXP_MAX {
                    0
                } else {
                    u32::from(l.exp[(x * (255. / EXP_MAX)) as usize])
                };
                assert_eq!(exp_lut(l, x), previous, "x={x}");
            }
        }
    }
}
