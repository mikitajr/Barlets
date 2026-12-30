//! A single Spotify command, never a macro or unbounded string.
/// Observed on the current Spotify track only. Unconfirmed means a command
/// was attempted and no trustworthy change was visible before the deadline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Favorite {
    #[default]
    Unknown,
    Saved,
    Absent,
    Unconfirmed,
}
impl Favorite {
    pub fn from_observation(saved: bool) -> Self {
        if saved { Self::Saved } else { Self::Absent }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => crate::tr!(system_unknown),
            Self::Saved => crate::tr!(system_favorites),
            Self::Absent => crate::tr!(system_absent),
            Self::Unconfirmed => crate::tr!(system_unconfirmed),
        }
    }
}

/// Only these explicit opt-in presets may be registered system-wide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicKey {
    #[default]
    Off,
    CtrlAltM,
    CtrlShiftM,
}
impl MicKey {
    pub fn matches(self, chord: Chord) -> bool {
        match self {
            Self::Off => false,
            Self::CtrlAltM | Self::CtrlShiftM => {
                chord.ctrl
                    && chord.key == b'M' as u16
                    && chord.alt == (self == Self::CtrlAltM)
                    && chord.shift == (self == Self::CtrlShiftM)
            }
        }
    }
}

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub struct Chord {
    ctrl: bool,
    alt: bool,
    shift: bool,
    key: u16,
}

impl Chord {
    pub const DEFAULT: Self = Self {
        ctrl: false,
        alt: true,
        shift: true,
        key: b'B' as u16,
    };

    pub fn parse(input: &str) -> Option<Self> {
        if input.len() > 90
            || input
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        {
            return None;
        }
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        let mut parts = input.split('+').peekable();
        while let Some(raw) = parts.next() {
            let part = raw.trim();
            if part.is_empty() {
                return None;
            }
            if parts.peek().is_some() {
                let slot = if eq_ci(part, "ctrl", "контрол") || part.eq_ignore_ascii_case("control")
                {
                    &mut ctrl
                } else if eq_ci(part, "alt", "альт") {
                    &mut alt
                } else if eq_ci(part, "shift", "шифт") {
                    &mut shift
                } else {
                    return None;
                };
                if core::mem::replace(slot, true) {
                    return None;
                }
            } else {
                return Self::from_parts(ctrl, alt, shift, parse_key(part)?);
            }
        }
        None
    }

    pub fn from_parts(ctrl: bool, alt: bool, shift: bool, key: u16) -> Option<Self> {
        let vk = u8::try_from(key).ok()?;
        let valid = vk.is_ascii_uppercase() || vk.is_ascii_digit();
        let blocked = ctrl && !alt && matches!(vk, b'X' | b'C' | b'V' | b'Z' | b'W' | b'Q');
        (valid && (ctrl || alt) && !blocked).then_some(Self {
            ctrl,
            alt,
            shift,
            key,
        })
    }

    pub fn keys(self) -> impl DoubleEndedIterator<Item = u16> + Clone {
        // Virtual-key codes are independent of the current keyboard layout.
        [
            self.ctrl.then_some(0x11),
            self.alt.then_some(0x12),
            self.shift.then_some(0x10),
            Some(self.key),
        ]
        .into_iter()
        .flatten()
    }

    pub fn label(self) -> String {
        let mut out = String::with_capacity(22);
        for (on, name) in [
            (self.ctrl, "Ctrl + "),
            (self.alt, "Alt + "),
            (self.shift, "Shift + "),
        ] {
            if on {
                out.push_str(name);
            }
        }
        if let Some(ch) = u8::try_from(self.key)
            .ok()
            .filter(u8::is_ascii_alphanumeric)
        {
            out.push(ch.to_ascii_uppercase() as char);
        }
        out
    }
}

fn ru_lower(c: char) -> char {
    match c {
        'А'..='Я' => char::from_u32(c as u32 + 32).unwrap_or(c),
        'Ё' => 'ё',
        _ => c,
    }
}

fn eq_ci(s: &str, ascii: &str, ru: &str) -> bool {
    s.eq_ignore_ascii_case(ascii) || s.chars().map(ru_lower).eq(ru.chars())
}

fn parse_key(token: &str) -> Option<u16> {
    let mut chars = token.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let key = match ch {
        '0'..='9' | 'A'..='Z' => ch as u8,
        'a'..='z' => ch.to_ascii_uppercase() as u8,
        _ => match ru_lower(ch) {
            'й' => b'Q',
            'ц' => b'W',
            'у' => b'E',
            'к' => b'R',
            'е' => b'T',
            'н' => b'Y',
            'г' => b'U',
            'ш' => b'I',
            'щ' => b'O',
            'з' => b'P',
            'ф' => b'A',
            'ы' => b'S',
            'в' => b'D',
            'а' => b'F',
            'п' => b'G',
            'р' => b'H',
            'о' => b'J',
            'л' => b'K',
            'д' => b'L',
            'я' => b'Z',
            'ч' => b'X',
            'с' => b'C',
            'м' => b'V',
            'и' => b'B',
            'т' => b'N',
            'ь' => b'M',
            _ => return None,
        },
    };
    Some(u16::from(key))
}

#[cfg(test)]
mod tests {
    use super::Chord;

    #[test]
    fn rejects_windows_modifier_only_and_script_text() {
        for value in [
            "Alt+",
            "Alt+Shift",
            "Win+L",
            "Alt+F4",
            "Alt+Shift+F6",
            "Ctrl+Alt+Del",
            "Alt + \u{202e}B",
            "Alt+B, Ctrl+V",
        ] {
            assert!(Chord::parse(value).is_none());
        }
    }
    #[test]
    fn parses_canonical_aliases_order_and_roundtrips() {
        assert_eq!(Chord::DEFAULT.label(), "Alt + Shift + B");
        for s in [
            "Alt + Shift + B",
            "shift+alt+b",
            "Шифт + Альт + И",
            "АЛЬТ+шифт+и",
        ] {
            let chord = Chord::parse(s).unwrap();
            assert_eq!(chord, Chord::DEFAULT);
            assert_eq!(Chord::parse(&chord.label()), Some(chord));
        }
        assert_eq!(
            Chord::parse("Shift + Control + Alt + 9").unwrap().label(),
            "Ctrl + Alt + Shift + 9"
        );
        assert_eq!(Chord::parse("Контрол + 0").unwrap().label(), "Ctrl + 0");
        assert_eq!(
            Chord::parse(&format!("{}Ctrl + B", " ".repeat(82)))
                .unwrap()
                .label(),
            "Ctrl + B"
        );
    }

    #[test]
    fn rejects_invalid_unsafe_and_oversized_inputs() {
        for s in [
            "",
            "   ",
            "B",
            "Shift + B",
            "Ctrl",
            "B + Ctrl",
            "Ctrl + B + Alt",
            "Ctrl + Ctrl + B",
            "Ctrl + Control + B",
            "Ctrl + Контрол + B",
            "Alt + Альт + B",
            "Shift + Шифт + B",
            "Ctrl + X",
            "Ctrl + C",
            "Ctrl + V",
            "Ctrl + Z",
            "Ctrl + W",
            "Ctrl + Q",
            "Ctrl + Shift + Z",
            "Ctrl + Ч",
            "Ctrl + С",
            "Ctrl + М",
            "Ctrl + Я",
            "Ctrl + Ц",
            "Ctrl + Й",
            "Win + B",
            "Super + B",
            "Meta + B",
            "Ctrl + ;",
            "Ctrl + Б",
            "Ctrl + Ё",
            "Ctrl + F1",
            "Ctrl + AB",
            "Ctrl + + B",
            "Ctrl + B +",
            "+ Ctrl + B",
            "Ctrl + B\n",
            "Ctrl\t+\tB",
            "Ctrl + Alt + \u{2028}B",
        ] {
            assert_eq!(Chord::parse(s), None, "expected reject for {s:?}");
        }
        assert_eq!(Chord::parse(&format!("{}Ctrl + B", " ".repeat(83))), None);
        assert_eq!(Chord::parse(&"A".repeat(100_000)), None);
        assert_eq!(Chord::from_parts(true, false, false, b'b' as u16), None);
        assert_eq!(Chord::from_parts(false, false, true, b'B' as u16), None);
    }
}
