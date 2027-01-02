//! Gestures and deadlines for the optional panel tools.
//! System and monitor reads run elsewhere. Only an explicit gesture can write.
use super::*;
use barlets::{
    brightness::{Command as Light, Target},
    canvas::dip,
    insights::Reset,
    notice::Notice,
    timers::{Clock, Notice as Alert},
};
use std::time::{Duration, Instant};
pub(super) const T_DEADLINE: usize = 46;
pub(super) const T_READOUT: usize = 47;

#[derive(Default)]
pub(super) struct Input {
    pub(super) light: Option<Target>,
    timer_steps: Wheel,
    ticking: bool,
    pub(super) timer_slot: bool,
}
#[derive(Default)]
struct Wheel {
    last: Option<(usize, Instant)>,
    rest: i32,
}
impl Wheel {
    fn steps(&mut self, screen: usize, delta: i16, now: Instant) -> i32 {
        if !self.last.is_some_and(|(s, t)| {
            s == screen && now.saturating_duration_since(t) < Duration::from_millis(650)
        }) {
            self.rest = 0;
        }
        self.last = Some((screen, now));
        let total = self.rest + i32::from(delta);
        self.rest = total % 120;
        total / 120
    }
}
impl Host {
    pub(super) fn wheel_over_tool(&mut self, w: WPARAM, l: LPARAM) -> bool {
        if self.down.is_some()
            || self.drag.is_some()
            || self.card_drag.is_some()
            || self.tool_input.light.is_some()
        {
            return false;
        }
        let pt = POINT {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        let delta = (w >> 16) as i16;
        if self.fly.contains(pt) {
            if self.page != Some(Page::Timers) || self.fly.expanding() {
                return false;
            }
            use barlets::timers::{Command, Tab};
            let rect = self.fly.rect();
            let y = dip(pt.y - rect.top, self.fly.dpi);
            if self.ui.timers.tab == Tab::Stopwatch && (156..345).contains(&y) {
                let steps =
                    self.tool_input
                        .timer_steps
                        .steps(usize::MAX - 6, delta, Instant::now());
                if steps != 0 {
                    self.browse_laps(-steps);
                }
                return true;
            }
            if !(96..205).contains(&y) {
                return false;
            }
            if let Some(entry) = self.ui.time_entry.as_mut() {
                let x = dip(pt.x - rect.left, self.fly.dpi);
                if let Some(Action::EditClock(Some(field))) = self.fly.hits.hit(x, y) {
                    entry.select(field);
                }
                let steps = self.tool_input.timer_steps.steps(
                    usize::MAX - 3 - entry.active() as usize,
                    delta,
                    Instant::now(),
                );
                if steps != 0 {
                    entry.change(steps);
                    self.fly.focus = Some(Action::EditClock(Some(entry.active())));
                    self.fly.repaint();
                }
                return true;
            }
            let command = match self.ui.timers.tab {
                Tab::Countdown => 0,
                Tab::Alarm => {
                    if pt.x < rect.left + (rect.right - rect.left) / 2 {
                        1
                    } else {
                        2
                    }
                }
                Tab::Stopwatch => return false,
            };
            let steps =
                self.tool_input
                    .timer_steps
                    .steps(usize::MAX - command, delta, Instant::now());
            if steps != 0 {
                let step = steps.clamp(-127, 127) as i8;
                let alerts = self.time_action(match command {
                    1 => Command::AlarmHour(step),
                    2 => Command::AlarmMinute(step),
                    _ => Command::AdjustCountdown(steps * 60),
                });
                self.dispatch_time(alerts);
            }
            return true;
        }
        for (i, row) in self.slots.iter().enumerate() {
            if row[Widget::Brightness as usize].contains(pt) {
                return self.brightness_wheel(i, delta);
            }
            if row[Widget::Timers as usize].contains(pt) {
                let steps = self.tool_input.timer_steps.steps(i, delta, Instant::now());
                if steps != 0 {
                    self.finish_clock(false);
                    let notices = self.time_wheel(steps);
                    self.dispatch_time(notices);
                }
                return true;
            }
        }
        false
    }
    pub(super) fn cancel_light_drag(&mut self) {
        if self.tool_input.light.take().is_some() {
            // Clear state before release. Windows may re-enter through WM_CAPTURECHANGED.
            unsafe {
                if GetCapture() == self.fly.raw {
                    ReleaseCapture();
                }
            }
        }
    }
    pub(super) fn check_light_drag(&mut self) {
        if let Some(t) = self.tool_input.light
            && self.ui.brightness_slider(t).is_none()
        {
            self.cancel_light_drag();
        }
    }
    pub(super) fn light_slider_event(&mut self, msg: u32, l: LPARAM) -> bool {
        if self.tool_input.light.is_none() {
            if msg != WM_LBUTTONDOWN || self.card_drag.is_some() || self.drag.is_some() {
                return false;
            }
            let Some(Action::Brightness(Light::Slider(t))) = self.fly.hit(l) else {
                return false;
            };
            if self.ui.brightness_slider(t).is_none() {
                return true;
            }
            self.down = None;
            self.tool_input.light = Some(t);
            self.fly.focus = Some(Action::Brightness(Light::Slider(t)));
            unsafe {
                SetCapture(self.fly.raw);
            }
        }
        match msg {
            WM_MOUSEMOVE | WM_LBUTTONUP | WM_LBUTTONDOWN => {
                if let Some(t) = self.tool_input.light
                    && let Some(value) = self
                        .ui
                        .brightness_slider_value(t, dip(l as i16 as i32, self.fly.dpi))
                {
                    self.brightness_set(t, value);
                }
                if msg == WM_LBUTTONUP {
                    self.cancel_light_drag();
                }
                true
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                self.cancel_light_drag();
                true
            }
            _ => false,
        }
    }
    pub(super) fn light_keys(&mut self, key: u16) -> bool {
        if self.page != Some(Page::Brightness) {
            return false;
        }
        if key == VK_ESCAPE && self.tool_input.light.is_some() {
            self.cancel_light_drag();
            return true;
        }
        let Some(Action::Brightness(Light::Slider(t))) = self.fly.focus else {
            return false;
        };
        let cmd = match key {
            VK_LEFT | VK_DOWN => Light::Step(t, -5),
            VK_RIGHT | VK_UP => Light::Step(t, 5),
            VK_HOME => Light::Set(t, 0),
            VK_END => Light::Set(t, 100),
            _ => return false,
        };
        if self.ui.brightness_slider(t).is_some() {
            self.brightness_command(cmd);
        }
        true
    }

    pub(super) fn toggle_pin(&mut self) {
        if !self.page.is_some_and(Page::can_pin) {
            return;
        }
        self.ui.pinned = !self.ui.pinned;
        self.popup_epoch = self.popup_epoch.wrapping_add(1);
        // No desktop button polling is necessary for a pinned window.
        unsafe {
            if self.ui.pinned {
                KillTimer(self.control.raw, T_OUTSIDE);
            } else if !self.mode.smoke && self.mode.sample.is_none() {
                self.pointer_was_down = native::mouse_down();
                self.xbuttons_were_down = native::xbuttons_down();
                SetTimer(self.control.raw, T_OUTSIDE, 30, None);
            }
        }
        self.fly.repaint();
    }
    pub(super) fn dispatch_resets(&mut self, mut resets: Vec<Reset>) {
        if resets.is_empty() || self.mode.isolated() || !native::notifications_allowed() {
            return;
        }
        // One toast for all windows updated in the same response. Never
        // include arbitrary labels or account data, even in regular mode.
        resets.retain(|r| self.ui.cfg.provider_visible(r.provider));
        if resets.is_empty() {
            return;
        }
        resets.sort_unstable_by_key(|r| r.provider);
        resets.dedup_by_key(|r| r.provider);
        let text = if resets.len() == 1 {
            resets[0].message()
        } else {
            resets
                .into_iter()
                .map(|r| barlets::quota::title(r.provider))
                .collect::<Vec<_>>()
                .join(", ")
        };
        self.show_notice(Notice::Limits { text });
    }
    pub(super) fn dispatch_time(&mut self, alerts: Vec<Alert>) {
        let enabled = self.ui.should_show(Widget::Timers);
        if self.tool_input.timer_slot != enabled {
            self.arrange();
        } else {
            // Starting the only active clock must attach exposure tracking,
            // even if the user disabled player motion and all other widgets.
            self.motion();
        }
        unsafe {
            KillTimer(self.control.raw, T_DEADLINE);
            if let Some(ms) = self.time_delay_ms() {
                // Keep one logical wake across displays. The max is a Win32
                // SetTimer contract, a longer delay is rearmed when needed.
                SetTimer(self.control.raw, T_DEADLINE, ms.clamp(1, 0x7fff_ffff), None);
            }
        }
        if alerts.is_empty() || self.mode.isolated() || !native::notifications_allowed() {
            return;
        }
        let audible = alerts
            .iter()
            .any(|a| matches!(a, Alert::Countdown | Alert::Alarm));
        if audible {
            // Asynchronous system sound, respects the user's Windows sound scheme.
            unsafe {
                windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
            }
        }
        self.show_notice(Notice::Time { alerts });
    }
    pub(super) fn tick_time(&mut self) {
        let alerts = self.time_update();
        self.dispatch_time(alerts);
    }
    pub(super) fn tick_readout(&mut self) {
        self.tool_input.ticking = false;
        if let Some(tracker) = &self.exposure {
            for (row, &shown) in self.slots.iter().zip(&tracker.exposed) {
                if shown {
                    row[Widget::Timers as usize].repaint();
                }
            }
        }
    }

    pub(super) fn time_strip_clock(&mut self) {
        let state = &self.ui.timers;
        let view = self.ui.cfg.icons.widgets;
        let running = (state.countdown.running() && (view.timer_time || view.timer_progress))
            || (state.stopwatch.running() && view.timer_time);
        let visible = running
            && self.exposure.as_ref().is_some_and(|t| {
                self.slots
                    .iter()
                    .zip(&t.exposed)
                    .any(|(row, &shown)| shown && row[Widget::Timers as usize].visible())
            });
        if !visible && self.tool_input.ticking {
            unsafe {
                KillTimer(self.control.raw, T_READOUT);
            }
            self.tool_input.ticking = false;
        } else if visible && !self.tool_input.ticking {
            let clock = Clock::now();
            let ms = if state.countdown.running() {
                let ms = state.countdown.remaining(clock) % 1000;
                if ms == 0 { 1000 } else { ms as u32 }
            } else {
                1000 - (state.stopwatch.elapsed(clock) % 1000) as u32
            };
            self.tool_input.ticking =
                unsafe { SetTimer(self.control.raw, T_READOUT, ms, None) != 0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_steps_do_not_escape_to_another_display_or_gesture() {
        let mut wheel = Wheel::default();
        let now = Instant::now();
        assert_eq!(wheel.steps(0, 75, now), 0);
        assert_eq!(wheel.steps(1, 60, now), 0);
        assert_eq!(wheel.steps(1, 70, now), 1);
        assert_eq!(wheel.steps(1, 110, now + Duration::from_secs(2)), 0);
        assert_eq!(wheel.steps(1, -350, now + Duration::from_secs(2)), -2);
    }
}
