//! A hover card becomes its detail window. Rasterize the two layouts once,
//! translate their contents in whole pixels, and redraw only the growing shell.
use super::{Color, R, Surface, px};
use crate::notice::motion::Frame;

const DURATION: u32 = 268;

enum Direction {
    Expand { small: Surface },
    Collapse { large: Surface },
}

pub struct Expansion {
    direction: Direction,
    start: Frame,
    end: (i32, i32),
    size: (usize, usize),
    work: Surface,
    bg: Color,
    edge: Color,
}

pub struct Viewport<'a> {
    pub surface: &'a Surface,
    pub size: (usize, usize),
    pub x: i32,
    pub y: i32,
    pub alpha: u8,
    pub finished: bool,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Expansion {
    pub(crate) fn new(
        small: Surface,
        start: Frame,
        large: &Surface,
        end: (i32, i32),
        bg: Color,
        edge: Color,
    ) -> Option<Self> {
        let w = small.w.max(large.w);
        let h = small.h.max(large.h);
        // A single temporary DIB in physical pixels, released on completion
        // or interruption. Fall back to the full window on excessive sizes.
        if w.checked_mul(h)? > 2_500_000 || start.trim as usize >= small.h {
            return None;
        }
        Some(Self {
            direction: Direction::Expand { small },
            start,
            end,
            size: large.size(),
            work: Surface::new(w as i32, h as i32, 96)?,
            bg,
            edge,
        })
    }

    pub(crate) fn collapse(
        large: Surface,
        start: (i32, i32),
        small: &Surface,
        end: (i32, i32),
        bg: Color,
        edge: Color,
    ) -> Option<Self> {
        let w = large.w.max(small.w);
        let h = large.h.max(small.h);
        if w.checked_mul(h)? > 2_500_000 {
            return None;
        }
        Some(Self {
            direction: Direction::Collapse { large },
            start: Frame {
                x: start.0,
                y: start.1,
                alpha: 255,
                trim: 0,
            },
            end,
            size: small.size(),
            work: Surface::new(w as i32, h as i32, 96)?,
            bg,
            edge,
        })
    }

    /// Retarget an in-flight forward expansion when async content updates
    /// the destination card dimensions or anchor position.
    pub fn retarget(&mut self, large: &Surface, end: (i32, i32)) -> bool {
        if !matches!(self.direction, Direction::Expand { .. }) {
            return false;
        }
        let need_w = self.work.w.max(large.w);
        let need_h = self.work.h.max(large.h);
        if need_w > self.work.w || need_h > self.work.h {
            let Some(pixels) = need_w.checked_mul(need_h) else {
                return false;
            };
            if pixels > 2_500_000 {
                return false;
            }
            let Some(work) = Surface::new(need_w as i32, need_h as i32, 96) else {
                return false;
            };
            self.work = work;
        }
        self.end = end;
        self.size = large.size();
        true
    }

    /// Capture the currently rendered in-flight viewport as a standalone surface
    /// so clicking the widget mid-expansion reverses cleanly from the live frame.
    pub fn snapshot(&mut self, target: &Surface, ms: u32) -> Option<(Surface, Frame)> {
        let vp = self.frame(target, ms);
        let (w, h) = vp.size;
        if w == 0 || h == 0 {
            return None;
        }
        let mut copy = Surface::new(w as i32, h as i32, 96)?;
        copy.dpi = target.dpi;
        let src_stride = vp.surface.w;
        let src = vp.surface.pixels();
        let dst = copy.buf();
        for y in 0..h {
            dst[y * w..(y + 1) * w].copy_from_slice(&src[y * src_stride..y * src_stride + w]);
        }
        Some((
            copy,
            Frame {
                x: vp.x,
                y: vp.y,
                alpha: vp.alpha,
                trim: 0,
            },
        ))
    }

    pub fn frame<'a>(&'a mut self, target: &'a Surface, ms: u32) -> Viewport<'a> {
        let (x, y) = self.end;
        if ms >= DURATION || target.size() != self.size {
            return Viewport {
                surface: target,
                size: target.size(),
                x,
                y,
                alpha: 255,
                finished: true,
            };
        }
        let first = self.start;
        let t = ms as f32 / DURATION as f32;
        // A short acceleration and a long deceleration. Interpolate the
        // bottom edge separately to avoid a 1px wobble above the taskbar.
        let progress = 1. - (1. - t).powi(4) * (1. + 4. * t);
        let lerp = |a: i32, b: i32| a + ((b - a) as f32 * progress).round() as i32;
        let border = px(1, target.dpi).max(1);
        match &self.direction {
            Direction::Expand { small } => {
                let (lw, lh) = (target.w as i32, target.h as i32);
                let sw = small.w as i32;
                let sh = (small.h - first.trim as usize) as i32;
                if ms == 0 {
                    return Viewport {
                        surface: small,
                        size: (sw as usize, sh as usize),
                        x: first.x,
                        y: first.y,
                        alpha: first.alpha,
                        finished: false,
                    };
                }
                let w = lerp(sw, lw);
                let h = lerp(sh, lh);
                let bottom = lerp(first.y + sh, y + lh);
                let alpha = f32::from(first.alpha);
                let alpha = (alpha + (255. - alpha) * ease(t / 0.35)).round() as u8;
                let r = R(0, 0, w, h);
                let radius = lerp(px(15, small.dpi), px(16, target.dpi));
                self.work.clear_region(r, 0);
                self.work.fill(r, radius, self.edge);
                self.work.fill(r.inset(border), radius - border, self.bg);
                // Reveal detail from the header down. At a given scan line the
                // small and large type never overlap, even on a mid-rise click.
                let band = px(16, target.dpi).max(1);
                let edge = h - sh - band
                    + ((sh + 2 * band) as f32 * ease((t - 0.045) / 0.445)).round() as i32;
                let incoming = ease((t - 0.065) / 0.41);
                let outgoing = 1. - ease((t - 0.13) / 0.37);
                content(
                    &mut self.work,
                    small,
                    r,
                    radius,
                    Layer {
                        dy: h - sh - (px(7, small.dpi) as f32 * (1. - outgoing)).round() as i32,
                        opacity: outgoing,
                        edge,
                        band,
                        incoming: false,
                    },
                );
                content(
                    &mut self.work,
                    target,
                    r,
                    radius,
                    Layer {
                        dy: (px(9, target.dpi) as f32 * (1. - incoming)).round() as i32,
                        opacity: incoming,
                        edge,
                        band,
                        incoming: true,
                    },
                );
                Viewport {
                    surface: &self.work,
                    size: (w as usize, h as usize),
                    x: lerp(first.x, x),
                    y: bottom - h,
                    alpha,
                    finished: false,
                }
            }
            Direction::Collapse { large } => {
                let (lw, lh) = (large.w as i32, large.h as i32);
                let (sw, sh) = (target.w as i32, target.h as i32);
                if ms == 0 {
                    return Viewport {
                        surface: large,
                        size: (lw as usize, lh as usize),
                        x: first.x,
                        y: first.y,
                        alpha: 255,
                        finished: false,
                    };
                }
                let w = lerp(lw, sw).max(1);
                let h = lerp(lh, sh).max(1);
                let bottom = lerp(first.y + lh, y + sh);
                let r = R(0, 0, w, h);
                let radius = lerp(px(16, large.dpi), px(15, target.dpi));
                self.work.clear_region(r, 0);
                self.work.fill(r, radius, self.edge);
                self.work.fill(r.inset(border), radius - border, self.bg);
                // Mirror sweep upward: outgoing detail stays above `edge` while
                // incoming hover summary reveals below `edge` with zero overlap.
                let band = px(16, large.dpi).max(1);
                let rev = 1. - ease((t - 0.04) / 0.46);
                let edge = h - sh - band + ((sh + 2 * band) as f32 * rev).round() as i32;
                let large_opacity = 1. - ease((t - 0.04) / 0.38);
                let large_dy = (px(9, large.dpi) as f32 * (1. - large_opacity)).round() as i32;
                let small_opacity = ease((t - 0.10) / 0.42);
                let small_dy =
                    h - sh - (px(7, target.dpi) as f32 * (1. - small_opacity)).round() as i32;
                content(
                    &mut self.work,
                    large,
                    r,
                    radius,
                    Layer {
                        dy: large_dy,
                        opacity: large_opacity,
                        edge,
                        band,
                        incoming: true,
                    },
                );
                content(
                    &mut self.work,
                    target,
                    r,
                    radius,
                    Layer {
                        dy: small_dy,
                        opacity: small_opacity,
                        edge,
                        band,
                        incoming: false,
                    },
                );
                Viewport {
                    surface: &self.work,
                    size: (w as usize, h as usize),
                    x: lerp(first.x, x),
                    y: bottom - h,
                    alpha: 255,
                    finished: false,
                }
            }
        }
    }
}

struct Layer {
    dy: i32,
    opacity: f32,
    edge: i32,
    band: i32,
    incoming: bool,
}
fn content(dst: &mut Surface, src: &Surface, area: R, radius: i32, layer: Layer) {
    let Layer {
        dy,
        opacity,
        edge,
        band,
        incoming,
    } = layer;
    if opacity <= 0. {
        return;
    }
    let (w, h) = (area.2, area.3);
    let mut dx = (w - src.w as i32) / 2;
    if incoming {
        // Keep the leading icon and title readable while the trailing
        // controls are still beyond the growing right edge.
        dx = dx.max(-px(7, src.dpi));
    }
    // A soft trailing edge hides clipped labels until the shell has room.
    let feather = if incoming {
        (src.w as i32 + dx - w).clamp(0, px(18, src.dpi))
    } else {
        0
    };
    let margin = px(2, src.dpi).max(2);
    let stride = dst.w;
    let out = dst.buf();
    let source = src.pixels();
    // Clip both layers to their own rounded edges and the current frame.
    // Keep borders out of the blend to avoid a second outline inside the card.
    let inset = |r: i32, y: i32, height: i32| {
        let diff = (r - y.min(height - 1 - y)).max(0);
        r - ((r * r - diff * diff).max(0) as f32).sqrt() as i32 + margin
    };
    for y in margin.max(dy + margin)..(h - margin).min(dy + src.h as i32 - margin) {
        let dist = if incoming { edge - y } else { y - edge };
        let weight = (256. * opacity * ease(dist as f32 / band as f32)).round() as u32;
        if weight == 0 {
            continue;
        }
        let sy = y - dy;
        let outer = inset(radius, y, h);
        let inner = inset(px(16, src.dpi), sy, src.h as i32);
        let left = outer.max(dx + inner);
        let right = (w - outer).min(dx + src.w as i32 - inner);
        if right <= left {
            continue;
        }
        let n = (right - left) as usize;
        let a = y as usize * stride + left as usize;
        let b = sy as usize * src.w + (left - dx) as usize;
        let row = &mut out[a..a + n];
        let layer = &source[b..b + n];
        let solid = (w - left - feather * 2).clamp(0, n as i32) as usize;
        let begin = if weight == 256 {
            row[..solid].copy_from_slice(&layer[..solid]);
            solid
        } else {
            0
        };
        if begin < n {
            for (i, (dst, &src)) in row[begin..].iter_mut().zip(&layer[begin..]).enumerate() {
                let x = left + (i + begin) as i32;
                let weight = if feather > 0 && x > w - feather * 2 {
                    (weight as f32 * ease((w - x - feather / 3) as f32 / (feather * 2) as f32))
                        .round() as u32
                } else {
                    weight
                };
                // Interpolate premultiplied BGRA, two 8-bit channels per lane.
                let pair = |a: u32, b: u32| {
                    let mask = 0x00ff00ff;
                    (((a & mask) * (256 - weight) + (b & mask) * weight + 0x00800080) >> 8) & mask
                };
                *dst = pair(*dst, src) | pair(*dst >> 8, src >> 8) << 8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_layers_never_print_over_each_other_even_during_an_early_click() {
        for dpi in [96, 120, 144, 192] {
            let mut small = Surface::new(280, 112, dpi).unwrap();
            small.clear(0xffff0000);
            let mut large = Surface::new(390, 414, dpi).unwrap();
            large.clear(0xff00ff00);
            let (w, h) = small.size();
            let start = Frame {
                x: -785,
                y: -136,
                alpha: 162,
                trim: 8,
            };
            let bottom = start.y + h as i32 - 8;
            let end = (-801, bottom - large.h as i32);
            let mut motion = Expansion::new(small, start, &large, end, 0, 0).unwrap();
            let mut last = (w, h - 8);
            for ms in [0, 8, 36, 64, 78, 87, 99, 113, 145, 190, 228, 267, 268] {
                let frame = motion.frame(&large, ms);
                assert!(frame.size.0 >= last.0 && frame.size.1 >= last.1);
                last = frame.size;
                assert_eq!(frame.y + last.1 as i32, bottom);
                assert_eq!(frame.finished, ms >= 268);
                let x = last.0 / 2;
                let mut visible = false;
                for y in 0..last.1 {
                    let p = frame.surface.pixels()[y * frame.surface.w + x];
                    let from = p >> 16 & 255;
                    let to = p >> 8 & 255;
                    assert!(
                        from == 0 || to == 0,
                        "both layers at {ms}ms, y={y}, {dpi}DPI"
                    );
                    visible |= from.max(to) > 50;
                }
                assert!(visible, "empty frame at {ms} ms");
            }
        }
    }

    #[test]
    fn collapse_mirrors_expansion_without_overlapping_text_or_crossing_taskbar() {
        for dpi in [96, 120, 144, 192] {
            let mut large = Surface::new(390, 414, dpi).unwrap();
            large.clear(0xff00ff00);
            let mut small = Surface::new(280, 112, dpi).unwrap();
            small.clear(0xffff0000);
            let (lw, lh) = large.size();
            let (sw, sh) = small.size();
            let bottom = 1000;
            let start = (-801, bottom - lh as i32);
            let end = (-785, bottom - sh as i32);
            let mut motion = Expansion::collapse(large, start, &small, end, 0, 0).unwrap();
            let mut last = (lw, lh);
            for ms in [0, 8, 36, 64, 78, 87, 99, 113, 145, 190, 228, 267, 268] {
                let frame = motion.frame(&small, ms);
                assert!(
                    frame.size.0 <= last.0 && frame.size.1 <= last.1,
                    "non-monotone shrink at {ms}ms ({dpi} DPI): {:?} -> {:?}",
                    last,
                    frame.size
                );
                last = frame.size;
                assert_eq!(frame.y + last.1 as i32, bottom);
                assert_eq!(frame.finished, ms >= DURATION);
                let x = last.0 / 2;
                let mut visible = false;
                for y in 0..last.1 {
                    let p = frame.surface.pixels()[y * frame.surface.w + x];
                    let from = p >> 8 & 255;
                    let to = p >> 16 & 255;
                    assert!(
                        from == 0 || to == 0,
                        "both layers overlapped at {ms}ms, y={y}, {dpi}DPI"
                    );
                    visible |= from.max(to) > 50;
                }
                assert!(visible, "empty frame at {ms} ms ({dpi} DPI)");
                if frame.finished {
                    assert_eq!((frame.x, frame.y), end);
                    assert_eq!(frame.size, small.size());
                }
            }

            // Mid-expansion snapshot reverses cleanly back to the hover card.
            let mut small_start = Surface::new(280, 112, dpi).unwrap();
            small_start.clear(0xffff0000);
            let mut large_end = Surface::new(390, 414, dpi).unwrap();
            large_end.clear(0xff00ff00);
            let mut fwd = Expansion::new(
                small_start,
                Frame {
                    x: end.0,
                    y: end.1,
                    alpha: 255,
                    trim: 0,
                },
                &large_end,
                start,
                0,
                0,
            )
            .unwrap();
            let (mid_surf, mid_frame) = fwd.snapshot(&large_end, 90).unwrap();
            assert!(mid_surf.w > sw && mid_surf.w < lw);
            let mut rev =
                Expansion::collapse(mid_surf, (mid_frame.x, mid_frame.y), &small, end, 0, 0)
                    .unwrap();
            let mid_rev = rev.frame(&small, 100);
            assert!(!mid_rev.finished && mid_rev.y + mid_rev.size.1 as i32 == bottom);
            let done_rev = rev.frame(&small, DURATION);
            assert!(
                done_rev.finished
                    && done_rev.size == small.size()
                    && (done_rev.x, done_rev.y) == end
            );
        }
    }
}
