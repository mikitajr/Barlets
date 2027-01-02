//! A short translation of existing taskbar children when a Smart item
//! leaves. Never interpolate a drag, a new layout, or a trip across Explorer.
use super::*;
use barlets::layout::{N, Rail, Slots, Widths};
use std::time::{Duration, Instant};

pub(crate) const T_REFLOW: usize = 49;
const DURATION: Duration = Duration::from_millis(170);
#[derive(Default)]
pub(crate) struct Reflow {
    last: Widths,
    moves: Vec<Shift>,
    start: Option<Instant>,
}

struct Shift {
    display: usize,
    item: usize,
    from: i32,
    to: i32,
}

fn pose(from: i32, to: i32, factor: f64) -> i32 {
    (f64::from(from) + (f64::from(to) - f64::from(from)) * factor).round() as i32
}

fn progress(elapsed: Duration) -> f64 {
    let t = (elapsed.as_secs_f64() / DURATION.as_secs_f64()).min(1.0);
    1. - (1. - t).powi(3)
}

fn clear_path(rail: &Rail, from: Slots, to: Slots, widths: Widths) -> bool {
    let mut moved = false;
    for (i, &target) in to.iter().enumerate() {
        let (Some(a), Some(b)) = (from[i], target) else {
            continue;
        };
        if a != b {
            moved = true;
            if !rail.allows_slide(a, b, widths[i]) {
                return false;
            }
        }
        // Every item uses the same interpolation parameter. An ordering
        // maintained at both ends is therefore maintained at all frames.
        for j in 0..i {
            if let (Some(left), Some(right)) = (from[j], to[j])
                && !(left + widths[j] <= a && right + widths[j] <= b
                    || a + widths[i] <= left && b + widths[i] <= right)
            {
                return false;
            }
        }
    }
    moved
}

impl Reflow {
    pub(super) fn project(
        &mut self,
        display: usize,
        bar: &native::Taskbar,
        row: &[Window; N],
        target: Slots,
        dips: Widths,
    ) -> Slots {
        let start = std::array::from_fn(|i| {
            target[i].map(|x| {
                let slot = &row[i];
                if slot.dpi == bar.dpi && slot.visible() {
                    slot.rect().left - bar.bounds.left
                } else {
                    x
                }
            })
        });
        let widths = dips.map(|w| barlets::canvas::px(w, bar.dpi));
        if !clear_path(&bar.rail(barlets::layout::GAP), start, target, widths) {
            return target;
        }
        for (i, (&a, b)) in start.iter().zip(target).enumerate() {
            if let (Some(from), Some(to)) = (a, b)
                && from != to
            {
                self.moves.push(Shift {
                    display,
                    item: i,
                    from,
                    to,
                });
            }
        }
        start
    }
}

impl Host {
    pub(super) fn begin_reflow(&mut self, dips: Widths, inspect: bool) -> bool {
        let state = &mut self.reflow;
        if state.start.take().is_some() {
            unsafe {
                KillTimer(self.control.raw, T_REFLOW);
            }
        }
        state.moves.clear();
        let old = std::mem::replace(&mut state.last, dips);
        if inspect
            || !self.system_motion
            || self.down.is_some()
            || self.page.is_some_and(|p| p != Page::Settings)
        {
            return false;
        }
        // A shorter song title should never move the user's playback buttons.
        [
            Widget::Player,
            Widget::Battery,
            Widget::Microphone,
            Widget::Timers,
        ]
        .into_iter()
        .any(|w| {
            let i = w as usize;
            self.ui.cfg.smart(w) && old[i] > dips[i] && (dips[i] == 0 || w == Widget::Battery)
        })
    }

    pub(super) fn run_reflow(&mut self) {
        if self.reflow.moves.is_empty() {
            return;
        }
        self.reflow.start = Some(Instant::now());
        if unsafe { SetTimer(self.control.raw, T_REFLOW, 15, None) } == 0 {
            self.reflow.start = Some(Instant::now() - DURATION);
            self.reflow_tick();
        }
    }
    pub(crate) fn reflow_tick(&mut self) {
        let Some(start) = self.reflow.start else {
            return;
        };
        if self.drag.is_some() || self.card_drag.is_some() || self.down.is_some() {
            // Let the ongoing gesture keep its coordinates. T_POSITION will
            // settle against the latest work area as soon as the drag ends.
            self.reflow.start = None;
            self.reflow.moves.clear();
            unsafe {
                KillTimer(self.control.raw, T_REFLOW);
                SetTimer(self.control.raw, T_POSITION, 220, None);
            }
            return;
        }
        let t = if self.system_motion {
            progress(start.elapsed())
        } else {
            1.
        };
        for m in &self.reflow.moves {
            if let Some(row) = self.slots.get(m.display) {
                row[m.item].slide(pose(m.from, m.to, t));
            }
        }
        self.place_volume();
        if t >= 1.0 {
            unsafe {
                KillTimer(self.control.raw, T_REFLOW);
            }
            self.reflow.start = None;
            self.reflow.moves.clear();
            self.check_glance();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use barlets::layout::Span;
    #[test]
    fn closing_a_gap_never_overtakes_another_widget_or_steps_over_shell_controls() {
        let mut from = [None; N];
        from[..3].copy_from_slice(&[Some(75), Some(117), Some(250)]);
        let mut to = [None; N];
        to[..3].copy_from_slice(&[Some(15), Some(59), Some(101)]);
        let widths = [38; N];
        let rail = Rail::new(700, 96, 4, vec![Span(320, 400)]);
        assert!(clear_path(&rail, from, to, widths));
        for ms in 0..220 {
            let t = progress(Duration::from_millis(ms));
            let x = |i: usize| pose(from[i].unwrap(), to[i].unwrap(), t);
            assert!(x(0) + 38 <= x(1) && x(1) + 38 <= x(2));
            if ms >= 170 {
                assert_eq!(x(1), 59);
            }
        }
        let mut across = to;
        across[2] = Some(430);
        assert!(!clear_path(&rail, from, across, widths));
        to.swap(0, 2);
        assert!(!clear_path(&rail, from, to, widths));
    }
}
