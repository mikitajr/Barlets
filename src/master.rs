//! Output volume is bound only for wheel input. Neither the temporary
//! overlay nor the audio command thread exists at idle.
use super::*;
use barlets::canvas::Surface;
use std::time::{Duration, Instant};

pub(super) const T_VOLUME: usize = 23;
const HOLD: Duration = Duration::from_millis(1300);
const FADE: Duration = Duration::from_millis(140);

/// Both directions use the same timeline. The icon finishes switching to
/// digits before the meter finishes appearing, and returns last on exit.
pub(super) fn phases(elapsed_ms: u32) -> (u8, u8) {
    let t = (elapsed_ms as f64 / FADE.as_millis() as f64).min(1.);
    let d = (elapsed_ms as f64 / 92.).min(1.);
    let alpha = 1. - (1. - t).powi(3);
    let digits = d * d * (3. - 2. * d);
    ((alpha * 255.).round() as u8, (digits * 255.).round() as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wake {
    After(u32),
    Hide,
}

#[derive(Clone, Copy)]
pub(super) struct Meter {
    pub(super) screen: usize,
    pub(super) level: u8,
    full_at: Instant,
    fade_at: Instant,
    pub(super) alpha: u8,
    digits: u8,
}
impl Meter {
    pub(super) fn show(previous: Option<Self>, screen: usize, level: u8, now: Instant) -> Self {
        let full_at = match previous.filter(|m| m.screen == screen) {
            None => now + FADE,
            Some(m) => match m.fade_at {
                // Retrace just the part of the exit already played.
                at if at < now => now + (now - at).min(FADE),
                _ => m.full_at,
            },
        };
        Self {
            screen,
            level,
            full_at,
            fade_at: now + HOLD,
            alpha: 0,
            digits: 0,
        }
    }

    pub(super) fn tick(&mut self, now: Instant, motion: bool) -> Wake {
        let frame = |left: Duration| Wake::After(left.as_millis().clamp(1, 16) as u32);
        if !motion {
            self.full_at = now;
        }
        let at = self.fade_at;
        let (progress, wake) = if now >= at {
            let left = FADE.saturating_sub(now - at);
            if !motion || left.is_zero() {
                return Wake::Hide;
            }
            (left, frame(left))
        } else if now < self.full_at {
            let left = self.full_at - now;
            (FADE.saturating_sub(left), frame(left))
        } else {
            let wake = Wake::After((at - now).as_millis().max(1) as u32);
            (FADE, wake)
        };
        (self.alpha, self.digits) = phases(progress.as_millis() as u32);
        wake
    }
}

#[derive(Default)]
pub(super) struct Master {
    wheel: worker::master::Wheel,
    feedback: Feedback,
    visible: Option<Meter>,
    overlay: Option<Overlay>,
}
/// Accept ordered progress for the current direction, including when input
/// outruns the worker. A readback is valid only for the last requested step.
#[derive(Default)]
pub(super) struct Feedback {
    screen: usize,
    first: u64,
    last: u64,
    direction: i32,
}
impl Feedback {
    pub(super) fn request(&mut self, screen: usize, serial: u64, amount: i32) {
        let direction = amount.signum();
        if self.first == 0
            || screen != self.screen
            || direction != self.direction
            || serial <= self.last
        {
            self.first = serial;
        }
        self.screen = screen;
        self.last = serial;
        self.direction = direction;
    }
    pub(super) fn reply(&mut self, serial: u64, settled: bool) -> Option<usize> {
        if self.first == 0
            || !(self.first..=self.last).contains(&serial)
            || (settled && serial != self.last)
        {
            return None;
        }
        self.first = if settled {
            0
        } else if serial == self.last {
            serial
        } else {
            serial + 1
        };
        Some(self.screen)
    }
}

struct Overlay {
    label: native::identify::Label,
    surface: Surface,
    at: POINT,
}

impl Master {
    pub(super) fn pending_level(&self) -> Option<u8> {
        (self.feedback.first != 0)
            .then(|| self.level(self.feedback.screen))
            .flatten()
    }
    pub(super) fn level(&self, screen: usize) -> Option<u8> {
        self.visible.filter(|v| v.screen == screen).map(|v| v.level)
    }
    pub(super) fn digit_phase(&self, screen: usize) -> Option<u8> {
        self.visible
            .filter(|v| v.screen == screen)
            .map(|v| v.digits)
    }
}
impl Host {
    /// Windows sometimes directs the wheel to the focused Barlets window.
    /// Always test the signed desktop point against the visible monitor slots.
    pub(super) fn wheel_over_mixer(&mut self, w: WPARAM, l: LPARAM) -> bool {
        if !self.ui.cfg.mixer || self.drag.is_some() || self.down.is_some() {
            return false;
        }
        let point = POINT {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        let Some(screen) = self
            .slots
            .iter()
            .position(|row| row[Widget::Mixer as usize].contains(point))
        else {
            return false;
        };
        let delta = (w >> 16) as i16;
        if let Some(amount) = self.master.wheel.points(delta, self.ui.cfg.audio_step) {
            self.adjust_volume(screen, amount);
        }
        true
    }
    fn adjust_volume(&mut self, screen: usize, amount: i32) {
        if self.mode.isolated() || self.mode.smoke {
            let current = self.ui.audio.output.as_ref().map_or_else(
                || self.master.visible.map_or(50, |v| v.level),
                |out| out.volume,
            );
            self.show_volume(screen, worker::master::preview(current, amount));
        } else if let Some(serial) = self.master.wheel.change(&self.tx, amount) {
            self.used(barlets::usage::Module::Mixer);
            self.master.feedback.request(screen, serial, amount);
        }
    }
    pub(super) fn master_result(&mut self, serial: u64, level: Option<u8>, settled: bool) {
        let Some(screen) = self.master.feedback.reply(serial, settled) else {
            return;
        };
        if let Some(v) = level {
            // A matching quiet readback never extends the indicator's lifetime.
            if !settled || self.master.level(screen) != Some(v) {
                self.show_volume(screen, v);
            }
        } else if settled {
            self.hide_volume();
        }
    }
    fn show_volume(&mut self, screen: usize, level: u8) {
        if !self.ui.cfg.mixer
            || screen >= self.slots.len()
            || !self.widget_at(screen, Widget::Mixer).visible()
        {
            return;
        }
        if let Some(out) = &mut self.ui.audio.output
            && out.volume != level
        {
            out.volume = level;
            if self.page == Some(Page::Mixer) {
                self.fly.repaint();
            }
        }
        let now = Instant::now();
        let meter = Meter::show(self.master.visible, screen, level, now);
        self.tick_volume(meter, now);
    }
    pub(super) fn expire_volume(&mut self) {
        if let Some(meter) = self.master.visible {
            self.tick_volume(meter, Instant::now());
        }
    }
    fn repaint_mixer_at(&self, screen: usize) {
        if let Some(row) = self.slots.get(screen) {
            row[Widget::Mixer as usize].repaint();
        }
    }
    fn tick_volume(&mut self, mut meter: Meter, now: Instant) {
        let wake = meter.tick(now, self.system_motion);
        if wake == Wake::Hide {
            self.hide_volume();
            return;
        }
        let old = self.master.visible.replace(meter);
        if let Some(prev) = old
            && prev.screen != meter.screen
        {
            self.repaint_mixer_at(prev.screen);
        }
        let previous = old.filter(|prev| prev.screen == meter.screen);
        let changed = previous.is_none_or(|prev| prev.level != meter.level);
        if changed || previous.is_some_and(|prev| prev.digits != meter.digits) {
            self.repaint_mixer_at(meter.screen);
        }
        if previous.is_none() || (changed && self.master.overlay.is_none()) {
            self.place_volume();
        } else if let Some(overlay) = &mut self.master.overlay
            && (changed || previous.is_some_and(|prev| prev.alpha != meter.alpha))
        {
            // Opacity-only frames reuse both the placement and the bitmap.
            if changed {
                self.ui.draw_master_meter(&mut overlay.surface, meter.level);
            }
            if !overlay.label.paint(&overlay.surface, meter.alpha) {
                self.place_volume();
            }
        }
        // Host::timer disarms this one-shot on delivery.
        if let Wake::After(ms) = wake
            && unsafe { SetTimer(self.control.raw, T_VOLUME, ms, None) } == 0
        {
            self.hide_volume();
        }
    }
    pub(super) fn place_volume(&mut self) {
        let Some(Meter {
            screen,
            level,
            alpha,
            ..
        }) = self.master.visible
        else {
            return;
        };
        if !self.ui.cfg.mixer
            || screen >= self.slots.len()
            || !self.widget_at(screen, Widget::Mixer).visible()
        {
            self.hide_volume();
            return;
        }
        let target = self.widget_at(screen, Widget::Mixer).rect();
        let (at, dpi) = native::flyout_position(target, Ui::METER_SIZE);
        if let Some(overlay) = &mut self.master.overlay
            && overlay.at.x == at.x
            && overlay.at.y == at.y
            && overlay.surface.dpi == dpi
        {
            self.ui.draw_master_meter(&mut overlay.surface, level);
            if overlay.label.paint(&overlay.surface, alpha) {
                return;
            }
        }
        self.master.overlay = None;
        let (width, height) = Ui::METER_SIZE;
        if let Some(mut surface) = Surface::new(width, height, dpi) {
            self.ui.draw_master_meter(&mut surface, level);
            let name = format!("{}.Volume", self.mode.class);
            if let Some(label) = native::identify::Label::new(&name, "Barlets", at, &surface, alpha)
            {
                self.master.overlay = Some(Overlay { label, surface, at });
            }
        }
    }
    pub(super) fn hide_volume(&mut self) {
        self.master.overlay = None;
        unsafe {
            KillTimer(self.control.raw, T_VOLUME);
        }
        if let Some(meter) = self.master.visible.take() {
            self.repaint_mixer_at(meter.screen);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_fades_once_and_sleeps_until_the_last_step_expires() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut meter = Meter::show(None, 0, 40, start);
        assert_eq!(meter.tick(start, true), Wake::After(16));
        assert_eq!((meter.alpha, meter.digits), (0, 0));
        meter.tick(at(46), true);
        assert_eq!(meter.digits, 128);
        meter = Meter::show(Some(meter), 0, 42, at(70));
        assert_eq!(meter.tick(at(70), true), Wake::After(16));
        assert_eq!(meter.level, 42);
        assert_eq!(meter.alpha, 223);
        meter.tick(at(92), true);
        assert_eq!(meter.digits, 255);
        assert_eq!(meter.tick(at(140), true), Wake::After(1230));
        assert_eq!(meter.alpha, 255);
        assert_eq!(meter.tick(at(1300), true), Wake::After(70));
        assert_eq!(meter.tick(at(1370), true), Wake::After(16));
        meter.tick(at(1418), true);
        assert_eq!(meter.digits, 255);
        meter.tick(at(1464), true);
        assert_eq!(meter.digits, 128);
        assert_eq!(meter.tick(at(1510), true), Wake::Hide);
    }

    #[test]
    fn a_frame_due_near_an_edge_wakes_at_the_edge_and_respects_motion_changes() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut meter = Meter::show(None, 0, 62, start);
        assert_eq!(meter.tick(at(128), true), Wake::After(12));
        assert_eq!(meter.tick(at(129), false), Wake::After(1171));
        assert_eq!((meter.alpha, meter.digits), (255, 255));
        assert_eq!(meter.tick(at(130), true), Wake::After(1170));
        assert_eq!(meter.tick(at(1428), true), Wake::After(12));
        assert_eq!(meter.tick(at(1429), false), Wake::Hide);
    }

    #[test]
    fn a_new_step_reverses_the_current_fade_even_when_volume_is_clamped() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut meter = Meter::show(None, 0, 100, start);
        meter.tick(at(1400), true);
        let midway = (meter.alpha, meter.digits);
        assert!(midway.0 > 0 && midway.1 < 255);
        meter = Meter::show(Some(meter), 0, 100, at(1400));
        assert_eq!(meter.tick(at(1400), true), Wake::After(16));
        assert_eq!((meter.alpha, meter.digits), midway);
        meter.tick(at(1420), true);
        assert!(meter.alpha > midway.0 && meter.digits > midway.1);
        assert_eq!(meter.tick(at(1500), true), Wake::After(1200));
        assert_eq!((meter.alpha, meter.digits), (255, 255));
    }

    #[test]
    fn only_the_target_mixer_has_digits_and_a_new_screen_starts_hidden() {
        let now = Instant::now();
        let mut previous = Meter::show(None, 0, 55, now);
        previous.tick(now, false);
        let mut current = Meter::show(Some(previous), 1, 61, now);
        current.tick(now, true);
        assert_eq!(current.alpha, 0);
        let master = Master {
            visible: Some(current),
            ..Default::default()
        };
        assert_eq!((master.level(0), master.digit_phase(0)), (None, None));
        assert_eq!(
            (master.level(1), master.digit_phase(1)),
            (Some(61), Some(0))
        );
    }

    #[test]
    fn fast_wheel_reports_progress_but_only_the_newest_step_can_settle() {
        let mut f = Feedback::default();
        for serial in 4..=8 {
            f.request(0, serial, 2);
        }
        assert_eq!(f.reply(4, false), Some(0));
        assert_eq!(f.reply(5, true), None);
        assert_eq!(f.reply(7, false), Some(0));
        assert_eq!(f.reply(6, false), None);
        f.request(0, 9, -2);
        assert_eq!(f.reply(8, false), None);
        assert_eq!(f.reply(9, false), Some(0));
        f.request(1, 10, -2);
        assert_eq!(f.reply(9, true), None);
        assert_eq!(f.reply(10, false), Some(1));
        assert_eq!(f.reply(10, true), Some(1));
        assert_eq!(f.reply(10, true), None);
        f.request(1, u64::MAX, 1);
        f.request(1, 1, 1);
        assert_eq!(f.reply(u64::MAX, false), None);
        assert_eq!(f.reply(1, true), Some(1));
    }
}
