const MAX_NAME_SCALARS: usize = 24;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameEdit {
    text: String,
    selected: bool,
    pending_high: Option<u16>,
}

impl NameEdit {
    pub fn new(old: &str) -> Self {
        let text = sanitize(old);
        let selected = !text.is_empty();
        Self {
            text,
            selected,
            pending_high: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn selected(&self) -> bool {
        self.selected
    }

    pub fn select_all(&mut self) {
        self.pending_high = None;
        self.selected = !self.text.is_empty();
    }

    pub fn input(&mut self, code: u16) -> bool {
        if (0xD800..=0xDBFF).contains(&code) {
            self.pending_high = Some(code);
            return false;
        }

        if (0xDC00..=0xDFFF).contains(&code) {
            let Some(high) = self.pending_high.take() else {
                return false;
            };
            return match char::decode_utf16([high, code]).next() {
                Some(Ok(ch)) => self.push_char(ch),
                _ => false,
            };
        }

        self.pending_high = None;
        let Some(ch) = char::from_u32(u32::from(code)) else {
            return false;
        };
        self.push_char(ch)
    }

    pub fn backspace(&mut self) -> bool {
        self.pending_high = None;
        if self.selected {
            self.selected = false;
            if self.text.is_empty() {
                return false;
            }
            self.text.clear();
            return true;
        }
        self.text.pop().is_some()
    }

    pub fn replace(&mut self, text: &str) {
        self.pending_high = None;
        let next = sanitize(text);
        if !next.is_empty() {
            self.text = next;
            self.selected = false;
        }
    }

    pub fn finish(&self) -> String {
        self.text.trim().to_owned()
    }

    fn push_char(&mut self, ch: char) -> bool {
        if is_ignored(ch) {
            return false;
        }
        if self.selected {
            if ch.is_whitespace() {
                return false;
            }
            self.text.clear();
            self.text.push(ch);
            self.selected = false;
            return true;
        }
        if self.text.is_empty() && ch.is_whitespace() {
            return false;
        }
        if self.text.chars().count() >= MAX_NAME_SCALARS {
            return false;
        }
        self.text.push(ch);
        true
    }
}

pub fn sanitize(value: &str) -> String {
    let mut out = String::new();
    let mut count = 0;

    for ch in value.chars() {
        if is_newline(ch) {
            break;
        }
        if is_ignored(ch) {
            continue;
        }
        if count == 0 && ch.is_whitespace() {
            continue;
        }
        out.push(ch);
        count += 1;
        if count == MAX_NAME_SCALARS {
            break;
        }
    }

    let trimmed_len = out.trim_end().len();
    out.truncate(trimmed_len);
    out
}

fn is_newline(ch: char) -> bool {
    matches!(ch, '\n' | '\r' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

pub(super) fn is_ignored(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{00AD}'
                | '\u{061C}'
                | '\u{200B}'
                | '\u{2060}'
                | '\u{200E}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

#[cfg(test)]
mod tests {
    use super::{MAX_NAME_SCALARS, NameEdit, sanitize};

    #[test]
    fn new_selects_sanitized_text() {
        let edit = NameEdit::new("  Lamp\nSecond  ");
        assert_eq!(edit.text(), "Lamp");
        assert!(edit.selected());

        let empty = NameEdit::new("  \u{0007}\u{202E}\u{FEFF}");
        assert_eq!(empty.text(), "");
        assert!(!empty.selected());
    }

    #[test]
    fn ctrl_a_ignored_and_select_all_replaces_or_clears() {
        let mut edit = NameEdit::new("Desk");
        assert!(edit.input(u16::from(b'!')));
        assert_eq!(edit.text(), "!");
        assert!(!edit.selected());

        assert!(!edit.input(0x0001));
        assert_eq!(edit.text(), "!");

        edit.select_all();
        assert!(edit.selected());
        assert!(edit.input(u16::from(b'A')));
        assert_eq!(edit.text(), "A");
        assert!(!edit.selected());

        edit.select_all();
        assert!(edit.backspace());
        assert_eq!(edit.text(), "");
        assert!(!edit.selected());
        assert!(!edit.backspace());

        edit.select_all();
        assert!(!edit.selected());
    }

    #[test]
    fn surrogate_pairs_and_mismatches() {
        let mut edit = NameEdit::new("Old");

        assert!(!edit.input(0xD83D));
        assert_eq!(edit.text(), "Old");
        assert!(edit.selected());

        assert!(edit.input(0xDE00));
        assert_eq!(edit.text(), "😀");
        assert!(!edit.selected());

        // Lone low surrogate is ignored.
        assert!(!edit.input(0xDE00));
        assert_eq!(edit.text(), "😀");

        // High followed by high uses the second high surrogate and appends without selection.
        assert!(!edit.input(0xD83D));
        assert!(!edit.input(0xD83E));
        assert!(edit.input(0xDD16));
        assert_eq!(edit.text(), "😀🤖");

        // High followed by BMP drops the orphaned high surrogate.
        assert!(!edit.input(0xD83D));
        assert!(edit.input(u16::from(b'x')));
        assert_eq!(edit.text(), "😀🤖x");

        // Control char breaks pending high surrogate so later low is ignored.
        edit.select_all();
        assert!(!edit.input(0xD83D));
        assert!(!edit.input(0x0008));
        assert!(!edit.input(0xDE00));
        assert_eq!(edit.text(), "😀🤖x");
        assert!(edit.selected());

        // Backspace clears pending high surrogate and deletes selection.
        assert!(!edit.input(0xD83D));
        assert!(edit.backspace());
        assert!(!edit.input(0xDE00));
        assert_eq!(edit.text(), "");
    }

    #[test]
    fn zero_width_only_input_never_hides_the_device() {
        let mut edit = NameEdit::new("Гарнитура");
        edit.replace("\u{200b}\u{2060}\u{ad}");
        assert_eq!(edit.text(), "Гарнитура");
        edit.replace("Мышка\u{200b} 2");
        assert_eq!(edit.text(), "Мышка 2");
    }
    #[test]
    fn invalid_characters_ignored() {
        let mut edit = NameEdit::new("");
        let bad = [
            0x0000, 0x0001, 0x0008, 0x0009, 0x000A, 0x000D, 0x001B, 0x007F, 0x0085, 0x009F, 0x061C,
            0x200E, 0x200F, 0x2028, 0x2029, 0x202A, 0x202B, 0x202C, 0x202D, 0x202E, 0x2066, 0x2067,
            0x2068, 0x2069, 0xFEFF,
        ];
        for code in bad {
            assert!(!edit.input(code), "expected U+{code:04X} to be ignored");
        }
        assert_eq!(edit.text(), "");

        let cleaned = sanitize("A\0\x08\t\u{061C}\u{200E}\u{202E}\u{2066}\u{2069}\u{FEFF}B");
        assert_eq!(cleaned, "AB");
    }

    #[test]
    fn leading_whitespace_rejected_and_finish_trims() {
        let mut edit = NameEdit::new("Mic");
        assert!(!edit.input(u16::from(b' ')));
        assert!(!edit.input(0x00A0));
        assert!(!edit.input(0x2003));
        assert_eq!(edit.text(), "Mic");
        assert!(edit.selected());

        assert!(edit.backspace());
        assert!(!edit.input(u16::from(b' ')));
        assert_eq!(edit.text(), "");

        assert!(edit.input(u16::from(b'A')));
        assert!(edit.input(u16::from(b' ')));
        assert!(edit.input(u16::from(b'B')));
        assert!(edit.input(u16::from(b' ')));
        assert_eq!(edit.text(), "A B ");
        assert_eq!(edit.finish(), "A B");

        edit.replace("   \t\r\nIgnored");
        assert_eq!(edit.text(), "A B ");

        edit.replace("\u{0008}\u{202E}\u{FEFF}");
        assert_eq!(edit.text(), "A B ");

        edit.select_all();
        assert!(!edit.input(0xD83D));
        edit.replace("  Desk Mic  \nSecond line");
        assert_eq!(edit.text(), "Desk Mic");
        assert!(!edit.selected());
        assert!(!edit.input(0xDE00));
        assert_eq!(edit.text(), "Desk Mic");
    }

    #[test]
    fn cap_utf8_boundaries_and_long_inputs() {
        let mut edit = NameEdit::new("");
        for _ in 0..MAX_NAME_SCALARS {
            assert!(!edit.input(0xD83C));
            assert!(edit.input(0xDFA7));
        }
        assert_eq!(edit.text().chars().count(), MAX_NAME_SCALARS);
        assert!(!edit.input(u16::from(b'x')));
        assert!(edit.backspace());
        assert_eq!(edit.text().chars().count(), MAX_NAME_SCALARS - 1);

        let long_spaces = format!("{}{}", " ".repeat(100_000), "🎧".repeat(100));
        let sanitized = sanitize(&long_spaces);
        assert_eq!(sanitized.chars().count(), MAX_NAME_SCALARS);
        assert!(sanitized.chars().all(|c| c == '🎧'));

        let long_controls = format!("{}ok", "\0".repeat(100_000));
        assert_eq!(sanitize(&long_controls), "ok");

        let long_gap = format!("a{}b", " ".repeat(30));
        assert_eq!(sanitize(&long_gap), "a");

        assert_eq!(sanitize("one\rtwo"), "one");
        assert_eq!(sanitize("one\u{0085}two"), "one");
        assert_eq!(sanitize("one\u{2028}two"), "one");
        assert_eq!(sanitize("one\u{2029}two"), "one");

        let mut cyrillic = NameEdit::new(&"я".repeat(40));
        assert_eq!(cyrillic.text().chars().count(), MAX_NAME_SCALARS);
        assert!(cyrillic.selected());
        assert!(cyrillic.input(u16::from(b'Z')));
        assert_eq!(cyrillic.text(), "Z");
    }
}
