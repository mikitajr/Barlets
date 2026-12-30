//! A press stays a normal click until the horizontal system drag threshold is crossed.
//! Project only X. The other windows and Explorer-owned areas are fixed during the drag.
use super::*;
use barlets::layout::{Landing, Lane};
pub(super) struct Drag {
    screen: usize,
    part: Widget,
    lane: Lane,
    base: i32,
    start: i32,
    threshold: i32,
    last: Option<Landing>,
}
impl Host {
    pub(super) fn press(&mut self, screen: usize, part: Widget, local: i32) {
        self.origin = screen;
        self.anchor = Some(part);
        if self.ui.cfg.locked || self.drag.is_some() {
            return;
        }
        let Some(bar) = &self.desktop.bars[screen] else {
            return;
        };
        let positions = barlets::layout::ALL.map(|item| {
            let win = self.widget_at(screen, item);
            win.visible().then(|| win.rect().left - bar.bounds.left)
        });
        let Some(origin) = positions[part as usize] else {
            return;
        };
        let rail = bar.rail(barlets::layout::GAP);
        let Some(lane) = rail.lane(part, self.ui.widths(bar.dpi), positions) else {
            return;
        };
        let hwnd = self.widget_at(screen, part).raw;
        let base = bar.bounds.left + local;
        // SetCapture can be limited to the visible area for a background taskbar child.
        // The temporary timer covers gaps between windows only while a press is held.
        unsafe {
            let threshold = GetSystemMetricsForDpi(SM_CXDRAG, bar.dpi).max(4);
            self.drag = Some(Drag {
                screen,
                part,
                lane,
                base,
                start: origin,
                threshold,
                last: None,
            });
            SetCapture(hwnd);
            if !self.mode.smoke {
                SetTimer(self.control.raw, T_DRAG, 16, None);
            }
        }
    }
    pub(super) fn move_to(&mut self, screen_x: i32) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let raw = screen_x - drag.base;
        if drag.last.is_none() && (raw - drag.start).abs() < drag.threshold {
            return;
        }
        let magnet = self.mode.smoke || unsafe { GetKeyState(VK_SHIFT as i32) >= 0 };
        let hit = drag.lane.project(raw, magnet);
        let screen = drag.screen;
        let part = drag.part;
        let first = drag.last.is_none();
        if drag.last == Some(hit) {
            return;
        }
        drag.last = Some(hit);
        if first {
            self.down = None;
            if self.page.is_some() {
                self.close();
            }
            self.ui.moving = Some(part);
            self.widget_at(screen, part).repaint();
        }
        self.widget_at(screen, part).slide(hit.x);
        unsafe {
            SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
        }
    }
    pub(super) fn poll_drag(&mut self) {
        if self.drag.is_none() {
            return;
        }
        // No global input hook. Only test release and Escape during an active pointer gesture.
        unsafe {
            if GetAsyncKeyState(VK_ESCAPE as i32) < 0 {
                self.end_drag(false);
            } else if GetAsyncKeyState(VK_LBUTTON as i32) >= 0 {
                self.end_drag(true);
                self.down = None;
            } else {
                self.move_to(native::cursor().x);
            }
        }
    }
    pub(super) fn end_drag(&mut self, commit: bool) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        unsafe {
            KillTimer(self.control.raw, T_DRAG);
            if GetCapture() == self.widget_at(drag.screen, drag.part).raw {
                ReleaseCapture();
            }
        }
        if !commit {
            self.down = None;
        }
        let Some(hit) = drag.last else {
            return false;
        };
        self.ui.moving = None;
        self.down = None;
        if commit {
            let current = self.ui.cfg.positions_on(drag.screen, &self.ui.displays);
            let next = drag.lane.finish(current, hit);
            if next != current {
                self.ui.cfg.place_on(drag.screen, &self.ui.displays, next);
                self.save();
            }
        }
        self.layout();
        true
    }
}
