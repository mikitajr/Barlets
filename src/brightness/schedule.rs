//! Daily wall-clock events are separate from the two-second, monotonic
//! transition. This module has no hardware access, timers or background tasks.
use super::{Display, MAX_DISPLAYS, State, Status, Target};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod editor;
pub use editor::{Edit, Editor, PAGE_SIZE};
#[cfg(test)]
mod tests;

const DAY: i64 = 86_400;
pub const FADE_MS: u64 = 2000;
const FRAME_MS: u64 = 40;
const FRAMES: u64 = FADE_MS / FRAME_MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Point {
    /// Minutes after local midnight.
    pub minute: u16,
    pub level: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub enabled: bool,
    pub points: [Point; 3],
    /// Local display interface hashes. Never exported to another computer.
    pub screens: Vec<u64>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            points: [
                Point {
                    minute: 480,
                    level: 85,
                },
                Point {
                    minute: 1080,
                    level: 50,
                },
                Point {
                    minute: 1380,
                    level: 10,
                },
            ],
            screens: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phase {
    pub index: usize,
    /// Local seconds, including the calendar date. Not UTC timestamps.
    pub start: i64,
    pub end: i64,
}

impl Schedule {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn valid_times(&self) -> bool {
        let [day, evening, night] = self.points.map(|p| p.minute);
        if [day, evening, night].into_iter().any(|m| m >= 1440) {
            return false;
        }
        let offset = |m| (m + 1440u16 - day) % 1440;
        0 < offset(evening) && offset(evening) < offset(night)
    }
    pub fn valid(&self) -> bool {
        self.valid_times()
            && self.points.iter().all(|p| p.level <= 100)
            && (!self.enabled || !self.screens.is_empty())
            && self.screens.len() <= MAX_DISPLAYS
            && self
                .screens
                .iter()
                .enumerate()
                .all(|(i, id)| *id != 0 && !self.screens[..i].contains(id))
    }
    pub fn active(&self) -> bool {
        self.enabled && self.valid()
    }

    pub fn phase(&self, now: i64) -> Phase {
        let starts = self.points.map(|p| i64::from(p.minute) * 60);
        let ages = starts.map(|t| (now - t).rem_euclid(DAY));
        let index = if ages[0] <= ages[1] && ages[0] <= ages[2] {
            0
        } else if ages[1] <= ages[2] {
            1
        } else {
            2
        };
        let start = now - ages[index];
        let span = (starts[(index + 1) % 3] - starts[index])
            .rem_euclid(DAY)
            .max(1);
        Phase {
            index,
            start,
            end: start + span,
        }
    }
    pub fn level(&self, now: i64) -> u8 {
        self.points[self.phase(now).index].level
    }
}

pub fn identifiable(d: &Display, state: &State) -> bool {
    d.stable
        && d.screen_id != 0
        && d.target.epoch == state.epoch
        && state
            .displays
            .iter()
            .filter(|o| o.screen_id == d.screen_id)
            .count()
            == 1
}

/// At most one automatic adjustment per selected screen and calendar phase.
/// Reading the card, reconnecting or moving between taskbars does not undo
/// a manual change. On resume only the current phase can run.
#[derive(Default)]
pub struct Engine {
    handled: BTreeMap<u64, i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transition {
    pub target: Target,
    pub from: u8,
    pub to: u8,
}

impl Engine {
    /// Forget only unfinished automatic levels when monitor handles go away.
    /// The next discovery must measure the new baseline and check the phase.
    pub fn interrupt(&mut self, state: &State) {
        for d in &state.displays {
            if state.fading(d) && identifiable(d, state) {
                self.handled.remove(&d.screen_id);
            }
        }
    }

    pub fn manual(&mut self, s: &Schedule, st: &State, edits: &[(Target, u8)], now: i64) {
        if !s.active() {
            return;
        }
        let start = s.phase(now).start;
        for &(target, _) in edits {
            if let Some(d) = st.get(target)
                && s.screens.contains(&d.screen_id)
                && identifiable(d, st)
            {
                self.handled.insert(d.screen_id, start);
            }
        }
    }

    pub fn plan(&mut self, s: &Schedule, st: &State, now: i64) -> Vec<Transition> {
        let mut edits = Vec::new();
        if !s.active() || st.loading || st.failed {
            return edits;
        }
        let phase = s.phase(now);
        for d in &st.displays {
            if !s.screens.contains(&d.screen_id)
                || !d.compatible()
                || d.status != Status::Ready
                || d.pending.is_some()
                || !identifiable(d, st)
                || self.handled.get(&d.screen_id) == Some(&phase.start)
            {
                continue;
            }
            let Some(from) = d.value else {
                continue;
            };
            self.handled.insert(d.screen_id, phase.start);
            let to = s.points[phase.index].level;
            if from != to {
                edits.push(Transition {
                    target: d.target,
                    from,
                    to,
                });
            }
        }
        edits
    }
}

impl Transition {
    // Smooth acceleration and braking with a nearly linear middle.
    // Quantize toward the starting value to land exactly at the deadline.
    pub fn value(self, elapsed_ms: u64) -> u8 {
        if elapsed_ms >= FADE_MS {
            return self.to;
        }
        let t = elapsed_ms as f64 / FADE_MS as f64;
        let progress = t * t * (3.0 - 2.0 * t);
        let change = (progress * f64::from(self.to.abs_diff(self.from))) as u8;
        if self.to >= self.from {
            self.from + change
        } else {
            self.from - change
        }
    }

    /// The absolute next deadline. Skip duplicate percentages and old frames
    /// after a slow driver call. The final target is never skipped.
    pub fn next_ms(self, elapsed_ms: u64, last: u8) -> Option<u64> {
        if last == self.to {
            return None;
        }
        if elapsed_ms >= FADE_MS {
            return Some(FADE_MS);
        }
        (elapsed_ms / FRAME_MS + 1..=FRAMES)
            .map(|frame| frame * FRAME_MS)
            .find(|ms| self.value(*ms) != last)
    }
}
