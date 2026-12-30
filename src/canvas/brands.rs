//! Provider logos in the taskbar and the settings gallery share the same atlas.
use super::{R, Surface};
use crate::charge::Weight;
const SIZES: [usize; 7] = [16, 20, 24, 28, 32, 40, 48];
const MAX_SIDE: usize = SIZES[SIZES.len() - 1];

impl Surface {
    pub fn brand(&mut self, r: R, id: &str, light: bool) {
        self.weighted_brand(r, id, light, Weight::Regular);
    }

    pub(crate) fn weighted_brand(&mut self, r: R, id: &str, light: bool, weight: Weight) {
        const DATA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/marks.bgra"));
        let Some(index) = crate::providers::CATALOG.iter().position(|v| v.0 == id) else {
            return;
        };
        let rect = r.scaled(self.dpi);
        let side = (rect.right - rect.left).max(1) as usize;
        let n = *SIZES
            .iter()
            .min_by_key(|&&s| (s.abs_diff(side), s < side))
            .unwrap();
        const OFFSETS: [[usize; 2]; crate::providers::CATALOG.len()] =
            include!(concat!(env!("OUT_DIR"), "/marks_index.rs"));
        let offset = OFFSETS[index][usize::from(light)]
            + SIZES
                .iter()
                .take_while(|&&s| s < n)
                .map(|s| s * s)
                .sum::<usize>();
        let glyph = &DATA[offset * 4..(offset + n * n) * 4];
        if weight == Weight::Regular {
            self.blit_brand(r, n, glyph);
        } else {
            self.adjust_brand(r, n, glyph, weight == Weight::Bold);
        }
    }

    // Only custom weights need scratch space, and only when rebuilding the strip.
    // Blend a fraction of a pixel along the alpha contour. All four channels
    // travel together, keeping translucent edges premultiplied and original hues
    // inside opaque artwork intact. Do not scale the logo or shift its caption.
    #[inline(never)]
    fn adjust_brand(&mut self, r: R, n: usize, glyph: &[u8], bold: bool) {
        let mut scratch = [0u8; MAX_SIDE * MAX_SIDE * 4];
        let out = &mut scratch[..glyph.len()];
        let stride = n * 4;
        let strength = if bold {
            (n * 3 + 12).min(134)
        } else {
            (n * 2 + 10).min(98)
        } as u32;
        for y in 0..n {
            for x in 0..n {
                let i = y * stride + x * 4;
                let mut edge = i;
                for k in [
                    if x > 0 { i - 4 } else { i },
                    if x + 1 < n { i + 4 } else { i },
                    if y > 0 { i - stride } else { i },
                    if y + 1 < n { i + stride } else { i },
                ] {
                    let a = glyph[k + 3];
                    let b = glyph[edge + 3];
                    if (bold && a > b) || (!bold && a < b) {
                        edge = k;
                    }
                }
                if edge == i {
                    out[i..i + 4].copy_from_slice(&glyph[i..i + 4]);
                } else {
                    for channel in 0..4 {
                        let src = u32::from(glyph[i + channel]);
                        let dst = u32::from(glyph[edge + channel]);
                        out[i + channel] =
                            ((src * (256 - strength) + dst * strength + 128) >> 8) as u8;
                    }
                }
            }
        }
        self.blit_brand(r, n, out);
    }
    fn blit_brand(&mut self, r: R, n: usize, glyph: &[u8]) {
        let rect = r.scaled(self.dpi);
        let side = (rect.right - rect.left).max(1) as usize;
        if side == n
            && rect.bottom - rect.top == n as i32
            && rect.left >= 0
            && rect.top >= 0
            && rect.right <= self.w as i32
            && rect.bottom <= self.h as i32
        {
            // The prefiltered atlas already contains premultiplied BGRA.
            // Avoid constructing a resampling pipeline for a one-to-one blit.
            let stride = self.w;
            let at = rect.top as usize * stride + rect.left as usize;
            let pixels = self.buf();
            for (row, src) in glyph.chunks_exact(n * 4).enumerate() {
                let start = at + row * stride;
                for (pixel, bytes) in pixels[start..start + n].iter_mut().zip(src.chunks_exact(4)) {
                    let alpha = bytes[3] as u32;
                    if alpha == 0 {
                        continue;
                    }
                    let source = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    if alpha == 255 {
                        *pixel = source;
                    } else {
                        let mut out = source;
                        for shift in [0, 8, 16, 24] {
                            let d = (*pixel >> shift) & 255;
                            out += ((d * (255 - alpha) + 127) / 255) << shift;
                        }
                        *pixel = out;
                    }
                }
            }
        } else {
            self.premultiplied(r, n as u32, glyph);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn provider_ink_responds_to_weight_in_both_themes_without_invalid_alpha() {
        for side in [16, 20, 24, 28, 32, 40, 48] {
            let mut s = Surface::new(side, side, 96).unwrap();
            let rect = R(0, 0, side, side);
            for (id, _, _) in crate::providers::CATALOG {
                for light in [false, true] {
                    let mass = [Weight::Fine, Weight::Regular, Weight::Bold].map(|weight| {
                        s.buf().fill(0);
                        s.weighted_brand(rect, id, light, weight);
                        s.pixels()
                            .iter()
                            .map(|pixel| {
                                let [b, g, r, a] = pixel.to_le_bytes();
                                assert!(
                                    b.max(g).max(r) <= a,
                                    "invalid {id} {weight:?} pixel {pixel:#x}"
                                );
                                u32::from(a)
                            })
                            .sum::<u32>()
                    });
                    assert!(
                        mass[0] < mass[1] && mass[1] < mass[2],
                        "{id}, {side}px, light={light}, coverage {mass:?}"
                    );
                }
            }
        }
    }
}
