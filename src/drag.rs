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
}
