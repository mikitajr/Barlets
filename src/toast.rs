//! A lazy layered HWND, non-activating even when the owner is in another process.
//! The DIB lives only while the notice is visible. Hold time uses a single timer.
use super::*;
use barlets::{
    canvas::px,
    notice::{
        Notice,
        motion::{Landing, Slide},
    },
};
use std::time::{Duration, Instant};

pub(super) const T_NOTICE: usize = 18;

#[derive(Default)]
pub(super) struct Toast {
    pub window: Option<Window>,
    started: Option<Instant>,
    slide: Option<Slide>,
    down: Option<Action>,
    pointer: Option<POINT>,
}
impl Host {
    pub(super) fn show_notice(&mut self, notice: Notice) {
        self.hide_glance();
        if self.toast.window.is_none() {
            self.toast.window = Window::notification(
                &format!("{}.Notification", self.mode.class),
                Some(procedure),
            );
        }
        let Some(win) = &mut self.toast.window else {
            return;
        };
        let now = Instant::now();
        win.focus = None;
        win.hits = Default::default();
        if let Some(slide) = &mut self.toast.slide {
            // Rapid microphone toggles replace the content without blinking.
            slide.set_open(true, now, self.system_motion);
        }
        self.ui.notice = Some(notice);
        self.toast.pointer = None;
        self.toast.started = Some(now);
        self.toast.down = None;
        self.place_notice();
        self.tick_notice();
        if self.page.is_none() && self.ui.notice.is_some() && !self.mode.isolated() {
            self.pointer_was_down = native::mouse_down();
            unsafe {
                SetTimer(self.control.raw, T_OUTSIDE, 50, None);
            }
        }
    }
    pub(super) fn place_notice(&mut self) {
        let Some(notice) = &self.ui.notice else {
            return;
        };
        let Some(window) = &mut self.toast.window else {
            return;
        };
        let size = notice.size();
        let point = match self.ui.cfg.screens.notice_index(&self.ui.displays) {
            None => *self.toast.pointer.get_or_insert_with(native::cursor),
            Some(index) => {
                self.toast.pointer = None;
                let (x, y) = self
                    .ui
                    .displays
                    .get(index)
                    .copied()
                    .unwrap_or_default()
                    .midpoint();
                POINT { x, y }
            }
        };
        let (monitor, dpi) = native::monitor(point);
        let a = monitor.rcWork;
        let (x, y) = self.ui.cfg.corner.origin(
            (a.left, a.top, a.right, a.bottom),
            (px(size.0, dpi), px(size.1, dpi)),
            px(16, dpi),
        );
        let home = Landing {
            x,
            y,
            gap: (a.bottom - y - px(size.1, dpi)).max(0),
            travel: px(if size.1 < 60 { 20 } else { 30 }, dpi),
        };
        let now = Instant::now();
        let slide = self
            .toast
            .slide
            .get_or_insert_with(|| Slide::new(home, now, self.system_motion));
        slide.place(home, now, false);
        if let Some((frame, _)) = slide.frame(now) {
            window.show_popup(frame, dpi);
        }
    }
    pub(super) fn dismiss_notice(&mut self) {
        if let Some(slide) = &mut self.toast.slide {
            if !slide.closing() {
                slide.set_open(false, Instant::now(), self.system_motion);
                self.toast.down = None;
                self.tick_notice();
            }
        } else {
            self.hide_notice();
        }
    }
    pub(super) fn hide_notice(&mut self) {
        if self.ui.notice.take().is_none() {
            return;
        }
        unsafe {
            KillTimer(self.control.raw, T_NOTICE);
            if self.page.is_none() {
                KillTimer(self.control.raw, T_OUTSIDE);
            }
        }
        if let Some(window) = &mut self.toast.window {
            window.hide();
        }
        self.toast.started = None;
        self.toast.slide = None;
        self.toast.down = None;
    }
    pub(super) fn tick_notice(&mut self) {
        let Some(start) = self.toast.started else {
            return;
        };
        let total = match self.ui.notice.as_ref() {
            Some(Notice::Profile { .. }) => 2200,
            Some(Notice::Microphone { muted: Some(_) } | Notice::Speaker { muted: Some(_) }) => {
                1800
            }
            Some(Notice::Microphone { muted: None } | Notice::Speaker { muted: None }) => 3500,
            _ => u32::from(self.ui.cfg.notice_secs.clamp(5, 15)) * 1000,
        };
        let end = start + Duration::from_millis(u64::from(total));
        if let Some(slide) = &mut self.toast.slide
            && let Some((frame, ms)) = slide.timed(Instant::now(), end, self.system_motion)
        {
            if let Some(window) = &mut self.toast.window {
                window.move_popup(frame);
            }
            if unsafe { SetTimer(self.control.raw, T_NOTICE, ms, None) } != 0 {
                return;
            }
        }
        self.hide_notice();
        self.flush_update_notice();
    }
    pub(super) fn toast_event(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let win = self.toast.window.as_mut()?;
        match msg {
            native::RENDER => win.paint(&self.ui, Some(Page::Notice), now()),
            WM_MOUSEACTIVATE => return Some(MA_NOACTIVATE as isize),
            WM_RBUTTONUP | WM_CLOSE => self.dismiss_notice(),
            _ if self.toast.slide.as_ref().is_some_and(Slide::closing) => return None,
            WM_LBUTTONDOWN => {
                self.toast.down = win.hit(l);
            }
            WM_LBUTTONUP => {
                if let Some(action) = self.toast.down.take()
                    && win.hit(l) == Some(action)
                {
                    self.action(action);
                }
            }
            WM_MOUSEMOVE => {
                // A release outside this non-activating window may never reach it.
                const MK_LBUTTON: WPARAM = 1;
                if w & MK_LBUTTON == 0 {
                    self.toast.down = None;
                }
                let hit = win.hit(l);
                if hit != win.focus {
                    win.focus = hit;
                    win.repaint();
                    watch_leave(win.raw);
                }
                unsafe {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
            }
            MOUSE_LEAVE => {
                // This is a queued hover notification, not cancellation of a
                // press. The release still has to hit the original action.
                if win.focus.take().is_some() {
                    win.repaint();
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                self.toast.down = None;
                win.focus = None;
                win.repaint();
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => self.place_notice(),
            WM_KEYDOWN if w == VK_ESCAPE as usize => self.dismiss_notice(),
            _ => return None,
        }
        Some(0)
    }
}
