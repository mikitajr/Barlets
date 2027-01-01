//! A press remains a click until the system drag threshold is crossed.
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
impl Drag {
    pub(super) fn moved(&self) -> bool {
        self.last.is_some()
    }
}

#[derive(Clone, Copy)]
pub(super) struct CardDrag {
    origin: POINT,
    size: (i32, i32),
    grab: POINT,
    threshold: (i32, i32),
    pub moved: bool,
    was_dragged: bool,
}

fn clamp_drag_point(raw: POINT, (w, h): (i32, i32), bounds: RECT) -> POINT {
    POINT {
        x: raw
            .x
            .clamp(bounds.left, (bounds.right - w).max(bounds.left)),
        y: raw.y.clamp(bounds.top, (bounds.bottom - h).max(bounds.top)),
    }
}

fn crossed_threshold(origin: POINT, raw: POINT, (tx, ty): (i32, i32)) -> bool {
    (raw.x - origin.x).abs() >= tx || (raw.y - origin.y).abs() >= ty
}

fn drag_bounds(at: POINT) -> RECT {
    if unsafe { GetSystemMetrics(SM_CMONITORS) } <= 1 {
        native::monitor(at).0.rcWork
    } else {
        let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }
}

fn snap_placement(shift: bool) -> bool {
    !shift
}
impl Host {
    pub(super) fn press(&mut self, screen: usize, part: Widget, local: LPARAM) {
        self.origin = screen;
        self.anchor = Some(part);
        // A button is not a drag handle. A few pixels of drift inside the
        // star must not clear the pending click, even when snapping kept the
        // widget stationary. Keep the cover and captions as drag handles.
        if part == Widget::Player
            && !matches!(
                self.down,
                Some((_, Action::Open(Page::Media) | Action::OpenPlayer(_)))
            )
        {
            return;
        }
        if self.drag.is_some() || self.ui.cfg.locked {
            return;
        }
        let Some(bar) = &self.desktop.bars[screen] else {
            return;
        };
        let widget = self.widget_at(screen, part);
        let hwnd = widget.raw;
        let threshold = unsafe { GetSystemMetricsForDpi(SM_CXDRAG, bar.dpi) }.max(4);
        let x = local as i16 as i32;
        let positions = barlets::layout::ALL.map(|item| {
            let win = self.widget_at(screen, item);
            win.visible().then(|| win.rect().left - bar.bounds.left)
        });
        let Some(start) = positions[part as usize] else {
            return;
        };
        let rail = bar.rail(barlets::layout::GAP);
        let mut widths = self.ui.widths(bar.dpi);
        let player = self.widget_at(screen, Widget::Player);
        if player.dock_width > 0 && positions[Widget::Player as usize].is_some() {
            widths[Widget::Player as usize] = barlets::canvas::px(player.dock_width, bar.dpi);
        }
        let Some(lane) = rail.lane(part, widths, positions) else {
            return;
        };
        self.drag = Some(Drag {
            screen,
            part,
            lane,
            base: bar.bounds.left + x,
            start,
            threshold,
            last: None,
        });
        // Capture on a background taskbar child may cover only visible areas.
        // Poll during a press only, to cross other windows and gaps.
        unsafe {
            SetCapture(hwnd);
            if !self.mode.smoke {
                SetTimer(self.control.raw, T_DRAG, 16, None);
            }
        }
    }
    pub(super) fn move_to(&mut self, at: POINT) {
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let screen = drag.screen;
        let part = drag.part;
        let raw = at.x - drag.base;
        if drag.last.is_none() && (raw - drag.start).abs() < drag.threshold {
            return;
        }
        let magnet =
            self.mode.smoke || snap_placement(unsafe { GetAsyncKeyState(VK_SHIFT as i32) < 0 });
        let hit = drag.lane.project(raw, magnet);
        let first = drag.last.is_none();
        if drag.last == Some(hit) {
            return;
        }
        drag.last = Some(hit);
        if first {
            self.down = None;
            self.hide_glance();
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
                self.move_to(native::cursor());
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

    pub(super) fn card_drag_event(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> bool {
        if self.card_drag.is_none() {
            if msg != WM_LBUTTONDOWN
                || self.page.is_none()
                || !self.fly.visible()
                || self.fly.hit(l).is_some()
                || self.drag.is_some()
                || self.slider.is_some()
                || self.scrub.is_some()
            {
                return false;
            }
            self.down = None;
            if self.fly.focus.take().is_some() {
                self.fly.repaint();
            }
            let rect = self.fly.rect();
            let grab = if self.mode.smoke {
                POINT {
                    x: l as i16 as i32,
                    y: (l >> 16) as i16 as i32,
                }
            } else {
                let cur = native::cursor();
                POINT {
                    x: cur.x - rect.left,
                    y: cur.y - rect.top,
                }
            };
            let tx = unsafe { GetSystemMetricsForDpi(SM_CXDRAG, self.fly.dpi) }.max(4);
            let ty = unsafe { GetSystemMetricsForDpi(SM_CYDRAG, self.fly.dpi) }.max(4);
            self.card_drag = Some(CardDrag {
                origin: POINT {
                    x: rect.left,
                    y: rect.top,
                },
                size: (rect.right - rect.left, rect.bottom - rect.top),
                grab,
                threshold: (tx, ty),
                moved: false,
                was_dragged: self.card_dragged,
            });
            unsafe {
                SetCapture(self.fly.raw);
            }
            return true;
        }
        match msg {
            WM_MOUSEMOVE => {
                let at = if self.mode.smoke {
                    let r = self.fly.rect();
                    POINT {
                        x: r.left + (l as i16 as i32),
                        y: r.top + ((l >> 16) as i16 as i32),
                    }
                } else {
                    native::cursor()
                };
                self.move_card_to(at);
                true
            }
            WM_LBUTTONUP => {
                self.end_card_drag(true);
                true
            }
            WM_KEYDOWN if w as u16 == VK_ESCAPE => {
                let moved = self.card_drag.as_ref().is_some_and(|d| d.moved);
                self.end_card_drag(false);
                moved
            }
            WM_CANCELMODE | WM_CAPTURECHANGED | WM_KILLFOCUS | WM_DISPLAYCHANGE => {
                let moved = self.card_drag.as_ref().is_some_and(|d| d.moved);
                self.end_card_drag(moved);
                false
            }
            MOUSE_LEAVE | WM_MOUSEWHEEL => true,
            _ => false,
        }
    }

    fn move_card_to(&mut self, at: POINT) {
        let Some(drag) = self.card_drag.as_mut() else {
            return;
        };
        let raw = POINT {
            x: at.x - drag.grab.x,
            y: at.y - drag.grab.y,
        };
        if !drag.moved && !crossed_threshold(drag.origin, raw, drag.threshold) {
            return;
        }
        drag.moved = true;
        let target = clamp_drag_point(raw, drag.size, drag_bounds(at));
        self.card_dragged = true;
        self.fly.place_at(target);
    }

    pub(super) fn end_card_drag(&mut self, commit: bool) {
        let Some(drag) = self.card_drag.take() else {
            return;
        };
        unsafe {
            if GetCapture() == self.fly.raw {
                ReleaseCapture();
            }
        }
        if !drag.moved {
            return;
        }
        if commit {
            self.card_dragged = true;
            self.place_card(false);
        } else {
            self.card_dragged = drag.was_dragged;
            self.fly.place_at(drag.origin);
            self.place_card(false);
        }
    }

    pub(super) fn abort_card_drag(&mut self) {
        if self.card_drag.take().is_some() {
            unsafe {
                if GetCapture() == self.fly.raw {
                    ReleaseCapture();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_widget_including_the_mixer_uses_the_same_placement_modifier() {
        use barlets::layout::{ALL, Anchor, Anchors, Rail};
        for part in ALL {
            let neighbour = if part == Widget::Player {
                Widget::Battery
            } else {
                Widget::Player
            };
            let rail = Rail::new(700, 96, 4, vec![]);
            let mut slots = [None; ALL.len()];
            slots[part as usize] = Some(404);
            slots[neighbour as usize] = Some(100);
            let lane = rail.lane(part, [36; ALL.len()], slots).unwrap();
            let shift = false;
            let near = lane.project(145, snap_placement(shift));
            assert_eq!(near.x, 140, "{part:?}");
            assert_eq!(
                lane.finish(Anchors::default(), near).0[part as usize],
                Anchor::After(neighbour)
            );
            let free = lane.project(145, snap_placement(!shift));
            assert_eq!(free.x, 145, "{part:?}");
            assert!(!free.snapped);
        }
    }

    #[test]
    fn card_drag_threshold_ignores_micro_jitter_on_both_axes() {
        let origin = POINT { x: 400, y: 200 };
        let thresh = (4, 4);
        assert!(!crossed_threshold(origin, POINT { x: 403, y: 203 }, thresh));
        assert!(!crossed_threshold(origin, POINT { x: 397, y: 197 }, thresh));
        assert!(crossed_threshold(origin, POINT { x: 404, y: 200 }, thresh));
        assert!(crossed_threshold(origin, POINT { x: 400, y: 196 }, thresh));
    }

    #[test]
    fn card_drag_clamping_stays_within_single_and_negative_origin_work_areas() {
        let work = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1032,
        };
        let p = clamp_drag_point(POINT { x: -2000, y: -50 }, (706, 536), work);
        assert_eq!((p.x, p.y), (-1920, 0));
        let p = clamp_drag_point(POINT { x: -200, y: 900 }, (706, 536), work);
        assert_eq!((p.x, p.y), (-706, 496));
        let p = clamp_drag_point(POINT { x: -1200, y: 300 }, (706, 536), work);
        assert_eq!((p.x, p.y), (-1200, 300));
        // Oversized card pins safely to the top-left corner without panicking.
        let tiny = RECT {
            left: 10,
            top: 20,
            right: 300,
            bottom: 200,
        };
        let p = clamp_drag_point(POINT { x: 500, y: 500 }, (706, 536), tiny);
        assert_eq!((p.x, p.y), (10, 20));
    }
}
