//! User-assigned system hotkeys.
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    VK_A, VK_BACK, VK_DELETE, VK_F1, VK_F4, VK_F12, VK_F24, VK_NUMPAD0, VK_NUMPAD9, VK_Z,
};

/// Declaration order is also the order in Settings. Persist names, never these indices.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum HotkeyAction {
    Downloads,
    Limits,
    Battery,
    Media,
    Mixer,
    Speed,
    Settings,
    Microphone,
    Brightness,
    Timers,
    System,
    NextProfile,
}
impl HotkeyAction {
    pub const ALL: [Self; 12] = [
        Self::Downloads,
        Self::Limits,
        Self::Battery,
        Self::Media,
        Self::Mixer,
        Self::Speed,
        Self::Settings,
        Self::Microphone,
        Self::Brightness,
        Self::Timers,
        Self::System,
        Self::NextProfile,
    ];
}

/// Temporary key state exists only while a recording row is selected.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recording {
    pub action: HotkeyAction,
    pub held: Modifiers,
}

/// Kept for the existing microphone preference and callers.
pub type MicKey = Hotkey;

/// A system-wide opt-in. The inner chord stays private because function
/// and numpad keys are allowed here but must never be sent to Spotify.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Hotkey(Option<Chord>);

#[allow(non_upper_case_globals)] // Preserve the original public variant names.
impl Hotkey {
    pub const Off: Self = Self(None);
    pub const CtrlAltM: Self = Self(Some(Chord {
        ctrl: true,
        alt: true,
        shift: false,
        key: b'M' as u16,
    }));
    pub const CtrlShiftM: Self = Self(Some(Chord {
        ctrl: true,
        alt: false,
        shift: true,
        key: b'M' as u16,
    }));

    pub fn capture(ctrl: bool, alt: bool, shift: bool, key: u16) -> Option<Self> {
        if matches!(key, VK_BACK | VK_DELETE) {
            (!ctrl && !alt && !shift).then_some(Self::Off)
        } else {
            Self::from_parts(ctrl, alt, shift, key)
        }
    }

    pub fn from_parts(ctrl: bool, alt: bool, shift: bool, key: u16) -> Option<Self> {
        let chord = match key {
            // F12 is reserved for the debugger. Keep window shortcuts available.
            VK_F12 => return None,
            VK_F4 if alt || ctrl => return None,
            VK_NUMPAD0..=VK_NUMPAD9 if !ctrl && !alt => return None,
            // Explicit three-key assignments are distinct from editing shortcuts.
            // Keep the stricter dispatch rules for Spotify's synthetic key events.
            VK_A..=VK_Z if ctrl && shift => Chord {
                ctrl,
                alt,
                shift,
                key,
            },
            VK_F1..=VK_F24 | VK_NUMPAD0..=VK_NUMPAD9 => Chord {
                ctrl,
                alt,
                shift,
                key,
            },
            _ => Chord::from_parts(ctrl, alt, shift, key)?,
        };
        Some(Self(Some(chord)))
    }

    pub fn parts(self) -> Option<(bool, bool, bool, u16)> {
        self.0.map(|c| (c.ctrl, c.alt, c.shift, c.key))
    }

    pub fn matches(self, chord: Chord) -> bool {
        self.0 == Some(chord)
    }

    pub fn label(self) -> String {
        self.0
            .map_or_else(|| crate::tr!(cfg_off).into(), Chord::label)
    }
}

impl TryFrom<String> for Hotkey {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "off" => Ok(Self::Off),
            "ctrl_alt_m" => Ok(Self::CtrlAltM),
            "ctrl_shift_m" => Ok(Self::CtrlShiftM),
            text => Chord::parse_parts(text)
                .and_then(|(ctrl, alt, shift, key)| Self::from_parts(ctrl, alt, shift, key))
                .ok_or("invalid hotkey"),
        }
    }
}

impl From<Hotkey> for String {
    fn from(value: Hotkey) -> Self {
        match value {
            Hotkey::Off => "off".into(),
            Hotkey::CtrlAltM => "ctrl_alt_m".into(),
            Hotkey::CtrlShiftM => "ctrl_shift_m".into(),
            _ => value.label(),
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
        let (ctrl, alt, shift, key) = Self::parse_parts(input)?;
        Self::from_parts(ctrl, alt, shift, key)
    }

    fn parse_parts(input: &str) -> Option<(bool, bool, bool, u16)> {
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
                return Some((ctrl, alt, shift, parse_key(part)?));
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
        use std::fmt::Write;
        let mut out = String::with_capacity(26);
        for (on, name) in [
            (self.ctrl, "Ctrl + "),
            (self.alt, "Alt + "),
            (self.shift, "Shift + "),
        ] {
            if on {
                out.push_str(name);
            }
        }
        match self.key {
            VK_F1..=VK_F24 => write!(out, "F{}", self.key - VK_F1 + 1).unwrap(),
            VK_NUMPAD0..=VK_NUMPAD9 => write!(out, "Num {}", self.key - VK_NUMPAD0).unwrap(),
            _ => out.push(self.key as u8 as char),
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
    if let Some(number) = token.strip_prefix("Num ") {
        let [digit @ b'0'..=b'9'] = number.as_bytes() else {
            return None;
        };
        return Some(VK_NUMPAD0 + u16::from(digit - b'0'));
    }
    if let Some(number) = token.strip_prefix(['F', 'f'])
        && !number.is_empty()
    {
        let index = number.parse::<u16>().ok()?;
        return (!number.starts_with('0') && (1..=24).contains(&index)).then(|| VK_F1 + index - 1);
    }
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
    use super::{Chord, Hotkey, HotkeyAction};

    #[test]
    fn new_actions_append_to_stable_legacy_indices_and_persist_names() {
        let names = [
            "downloads",
            "limits",
            "battery",
            "media",
            "mixer",
            "speed",
            "settings",
            "microphone",
            "brightness",
            "timers",
            "system",
            "next_profile",
        ];
        assert_eq!(HotkeyAction::ALL.len(), names.len());
        for (index, (action, name)) in HotkeyAction::ALL.into_iter().zip(names).enumerate() {
            assert_eq!(action as usize, index);
            assert_eq!(serde_json::to_value(action).unwrap(), name);
            assert_eq!(
                serde_json::from_value::<HotkeyAction>(name.into()).unwrap(),
                action
            );
        }
    }

    #[test]
    fn only_a_plain_erase_key_clears_the_microphone_binding() {
        for key in [super::VK_DELETE, super::VK_BACK] {
            assert_eq!(Hotkey::capture(false, false, false, key), Some(Hotkey::Off));
            for mask in 1..8 {
                assert_eq!(
                    Hotkey::capture(mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, key),
                    None
                );
            }
        }
        assert_eq!(
            Hotkey::capture(true, true, false, b'M' as u16),
            Some(Hotkey::CtrlAltM)
        );
    }

    #[test]
    fn microphone_hotkey_records_vk_codes_and_restores_the_same_chord() {
        for (ctrl, alt, shift, key, label) in [
            (true, false, false, 0x4b, "Ctrl + K"),
            (false, true, true, 0x39, "Alt + Shift + 9"),
            (true, true, true, 0x41, "Ctrl + Alt + Shift + A"),
            (false, false, false, 0x70, "F1"),
            (false, false, true, 0x7a, "Shift + F11"),
            (true, true, false, 0x87, "Ctrl + Alt + F24"),
            (false, true, false, 0x61, "Alt + Num 1"),
        ] {
            let mic = Hotkey::from_parts(ctrl, alt, shift, key).unwrap();
            assert_eq!(mic.label(), label);
            assert_eq!(mic.parts(), Some((ctrl, alt, shift, key)));
            let written = serde_json::to_value(mic).unwrap();
            assert_eq!(written, label);
            assert_eq!(serde_json::from_value::<Hotkey>(written).unwrap(), mic);
        }
        assert_eq!(Hotkey::Off.parts(), None);
        assert_eq!(
            Hotkey::from_parts(true, true, false, 0x4d),
            Some(Hotkey::CtrlAltM)
        );
        assert_eq!(
            Hotkey::from_parts(true, false, true, 0x4d),
            Some(Hotkey::CtrlShiftM)
        );
    }

    #[test]
    fn microphone_hotkey_rejects_typing_modifiers_reserved_keys_and_shortcut_sequences() {
        for (ctrl, alt, shift, key) in [
            (false, false, false, 0x4d),
            (false, false, true, 0x30),
            (false, false, false, 0x61),
            (false, true, false, 0x73),
            (true, false, false, 0x73),
            (true, true, false, 0x7b),
            (true, true, false, 0x2e),
            (false, true, false, 0x09),
            (true, false, false, 0x43),
            (true, true, true, 0x10),
            (true, true, false, 0x5b),
            (true, true, true, u16::MAX),
        ] {
            assert_eq!(Hotkey::from_parts(ctrl, alt, shift, key), None, "{key:#x}");
        }
        for text in [
            "Ctrl + Ctrl + K",
            "F0",
            "F12",
            "F25",
            "Ctrl + F4",
            "Alt + Tab",
            "Win + X",
            "Ctrl + K, Ctrl + D",
            "F1\n",
            "Alt + Shift",
            "Num 5",
            "Ctrl + Num 10",
            "Ctrl + Num 65535",
            "F0001",
        ] {
            assert!(
                serde_json::from_value::<Hotkey>(text.into()).is_err(),
                "{text:?}"
            );
        }
    }

    #[test]
    fn hotkeys_with_ctrl_shift_do_not_expand_spotify_dispatch() {
        for key in b"XCVZWQ" {
            let code = u16::from(*key);
            assert!(Hotkey::from_parts(true, false, false, code).is_none());
            assert!(Hotkey::from_parts(true, false, true, code).is_some());
            assert!(Chord::from_parts(true, false, true, code).is_none());
        }
    }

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
