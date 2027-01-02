//! Pure notice contents, position and timing. No stored device paths or personal names.
use crate::devices::Peripheral;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}
impl Corner {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];
    pub fn right(self) -> bool {
        matches!(self, Self::TopRight | Self::BottomRight)
    }
    pub fn bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::BottomRight)
    }
    pub fn origin(self, area: (i32, i32, i32, i32), size: (i32, i32), margin: i32) -> (i32, i32) {
        let axis = |a: i32, b: i32, n: i32, end: bool| {
            let free = b.saturating_sub(a).saturating_sub(n).max(0);
            let pad = margin.clamp(0, free / 2);
            a.saturating_add(if end { free - pad } else { pad })
        };
        (
            axis(area.0, area.2, size.0, self.right()),
            axis(area.1, area.3, size.1, self.bottom()),
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charge {
    pub device: Option<Peripheral>,
    pub product: Option<crate::devices::Product>,
    pub model: crate::devices::ModelName,
    pub percent: u8,
    pub estimated: bool,
}
impl Charge {
    pub fn label(&self) -> &str {
        if let Some(d) = self.device {
            if self.product.is_some() {
                d.product_name(self.product)
            } else if let Some(m) = self.model.as_str() {
                m
            } else {
                d.label()
            }
        } else if let Some(m) = self.model.as_str() {
            m
        } else {
            "Bluetooth"
        }
    }
    pub fn value(self) -> String {
        format!("{}{}%", if self.estimated { "≈" } else { "" }, self.percent)
    }
}
#[derive(Clone, Debug)]
pub enum Notice {
    Time { alerts: Vec<crate::timers::Notice> },
    Limits { text: String },
    Profile { profile: crate::workspaces::Profile },
    Battery { items: Vec<Charge>, preview: bool },
    Update { version: String },
    Updated,
    Microphone { muted: Option<bool> },
    Speaker { muted: Option<bool> },
}
impl Notice {
    pub fn sample() -> Self {
        Self::Battery {
            items: vec![Charge {
                device: Some(Peripheral::Mouse),
                product: None,
                model: crate::devices::ModelName::default(),
                percent: 12,
                estimated: false,
            }],
            preview: true,
        }
    }
    pub fn size(&self) -> (i32, i32) {
        match self {
            Self::Battery { items, .. } => (326, 55 + items.len().clamp(1, 4) as i32 * 48),
            Self::Update { .. } => (326, 103),
            Self::Time { alerts } => (326, 54 + 23 * alerts.len().clamp(1, 2) as i32),
            Self::Limits { .. } | Self::Profile { .. } | Self::Updated => (326, 77),
            Self::Microphone { .. } | Self::Speaker { .. } => (292, 46),
        }
    }
}

pub mod motion;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn four_work_area_corners_respect_negative_monitor_offsets_and_a_short_screen() {
        let area = (-1920, -80, 0, 952);
        let got = Corner::ALL.map(|c| c.origin(area, (320, 120), 16));
        assert_eq!(got, [(-1904, -64), (-336, -64), (-1904, 816), (-336, 816)]);
        for c in Corner::ALL {
            assert_eq!(c.origin((5, 7, 300, 90), (320, 120), 18), (5, 7));
        }
    }
    #[test]
    fn disabling_release_notices_keeps_checks_and_charge_alerts_independent() {
        let cfg: crate::storage::Settings =
            serde_json::from_str(r#"{"release_notice":false}"#).unwrap();
        assert!(!cfg.release_notice && cfg.check_updates && cfg.low_notice);
        let old: crate::storage::Settings =
            serde_json::from_str(r#"{"low_notice":false}"#).unwrap();
        assert!(old.release_notice && !old.low_notice);
        let disabled = crate::storage::Settings {
            check_updates: false,
            ..Default::default()
        };
        let updates = crate::updates::Dashboard {
            helper: true,
            installed: true,
            ..Default::default()
        };
        assert!(
            !cfg.notify_release(updates)
                && !disabled.notify_release(updates)
                && old.notify_release(updates)
        );
    }

    #[test]
    fn the_release_switch_selects_exactly_one_notification_stage() {
        use crate::{storage::Settings, updates::Dashboard};
        for (installed, portable) in [(true, false), (false, true), (false, false)] {
            for helper in [false, true] {
                let dashboard = Dashboard {
                    installed,
                    portable,
                    helper,
                    ..Default::default()
                };
                for check_updates in [false, true] {
                    for auto_install in [false, true] {
                        for release_notice in [false, true] {
                            let cfg = Settings {
                                check_updates,
                                auto_install,
                                release_notice,
                                low_notice: false,
                                ..Default::default()
                            };
                            let enabled = check_updates && helper && release_notice;
                            let automatic = auto_install && (installed || portable);
                            assert_eq!(cfg.notify_release(dashboard), enabled && !automatic);
                            assert_eq!(cfg.notify_auto_updated(dashboard), enabled && automatic);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn new_settings_enable_charge_alerts_and_keep_an_explicit_opt_out() {
        let cfg = crate::storage::Settings::default();
        assert!(cfg.low_notice);
        assert_eq!(cfg.corner, Corner::BottomRight);
        assert_eq!(cfg.notice_secs, 8);
        let old: crate::storage::Settings =
            serde_json::from_str(r#"{"low_notice":false,"media":false}"#).unwrap();
        assert!(!old.low_notice && !old.media);
        assert_eq!(old.corner, Corner::BottomRight);
    }
}
