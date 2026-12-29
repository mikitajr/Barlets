//! Horizontal placement, independent of HWNDs. Free spans and drag coordinates are in
//! taskbar client pixels. A persisted offset is in DIPs from the nearest usable edge.
use crate::canvas::px;
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span(pub i32, pub i32);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum Widget {
    Player,
    Limits,
    Battery,
    Speed,
    Mixer,
    Microphone,
}
pub const N: usize = 6;
pub const ALL: [Widget; N] = [
    Widget::Player,
    Widget::Limits,
    Widget::Battery,
    Widget::Speed,
    Widget::Mixer,
    Widget::Microphone,
];
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    Left(u16),
    Right(u16),
    Before(Widget),
    After(Widget),
}
impl Anchor {
    fn target(self) -> Option<Widget> {
        match self {
            Self::Before(w) | Self::After(w) => Some(w),
            _ => None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchors(#[serde(deserialize_with = "read_anchors")] pub [Anchor; N]);
fn read_anchors<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[Anchor; N], D::Error> {
    let entries = Vec::<Anchor>::deserialize(d)?;
    let mut result = Anchors::default().0;
    match entries.len() {
        3 => {
            result[..3].copy_from_slice(&entries);
            if result[..3] == Preset::Edges.anchors().0[..3] {
                result = Preset::Edges.anchors().0
            }
            if result[..3] == Preset::Left.anchors().0[..3] {
                result = Preset::Left.anchors().0
            }
            if result[..3] == Preset::Right.anchors().0[..3] {
                result = Preset::Right.anchors().0
            }
        }
        5 => {
            result[..5].copy_from_slice(&entries);
            for preset in [Preset::Edges, Preset::Left, Preset::Right] {
                if entries[..] == preset.anchors().0[..5] {
                    result = preset.anchors().0;
                    break;
                }
            }
        }
        N => result.copy_from_slice(&entries),
        _ => return Err(serde::de::Error::custom("unexpected number of anchors")),
    }
    Ok(result)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    MusicAndAi,
    Edges,
    Left,
    Right,
}
impl Preset {
    pub fn anchors(self) -> Anchors {
        use Anchor::*;
        use Widget::*;
        Anchors(match self {
            Self::MusicAndAi => [
                Left(0),
                After(Player),
                Right(0),
                Before(Battery),
                Before(Speed),
                Before(Mixer),
            ],
            Self::Edges => [
                Left(0),
                Before(Battery),
                Right(0),
                After(Player),
                Before(Limits),
                Before(Mixer),
            ],
            Self::Left => [
                Left(0),
                After(Player),
                After(Limits),
                After(Battery),
                After(Speed),
                After(Mixer),
            ],
            Self::Right => [
                Before(Limits),
                Before(Battery),
                Right(0),
                Before(Player),
                Before(Speed),
                Before(Mixer),
            ],
        })
    }
}
impl Default for Anchors {
    fn default() -> Self {
        Preset::MusicAndAi.anchors()
    }
}
pub type Slots = [Option<i32>; N];
pub type Widths = [i32; N];
#[derive(Debug)]
pub struct Rail {
    zones: Vec<Span>,
    gap: i32,
    dpi: u32,
}
fn advance(values: &mut [usize]) -> bool {
    let Some(i) = values.windows(2).rposition(|pair| pair[0] < pair[1]) else {
        return false;
    };
    let j = values.iter().rposition(|&n| n > values[i]).unwrap();
    values.swap(i, j);
    values[i + 1..].reverse();
    true
}
fn reserve(zones: &mut Vec<Span>, left: i32, right: i32) {
    let mut i = 0;
    while i < zones.len() {
        let Span(a, b) = zones[i];
        if right <= a || left >= b {
            i += 1;
            continue;
        }
        if left <= a && right >= b {
            zones.remove(i);
            continue;
        }
        if left > a {
            zones[i].1 = left;
            if right < b {
                zones.insert(i + 1, Span(right, b));
                i += 1;
            }
        } else {
            zones[i].0 = right;
        }
        i += 1;
    }
}
fn project(zones: &[Span], x: i32, width: i32, snap: i32) -> Option<Landing> {
    zones
        .iter()
        .filter(|s| s.1 - s.0 >= width)
        .map(|&Span(a, b)| {
            let last = b - width;
            let mut at = x.clamp(a, last);
            let edge = if at - a <= last - at { a } else { last };
            let snapped = snap > 0 && (at - edge).abs() <= snap;
            if snapped {
                at = edge;
            }
            Landing { x: at, snapped }
        })
        .min_by_key(|r| (x - r.x).abs())
}
impl Rail {
    pub fn new(width: i32, dpi: u32, spacing: i32, blocked: Vec<Span>) -> Self {
        let dpi = dpi.clamp(48, 768);
        let margin = px(4, dpi);
        let mut zones = if width > margin * 2 {
            vec![Span(margin, width - margin)]
        } else {
            vec![]
        };
        for Span(left, right) in blocked {
            if left < right {
                reserve(
                    &mut zones,
                    left.saturating_sub(margin),
                    right.saturating_add(margin),
                );
            }
        }
        Self {
            zones,
            gap: px(spacing.clamp(2, 16), dpi),
            dpi,
        }
    }
    fn edges(&self) -> (i32, i32) {
        (
            self.zones.first().map_or(0, |s| s.0),
            self.zones.last().map_or(0, |s| s.1),
        )
    }
    fn preferred(&self, i: usize, anchors: Anchors, width: Widths, slots: Slots, seen: u8) -> i32 {
        let (left, right) = self.edges();
        if seen & (1 << i) != 0 {
            return left;
        }
        let anchor = anchors.0[i];
        let Some(peer) = anchor.target() else {
            return match anchor {
                Anchor::Left(v) => left + px(v.into(), self.dpi),
                Anchor::Right(v) => right - width[i] - px(v.into(), self.dpi),
                _ => unreachable!(),
            };
        };
        let j = peer as usize;
        let before = matches!(anchor, Anchor::Before(_));
        if width[j] <= 0 {
            // Continue an edge-aligned chain when a middle widget is disabled.
            if let Some(other) = anchors.0[j].target()
                && other != ALL[i]
                && width[other as usize] > 0
            {
                let mut shorter = anchors;
                shorter.0[i] = if before {
                    Anchor::Before(other)
                } else {
                    Anchor::After(other)
                };
                return self.preferred(i, shorter, width, slots, seen);
            }
            return if before { right - width[i] } else { left };
        }
        let x =
            slots[j].unwrap_or_else(|| self.preferred(j, anchors, width, slots, seen | (1 << i)));
        if before {
            x - width[i] - self.gap
        } else {
            x + width[j] + self.gap
        }
    }
    pub fn arrange(&self, width: Widths, anchors: Anchors) -> Slots {
        // Consider insertion orders only for visible widgets. A normal layout is a
        // perfect fit on the first pass. In a crowded rail try at most 6! permutations.
        let mut chosen = [None; N];
        let mut best = (u8::MAX, i64::MAX);
        let mut order = [0usize; N];
        let mut len = 0;
        for (i, &w) in width.iter().enumerate() {
            if w > 0 {
                order[len] = i;
                len += 1;
            }
        }
        let mut zones = Vec::with_capacity(self.zones.len() + N);
        loop {
            zones.clear();
            zones.extend_from_slice(&self.zones);
            let mut candidate = [None; N];
            let mut penalty = 0u8;
            for &i in &order[..len] {
                let w = width[i];
                if w <= 0 {
                    continue;
                }
                let goal = self.preferred(i, anchors, width, candidate, 0);
                if let Some(hit) = project(&zones, goal, w, 0) {
                    candidate[i] = Some(hit.x);
                    reserve(&mut zones, hit.x - self.gap, hit.x + w + self.gap);
                } else {
                    penalty += [14, 13, 12, 10, 11, 12][i];
                }
            }
            let distance = candidate
                .iter()
                .enumerate()
                .filter_map(|(i, &x)| {
                    x.map(|p| {
                        i64::from((p - self.preferred(i, anchors, width, candidate, 0)).abs())
                    })
                })
                .sum::<i64>();
            if (penalty, distance) < best {
                chosen = candidate;
                best = (penalty, distance);
            }
            if best == (0, 0) || !advance(&mut order[..len]) {
                break;
            }
        }
        chosen
    }
    pub fn lane(&self, widget: Widget, widths: Widths, slots: Slots) -> Option<Lane> {
        let index = widget as usize;
        slots[index]?;
        if widths[index] <= 0 {
            return None;
        }
        let mut zones = self.zones.clone();
        for (i, &other) in slots.iter().enumerate() {
            if i != index
                && let Some(x) = other
            {
                reserve(&mut zones, x - self.gap, x + widths[i] + self.gap);
            }
        }
        zones.retain(|r| r.1 - r.0 >= widths[index]);
        if zones.is_empty() {
            return None;
        }
        Some(Lane {
            zones,
            widths,
            slots,
            index,
            gap: self.gap,
            dpi: self.dpi,
            edges: self.edges(),
        })
    }
}
pub struct Lane {
    zones: Vec<Span>,
    widths: Widths,
    slots: Slots,
    index: usize,
    gap: i32,
    dpi: u32,
    edges: (i32, i32),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Landing {
    pub x: i32,
    pub snapped: bool,
}
impl Lane {
    pub fn project(&self, x: i32, magnet: bool) -> Landing {
        // Lane construction retains only zones that fit this widget.
        project(
            &self.zones,
            x,
            self.widths[self.index],
            if magnet { px(10, self.dpi) } else { 0 },
        )
        .unwrap()
    }
    fn fixed(&self, index: usize, x: i32) -> Anchor {
        let l = x - self.edges.0;
        let r = self.edges.1 - x - self.widths[index];
        let to_dip = |v: i32| (v.max(0) as f64 * 96. / self.dpi as f64).round() as u16;
        if l <= r {
            Anchor::Left(to_dip(l))
        } else {
            Anchor::Right(to_dip(r))
        }
    }
    pub fn finish(&self, mut anchors: Anchors, drop: Landing) -> Anchors {
        let index = self.index;
        let mut chosen = self.fixed(index, drop.x);
        for (i, &slot) in self.slots.iter().enumerate() {
            if i == index {
                continue;
            }
            // Moving one widget leaves the others in place and breaks any reverse link.
            if anchors.0[i].target() == Some(ALL[index]) {
                anchors.0[i] = slot.map(|x| self.fixed(i, x)).unwrap_or(if i == 2 {
                    Anchor::Right(0)
                } else {
                    Anchor::Left(0)
                });
            }
            if drop.snapped
                && let Some(x) = slot
            {
                if drop.x == x + self.widths[i] + self.gap {
                    chosen = Anchor::After(ALL[i]);
                }
                if drop.x + self.widths[index] + self.gap == x {
                    chosen = Anchor::Before(ALL[i]);
                }
            }
        }
        anchors.0[index] = chosen;
        anchors
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use Anchor::*;
    use Widget::*;
    fn desktop() -> Rail {
        Rail::new(1920, 96, 4, vec![Span(680, 1190), Span(1584, 1920)])
    }
    #[test]
    fn six_independent_slots_restore_three_and_five_slot_legacy_json() {
        let saved =
            r#"[{"left":49},{"before":"battery"},{"right":14},{"left":201},{"before":"limits"}]"#;
        let parsed: Anchors = serde_json::from_str(saved).unwrap();
        assert_eq!(
            &parsed.0[..5],
            &[
                Left(49),
                Before(Battery),
                Right(14),
                Left(201),
                Before(Limits)
            ]
        );
        assert_eq!(parsed.0.len(), 6);
        let old = r#"[{"left":49},{"before":"battery"},{"right":14}]"#;
        let anchors: Anchors = serde_json::from_str(old).unwrap();
        assert_eq!(&anchors.0[..3], &[Left(49), Before(Battery), Right(14)]);
        assert_eq!(anchors.0.len(), 6);
        assert!(serde_json::from_str::<Anchors>("[]").is_err());
    }
    #[test]
    fn enabling_any_group_never_overlaps_the_shell_or_other_modules() {
        let rail = desktop();
        let base = [308, 140, 126, 60, 78, 34];
        for preset in [
            Preset::Edges,
            Preset::Left,
            Preset::Right,
            Preset::MusicAndAi,
        ] {
            for mask in 0..(1 << N) {
                let widths =
                    std::array::from_fn(|i| if mask & (1 << i) != 0 { base[i] } else { 0 });
                let slots = rail.arrange(widths, preset.anchors());
                for (i, slot) in slots.iter().enumerate() {
                    assert_eq!(slot.is_some(), widths[i] > 0, "{preset:?} {mask}");
                    if let Some(x) = slot {
                        assert!(rail.zones.iter().any(|a| a.0 <= *x && a.1 >= x + widths[i]));
                        for (j, other) in slots[..i].iter().enumerate() {
                            if let Some(y) = other {
                                assert!(
                                    x + widths[i] + rail.gap <= *y
                                        || y + widths[j] + rail.gap <= *x
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn left_cluster_follows_the_changing_player_and_keeps_battery_by_tray() {
        let rail = desktop();
        let layout = Anchors::default();
        for player in [0, 70, 199, 279, 307] {
            let slots = rail.arrange([player, 140, 70, 0, 0, 0], layout);
            assert_eq!(
                slots,
                [
                    (player > 0).then_some(4),
                    Some(if player == 0 { 4 } else { 8 + player }),
                    Some(1510),
                    None,
                    None,
                    None
                ]
            );
        }
        let edge = rail.arrange([279, 140, 70, 0, 0, 0], Preset::Edges.anchors());
        assert_eq!(edge, [Some(4), Some(1366), Some(1510), None, None, None]);
    }
    #[test]
    fn drag_ai_left_snaps_to_player_persists_and_follows_resizes() {
        let rail = desktop();
        let sizes = [279, 140, 70, 0, 0, 0];
        let saved = Preset::Edges.anchors();
        let positions = rail.arrange(sizes, saved);
        let lane = rail.lane(Limits, sizes, positions).unwrap();
        let drop = lane.project(293, true);
        assert!(drop.snapped);
        assert_eq!(drop.x, 287);
        assert_eq!(lane.project(293, false).x, 293);
        let moved = lane.finish(saved, drop);
        assert_eq!(moved.0[1], After(Player));
        let copy: Anchors = serde_json::from_slice(&serde_json::to_vec(&moved).unwrap()).unwrap();
        assert_eq!(
            rail.arrange([198, 110, 70, 0, 0, 0], copy),
            [Some(4), Some(206), Some(1510), None, None, None]
        );
    }
    #[test]
    fn drag_is_bounded_even_across_explorer_and_an_existing_battery_utility() {
        let rail = Rail::new(
            1920,
            96,
            4,
            vec![
                Span(1584, 1920),
                Span(640, 1100),
                Span(4, 328),
                Span(1535, 1582),
            ],
        );
        let sz = [160, 120, 56, 48, 50, 34];
        let start = rail.arrange(sz, Anchors::default());
        for item in ALL {
            let lane = rail.lane(item, sz, start).unwrap();
            for x in (-60..2070).step_by(5) {
                let dx = lane.project(x, true);
                let candidate = Span(dx.x, dx.x + sz[item as usize]);
                assert!(
                    rail.zones
                        .iter()
                        .any(|&Span(a, b)| a <= candidate.0 && b >= candidate.1)
                );
                for (j, &opt) in start.iter().enumerate() {
                    if j != item as usize
                        && let Some(left) = opt
                    {
                        assert!(candidate.1 + 4 <= left || candidate.0 >= left + sz[j] + 4);
                    }
                }
                let updated = lane.finish(Anchors::default(), dx);
                assert_eq!(rail.arrange(sz, updated)[item as usize], Some(dx.x));
            }
        }
    }
    #[test]
    fn positions_round_trip_between_displays_and_ignore_cycles() {
        let rail = desktop();
        let widths = [279, 140, 70, 0, 0, 0];
        let layout = Anchors::default();
        let lane = rail
            .lane(Limits, widths, rail.arrange(widths, layout))
            .unwrap();
        let saved = lane.finish(layout, lane.project(404, true));
        let scaled = Rail::new(2880, 144, 4, vec![Span(1020, 1785), Span(2376, 2880)]);
        assert_eq!(
            scaled.arrange([419, 210, 105, 0, 0, 0], saved)[1],
            Some(606)
        );
        let cycle = Anchors([
            Before(Limits),
            After(Player),
            After(Battery),
            Left(0),
            Right(0),
            Left(10),
        ]);
        let result = rail.arrange(widths, cycle);
        assert!(result[..3].iter().all(Option::is_some));
        assert_eq!(
            Rail::new(300, 96, 4, vec![Span(0, 300)]).arrange(widths, cycle),
            [None; N]
        );
    }
    #[test]
    fn no_space_never_covers_native_buttons_and_small_widgets_survive() {
        let rail = Rail::new(800, 96, 4, vec![Span(0, 400), Span(650, 800)]);
        let result = rail.arrange([255, 140, 70, 0, 0, 0], Anchors::default());
        assert!(result[0].is_none() && result[1].is_some() && result[2].is_some());
        assert_eq!(rail.arrange([0; N], Anchors::default()), [None; N]);
    }
}
