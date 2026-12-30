//! A press remains a click until the system drag threshold is crossed.
//! Shift reserves mixer placement. Volume works even on a locked taskbar.
use super::*;
use barlets::layout::{Landing, Lane};

pub(super) struct Drag {
    screen: usize,
    part: Widget,
    gesture: Gesture,
}

enum Gesture {
    Place(Placement),
    Volume(VolumeDrag),
}

struct Placement {
    lane: Lane,
    base: i32,
    start: i32,
    threshold: i32,
    last: Option<Landing>,
}

struct VolumeDrag {
    from: POINT,
    dpi: i32,
    threshold: i32,
    axis: Option<Axis>,
    sent: i32,
}
#[derive(Clone, Copy)]
enum Axis {
    Horizontal,
    Vertical,
}
fn snap_placement(part: Widget, shift: bool) -> bool {
    // Letting go of Shift frees the mixer without switching back to volume.
    shift == (part == Widget::Mixer)
}
impl VolumeDrag {
    fn new(from: POINT, dpi: u32, threshold: i32) -> Self {
        Self {
            from,
            dpi: dpi.max(1) as i32,
            threshold,
            axis: None,
            sent: 0,
        }
    }
    fn active(&self) -> bool {
        self.axis.is_some()
    }
    fn update(&mut self, at: POINT) -> i32 {
        let x = at.x - self.from.x;
        let y = self.from.y - at.y;
        if !self.active() {
            if x.abs().max(y.abs()) < self.threshold {
                return 0;
            }
            // A diagonal follows left/right. Only an unmistakably vertical
            // start selects up/down. Crossing the diagonal never flips sign.
            self.axis = Some(if y.abs() > 2 * x.abs() {
                Axis::Vertical
            } else {
                Axis::Horizontal
            });
        }
        let distance = match self.axis {
            Some(Axis::Vertical) => y,
            _ => x,
        };
        // One point every 3 DIPs. Quantize the total, so the 16 ms fallback
        // and actual pointer messages can safely report the same position.
        let points = distance * 96 / (self.dpi * 3);
        let delta = points - self.sent;
        self.sent = points;
        delta
    }
}
impl Drag {
    pub(super) fn is_volume(&self) -> bool {
        matches!(self.gesture, Gesture::Volume(_))
    }
    pub(super) fn adjusting_volume(&self) -> bool {
        matches!(&self.gesture,Gesture::Volume(slide) if slide.active())
    }
}
impl Host {
    pub(super) fn press(&mut self, screen: usize, part: Widget, keys: WPARAM, local: LPARAM) {
        const MK_SHIFT: WPARAM = 0x0004;
        self.origin = screen;
        self.anchor = Some(part);
        if self.drag.is_some() {
            return;
        }
        let Some(bar) = &self.desktop.bars[screen] else {
            return;
        };
        let widget = self.widget_at(screen, part);
        let hwnd = widget.raw;
        let threshold = unsafe { GetSystemMetricsForDpi(SM_CXDRAG, bar.dpi) }.max(4);
        let x = local as i16 as i32;
        let gesture = if part == Widget::Mixer && keys & MK_SHIFT == 0 {
            let r = widget.rect();
            let start = POINT {
                x: r.left + x,
                y: r.top + (local >> 16) as i16 as i32,
            };
            Gesture::Volume(VolumeDrag::new(start, bar.dpi, threshold))
        } else {
            if self.ui.cfg.locked {
                return;
            }
            let positions = barlets::layout::ALL.map(|item| {
                let win = self.widget_at(screen, item);
                win.visible().then(|| win.rect().left - bar.bounds.left)
            });
            let Some(start) = positions[part as usize] else {
                return;
            };
            let rail = bar.rail(barlets::layout::GAP);
            let Some(lane) = rail.lane(part, self.ui.widths(bar.dpi), positions) else {
                return;
            };
            Gesture::Place(Placement {
                lane,
                base: bar.bounds.left + x,
                start,
                threshold,
                last: None,
            })
        };
        self.drag = Some(Drag {
            screen,
            part,
            gesture,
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
        let drag = match &mut drag.gesture {
            Gesture::Volume(slide) => {
                let first = !slide.active();
                let delta = slide.update(at);
                if first && slide.active() {
                    self.down = None;
                    if self.page.is_some() {
                        self.close();
                    }
                }
                if delta != 0 {
                    self.adjust_volume(screen, delta);
                }
                return;
            }
            Gesture::Place(placement) => placement,
        };
        let raw = at.x - drag.base;
        if drag.last.is_none() && (raw - drag.start).abs() < drag.threshold {
            return;
        }
        let magnet = self.mode.smoke
            || snap_placement(part, unsafe { GetAsyncKeyState(VK_SHIFT as i32) < 0 });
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
        let placement = match drag.gesture {
            Gesture::Place(placement) => placement,
            Gesture::Volume(slide) => {
                if slide.active() {
                    self.release_volume();
                }
                return slide.active();
            }
        };
        let Some(hit) = placement.last else {
            return false;
        };
        self.ui.moving = None;
        self.down = None;
        if commit {
            let current = self.ui.cfg.positions_on(drag.screen, &self.ui.displays);
            let next = placement.lane.finish(current, hit);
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
    fn at(x: i32, y: i32) -> POINT {
        POINT { x, y }
    }

    #[test]
    fn placement_snaps_to_neighbours_with_the_modifier_that_started_mixer_placement() {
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
            let shift = part == Widget::Mixer;
            let near = lane.project(145, snap_placement(part, shift));
            assert_eq!(near.x, 140, "{part:?}");
            assert_eq!(
                lane.finish(Anchors::default(), near).0[part as usize],
                Anchor::After(neighbour)
            );
            let free = lane.project(145, snap_placement(part, !shift));
            assert_eq!(free.x, 145, "{part:?}");
            assert!(!free.snapped);
        }
    }

    #[test]
    fn volume_drag_uses_the_same_distance_at_each_dpi_and_preserves_a_click() {
        for dpi in [96, 120, 144, 168, 192, 240] {
            let from = at(-2560, -180);
            let mut slide = VolumeDrag::new(from, dpi, barlets::canvas::px(4, dpi));
            let x = |v| at(from.x + barlets::canvas::px(v, dpi), from.y);
            assert_eq!(slide.update(x(3)), 0);
            assert!(!slide.active());
            assert_eq!(slide.update(x(60)), 20);
            assert!(slide.active());
            assert_eq!(slide.update(x(60)), 0);
            assert_eq!(slide.update(x(48)), -4);
            assert_eq!(slide.update(x(-60)), -36);
            assert_eq!(slide.update(x(0)), 20);
            assert!(slide.active(), "returning to the press is not a click");
        }
    }

    #[test]
    fn diagonal_keeps_the_horizontal_direction_even_when_moving_up_left_or_down_right() {
        for (x, y, amount) in [
            (-30, -30, -10),
            (-30, 30, -10),
            (30, -30, 10),
            (30, 30, 10),
            (-30, -40, -10),
            (30, 40, 10),
        ] {
            let mut slide = VolumeDrag::new(at(0, 0), 96, 4);
            assert_eq!(slide.update(at(x, y)), amount);
            assert_eq!(
                slide.update(at(x, y * 5)),
                0,
                "avoid a jump if the pointer leaves the taskbar"
            );
            assert_eq!(slide.update(at(0, y)), -amount);
        }
    }

    #[test]
    fn vertical_slide_reverses_immediately_and_does_not_accumulate_duplicate_samples() {
        let mut slide = VolumeDrag::new(at(10, 12), 96, 4);
        assert_eq!(slide.update(at(11, -18)), 10);
        assert_eq!(slide.update(at(11, -18)), 0);
        assert_eq!(slide.update(at(-250, -12)), -2);
        assert_eq!(slide.update(at(0, 42)), -18);
    }
}
