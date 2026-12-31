//! Open and closed gauges share one centreline. A quarter of a rounded
//! square consists of a straight, a circular turn and another straight.
use super::{Color, R, Surface};
#[cfg(test)]
use super::{Path, PathBuilder};
#[cfg(test)]
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) enum Profile {
    Circle,
    Rounded,
    Open,
}

// One cubic per corner, never a long series of short line segments.
// tx,ty is the unit tangent at the start; its right normal is (-ty,tx).
#[cfg(test)]
fn turn(p: &mut PathBuilder, center: (f32, f32), r: f32, tangent: (f32, f32), radians: f32) {
    let (x, y) = center;
    let (tx, ty) = tangent;
    let (sn, cs, k) = if radians >= FRAC_PI_2 {
        (1., 0., 0.5522848 * r)
    } else {
        let (s, c) = radians.sin_cos();
        (s, c, r * (4. / 3.) * (radians / 4.).tan())
    };
    let (u, v) = (cs * tx - sn * ty, sn * tx + cs * ty);
    let (end_x, end_y) = (x + r * v, y - r * u);
    p.cubic_to(
        x + r * ty + k * tx,
        y - r * tx + k * ty,
        end_x - k * u,
        end_y - k * v,
        end_x,
        end_y,
    );
}

#[cfg(test)]
fn perimeter(area: R, width: f32, kind: Profile, percent: u8) -> Option<Path> {
    let R(x, y, w, h) = area;
    if percent == 0 || width <= 0. || !width.is_finite() || w.min(h) as f32 <= width {
        return None;
    }
    let half = (w.min(h) as f32 - width) * 0.5;
    let (x, y) = (x as f32 + w as f32 / 2., y as f32 + h as f32 / 2.);
    let fraction = f32::from(percent.min(100)) / 100.;
    let mut p = PathBuilder::new();
    if kind == Profile::Open {
        // Leave the bottom quarter open. Travel from lower left to lower right.
        let (s, c) = FRAC_PI_4.sin_cos();
        p.move_to(x - c * half, y + s * half);
        let mut left = 3. * FRAC_PI_2 * fraction;
        for t in [(-s, -c), (c, -s), (s, c)] {
            if left <= 0. {
                break;
            }
            turn(&mut p, (x, y), half, t, left.min(FRAC_PI_2));
            left -= FRAC_PI_2;
        }
        return p.finish();
    }

    let radius = if kind == Profile::Circle {
        half
    } else {
        half * 0.52
    };
    let side = half - radius;
    let bend = FRAC_PI_2 * radius;
    let quarter = 2. * side + bend;
    p.move_to(x, y - half);
    for (i, (a, b)) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)]
        .into_iter()
        .enumerate()
    {
        let distance = (fraction * 4. - i as f32).clamp(0., 1.) * quarter;
        if distance <= 0. {
            break;
        }
        if side > 0. {
            p.line_to(
                x + b * half + a * distance.min(side),
                y - a * half + b * distance.min(side),
            );
        }
        let arc = distance - side;
        if arc <= 0. {
            break;
        }
        turn(
            &mut p,
            (x + (a + b) * side, y + (b - a) * side),
            radius,
            (a, b),
            (arc / radius).min(FRAC_PI_2),
        );
        if arc <= bend {
            continue;
        }
        let remaining = (quarter - distance).max(0.);
        if side > 0. {
            p.line_to(x + a * half + b * remaining, y + b * half - a * remaining);
        }
    }
    if percent >= 100 {
        p.close()
    }
    p.finish()
}

impl Surface {
    pub(crate) fn perimeter(
        &mut self,
        r: R,
        width: f32,
        profile: Profile,
        pct: u8,
        track: Color,
        ink: Color,
    ) {
        if !width.is_finite() || width <= 0. || width >= r.2.min(r.3) as f32 {
            return;
        }
        if profile == Profile::Rounded {
            self.frame_gauge(r, width, pct, track, ink);
        } else {
            self.round_gauge(r, width, profile == Profile::Open, pct, track, ink);
        }
    }

    // Keep an independent Bézier reference for coverage tests only.
    #[cfg(test)]
    pub(super) fn vector_perimeter(
        &mut self,
        r: R,
        width: f32,
        profile: Profile,
        pct: u8,
        track: Color,
        ink: Color,
    ) {
        if pct < 100
            && let Some(base) = perimeter(r, width, profile, 100)
        {
            self.draw_path(&base, track, width);
        }
        if let Some(lit) = perimeter(r, width, profile, pct) {
            self.draw_path(&lit, ink, width);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::PathSegment::*;
    const RAIL: R = R(5, 7, 32, 32);
    #[test]
    fn quarters_end_on_axes_and_full_closed_path_has_no_seam() {
        for kind in [Profile::Circle, Profile::Rounded] {
            for (p, x, y) in [
                (25, 36., 23.),
                (50, 21., 38.),
                (75, 6., 23.),
                (100, 21., 8.),
            ] {
                let path = perimeter(RAIL, 2., kind, p).unwrap();
                let last = path.points().last().unwrap();
                assert!((last.x - x).abs() < 0.001 && (last.y - y).abs() < 0.001);
                assert_eq!(matches!(path.segments().last(), Some(Close)), p == 100);
            }
        }
        assert!(perimeter(RAIL, 2., Profile::Circle, 0).is_none());
        assert!(perimeter(RAIL, 35., Profile::Open, 30).is_none());
        assert!(perimeter(RAIL, f32::NAN, Profile::Circle, 12).is_none());
    }
    #[test]
    fn open_path_is_symmetric_and_never_crosses_bottom_gap() {
        let path = perimeter(RAIL, 2., Profile::Open, 100).unwrap();
        let a = path.points()[0];
        let b = path.points().last().unwrap();
        assert!((a.x + b.x - 42.).abs() < 0.001 && (a.y - b.y).abs() < 0.001);
        assert!(a.x < 21. && a.y > 23.);
        assert!(!path.segments().any(|v| matches!(v, Close)));
        let top = perimeter(RAIL, 2., Profile::Open, 50).unwrap();
        let m = top.points().last().unwrap();
        assert!((m.x - 21.).abs() < 0.001 && (m.y - 8.).abs() < 0.001);
    }
    #[test]
    fn every_level_and_shape_is_finite_and_uses_at_most_four_cubics() {
        for pct in 1..=100 {
            for shape in [Profile::Circle, Profile::Rounded, Profile::Open] {
                let p = perimeter(RAIL, 1.5, shape, pct).unwrap();
                assert!(
                    p.points()
                        .iter()
                        .all(|v| v.x.is_finite() && v.y.is_finite())
                );
                assert!(p.segments().filter(|s| matches!(s, CubicTo(..))).count() <= 4);
            }
        }
    }
}
