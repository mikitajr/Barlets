//! A missing, unsupported or malformed assignment affects only its own action.
use super::{Settings, soft_setting};
use crate::shortcut::{Hotkey, HotkeyAction as Action};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    downloads: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    limits: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    battery: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    media: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    mixer: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    speed: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    settings: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    brightness: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    timers: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    system: Hotkey,
    #[serde(deserialize_with = "soft_setting", skip_serializing_if = "off")]
    next_profile: Hotkey,
    #[serde(default, skip_serializing_if = "Paused::empty")]
    paused: Paused,
}

// Persist stable action names. The in-memory array needs no allocations.
// Older explicit assignments remain active until their owner turns them off.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Paused([bool; Action::ALL.len()]);

impl Paused {
    fn empty(&self) -> bool {
        !self.0.contains(&true)
    }
}

impl Serialize for Paused {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(Action::ALL.into_iter().filter(|&a| self.0[a as usize]))
    }
}

impl<'de> Deserialize<'de> for Paused {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let items = serde_json::Value::deserialize(d)?;
        let mut flags = Self::default();
        for v in items.as_array().into_iter().flatten() {
            if let Ok(action) = Action::deserialize(v) {
                flags.0[action as usize] = true;
            }
        }
        Ok(flags)
    }
}

fn off(key: &Hotkey) -> bool {
    *key == Hotkey::Off
}

impl Hotkeys {
    pub(super) fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl Settings {
    pub fn hotkey(&self, action: Action) -> Hotkey {
        match action {
            Action::Downloads => self.hotkeys.downloads,
            Action::Limits => self.hotkeys.limits,
            Action::Battery => self.hotkeys.battery,
            Action::Media => self.hotkeys.media,
            Action::Mixer => self.hotkeys.mixer,
            Action::Speed => self.hotkeys.speed,
            Action::Settings => self.hotkeys.settings,
            Action::Microphone => self.mic_key,
            Action::Brightness => self.hotkeys.brightness,
            Action::Timers => self.hotkeys.timers,
            Action::System => self.hotkeys.system,
            Action::NextProfile => self.hotkeys.next_profile,
        }
    }

    pub fn active_hotkey(&self, action: Action) -> Hotkey {
        if self.hotkeys.paused.0[action as usize] {
            Hotkey::Off
        } else {
            self.hotkey(action)
        }
    }

    pub fn enable_hotkey(&mut self, action: Action, enabled: bool) -> bool {
        let key = self.hotkey(action);
        if key == Hotkey::Off || (enabled && self.conflicting_hotkey(action, key).is_some()) {
            return false;
        }
        self.hotkeys.paused.0[action as usize] = !enabled;
        true
    }

    pub fn uses_chord(&self, chord: crate::shortcut::Chord) -> bool {
        Action::ALL
            .into_iter()
            .any(|a| self.active_hotkey(a).matches(chord))
    }

    pub fn conflicting_hotkey(&self, action: Action, key: Hotkey) -> Option<Action> {
        if key == Hotkey::Off {
            return None;
        }
        Action::ALL
            .into_iter()
            .find(|&a| a != action && self.active_hotkey(a) == key)
    }

    pub fn set_hotkey(&mut self, action: Action, key: Hotkey) {
        self.hotkeys.paused.0[action as usize] = false;
        match action {
            Action::Downloads => self.hotkeys.downloads = key,
            Action::Limits => self.hotkeys.limits = key,
            Action::Battery => self.hotkeys.battery = key,
            Action::Media => self.hotkeys.media = key,
            Action::Mixer => self.hotkeys.mixer = key,
            Action::Speed => self.hotkeys.speed = key,
            Action::Settings => self.hotkeys.settings = key,
            Action::Microphone => self.mic_key = key,
            Action::Brightness => self.hotkeys.brightness = key,
            Action::Timers => self.hotkeys.timers = key,
            Action::System => self.hotkeys.system = key,
            Action::NextProfile => self.hotkeys.next_profile = key,
        }
    }

    // Existing microphone preferences take priority after upgrade. Keep the
    // first other assignment of each key if a file was manually edited.
    pub(super) fn normalize_hotkeys(&mut self) {
        for action in Action::ALL.into_iter().rev() {
            if self.hotkey(action) == Hotkey::Off {
                self.hotkeys.paused.0[action as usize] = false;
            }
            if action != Action::Microphone
                && self
                    .conflicting_hotkey(action, self.active_hotkey(action))
                    .is_some()
            {
                self.set_hotkey(action, Hotkey::Off);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::decode_settings;
    use serde_json::json;

    const NEW_ACTIONS: [Action; 4] = [
        Action::Brightness,
        Action::Timers,
        Action::System,
        Action::NextProfile,
    ];

    #[test]
    fn legacy_hotkeys_keep_their_bindings_and_new_commands_stay_opt_in() {
        let cfg = decode_settings(json!({
            "mic_key": "ctrl_alt_m",
            "hotkeys": { "limits": "F7", "paused": ["limits", "future_action"] }
        }));
        assert_eq!(cfg.active_hotkey(Action::Microphone), Hotkey::CtrlAltM);
        assert_eq!(cfg.hotkey(Action::Limits).label(), "F7");
        assert_eq!(cfg.active_hotkey(Action::Limits), Hotkey::Off);
        let saved = serde_json::to_value(&cfg).unwrap();
        for action in NEW_ACTIONS {
            assert_eq!(cfg.hotkey(action), Hotkey::Off);
            assert_eq!(cfg.active_hotkey(action), Hotkey::Off);
            let name = serde_json::to_value(action).unwrap();
            assert!(saved["hotkeys"].get(name.as_str().unwrap()).is_none());
        }
        assert_eq!(decode_settings(saved), cfg);
    }

    #[test]
    fn new_assignments_roundtrip_independently_and_tolerate_one_malformed_value() {
        let mut cfg = decode_settings(json!({
            "hotkeys": {
                "brightness": true,
                "timers": "F9",
                "system": "Ctrl + Shift + S",
                "next_profile": "Ctrl + Shift + P",
                "paused": ["system", "future_action", 4]
            }
        }));
        assert_eq!(cfg.hotkey(Action::Brightness), Hotkey::Off);
        assert_eq!(cfg.active_hotkey(Action::Timers).label(), "F9");
        assert_eq!(cfg.hotkey(Action::System).label(), "Ctrl + Shift + S");
        assert_eq!(cfg.active_hotkey(Action::System), Hotkey::Off);
        assert_eq!(
            cfg.active_hotkey(Action::NextProfile).label(),
            "Ctrl + Shift + P"
        );
        cfg.set_hotkey(
            Action::Brightness,
            Hotkey::from_parts(false, true, false, 0x42).unwrap(),
        );
        assert_eq!(decode_settings(serde_json::to_value(&cfg).unwrap()), cfg);
    }

    #[test]
    fn new_commands_cannot_displace_existing_or_microphone_chords_during_migration() {
        let cfg = decode_settings(json!({
            "mic_key": "ctrl_shift_m",
            "hotkeys": {
                "limits": "F7", "brightness": "F7", "timers": "ctrl_shift_m",
                "system": "F8", "next_profile": "F8"
            }
        }));
        assert_eq!(cfg.active_hotkey(Action::Microphone), Hotkey::CtrlShiftM);
        assert_eq!(cfg.active_hotkey(Action::Limits).label(), "F7");
        assert_eq!(cfg.active_hotkey(Action::System).label(), "F8");
        for action in [Action::Brightness, Action::Timers, Action::NextProfile] {
            assert_eq!(cfg.hotkey(action), Hotkey::Off);
        }
    }

    #[test]
    fn a_paused_new_command_frees_its_chord_until_explicitly_reenabled() {
        let mut cfg = Settings::default();
        cfg.set_hotkey(Action::NextProfile, Hotkey::CtrlShiftM);
        assert!(cfg.enable_hotkey(Action::NextProfile, false));
        cfg.set_hotkey(Action::Timers, Hotkey::CtrlShiftM);
        assert!(!cfg.enable_hotkey(Action::NextProfile, true));
        assert_eq!(cfg.active_hotkey(Action::NextProfile), Hotkey::Off);
        assert_eq!(cfg.hotkey(Action::NextProfile), Hotkey::CtrlShiftM);
        cfg.set_hotkey(Action::Timers, Hotkey::Off);
        assert!(cfg.enable_hotkey(Action::NextProfile, true));
        assert_eq!(cfg.active_hotkey(Action::NextProfile), Hotkey::CtrlShiftM);
    }
}
