//! Single-line URL editing. Selection and caret positions are UTF-8 byte
//! offsets, including when input arrives as UTF-16 WM_CHAR messages.
use std::ops::Range;

pub const LIMIT: usize = 16 * 1024;
// Even a window consisting entirely of astral characters fits 256 UTF-16 units.
const WINDOW: usize = 128;

#[derive(Default)]
pub struct Line {
    text: String,
    anchor: usize,
    caret: usize,
    high: Option<u16>,
    quality: std::cell::OnceCell<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Left,
    Right,
    Home,
    End,
    Delete,
    Backspace,
}

fn forbidden(ch: char) -> bool {
    ch.is_control()
        || matches!(ch,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{180e}' |
            '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' |
            '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' |
            '\u{e0001}' | '\u{e0020}'..='\u{e007f}'
        )
}

fn separator(ch: char) -> bool {
    ch.is_whitespace() || ":/\\.@?&=#;+,[]".contains(ch)
}

impl Line {
    pub fn value(&self) -> &str {
        &self.text
    }
    // A transfer can repaint the editor many times without changing its text.
    pub(crate) fn has_quality(&self) -> bool {
        *self
            .quality
            .get_or_init(|| super::Quality::available(&self.text))
    }
    pub fn caret(&self) -> usize {
        self.caret
    }
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
    pub fn selected(&self) -> &str {
        &self.text[self.range()]
    }
    pub fn all(&mut self) {
        self.anchor = 0;
        self.point(self.text.len(), true);
    }
    fn boundary(&self, position: usize) -> usize {
        let mut i = position.min(self.text.len());
        while !self.text.is_char_boundary(i) {
            i -= 1;
        }
        i
    }
    pub fn point(&mut self, position: usize, extend: bool) {
        self.high = None;
        self.caret = self.boundary(position);
        if !extend {
            self.anchor = self.caret;
        }
    }

    /// Reject a paste as a whole. Dropping characters or truncating a URL can
    /// change its destination. On failure both selection endpoints stay put.
    pub fn replace(&mut self, input: &str) -> bool {
        self.high = None;
        let range = self.range();
        let retained = self.text.len() - range.len();
        if input.len() > LIMIT - retained || input.chars().any(forbidden) {
            return false;
        }
        let end = range.start + input.len();
        self.quality.take();
        self.text.replace_range(range, input);
        self.point(end, false);
        true
    }

    pub fn character(&mut self, unit: u16) -> bool {
        let high = self.high.take();
        let ch = match unit {
            0xd800..=0xdbff => {
                self.high = Some(unit);
                return false;
            }
            0xdc00..=0xdfff => high.and_then(|h| char::decode_utf16([h, unit]).next()?.ok()),
            _ => char::from_u32(u32::from(unit)),
        };
        ch.is_some_and(|c| self.replace(c.encode_utf8(&mut [0; 4])))
    }

    // Ctrl moves between starts of URL components. A separator run such as
    // "://" is skipped as a unit and a hyphenated filename stays together.
    fn step(&self, left: bool, ctrl: bool) -> usize {
        if left {
            let before = &self.text[..self.caret];
            if ctrl {
                before
                    .trim_end_matches(separator)
                    .trim_end_matches(|c| !separator(c))
                    .len()
            } else {
                before.char_indices().next_back().map_or(0, |(i, _)| i)
            }
        } else {
            let after = &self.text[self.caret..];
            if ctrl {
                self.text.len()
                    - after
                        .trim_start_matches(|c| !separator(c))
                        .trim_start_matches(separator)
                        .len()
            } else {
                self.caret + after.chars().next().map_or(0, char::len_utf8)
            }
        }
    }
    pub fn key(&mut self, key: Key, shift: bool, ctrl: bool) {
        let range = self.range();
        match key {
            Key::Home => self.point(0, shift),
            Key::End => self.point(self.text.len(), shift),
            Key::Left | Key::Right => {
                let left = key == Key::Left;
                let next = if shift || range.is_empty() {
                    self.step(left, ctrl)
                } else if left {
                    range.start
                } else {
                    range.end
                };
                self.point(next, shift);
            }
            Key::Delete | Key::Backspace => {
                if range.is_empty() {
                    self.point(self.step(key == Key::Backspace, ctrl), true);
                }
                self.replace("");
            }
        }
    }

    fn forward(&self, range: Range<usize>) -> Stops {
        let start = range.start;
        Stops::new(
            start,
            self.text[range]
                .char_indices()
                .map(|(i, ch)| start + i + ch.len_utf8()),
        )
    }

    pub fn viewport(&self, width: i32, measure: impl Fn(&str) -> i32) -> Range<usize> {
        let c = self.caret;
        if width <= 0 || self.text.is_empty() {
            return c..c;
        }
        if self.text.len() <= WINDOW && measure(&self.text) <= width {
            return 0..self.text.len();
        }

        let left = Stops::new(c, self.text[..c].char_indices().rev().map(|(i, _)| i));
        let right = self.forward(c..self.text.len());
        // Keep a little context after the insertion point, take as much text
        // before it as fits, then fill any remaining space towards the end.
        let context = right.fit(0, 6, |end| measure(&self.text[c..end]) <= width / 4);
        let before = left.fit(0, WINDOW - context, |start| {
            measure(&self.text[start..right.at[context]]) <= width
        });
        let start = left.at[before];
        let after = right.fit(context, WINDOW - before, |end| {
            measure(&self.text[start..end]) <= width
        });
        start..right.at[after]
    }

    /// Map an x coordinate relative to the visible text's left edge to the
    /// nearest caret. Prefixes use the same shaping and scale as the renderer.
    pub fn closest(&self, x: i32, range: Range<usize>, measure: impl Fn(&str) -> i32) -> usize {
        let start = self.boundary(range.start);
        let end = self.boundary(range.end);
        if x <= 0 || end <= start {
            return start;
        }
        let stops = self.forward(start..end);
        let width = |i| measure(&self.text[start..i]);
        let i = stops.fit(0, WINDOW, |end| width(end) <= x);
        let a = stops.at[i];
        if i == stops.count {
            return a;
        }
        let b = stops.at[i + 1];
        if x.abs_diff(width(a)) < x.abs_diff(width(b)) {
            a
        } else {
            b
        }
    }
}

// Bound both the UTF-8 scan and the length of every DirectWrite call,
// independent of the total URL size. No heap allocation during hit testing.
struct Stops {
    at: [usize; WINDOW + 1],
    count: usize,
}
impl Stops {
    fn new(origin: usize, indices: impl Iterator<Item = usize>) -> Self {
        let mut at = [origin; WINDOW + 1];
        let mut count = 0;
        for i in indices.take(WINDOW) {
            count += 1;
            at[count] = i;
        }
        Self { at, count }
    }
    fn fit(&self, mut lo: usize, limit: usize, fits: impl Fn(usize) -> bool) -> usize {
        let mut hi = self.count.min(limit);
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if fits(self.at[mid]) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        lo
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn line(value: &str) -> Line {
        let mut line = Line::default();
        assert!(line.replace(value));
        line
    }

    #[test]
    fn selection_is_directional_and_offsets_are_utf8_boundaries() {
        let mut l = line("Aβ🌷文");
        l.point(usize::MAX, false);
        assert_eq!(l.caret(), l.value().len());
        l.key(Key::Left, true, false);
        l.key(Key::Left, true, false);
        assert_eq!(l.selected(), "🌷文");
        assert_eq!(l.caret(), 3);
        l.key(Key::Right, false, false);
        assert_eq!(l.caret(), l.value().len());
        l.point(5, false); // Inside the four-byte scalar.
        assert_eq!(l.caret(), 3);
        l.point(1, true);
        assert_eq!(l.selected(), "β");
        assert!(l.replace("界"));
        assert_eq!(l.value(), "A界🌷文");
        assert_eq!(l.caret(), 4);
        l.key(Key::Delete, false, false);
        l.key(Key::Backspace, false, false);
        assert_eq!(l.value(), "A文");
        l.key(Key::Home, true, false);
        assert_eq!(l.selected(), "A");
        l.key(Key::Left, false, false);
        assert_eq!(l.caret(), 0);
        l.key(Key::Backspace, false, false);
        l.key(Key::End, true, true);
        assert_eq!(l.selected(), "A文");
        l.key(Key::Delete, false, true);
        assert!(l.value().is_empty());
        l.key(Key::Delete, false, false);
        assert_eq!(l.range(), 0..0);
    }

    #[test]
    fn control_navigation_and_deletion_follow_url_parts() {
        let mut l = line("https://cdn.example/音楽/my-file.mp3?q=🌷#a");
        l.key(Key::Home, false, false);
        let parts = [
            "https", "cdn", "example", "音楽", "my-file", "mp3", "q", "🌷", "a",
        ];
        for part in parts {
            assert!(l.value()[l.caret()..].starts_with(part));
            l.key(Key::Right, false, true);
        }
        assert_eq!(l.caret(), l.value().len());
        for part in parts.into_iter().rev() {
            l.key(Key::Left, false, true);
            assert!(l.value()[l.caret()..].starts_with(part));
        }
        l.key(Key::Right, true, true);
        assert_eq!(l.selected(), "https://");
        l.key(Key::Right, false, false);
        l.key(Key::Delete, false, true);
        assert!(l.value().starts_with("https://example/"));
        l.key(Key::End, false, false);
        l.key(Key::Backspace, false, true);
        l.key(Key::Backspace, false, true);
        assert!(l.value().ends_with("?q="));
    }

    #[test]
    fn surrogate_pairs_only_commit_when_complete_and_at_the_same_position() {
        let mut l = line("old");
        l.all();
        assert!(!l.character(0xde00));
        assert!(!l.character(0xd83d));
        assert_eq!(l.selected(), "old");
        assert!(l.character(0xde00));
        assert_eq!(l.value(), "😀");
        assert!(!l.character(0xd83d));
        l.key(Key::Home, false, false);
        assert!(!l.character(0xde00));
        assert!(!l.character(0xd83d));
        assert!(l.character(b'x'.into()));
        assert!(!l.character(0xde00));
        assert_eq!(l.value(), "x😀");
        assert!(!l.character(0xd83d));
        l.point(0, false);
        assert!(!l.character(0xde00));
        assert!(!l.character(0xd83d));
        l.all();
        assert!(!l.character(0xde00));
        assert_eq!(l.selected(), "x😀");
    }

    #[test]
    fn invalid_or_oversized_input_cannot_replace_or_truncate_a_selection() {
        let mut l = line("abc");
        l.point(1, true);
        for ch in [
            '\n', '\r', '\t', '\0', '\u{85}', '\u{ad}', '\u{61c}', '\u{200b}', '\u{200d}',
            '\u{2028}', '\u{202e}', '\u{2066}', '\u{feff}',
        ] {
            assert!(!l.replace(&format!("x{ch}y")));
            assert!(!l.character(ch as u16));
            assert_eq!(l.value(), "abc");
            assert_eq!(l.selected(), "bc");
        }
        assert!(!l.replace(&"x".repeat(LIMIT)));
        assert_eq!(l.selected(), "bc");
        assert!(l.replace(&"x".repeat(LIMIT - 1)));
        assert_eq!(l.value().len(), LIMIT);
        assert!(!l.character(b'!'.into()));
        l.key(Key::Left, true, false);
        assert!(!l.replace("é"));
        assert_eq!(l.selected(), "x");
        assert!(l.replace(""));
        assert_eq!(l.caret(), LIMIT - 1);
    }

    #[test]
    fn viewport_fills_available_space_and_keeps_context_after_the_caret() {
        let width = |s: &str| s.chars().count() as i32;
        let mut l = line("абвгдеёжзи🌷");
        assert_eq!(&l.value()[l.viewport(4, width)], "жзи🌷");
        l.key(Key::Home, false, false);
        assert_eq!(&l.value()[l.viewport(4, width)], "абвг");
        l.point("абвгде".len(), false);
        assert_eq!(&l.value()[l.viewport(4, width)], "гдеё");
        assert_eq!(l.viewport(20, width), 0..l.value().len());
        assert_eq!(l.viewport(0, width), l.caret()..l.caret());
        assert_eq!(l.viewport(1, |_| 4), l.caret()..l.caret());
    }

    #[test]
    fn long_pastes_bound_shaping_work_and_hit_test_every_visible_stop() {
        let mut l = line(&"x界".repeat(LIMIT / 4));
        let calls = Cell::new(0);
        let measure = |s: &str| {
            assert!(s.chars().count() <= 128);
            calls.set(calls.get() + 1);
            // 4 pixels for x and 12 for 界.
            (s.len() * 4) as i32
        };
        for pos in [0, LIMIT / 2, LIMIT] {
            l.point(pos, false);
            calls.set(0);
            let visible = l.viewport(208, measure);
            assert!(calls.get() <= 20);
            assert!(visible.start <= pos && pos <= visible.end);
            assert_eq!(measure(&l.value()[visible.clone()]), 208);
            assert_eq!(l.closest(-5, visible.clone(), measure), visible.start);
            assert_eq!(l.closest(i32::MAX, visible.clone(), measure), visible.end);
            for (i, ch) in l.value()[visible.clone()].char_indices() {
                let x = i as i32 * 4;
                calls.set(0);
                assert_eq!(
                    l.closest(x + 1, visible.clone(), measure),
                    visible.start + i
                );
                assert!(calls.get() <= 10);
                let next = i + ch.len_utf8();
                assert_eq!(
                    l.closest(next as i32 * 4 - 1, visible.clone(), measure),
                    visible.start + next
                );
            }
            let wide = l.viewport(i32::MAX, measure);
            assert_eq!(l.value()[wide].chars().count(), 128);
        }
    }
}
