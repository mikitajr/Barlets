//! A surface usually repaints the same captions in the same order. Keep one
//! generation of cropped grayscale masks. Only colour can vary
//! without invalidating a mask. Hiding a window drops its surface and this data.
use super::{Color, Label, R, Surface, over};
use crate::i18n::{Language, language};

const MAX_BYTES: usize = 96 * 1024;
const MAX_RUNS: usize = 96;

#[derive(Default)]
pub(super) struct Labels {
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
    pub fn clear(&mut self, dpi: u32) {
        let context = (dpi, language());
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

pub(super) struct Ink {
    rect: R,
    alpha: Box<[u8]>,
}

impl Ink {
    pub fn capture(mask: &Surface, w: i32, h: i32, bytes: &mut usize) -> Option<Self> {
        if *bytes >= MAX_BYTES {
            return None;
        }
        let stride = mask.w;
        let src = mask.pixels();
        let (mut left, mut top, mut right, mut bottom) = (w as usize, h as usize, 0, 0);
        for (y, line) in src.chunks_exact(stride).take(h as usize).enumerate() {
            let line = &line[..w as usize];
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
                src[y * stride + left..y * stride + right]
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
