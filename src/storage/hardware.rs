//! A family selects a silhouette, independently of battery presets, individual
//! devices, discovery order and the list of monitors. No hardware identifiers.
use super::{Deserialize, Serialize, Settings, soft_setting};
use crate::{
    charge::{Icon, Scope},
    devices::{DeviceKind, Peripheral},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeviceFamily {
    #[default]
    Mouse,
    Keyboard,
    Headset,
    Controller,
    Bluetooth,
    Microphone,
    Speaker,
}

impl DeviceFamily {
    pub const ALL: [Self; 7] = [
        Self::Mouse,
        Self::Keyboard,
        Self::Headset,
        Self::Controller,
        Self::Bluetooth,
        Self::Microphone,
        Self::Speaker,
    ];

    pub fn from_kind(kind: Option<DeviceKind>) -> Self {
        match kind {
            Some(DeviceKind::Mouse) => Self::Mouse,
            Some(DeviceKind::Keyboard) => Self::Keyboard,
            Some(DeviceKind::Headset) => Self::Headset,
            Some(DeviceKind::Controller) => Self::Controller,
            None => Self::Bluetooth,
        }
    }

    pub fn from_scope(scope: Scope) -> Self {
        match scope {
            Scope::Device(d) => Self::from_kind(Some(DeviceKind::from_peripheral(d))),
            Scope::Bluetooth => Self::Bluetooth,
            Scope::Common => Self::Mouse,
        }
    }

    pub fn scope(self) -> Scope {
        match self {
            Self::Mouse => Scope::Device(Peripheral::Mouse),
            Self::Keyboard => Scope::Device(Peripheral::Keyboard),
            Self::Headset => Scope::Device(Peripheral::Headset),
            Self::Bluetooth => Scope::Bluetooth,
            _ => Scope::Common,
        }
    }
}

/// Stable positions in a family's SVG sheet. Keep existing entries in order.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeviceGlyph {
    #[default]
    Classic,
    Second,
    Third,
    Fourth,
    Fifth,
    Sixth,
    Seventh,
    Eighth,
    Ninth,
    Tenth,
    Eleventh,
    Twelfth,
}

impl DeviceGlyph {
    pub const ALL: [Self; 12] = [
        Self::Classic,
        Self::Second,
        Self::Third,
        Self::Fourth,
        Self::Fifth,
        Self::Sixth,
        Self::Seventh,
        Self::Eighth,
        Self::Ninth,
        Self::Tenth,
        Self::Eleventh,
        Self::Twelfth,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceIcons {
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    mouse: Option<DeviceGlyph>,
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    keyboard: Option<DeviceGlyph>,
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    headset: Option<DeviceGlyph>,
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    controller: Option<DeviceGlyph>,
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    bluetooth: Option<DeviceGlyph>,
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    microphone: Option<DeviceGlyph>,
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    speaker: Option<DeviceGlyph>,
}

impl DeviceIcons {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    fn slot(&mut self, family: DeviceFamily) -> &mut Option<DeviceGlyph> {
        match family {
            DeviceFamily::Mouse => &mut self.mouse,
            DeviceFamily::Keyboard => &mut self.keyboard,
            DeviceFamily::Headset => &mut self.headset,
            DeviceFamily::Controller => &mut self.controller,
            DeviceFamily::Bluetooth => &mut self.bluetooth,
            DeviceFamily::Microphone => &mut self.microphone,
            DeviceFamily::Speaker => &mut self.speaker,
        }
    }

    pub fn set(&mut self, family: DeviceFamily, glyph: DeviceGlyph) {
        *self.slot(family) = Some(glyph);
    }

    fn get(mut self, family: DeviceFamily) -> Option<DeviceGlyph> {
        *self.slot(family)
    }
}

impl Settings {
    pub fn device_glyph(&self, family: DeviceFamily) -> DeviceGlyph {
        if let Some(glyph) = self.icons.devices.get(family) {
            return glyph;
        }
        // Preserve the first four device looks in existing profiles. A gamepad
        // used to show the same glyph for every choice and has its own slot now.
        let scope = family.scope();
        if scope == Scope::Common {
            return DeviceGlyph::default();
        }
        match self.look(scope).icon {
            Icon::Classic => DeviceGlyph::Classic,
            Icon::Second => DeviceGlyph::Second,
            Icon::Third => DeviceGlyph::Third,
            Icon::Fourth => DeviceGlyph::Fourth,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::charge::Change;

    #[test]
    fn legacy_icons_are_respected_and_explicit_choices_survive_a_style_reset() {
        let mut cfg = Settings::first_run();
        let k = DeviceFamily::Keyboard;
        cfg.adjust(k.scope(), Change::Icon(Icon::Third));
        assert_eq!(cfg.device_glyph(k), DeviceGlyph::Third);
        for family in DeviceFamily::ALL {
            for glyph in DeviceGlyph::ALL {
                let old = cfg.clone();
                cfg.icons.devices.set(family, glyph);
                let bytes = serde_json::to_vec(&cfg).unwrap();
                cfg = serde_json::from_slice(&bytes).unwrap();
                for other in DeviceFamily::ALL {
                    assert_eq!(
                        cfg.device_glyph(other),
                        if family == other {
                            glyph
                        } else {
                            old.device_glyph(other)
                        }
                    );
                }
            }
        }
        cfg.adjust(k.scope(), Change::Reset);
        cfg.adjust(Scope::Common, Change::Reset);
        for family in DeviceFamily::ALL {
            assert_eq!(cfg.device_glyph(family), DeviceGlyph::Twelfth);
        }
    }

    #[test]
    fn unknown_device_art_is_local_to_that_family() {
        let cfg: Settings = serde_json::from_str(r#"{"locked":true,"icons":{"devices":{"mouse":99,"microphone":"second","keyboard":"future","controller":"twelfth"},"speed":"signal"}}"#).unwrap();
        assert!(cfg.locked);
        assert_eq!(cfg.device_glyph(DeviceFamily::Mouse), DeviceGlyph::Classic);
        assert_eq!(
            cfg.device_glyph(DeviceFamily::Controller),
            DeviceGlyph::Twelfth
        );
        assert_eq!(
            cfg.device_glyph(DeviceFamily::Microphone),
            DeviceGlyph::Second
        );
        assert_eq!(cfg.icons.speed, crate::storage::SpeedIcon::Signal);
    }
}
