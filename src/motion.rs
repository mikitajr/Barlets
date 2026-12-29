//! One timer drives both visual effects. Foreground changes only invalidate the
//! exposure flag. The callback never queries or retains the foreground window.
use super::*;

pub(super) const VISIBILITY: u32 = WM_APP + 6;
pub(super) const T_EXPOSURE: usize = 9;
const STATUS: [Widget; 2] = [Widget::Battery, Widget::Limits];
pub(super) struct Exposure {
    event: HWINEVENTHOOK,
    hwnd: HWND,
    session: bool,
    exposed: bool,
}
impl Exposure {
    pub(super) fn attach(hwnd: HWND) -> Self {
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
            exposed: native::taskbar_exposed(),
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
    pub(super) fn exposure_changed(&mut self) {
        if let Some(tracker) = self.exposure.as_mut() {
            tracker.exposed = native::taskbar_exposed();
            self.motion();
        }
    }
    pub(super) fn motion(&mut self) {
        let enabled = !self.ui.cfg.eco && self.system_motion;
        let music = animate(
            self.ui.track.playing,
            self.ui.cfg.motion && self.ui.cfg.media,
            self.widget(Widget::Player).visible(),
        );
        let sheen = STATUS.iter().any(|&w| self.widget(w).has_sheen());
        if enabled && (music || sheen) {
            self.exposure
                .get_or_insert_with(|| Exposure::attach(self.control.raw));
        } else {
            self.exposure = None;
        }
        let exposed = self.exposure.as_ref().is_some_and(|t| t.exposed);
        let period = barlets::model::frame_period(exposed, music, sheen);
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
        self.ticks = self.ticks.wrapping_add(1);
        if self.period == 32 {
            self.frames += 1;
            self.ui.frame = self.ui.frame.wrapping_add(1);
            if !self.mode.demo {
                self.ui.clock_ms = chrono::Utc::now().timestamp_millis();
            }
            self.slots[Widget::Player as usize].animate(&self.ui);
            if self.ticks % 2 != 0 {
                return;
            }
        }
        self.ui.ambient_frame = self.ui.ambient_frame.wrapping_add(1);
        for w in STATUS {
            if self.slots[w as usize].shimmer(self.ui.ambient_frame) {
                self.highlights += 1;
            }
        }
    }
}
