//! A surface usually repaints the same captions in the same order. Keep one
//! generation of cropped grayscale masks. Only colour can vary
//! without invalidating a mask. Hiding a window drops its surface and this data.
use super::{Color, Label, R, Surface, over};
use crate::i18n::{Language, language};

const MAX_BYTES: usize = 96 * 1024;
const MAX_RUNS: usize = 96;

// The same captions are often measured several times while moving
// between adjacent controls. Memoize one generation on this surface
// only, so neither titles nor device names outlive their window.
#[derive(Default)]
struct Widths {
    runs: Vec<Width>,
    used: usize,
}
struct Width {
    text: String,
    size: i32,
    weight: i32,
    advance: i32,
}

impl Widths {
    fn next_frame(&mut self, reset: bool) {
        self.runs.truncate(if reset { 0 } else { self.used });
        self.used = 0;
    }
    fn get(
        &mut self,
        text: &str,
        size: i32,
        weight: i32,
        measure: impl FnOnce() -> Option<i32>,
    ) -> Option<i32> {
        if text.len() > 128 || self.used >= MAX_RUNS {
            return measure();
        }
        let index = self.used;
        if let Some(entry) = self.runs.get_mut(index) {
            if entry.size != size || entry.weight != weight || entry.text != text {
                let advance = measure()?;
                entry.text.clear();
                entry.text.push_str(text);
                entry.size = size;
                entry.weight = weight;
                entry.advance = advance;
            }
        } else {
            let advance = measure()?;
            self.runs.push(Width {
                text: text.to_owned(),
                size,
                weight,
                advance,
            });
        }
        self.used += 1;
        Some(self.runs[index].advance)
    }
}

#[derive(Default)]
pub(super) struct Labels {
    widths: std::cell::RefCell<Widths>,
    runs: Vec<Run>,
    queued: usize,
    flushed: usize,
    bytes: usize,
    context: Option<(u32, Language)>,
    #[cfg(test)]
    hits: usize,
}

pub(super) struct Run {
    pub label: Label,
    pub ink: Option<Ink>,
}

impl Labels {
    pub fn measure(
        &self,
        dpi: u32,
        text: &str,
        size: i32,
        weight: i32,
        measure: impl FnOnce() -> Option<i32>,
    ) -> Option<i32> {
        if self.context != Some((dpi, language())) {
            return measure();
        }
        self.widths.borrow_mut().get(text, size, weight, measure)
    }

    pub fn clear(&mut self, dpi: u32) {
        let context = (dpi, language());
        self.widths
            .get_mut()
            .next_frame(self.context != Some(context));
        if self.context != Some(context) {
            self.runs.clear();
            self.bytes = 0;
            self.context = Some(context);
        } else {
            let keep = self.queued.min(MAX_RUNS);
            for item in self.runs.drain(keep..) {
                if let Some(ink) = item.ink {
                    self.bytes -= ink.alpha.len();
                }
            }
        }
        self.queued = 0;
        self.flushed = 0;
        #[cfg(test)]
        {
            self.hits = 0;
        }
    }

    pub fn push(&mut self, r: R, text: &str, size: i32, weight: i32, color: Color, align: u32) {
        let index = self.queued;
        self.queued += 1;
        if let Some(run) = self.runs.get_mut(index) {
            let old = &mut run.label;
            // Keep the rect in the key: translating by a DIP at fractional
            // scaling can alter the available width or height by one pixel.
            if old.rect == r
                && old.size == size
                && old.weight == weight
                && old.align == align
                && old.text == text
            {
                old.color = color;
                #[cfg(test)]
                {
                    self.hits += usize::from(run.ink.is_some());
                }
                return;
            }
            if let Some(ink) = run.ink.take() {
                self.bytes -= ink.alpha.len();
            }
            old.text.clear();
            old.text.push_str(text);
            old.rect = r;
            old.size = size;
            old.weight = weight;
            old.color = color;
            old.align = align;
            old.icon = weight == 0;
        } else {
            self.runs.push(Run {
                label: Label {
                    rect: r,
                    text: text.into(),
                    size,
                    weight,
                    color,
                    align,
                    icon: weight == 0,
                },
                ink: None,
            });
        }
    }

    pub fn pending(&self) -> &[Run] {
        &self.runs[self.flushed..self.queued]
    }

    pub fn flush(&mut self) -> (&mut [Run], &mut usize) {
        // Selectors and menus may flush more than once in the same frame.
        let start = self.flushed;
        self.flushed = self.queued;
        (&mut self.runs[start..self.queued], &mut self.bytes)
    }

    #[cfg(test)]
    pub fn hits(&self) -> usize {
        self.hits
    }
}

// Stack vertically at x=0. Even a whole-pixel horizontal offset can
// change DirectWrite's rounding of fractional glyph advances. The caller
// composites in original order and falls back per label if a batch fails.
pub(super) fn prime(
    fonts: &super::typeface::Fonts,
    mask: &mut Surface,
    dpi: u32,
    runs: &mut [Run],
    bytes: &mut usize,
) {
    let mut next = 0;
    while next < runs.len() && *bytes < MAX_BYTES {
        let mut slots = [(0, R::default()); 12];
        let (mut count, mut y) = (0, 0);
        let start = next;
        for (i, run) in runs.iter().enumerate().skip(start) {
            if run.ink.is_some() {
                continue;
            }
            let r = run.label.rect.scaled(dpi);
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w <= 0 || h <= 0 {
                continue;
            }
            if y + h > mask.h as i32 || w > mask.w as i32 {
                break;
            }
            slots[count] = (i, R(0, y, w, h));
            y += h;
            next = i + 1;
            count += 1;
            if count == slots.len() {
                break;
            }
        }
        if count == 0 {
            break;
        }
        if count == 1 {
            continue;
        }
        let batch = &slots[..count];
        if !fonts.masks(mask, dpi, batch.iter().map(|&(i, r)| (&runs[i].label, r))) {
            break;
        }
        for &(i, area) in batch {
            runs[i].ink = Ink::capture(mask, area, bytes);
        }
    }
}

pub(super) struct Ink {
    rect: R,
    alpha: Box<[u8]>,
}

impl Ink {
    pub fn capture(mask: &Surface, R(x, y, w, h): R, bytes: &mut usize) -> Option<Self> {
        if *bytes >= MAX_BYTES {
            return None;
        }
        let stride = mask.w;
        let src = &mask.pixels()[y as usize * stride..];
        let origin = x as usize;
        let (mut left, mut top, mut right, mut bottom) = (w as usize, h as usize, 0, 0);
        for (y, line) in src.chunks_exact(stride).take(h as usize).enumerate() {
            let line = &line[origin..origin + w as usize];
            if let Some(x) = line.iter().position(|v| v & 255 != 0) {
                left = left.min(x);
                top = top.min(y);
                right = right.max(line.iter().rposition(|v| v & 255 != 0)? + 1);
                bottom = y + 1;
            }
        }
        if right <= left {
            return None;
        }
        let length = (right - left) * (bottom - top);
        if length > MAX_BYTES - *bytes {
            return None;
        }
        let mut alpha = Vec::with_capacity(length);
        for y in top..bottom {
            alpha.extend(
                src[y * stride + origin + left..y * stride + origin + right]
                    .iter()
                    .map(|&v| v as u8),
            );
        }
        *bytes += length;
        Some(Self {
            rect: R(
                left as i32,
                top as i32,
                (right - left) as i32,
                (bottom - top) as i32,
            ),
            alpha: alpha.into_boxed_slice(),
        })
    }

    pub fn paint(&self, dst: &mut [u32], stride: usize, x: i32, y: i32, color: Color) {
        let R(left, top, width, _) = self.rect;
        let x = x + left;
        let y = y + top;
        let start = (-x).clamp(0, width) as usize;
        let end = (stride as i32 - x).clamp(0, width) as usize;
        if start >= end {
            return;
        }
        for (j, row) in self.alpha.chunks_exact(width as usize).enumerate() {
            let dy = (y + j as i32) as usize;
            if dy >= dst.len() / stride {
                continue;
            }
            let at = dy * stride + (x + start as i32) as usize;
            for (p, &a) in dst[at..at + end - start].iter_mut().zip(&row[start..end]) {
                if a != 0 {
                    *p = over(*p, color, a.into());
                }
            }
        }
    }
}

#[cfg(test)]
mod width_tests {
    use super::*;
    #[test]
    fn only_reuse_exact_measurements_in_the_same_context() {
        let mut labels = Labels::default();
        labels.clear(120);
        let width = |l: &Labels, dpi, size, weight, text: &str| {
            l.measure(dpi, text, size, weight, || Some(37))
        };
        assert_eq!(width(&labels, 120, 14, 500, "A"), Some(37));
        labels.clear(120);
        assert_eq!(
            labels.measure(120, "A", 14, 500, || panic!("expected a warm measurement")),
            Some(37)
        );
        for (dpi, size, weight, text) in [
            (120, 14, 600, "A"),
            (120, 14, 600, "B"),
            (120, 13, 600, "B"),
            (144, 13, 600, "B"),
        ] {
            labels.clear(dpi);
            assert_eq!(labels.measure(dpi, text, size, weight, || None), None);
            assert_eq!(width(&labels, dpi, size, weight, text), Some(37));
        }
        labels.clear(144);
        for _ in 0..MAX_RUNS * 2 {
            assert_eq!(width(&labels, 144, 14, 600, "Title"), Some(37));
        }
        assert_eq!(labels.widths.get_mut().runs.len(), MAX_RUNS);
        labels.clear(144);
        labels.clear(144);
        assert!(labels.widths.get_mut().runs.is_empty());
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    use crate::i18n::set_language;

    #[test]
    fn horizontal_origin_survives_fractional_glyph_advances() {
        let saved = language();
        set_language(Language::En);
        let fonts = super::super::typeface::Fonts::new();
        let mut sheet = Surface::new(401, 162, 96).unwrap();
        let mut reference = Surface::new(401, 162, 96).unwrap();
        for (dpi, slot, text, align, size, weight) in [
            (
                96,
                R(0, 0, 163, 36),
                "All players",
                super::super::DT_RIGHT,
                13,
                530,
            ),
            (120, R(0, 0, 119, 38), "AI limits", 0, 14, 500),
        ] {
            let mut labels = Labels::default();
            labels.clear(dpi);
            let first = if dpi == 96 { R(0, 0, 86, 36) } else { slot };
            for (r, caption) in [(first, "A"), (slot, text)] {
                labels.push(r, caption, size, weight, 0xffffff, align);
            }
            let (runs, bytes) = labels.flush();
            prime(&fonts, &mut sheet, dpi, runs, bytes);
            let rect = slot.scaled(dpi);
            assert!(fonts.mask(&mut reference, &runs[1].label, dpi));
            let ink = Ink::capture(&reference, R(0, 0, rect.right, rect.bottom), &mut 0).unwrap();
            let batch = runs[1].ink.as_ref().unwrap();
            assert_eq!(ink.rect, batch.rect);
            assert!(ink.alpha == batch.alpha, "{text} at {dpi}");
        }
        set_language(saved);
    }

    #[test]
    fn clipped_and_aligned_labels_match_individual_directwrite_calls() {
        let saved = language();
        let fonts = super::super::typeface::Fonts::new();
        let mut sheet = Surface::new(720, 184, 96).unwrap();
        let mut individual = Surface::new(720, 184, 96).unwrap();
        for lang in Language::ALL {
            set_language(lang);
            for dpi in [96, 120, 144, 168, 192] {
                let mut labels = Labels::default();
                labels.clear(dpi);
                for (i, text) in [
                    lang.native_name(),
                    "12:03",
                    "75%",
                    "Show multiple players",
                    "Япон語",
                    "صوت",
                    "Альбом 🎧",
                    "𝄞",
                    "Übersicht",
                    "e\u{301}",
                    "…..",
                    "⚙",
                ]
                .into_iter()
                .enumerate()
                {
                    labels.push(
                        R(17 + i as i32, 6, 74 + (i % 3) as i32, 24),
                        text,
                        14,
                        if i == 11 { 0 } else { 600 },
                        0xffffff,
                        [0, super::super::DT_CENTER, super::super::DT_RIGHT][i % 3],
                    );
                }
                let (runs, bytes) = labels.flush();
                prime(&fonts, &mut sheet, dpi, runs, bytes);
                for (i, run) in runs.iter().enumerate() {
                    let rect = run.label.rect.scaled(dpi);
                    assert!(fonts.mask(&mut individual, &run.label, dpi));
                    let area = R(0, 0, rect.right - rect.left, rect.bottom - rect.top);
                    let single = Ink::capture(&individual, area, &mut 0);
                    let data = |ink: &Ink| (ink.rect, ink.alpha.clone());
                    assert!(
                        run.ink.as_ref().map(data) == single.as_ref().map(data),
                        "{lang:?} {dpi} {i}"
                    );
                }
            }
        }
        set_language(saved);
    }
}
