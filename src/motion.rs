//! One timer drives both visual effects. Foreground changes only invalidate the
//! exposure flag. The callback never queries or retains the foreground window.
use super::*;

pub(super) const VISIBILITY: u32 = WM_APP + 6;
pub(super) const T_EXPOSURE: usize = 9;
pub(super) const T_SELECTOR: usize = 12;
const STATUS: [Widget; 2] = [Widget::Battery, Widget::Limits];
pub(super) struct Exposure {
    event: HWINEVENTHOOK,
    hwnd: HWND,
    session: bool,
    exposed: [bool; 2],
}
impl Exposure {
    pub(super) fn attach(hwnd: HWND, desktop: &native::Desktop) -> Self {
        // Windows delivers these notifications on the registering UI thread, without
        // injecting code or subscribing to user input. The window outlives this guard.
        let event = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                null_mut(),
                Some(changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        let session = unsafe {
            windows_sys::Win32::System::RemoteDesktop::WTSRegisterSessionNotification(hwnd, 0) != 0
        };
        Self {
            event,
            hwnd,
            session,
            exposed: desktop.exposed(),
        }
    }
}
impl Drop for Exposure {
    fn drop(&mut self) {
        unsafe {
            if !self.event.is_null() {
                UnhookWinEvent(self.event);
            }
            if self.session {
                windows_sys::Win32::System::RemoteDesktop::WTSUnRegisterSessionNotification(
                    self.hwnd,
                );
            }
        }
    }
}
unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    HOST.with(|state| {
        if let Ok(b) = state.try_borrow()
            && let Some(host) = b.as_ref()
        {
            unsafe {
                PostMessageW(host.control.raw, VISIBILITY, 0, 0);
            }
        }
    });
}
impl Host {
    pub(super) fn turn_detail(&mut self, detail: Detail) {
        let forward = self.ui.detail.depth() < detail.depth();
        if self.ui.cfg.eco || !self.system_motion || self.ui.detail.depth() == detail.depth() {
            return;
        }
        self.end_slide();
        if self.fly.start_turn(&self.ui, forward, now())
            && unsafe { SetTimer(self.control.raw, T_SELECTOR, 15, None) } == 0
        {
            self.fly.end_turn();
        }
    }
    pub(super) fn start_slide(&mut self, action: Action) {
        if self.fly.turning() {
            self.end_slide();
        }
        if self.page.is_none() || self.ui.cfg.eco || !self.system_motion {
            self.end_slide();
            return;
        }
        let Some(next) = self.fly.hits.slide(action, self.ui.slide) else {
            self.end_slide();
            return;
        };
        self.slide_start = std::time::Instant::now();
        if unsafe { SetTimer(self.control.raw, T_SELECTOR, 15, None) } != 0 {
            self.ui.slide = Some(next);
            self.fly.repaint();
        } else {
            self.end_slide()
        }
    }
    pub(super) fn end_slide(&mut self) {
        let turning = self.fly.end_turn();
        if self.ui.slide.take().is_some() || turning {
            unsafe {
                KillTimer(self.control.raw, T_SELECTOR);
            }
            self.fly.repaint();
        }
    }
    pub(super) fn tick_slide(&mut self) {
        if self.fly.turning() {
            if !self.fly.step_turn() {
                self.end_slide();
            }
            return;
        }
        let Some(slide) = self.ui.slide.as_mut() else {
            return;
        };
        let elapsed = self.slide_start.elapsed().as_millis().min(1000) as u32;
        if !slide.advance(elapsed) || !self.fly.selection(slide.thumb()) {
            self.end_slide();
        }
    }
    pub(super) fn exposure_changed(&mut self) {
        if let Some(tracker) = self.exposure.as_mut() {
            tracker.exposed = self.desktop.exposed();
            self.motion();
        }
    }
    pub(super) fn motion(&mut self) {
        let enabled = !self.ui.cfg.eco && self.system_motion;
        let music = Screen::ALL.map(|s| {
            enabled
                && animate(
                    self.ui.track.playing,
                    self.ui.cfg.motion && self.ui.cfg.media,
                    self.widget_at(s, Widget::Player).visible(),
                )
        });
        let sheen = Screen::ALL
            .map(|s| enabled && STATUS.iter().any(|&w| self.widget_at(s, w).has_sheen()));
        if music.contains(&true) || sheen.contains(&true) {
            self.exposure
                .get_or_insert_with(|| Exposure::attach(self.control.raw, &self.desktop));
        } else {
            self.exposure = None
        }
        let exposed = self.exposure.as_ref().map_or([false; 2], |t| t.exposed);
        let active = |effect: [bool; 2]| (0..2).any(|i| exposed[i] && effect[i]);
        let period = barlets::model::frame_period(enabled, active(music), active(sheen));
        if self.period != period {
            // SetTimer with an existing ID changes the period in place.
            unsafe {
                if period == 0 {
                    KillTimer(self.control.raw, T_FRAME);
                    self.period = 0;
                } else if SetTimer(self.control.raw, T_FRAME, period, None) != 0 {
                    self.period = period;
                }
            }
        }
    }
    pub(super) fn next_frame(&mut self) {
        if self.period == 0 {
            return;
        }
        let Some(tracker) = &self.exposure else {
            return;
        };
        let exposed = tracker.exposed;
        self.ticks = self.ticks.wrapping_add(1);
        if self.period == 32 {
            self.frames += 1;
            self.ui.frame = self.ui.frame.wrapping_add(1);
            for (row, shown) in self.slots.iter_mut().zip(exposed) {
                if shown {
                    row[Widget::Player as usize].animate(&self.ui);
                }
            }
            if self.ticks % 2 != 0 {
                return;
            }
        }
        self.ui.ambient_frame = self.ui.ambient_frame.wrapping_add(1);
        for (row, shown) in self.slots.iter_mut().zip(exposed) {
            if shown {
                for w in STATUS {
                    if row[w as usize].shimmer(self.ui.ambient_frame) {
                        self.highlights += 1;
                    }
                }
            }
        }
    }
}
