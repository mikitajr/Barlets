//! Per-device preferences override only the fields the user changed. Physical
//! indices never follow the display order. Bluetooth shares a single anonymous slot.
use crate::{
    devices::Peripheral,
    layout::Widget,
    model::{BatteryStyle, Density},
    storage::Settings,
};
use serde::{Deserialize, Serialize};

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
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Label {
    #[default]
    Preset,
    Off,
    Right,
    Below,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Border {
    #[default]
    Preset,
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
    pub label: Label,
    pub border: Border,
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
            label: Label::default(),
            border: Border::default(),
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
    Label(Label),
    Border(Border),
    Space(Space),
    Shine(bool),
    Reset,
}
impl Look {
    pub fn label(self) -> Label {
        use BatteryStyle::*;
        if self.label != Label::Preset {
            return self.label;
        }
        match self.style {
            Ring if self.size == Density::Mini => Label::Off,
            Number | Bar | Ring => Label::Right,
            Stack => Label::Below,
            _ => Label::Off,
        }
    }
    pub fn border(self) -> Border {
        if self.border != Border::Preset {
            return self.border;
        }
        match self.style {
            BatteryStyle::Contour | BatteryStyle::Ring => Border::Circle,
            BatteryStyle::Frame => Border::Frame,
            BatteryStyle::Arc => Border::Arc,
            _ => Border::Off,
        }
    }
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Style(v) => {
                self.style = v;
                self.label = Label::Preset;
                self.border = Border::Preset;
            }
            Change::Size(v) => self.size = v,
            Change::Weight(v) => self.weight = v,
            Change::Icon(v) => self.icon = v,
            Change::Label(v) => self.label = v,
            Change::Border(v) => self.border = v,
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
    label: Option<Label>,
    #[serde(skip_serializing_if = "Option::is_none")]
    border: Option<Border>,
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
            label: self.label.unwrap_or(base.label),
            border: self.border.unwrap_or(base.border),
            space: self.space.unwrap_or(base.space),
            shine: self.shine.unwrap_or(base.shine),
        }
    }
    fn set(&mut self, base: Look, change: Change) {
        match change {
            Change::Style(v) => {
                self.style = (v != base.style).then_some(v);
                // Choosing a preset explicitly selects its own label and edge.
                // A custom preset on a device survives future edits to Common.
                self.label =
                    (v != base.style || base.label != Label::Preset).then_some(Label::Preset);
                self.border =
                    (v != base.style || base.border != Border::Preset).then_some(Border::Preset);
            }
            Change::Size(v) => self.size = (v != base.size).then_some(v),
            Change::Weight(v) => self.weight = (v != base.weight).then_some(v),
            Change::Icon(v) => self.icon = (v != base.icon).then_some(v),
            Change::Label(v) => {
                self.label = (self.style.is_some() || v != base.label()).then_some(v)
            }
            Change::Border(v) => {
                self.border = (self.style.is_some() || v != base.border()).then_some(v)
            }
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
    label: Label,
    border: Border,
    space: Space,
    shine: bool,
    individual: [Local; 4],
}
impl Default for Design {
    fn default() -> Self {
        Self {
            weight: Weight::default(),
            icon: Icon::default(),
            label: Label::default(),
            border: Border::default(),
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
    pub fn look(&self, scope: Scope) -> Look {
        let c = &self.charge;
        let base = Look {
            style: self.style,
            size: self.density[Widget::Battery as usize],
            weight: c.weight,
            icon: c.icon,
            label: c.label,
            border: c.border,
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
        self.density[Widget::Battery as usize] = common.size;
        c.weight = common.weight;
        c.icon = common.icon;
        c.label = common.label;
        c.border = common.border;
        c.space = common.space;
        c.shine = common.shine;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presets_keep_icons_and_choose_their_own_caption_and_outline() {
        let mut cfg = Settings::default();
        let m = Scope::Device(Peripheral::Mouse);
        let h = Scope::Device(Peripheral::Headset);
        cfg.adjust(Scope::Common, Change::Style(BatteryStyle::Contour));
        assert_eq!(cfg.look(m).label(), Label::Off);
        assert_eq!(cfg.look(m).border(), Border::Circle);
        cfg.adjust(m, Change::Icon(Icon::Third));
        cfg.adjust(m, Change::Label(Label::Right));
        cfg.adjust(m, Change::Border(Border::Arc));
        cfg.adjust(Scope::Common, Change::Style(BatteryStyle::Frame));
        assert_eq!(cfg.look(m).border(), Border::Arc);
        assert_eq!(cfg.look(m).label(), Label::Right);
        assert_eq!(cfg.look(h).border(), Border::Frame);
        assert_eq!(cfg.look(h).label(), Label::Off);
        assert_eq!(cfg.look(h).icon, Icon::Classic);
        cfg.adjust(m, Change::Style(BatteryStyle::Stack));
        assert_eq!(cfg.look(m).icon, Icon::Third);
        assert_eq!(cfg.look(m).label(), Label::Below);
        assert_eq!(cfg.look(m).border(), Border::Off);
        cfg.adjust(Scope::Common, Change::Border(Border::Arc));
        cfg.adjust(Scope::Common, Change::Label(Label::Right));
        assert_eq!(cfg.look(m).border(), Border::Off);
        assert_eq!(cfg.look(m).label(), Label::Below);
        cfg.adjust(m, Change::Reset);
        assert_eq!(cfg.look(m), cfg.look(Scope::Common));
        assert!(!cfg.charge.custom(m));
    }
    #[test]
    fn legacy_swatches_have_no_effect_but_the_other_preferences_survive() {
        let c:Design=serde_json::from_str(r#"{"tint":{"fixed":"blue"},"individual":[{"tint":"level","weight":"fine","space":"airy"},{},{},{}]}"#).unwrap();
        let mut cfg = Settings {
            charge: c,
            ..Default::default()
        };
        let m = Scope::Device(Peripheral::Mouse);
        assert_eq!(cfg.look(m).weight, Weight::Fine);
        assert_eq!(cfg.look(m).space, Space::Airy);
        cfg.adjust(m, Change::Icon(Icon::Second));
        cfg.adjust(m, Change::Label(Label::Below));
        cfg.adjust(m, Change::Border(Border::Frame));
        let encoded = serde_json::to_string(&cfg).unwrap();
        assert!(!encoded.contains("\"tint\""));
        assert_eq!(cfg, serde_json::from_str(&encoded).unwrap());
    }
}
