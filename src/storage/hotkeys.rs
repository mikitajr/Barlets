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
