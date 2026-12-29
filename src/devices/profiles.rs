//! User-facing order and labels. Hardware samples and persisted history are always indexed
//! by the original Peripheral value. Reordering the UI must never redirect a device query.
use super::{NameEdit, Peripheral, alias};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Profiles {
    order: [Peripheral; 3],
    aliases: [String; 3],
    levels: [Option<u8>; 3],
}
impl Default for Profiles {
    fn default() -> Self {
        Self {
            order: Peripheral::ALL,
            aliases: Default::default(),
            levels: [None; 3],
        }
    }
}

pub struct DeviceDraft {
    pub device: Peripheral,
    pub name: NameEdit,
    pub rank: usize,
    pub low: Option<u8>,
    pub typing: bool,
}
fn check_level(n: u8) -> Option<u8> {
    matches!(n, 10 | 20 | 30).then_some(n)
}

impl Profiles {
    pub fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Invalid optional profiles should never discard the existing media or layout choices.
        let raw = serde_json::Value::deserialize(d)?;
        let mut p: Self = serde_json::from_value(raw).unwrap_or_default();
        if !Peripheral::ALL.iter().all(|d| p.order.contains(d)) {
            p.order = Peripheral::ALL;
        }
        p.aliases = p.aliases.map(|name| alias::sanitize(&name));
        p.levels = p.levels.map(|n| n.and_then(check_level));
        Ok(p)
    }
    pub fn order(&self) -> [Peripheral; 3] {
        self.order
    }
    pub fn label(&self, device: Peripheral) -> &str {
        let v = &self.aliases[device as usize];
        if v.is_empty() { device.label() } else { v }
    }
    pub fn threshold(&self, device: Option<Peripheral>, global: u8) -> u8 {
        device
            .and_then(|d| self.levels[d as usize])
            .unwrap_or(global)
    }
    pub fn thresholds(&self, global: u8) -> [u8; 4] {
        let [a, b, c] = self.levels.map(|v| v.unwrap_or(global));
        [a, b, c, global]
    }
    pub fn edit(&self, device: Peripheral) -> DeviceDraft {
        DeviceDraft {
            device,
            name: NameEdit::new(&self.aliases[device as usize]),
            rank: self
                .order
                .iter()
                .position(|&w| w == device)
                .unwrap_or(device as usize),
            low: self.levels[device as usize],
            typing: true,
        }
    }
    pub fn apply(&mut self, draft: DeviceDraft) {
        let d = draft.device;
        let old = self
            .order
            .iter()
            .position(|&w| w == d)
            .unwrap_or(d as usize);
        let at = draft.rank.min(self.order.len() - 1);
        if old < at {
            self.order[old..=at].rotate_left(1);
        } else if at < old {
            self.order[at..=old].rotate_right(1);
        }
        self.levels[d as usize] = draft.low.and_then(check_level);
        self.aliases[d as usize] = draft.name.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Peripheral::*;

    #[test]
    fn reorder_changes_visual_order_only_and_keep_profiles_attached() {
        let mut p = Profiles::default();
        let initial = p.clone();
        let mut d = p.edit(Headset);
        d.name.replace("  Гарнитура   ");
        d.low = Some(30);
        d.rank = 0;
        assert_eq!(p, initial);
        p.apply(d);
        assert_eq!(p.order(), [Headset, Mouse, Keyboard]);
        assert_eq!(p.label(Headset), "Гарнитура");
        assert_eq!(p.label(Mouse), Mouse.label());
        assert_eq!(p.thresholds(10), [10, 10, 30, 10]);
        let mut d = p.edit(Keyboard);
        d.rank = 1;
        p.apply(d);
        assert_eq!(p.order(), [Headset, Keyboard, Mouse]);
        let mut d = p.edit(Headset);
        d.rank = 2;
        d.name.backspace();
        d.low = None;
        p.apply(d);
        assert_eq!(p.order(), [Keyboard, Mouse, Headset]);
        assert_eq!(p.label(Headset), Headset.label());
        assert_eq!(p.thresholds(20), [20; 4]);
        for device in Peripheral::ALL {
            for rank in 0..3 {
                let mut d = p.edit(device);
                d.rank = rank;
                p.apply(d);
                let order = p.order();
                assert_eq!(order[rank], device);
                assert!(Peripheral::ALL.iter().all(|w| order.contains(w)));
            }
        }
    }

    #[test]
    fn invalid_profiles_cannot_hide_devices_or_reset_the_rest_of_settings() {
        use crate::storage::Settings;
        let s: Settings = serde_json::from_value(serde_json::json!({
            "filter":"spotify", "profiles":{
                "aliases":["  Alias\nDo not show ","",""],
                "levels":[0,20,99], "order":["headset","mouse","headset"]
            }
        }))
        .unwrap();
        assert_eq!(s.profiles.order(), Peripheral::ALL);
        assert_eq!(s.profiles.label(Mouse), "Alias");
        assert_eq!(s.profiles.thresholds(30), [30, 20, 30, 30]);
        assert_eq!(s.filter, crate::model::Filter::Spotify);
        let t: Settings =
            serde_json::from_value(serde_json::json!({"filter":"spotify","profiles":{"order":42}}))
                .unwrap();
        assert_eq!(t.profiles, Profiles::default());
        assert_eq!(t.filter, s.filter);
        let encoded = serde_json::to_value(s.clone()).unwrap();
        assert_eq!(s, serde_json::from_value(encoded).unwrap());
    }
}
