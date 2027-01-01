//! Silk (2D warped silk clouds) and Prism (diagonal glass caustics) backdrops with
//! wide C1 top/bottom vertical fade, plus shared rhythm-driven album cover breathing
//! used across all four player effects. All LUTs and per-layer geometry are prepared
//! once; frame updates allocate nothing.
use super::{Color, LOOP, R, blend, color_at, contrast, drive_for, smooth, strike};
use crate::model::Effect;
use std::{
    f32::consts::{PI, TAU},
    sync::OnceLock,
};

pub(super) const COVER_SIDE: usize = 80;
const EXP_MAX: f32 = 6.0;
const EXP_LEN: usize = 256;

struct Luts {
    /// `exp(-x)` for `x in [0, EXP_MAX]`, scaled to `0..=256`.
    exp: [u16; EXP_LEN],
    /// `sin(2*pi*i/256)` in `[-1.0, 1.0]`.
    sin: [f32; 256],
    /// `(0.5 + 0.5 * sin(2*pi*i/256))^2.15` scaled to `0..=256`.
    ray1: [u16; 256],
    /// `(0.5 + 0.5 * sin(2*pi*i/256))^2.55` scaled to `0..=256`.
    ray2: [u16; 256],
}

fn luts() -> &'static Luts {
    static LUTS: OnceLock<Luts> = OnceLock::new();
    LUTS.get_or_init(|| {
        let mut exp = [0u16; EXP_LEN];
        for (i, slot) in exp.iter_mut().enumerate() {
            let x = i as f32 * EXP_MAX / (EXP_LEN - 1) as f32;
            *slot = ((-x).exp() * 256.0).round() as u16;
        }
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
        }
    })
}

#[inline(always)]
fn exp_lut(l: &Luts, x: f32) -> u32 {
    if x <= 0.0 {
        return 256;
    }
    if x >= EXP_MAX {
        return 0;
    }
    let idx = (x * ((EXP_LEN - 1) as f32 / EXP_MAX)) as usize;
    u32::from(l.exp[idx])
}

#[inline(always)]
fn phase_idx(radians: f32) -> usize {
    ((radians * (256.0 / TAU)).floor() as i32 & 255) as usize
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

#[inline(always)]
fn rgb_parts(c: Color) -> [u32; 3] {
    [(c >> 16) & 255, (c >> 8) & 255, c & 255]
}

fn cover_radius_dip(w: f32, h: f32) -> f32 {
    (w.min(h) * 0.225).clamp(4.0, 14.0)
}

/// Shared rhythm-driven breathing album cover + soft pulsing outer aura used across
/// all four player effects (`Silk`, `Prism`, `Rhythm`, `Dots`).
pub(super) struct CoverBreath {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
    bg_left: usize,
    scale: f32,
    cx: f32,
    cy: f32,
    half_w: f32,
    half_h: f32,
    radius: f32,
    x_dip: Vec<f32>,
    y_dip: Vec<f32>,
    h_taper: Vec<f32>,
    v_taper: Vec<f32>,
    light: bool,
    freeze_interior: bool,
    aura_color: Color,
    art_image: Vec<u8>,
    saved_fg: Vec<u32>,
    protect_pixels: Vec<u32>,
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
        art_image: Option<&[u8]>,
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
        let mut x_dip = Vec::with_capacity(cw);
        let mut h_taper = Vec::with_capacity(cw);
        for col in cl..cr {
            let xd = ((col as i32 - seg_area.left) as f32 + 0.5) * scale;
            x_dip.push(xd);
            h_taper.push(smooth((xd - 0.5) / 1.8) * smooth((span_dip - 0.5 - xd) / 1.8));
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

        let mut saved_fg = vec![0u32; cw * ch];
        let mut protect_pixels = vec![0u32; cw * ch];
        for row in ct..cb {
            let row_off = (row - ct) * cw;
            for col in cl..cr {
                let px = surface_pixels[row * stride + col];
                saved_fg[row_off + (col - cl)] = px;
                let in_prot = prot_rects
                    .iter()
                    .flatten()
                    .any(|&(pl, pr, pt, pb)| col >= pl && col < pr && row >= pt && row < pb);
                if in_prot {
                    protect_pixels[row_off + (col - cl)] = px;
                }
            }
        }

        let saved_art = if freeze_interior {
            Vec::new()
        } else {
            img.to_vec()
        };

        Some(Self {
            left: cl,
            right: cr,
            top: ct,
            bottom: cb,
            bg_left,
            scale,
            cx,
            cy,
            half_w,
            half_h,
            radius,
            x_dip,
            y_dip,
            h_taper,
            v_taper,
            light,
            freeze_interior,
            aura_color: contrast(colors[1], light),
            art_image: saved_art,
            saved_fg,
            protect_pixels,
        })
    }

    /// Restore clean static foreground across the narrow overlap strip (`bg_left..right`)
    /// before the backdrop draws so Rhythm/Dots never accumulate ghost trails as the cover shrinks.
    pub(super) fn restore_overlap(&self, pixels: &mut [u32], stride: usize) {
        let start = self.bg_left.max(self.left);
        if start >= self.right {
            return;
        }
        let cw = self.right - self.left;
        for row in self.top..self.bottom {
            let src_row = (row - self.top) * cw;
            let dst_row = row * stride;
            for col in start..self.right {
                pixels[dst_row + col] = self.saved_fg[src_row + (col - self.left)];
            }
        }
    }

    pub(super) fn draw(&self, pixels: &mut [u32], stride: usize, step: u32, level: Option<u8>) {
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

        let has_img = !self.art_image.is_empty() && !self.freeze_interior;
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

        for (ry, row) in (self.top..self.bottom).enumerate() {
            let yd = self.y_dip[ry];
            let v_taper = self.v_taper[ry];
            let row_off = ry * cw;
            let dst_row = row * stride;
            for (cx_i, col) in (self.left..self.right).enumerate() {
                let xd = self.x_dip[cx_i];
                let h_taper = self.h_taper[cx_i];
                let prot = self.protect_pixels[row_off + cx_i];
                let idx = dst_row + col;
                let mut out = if col >= self.bg_left { pixels[idx] } else { 0 };
                let sd = sd_rounded_box(xd, yd, self.cx, self.cy, half_w, half_h, rad);

                if sd > -0.3 && sd < 4.2 {
                    let fall = (1.0 - sd.max(0.0) / 4.2).clamp(0.0, 1.0);
                    let aura_a =
                        (fall * fall * aura_strength * v_taper * h_taper * 255.0).round() as u32;
                    if aura_a > 0 {
                        let aura_px = premul(self.aura_color, aura_a);
                        out = if col >= self.bg_left {
                            over_premul(aura_px, out)
                        } else {
                            over_premul(out, aura_px)
                        };
                    }
                }

                if has_img {
                    let cov = (0.5 - sd * dpi_px_per_dip).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        let u = ((xd - (self.cx - half_w)) / (2.0 * half_w)).clamp(0.0, 1.0);
                        let v = ((yd - (self.cy - half_h)) / (2.0 * half_h)).clamp(0.0, 1.0);
                        let (mut rgb, img_a) = sample_cover_bilinear(&self.art_image, u, v);
                        // Subtle inner bevel matching `Surface::art`
                        let dist_in = (-sd).max(0.0);
                        let bevel = (0.86 - dist_in).clamp(0.0, 1.0);
                        let diag_bevel = 1.0 - (u + v);
                        let b_tint = if diag_bevel > 0.0 { 0xffffff } else { 0 };
                        rgb = blend(rgb, b_tint, bevel * diag_bevel.abs() * 0.40);
                        let a = ((cov * img_a).round() as u32).min(255);
                        out = over_premul(out, premul(rgb, a));
                    }
                } else if col < self.bg_left {
                    // Active `cover_meter` overlay: keep original static foreground crisp.
                    let fg = self.saved_fg[row_off + cx_i];
                    if fg != 0 {
                        out = over_premul(out, fg);
                    }
                }

                if prot != 0 {
                    out = over_premul(out, prot);
                }
                pixels[idx] = out;
            }
        }
    }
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
    /// Horizontal backdrop fade (`0..=256`) per column.
    h_fade: Vec<u16>,
    /// DIP coordinates for rows and columns.
    y_dip: Vec<f32>,
    x_dip: Vec<f32>,
}

impl SilkPrism {
    pub(super) fn new(
        area: super::super::RECT,
        x_offset_dip: f32,
        dpi: u32,
        colors: [Color; 3],
        light: bool,
    ) -> Self {
        let _ = luts();
        let width = (area.right - area.left) as usize;
        let height = (area.bottom - area.top) as usize;
        let scale = 96.0 / dpi as f32;
        let h_dip = height as f32 * scale;
        let bg_span_dip = (width as f32 * scale).max(1.0);
        let span_dip = x_offset_dip + width as f32 * scale;

        // Wide smooth top/bottom vertical fade: C1-smooth raised-sine bell `sin(pi * u)^1.75`
        // spanning the entire interior height so top/bottom dissolve with zero horizontal band.
        let mut v_bell = vec![0u16; height];
        let mut y_dip = vec![0f32; height];
        let denom = (h_dip - 2.0).max(1.0);
        for row in 0..height {
            let yd = (row as f32 + 0.5) * scale;
            y_dip[row] = yd;
            if row > 0 && row + 1 < height {
                let u = ((yd - 1.0) / denom).clamp(0.0, 1.0);
                let bell = (PI * u).sin().powf(1.75);
                v_bell[row] = (bell * 256.0).round() as u16;
            }
        }

        let fade_in = (bg_span_dip * 0.22).clamp(6.0, 18.0);
        let fade_out = (bg_span_dip * 0.26).clamp(8.0, 24.0);
        let mut x_dip = vec![0f32; width];
        let mut h_fade = vec![0u16; width];
        for col in 0..width {
            let xd = x_offset_dip + (col as f32 + 0.5) * scale;
            x_dip[col] = xd;
            let left_k = smooth((xd - x_offset_dip) / fade_in);
            let right_k = smooth((span_dip - 1.0 - xd) / fade_out);
            h_fade[col] = (left_k * right_k * 256.0).round() as u16;
        }

        Self {
            width,
            height,
            h_dip,
            bg_left_dip: x_offset_dip,
            bg_span_dip,
            light,
            palette: colors,
            v_bell,
            h_fade,
            y_dip,
            x_dip,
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
        let p0 = rgb_parts(self.palette[0]);
        let p1 = rgb_parts(self.palette[1]);
        let p2 = rgb_parts(self.palette[2]);

        // Exact integer harmonics of `t` (1*t, 2*t) ensure a zero-seam 120-frame loop.
        let s1 = t.sin();
        let b0x = bg_left_dip + bg_span * (0.24 + 0.13 * s1);
        let b0y = self.h_dip * (0.47 + 0.08 * (t + 0.4).cos());
        let b0rx = 1.0 / (bg_span * 0.285 * size_k).max(10.0);
        let b0ry = 1.0 / (self.h_dip * 0.110 * size_k).max(2.2);

        let b1x = bg_left_dip + bg_span * (0.52 + 0.14 * (t + 2.1).cos());
        let b1y = self.h_dip * (0.52 + 0.08 * (2.0 * t - 0.8).sin());
        let b1rx = 1.0 / (bg_span * 0.305 * size_k).max(11.0);
        let b1ry = 1.0 / (self.h_dip * 0.120 * size_k).max(2.4);

        let b2x = bg_left_dip + bg_span * (0.78 + 0.12 * (2.0 * t + 4.0).sin());
        let b2y = self.h_dip * (0.46 + 0.08 * (t + 1.5).sin());
        let b2rx = 1.0 / (bg_span * 0.285 * size_k).max(10.0);
        let b2ry = 1.0 / (self.h_dip * 0.110 * size_k).max(2.2);

        let t_shift = (turn * 256.0) as usize;
        let h = self.height;
        let dens_scale = (2.20 * (0.46 + 0.54 * drive.live)) / 256.0;

        // Precompute per-row warp_x offset on the stack (height <= 128 at 300% DPI).
        let mut row_wx = [0.0f32; 160];
        let max_rows = h.min(row_wx.len());
        for (row, dst) in row_wx
            .iter_mut()
            .enumerate()
            .take(max_rows.saturating_sub(1))
            .skip(1)
        {
            let idx = (phase_idx(self.y_dip[row] * 0.14) + t_shift) & 255;
            *dst = 5.5 * drive.amp * l.sin[idx];
        }

        for col in 0..self.width {
            let hf = u32::from(self.h_fade[col]);
            if hf == 0 {
                continue;
            }
            let base = &foreground[col * h..(col + 1) * h];
            let dst_x = left + col;
            let xd = self.x_dip[col];
            // cos(xd * 0.042 - t) == sin(xd * 0.042 - t + pi/2)
            let wy_idx = (phase_idx(xd * 0.042 + PI * 0.5).wrapping_sub(t_shift)) & 255;
            let wy_off = 2.6 * drive.amp * l.sin[wy_idx];

            for row in 1..h - 1 {
                let fg = base[row];
                let vf = u32::from(self.v_bell[row]);
                if vf == 0 || fg >> 24 == 255 {
                    pixels[(top + row) * stride + dst_x] = fg;
                    continue;
                }
                let wx = xd + if row < max_rows { row_wx[row] } else { 0.0 };
                let wy = self.y_dip[row] + wy_off;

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
                if w_sum < 8 {
                    pixels[(top + row) * stride + dst_x] = fg;
                    continue;
                }

                // Soft density response: smooth cloud peaks without flat clipping.
                let dens_x = w_sum as f32 * dens_scale;
                let density = 256 - exp_lut(l, dens_x);
                let envelope = (vf * hf + 128) >> 8;
                let alpha = (density * envelope * cap_u + (1 << 15)) >> 16;
                if alpha == 0 {
                    pixels[(top + row) * stride + dst_x] = fg;
                    continue;
                }
                let r = (p0[0] * g0 + p1[0] * g1 + p2[0] * g2) / w_sum;
                let g = (p0[1] * g0 + p1[1] * g1 + p2[1] * g2) / w_sum;
                let b = (p0[2] * g0 + p1[2] * g1 + p2[2] * g2) / w_sum;
                let col_rgb = ((r.min(255)) << 16) | ((g.min(255)) << 8) | b.min(255);
                pixels[(top + row) * stride + dst_x] = behind_color(fg, col_rgb, alpha.min(cap_u));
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
                (g, Some(0.35 + 0.65 * drive.amp))
            }
        };
        let cap_u = (max_alpha * shaped_gain).round() as u32;
        let t1 = (turn * 256.0) as usize;
        let t2 = (t1 * 2) & 255;
        let h = self.height;

        let mut row_env = [0u16; 160];
        let half_dip = (self.h_dip * 0.5).max(1.0);
        for row in 1..h.min(row_env.len()).saturating_sub(1) {
            let vf = f32::from(self.v_bell[row]);
            row_env[row] = if let Some(f) = fan {
                let dy = ((self.y_dip[row] - half_dip).abs() / half_dip - 0.12).max(0.0);
                (vf * smooth(1.0 - dy / (0.88 * f))).round() as u16
            } else {
                self.v_bell[row]
            };
        }

        // Diagonal prismatic glass light caustics with wide C1 top/bottom vertical fade
        let ca = self.palette[0];
        let cb_col = self.palette[1];
        let cc = self.palette[2];

        for col in 0..self.width {
            let hf = u32::from(self.h_fade[col]);
            if hf == 0 {
                continue;
            }
            let base = &foreground[col * h..(col + 1) * h];
            let dst_x = left + col;
            let xd = self.x_dip[col];
            let x1 = xd * 0.56;
            let x2 = xd * 0.48;

            for row in 1..h - 1 {
                let fg = base[row];
                let vf = u32::from(if row < row_env.len() {
                    row_env[row]
                } else {
                    self.v_bell[row]
                });
                if vf == 0 || fg >> 24 == 255 {
                    pixels[(top + row) * stride + dst_x] = fg;
                    continue;
                }
                let yd = self.y_dip[row];
                let u1 = x1 + yd * 0.83;
                let u2 = x2 + yd * 0.88;

                // Harmonic warp along diagonal ray1 (integer t1 and t2 -> seamless 120-frame loop)
                let warp_idx = (phase_idx(u1 * 0.045) + t1) & 255;
                let warp = l.sin[warp_idx] * 0.52;
                let p1_base = phase_idx(u1 * 0.155 + warp).wrapping_sub(t2) & 255;
                let p2_base = phase_idx(u2 * 0.112 + 1.9).wrapping_sub(t1) & 255;

                let r1 = u32::from(l.ray1[p1_base]);
                let r2 = u32::from(l.ray2[p2_base]);
                let intensity = ((r1 * 235 + r2 * 168) >> 8).min(256);
                let envelope = (vf * hf + 128) >> 8;
                let alpha = (intensity * envelope * cap_u + (1 << 15)) >> 16;
                if alpha == 0 {
                    pixels[(top + row) * stride + dst_x] = fg;
                    continue;
                }

                // Chromatic prism shift across each caustic crest
                let shift_idx = (p1_base + 35) & 255;
                let prism_t = 0.5 + 0.5 * l.sin[shift_idx];
                let base_rgb = color_at([ca, cb_col, cc], 0.10 + 0.72 * prism_t);
                let mix_r2 = (r2 as f32 / 256.0) * 0.58;
                let col_rgb = blend(base_rgb, cc, mix_r2);
                pixels[(top + row) * stride + dst_x] = behind_color(fg, col_rgb, alpha.min(cap_u));
            }
        }
    }
}

/// Bilinearly sample an `80 x 80 x 4` BGRA cover buffer at normalized `(u, v) in [0, 1]`.
#[inline(always)]
fn sample_cover_bilinear(image: &[u8], u: f32, v: f32) -> (Color, f32) {
    let fx = (u * COVER_SIDE as f32 - 0.5).clamp(0.0, (COVER_SIDE - 1) as f32);
    let fy = (v * COVER_SIDE as f32 - 0.5).clamp(0.0, (COVER_SIDE - 1) as f32);
    let x0 = fx as usize;
    let y0 = fy as usize;
    let x1 = (x0 + 1).min(COVER_SIDE - 1);
    let y1 = (y0 + 1).min(COVER_SIDE - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let sample = |row: usize, col: usize| -> Color {
        let k = (row * COVER_SIDE + col) * 4;
        u32::from_le_bytes([image[k], image[k + 1], image[k + 2], 0])
    };
    let alpha = |row: usize, col: usize| -> f32 { image[(row * COVER_SIDE + col) * 4 + 3] as f32 };
    let color = blend(
        blend(sample(y0, x0), sample(y0, x1), tx),
        blend(sample(y1, x0), sample(y1, x1), tx),
        ty,
    );
    let a = (1.0 - ty) * ((1.0 - tx) * alpha(y0, x0) + tx * alpha(y0, x1))
        + ty * ((1.0 - tx) * alpha(y1, x0) + tx * alpha(y1, x1));
    (color, a)
}
