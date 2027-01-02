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
    Downloads,
    Speaker,
    Brightness,
    Timers,
    System,
}
pub const N: usize = 11;
pub const GAP: u8 = 4;
pub const ALL: [Widget; N] = [
    Widget::Player,
    Widget::Limits,
    Widget::Battery,
    Widget::Speed,
    Widget::Mixer,
    Widget::Microphone,
    Widget::Downloads,
    Widget::Speaker,
    Widget::Brightness,
    Widget::Timers,
    Widget::System,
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
impl Anchors {
    fn acyclic(&self) -> bool {
        self.0.iter().all(|&start| {
            let mut anchor = start;
            for _ in 0..N {
                let Some(peer) = anchor.target() else {
                    return true;
                };
                anchor = self.0[peer as usize];
            }
            false
        })
    }
}
fn read_anchors<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[Anchor; N], D::Error> {
    let entries = Vec::<Anchor>::deserialize(d)?;
    let count = entries.len();
    if !matches!(count, 3 | 5 | 6 | 7 | 8 | N) {
        return Err(serde::de::Error::custom("unexpected number of anchors"));
    }
    // Keep an unmodified preset intact. Custom layouts retain every saved
    // slot and the same defaults as before for missing controls.
    for preset in [
        Preset::Edges,
        Preset::MusicAndAi,
        Preset::Left,
        Preset::Right,
    ] {
        let anchors = preset.anchors().0;
        if entries[..] == anchors[..count] {
            return Ok(anchors);
        }
    }
    let mut result = Preset::MusicAndAi.anchors().0;
    result[Widget::Downloads as usize] = Anchor::After(Widget::Speed);
    result[Widget::Speaker as usize] = Anchor::Before(Widget::Microphone);
    result[..count].copy_from_slice(&entries);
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
                After(Limits),
                Before(Microphone),
                Before(Speaker),
                After(Downloads),
                After(Timers),
            ],
            Self::Edges => [
                Left(0),
                Before(Battery),
                Right(0),
                After(Player),
                Before(Limits),
                Before(Mixer),
                After(Speed),
                Before(Microphone),
                Before(Speaker),
                After(Downloads),
                After(Timers),
            ],
            Self::Left => [
                Left(0),
                After(Player),
                After(Limits),
                After(Battery),
                After(Speed),
                After(Mixer),
                After(Microphone),
                After(Downloads),
                Before(Speaker),
                After(Downloads),
                After(Timers),
            ],
            Self::Right => [
                Before(Limits),
                Before(Battery),
                Right(0),
                Before(Player),
                Before(Speed),
                Before(Mixer),
                Before(Microphone),
                Before(Downloads),
                Before(Speaker),
                After(Downloads),
                After(Timers),
            ],
        })
    }
}
impl Default for Anchors {
    fn default() -> Self {
        Preset::Edges.anchors()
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
    // Preserve the established search and tie break through eight widgets.
    // Larger groups use a three-item prefix: at most 11*10*9 = 990 orders.
    // The sorted suffix keeps every widget eligible for the first position.
    if values.len() > 6 {
        let prefix = if values.len() > 8 { 3 } else { 4 };
        values[prefix..].reverse();
    }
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
    fn preferred(&self, i: usize, anchors: Anchors, width: Widths, slots: Slots, seen: u16) -> i32 {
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
        let mut j = peer as usize;
        let before = matches!(anchor, Anchor::Before(_));
        let mut seen = seen | (1 << i);
        // Several adjacent controls can be off, or routed to another display.
        // Follow their links to avoid displacing the visible end of the chain.
        while width[j] <= 0 {
            let Some(other) = anchors.0[j].target() else {
                return if before { right - width[i] } else { left };
            };
            seen |= 1 << j;
            j = other as usize;
            if seen & (1 << j) != 0 {
                return if before { right - width[i] } else { left };
            }
        }
        let x = slots[j].unwrap_or_else(|| self.preferred(j, anchors, width, slots, seen));
        if before {
            x - width[i] - self.gap
        } else {
            x + width[j] + self.gap
        }
    }
    pub fn arrange(&self, width: Widths, anchors: Anchors) -> Slots {
        self.fit(width, anchors, &self.zones, [None; N])
    }

    /// Reserve intentional positions first. Temporary copies use the remaining
    /// spans, but a drag still references the original edges and actual neighbours.
    pub(crate) fn accommodate(
        &self,
        requested: Widths,
        mut temporary: Widths,
        anchors: Anchors,
    ) -> Slots {
        let fixed = self.arrange(requested, anchors);
        let mut available = self.zones.clone();
        for (i, &slot) in fixed.iter().enumerate() {
            if let Some(x) = slot {
                reserve(&mut available, x - self.gap, x + requested[i] + self.gap);
                temporary[i] = requested[i];
            }
        }
        self.fit(temporary, anchors, &available, fixed)
    }

    fn fit(&self, width: Widths, anchors: Anchors, available: &[Span], fixed: Slots) -> Slots {
        // A widget wider than every gap cannot affect the choice of order.
        // A normal layout fits on the first pass. The shared-edge probe and
        // the bounded permutation search reuse the same scratch space.
        let widest = available.iter().map(|s| s.1 - s.0).max().unwrap_or(0);
        let mut chosen = fixed;
        let mut best = (u8::MAX, i64::MAX);
        let mut order = [0usize; N];
        let mut len = 0;
        for (i, &w) in width.iter().enumerate() {
            if w > 0 && w <= widest && fixed[i].is_none() {
                order[len] = i;
                len += 1;
            }
        }
        if len == 0 {
            return chosen;
        }
        let mut zones = Vec::with_capacity(available.len() + len);
        let mut probe = None;
        loop {
            zones.clear();
            zones.extend_from_slice(available);
            let mut candidate = fixed;
            let mut penalty = 0u8;
            for &i in &order[..len] {
                let w = width[i];
                let goal = self.preferred(i, anchors, width, candidate, 0);
                if let Some(hit) = project(&zones, goal, w, 0) {
                    candidate[i] = Some(hit.x);
                    reserve(&mut zones, hit.x - self.gap, hit.x + w + self.gap);
                } else {
                    penalty += [14, 13, 12, 10, 11, 12, 9, 11, 10, 12, 10][i];
                }
            }
            let distance = order[..len]
                .iter()
                .filter_map(|&i| {
                    candidate[i].map(|p| {
                        i64::from((p - self.preferred(i, anchors, width, candidate, 0)).abs())
                    })
                })
                .sum::<i64>();
            if (penalty, distance) == (0, 0) {
                return candidate;
            }
            if let Some(n) = probe.take() {
                // Two Left(0) widgets must move by at least the narrower width
                // plus one gap in total. Equality fixes both positions. With
                // acyclic links every other zero-distance position is unique.
                if penalty == 0
                    && distance == i64::from(width[order[0]] + self.gap)
                    && anchors.acyclic()
                {
                    return candidate;
                }
                // Discard the probe entirely to preserve the original tie break.
                order[..=n].rotate_left(1);
            } else if (penalty, distance) < best {
                let first = best.0 == u8::MAX;
                chosen = candidate;
                best = (penalty, distance);
                // Saved layouts can request the left edge for multiple items.
                // Moving the narrower one first keeps the remaining indices
                // sorted, so even the seven-widget search includes this order.
                if first
                    && penalty == 0
                    && anchors.0[order[0]] == Anchor::Left(0)
                    && let Some(n) = order[..len].iter().position(|&i| {
                        anchors.0[i] == Anchor::Left(0) && width[i] < width[order[0]]
                    })
                {
                    order[..=n].rotate_right(1);
                    probe = Some(n);
                    continue;
                }
            }
            if !advance(&mut order[..len]) {
                break;
            }
        }
        chosen
    }
    /// A translated strip must stay inside one free taskbar span at every frame.
    pub fn allows_slide(&self, from: i32, to: i32, width: i32) -> bool {
        width > 0
            && self
                .zones
                .iter()
                .any(|zone| zone.0 <= from.min(to) && from.max(to).saturating_add(width) <= zone.1)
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
mod display_matrix;
#[cfg(test)]
mod tests {
    use super::*;
    use Anchor::*;
    use Widget::*;
    fn desktop() -> Rail {
        Rail::new(1920, 96, 4, vec![Span(680, 1190), Span(1584, 1920)])
    }
    #[test]
    fn older_profiles_keep_every_position_and_gain_a_downloads_slot() {
        for preset in [
            Preset::Edges,
            Preset::MusicAndAi,
            Preset::Left,
            Preset::Right,
        ] {
            let anchors = preset.anchors();
            for count in [3, 5, 6, 7, 8] {
                let old = serde_json::to_string(&anchors.0[..count]).unwrap();
                assert_eq!(serde_json::from_str::<Anchors>(&old).unwrap(), anchors);
            }
        }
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
        assert_eq!(parsed.0.len(), N);
        let old = r#"[{"left":49},{"before":"battery"},{"right":14}]"#;
        let anchors: Anchors = serde_json::from_str(old).unwrap();
        assert_eq!(&anchors.0[..3], &[Left(49), Before(Battery), Right(14)]);
        assert_eq!(anchors.0.len(), N);
        let custom = [
            Left(49),
            Before(Battery),
            Right(14),
            Left(201),
            Before(Limits),
            Right(66),
        ];
        let restored: Anchors = serde_json::from_value(serde_json::json!(custom)).unwrap();
        assert_eq!(&restored.0[..6], &custom);
        assert_eq!(restored.0[6], After(Speed));
        assert_eq!(restored.0[7], Before(Microphone));
        let custom7 = [
            Left(49),
            Before(Battery),
            Right(14),
            Left(201),
            Before(Limits),
            Right(66),
            Left(120),
        ];
        let restored7: Anchors = serde_json::from_value(serde_json::json!(custom7)).unwrap();
        assert_eq!(&restored7.0[..7], &custom7);
        assert_eq!(restored7.0[7], Before(Microphone));
        assert!(serde_json::from_str::<Anchors>("[]").is_err());
    }
    #[test]
    fn enabling_any_group_never_overlaps_the_shell_or_other_modules() {
        let rail = desktop();
        let base = [308, 140, 126, 60, 78, 34, 36, 34, 0, 0, 0];
        for preset in [
            Preset::Edges,
            Preset::Left,
            Preset::Right,
            Preset::MusicAndAi,
        ] {
            for mask in 0..(1 << 8) {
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
    fn downloads_follow_speed_or_player_without_moving_the_old_widgets() {
        let rail = desktop();
        for speed in [0, 60] {
            let mut widths = [280, 100, 70, speed, 0, 0, 0, 0, 0, 0, 0];
            let old = rail.arrange(widths, Anchors::default());
            widths[6] = 36;
            let slots = rail.arrange(widths, Anchors::default());
            assert_eq!(slots[..6], old[..6]);
            assert_eq!(slots[6], Some(if speed == 0 { 288 } else { 352 }));
        }
    }
    #[test]
    fn downloads_follow_the_visible_end_of_a_chain_even_when_controls_are_off() {
        let rail = desktop();
        let widths = [180, 90, 50, 0, 0, 0, 36, 0, 0, 0, 0];
        for preset in [Preset::Left, Preset::Right] {
            let anchors = preset.anchors();
            let i = Downloads as usize;
            let slots = rail.arrange(widths, anchors);
            let old = rail.arrange([180, 90, 50, 0, 0, 0, 0, 0, 0, 0, 0], anchors);
            assert_eq!(slots[..i], old[..i]);
            assert_eq!(slots[i], Some(rail.preferred(i, anchors, widths, slots, 0)));
        }
        let mut cycle = Preset::Left.anchors();
        cycle.0[Mixer as usize] = After(Microphone);
        assert!(rail.arrange(widths, cycle)[Downloads as usize].is_some());
    }
    #[test]
    fn left_cluster_follows_the_changing_player_and_keeps_battery_by_tray() {
        let rail = desktop();
        let layout = Preset::MusicAndAi.anchors();
        for player in [0, 70, 199, 279, 307] {
            let slots = rail.arrange([player, 140, 70, 0, 0, 0, 0, 0, 0, 0, 0], layout);
            assert_eq!(
                slots,
                [
                    (player > 0).then_some(4),
                    Some(if player == 0 { 4 } else { 8 + player }),
                    Some(1510),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None
                ]
            );
        }
        let edge = rail.arrange(
            [279, 140, 70, 0, 0, 0, 0, 0, 0, 0, 0],
            Preset::Edges.anchors(),
        );
        assert_eq!(
            edge,
            [
                Some(4),
                Some(1366),
                Some(1510),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
        );
    }
    #[test]
    fn drag_ai_left_snaps_to_player_persists_and_follows_resizes() {
        let rail = desktop();
        let sizes = [279, 140, 70, 0, 0, 0, 0, 0, 0, 0, 0];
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
            rail.arrange([198, 110, 70, 0, 0, 0, 0, 0, 0, 0, 0], copy),
            [
                Some(4),
                Some(206),
                Some(1510),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None
            ]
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
        let sz = [160, 120, 56, 48, 50, 34, 36, 34, 0, 0, 0];
        let start = rail.arrange(sz, Anchors::default());
        for item in ALL[..8].iter().copied() {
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
        let widths = [279, 140, 70, 0, 0, 0, 0, 0, 0, 0, 0];
        let layout = Anchors::default();
        let lane = rail
            .lane(Limits, widths, rail.arrange(widths, layout))
            .unwrap();
        let saved = lane.finish(layout, lane.project(404, true));
        let scaled = Rail::new(2880, 144, 4, vec![Span(1020, 1785), Span(2376, 2880)]);
        assert_eq!(
            scaled.arrange([419, 210, 105, 0, 0, 0, 0, 0, 0, 0, 0], saved)[1],
            Some(606)
        );
        let cycle = Anchors([
            Before(Limits),
            After(Player),
            After(Battery),
            Left(0),
            Right(0),
            Left(10),
            After(Speed),
            Before(Microphone),
            Before(Speaker),
            After(Downloads),
            After(Timers),
        ]);
        let result = rail.arrange(widths, cycle);
        assert!(result[..3].iter().all(Option::is_some));
        assert_eq!(
            Rail::new(300, 96, 4, vec![Span(0, 300)]).arrange(widths, cycle),
            [None; N]
        );
    }
    #[test]
    fn crowded_rails_consider_every_widget_first_with_a_bounded_search() {
        let mut order = std::array::from_fn::<_, N, _>(|i| i);
        let mut first = [false; N];
        let mut tries = 0;
        loop {
            first[order[0]] = true;
            tries += 1;
            assert!(tries <= 990);
            if !advance(&mut order) {
                break;
            }
        }
        assert_eq!(first, [true; N]);
        assert_eq!(tries, 990);
    }
    #[test]
    fn no_space_never_covers_native_buttons_and_small_widgets_survive() {
        let rail = Rail::new(800, 96, 4, vec![Span(0, 400), Span(650, 800)]);
        let result = rail.arrange([255, 140, 70, 0, 0, 0, 0, 0, 0, 0, 0], Anchors::default());
        assert!(result[0].is_none() && result[1].is_some() && result[2].is_some());
        assert_eq!(rail.arrange([0; N], Anchors::default()), [None; N]);
        assert_eq!(rail.arrange([250; N], Anchors::default()), [None; N]);
        let six = Rail::new(244, 96, 4, vec![]);
        let crowded = six.arrange([36, 36, 36, 36, 36, 36, 36, 0, 0, 0, 0], Anchors::default());
        assert!(crowded[..6].iter().all(Option::is_some));
        assert_eq!(crowded[6], None);
        let crowded_all = six.arrange(
            [36, 36, 36, 36, 36, 36, 36, 36, 0, 0, 0],
            Anchors::default(),
        );
        assert_eq!(crowded_all.iter().filter(|s| s.is_some()).count(), 6);
        assert_eq!(crowded_all[3], None);
        assert_eq!(crowded_all[6], None);
    }
    #[test]
    fn slot_indices_and_new_defaults_are_append_only() {
        assert_eq!(N, 11);
        for (i, widget) in ALL.into_iter().enumerate() {
            assert_eq!(widget as usize, i);
        }
        assert_eq!(
            &ALL[..8],
            &[
                Player, Limits, Battery, Speed, Mixer, Microphone, Downloads, Speaker
            ]
        );
        for preset in [
            Preset::Edges,
            Preset::MusicAndAi,
            Preset::Left,
            Preset::Right,
        ] {
            assert_eq!(
                &preset.anchors().0[8..],
                &[Before(Speaker), After(Downloads), After(Timers)]
            );
            let old = serde_json::to_value(&preset.anchors().0[..8]).unwrap();
            assert_eq!(
                serde_json::from_value::<Anchors>(old).unwrap(),
                preset.anchors()
            );
        }
    }

    #[test]
    fn permutation_work_is_bounded_and_preserves_every_legacy_order() {
        for (len, expected) in [
            (1, 1),
            (2, 2),
            (3, 6),
            (4, 24),
            (5, 120),
            (6, 720),
            (7, 840),
            (8, 1680),
            (9, 504),
            (10, 720),
            (11, 990),
        ] {
            let mut order: Vec<_> = (0..len).collect();
            let mut count = 1;
            while advance(&mut order) {
                count += 1;
            }
            assert_eq!(count, expected, "{len} widgets");
        }
    }
}
