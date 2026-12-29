//! A lazy layered HWND, non-activating even when the owner is in another process.
//! The DIB lives only while the notice is visible. Hold time uses a single timer.
use super::*;
use barlets::{
    canvas::px,
    notice::{Notice, fade},
};
use std::time::Instant;

pub(super) const T_NOTICE: usize = 18;

#[derive(Default)]
pub(super) struct Toast {
    pub window: Option<Window>,
    started: Option<Instant>,
    down: Option<Action>,
    pointer: Option<POINT>,
}
impl Host {
    pub(super) fn show_notice(&mut self, notice: Notice) {
        if self.toast.window.is_none() {
            self.toast.window = Window::notification(
                &format!("{}.Notification", self.mode.class),
                Some(procedure),
            );
        }
        let Some(win) = &mut self.toast.window else {
            return;
        };
        let animate = self.system_motion && !self.ui.cfg.eco;
        win.opacity(if animate { 1 } else { 255 });
        self.ui.notice = Some(notice);
        self.toast.pointer = None;
        self.toast.started = Some(Instant::now());
        self.toast.down = None;
        self.place_notice();
        self.tick_notice();
        if self.page.is_none() && !self.mode.isolated() {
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
        use barlets::screens::NoticeScreen;
        let point = match self.ui.cfg.screens.notice {
            NoticeScreen::Cursor => *self.toast.pointer.get_or_insert_with(native::cursor),
            destination => {
                self.toast.pointer = None;
                let second =
                    destination == NoticeScreen::Secondary && self.desktop.displays[1].connected();
                let (x, y) = self.desktop.displays[usize::from(second)].midpoint();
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
        window.show(POINT { x, y }, size, dpi, false);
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
        self.toast.down = None;
    }
    pub(super) fn tick_notice(&mut self) {
        let Some(start) = self.toast.started else {
            return;
        };
        let total = u32::from(self.ui.cfg.notice_secs.clamp(5, 15)) * 1000;
        if let Some((alpha, ms)) = fade(
            start.elapsed().as_millis() as u64,
            total,
            self.system_motion && !self.ui.cfg.eco,
        ) {
            if let Some(window) = &mut self.toast.window {
                window.opacity(alpha.max(1));
            }
            if unsafe { SetTimer(self.control.raw, T_NOTICE, ms, None) } != 0 {
                return;
            }
        }
        self.hide_notice();
    }
    pub(super) fn toast_event(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let win = self.toast.window.as_mut()?;
        match msg {
            native::RENDER => win.paint(&self.ui, Some(Page::Notice), now()),
            WM_MOUSEACTIVATE => return Some(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => self.toast.down = win.hit(l),
            WM_LBUTTONUP => {
                if let Some(action) = self.toast.down.take()
                    && win.hit(l) == Some(action)
                {
                    self.action(action);
                }
            }
            WM_RBUTTONUP | WM_CLOSE => self.hide_notice(),
            WM_MOUSEMOVE => {
                let hit = win.hit(l);
                if hit != win.focus {
                    win.focus = hit;
                    win.repaint();
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: win.raw,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        TrackMouseEvent(&mut track);
                    }
                }
                unsafe {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
            }
            0x02a3 => {
                win.focus = None;
                win.repaint();
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => self.place_notice(),
            WM_KEYDOWN if w == VK_ESCAPE as usize => self.hide_notice(),
            _ => return None,
        }
        Some(0)
    }
}
