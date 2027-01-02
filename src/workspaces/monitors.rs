//! A transfer keeps screen ordinals, never the source PC's device keys.
//! The live layout still follows Windows display identity across reconnections.
use super::{Backup, Panel, Profile};
use crate::{
    layout::{ALL, Anchors, N},
    screens::{Display, Route},
    storage::Settings,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    anchors: Anchors,
    widgets: [bool; N],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ScreenMap {
    slots: Vec<Slot>,
    notice: Option<usize>,
}

impl ScreenMap {
    fn capture(panel: &Panel, displays: &[Display]) -> Self {
        let cfg = Settings {
            positions: panel.positions,
            screens: panel.screens.clone(),
            ..Settings::default()
        };
        let mut slots: Vec<_> = (0..displays.len())
            .map(|i| Slot {
                anchors: cfg.positions_on(i, displays),
                widgets: ALL.map(|widget| cfg.screens.selected(widget, i, displays)),
            })
            .collect();
        // A saved choice on an unplugged screen is represented by its
        // working fallback. Do not lose that tool on a different computer.
        for i in 0..N {
            if !slots.iter().any(|slot| slot.widgets[i]) {
                slots[0].widgets[i] = true;
            }
        }
        Self {
            slots,
            notice: cfg.screens.notice_index(displays),
        }
    }
    fn valid(&self) -> bool {
        self.slots.len() >= 2
            && self.notice.is_none_or(|n| n < self.slots.len())
            && (0..N).all(|i| self.slots.iter().any(|slot| slot.widgets[i]))
    }
    fn restore(&self, panel: &mut Panel, displays: &[Display]) {
        panel.positions = self.slots[0].anchors;
        if displays.len() < 2 || displays.iter().take(2).any(|s| !s.connected() || s.id == 0) {
            // Keep the legacy second role for later when this PC is undocked.
            return;
        }
        let mut cfg = Settings {
            positions: panel.positions,
            ..Settings::default()
        };
        let count = self.slots.len().min(displays.len());
        for (i, slot) in self.slots.iter().take(count).enumerate() {
            cfg.place_on(i, displays, slot.anchors);
        }
        for (i, widget) in ALL.into_iter().enumerate() {
            let first = self.slots[0].widgets[i];
            let second = self.slots[1].widgets[i];
            match (first, second) {
                (true, true) => cfg.route_on(widget, Route::Both, displays),
                (false, true) => cfg.route_on(widget, Route::Secondary, displays),
                // Default primary routing follows Windows when the primary
                // role is later changed, until the user pins other screens.
                _ => cfg.route(widget, Route::Primary),
            }
            for index in 2..count {
                if self.slots[index].widgets[i] {
                    cfg.toggle_screen(widget, index, displays);
                }
            }
            if !first && !second {
                // toggle_screen keeps the fallback when the chosen screen
                // does not exist on the new machine.
                cfg.toggle_screen(widget, 0, displays);
            }
        }
        cfg.set_notice_on(self.notice.map(|n| if n < count { n } else { 0 }), displays);
        panel.positions = cfg.positions;
        panel.screens = cfg.screens;
    }
}

impl Backup {
    pub fn from_computer(cfg: &Settings, displays: &[Display]) -> Self {
        let mut file = Self::from_settings(cfg);
        if displays.len() < 2 || !displays[1].connected() {
            return file;
        }
        let active = cfg.workspaces.active as usize;
        let current = Panel::capture(cfg);
        let plans = std::array::from_fn(|i| {
            if i == active {
                Some(ScreenMap::capture(&current, displays))
            } else {
                cfg.workspaces.saved[i]
                    .as_deref()
                    .map(|p| ScreenMap::capture(p, displays))
            }
        });
        file.screens = Some(Box::new(plans));
        file
    }
    pub(super) fn screen_maps_valid(&self) -> bool {
        self.screens.as_ref().is_none_or(|maps| {
            let active = self.profiles.active as usize;
            let Some(current) = maps[active].as_ref() else {
                return false;
            };
            maps.iter().enumerate().all(|(i, map)| {
                let used = i == active || self.profiles.saved[i].is_some();
                used == map.is_some()
                    && map
                        .as_ref()
                        .is_none_or(|m| m.valid() && m.slots.len() == current.slots.len())
            })
        })
    }
    pub fn apply_to_computer(mut self, target: &mut Settings, displays: &[Display]) {
        if let Some(maps) = self.screens.take() {
            for (i, map) in maps.iter().enumerate() {
                if let Some(m) = map {
                    if i == self.profiles.active as usize {
                        m.restore(&mut self.panel, displays);
                    } else if let Some(panel) = self.profiles.saved[i].as_deref_mut() {
                        m.restore(panel, displays);
                    }
                }
            }
        }
        self.apply(target);
    }
}

pub(super) type PortableScreens = Box<[Option<ScreenMap>; Profile::ALL.len()]>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Anchor, Widget::*};
    fn displays(base: u64, n: usize) -> Vec<Display> {
        (1..=n)
            .map(|i| Display {
                id: base + i as u64,
                width: 1920,
                height: 1080,
                dpi: 120,
                taskbar: true,
                ..Default::default()
            })
            .collect()
    }
    #[test]
    fn four_displays_restore_by_order_across_profiles_and_fall_back_on_a_laptop() {
        let src = displays(66155240, 4);
        let dst = displays(44558900, 4);
        let mut cfg = Settings::first_run();
        cfg.toggle_screen(Player, 3, &src);
        cfg.toggle_screen(Player, 0, &src);
        cfg.toggle_screen(Battery, 1, &src);
        cfg.toggle_screen(Battery, 2, &src);
        cfg.set_notice_on(Some(2), &src);
        let mut fourth = cfg.positions;
        fourth.0[Timers as usize] = Anchor::Right(125);
        cfg.place_on(3, &src, fourth);
        cfg.switch_profile(Profile::Work);
        cfg.toggle_screen(Player, 2, &src);
        let file = Backup::from_computer(&cfg, &src);
        let json = serde_json::to_string(&file).unwrap();
        assert!(!json.contains("6615524"));
        let file = Backup::parse(json.as_bytes()).unwrap();
        let mut local = Settings::first_run();
        file.clone().apply_to_computer(&mut local, &dst);
        let selected = |cfg: &Settings, widget| {
            (0..4)
                .filter(|&i| cfg.screens.selected(widget, i, &dst))
                .collect::<Vec<_>>()
        };
        assert_eq!(selected(&local, Player), [2, 3]);
        assert_eq!(selected(&local, Battery), [0, 1, 2]);
        local.switch_profile(Profile::Everyday);
        assert_eq!(selected(&local, Player), [3]);
        assert_eq!(local.screens.notice_index(&dst), Some(2));
        assert_eq!(local.positions_on(3, &dst), fourth);
        file.clone().apply_to_computer(&mut local, &dst[..2]);
        assert_eq!(selected(&local, Player), [0]);
        assert_eq!(local.screens.notice_index(&dst[..2]), Some(0));
        file.apply_to_computer(&mut local, &dst[..1]);
        assert_eq!(local.screens.filter_on(0, &dst[..1], [31; N]), [31; N]);
    }
    #[test]
    fn malformed_projection_is_rejected_before_application() {
        let file = Backup::from_computer(&Settings::first_run(), &displays(999, 4));
        let mut json = serde_json::to_value(file).unwrap();
        json["screens"][0]["notice"] = 4.into();
        assert!(Backup::parse(&serde_json::to_vec(&json).unwrap()).is_err());
    }
}
