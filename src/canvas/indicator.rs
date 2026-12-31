//! Compact indicator primitives in physical pixel space. The caller supplies
//! a DIP rectangle. Pixel centres retain the fractional phase at 125/150%.
use super::{Color, R, Surface, blend, over};

#[inline]
fn cover(value: f32) -> u32 {
    (value.clamp(0., 1.) * 255. + 0.5) as u32
}

impl Surface {
    // All bounds are clipped before taking a row. A one-pixel transition
    // around the ideal boundary works for both light and transparent panels.
    fn indicator_pixels(&mut self, r: R, mut draw: impl FnMut(f32, f32, u32) -> u32) {
        let R(x, y, w, h) = r;
        if w <= 0 || h <= 0 {
            return;
        }
        let s = self.dpi as f32 / 96.;
        let left = x as f32 * s;
        let top = y as f32 * s;
        let right = left + w as f32 * s;
        let bottom = top + h as f32 * s;
        let x0 = (left.floor() as usize).min(self.w);
        let x1 = (right.ceil() as usize).min(self.w);
        let y0 = (top.floor() as usize).min(self.h);
        let y1 = (bottom.ceil() as usize).min(self.h);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let cx = (left + right) * 0.5;
        let cy = (top + bottom) * 0.5;
        let stride = self.w;
        let target = self.buf();
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            let row = &mut target[y * stride + x0..y * stride + x1];
            for (i, pixel) in row.iter_mut().enumerate() {
                *pixel = draw((x0 + i) as f32 + 0.5 - cx, dy, *pixel);
            }
        }
    }

    pub(crate) fn indicator_box(&mut self, r: R, radius: i32, ink: Color) {
        self.level_box(r, radius, ink, None);
    }

    pub(crate) fn level_box(
        &mut self,
        r: R,
        radius: i32,
        base: Color,
        lower: Option<(f32, Color)>,
    ) {
        let s = self.dpi as f32 / 96.;
        let half_x = r.2 as f32 * s * 0.5;
        let half_y = r.3 as f32 * s * 0.5;
        let radius = (radius.max(0) as f32 * s).min(half_x.min(half_y));
        let cut = lower.map(|(at, c)| ((at - r.1 as f32) * s - half_y, c));
        self.indicator_pixels(r, |x, y, dst| {
            let dx = x.abs() - half_x + radius;
            let dy = y.abs() - half_y + radius;
            let dist = if dx > 0. && dy > 0. {
                (dx * dx + dy * dy).sqrt()
            } else {
                dx.max(dy)
            };
            let alpha = cover(radius + 0.5 - dist);
            let ink = match cut {
                Some((at, c)) if y >= at + 0.5 => c,
                Some((at, c)) if y > at - 0.5 => blend(base, c, y - at + 0.5),
                _ => base,
            };
            over(dst, ink, alpha)
        });
    }

    pub(super) fn frame_gauge(&mut self, r: R, width: f32, pct: u8, track: Color, ink: Color) {
        use std::f32::consts::FRAC_PI_2;
        let s = self.dpi as f32 / 96.;
        let half = (r.2.min(r.3) as f32 - width) * s * 0.5;
        let edge = width * s * 0.5 + 0.5;
        let corner = half * 0.52;
        let side = half - corner;
        let bend = FRAC_PI_2 * corner;
        let quarter = side * 2. + bend;
        let end_quadrant = pct / 25;
        let along = quarter * f32::from(pct % 25) / 25.;
        // End and tangent of one quarter, starting in the middle of the
        // top edge. Rotate both into the selected quadrant only once.
        let (mut ex, mut ey, mut tx, mut ty) = if along <= side {
            (along, -half, 1., 0.)
        } else if along >= side + bend {
            (half, along - quarter, 0., 1.)
        } else {
            let (sin, cos) = ((along - side) / corner).sin_cos();
            (side + corner * sin, -side - corner * cos, cos, sin)
        };
        for _ in 0..end_quadrant % 4 {
            (ex, ey, tx, ty) = (-ey, ex, -ty, tx);
        }
        self.indicator_pixels(r, |x, y, dst| {
            let dx = x.abs() - side;
            let dy = y.abs() - side;
            let distance = if dx > 0. && dy > 0. {
                (dx * dx + dy * dy).sqrt()
            } else {
                dx.max(dy)
            };
            let distance = (distance - corner).abs();
            if distance >= edge {
                return dst;
            }
            let aa = cover(edge - distance);
            if pct >= 100 {
                return over(dst, ink, aa);
            }
            let base = over(dst, track, aa);
            if pct == 0 {
                return base;
            }
            let quadrant = match (x >= 0., y >= 0.) {
                (true, false) => 0,
                (true, true) => 1,
                (false, true) => 2,
                (false, false) => 3,
            };
            // Project onto the tangent to separate complete and remaining
            // portions of this quarter. Only the two round caps extend past it.
            let lit = quadrant < end_quadrant
                || (quadrant == end_quadrant && (x - ex) * tx + (y - ey) * ty <= 0.);
            let alpha = if lit {
                aa
            } else {
                let a = x * x + (y + half).powi(2);
                let b = (x - ex).powi(2) + (y - ey).powi(2);
                cover(edge - a.min(b).sqrt())
            };
            over(base, ink, alpha)
        });
    }

    pub(super) fn round_gauge(
        &mut self,
        r: R,
        width: f32,
        open: bool,
        pct: u8,
        track: Color,
        ink: Color,
    ) {
        use std::f32::consts::{FRAC_1_SQRT_2 as DIAGONAL, PI, TAU};
        let s = self.dpi as f32 / 96.;
        let radius = (r.2.min(r.3) as f32 - width) * s * 0.5;
        let edge = width * s * 0.5 + 0.5;
        let (sx, sy, full) = if open {
            (-DIAGONAL, DIAGONAL, TAU * 0.75)
        } else {
            (0., -1., TAU)
        };
        let sweep = full * f32::from(pct.min(100)) / 100.;
        let (sin, cos) = sweep.sin_cos();
        let ex = sx * cos - sy * sin;
        let ey = sx * sin + sy * cos;
        // The circular stroke is the nearest part of the arc between the
        // two rays. Beyond those rays the nearest point is one of its caps.
        // No per-pixel angle, trigonometric table or temporary bitmap.
        let inner = (radius - edge).max(0.).powi(2);
        let outer = (radius + edge).powi(2);
        self.indicator_pixels(r, |x, y, dst| {
            let sq = x * x + y * y;
            if sq < inner || sq > outer {
                return dst;
            }
            let radial = (sq.sqrt() - radius).abs();
            let start = sx * y - sy * x >= 0.;
            let arc = |ex: f32, ey: f32, large: bool| {
                let end = x * ey - y * ex >= 0.;
                if (start && end) || (large && (start || end)) {
                    return radial;
                }
                let near = (x - sx * radius).powi(2) + (y - sy * radius).powi(2);
                let far = (x - ex * radius).powi(2) + (y - ey * radius).powi(2);
                near.min(far).sqrt()
            };
            let distance = if open {
                arc(DIAGONAL, DIAGONAL, true)
            } else {
                radial
            };
            if pct >= 100 {
                return over(dst, ink, cover(edge - distance));
            }
            let base = over(dst, track, cover(edge - distance));
            if pct == 0 {
                return base;
            }
            over(base, ink, cover(edge - arc(ex, ey, sweep > PI)))
        });
    }

    pub(crate) fn reset_clock(&mut self, r: R, ink: Color, bg: Color) {
        // Two round-ended hands share their elbow. Measure the distance
        // to the nearest point of each segment in the same pass as the rim.
        let s = self.dpi as f32 / 96.;
        let radius = r.2 as f32 * s * 0.5;
        self.indicator_pixels(r.inset(-1), |x, y, dst| {
            let d = (x * x + y * y).sqrt();
            let rim = over(dst, bg, cover(radius + s + 0.5 - d));
            let face = over(rim, ink, cover(radius + 0.5 - d));
            let a = y - y.clamp(-3. * s, 0.);
            let t = ((2. * x + y) / 5.).clamp(0., s);
            let b = x - 2. * t;
            let c = y - t;
            let hand = (x * x + a * a).min(b * b + c * c).sqrt();
            over(face, bg, cover(0.65 * s + 0.5 - hand))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn compare(a: &Surface, b: &Surface, kind: &str) {
        let mut area = 0u64;
        let mut difference = 0u64;
        for (&x, &y) in a.pixels().iter().zip(b.pixels()) {
            let alpha = x >> 24;
            for k in [0, 8, 16] {
                assert!(((x >> k) & 255) <= alpha, "non-premultiplied pixel");
                difference += ((x >> k) & 255).abs_diff((y >> k) & 255) as u64;
            }
            area += (y >> 24) as u64;
        }
        let error = difference as f64 / area.max(1) as f64 / 3.;
        assert!(
            error < 0.095,
            "{kind} {} dpi colour error {error:.3}",
            a.dpi
        );
    }

    #[test]
    fn arc_caps_and_quadrants_track_the_vector_path_at_fractional_scales() {
        use super::super::gauge::Profile;
        for dpi in [96, 120, 144, 168, 192, 240, 288] {
            let mut s = Surface::new(37, 36, dpi).unwrap();
            let mut v = Surface::new(37, 36, dpi).unwrap();
            for shape in [Profile::Circle, Profile::Open, Profile::Rounded] {
                for width in [1.45, 2.1, 3.] {
                    for level in [0, 1, 7, 24, 25, 26, 49, 50, 51, 74, 75, 76, 99, 100] {
                        let r = R(5, 3, 28, 28);
                        s.clear(0);
                        v.clear(0);
                        s.perimeter(r, width, shape, level, 0x405266, 0x65efde);
                        v.vector_perimeter(r, width, shape, level, 0x405266, 0x65efde);
                        compare(&s, &v, "arc");
                        if shape == Profile::Open {
                            let center = super::super::px(19, dpi) as usize;
                            let bottom = super::super::px(30, dpi) as usize;
                            assert_eq!(s.pixels()[bottom * s.w + center], 0);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn small_shapes_and_reset_badge_stay_close_to_the_vector_reference() {
        for dpi in [96, 120, 144, 168, 192, 240, 288] {
            let mut s = Surface::new(44, 40, dpi).unwrap();
            let mut v = Surface::new(44, 40, dpi).unwrap();
            for r in [
                R(9, 8, 22, 3),
                R(5, 11, 3, 3),
                R(5, 11, 4, 3),
                R(-1, 5, 21, 3),
                R(11, 7, 24, 24),
                R(11, 7, 4, 22),
            ] {
                s.clear(0);
                v.clear(0);
                let shade = 0xf46385;
                let cut = Some((r.1 as f32 + r.3 as f32 * 0.37, 0x33ddee));
                let radius = (r.2 / 3).max(2);
                s.level_box(r, radius, shade, cut);
                v.tank(r, radius, shade, cut);
                compare(&s, &v, "indicator");
            }
            s.clear(0);
            v.clear(0);
            let r = R(5, 9, 11, 11);
            s.reset_clock(r, 0xffffff, 0x121212);
            v.fill(r.inset(-1), 7, 0x121212);
            v.fill(r, 6, 0xffffff);
            v.line(&[(10.5, 11.5), (10.5, 14.5), (12.5, 15.5)], 1.3, 0x121212);
            compare(&s, &v, "clock");
        }
    }
}
