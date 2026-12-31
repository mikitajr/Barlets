//! Small, self-contained language marks in a 24 × 16 design grid.
use crate::canvas::{R, Surface, blend};
use crate::i18n::Language;

const WHITE: u32 = 0xffffff;

pub(super) fn flag(s: &mut Surface, r: R, lang: Language) {
    let rect = r.scaled(s.dpi);
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return;
    }
    // Surface accepts a square premultiplied tile. Three samples across and
    // two down give the same spacing along both axes after fitting to 3:2.
    let side = (rect.right - rect.left).clamp(24, 96) as usize;
    let step = 8. / side as f32;
    let mut tile = vec![0; side * side * 4];
    for (i, pixel) in tile.chunks_exact_mut(4).enumerate() {
        let mut sum = [0u16; 4];
        for dy in 0..2 {
            for dx in 0..3 {
                let x = ((i % side * 3 + dx) as f32 + 0.5) * step;
                let y = ((i / side * 2 + dy) as f32 + 0.5) * step;
                let u = ((x - 12.).abs() - 8.5).max(0.);
                let v = ((y - 8.).abs() - 4.5).max(0.);
                let d = u * u + v * v;
                if d > 3.5 * 3.5 {
                    continue;
                }
                let mut color = motif(lang, x, y);
                if d > 2.8 * 2.8 {
                    color = blend(color, 0x8791a0, 0.34);
                }
                for (acc, channel) in sum.iter_mut().zip((color | 0xff000000).to_le_bytes()) {
                    *acc += u16::from(channel);
                }
            }
        }
        pixel.copy_from_slice(&sum.map(|v| ((v + 3) / 6) as u8));
    }
    s.premultiplied(r, side as u32, &tile);
}

fn disk(x: f32, y: f32, r: f32) -> bool {
    x * x + y * y <= r * r
}

// Half of an upright five-point star, mirrored about the vertical axis.
fn star(x: f32, y: f32, radius: f32) -> bool {
    let x = x.abs() / radius;
    let y = y / radius;
    if y < -0.309 {
        x <= (1. + y) * 0.325
    } else if y < 0.118 {
        x <= 0.526 - 1.376 * y
    } else {
        x <= (1. + y) * 0.325 && y <= 0.382 + 0.727 * x
    }
}

fn motif(lang: Language, x: f32, y: f32) -> u32 {
    let (u, v) = (x - 12., y - 8.);
    match lang {
        Language::En => {
            if x < 10.5 && y < 16. * 7. / 13. {
                // Nine staggered rows of six and five stars.
                let row = (y / 0.85).round();
                let col = (x / 0.875).round();
                if (1.0..=9.0).contains(&row)
                    && (1.0..=11.0).contains(&col)
                    && (row as i32 + col as i32) % 2 == 0
                    && disk(x - col * 0.875, y - row * 0.85, 0.33)
                {
                    WHITE
                } else {
                    0x263e79
                }
            } else if (y * 13. / 16.) as i32 % 2 == 0 {
                0xbf2540
            } else {
                WHITE
            }
        }
        Language::Ru => [WHITE, 0x1956b8, 0xe33436][(y * 3. / 16.) as usize],
        Language::Uk => [0x0057b7, 0xffd700][(y / 8.) as usize],
        Language::Be => {
            const RED: u32 = 0xce1720;
            if x < 3. {
                // Three small embroidered diamonds stay legible in a 24 px flag.
                let band = (x - 1.5).abs() + ((y - 0.5).rem_euclid(5.) - 2.5).abs() * 0.53;
                if (0.53..1.15).contains(&band) {
                    RED
                } else {
                    WHITE
                }
            } else if y < 32. / 3. {
                RED
            } else {
                0x007c30
            }
        }
        Language::Pl => [WHITE, 0xdc143c][(y / 8.) as usize],
        Language::De => [0x16171b, 0xdd1c2a, 0xffcf26][(y * 3. / 16.) as usize],
        Language::Fr => [0x163f97, WHITE, 0xed3445][(x / 8.) as usize],
        Language::It => [0x00955d, WHITE, 0xd72e3c][(x / 8.) as usize],
        Language::Es => spain(x - 7.5, v),
        Language::Pt => {
            if disk(u, v, 3.8) {
                // A few points of the southern sky, including Spica above
                // the band. The full lettering would be subpixel at this size.
                if (v + 0.6 - 0.31 * u - 0.052 * u * u).abs() < 0.38
                    || disk(u - 1.1, v + 2.05, 0.27)
                    || disk(u + 2.6, v + 0.15, 0.25)
                    || disk(u + 1.7, v - 1.4, 0.23)
                    || disk(u + 0.4, v - 0.65, 0.22)
                    || disk(u, v - 2., 0.24)
                    || disk(u - 1.45, v - 1.75, 0.25)
                {
                    WHITE
                } else {
                    0x173e94
                }
            } else if u.abs() / 10.3 + v.abs() / 6.5 <= 1. {
                0xffdc21
            } else {
                0x009b54
            }
        }
        Language::Tr => {
            let crescent = disk(x - 8., v, 4.2) && !disk(x - 9.55, v, 3.4);
            if crescent || star(v, x - 14.3, 2.4) {
                WHITE
            } else {
                0xe51632
            }
        }
        Language::Zh => {
            // Each small star has one point aimed at the large one.
            if x > 10.6 || y > 8.2 {
                return 0xe5292d;
            }
            if star(x - 4., y - 4., 2.55)
                || [
                    (8., 1.6, -0.857, 0.514),
                    (9.6, 3.2, -0.990, 0.141),
                    (9.6, 5.6, -0.962, -0.275),
                    (8., 7.2, -0.781, -0.625),
                ]
                .iter()
                .any(|&(cx, cy, a, b)| {
                    let (dx, dy) = (x - cx, y - cy);
                    star(a * dy - b * dx, -a * dx - b * dy, 1.)
                })
            {
                0xffdf36
            } else {
                0xe5292d
            }
        }
        Language::Ja => {
            if disk(u, v, 4.8) {
                0xc4153c
            } else {
                WHITE
            }
        }
        Language::Ko => korea(u, v),
        Language::System => {
            let radial = u * u + v * v;
            let meridian = u * u * 5. + v * v;
            if (24.0..=36.0).contains(&radial)
                || radial < 36. && (v.abs() < 0.55 || (19.0..=40.0).contains(&meridian))
            {
                WHITE
            } else {
                0x4561a0
            }
        }
    }
}

fn spain(x: f32, y: f32) -> u32 {
    const RED: u32 = 0xb11829;
    const GOLD: u32 = 0xffc42c;
    let a = x.abs();
    if y.abs() >= 4. {
        return RED;
    }
    // Crown, pillars and quartered shield at icon scale.
    if (1.85..2.6).contains(&a) && y.abs() < 2.1 {
        return if y.abs() < 0.4 || y.abs() > 1.6 {
            RED
        } else {
            WHITE
        };
    }
    if (-2.8..-1.6).contains(&y) && a < 1.6 && (!(0.44..=0.85).contains(&a) || y > -2.35) {
        return RED;
    }
    if y >= -1.3 && a < 1.55 && (y < 1. || disk(x, y - 1., 1.55)) {
        if disk(x, y - 0.45, 0.52) {
            return 0x1e4a95;
        }
        if (x > 0.) == (y < 0.45) {
            return WHITE;
        }
        return RED;
    }
    GOLD
}

fn korea(x: f32, y: f32) -> u32 {
    // The taegeuk and the four trigrams use the flag's two diagonals.
    let diagonal = |x: f32, y: f32| ((3. * x + 2. * y) * 0.27735, (3. * y - 2. * x) * 0.27735);
    if disk(x, y, 4.) {
        let (u, v) = diagonal(x, y);
        if disk(u + 2., v, 2.) || v < 0. && !disk(u - 2., v, 2.) {
            return 0xd32845;
        }
        return 0x174c98;
    }
    let (radial, along) = diagonal(x.abs(), y.abs());
    let row = radial - 8.;
    if along.abs() < 2.1 && (row.abs() < 0.36 || (row.abs() - 1.05).abs() < 0.36) {
        let split = match (x > 0., y > 0.) {
            (false, false) => false,
            (true, false) => row.abs() > 0.5,
            (true, true) => true,
            (false, true) => row.abs() < 0.5,
        };
        if !split || along.abs() > 0.28 {
            return 0x181a20;
        }
    }
    WHITE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_flags_are_distinct_with_smooth_premultiplied_edges() {
        for dpi in [96, 120, 144, 192] {
            let mut s = Surface::new(24, 16, dpi).unwrap();
            let mut seen = Vec::new();
            for lang in Language::ALL {
                s.clear(0);
                flag(&mut s, R(0, 0, 24, 16), lang);
                let pixels = s.pixels();
                assert_eq!(pixels[0], 0);
                assert!(pixels.iter().filter(|&&c| c >> 24 == 255).count() > pixels.len() * 8 / 10);
                assert!(pixels.iter().any(|&c| (1..255).contains(&(c >> 24))));
                for c in pixels {
                    let [b, g, r, a] = c.to_le_bytes();
                    assert!(b.max(g).max(r) <= a);
                }
                assert!(!seen.iter().any(|v: &Vec<u32>| v == pixels));
                seen.push(pixels.to_vec());
            }
        }
    }

    #[test]
    fn new_flags_keep_their_colors_in_the_right_order() {
        for (locale, upper, lower) in [
            (Language::Uk, 0x0057b7, 0xffd700),
            (Language::Be, 0xce1720, 0x007c30),
            (Language::Pl, WHITE, 0xdc143c),
        ] {
            assert_eq!(motif(locale, 12., 3.), upper);
            assert_eq!(motif(locale, 12., 13.), lower);
        }
        assert_eq!(motif(Language::Be, 12., 10.), 0xce1720);
        assert_eq!(motif(Language::Be, 1.5, 8.), WHITE);
        assert_eq!(motif(Language::Be, 0.75, 8.), 0xce1720);
    }

    #[test]
    fn brazil_has_a_white_star_above_the_band() {
        let mut s = Surface::new(24, 16, 384).unwrap();
        s.clear(0);
        flag(&mut s, R(0, 0, 24, 16), Language::Pt);
        let (w, _) = s.size();
        // A star in the blue disc above the white band.
        assert!((22..26).any(|y| (50..55).any(|x| (s.pixels()[y * w + x] >> 16) & 255 > 140)));
    }

    #[test]
    fn english_uses_the_us_canton_and_thirteen_stripes() {
        for dpi in [96, 120, 144, 192] {
            let mut s = Surface::new(24, 16, dpi).unwrap();
            s.clear(0);
            flag(&mut s, R(0, 0, 24, 16), Language::En);
            let (w, _) = s.size();
            let p = s.pixels();
            let [b, _, r, _] = p[5 * w + 5].to_le_bytes();
            assert!(b > r);
            let mut stripes = p
                .chunks_exact(w)
                .map(|row| row[w - 6] & 255 < 160)
                .collect::<Vec<_>>();
            stripes.dedup();
            assert_eq!(stripes.len(), 13, "dpi {dpi}");
        }
    }
}
