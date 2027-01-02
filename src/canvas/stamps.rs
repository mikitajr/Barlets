//! Keep the exact rasterized pixels of small icons and scaled logos between
//! repaints. Fractional DPI, stroke weight and position all affect coverage.
//! A changed or textured background always falls back to vector drawing.
use super::{Color, Mark, R, Surface};
use tiny_skia::Path;

const MAX_ICONS: usize = 48;
const MAX_WORDS: usize = 64 * 1024 / size_of::<u32>();
const MAX_AREA: usize = 8192;

#[derive(Default)]
pub(super) struct Stamps {
    entries: Vec<Stamp>,
    words: usize,
    full: bool,
    limit: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    slot: R,
    icon: Icon,
    dpi: u32,
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Stroke(Mark, Color, f32),
    Logo(usize, Option<(bool, usize)>),
}

struct Stamp {
    key: Key,
    area: Bounds,
    bg: Color,
    words: Box<[u32]>,
    used: bool,
}

#[derive(Clone, Copy)]
struct Bounds {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Bounds {
    fn new(surface: &Surface, path: &Path, width: f32) -> Option<Self> {
        // The entire Bezier lies within the bounds of its control points.
        // Our stroke has round caps and joins. Include antialiasing outside it.
        let b = path.bounds();
        let k = surface.dpi as f32 / 96.;
        let pad = 0.5 * width * k + 2.;
        let left = (b.left() * k - pad).floor() as usize;
        let right = ((b.right() * k + pad).ceil() as usize).min(surface.w);
        let top = (b.top() * k - pad).floor() as usize;
        let bottom = ((b.bottom() * k + pad).ceil() as usize).min(surface.h);
        if left >= right || top >= bottom || (right - left) * (bottom - top) > MAX_AREA {
            return None;
        }
        Some(Self {
            left,
            top,
            right,
            bottom,
        })
    }

    fn flat(self, s: &Surface, bg: Color) -> bool {
        let pixels = s.pixels();
        (self.top..self.bottom).all(|y| {
            let row = y * s.w;
            pixels[row + self.left..row + self.right]
                .iter()
                .all(|&pixel| pixel == bg)
        })
    }

    // Most panel pixels are opaque after rasterization. Store an 8-bit gap
    // and exact RGB in one word. Use an absolute offset + the original BGRA
    // word for longer gaps and translucent pixels, never quantize a colour.
    fn capture(self, s: &Surface, bg: Color) -> Box<[u32]> {
        const _: () = assert!(super::MAX_SURFACE_PIXELS <= (1 << 24));
        let mut words = Vec::with_capacity((self.right - self.left) * (self.bottom - self.top) / 3);
        let mut next = 0;
        for y in self.top..self.bottom {
            let at = y * s.w + self.left;
            for (i, &pixel) in s.pixels()[at..y * s.w + self.right].iter().enumerate() {
                if pixel == bg {
                    continue;
                }
                let index = at + i;
                let gap = index - next;
                if gap < 255 && pixel >> 24 == 255 {
                    words.push((gap as u32) << 24 | (pixel & 0xffffff));
                } else {
                    words.push(0xff00_0000 | index as u32);
                    words.push(pixel);
                }
                next = index + 1;
            }
        }
        words.into_boxed_slice()
    }
}

fn paint(words: &[u32], dst: &mut [Color]) {
    let mut next = 0;
    let mut src = words.iter().copied();
    while let Some(word) = src.next() {
        let gap = word >> 24;
        if gap == 255 {
            next = (word & 0xffffff) as usize;
            dst[next] = src.next().expect("full pixel after absolute position");
        } else {
            next += gap as usize;
            dst[next] = 0xff00_0000 | word;
        }
        next += 1;
    }
}

impl Stamps {
    pub fn panel(&mut self) {
        self.next_frame(Some(MAX_WORDS));
    }
    pub fn strip(&mut self) {
        // Most taskbar buttons only paint once. Spend nothing on their first
        // draw, and use at most a quarter of the panel budget on later draws.
        if self.limit.is_none() {
            self.limit = Some(0);
        } else {
            self.next_frame(Some(MAX_WORDS / 4));
        }
    }
    fn next_frame(&mut self, limit: Option<usize>) {
        if self.limit > limit {
            *self = Self::default();
        }
        self.limit = limit;
        let count = self.entries.len();
        self.entries.retain_mut(|e| std::mem::take(&mut e.used));
        if self.entries.len() != count {
            self.words = self.entries.iter().map(|e| e.words.len()).sum();
            self.full = false;
        }
    }
}

impl Surface {
    pub(crate) fn begin_strip(&mut self) {
        self.reset_layers();
        self.backdrop = None;
        self.stamps.strip();
        self.buf().fill(0x01000000);
    }

    pub(super) fn cached_mark(
        &mut self,
        slot: R,
        mark: Mark,
        ink: Color,
        width: f32,
        build: impl FnOnce() -> Option<Path>,
    ) {
        let key = Key {
            slot,
            icon: Icon::Stroke(mark, ink, width),
            dpi: self.dpi,
        };
        if self.restore_stamp(key) {
            return;
        }
        if let Some(path) = build() {
            self.record_stamp(
                key,
                |s| Bounds::new(s, &path, width),
                |s| s.paint_path(&path, ink, width, None),
            );
        }
    }

    pub(super) fn cached_logo(
        &mut self,
        slot: R,
        offset: usize,
        adjustment: Option<(bool, usize)>,
        draw: impl FnOnce(&mut Surface),
    ) {
        // Offset names an immutable atlas entry including the size and theme.
        let key = Key {
            slot,
            icon: Icon::Logo(offset, adjustment),
            dpi: self.dpi,
        };
        if self.restore_stamp(key) {
            return;
        }
        self.record_stamp(
            key,
            |s| {
                let rect = s.clipped_region(slot)?;
                // The scaling pipeline can cover the neighbouring antialias pixel.
                let area = Bounds {
                    left: (rect.left as usize).saturating_sub(1),
                    right: (rect.right as usize + 1).min(s.w),
                    top: (rect.top as usize).saturating_sub(1),
                    bottom: (rect.bottom as usize + 1).min(s.h),
                };
                ((area.bottom - area.top) * (area.right - area.left) <= MAX_AREA).then_some(area)
            },
            draw,
        );
    }

    fn restore_stamp(&mut self, key: Key) -> bool {
        if self.stamps.entries.is_empty() {
            return false;
        }
        let mut stamps = std::mem::take(&mut self.stamps);
        let hit = stamps.entries.iter_mut().any(|entry| {
            if entry.key != key || !entry.area.flat(self, entry.bg) {
                return false;
            }
            paint(&entry.words, self.buf());
            entry.used = true;
            true
        });
        self.stamps = stamps;
        hit
    }

    fn record_stamp(
        &mut self,
        key: Key,
        bounds: impl FnOnce(&Self) -> Option<Bounds>,
        draw: impl FnOnce(&mut Self),
    ) {
        let candidate = if self.stamps.limit.unwrap_or(0) > 0
            && self.stamps.entries.len() < MAX_ICONS
            && !self.stamps.full
        {
            bounds(self).and_then(|area| {
                let bg = self.pixels()[area.top * self.w + area.left];
                area.flat(self, bg).then_some((area, bg))
            })
        } else {
            None
        };
        draw(self);
        if let Some((area, bg)) = candidate {
            let words = area.capture(self, bg);
            let cache = &mut self.stamps;
            if cache.words + words.len() > cache.limit.unwrap_or(0) {
                cache.full = true;
            } else if !words.is_empty() {
                cache.words += words.len();
                cache.entries.push(Stamp {
                    key,
                    area,
                    bg,
                    words,
                    used: true,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{DeviceFamily, DeviceGlyph};

    #[test]
    fn warm_hardware_icons_match_vector_paths_even_after_a_change() {
        for dpi in [96, 120, 144, 192] {
            let mut s = Surface::new(44, 40, dpi).unwrap();
            let mut direct = Surface::new(44, 40, dpi).unwrap();
            for family in DeviceFamily::ALL {
                for (i, glyph) in DeviceGlyph::ALL.into_iter().enumerate() {
                    let mark = Mark::Device(family, glyph);
                    let slot = if i == 0 {
                        R(-3, 6, 24, 24)
                    } else {
                        R(7, 6, 29, 30)
                    };
                    for (bg, thin, dot, split) in [
                        (0xff515151, false, false, None),
                        (0xff515151, false, false, None),
                        (0xff141415, true, false, None),
                        (0xff141415, true, false, None),
                        (0xff141415, true, true, None),
                        (0xff141415, true, false, Some((18.5, 0x53a088))),
                    ] {
                        s.begin_panel(44, 40, 0xffffff, 0x000000, None);
                        s.buf().fill(bg);
                        direct.clear(bg);
                        for panel in [&mut s, &mut direct] {
                            panel.set_thin_icons(thin);
                            if dot {
                                panel.clear_region(R(13, 10, 5, 20), 0xff0000ff);
                            }
                            panel.styled_mark(slot, mark, 0xfefefe, panel.icon_weight(), split);
                        }
                        assert!(
                            s.pixels() == direct.pixels(),
                            "{dpi} {mark:?} {bg} {thin} {dot} {split:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn packing_preserves_translucent_pixels_and_long_gaps() {
        let mut s = Surface::new(525, 4, 96).unwrap();
        let base = 0xfffffffd;
        let area = Bounds {
            left: 0,
            top: 0,
            right: s.w,
            bottom: s.h,
        };
        s.clear(base);
        for (i, px) in [
            (0, 0x00000000),
            (255, 0xff983311),
            (511, 0xff983311),
            (512, 0x00112301),
            (513, 0x70707070),
            (514, 0xffffee88),
            (2100 - 1, 0xffffffff),
        ] {
            s.buf()[i] = px;
        }
        let words = area.capture(&s, base);
        let mut dst = vec![base; s.pixels().len()];
        paint(&words, &mut dst);
        assert!(s.pixels() == dst);
        assert!(words.len() < 14);
    }

    #[test]
    fn strip_stamps_are_lazy_bounded_and_match_fresh_scaled_logos() {
        use crate::charge::Weight;
        for dpi in [96, 120, 144, 168, 192, 216] {
            let mut s = Surface::new(54, 44, dpi).unwrap();
            let mut direct = Surface::new(54, 44, dpi).unwrap();
            for &(id, _, _) in crate::providers::CATALOG.iter().take(3) {
                for (i, (r, weight, light, thin)) in [
                    (R(1, 1, 18, 18), Weight::Bold, false, false),
                    (R(7, 3, 17, 17), Weight::Regular, true, false),
                    (R(13, 15, 21, 21), Weight::Fine, false, true),
                    (R(13, 15, 21, 21), Weight::Regular, false, true),
                    (R(-6, 13, 22, 22), Weight::Regular, false, false),
                ]
                .into_iter()
                .enumerate()
                {
                    for _ in 0..3 {
                        s.begin_strip();
                        direct.clear(0x01000000);
                        for panel in [&mut s, &mut direct] {
                            panel.set_thin_icons(thin);
                            panel.weighted_brand(r, id, light, weight);
                        }
                        assert!(s.pixels() == direct.pixels(), "{i} {dpi} {id} {r:?}");
                        assert!(s.stamps.words <= MAX_WORDS / 4);
                    }
                }
            }
            s.clear(0);
            s.begin_strip();
            s.mark(R(7, 5, 21, 21), Mark::Check, 0xffffff);
            assert!(s.stamps.entries.is_empty());
            s.begin_strip();
            s.mark(R(7, 5, 21, 21), Mark::Check, 0xffffff);
            assert!(!s.stamps.entries.is_empty());
        }
    }

    #[test]
    fn a_warm_path_is_skipped_and_unused_stamps_expire() {
        let mut s = Surface::new(32, 32, 144).unwrap();
        let r = R(5, 5, 22, 22);
        for warm in [false, true] {
            s.buf().fill(0xff191919);
            s.stamps.panel();
            s.cached_mark(r, Mark::Check, 0xffffff, 1.8, || {
                assert!(!warm, "warm icons must not rebuild paths");
                let mut p = tiny_skia::PathBuilder::new();
                p.move_to(6., 10.);
                p.line_to(12., 18.);
                p.line_to(24., 5.);
                p.finish()
            });
            assert!(s.stamps.words > 0 && s.stamps.words <= MAX_WORDS);
        }
        s.stamps.panel();
        s.stamps.panel();
        assert_eq!(s.stamps.words, 0);
        assert!(s.stamps.entries.is_empty());
    }
}
