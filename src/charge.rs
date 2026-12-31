//! Per-device and AI provider preferences override only the fields the user changed.
//! Physical indices never follow display order. Bluetooth shares a single anonymous slot.
use crate::{
    devices::Peripheral,
    layout::Widget,
    model::{BatteryStyle, Density},
    storage::Settings,
};
use serde::{Deserialize, Serialize};
mod limits;
pub use limits::LimitDesign;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Scope {
    #[default]
    Common,
    Device(Peripheral),
    Bluetooth,
}
impl Scope {
    pub fn from_device(d: Option<Peripheral>) -> Self {
        d.map(Self::Device).unwrap_or(Self::Bluetooth)
    }
    fn index(self) -> Option<usize> {
        match self {
            Self::Device(d) => Some(d as usize),
            Self::Bluetooth => Some(3),
            Self::Common => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Icon {
    #[default]
    Classic,
    Second,
    Third,
    Fourth,
}
// Caption placement and outline belong to the preset at every density. Old
// "label" and "border" settings are ignored by serde at both scopes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Label {
    Off,
    Right,
    Below,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Border {
    Off,
    Circle,
    Frame,
    Arc,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weight {
    Fine,
    #[default]
    Regular,
    Bold,
}
impl Weight {
    pub(crate) fn icon_stroke(self) -> f32 {
        match self {
            Self::Fine => 0.86,
            Self::Regular => 1.,
            Self::Bold => 1.24,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Space {
    Tight,
    #[default]
    Normal,
    Airy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub style: BatteryStyle,
    pub size: Density,
    pub weight: Weight,
    pub icon: Icon,
    pub space: Space,
    pub shine: bool,
}
impl Default for Look {
    fn default() -> Self {
        Self {
            style: BatteryStyle::default(),
            size: Density::default(),
            weight: Weight::default(),
            icon: Icon::default(),
            space: Space::default(),
            shine: true,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Style(BatteryStyle),
    Size(Density),
    Weight(Weight),
    Icon(Icon),
    Space(Space),
    Shine(bool),
    Reset,
}
impl Look {
    pub fn label(self) -> Label {
        use BatteryStyle::*;
        match self.style {
            Number | Bar | Ring => Label::Right,
            Stack => Label::Below,
            _ => Label::Off,
        }
    }
    pub fn border(self) -> Border {
        match self.style {
            BatteryStyle::Contour | BatteryStyle::Ring => Border::Circle,
            BatteryStyle::Frame => Border::Frame,
            BatteryStyle::Arc => Border::Arc,
            _ => Border::Off,
        }
    }
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Style(v) => self.style = v,
            Change::Size(v) => self.size = v,
            Change::Weight(v) => self.weight = v,
            Change::Icon(v) => self.icon = v,
            Change::Space(v) => self.space = v,
            Change::Shine(v) => self.shine = v,
            Change::Reset => *self = Self::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Local {
    #[serde(skip_serializing_if = "Option::is_none")]
    style: Option<BatteryStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<Density>,
    #[serde(skip_serializing_if = "Option::is_none")]
    weight: Option<Weight>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<Icon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    space: Option<Space>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shine: Option<bool>,
}
impl Local {
    fn resolve(self, base: Look) -> Look {
        Look {
            style: self.style.unwrap_or(base.style),
            size: self.size.unwrap_or(base.size),
            weight: self.weight.unwrap_or(base.weight),
            icon: self.icon.unwrap_or(base.icon),
            space: self.space.unwrap_or(base.space),
            shine: self.shine.unwrap_or(base.shine),
        }
    }
    fn set(&mut self, base: Look, change: Change) {
        match change {
            // An explicit choice stays pinned even when it matches Common.
            // «Как у всех» resumes inheritance for the device.
            Change::Style(v) => self.style = Some(v),
            Change::Size(v) => self.size = (v != base.size).then_some(v),
            Change::Weight(v) => self.weight = (v != base.weight).then_some(v),
            Change::Icon(v) => self.icon = (v != base.icon).then_some(v),
            Change::Space(v) => self.space = (v != base.space).then_some(v),
            Change::Shine(v) => self.shine = (v != base.shine).then_some(v),
            Change::Reset => *self = Self::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Design {
    weight: Weight,
    icon: Icon,
    space: Space,
    shine: bool,
    individual: [Local; 4],
}
impl Default for Design {
    fn default() -> Self {
        Self {
            weight: Weight::default(),
            icon: Icon::default(),
            space: Space::default(),
            shine: true,
            individual: Default::default(),
        }
    }
}
impl Design {
    pub fn custom(&self, scope: Scope) -> bool {
        scope
            .index()
            .is_some_and(|i| self.individual[i] != Local::default())
    }
}

impl Settings {
    pub(crate) fn indicators_match_scale(&self, size: Density) -> bool {
        self.charge
            .individual
            .iter()
            .chain(&self.limit_design.providers)
            .all(|local| local.size.is_none_or(|v| v == size))
    }

    /// Taskbar applies a single size to all devices, including hidden ones.
    pub(crate) fn set_battery_size(&mut self, size: Density) {
        self.density[Widget::Battery as usize] = size;
        for local in &mut self.charge.individual {
            local.size = None;
        }
    }

    pub fn look(&self, scope: Scope) -> Look {
        let c = &self.charge;
        let base = Look {
            style: self.style,
            size: self.density[Widget::Battery as usize],
            weight: c.weight,
            icon: c.icon,
            space: c.space,
            shine: c.shine,
        };
        match scope.index() {
            Some(i) => c.individual[i].resolve(base),
            None => base,
        }
    }
    pub fn adjust(&mut self, scope: Scope, change: Change) {
        let mut common = self.look(Scope::Common);
        let c = &mut self.charge;
        if let Some(i) = scope.index() {
            c.individual[i].set(common, change);
            return;
        }
        common.apply(change);
        self.style = common.style;
        // Resetting the gallery should leave the shared Taskbar size alone.
        if let Change::Size(size) = change {
            self.density[Widget::Battery as usize] = size;
        }
        c.weight = common.weight;
        c.icon = common.icon;
        c.space = common.space;
        c.shine = common.shine;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_device_preset_stays_pinned_until_reset() {
        let mut cfg = Settings::default();
        let m = Scope::Device(Peripheral::Mouse);
        let h = Scope::Device(Peripheral::Headset);
        cfg.adjust(Scope::Common, Change::Style(BatteryStyle::Contour));
        assert_eq!(cfg.look(m).label(), Label::Off);
        assert_eq!(cfg.look(m).border(), Border::Circle);
        cfg.adjust(m, Change::Icon(Icon::Third));
        cfg.adjust(m, Change::Style(BatteryStyle::Contour));
        cfg.adjust(Scope::Bluetooth, Change::Style(BatteryStyle::Contour));
        assert!(cfg.charge.custom(Scope::Bluetooth));
        cfg = serde_json::from_value(serde_json::to_value(cfg).unwrap()).unwrap();
        cfg.adjust(Scope::Common, Change::Style(BatteryStyle::Frame));
        assert_eq!(cfg.look(m).border(), Border::Circle);
        assert_eq!(cfg.look(m).label(), Label::Off);
        assert_eq!(cfg.look(Scope::Bluetooth).style, BatteryStyle::Contour);
        assert_eq!(cfg.look(h).border(), Border::Frame);
        assert_eq!(cfg.look(h).label(), Label::Off);
        assert_eq!(cfg.look(h).icon, Icon::Classic);
        cfg.adjust(m, Change::Style(BatteryStyle::Stack));
        assert_eq!(cfg.look(m).icon, Icon::Third);
        assert_eq!(cfg.look(m).label(), Label::Below);
        assert_eq!(cfg.look(m).border(), Border::Off);
        cfg.adjust(Scope::Common, Change::Style(BatteryStyle::Ring));
        cfg.adjust(Scope::Common, Change::Size(Density::Mini));
        assert_eq!(cfg.look(h).label(), Label::Right);
        assert_eq!(cfg.look(h).border(), Border::Circle);
        assert_eq!(cfg.look(m).border(), Border::Off);
        assert_eq!(cfg.look(m).label(), Label::Below);
        cfg.adjust(m, Change::Reset);
        assert_eq!(cfg.look(m), cfg.look(Scope::Common));
        assert!(!cfg.charge.custom(m));
    }
    #[test]
    fn stale_placement_outline_and_tint_never_override_a_preset() {
        let c: Design = serde_json::from_value(serde_json::json!({
            "tint":{"fixed":"blue"}, "label":"below", "border":"arc",
            "individual":[
                {"style":"number","tint":"level","label":"off","border":"frame",
                 "weight":"fine","space":"airy","icon":"second"},
                {"label":"right","border":"off"}, {}, {}
            ]
        }))
        .unwrap();
        let cfg = Settings {
            charge: c,
            style: BatteryStyle::Frame,
            ..Default::default()
        };
        let k = Scope::Device(Peripheral::Keyboard);
        assert!(!cfg.charge.custom(k));
        assert_eq!(cfg.look(k).border(), Border::Frame);
        assert_eq!(cfg.look(k).label(), Label::Off);
        let m = Scope::Device(Peripheral::Mouse);
        assert_eq!(cfg.look(m).weight, Weight::Fine);
        assert_eq!(cfg.look(m).space, Space::Airy);
        assert_eq!(cfg.look(m).icon, Icon::Second);
        assert_eq!(cfg.look(m).label(), Label::Right);
        assert_eq!(cfg.look(m).border(), Border::Off);
        let encoded = serde_json::to_value(cfg.charge).unwrap();
        for field in ["label", "border", "tint"] {
            assert!(encoded.get(field).is_none());
            assert!(encoded["individual"][0].get(field).is_none());
        }
        assert_eq!(cfg.charge, serde_json::from_value(encoded).unwrap());
    }
}
