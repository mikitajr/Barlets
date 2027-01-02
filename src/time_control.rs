//! Main-thread ownership and persistence for the optional time tools. The
//! caller owns one-shot scheduling and native notification presentation.
use super::*;
use barlets::timers::{self, Clock, Command, Notice};

pub(super) struct Control {
    isolated: bool,
    initialized: bool,
    last_clock: Option<Clock>,
    flush_at: Option<u64>,
}
impl Control {
    pub(super) fn new(isolated: bool) -> Self {
        Self {
            isolated,
            initialized: false,
            last_clock: None,
            flush_at: None,
        }
    }
}
impl Host {
    pub(super) fn begin_clock(&mut self, field: Option<timers::Field>) {
        if self.page != Some(Page::Timers) {
            return;
        }
        let Some(mut entry) = self
            .ui
            .time_entry
            .or_else(|| timers::Entry::from_state(&self.ui.timers, Clock::now()))
        else {
            return;
        };
        if let Some(field) = field {
            entry.select(field);
        }
        self.ui.time_entry = Some(entry);
        self.focus_clock();
    }

    fn focus_clock(&mut self) {
        if let Some(entry) = self.ui.time_entry {
            self.fly.focus = Some(Action::EditClock(Some(entry.active())));
            self.fly.repaint();
        }
    }

    pub(super) fn finish_clock(&mut self, apply: bool) -> bool {
        let Some(entry) = self.ui.time_entry else {
            return true;
        };
        if apply {
            let Some(cmd) = entry.command() else {
                return false;
            };
            self.ui.time_entry = None;
            let events = self.time_action(cmd);
            self.dispatch_time(events);
        } else {
            self.ui.time_entry = None;
        }
        self.fly.focus = None;
        self.fly.repaint();
        true
    }

    pub(super) fn browse_laps(&mut self, by: i32) {
        if self.page == Some(Page::Timers) && self.ui.browse_laps(by) {
            self.fly.repaint();
        }
    }

    pub(super) fn clock_command(&mut self, cmd: Command) {
        use Command::*;
        let apply = matches!(
            cmd,
            CountdownToggle
                | AdjustCountdown(_)
                | AlarmHour(_)
                | AlarmMinute(_)
                | AlarmToggle
                | AlarmRepeat
        );
        if !self.finish_clock(apply) {
            return;
        }
        let events = self.time_action(cmd);
        self.dispatch_time(events);
    }

    pub(super) fn clock_keys(&mut self, key: u16) -> bool {
        if self.page != Some(Page::Timers)
            || unsafe { GetKeyState(VK_CONTROL as i32) } < 0
            || unsafe { GetKeyState(VK_MENU as i32) } < 0
        {
            return false;
        }
        let digit = match key {
            0x30..=0x39 => Some((key - 0x30) as u8),
            VK_NUMPAD0..=VK_NUMPAD9 => Some((key - VK_NUMPAD0) as u8),
            _ => None,
        };
        if digit.is_some() && self.ui.time_entry.is_none() {
            self.begin_clock(None);
        }
        let Some(entry) = self.ui.time_entry.as_mut() else {
            return false;
        };
        match key {
            VK_ESCAPE | VK_RETURN => {
                self.finish_clock(key == VK_RETURN);
                return true;
            }
            VK_TAB if unsafe { GetKeyState(VK_SHIFT as i32) } < 0 => entry.step(-1),
            VK_TAB | VK_RIGHT | VK_OEM_1 | VK_DECIMAL => entry.step(1),
            VK_LEFT => entry.step(-1),
            VK_UP => entry.change(1),
            VK_DOWN => entry.change(-1),
            VK_BACK | VK_DELETE => entry.backspace(),
            VK_HOME => entry.step(-2),
            VK_END => entry.step(2),
            _ => {
                if let Some(digit) = digit {
                    entry.digit(digit);
                } else {
                    return false;
                }
            }
        }
        self.focus_clock();
        true
    }

    /// Call once after constructing Host and before arming time_delay_ms().
    pub(super) fn time_startup(&mut self) -> Vec<Notice> {
        if self.time_control.initialized {
            return Vec::new();
        }
        self.time_control.initialized = true;
        let clock = Clock::now();
        self.time_control.last_clock = Some(clock);
        let state = if self.time_control.isolated {
            std::mem::take(&mut self.ui.timers)
        } else {
            timers::load()
        };
        let (state, notices) = state.restore(clock);
        self.ui.timers = state;
        // Consumed late alarms are committed before notifications are delivered.
        if !notices.is_empty() {
            self.time_control.flush_at = Some(clock.steady_ms);
            self.time_checkpoint();
        }
        notices
    }

    pub(super) fn time_action(&mut self, command: Command) -> Vec<Notice> {
        let clock = Clock::now();
        let old_size = self.ui.size(Some(Page::Timers));
        let notices = self.ui.timers.command(command, clock);
        if matches!(command, Command::Lap | Command::StopwatchReset) {
            self.ui.lap_page = 0;
        }
        // A single short one-shot coalesces wheel and key repeat writes.
        // Never delay an older pending flush by another wheel detent.
        self.time_control
            .flush_at
            .get_or_insert(clock.steady_ms.saturating_add(250));
        if !notices.is_empty() {
            self.time_checkpoint();
        }
        self.repaint_widget(Widget::Timers);
        if self.page == Some(Page::Timers) {
            if old_size != self.ui.size(self.page) {
                self.place_card(false);
            } else {
                self.fly.repaint();
            }
        }
        notices
    }

    /// Call on the common deadline timer, resume, time/zone change and before
    /// shutdown. Visual-only refreshes need no call here and do no disk writes.
    pub(super) fn time_update(&mut self) -> Vec<Notice> {
        let clock = Clock::now();
        let changed_clock = self.time_control.last_clock.is_some_and(|last| {
            let utc = clock.utc_ms.saturating_sub(last.utc_ms);
            let steady = clock
                .steady_ms
                .saturating_sub(last.steady_ms)
                .min(i64::MAX as u64) as i64;
            utc.saturating_sub(steady).unsigned_abs() > 1_500
        });
        self.time_control.last_clock = Some(clock);
        let old_size = self.ui.size(Some(Page::Timers));
        let before = self.ui.timers.clone();
        let notices = self.ui.timers.advance(clock);
        let active = self.ui.timers.countdown.running()
            || self.ui.timers.stopwatch.running()
            || self.ui.timers.alarm.enabled;
        if before != self.ui.timers || changed_clock && active {
            self.time_control.flush_at = Some(clock.steady_ms);
        }
        if self
            .time_control
            .flush_at
            .is_some_and(|at| at <= clock.steady_ms)
        {
            self.time_checkpoint();
        }
        self.repaint_widget(Widget::Timers);
        if self.page == Some(Page::Timers) {
            if old_size != self.ui.size(self.page) {
                self.place_card(false);
            } else {
                self.fly.repaint();
            }
        }
        notices
    }

    pub(super) fn time_delay_ms(&self) -> Option<u32> {
        let clock = Clock::now();
        let flush = self.time_control.flush_at.map(|at| {
            at.saturating_sub(clock.steady_ms)
                .clamp(1, u64::from(u32::MAX - 1)) as u32
        });
        self.ui
            .timers
            .next_wake_ms(clock)
            .into_iter()
            .chain(flush)
            .min()
    }

    pub(super) fn time_wheel(&mut self, steps: i32) -> Vec<Notice> {
        if steps == 0 {
            return Vec::new();
        }
        self.ui.timers.tab = timers::Tab::Countdown;
        self.time_action(Command::AdjustCountdown(steps.saturating_mul(60)))
    }

    /// Flush a pending command at orderly shutdown. Untouched state does no I/O.
    pub(super) fn time_checkpoint(&mut self) {
        if self.time_control.flush_at.take().is_some() && !self.time_control.isolated {
            self.ui.timers.save_failed = timers::save(&self.ui.timers, Clock::now()).is_err();
        }
    }
}
