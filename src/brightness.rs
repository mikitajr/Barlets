//! Optional, demand-driven hardware brightness. Commands carry a discovery
//! generation; neither a row number nor a recycled HMONITOR is a write target.
pub mod native;
pub mod schedule;

pub const MAX_DISPLAYS: usize = 32;
pub const WHEEL_STEP: i32 = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Target {
    pub epoch: u64,
    pub id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Refresh,
    ToggleLinked,
    /// Hit action only. Pointer capture maps its track to Set, never to a click.
    Slider(Target),
    Set(Target, u8),
    Step(Target, i8),
    Page(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}
impl Bounds {
    pub fn contains(self, x: i32, y: i32) -> bool {
        self.width > 0
            && self.height > 0
            && i64::from(x) >= i64::from(self.x)
            && i64::from(y) >= i64::from(self.y)
            && i64::from(x) < i64::from(self.x) + i64::from(self.width)
            && i64::from(y) < i64::from(self.y) + i64::from(self.height)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    Ddc,
    Internal,
    #[default]
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    Ready,
    /// The DDC write succeeded but the monitor did not return a reading.
    /// Keep the requested position separate from the last measured value.
    Unconfirmed(u8),
    #[default]
    Unsupported,
    /// The driver exposed multiple physical monitors without unique routing.
    Ambiguous,
    Unavailable,
    Failed,
    Stale,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Read,
    Write,
    Topology,
    Worker,
}

#[derive(Clone, Debug, Default)]
pub struct Display {
    pub target: Target,
    /// Same local interface hash as screens::Display.
    pub screen_id: u64,
    /// Exactly one interface path, never a transient GDI name or clone.
    pub stable: bool,
    pub name: String,
    pub bounds: Bounds,
    pub backend: Backend,
    /// Last confirmed hardware value. Pending intent is kept separately.
    pub value: Option<u8>,
    pub status: Status,
    pub pending: Option<(u64, u8)>,
}
impl Display {
    pub fn compatible(&self) -> bool {
        self.backend != Backend::None
            && matches!(self.status, Status::Ready | Status::Unconfirmed(_))
            && self.value.is_some()
    }
    pub fn shown(&self) -> Option<u8> {
        match (self.pending, self.status) {
            (Some((_, value)), _) | (None, Status::Unconfirmed(value)) => Some(value),
            _ => self.value,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    Discovered {
        epoch: u64,
        displays: Vec<Display>,
        ok: bool,
    },
    /// Display an intermediate scheduled step without accepting it as a
    /// confirmed final reading. Newer manual gestures always take priority.
    Moving {
        target: Target,
        serial: u64,
        value: u8,
    },
    Applied {
        target: Target,
        serial: u64,
        value: Option<u8>,
        failure: Option<Failure>,
    },
    /// A topology changed between discovery and the next hardware operation.
    Invalidated { epoch: u64 },
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub epoch: u64,
    pub displays: Vec<Display>,
    pub loading: bool,
    pub failed: bool,
    pub page: usize,
    /// All automatic steps for a discovery share a serial. Manual writes
    /// replace it only on the affected displays, without touching the rest.
    pub fade_serial: Option<u64>,
}
impl State {
    pub fn begin(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.fade_serial = None;
        self.loading = true;
        self.failed = false;
        for display in &mut self.displays {
            display.pending = None;
            display.status = Status::Stale;
        }
    }

    /// Disabling immediately invalidates all painted hit actions and samples.
    pub fn clear(&mut self, epoch: u64) {
        *self = Self {
            epoch,
            ..Self::default()
        };
    }

    pub fn receive(&mut self, event: Event) -> bool {
        match event {
            Event::Discovered {
                epoch,
                mut displays,
                ok,
            } if epoch == self.epoch => {
                displays.truncate(MAX_DISPLAYS);
                // A faulty or duplicate native identity is never controllable.
                let mut ids = std::collections::BTreeMap::<Target, usize>::new();
                for d in &displays {
                    *ids.entry(d.target).or_default() += 1;
                }
                displays
                    .retain(|d| d.target.epoch == epoch && d.target.id != 0 && ids[&d.target] == 1);
                for display in &mut displays {
                    // Retain a clearly unavailable last reading after a failed
                    // refresh, without restoring its old writable binding.
                    if display.value.is_none()
                        && matches!(display.status, Status::Unsupported | Status::Unavailable)
                        && let Some(previous) = self.displays.iter().find(|old| {
                            old.screen_id != 0
                                && old.screen_id == display.screen_id
                                && old.value.is_some()
                                && old.backend != Backend::None
                        })
                    {
                        display.value = previous.value;
                        display.status = Status::Unavailable;
                    }
                }
                self.displays = displays;
                self.loading = false;
                self.failed = !ok;
                true
            }
            Event::Moving {
                target,
                serial,
                value,
            } => {
                let Some(d) = self.get_mut(target) else {
                    return false;
                };
                if value > 100 || !matches!(d.pending,Some((id,old)) if id==serial && old!=value) {
                    return false;
                }
                d.pending = Some((serial, value));
                true
            }
            Event::Applied {
                target,
                serial,
                value,
                failure,
            } => {
                let Some(display) = self.get_mut(target) else {
                    return false;
                };
                // Only the active request may finish, even if a duplicate
                // reply arrives after the newest gesture has already settled.
                let Some((id, requested)) = display.pending else {
                    return false;
                };
                if serial != id {
                    return false;
                }
                display.pending = None;
                display.status = match (failure, value) {
                    (None, Some(level @ 0..=100)) => {
                        display.value = Some(level);
                        Status::Ready
                    }
                    (Some(Failure::Read), None) if display.backend == Backend::Ddc => {
                        Status::Unconfirmed(requested)
                    }
                    (Some(Failure::Topology), _) => Status::Stale,
                    (Some(Failure::Write | Failure::Worker), _) => Status::Failed,
                    _ => Status::Unavailable,
                };
                true
            }
            Event::Invalidated { epoch } if epoch == self.epoch => {
                self.loading = false;
                self.failed = true;
                for d in &mut self.displays {
                    d.pending = None;
                    d.status = Status::Stale;
                }
                true
            }
            _ => false,
        }
    }

    pub fn get(&self, target: Target) -> Option<&Display> {
        (target.epoch == self.epoch && !self.loading)
            .then(|| self.displays.iter().find(|d| d.target == target))
            .flatten()
    }
    fn get_mut(&mut self, target: Target) -> Option<&mut Display> {
        (target.epoch == self.epoch && !self.loading)
            .then(|| self.displays.iter_mut().find(|d| d.target == target))
            .flatten()
    }

    /// A wheel can target only one physical output on the originating desktop.
    /// Mirrored/ambiguous layouts do not fall back to another monitor.
    pub fn target_at(&self, screen_id: u64, x: i32, y: i32) -> Option<Target> {
        if self.loading || screen_id == 0 {
            return None;
        }
        let mut matches = self
            .displays
            .iter()
            .filter(|d| d.screen_id == screen_id && d.bounds.contains(x, y) && d.compatible());
        let first = matches.next()?.target;
        matches.next().is_none().then_some(first)
    }

    /// Linked controls use the source's absolute percentage and skip displays
    /// which did not confirm both a readable value and a supported backend.
    pub fn plan(&self, target: Target, percent: u8, linked: bool) -> Vec<(Target, u8)> {
        if !self.get(target).is_some_and(Display::compatible) {
            return Vec::new();
        }
        let percent = percent.min(100);
        self.displays
            .iter()
            .filter(|d| d.compatible() && (linked || d.target == target))
            .filter(|d| d.shown() != Some(percent) || self.fading(d))
            .map(|d| (d.target, percent))
            .collect()
    }

    pub fn busy(&self) -> bool {
        self.displays.iter().any(|d| d.pending.is_some())
    }

    fn fading(&self, d: &Display) -> bool {
        d.pending
            .is_some_and(|(serial, _)| Some(serial) == self.fade_serial)
    }

    pub fn start_fade(&mut self, serial: u64, steps: &[schedule::Transition]) {
        self.fade_serial = Some(serial);
        for step in steps {
            if let Some(d) = self.get_mut(step.target).filter(|d| d.compatible()) {
                d.pending = Some((serial, step.from));
            }
        }
    }

    pub fn pending(&mut self, serial: u64, edits: &[(Target, u8)]) {
        for &(target, value) in edits {
            if let Some(d) = self.get_mut(target).filter(|d| d.compatible()) {
                d.pending = Some((serial, value.min(100)));
            }
        }
    }

    pub fn compatible_count(&self) -> usize {
        if self.loading {
            0
        } else {
            self.displays.iter().filter(|d| d.compatible()).count()
        }
    }
}

pub fn stepped(value: u8, amount: i32) -> u8 {
    (i32::from(value.min(100)).saturating_add(amount)).clamp(0, 100) as u8
}

/// A bounded composition of relative input before the initial read completes.
/// Keeping just a net delta loses reversals at 0/100 (90 + 20 - 5 is 95).
#[derive(Clone, Copy, Debug)]
pub struct Adjustment {
    offset: i32,
    low: u8,
    high: u8,
}
impl Default for Adjustment {
    fn default() -> Self {
        Self {
            offset: 0,
            low: 0,
            high: 100,
        }
    }
}
impl Adjustment {
    pub fn new(amount: i32) -> Self {
        let mut adjustment = Self::default();
        adjustment.push(amount);
        adjustment
    }
    pub fn push(&mut self, amount: i32) {
        let amount = amount.clamp(-100, 100);
        self.offset += amount;
        self.low = stepped(self.low, amount);
        self.high = stepped(self.high, amount);
        if self.low == self.high {
            self.offset = 0;
        }
    }
    pub fn apply(self, value: u8) -> u8 {
        (i32::from(value.min(100)) + self.offset).clamp(i32::from(self.low), i32::from(self.high))
            as u8
    }
    pub fn then(self, next: Self) -> Self {
        let low = (i32::from(self.low) + next.offset)
            .clamp(i32::from(next.low), i32::from(next.high)) as u8;
        let high = (i32::from(self.high) + next.offset)
            .clamp(i32::from(next.low), i32::from(next.high)) as u8;
        Self {
            offset: if low == high {
                0
            } else {
                self.offset + next.offset
            },
            low,
            high,
        }
    }
}

/// Fractional detents are scoped to one screen and expire between gestures.
#[derive(Default)]
pub struct Wheel {
    remainder: i32,
    screen: u64,
    at: Option<std::time::Instant>,
}
impl Wheel {
    pub fn new_gesture(&self, screen: u64, now: std::time::Instant) -> bool {
        self.screen != screen
            || self.at.is_none_or(|at| {
                now.saturating_duration_since(at) >= std::time::Duration::from_millis(500)
            })
    }
    pub fn steps(&mut self, screen: u64, delta: i16, now: std::time::Instant) -> i32 {
        if screen == 0 {
            return 0;
        }
        if self.new_gesture(screen, now) {
            self.remainder = 0;
        }
        let total = self.remainder + i32::from(delta);
        self.screen = screen;
        self.at = Some(now);
        self.remainder = total % 120;
        total / 120
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> State {
        State {
            epoch: 8,
            displays: (1..=3)
                .map(|id| Display {
                    target: Target { epoch: 8, id },
                    screen_id: id,
                    bounds: Bounds {
                        x: (id as i32 - 1) * 100,
                        y: -100,
                        width: 100,
                        height: 100,
                    },
                    backend: if id == 3 { Backend::None } else { Backend::Ddc },
                    status: if id == 3 {
                        Status::Unsupported
                    } else {
                        Status::Ready
                    },
                    value: if id == 3 { None } else { Some(50) },
                    ..Display::default()
                })
                .collect(),
            ..State::default()
        }
    }
    #[test]
    fn reconnect_invalidates_painted_targets_even_if_row_is_reused() {
        let mut s = fixture();
        let old = s.displays[0].target;
        s.begin(9);
        assert!(s.plan(old, 80, false).is_empty());
        assert!(!s.receive(Event::Applied {
            target: old,
            serial: 1,
            value: Some(80),
            failure: None
        }));
        assert!(!s.receive(Event::Discovered {
            epoch: 8,
            displays: Vec::new(),
            ok: true
        }));
        assert!(s.loading);
    }
    #[test]
    fn wheel_on_a_negative_origin_display_targets_only_the_screen_under_the_pointer() {
        let mut s = fixture();
        s.displays[1].bounds.x = -100;
        let mut fourth = s.displays[1].clone();
        fourth.screen_id = 4;
        fourth.bounds.x = -200;
        fourth.target.id = 4;
        s.displays.push(fourth);
        let all: Vec<_> = s
            .displays
            .iter()
            .filter(|d| d.compatible())
            .map(|d| d.target)
            .collect();
        for (screen, x) in [(1, 50), (2, -50), (4, -150)] {
            let target = s.target_at(screen, x, -50).unwrap();
            assert_eq!(target.id, screen);
            let next = stepped(s.get(target).unwrap().shown().unwrap(), -WHEEL_STEP);
            assert_eq!(s.plan(target, next, false), vec![(target, 45)]);
            assert_eq!(
                s.plan(target, next, true),
                all.iter().map(|&id| (id, 45)).collect::<Vec<_>>()
            );
        }
        assert!(s.target_at(3, 250, -50).is_none());
        assert!(s.target_at(1, -50, -50).is_none());
        assert!(s.target_at(2, 50, -50).is_none());
    }
    #[test]
    fn linked_uses_absolute_percent_and_skips_unsupported() {
        let s = fixture();
        assert_eq!(
            s.plan(s.displays[0].target, 200, true),
            vec![(s.displays[0].target, 100), (s.displays[1].target, 100)]
        );
        assert!(s.plan(s.displays[2].target, 60, true).is_empty());
    }
    #[test]
    fn old_write_reply_does_not_undo_new_intent_or_expose_fake_readback() {
        let mut s = fixture();
        let target = s.displays[0].target;
        s.pending(2, &[(target, 70)]);
        assert!(!s.receive(Event::Applied {
            target,
            serial: 1,
            value: Some(60),
            failure: None
        }));
        assert_eq!(s.get(target).unwrap().value, Some(50));
        assert_eq!(s.get(target).unwrap().shown(), Some(70));
        assert!(s.receive(Event::Applied {
            target,
            serial: 2,
            value: None,
            failure: Some(Failure::Write)
        }));
        let d = s.get(target).unwrap();
        assert_eq!(d.value, Some(50));
        assert_eq!(d.shown(), Some(50));
        assert_eq!(d.status, Status::Failed);
        assert!(s.plan(target, 80, true).is_empty());
    }
    #[test]
    fn lost_ddc_confirmation_keeps_the_slider_without_faking_a_reading() {
        let mut state = fixture();
        let target = state.displays[0].target;
        state.pending(7, &[(target, 29)]);
        assert!(state.receive(Event::Applied {
            target,
            serial: 7,
            value: None,
            failure: Some(Failure::Read),
        }));
        let display = state.get(target).unwrap();
        assert!(
            display.compatible(),
            "a missed read disabled a working DDC slider"
        );
        assert!(display.pending.is_none());
        assert_eq!(display.value, Some(50));
        assert_eq!(display.shown(), Some(29));
        assert_ne!(display.status, Status::Ready);
        assert_eq!(state.target_at(1, 50, -20), Some(target));
        assert_eq!(state.plan(target, 34, false), vec![(target, 34)]);
        state.pending(8, &[(target, 34)]);
        assert!(state.receive(Event::Applied {
            target,
            serial: 8,
            value: Some(33),
            failure: None,
        }));
        let display = state.get(target).unwrap();
        assert_eq!(display.status, Status::Ready);
        assert_eq!(display.shown(), Some(33));
        assert_eq!(display.value, Some(33));
        assert!(!state.receive(Event::Applied {
            target,
            serial: 7,
            value: Some(29),
            failure: None,
        }));
        assert_eq!(state.get(target).unwrap().value, Some(33));
    }

    #[test]
    fn wheel_does_not_select_another_display_or_guess_a_clone() {
        let mut s = fixture();
        assert_eq!(s.target_at(1, 0, -1), Some(s.displays[0].target));
        assert_eq!(s.target_at(1, 100, -1), None);
        assert_eq!(s.target_at(3, 250, -1), None);
        let mut duplicate = s.displays[0].clone();
        duplicate.target.id = 99;
        s.displays.push(duplicate);
        assert_eq!(s.target_at(1, 0, -1), None);
    }
    #[test]
    fn wheel_accumulates_only_same_screen_same_gesture() {
        let mut wheel = Wheel::default();
        let now = std::time::Instant::now();
        assert_eq!(wheel.steps(1, 60, now), 0);
        assert_eq!(wheel.steps(2, 60, now), 0);
        assert_eq!(wheel.steps(2, 60, now), 1);
        assert_eq!(wheel.steps(2, -60, now), 0);
        assert_eq!(
            wheel.steps(2, -60, now + std::time::Duration::from_secs(1)),
            0
        );
        assert_eq!(stepped(98, 5), 100);
        assert_eq!(stepped(0, -5), 0);
    }
    #[test]
    fn duplicate_or_wrong_epoch_discovery_is_not_controllable() {
        let mut s = fixture();
        let mut displays = s.displays.clone();
        displays.push(displays[0].clone());
        displays[1].target.epoch = 7;
        s.receive(Event::Discovered {
            epoch: 8,
            displays,
            ok: true,
        });
        assert_eq!(s.displays.len(), 1);
    }
    #[test]
    fn failed_refresh_retains_only_a_disabled_last_confirmed_value() {
        let mut s = fixture();
        s.begin(9);
        let replacement = Display {
            target: Target { epoch: 9, id: 1 },
            screen_id: 1,
            ..Display::default()
        };
        s.receive(Event::Discovered {
            epoch: 9,
            displays: vec![replacement],
            ok: true,
        });
        let display = &s.displays[0];
        assert_eq!(display.value, Some(50));
        assert_eq!(display.status, Status::Unavailable);
        assert!(!display.compatible());
        assert!(s.plan(display.target, 80, false).is_empty());
    }
    #[test]
    fn coalesced_unknown_baseline_preserves_clamped_reversals() {
        for start in 0..=100 {
            for amounts in [
                [20, -5, 0],
                [-30, 5, 20],
                [100, -50, 5],
                [-100, 50, -5],
                [i32::MAX, i32::MIN, 5],
            ] {
                let mut expected = start;
                let mut adjustment = Adjustment::default();
                for amount in amounts {
                    expected = stepped(expected, amount);
                    adjustment = adjustment.then(Adjustment::new(amount));
                }
                assert_eq!(adjustment.apply(start), expected);
            }
        }
    }
}
