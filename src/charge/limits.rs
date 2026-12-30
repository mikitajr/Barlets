use super::{BatteryStyle, Change, Density, Local, Look, Settings, Space, Weight, Widget};
use crate::quota::CLIENTS;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const LIMITS: usize = Widget::Limits as usize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LimitDesign {
    style: BatteryStyle,
    weight: Weight,
    space: Space,
    shine: bool,
    // Catalogue slots make drawing allocation-free. Only stable provider IDs
    // cross the persistence boundary, independent of catalogue or display order.
    #[serde(serialize_with = "write_providers")]
    providers: [Local; CLIENTS.len()],
}

fn write_providers<S: serde::Serializer>(
    providers: &[Local; CLIENTS.len()],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(
        CLIENTS
            .iter()
            .zip(providers)
            .filter_map(|((id, _), local)| (*local != Local::default()).then_some((id, local))),
    )
}

impl Default for LimitDesign {
    fn default() -> Self {
        Self {
            style: BatteryStyle::Number,
            weight: Weight::default(),
            space: Space::default(),
            shine: true,
            providers: Default::default(),
        }
    }
}

impl LimitDesign {
    pub(crate) fn read<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(d)?;
        // Read fields independently so one future style cannot erase the
        // remaining choices. Brands always supply their own icon.
        let local = |v: &Value| Local {
            style: BatteryStyle::deserialize(&v["style"]).ok(),
            weight: Weight::deserialize(&v["weight"]).ok(),
            space: Space::deserialize(&v["space"]).ok(),
            shine: v["shine"].as_bool(),
            size: Density::deserialize(&v["size"])
                .ok()
                .filter(|s| *s != Density::Compact),
            icon: None,
        };
        let common = local(&raw);
        Ok(Self {
            style: common.style.unwrap_or(BatteryStyle::Number),
            weight: common.weight.unwrap_or_default(),
            space: common.space.unwrap_or_default(),
            shine: common.shine.unwrap_or(true),
            providers: std::array::from_fn(|i| {
                raw["providers"]
                    .get(CLIENTS[i].0)
                    .map(local)
                    .unwrap_or_default()
            }),
        })
    }
}

impl Local {
    fn set_limit(&mut self, common: Look, change: Change) {
        // Devices can pin a matching preset. AI providers inherit it instead.
        if let Change::Style(style) = change {
            self.style = (style != common.style).then_some(style);
        } else {
            self.set(common, change);
        }
    }
}

impl Settings {
    pub fn limit_look(&self, provider: Option<usize>) -> Look {
        let design = &self.limit_design;
        let common = Look {
            style: design.style,
            size: match self.density[LIMITS] {
                Density::Mini => Density::Mini,
                _ => Density::Full,
            },
            weight: design.weight,
            space: design.space,
            shine: design.shine,
            icon: Default::default(),
        };
        provider
            .and_then(|i| design.providers.get(i))
            .map_or(common, |local| local.resolve(common))
    }

    pub fn custom_limit(&self, provider: usize) -> bool {
        self.limit_design
            .providers
            .get(provider)
            .is_some_and(|local| *local != Local::default())
    }

    pub fn adjust_limit(&mut self, provider: Option<usize>, change: Change) {
        if matches!(change, Change::Icon(_) | Change::Size(Density::Compact)) {
            return;
        }
        let mut common = self.limit_look(None);
        let design = &mut self.limit_design;
        if let Some(i) = provider {
            if let Some(local) = design.providers.get_mut(i) {
                local.set_limit(common, change);
            }
            return;
        }
        if change == Change::Reset {
            *design = LimitDesign::default();
            self.density[LIMITS] = Density::Full;
            return;
        }
        common.apply(change);
        design.style = common.style;
        self.density[LIMITS] = common.size;
        design.weight = common.weight;
        design.space = common.space;
        design.shine = common.shine;
        // Reapplying even the active choice in All clears that field alone.
        for local in &mut design.providers {
            local.set_limit(common, change);
        }
    }
}
