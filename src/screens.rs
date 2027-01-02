//! Unconfigured widgets follow the current Windows primary. Explicit selections
//! use stable local hashes, never window handles, connector names or raw IDs.
use crate::{
    layout::{ALL, Anchors, N, Rail, Slots, Widget, Widths},
    storage::Settings,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(usize)]
pub enum Screen {
    #[default]
    Primary,
    Secondary,
}
impl Screen {
    pub const ALL: [Self; 2] = [Self::Primary, Self::Secondary];
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    #[default]
    Primary,
    Secondary,
    Both,
}
impl Route {
    pub fn shows(self, screen: Screen, has_secondary: bool) -> bool {
        if !has_secondary {
            return screen == Screen::Primary;
        }
        match screen {
            Screen::Primary => self != Self::Secondary,
            Screen::Secondary => self != Self::Primary,
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeScreen {
    #[default]
    Primary,
    Secondary,
    Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Display {
    /// Zero means Windows didn't provide a usable identity.
    pub id: u64,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub dpi: u32,
    pub taskbar: bool,
}
impl Display {
    pub fn midpoint(self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
    pub fn connected(self) -> bool {
        self.width > 0 && self.height > 0
    }
    /// Relative position for an extended desktop, including negative origins.
    pub fn side(self, first: Display) -> &'static str {
        if !self.connected() {
            return crate::tr!(screen_disconnected);
        }
        let (x, y) = self.midpoint();
        let (a, b) = first.midpoint();
        if (x - a).abs() >= (y - b).abs() {
            if x < a {
                crate::tr!(screen_left)
            } else {
                crate::tr!(screen_right)
            }
        } else if y < b {
            crate::tr!(screen_above)
        } else {
            crate::tr!(screen_below)
        }
    }
}

fn display_id(displays: &[Display], index: usize) -> Option<u64> {
    let d = displays.get(index)?;
    (d.connected() && d.id != 0).then_some(d.id)
}

/// One pass over available taskbars, with the primary processed last.
#[derive(Default)]
pub struct StripPlacement {
    placed: [bool; N],
    pub fallback: [bool; N],
    pub no_room: [bool; N],
}
impl StripPlacement {
    pub fn arrange(
        &mut self,
        cfg: &Settings,
        displays: &[Display],
        index: usize,
        rail: Rail,
        all: Widths,
    ) -> Slots {
        self.arrange_group(cfg, displays, index, rail, all, &[]).0
    }

    /// Try successively smaller widths only when a group competes for space.
    /// Keep a larger layout on ties and always prefer the requested widgets
    /// on this monitor over temporary copies from another display.
    pub fn arrange_group(
        &mut self,
        cfg: &Settings,
        displays: &[Display],
        index: usize,
        rail: Rail,
        all: Widths,
        smaller: &[i32],
    ) -> (Slots, i32) {
        let player = Widget::Player as usize;
        let mut width = all[player];
        if !displays
            .get(index)
            .is_some_and(|d| d.connected() && d.taskbar)
        {
            return ([None; N], width);
        }
        let mut requested = [0; N];
        let mut temporary = [0; N];
        for (i, widget) in ALL.into_iter().enumerate() {
            if all[i] <= 0 {
                continue;
            }
            if cfg.screens.selected(widget, index, displays) {
                requested[i] = all[i];
            } else if index == 0 && !self.placed[i] {
                temporary[i] = all[i];
            }
        }
        let anchors = cfg.positions_on(index, displays);
        let fit = |primary, spare| {
            if spare == [0; N] {
                rail.arrange(primary, anchors)
            } else {
                rail.accommodate(primary, spare, anchors)
            }
        };
        let mut slots = fit(requested, temporary);
        if !smaller.is_empty() && requested[player] + temporary[player] > 0 {
            let count = |s: &Slots| {
                let present = s.iter().enumerate().filter(|(_, slot)| slot.is_some());
                (
                    present.clone().filter(|(i, _)| requested[*i] > 0).count(),
                    present.count(),
                    s[player].is_some(),
                )
            };
            let wanted = (0..N)
                .filter(|&i| requested[i] > 0 || temporary[i] > 0)
                .count();
            let mut score = count(&slots);
            for &w in smaller {
                if score.1 == wanted {
                    break;
                }
                if w <= 0 || w >= width {
                    continue;
                }
                let (mut primary, mut spare) = (requested, temporary);
                if primary[player] > 0 {
                    primary[player] = w;
                } else {
                    spare[player] = w;
                }
                let trial = fit(primary, spare);
                let next = count(&trial);
                if next > score {
                    slots = trial;
                    score = next;
                    width = w;
                }
            }
        }
        for (i, slot) in slots.iter().enumerate() {
            if !self.placed[i] && (requested[i] > 0 || temporary[i] > 0) {
                self.no_room[i] = slot.is_none();
                self.fallback[i] = temporary[i] > 0 && slot.is_some();
            }
        }
        (slots, width)
    }

    /// Confirm each allocated slot. Ordinary primary slots need no Win32 query.
    pub fn docked(&mut self, index: usize, i: usize, visible: impl FnOnce() -> bool) {
        if index != 0 {
            self.placed[i] |= visible();
        } else if self.fallback[i] {
            self.fallback[i] = visible();
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Screens {
    // Keep the original fields readable by older versions and for offline setup.
    #[serde(deserialize_with = "read_slots")]
    routes: [Route; N],
    secondary: Option<Anchors>,
    pub notice: NoticeScreen,
    #[serde(deserialize_with = "read_slots", skip_serializing_if = "no_pins")]
    pinned: [Vec<u64>; N],
    #[serde(skip_serializing_if = "Option::is_none")]
    notice_id: Option<u64>,
    // Associate the two existing anchor slots with their original displays
    // without duplicating them in the map when displays are reordered.
    #[serde(skip_serializing_if = "Option::is_none")]
    primary_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    secondary_id: Option<u64>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    layouts: BTreeMap<u64, Anchors>,
}
fn no_pins(pinned: &[Vec<u64>; N]) -> bool {
    pinned.iter().all(Vec::is_empty)
}
fn read_slots<'de, T: Deserialize<'de> + Default, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<[T; N], D::Error> {
    let entries = Vec::<T>::deserialize(d)?;
    let mut slots = std::array::from_fn(|_| T::default());
    for (slot, saved) in slots.iter_mut().zip(entries) {
        *slot = saved;
    }
    Ok(slots)
}
impl Screens {
    /// Transfer the two-screen intent without this machine's display identities.
    /// A secondary layout remains useful on a different pair of displays.
    pub fn portable(&self) -> Self {
        Self {
            routes: self.routes,
            secondary: self.secondary,
            notice: self.notice,
            ..Self::default()
        }
    }
    pub fn route(&self, w: Widget) -> Route {
        self.routes[w as usize]
    }
    /// A check mark describes the saved choice even if a different taskbar
    /// currently hosts the fallback copy.
    pub fn selected(&self, w: Widget, index: usize, displays: &[Display]) -> bool {
        let pins = &self.pinned[w as usize];
        if !pins.is_empty() {
            if let Some(id) = display_id(displays, index) {
                return pins.contains(&id);
            }
            // When the former secondary becomes the only monitor, its old
            // role must not create another check mark in the offline slot.
            if pins
                .iter()
                .all(|id| displays.iter().any(|d| d.connected() && d.id == *id))
            {
                return false;
            }
        }
        Screen::ALL
            .get(index)
            .is_some_and(|&s| self.route(w).shows(s, true))
    }
    pub fn notice_index(&self, displays: &[Display]) -> Option<usize> {
        if self.notice == NoticeScreen::Cursor {
            return None;
        }
        if let Some(id) = self.notice_id {
            return Some(
                displays
                    .iter()
                    .position(|d| d.connected() && d.id == id)
                    .unwrap_or(0),
            );
        }
        Some(usize::from(
            self.notice == NoticeScreen::Secondary
                && displays.get(1).is_some_and(|d| d.connected()),
        ))
    }
    pub fn filter_on(&self, index: usize, displays: &[Display], widths: Widths) -> Widths {
        if !displays
            .get(index)
            .is_some_and(|d| d.connected() && d.taskbar)
        {
            return [0; N];
        }
        std::array::from_fn(|i| {
            let widget = crate::layout::ALL[i];
            if widths[i] == 0 {
                return 0;
            }
            if self.selected(widget, index, displays)
                || index == 0
                    && !displays.iter().enumerate().skip(1).any(|(j, d)| {
                        d.connected() && d.taskbar && self.selected(widget, j, displays)
                    })
            {
                widths[i]
            } else {
                0
            }
        })
    }
    pub fn filter(&self, screen: Screen, has_secondary: bool, widths: Widths) -> Widths {
        std::array::from_fn(|i| {
            if self.routes[i].shows(screen, has_secondary) {
                widths[i]
            } else {
                0
            }
        })
    }
    pub fn primary_only(&mut self) {
        self.routes.fill(Route::Primary);
        for pins in &mut self.pinned {
            pins.clear();
        }
        self.notice = NoticeScreen::Primary;
        self.notice_id = None;
    }
}
impl Settings {
    fn saved_layout(&self, id: u64) -> Option<Anchors> {
        if self.screens.primary_id == Some(id) {
            Some(self.positions)
        } else if self.screens.secondary_id == Some(id) {
            self.screens.secondary
        } else {
            self.screens.layouts.get(&id).copied()
        }
    }
    pub fn positions_on(&self, index: usize, displays: &[Display]) -> Anchors {
        let Some(id) = display_id(displays, index) else {
            return self.positions_for(if index == 1 {
                Screen::Secondary
            } else {
                Screen::Primary
            });
        };
        if let Some(saved) = self.saved_layout(id) {
            return saved;
        }
        if index == 1
            && self.screens.secondary_id.is_none()
            && let Some(legacy) = self.screens.secondary
        {
            return legacy;
        }
        if index != 0 {
            return self.positions_on(0, displays);
        }
        if self.screens.primary_id.is_none() {
            self.positions
        } else {
            Anchors::default()
        }
    }
    pub fn place_on(&mut self, index: usize, displays: &[Display], anchors: Anchors) {
        let Some(id) = display_id(displays, index) else {
            if let Some(&screen) = Screen::ALL.get(index) {
                self.place(screen, anchors);
            }
            return;
        };
        if self.screens.primary_id == Some(id) {
            self.positions = anchors;
        } else if self.screens.secondary_id == Some(id) {
            self.screens.secondary = Some(anchors);
        } else if let Some(saved) = self.screens.layouts.get_mut(&id) {
            *saved = anchors;
        } else if index == 0 && self.screens.primary_id.is_none() {
            self.screens.primary_id = Some(id);
            self.positions = anchors;
        } else if index == 1 && self.screens.secondary_id.is_none() {
            self.screens.secondary_id = Some(id);
            self.screens.secondary = Some(anchors);
        } else {
            self.screens.layouts.insert(id, anchors);
        }
    }
    /// Migrate an existing two-screen profile only when both roles can be
    /// identified. Default primary-only preferences stay portable.
    pub fn bind_displays(&mut self, displays: &[Display]) -> bool {
        let (Some(a), Some(b)) = (display_id(displays, 0), display_id(displays, 1)) else {
            return false;
        };
        if a == b {
            return false;
        }
        let mut changed = false;
        if self.screens.primary_id.is_none()
            && self.positions != Anchors::default()
            && self.saved_layout(a).is_none()
        {
            self.screens.primary_id = Some(a);
            changed = true;
        }
        if self.screens.secondary_id.is_none()
            && self.screens.secondary.is_some()
            && self.saved_layout(b).is_none()
        {
            self.screens.secondary_id = Some(b);
            changed = true;
        }
        if self.screens.notice == NoticeScreen::Secondary && self.screens.notice_id.is_none() {
            self.screens.notice_id = Some(b);
            changed = true;
        }
        for w in crate::layout::ALL {
            let route = self.screens.route(w);
            if route != Route::Primary && self.screens.pinned[w as usize].is_empty() {
                self.route_on(w, route, displays);
                changed = true;
            }
        }
        changed
    }
    pub fn route_on(&mut self, w: Widget, route: Route, displays: &[Display]) {
        let a = display_id(displays, 0);
        let b = display_id(displays, 1);
        if (route != Route::Primary && b.is_none()) || (route != Route::Secondary && a.is_none()) {
            self.route(w, route);
            return;
        }
        self.screens.routes[w as usize] = route;
        self.screens.pinned[w as usize].clear();
        for screen in Screen::ALL {
            if route.shows(screen, true) {
                let i = screen as usize;
                let id = displays[i].id;
                self.screens.pinned[w as usize].push(id);
                if self.saved_layout(id).is_none() {
                    self.place_on(i, displays, self.positions_on(i, displays));
                }
            }
        }
    }
    pub fn toggle_screen(&mut self, w: Widget, index: usize, displays: &[Display]) {
        let Some(id) = display_id(displays, index) else {
            return;
        };
        let selected = self.screens.selected(w, index, displays);
        if selected
            && !displays
                .iter()
                .enumerate()
                .any(|(i, d)| i != index && d.connected() && self.screens.selected(w, i, displays))
        {
            // Offline selections do not count as a remaining visible copy.
            return;
        }
        let i = w as usize;
        if self.screens.pinned[i].is_empty() {
            self.route_on(w, self.screens.route(w), displays);
        }
        if selected {
            self.screens.pinned[i].retain(|&pin| pin != id);
        } else {
            self.screens.pinned[i].push(id);
            if self.saved_layout(id).is_none() {
                self.place_on(index, displays, self.positions_on(index, displays));
            }
        }
        // A two-screen reader can still show the surviving first/second copies.
        self.screens.routes[i] = match (
            self.screens.selected(w, 0, displays),
            self.screens.selected(w, 1, displays),
        ) {
            (true, true) => Route::Both,
            (false, true) => Route::Secondary,
            _ => Route::Primary,
        };
    }
    pub fn set_notice_on(&mut self, index: Option<usize>, displays: &[Display]) {
        self.screens.notice_id = index.and_then(|i| display_id(displays, i));
        self.screens.notice = match index {
            None => NoticeScreen::Cursor,
            Some(1) => NoticeScreen::Secondary,
            _ => NoticeScreen::Primary,
        };
    }
    pub fn positions_for(&self, screen: Screen) -> Anchors {
        match screen {
            Screen::Primary => self.positions,
            Screen::Secondary => self.screens.secondary.unwrap_or(self.positions),
        }
    }
    pub fn place(&mut self, screen: Screen, anchors: Anchors) {
        match screen {
            Screen::Primary => self.positions = anchors,
            Screen::Secondary => self.screens.secondary = Some(anchors),
        }
    }
    pub fn route(&mut self, item: Widget, route: Route) {
        self.screens.pinned[item as usize].clear();
        if route != Route::Primary {
            // Snapshot only on first assignment. Subsequent drags on either
            // screen, including while undocked, never move the other layout.
            self.screens.secondary.get_or_insert(self.positions);
        }
        self.screens.routes[item as usize] = route;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Preset;

    fn monitor(id: u64) -> Display {
        Display {
            id,
            width: 1920,
            height: 1080,
            taskbar: true,
            ..Default::default()
        }
    }

    #[test]
    fn player_group_uses_each_monitors_available_space() {
        let displays = [monitor(1), monitor(2)];
        let mut cfg = Settings::default();
        for w in [Widget::Player, Widget::Limits] {
            cfg.route_on(w, Route::Both, &displays);
        }
        let mut pass = StripPlacement::default();
        for (i, len, expected) in [(1, 252, 120), (0, 600, 348)] {
            let (slots, width) = pass.arrange_group(
                &cfg,
                &displays,
                i,
                Rail::new(len, 96, 4, vec![]),
                [348, 80, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                &[220, 120, 68],
            );
            assert_eq!(width, expected);
            assert!(slots[0].is_some() && slots[1].is_some());
            for n in 0..2 {
                pass.docked(i, n, || true);
            }
        }
        assert!(!pass.no_room.contains(&true));
    }

    #[test]
    fn primary_widgets_keep_their_slots_when_a_secondary_copy_must_move() {
        let mut cfg = Settings::default();
        let pair = [monitor(1), monitor(2)];
        cfg.route_on(Widget::Player, Route::Secondary, &pair);
        let widths = [66, 0, 0, 0, 0, 34, 0, 0, 0, 0, 0];
        let player = Widget::Player as usize;
        let mic = Widget::Microphone as usize;
        let primary = |w| Rail::new(w, 96, 4, vec![]);
        for displays in [
            &pair[..],
            &pair[..1],
            &[
                pair[0],
                Display {
                    taskbar: false,
                    ..pair[1]
                },
            ][..],
        ] {
            for width in [100, 111, 112, 256] {
                let mut pass = StripPlacement::default();
                if displays.get(1).is_some_and(|d| d.taskbar) {
                    let secondary = pass.arrange(&cfg, displays, 1, primary(64), widths);
                    assert_eq!(secondary, [None; N]);
                }
                let expected =
                    primary(width).arrange([0, 0, 0, 0, 0, 34, 0, 0, 0, 0, 0], Anchors::default());
                let slots = pass.arrange(&cfg, displays, 0, primary(width), widths);
                assert_eq!(slots[mic], expected[mic], "width {width}");
                assert_eq!(slots[player].is_some(), width >= 112);
                for (i, x) in slots.iter().enumerate() {
                    if x.is_some() {
                        pass.docked(0, i, || true);
                    }
                }
                assert_eq!(
                    pass.fallback,
                    ALL.map(|w| w == Widget::Player && width >= 112)
                );
                assert_eq!(
                    pass.no_room,
                    ALL.map(|w| w == Widget::Player && width < 112)
                );
            }
        }
    }

    #[test]
    fn a_temporary_player_does_not_move_linked_primary_controls() {
        let displays = [monitor(1), monitor(2)];
        let mut cfg = Settings::default();
        cfg.route_on(Widget::Player, Route::Secondary, &displays);
        let mut pass = StripPlacement::default();
        let rail = Rail::new(768, 144, 6, vec![crate::layout::Span(310, 550)]);
        let primary = [0, 0, 0, 108, 0, 0, 54, 0, 0, 0, 0];
        let expected = rail.arrange(primary, Anchors::default());
        let mut forced = primary;
        forced[0] = 120;
        let slots = pass.arrange(&cfg, &displays, 0, rail, forced);
        assert_eq!(slots[1..], expected[1..]);
        let x = slots[0].unwrap();
        assert!(x >= slots[6].unwrap() + 54 + 9 && (x + 120 <= 304 || x >= 556));
    }

    #[test]
    fn a_temporary_mixer_can_snap_to_primary_neighbours_or_keep_a_free_drop() {
        use crate::layout::Anchor;
        let displays = [monitor(1), monitor(2)];
        let mut cfg = Settings::default();
        cfg.route_on(Widget::Mixer, Route::Secondary, &displays);
        let widths = [66, 80, 0, 0, 36, 0, 0, 0, 0, 0, 0];
        let rail = || Rail::new(700, 96, 4, vec![]);
        let mut anchors = Anchors::default();
        anchors.0[Widget::Limits as usize] = Anchor::Left(220);
        cfg.place_on(0, &displays, anchors);
        let slots = StripPlacement::default().arrange(&cfg, &displays, 0, rail(), widths);
        let lane = rail().lane(Widget::Mixer, widths, slots).unwrap();
        for snap in [true, false] {
            let drop = lane.project(313, snap);
            assert_eq!(drop.x, if snap { 308 } else { 313 });
            cfg.place_on(0, &displays, lane.finish(anchors, drop));
            let next = StripPlacement::default().arrange(&cfg, &displays, 0, rail(), widths);
            assert_eq!(next[Widget::Mixer as usize], Some(drop.x));
            assert_eq!(next[..2], slots[..2]);
        }
    }

    #[test]
    fn placement_notices_require_real_widths_and_visible_fallbacks() {
        let mut cfg = Settings::default();
        let displays = [monitor(1), monitor(2), monitor(3)];
        cfg.route_on(Widget::Player, Route::Secondary, &displays);
        cfg.toggle_screen(Widget::Player, 2, &displays);
        cfg.route_on(Widget::Battery, Route::Secondary, &displays);
        let player = Widget::Player as usize;
        let widths = [66, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let run = |sizes: [Option<i32>; 3], visible: [bool; 3]| {
            let mut pass = StripPlacement::default();
            let mut slots = [false; 3];
            for index in (0..3).rev() {
                let Some(size) = sizes[index] else { continue };
                let rail = Rail::new(size, 96, 4, vec![]);
                let arr = pass.arrange(&cfg, &displays, index, rail, widths);
                slots[index] = arr[player].is_some();
                if slots[index] {
                    pass.docked(index, player, || visible[index]);
                }
            }
            assert!(!pass.fallback[1..].contains(&true));
            assert!(!pass.no_room[1..].contains(&true));
            (slots, pass.fallback[player], pass.no_room[player])
        };
        let wide = Some(160);
        let small = Some(58);
        assert_eq!(
            run([wide, wide, small], [true; 3]),
            ([false, true, false], false, false)
        );
        assert_eq!(
            run([wide, small, wide], [true; 3]),
            ([false, false, true], false, false)
        );
        assert_eq!(
            run([wide, wide, None], [true, false, true]),
            ([true, true, false], true, false)
        );
        assert_eq!(
            run([wide, None, None], [false; 3]),
            ([true, false, false], false, false)
        );
        assert_eq!(
            run([small, small, None], [true; 3]),
            ([false; 3], false, true)
        );
        assert_eq!(run([None; 3], [true; 3]), ([false; 3], false, false));
    }

    #[test]
    fn every_selection_and_taskbar_combination_keeps_exactly_the_available_copies() {
        let w = Widget::Mixer;
        const COUNT: usize = 5;
        let mut displays: [Display; COUNT] = std::array::from_fn(|i| monitor(u64::MAX - i as u64));
        for selected in 1..1 << COUNT {
            let mut cfg = Settings::default();
            for index in 1..COUNT {
                if selected & (1 << index) != 0 {
                    cfg.toggle_screen(w, index, &displays);
                }
            }
            if selected & 1 == 0 {
                cfg.toggle_screen(w, 0, &displays);
            }
            let restored: Settings =
                serde_json::from_value(serde_json::to_value(&cfg).unwrap()).unwrap();
            assert_eq!(restored, cfg);
            for index in 0..COUNT {
                assert_eq!(
                    cfg.screens.selected(w, index, &displays),
                    selected & (1 << index) != 0
                );
                let mut toggled = cfg.clone();
                toggled.toggle_screen(w, index, &displays);
                let next = selected ^ (1 << index);
                let expected = if next == 0 { selected } else { next };
                for i in 0..COUNT {
                    assert_eq!(
                        toggled.screens.selected(w, i, &displays),
                        expected & (1 << i) != 0
                    );
                }
            }
            for bars in 0..1 << COUNT {
                for (i, d) in displays.iter_mut().enumerate() {
                    d.taskbar = bars & (1 << i) != 0;
                }
                let copies = if bars & selected == 0 {
                    bars & 1
                } else {
                    bars & selected
                };
                let mut pass = StripPlacement::default();
                for i in (0..COUNT).rev() {
                    let mut widths = [0; N];
                    widths[w as usize] = 76;
                    let expected = if copies & (1 << i) != 0 {
                        widths
                    } else {
                        [0; N]
                    };
                    assert_eq!(cfg.screens.filter_on(i, &displays, widths), expected);
                    let rail = Rail::new(768, 96, 4, vec![]);
                    let slots = pass.arrange(&cfg, &displays, i, rail, widths);
                    assert_eq!(slots.map(|x| x.is_some()), expected.map(|w| w > 0));
                    if slots[w as usize].is_some() {
                        pass.docked(i, w as usize, || {
                            assert!(i != 0 || selected & 1 == 0, "ordinary primary probe");
                            true
                        });
                    }
                }
                assert_eq!(
                    pass.fallback[w as usize],
                    copies & 1 != 0 && selected & 1 == 0
                );
                assert_eq!(pass.no_room, [false; N]);
            }
        }
    }

    #[test]
    fn a_selected_monitor_becoming_the_only_primary_does_not_add_an_offline_copy() {
        let mut cfg = Settings::default();
        let displays = [monitor(12), monitor(22)];
        cfg.route_on(Widget::Player, Route::Secondary, &displays);
        let solo = &displays[1..];
        assert!(cfg.screens.selected(Widget::Player, 0, solo));
        assert!(!cfg.screens.selected(Widget::Player, 1, solo));
        assert_eq!(cfg.screens.filter_on(0, solo, [42; N]), [42; N]);
        let replacement = [monitor(12), monitor(23)];
        assert!(!cfg.screens.selected(Widget::Player, 1, &replacement));
        assert_eq!(cfg.screens.filter_on(0, &replacement, [42; N]), [42; N]);
    }

    #[test]
    fn only_explicit_legacy_destinations_and_custom_layouts_are_migrated() {
        let pair = [monitor(12), monitor(22)];
        let mut cfg = Settings::default();
        let unchanged = cfg.clone();
        assert!(!cfg.bind_displays(&pair));
        assert_eq!(cfg, unchanged);
        cfg.route(Widget::Speed, Route::Secondary);
        cfg.route(Widget::Mixer, Route::Both);
        cfg.screens.notice = NoticeScreen::Secondary;
        cfg.place(Screen::Primary, Preset::Left.anchors());
        cfg.place(Screen::Secondary, Preset::Right.anchors());
        let old = serde_json::to_value(&cfg).unwrap();
        assert!(!cfg.bind_displays(&pair[..1]));
        assert!(!cfg.bind_displays(&[pair[0], monitor(0)]));
        assert_eq!(serde_json::to_value(&cfg).unwrap(), old);
        assert!(cfg.bind_displays(&pair));
        assert!(!cfg.bind_displays(&pair));
        let reordered = [monitor(23), pair[0], pair[1]];
        assert!(!cfg.bind_displays(&reordered));
        assert_eq!(cfg.screens.notice_index(&reordered), Some(2));
        assert!(cfg.screens.selected(Widget::Player, 0, &reordered));
        assert!(!cfg.screens.selected(Widget::Speed, 1, &reordered));
        assert!(cfg.screens.selected(Widget::Speed, 2, &reordered));
        assert!(!cfg.screens.selected(Widget::Mixer, 0, &reordered));
        assert!(cfg.screens.selected(Widget::Mixer, 1, &reordered));
        assert!(cfg.screens.selected(Widget::Mixer, 2, &reordered));
        assert_eq!(cfg.positions_on(1, &reordered), Preset::Left.anchors());
        assert_eq!(cfg.positions_on(2, &reordered), Preset::Right.anchors());
    }

    #[test]
    fn unlimited_destinations_follow_their_ids_through_primary_changes_and_restarts() {
        let mut displays: Vec<_> = (1..=90).map(monitor).collect();
        let mut cfg = Settings::default();
        let w = Widget::Downloads;
        cfg.toggle_screen(w, 89, &displays);
        cfg.toggle_screen(w, 0, &displays);
        cfg.toggle_screen(w, 89, &displays);
        assert!(!cfg.screens.selected(w, 0, &displays));
        assert!(cfg.screens.selected(w, 89, &displays));
        cfg.toggle_screen(w, 62, &displays);
        cfg.set_notice_on(Some(89), &displays);
        cfg.place_on(0, &displays, Preset::Left.anchors());
        cfg.place_on(62, &displays, Preset::MusicAndAi.anchors());
        cfg.place_on(89, &displays, Preset::Right.anchors());
        let mut restored: Settings =
            serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        assert_eq!(restored, cfg);
        displays.reverse();
        assert!(!restored.bind_displays(&displays));
        assert_eq!(restored.positions_on(0, &displays), Preset::Right.anchors());
        assert_eq!(
            restored.positions_on(27, &displays),
            Preset::MusicAndAi.anchors()
        );
        assert_eq!(restored.positions_on(89, &displays), Preset::Left.anchors());
        assert_eq!(restored.screens.notice_index(&displays), Some(0));
        for i in 0..displays.len() {
            assert_eq!(
                restored.screens.selected(w, i, &displays),
                i == 0 || i == 27
            );
        }
        restored.screens.primary_only();
        displays.reverse();
        assert!(restored.screens.selected(w, 0, &displays));
        assert!(!restored.screens.selected(w, 89, &displays));
        assert_eq!(restored.screens.notice_index(&displays), Some(0));
        assert_eq!(
            restored.positions_on(89, &displays),
            Preset::Right.anchors()
        );
    }

    #[test]
    fn missing_destinations_fall_back_without_overwriting_preferences() {
        let mut displays = [monitor(1), monitor(2), monitor(3)];
        let mut cfg = Settings::default();
        cfg.route_on(Widget::Speed, Route::Secondary, &displays);
        cfg.toggle_screen(Widget::Speed, 2, &displays);
        cfg.set_notice_on(Some(2), &displays);
        let original = cfg.clone();
        let widths = [30, 0, 0, 90, 0, 0, 0, 0, 0, 0, 0];
        let only_speed = [0, 0, 0, 90, 0, 0, 0, 0, 0, 0, 0];
        displays[1].taskbar = false;
        assert_eq!(cfg.screens.filter_on(0, &displays, widths)[3], 0);
        assert_eq!(cfg.screens.filter_on(1, &displays, widths), [0; N]);
        assert_eq!(cfg.screens.filter_on(2, &displays, widths), only_speed);
        displays[2].taskbar = false;
        assert_eq!(cfg.screens.filter_on(0, &displays, widths), widths);
        assert_eq!(cfg.screens.notice_index(&displays), Some(2));
        assert_eq!(cfg.screens.notice_index(&displays[..1]), Some(0));
        assert_eq!(cfg.screens.filter_on(0, &displays[..1], widths), widths);
        cfg.toggle_screen(Widget::Speed, 1, &displays[..2]);
        assert_eq!(cfg, original);
        cfg.set_notice_on(None, &displays);
        assert_eq!(cfg.screens.notice_index(&displays), None);
    }

    #[test]
    fn offline_secondary_and_unidentified_monitors_keep_legacy_behavior() {
        let mut cfg = Settings::default();
        let one = [monitor(100)];
        cfg.route_on(Widget::Player, Route::Secondary, &one);
        cfg.set_notice_on(Some(1), &one);
        assert_eq!(cfg.screens.route(Widget::Player), Route::Secondary);
        assert!(cfg.screens.selected(Widget::Player, 1, &one));
        assert_eq!(cfg.screens.notice_index(&one), Some(0));
        assert_eq!(cfg.screens.filter_on(0, &one, [32; N]), [32; N]);
        let pair = [monitor(0), monitor(0)];
        assert_eq!(cfg.screens.filter_on(0, &pair, [32; N])[0], 0);
        assert_eq!(cfg.screens.filter_on(1, &pair, [32; N])[0], 32);
        assert_eq!(cfg.screens.notice_index(&pair), Some(1));
        assert_eq!(cfg.screens.filter_on(0, &[], [32; N]), [0; N]);
        assert_eq!(cfg.screens.filter_on(17, &pair, [32; N]), [0; N]);
    }
    #[test]
    fn all_routes_keep_disabled_widgets_absent_and_never_lose_the_only_copy() {
        let widths = [164, 96, 79, 64, 32, 28, 36, 34, 0, 0, 0];
        // Keep exhaustive coverage of the original eight-widget matrix.
        for mut pattern in 0..3_usize.pow(8) {
            let mut cfg = Settings::default();
            for w in ALL[..8].iter().copied() {
                cfg.route(
                    w,
                    [Route::Primary, Route::Secondary, Route::Both][pattern % 3],
                );
                pattern /= 3;
            }
            for mask in 0..1 << 8 {
                let input =
                    std::array::from_fn(|i| if mask & (1 << i) != 0 { widths[i] } else { 0 });
                let a = cfg.screens.filter(Screen::Primary, true, input);
                let b = cfg.screens.filter(Screen::Secondary, true, input);
                for i in 0..N {
                    assert_eq!(a[i].max(b[i]), input[i]);
                    assert_eq!(
                        a[i] > 0 && b[i] > 0,
                        input[i] > 0 && cfg.screens.routes[i] == Route::Both
                    );
                }
                assert_eq!(cfg.screens.filter(Screen::Primary, false, input), input);
                assert_eq!(cfg.screens.filter(Screen::Secondary, false, input), [0; N]);
            }
        }
    }
    #[test]
    fn older_screen_routes_preserve_each_assignment_and_default_new_slots_to_primary() {
        let routes = [
            Route::Both,
            Route::Primary,
            Route::Secondary,
            Route::Both,
            Route::Secondary,
            Route::Both,
            Route::Secondary,
            Route::Both,
        ];
        for count in [3, 5, 6, 7, 8] {
            let screens: Screens = serde_json::from_value(serde_json::json!({
                "routes": &routes[..count],
                "notice": "cursor"
            }))
            .unwrap();
            assert_eq!(screens.routes[..count], routes[..count]);
            assert!(screens.routes[count..].iter().all(|&r| r == Route::Primary));
            assert_eq!(screens.notice, NoticeScreen::Cursor);
        }
    }
    #[test]
    fn pick_correct_side_for_negative_and_vertical_displays() {
        let base = Display {
            width: 1920,
            height: 1080,
            dpi: 96,
            taskbar: true,
            ..Default::default()
        };
        for (x, y, side) in [
            (-1920, 0, "Слева"),
            (1920, -200, "Справа"),
            (0, -1080, "Сверху"),
            (0, 1080, "Снизу"),
        ] {
            let other = Display { x, y, ..base };
            assert_eq!(other.side(base), side);
        }
        assert!(!Display::default().connected());
    }
    #[test]
    fn portable_projection_retains_intent_and_removes_every_machine_identity() {
        let mut cfg = Settings::default();
        let displays = [monitor(101), monitor(202), monitor(303)];
        cfg.route_on(Widget::Brightness, Route::Secondary, &displays);
        cfg.route_on(Widget::Timers, Route::Both, &displays);
        cfg.toggle_screen(Widget::System, 2, &displays);
        cfg.place_on(0, &displays, Preset::Left.anchors());
        cfg.place_on(1, &displays, Preset::Right.anchors());
        cfg.place_on(2, &displays, Preset::MusicAndAi.anchors());
        cfg.set_notice_on(Some(2), &displays);
        let source = cfg.screens.clone();
        let portable = source.portable();
        assert_eq!(portable.routes, source.routes);
        assert_eq!(portable.secondary, source.secondary);
        assert_eq!(portable.notice, source.notice);
        assert!(no_pins(&portable.pinned));
        assert_eq!(portable.primary_id, None);
        assert_eq!(portable.secondary_id, None);
        assert_eq!(portable.notice_id, None);
        assert!(portable.layouts.is_empty());
        assert_eq!(portable.portable(), portable);
        assert_eq!(cfg.screens, source);
        let saved = serde_json::to_value(&portable).unwrap();
        for key in [
            "pinned",
            "primary_id",
            "secondary_id",
            "notice_id",
            "layouts",
        ] {
            assert!(saved.get(key).is_none(), "{key}");
        }
        assert_eq!(serde_json::from_value::<Screens>(saved).unwrap(), portable);
    }

    #[test]
    fn every_widget_route_preserves_disabled_and_secondary_fallback_behavior() {
        for widget in ALL {
            for route in [Route::Primary, Route::Secondary, Route::Both] {
                let mut cfg = Settings::default();
                cfg.route(widget, route);
                for enabled in [false, true] {
                    let mut widths = [0; N];
                    widths[widget as usize] = if enabled { 40 } else { 0 };
                    for secondary in [false, true] {
                        let primary = cfg.screens.filter(Screen::Primary, secondary, widths);
                        let other = cfg.screens.filter(Screen::Secondary, secondary, widths);
                        for i in 0..N {
                            assert_eq!(primary[i].max(other[i]), widths[i]);
                            assert_eq!(
                                primary[i] > 0 && other[i] > 0,
                                widths[i] > 0 && secondary && route == Route::Both
                            );
                        }
                    }
                }
            }
        }
    }
}
