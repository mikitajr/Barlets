//! Independent, named choices for taskbar glyphs. An old or
//! unsupported choice falls back locally without resetting a user's layout.
use super::{Deserialize, Serialize, soft_setting};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadIcon {
    #[default]
    Download,
    DownLine,
    DownCircle,
    CloudDown,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MixerIcon {
    #[default]
    Mix,
    Faders,
    Wave,
    Headphones,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedIcon {
    #[default]
    Dial,
    Transfer,
    Signal,
    Globe,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskbarIcons {
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "super::DeviceIcons::is_default"
    )]
    pub devices: super::DeviceIcons,
    #[serde(deserialize_with = "soft_setting")]
    pub downloads: DownloadIcon,
    #[serde(deserialize_with = "soft_setting")]
    pub mixer: MixerIcon,
    #[serde(deserialize_with = "soft_setting")]
    pub speed: SpeedIcon,
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "super::WidgetStyle::is_default"
    )]
    pub widgets: super::WidgetStyle,
}

impl TaskbarIcons {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Settings;

    #[test]
    fn icons_are_optional_and_broken_entries_are_independent() {
        let old: Settings = serde_json::from_str(r#"{"locked":true}"#).unwrap();
        assert_eq!(old.icons, TaskbarIcons::default());
        assert!(serde_json::to_value(&old).unwrap().get("icons").is_none());
        let mut cfg: Settings = serde_json::from_str(
            r#"{"locked":true,"icons":{"downloads":"cloud_down","mixer":"wave","speed":"unknown"}}"#
        ).unwrap();
        assert!(cfg.locked);
        assert_eq!(cfg.icons.downloads, DownloadIcon::CloudDown);
        assert_eq!(cfg.icons.mixer, MixerIcon::Wave);
        assert_eq!(cfg.icons.speed, SpeedIcon::Dial);
        cfg.icons.speed = SpeedIcon::Signal;
        let saved: Settings = serde_json::from_value(serde_json::to_value(&cfg).unwrap()).unwrap();
        assert_eq!(saved, cfg);
    }
}
