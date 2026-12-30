//! Output volume is bound only for a wheel or slide gesture. Neither the temporary
//! overlay nor the audio command thread exists at idle.
use super::*;
use barlets::canvas::Surface;
use std::time::{Duration, Instant};

pub(super) const T_VOLUME: usize = 23;
const HOLD: Duration = Duration::from_millis(1300);

#[derive(Default)]
pub(super) struct Master {
    wheel: worker::master::Wheel,
    feedback: Feedback,
    visible: Option<(usize, u8, Instant)>,
    overlay: Option<Overlay>,
}
/// Audio work can coalesce same-direction steps. Keep the range of
/// unacknowledged steps for this gesture and this monitor only.
#[derive(Default)]
struct Feedback {
    screen: usize,
    first: u64,
    last: u64,
    dragging: bool,
}
impl Feedback {
    fn request(&mut self, screen: usize, serial: u64, dragging: bool) {
        if !dragging
            || !self.dragging
            || self.screen != screen
            || self.first == 0
            || serial <= self.last
        {
            self.first = serial;
        }
        self.screen = screen;
        self.last = serial;
        self.dragging = dragging;
    }
    fn reply(&mut self, serial: u64, ok: bool) -> Option<usize> {
        if self.first == 0 || !(self.first..=self.last).contains(&serial) {
            return None;
        }
        let done = serial == self.last;
        self.first = if done { 0 } else { serial + 1 };
        (ok || done).then_some(self.screen)
    }
}

struct Overlay {
    label: native::identify::Label,
    surface: Surface,
    at: POINT,
}

impl Master {
    pub(super) fn level(&self, screen: usize) -> Option<u8> {
        self.visible.filter(|v| v.0 == screen).map(|v| v.1)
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
    pub(super) fn adjust_volume(&mut self, screen: usize, amount: i32) {
        if self.mode.isolated() || self.mode.smoke {
            let current = self
                .ui
                .audio
                .output
                .as_ref()
                .map_or_else(|| self.master.visible.map_or(50, |v| v.1), |out| out.volume);
            self.show_volume(screen, worker::master::preview(current, amount));
        } else if let Some(serial) = self.master.wheel.change(&self.tx, amount) {
            self.used(barlets::usage::Module::Mixer);
            let dragging = self.drag.as_ref().is_some_and(drag::Drag::adjusting_volume);
            self.master.feedback.request(screen, serial, dragging);
        }
    }
    pub(super) fn master_result(&mut self, serial: u64, level: Option<u8>) {
        let Some(screen) = self.master.feedback.reply(serial, level.is_some()) else {
            return;
        };
        if let Some(v) = level {
            self.show_volume(screen, v);
        } else {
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
        if self.master.level(screen) != Some(level) || self.master.overlay.is_none() {
            self.master.visible = Some((screen, level, Instant::now()));
            self.repaint_widget(Widget::Mixer);
            self.place_volume();
        }
        if !self.drag.as_ref().is_some_and(drag::Drag::adjusting_volume) {
            self.release_volume();
        }
    }
    pub(super) fn release_volume(&mut self) {
        let Some((_, _, stamp)) = &mut self.master.visible else {
            return;
        };
        *stamp = Instant::now();
        if unsafe { SetTimer(self.control.raw, T_VOLUME, HOLD.as_millis() as u32, None) } == 0 {
            self.hide_volume();
        }
    }
    pub(super) fn place_volume(&mut self) {
        let Some((screen, level, _)) = self.master.visible else {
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
            if overlay.label.paint(&overlay.surface) {
                return;
            }
        }
        self.master.overlay = None;
        let (width, height) = Ui::METER_SIZE;
        if let Some(mut surface) = Surface::new(width, height, dpi) {
            self.ui.draw_master_meter(&mut surface, level);
            let name = format!("{}.Volume", self.mode.class);
            if let Some(label) = native::identify::Label::new(&name, "Barlets", at, &surface) {
                self.master.overlay = Some(Overlay { label, surface, at });
            }
        }
    }
    pub(super) fn hide_volume(&mut self) {
        self.master.overlay = None;
        unsafe {
            KillTimer(self.control.raw, T_VOLUME);
        }
        if self.master.visible.take().is_some() {
            self.repaint_widget(Widget::Mixer);
        }
    }
    pub(super) fn expire_volume(&mut self) {
        if self.drag.as_ref().is_some_and(drag::Drag::adjusting_volume) {
            unsafe {
                KillTimer(self.control.raw, T_VOLUME);
            }
            return;
        }
        if let Some((_, _, stamp)) = self.master.visible {
            let rest = HOLD.saturating_sub(stamp.elapsed());
            if !rest.is_zero()
                && unsafe {
                    SetTimer(
                        self.control.raw,
                        T_VOLUME,
                        (rest.as_millis() as u32).max(10),
                        None,
                    )
                } != 0
            {
                return;
            }
        }
        self.hide_volume();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uninterrupted_drag_accepts_ordered_readbacks_while_wheel_and_screen_changes_drop_stale_replies()
     {
        let mut state = Feedback::default();
        for serial in 4..=8 {
            state.request(0, serial, true);
        }
        assert_eq!(state.reply(4, true), Some(0));
        assert_eq!(state.reply(5, false), None, "no flicker on an interim miss");
        assert_eq!(state.reply(7, true), Some(0));
        assert_eq!(state.reply(6, true), None, "no late regression");
        state.request(1, 9, true);
        assert_eq!(state.reply(8, true), None, "old monitor");
        assert_eq!(state.reply(9, true), Some(1));
        assert_eq!(state.reply(9, true), None);
        state.request(0, 10, false);
        state.request(0, 11, false);
        assert_eq!(
            state.reply(10, true),
            None,
            "wheel retains only its last target"
        );
        assert_eq!(
            state.reply(11, false),
            Some(0),
            "final failure dismisses stale feedback"
        );
        state.request(1, u64::MAX, true);
        state.request(1, 1, true);
        assert_eq!(state.reply(u64::MAX, true), None);
        assert_eq!(state.reply(1, true), Some(1));
    }
}
