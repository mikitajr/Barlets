//! User-facing order and labels. Hardware samples and persisted history are always indexed
//! by the original Peripheral value. Reordering the UI must never redirect a device query.
use super::{DeviceKind, DeviceSlot, NameEdit, Peripheral, Sample, alias};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Profiles {
    order: [Peripheral; 3],
    aliases: [String; 3],
    levels: [Option<u8>; 3],
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    extra_aliases: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    extra_levels: BTreeMap<String, u8>,
}
impl Default for Profiles {
    fn default() -> Self {
        Self {
            order: Peripheral::ALL,
            aliases: Default::default(),
            levels: [None; 3],
            extra_aliases: BTreeMap::new(),
            extra_levels: BTreeMap::new(),
        }
    }
}

pub struct DeviceDraft {
    pub slot: DeviceSlot,
    pub name: NameEdit,
    pub rank: usize,
    pub low: Option<u8>,
    pub typing: bool,
}
impl DeviceDraft {
    pub fn primary(&self) -> Option<Peripheral> {
        match self.slot {
            DeviceSlot::Primary(p) => Some(p),
            DeviceSlot::Extra(_) => None,
        }
    }
}
fn check_level(n: u8) -> Option<u8> {
    matches!(n, 10 | 20 | 30).then_some(n)
}
fn extra_id(key: u64) -> String {
    format!("{key:016x}")
}

impl Profiles {
    pub fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // Invalid optional profiles should never discard the existing media or layout choices.
        let raw = serde_json::Value::deserialize(d)?;
        // Order is one permutation. Labels and thresholds belong to individual
        // sensors, so recover each independently if one value is damaged.
        let order = <[Peripheral; 3]>::deserialize(&raw["order"])
            .ok()
            .filter(|order| Peripheral::ALL.iter().all(|d| order.contains(d)))
            .unwrap_or(Peripheral::ALL);
        let aliases = std::array::from_fn(|i| {
            raw["aliases"][i]
                .as_str()
                .map(alias::sanitize)
                .unwrap_or_default()
        });
        let levels = std::array::from_fn(|i| {
            let level = u8::try_from(raw["levels"][i].as_u64()?).ok()?;
            check_level(level)
        });
        let mut extra_aliases = BTreeMap::new();
        if let Some(obj) = raw["extra_aliases"].as_object() {
            for (k, v) in obj.iter().take(32) {
                if let Some(s) = v.as_str() {
                    let clean = alias::sanitize(s);
                    if !clean.is_empty() && k.len() <= 32 {
                        extra_aliases.insert(k.clone(), clean);
                    }
                }
            }
        }
        let mut extra_levels = BTreeMap::new();
        if let Some(obj) = raw["extra_levels"].as_object() {
            for (k, v) in obj.iter().take(32) {
                if let Some(n) = v
                    .as_u64()
                    .and_then(|x| u8::try_from(x).ok())
                    .and_then(check_level)
                    && k.len() <= 32
                {
                    extra_levels.insert(k.clone(), n);
                }
            }
        }
        Ok(Self {
            order,
            aliases,
            levels,
            extra_aliases,
            extra_levels,
        })
    }
    pub fn order(&self) -> [Peripheral; 3] {
        self.order
    }
    pub fn label(&self, device: Peripheral) -> &str {
        let v = &self.aliases[device as usize];
        if v.is_empty() { device.label() } else { v }
    }
    pub fn reported_label<'a>(&'a self, device: Peripheral, sample: &'a Sample) -> &'a str {
        let v = &self.aliases[device as usize];
        if v.is_empty() {
            sample.label(device)
        } else {
            v
        }
    }
    pub fn extra_label<'a>(&'a self, key: u64, kind: DeviceKind, sample: &'a Sample) -> &'a str {
        if let Some(v) = self.extra_aliases.get(&extra_id(key))
            && !v.is_empty()
        {
            return v;
        }
        sample.kind_label(kind)
    }
    pub fn slot_label<'a>(
        &'a self,
        slot: DeviceSlot,
        kind: DeviceKind,
        sample: &'a Sample,
    ) -> &'a str {
        match slot {
            DeviceSlot::Primary(p) => self.reported_label(p, sample),
            DeviceSlot::Extra(k) => self.extra_label(k, kind, sample),
        }
    }
    pub fn threshold(&self, device: Option<Peripheral>, global: u8) -> u8 {
        device
            .and_then(|d| self.levels[d as usize])
            .unwrap_or(global)
    }
    pub fn extra_threshold(&self, key: u64, global: u8) -> u8 {
        self.extra_levels
            .get(&extra_id(key))
            .copied()
            .unwrap_or(global)
    }
    pub fn thresholds(&self, global: u8) -> [u8; 4] {
        let [a, b, c] = self.levels.map(|v| v.unwrap_or(global));
        [a, b, c, global]
    }
    pub fn edit(&self, device: Peripheral) -> DeviceDraft {
        self.edit_slot(DeviceSlot::Primary(device))
    }
    pub fn edit_slot(&self, slot: DeviceSlot) -> DeviceDraft {
        match slot {
            DeviceSlot::Primary(device) => DeviceDraft {
                slot,
                name: NameEdit::new(&self.aliases[device as usize]),
                rank: self
                    .order
                    .iter()
                    .position(|&w| w == device)
                    .unwrap_or(device as usize),
                low: self.levels[device as usize],
                typing: true,
            },
            DeviceSlot::Extra(key) => {
                let id = extra_id(key);
                DeviceDraft {
                    slot,
                    name: NameEdit::new(
                        self.extra_aliases
                            .get(&id)
                            .map(String::as_str)
                            .unwrap_or(""),
                    ),
                    rank: 0,
                    low: self.extra_levels.get(&id).copied(),
                    typing: true,
                }
            }
        }
    }
    pub fn apply(&mut self, draft: DeviceDraft) {
        match draft.slot {
            DeviceSlot::Primary(d) => {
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
            DeviceSlot::Extra(key) => {
                let id = extra_id(key);
                let clean = draft.name.finish();
                if clean.is_empty() {
                    self.extra_aliases.remove(&id);
                } else {
                    self.extra_aliases.insert(id.clone(), clean);
                }
                if let Some(lvl) = draft.low.and_then(check_level) {
                    self.extra_levels.insert(id, lvl);
                } else {
                    self.extra_levels.remove(&id);
                }
            }
        }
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
    fn malformed_fields_do_not_discard_other_devices_personal_settings() {
        let settings: crate::storage::Settings = serde_json::from_value(serde_json::json!({
            "profiles": {
                "aliases": ["Мышь", 1, "Наушники"],
                "levels": [30, 276, 10],
                "order": ["headset", "keyboard", "mouse"]
            }
        }))
        .unwrap();
        let profiles = settings.profiles;
        assert_eq!(profiles.order(), [Headset, Keyboard, Mouse]);
        assert_eq!(profiles.thresholds(20), [30, 20, 10, 20]);
        assert_eq!(profiles.label(Mouse), "Мышь");
        assert_eq!(profiles.label(Keyboard), Keyboard.label());
        assert_eq!(profiles.label(Headset), "Наушники");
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
