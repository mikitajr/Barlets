//! The host arms one local-time boundary, reads a fresh hardware baseline at
//! the event, and hands the entire two-second ramp to the existing worker.
use super::*;
use barlets::{
    brightness::schedule::{Edit as Input, Engine, PAGE_SIZE, Schedule},
    canvas::dip,
    timers::Field,
};
use chrono::{DateTime, Local, TimeZone};

#[derive(Default)]
pub(super) struct Daylight {
    pub(super) engine: Engine,
    deadline: Option<i64>,
    deferred: bool,
    pub(super) suspended: bool,
    wheel: Option<(Input, i32)>,
}

fn wall_time() -> i64 {
    Local::now().naive_local().and_utc().timestamp()
}

fn timer_delay<T: TimeZone>(now: &DateTime<T>, deadline: i64) -> u32 {
    // Resolve the *next* local offset, not just the offset in force now.
    // Spring forward can skip the chosen minute. In that case find the
    // first existing minute after it, without repeatedly waking the host.
    let zone = now.timezone();
    let mut time = deadline;
    for _ in 0..=180 {
        let Some(local) = DateTime::from_timestamp(time, 0) else {
            break;
        };
        let candidate = zone.from_local_datetime(&local.naive_utc());
        if let Some(next) = candidate.earliest() {
            return (next.timestamp_millis() - now.timestamp_millis()).clamp(1, 86_400_000 * 2)
                as u32;
        }
        time += 60;
    }
    60_000
}

impl Host {
    pub(super) fn daylight_open(&self) -> bool {
        self.page == Some(Page::Settings) && self.ui.detail == Detail::Daylight
    }

    pub(super) fn daylight_enabled(&self) -> bool {
        !self.mode.isolated() && !self.light_control.day.suspended && self.ui.cfg.daylight.active()
    }

    pub(super) fn arm_daylight(&mut self, force: bool) {
        if !self.daylight_enabled() {
            if self.light_control.day.deadline.take().is_some() {
                unsafe {
                    KillTimer(self.control.raw, T_DAYLIGHT);
                }
            }
            return;
        }
        if !force && self.light_control.day.deadline.is_some() {
            return;
        }
        let now = Local::now();
        let phase = self
            .ui
            .cfg
            .daylight
            .phase(now.naive_local().and_utc().timestamp());
        let delay = timer_delay(&now, phase.end);
        let ok = unsafe { SetTimer(self.control.raw, T_DAYLIGHT, delay, None) } != 0;
        self.light_control.day.deadline = ok.then_some(phase.end);
    }

    pub(crate) fn daylight_tick(&mut self, clock_changed: bool) {
        let old = self.light_control.day.deadline.take();
        self.arm_daylight(true);
        if !self.daylight_enabled() || (!clock_changed && old.is_none_or(|t| t > wall_time())) {
            return;
        }
        if self.ui.brightness.loading {
            return;
        }
        if self.ui.brightness.busy() {
            self.light_control.day.deferred = true;
        } else if self.light_control.worker.is_some() {
            self.read_brightness();
        } else {
            self.sync_brightness();
        }
    }

    pub(crate) fn daylight_power(&mut self, suspended: bool) {
        self.light_control.day.suspended = suspended;
        self.light_control.day.deferred = false;
        self.arm_daylight(true);
        if suspended {
            // Invalidate queued moves before sleep. The next discovery must
            // read the new monitor handles and levels before any adjustment.
            if self.light_control.worker.take().is_some() {
                self.light_control.day.engine.interrupt(&self.ui.brightness);
                self.light_control.deferred.clear();
                self.ui.brightness.clear(next_epoch());
                self.ui
                    .refreshes
                    .finish(Action::Brightness(Command::Refresh), false);
            }
        } else if self.light_control.worker.is_some() {
            self.brightness_topology_changed();
        } else {
            self.sync_brightness();
        }
    }

    pub(super) fn automatic_levels(&mut self, discovery: bool) {
        if !self.daylight_enabled() {
            return;
        }
        if self.light_control.day.deferred {
            if self.ui.brightness.busy() {
                return;
            }
            self.light_control.day.deferred = false;
            if !discovery {
                self.read_brightness();
                return;
            }
        }
        if !discovery {
            return;
        }
        let steps = self.light_control.day.engine.plan(
            &self.ui.cfg.daylight,
            &self.ui.brightness,
            wall_time(),
        );
        if steps.is_empty() {
            return;
        }
        let serial = self.light_control.serial();
        if self
            .light_control
            .worker
            .as_ref()
            .is_some_and(|worker| worker.fade(self.ui.brightness.epoch, serial, &steps))
        {
            self.ui.brightness.start_fade(serial, &steps);
        }
    }

    pub(super) fn hold_manual_levels(&mut self, edits: &[(Target, u8)]) {
        if self.daylight_enabled() {
            self.light_control.day.engine.manual(
                &self.ui.cfg.daylight,
                &self.ui.brightness,
                edits,
                wall_time(),
            );
        }
    }

    fn save_schedule(&mut self, draft: Schedule) {
        if !draft.valid() {
            return;
        }
        let prev = std::mem::replace(&mut self.ui.cfg.daylight, draft);
        if prev != self.ui.cfg.daylight {
            if !self.mode.isolated() && storage::save("settings", &self.ui.cfg).is_err() {
                self.ui.cfg.daylight = prev;
                self.message(barlets::tr!(app_save_failed));
                return;
            }
            self.light_control.day.engine = Engine::default();
            self.light_control.day.deferred = false;
            self.arm_daylight(true);
            // Bump the worker epoch so disabling stops any queued automatic
            // steps. Re-enabling always starts at a newly measured level.
            if !self.mode.isolated()
                && self.light_control.worker.is_some()
                && (prev.enabled || self.ui.cfg.daylight.enabled)
            {
                self.read_brightness();
            }
        }
        if !self.navigate_step(true) {
            self.action(Action::Detail(Detail::Widget(Widget::Brightness)));
        }
    }

    pub(crate) fn daylight_action(&mut self, action: Input) {
        if !self.daylight_open() {
            return;
        }
        let Some(ed) = self.ui.daylight.as_mut() else {
            return;
        };
        ed.edit(action, &self.ui.brightness);
        if action == Input::Apply {
            let draft = ed.draft.clone();
            self.save_schedule(draft);
            return;
        }
        self.fly.focus = Some(Action::Daylight(action));
        self.fly.repaint();
    }

    pub(crate) fn daylight_keys(&mut self, key: u16) -> bool {
        if !self.daylight_open()
            || self.slider.is_some()
            || unsafe { GetKeyState(VK_CONTROL as i32) } < 0
            || unsafe { GetKeyState(VK_MENU as i32) } < 0
        {
            return false;
        }
        let Some(ed) = self.ui.daylight.as_mut() else {
            return false;
        };
        let Some((slot, entry)) = ed.clock.as_mut() else {
            return false;
        };
        match key {
            VK_ESCAPE | VK_RETURN | VK_TAB => {
                ed.finish_clock(key != VK_ESCAPE);
                self.fly.repaint();
                return key != VK_TAB;
            }
            VK_RIGHT | VK_OEM_1 | VK_DECIMAL => entry.step(1),
            VK_LEFT => entry.step(-1),
            VK_UP => entry.change(1),
            VK_DOWN => entry.change(-1),
            VK_BACK | VK_DELETE => entry.backspace(),
            VK_HOME => entry.select(Field::Hours),
            VK_END => entry.select(Field::Minutes),
            0x30..=0x39 => entry.digit((key - 0x30) as u8),
            VK_NUMPAD0..=VK_NUMPAD9 => entry.digit((key - VK_NUMPAD0) as u8),
            _ => return false,
        }
        self.fly.focus = Some(Action::Daylight(Input::Clock(*slot, entry.active())));
        self.fly.repaint();
        true
    }

    pub(crate) fn daylight_wheel(&mut self, w: WPARAM, l: LPARAM) -> bool {
        if !self.daylight_open() || self.ui.max_scroll() > 0 {
            return false;
        }
        let mut pt = POINT {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        if unsafe { windows_sys::Win32::Graphics::Gdi::ScreenToClient(self.fly.raw, &mut pt) } == 0
        {
            return false;
        }
        let Some(Action::Daylight(hit)) = self
            .fly
            .hits
            .hit(dip(pt.x, self.fly.dpi), dip(pt.y, self.fly.dpi))
        else {
            return false;
        };
        let Some(ed) = self.ui.daylight.as_ref() else {
            return false;
        };
        let delta = i32::from((w >> 16) as i16);
        let old = self
            .light_control
            .day
            .wheel
            .filter(|(prev, _)| *prev == hit)
            .map_or(0, |(_, d)| d);
        let total = old + delta;
        self.light_control.day.wheel = Some((hit, total % 120));
        let by = total / 120;
        if by == 0 {
            return true;
        }
        let action = match hit {
            Input::Clock(i, field) => {
                Input::Nudge(i, (if field == Field::Hours { 60 } else { 5 }) * by as i16)
            }
            Input::Nudge(i, _) => Input::Nudge(i, 15 * by as i16),
            Input::Level(i, _) if i < 3 => Input::Level(
                i,
                (i32::from(ed.draft.points[i].level) + by).clamp(0, 100) as u8,
            ),
            Input::Screen(_) if ed.screens(&self.ui.brightness).len() > PAGE_SIZE => {
                Input::Page(ed.page.saturating_add_signed(-by.signum() as isize))
            }
            _ => return false,
        };
        self.daylight_action(action);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    #[test]
    fn wall_deadlines_include_milliseconds_and_a_local_midnight_rollover() {
        for offset in [-9 * 3600, 0, 3 * 3600, 20700, 13 * 3600] {
            let zone = FixedOffset::east_opt(offset).unwrap();
            let at = zone.with_ymd_and_hms(2027, 1, 2, 23, 59, 59).unwrap()
                + chrono::Duration::milliseconds(650);
            let wall = at.naive_local().and_utc().timestamp();
            assert_eq!(timer_delay(&at, wall + 1), 350);
            let phase = Schedule::default().phase(wall);
            assert_eq!(timer_delay(&at, phase.end), 8 * 3600 * 1000 + 350);
        }
    }
}
