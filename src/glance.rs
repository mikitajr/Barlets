//! A single lazy, non-activating preview shared by all taskbars. Dwell time is
//! attached to the specific item, so movement within a long title is harmless.
use super::*;
use barlets::{
    canvas::{dip, px},
    notice::motion::{Landing, Slide},
    view::Glance,
};
use std::time::{Duration, Instant};
pub(super) const T_GLANCE: usize = 26;
pub(super) const T_EXPAND: usize = 27;
const CROSSING: Duration = Duration::from_millis(200);

struct Target {
    screen: usize,
    widget: Widget,
    key: Glance,
    started: Instant,
    dwell: Duration,
    opened: Option<Slide>,
    leave: Option<Instant>,
}
impl Target {
    fn matches(&self, screen: usize, widget: Widget, key: &Glance) -> bool {
        self.screen == screen && self.widget == widget && self.key == *key
    }
    fn pending(&self, at: Instant) -> Option<u32> {
        let (start, delay) = if let Some(left) = self.leave {
            (left, CROSSING)
        } else if self.opened.is_none() {
            (self.started, self.dwell)
        } else {
            return None;
        };
        let wait = delay.saturating_sub(at.saturating_duration_since(start));
        (!wait.is_zero()).then(|| wait.as_micros().div_ceil(1000).max(1) as u32)
    }
}
#[derive(Default)]
pub(super) struct Preview {
    pub window: Option<Window>,
    target: Option<Target>,
    down: Option<Action>,
}
impl Preview {
    fn source(&self, screen: usize, widget: Widget) -> bool {
        self.target
            .as_ref()
            .is_some_and(|t| t.screen == screen && t.widget == widget)
    }
    pub(super) fn open_action(&self, screen: usize, widget: Widget) -> Option<Action> {
        self.target
            .as_ref()
            .filter(|t| t.screen == screen && t.widget == widget && t.opened.is_some())
            .map(|t| t.key.action())
    }
    pub(super) fn can_expand(&self, screen: usize, widget: Option<Widget>, page: Page) -> bool {
        widget.and_then(|w| self.open_action(screen, w)) == Some(Action::Open(page))
    }
    pub(super) fn active_key(&self) -> Option<&Glance> {
        self.target
            .as_ref()
            .filter(|t| t.opened.is_some())
            .map(|t| &t.key)
    }
}
impl Host {
    pub(super) fn start_expansion(&mut self) {
        if unsafe {
            SetTimer(
                self.control.raw,
                T_EXPAND,
                barlets::notice::motion::STEP_MS,
                None,
            )
        } == 0
        {
            self.step_expansion(true);
        }
    }
    pub(super) fn step_expansion(&mut self, finish: bool) {
        let active = self.fly.expanding();
        if !active || !self.fly.step_expansion(finish) {
            unsafe {
                KillTimer(self.control.raw, T_EXPAND);
            }
            // Reconcile any changes in quota rows, device state or download
            // progress that arrived during the short animation.
            if active && self.page.is_some() {
                self.place_card(false);
                self.refresh_clock();
            }
        }
    }
    fn glance_timer(&mut self, ms: u32) {
        // Host::timer disarms the previous timer; a queued tick rechecks
        // the absolute deadline before showing anything.
        if unsafe { SetTimer(self.control.raw, T_GLANCE, ms, None) } == 0 {
            self.hide_glance();
        }
    }
    pub(super) fn hide_glance(&mut self) {
        let Some(old) = self.glance.target.take() else {
            return;
        };
        unsafe {
            KillTimer(self.control.raw, T_GLANCE);
        }
        self.glance.down = None;
        if old.opened.is_some()
            && let Some(win) = &mut self.glance.window
        {
            win.hide();
        }
    }
    fn advance_glance(&mut self, now: Instant) {
        let Some(t) = &mut self.glance.target else {
            return;
        };
        let crossing = t.pending(now);
        let Some(slide) = &mut t.opened else { return };
        if !self.system_motion {
            slide.finish();
        }
        if t.leave.is_some() && crossing.is_none() {
            slide.set_open(false, now, self.system_motion);
        }
        let Some((frame, next)) = slide.frame(now) else {
            self.hide_glance();
            return;
        };
        if let Some(win) = &mut self.glance.window {
            win.move_popup(frame);
        }
        // While the pointer crosses the gap, let any unfinished entrance
        // continue. The crossing deadline never creates a permanent timer.
        if let Some(ms) = next.into_iter().chain(crossing).min() {
            self.glance_timer(ms);
        }
    }
    fn enter_glance(&mut self) {
        if let Some(t) = &mut self.glance.target
            && t.leave.take().is_some()
            && let Some(slide) = &mut t.opened
        {
            unsafe {
                KillTimer(self.control.raw, T_GLANCE);
            }
            let now = Instant::now();
            slide.set_open(true, now, self.system_motion);
            self.advance_glance(now);
        }
    }
    fn leave_glance(&mut self) {
        if let Some(t) = &mut self.glance.target {
            if t.opened.is_none() {
                self.hide_glance();
                return;
            }
            if t.leave.is_none() {
                let now = Instant::now();
                t.leave = Some(now);
                self.advance_glance(now);
            }
        }
    }
    fn dismiss_glance(&mut self) {
        if let Some(t) = &mut self.glance.target
            && let Some(slide) = &mut t.opened
        {
            let now = Instant::now();
            t.leave = Some(now);
            slide.set_open(false, now, self.system_motion);
            self.glance.down = None;
            self.advance_glance(now);
        } else {
            self.hide_glance();
        }
    }
    fn pending_glance_click(&self) -> bool {
        self.drag.as_ref().is_none_or(|d| !d.moved())
            && self.glance.target.as_ref().is_some_and(|t| {
                t.opened.is_some() && matches!(self.down, Some((_, a)) if a == t.key.action())
            })
    }
    pub(super) fn hover_item(&mut self, screen: usize, widget: Widget, msg: u32, l: LPARAM) {
        match msg {
            WM_MOUSEMOVE
                if self.page.is_none()
                    && self.drag.is_none()
                    && self.down.is_none()
                    && self.ui.notice.is_none() =>
            {
                let slot = self.widget_at(screen, widget);
                let Some((item, key)) = slot.hits.glance(
                    dip(l as i16 as i32, slot.dpi),
                    dip((l >> 16) as i16 as i32, slot.dpi),
                ) else {
                    self.leave_glance();
                    return;
                };
                if self
                    .glance
                    .target
                    .as_ref()
                    .is_some_and(|t| t.matches(screen, widget, key))
                {
                    self.enter_glance();
                    return;
                }
                let key = key.clone();
                let raw = slot.raw;
                let delay = u32::from(self.ui.cfg.hover_delay_ms);
                // A short trip to a neighbouring widget can continue the same
                // motion. A jump across the screen should start at its new anchor.
                let next_is_near = self.glance.target.as_ref().is_some_and(|t| {
                    t.widget == widget
                        || self.glance_anchor().is_some_and(|(previous, _)| {
                            let before = previous.left + (previous.right - previous.left) / 2;
                            let after = slot.rect().left + px(item.0 + item.2 / 2, slot.dpi);
                            before.abs_diff(after) <= px(192, slot.dpi) as u32
                        })
                });
                if delay == 0
                    && next_is_near
                    && let Some(target) = self.glance.target.as_mut()
                    && target.screen == screen
                    && target.opened.is_some()
                {
                    target.widget = widget;
                    target.key = key;
                    self.glance.down = None;
                    if let Some(win) = &mut self.glance.window {
                        win.focus = None;
                        win.hits = Default::default();
                    }
                    self.enter_glance();
                    if !self.mode.smoke {
                        watch_leave(raw);
                    }
                    self.refresh_glance(screen, widget);
                    return;
                }
                self.hide_glance();
                self.glance.target = Some(Target {
                    screen,
                    widget,
                    key,
                    started: Instant::now(),
                    dwell: Duration::from_millis(u64::from(delay)),
                    opened: None,
                    leave: None,
                });
                if !self.mode.smoke {
                    watch_leave(raw);
                }
                if delay == 0 {
                    self.tick_glance();
                } else {
                    self.glance_timer(delay);
                }
            }
            MOUSE_LEAVE if self.glance.source(screen, widget) => self.leave_glance(),
            WM_LBUTTONDOWN => {
                if self
                    .glance
                    .open_action(screen, widget)
                    .is_some_and(|open| self.widget_at(screen, widget).hit(l) == Some(open))
                {
                    self.enter_glance();
                } else {
                    self.hide_glance();
                }
            }
            WM_CAPTURECHANGED => {
                if !self.pending_glance_click() {
                    self.hide_glance();
                }
            }
            WM_RBUTTONDOWN | WM_CONTEXTMENU | WM_CANCELMODE => self.hide_glance(),
            _ => {}
        }
    }
    fn glance_anchor(&self) -> Option<(RECT, (i32, i32))> {
        let dragging = self.drag.as_ref().is_some_and(drag::Drag::moved);
        if self.page.is_some()
            || dragging
            || (!self.pending_glance_click() && (self.drag.is_some() || self.down.is_some()))
            || self.ui.notice.is_some()
        {
            return None;
        }
        let t = self.glance.target.as_ref()?;
        let slot = self.slots.get(t.screen)?.get(t.widget as usize)?;
        if !slot.visible() {
            return None;
        }
        let local = slot.hits.glance_bounds(&t.key)?;
        let mut r = local.scaled(slot.dpi);
        let bounds = slot.rect();
        r.left += bounds.left;
        r.right += bounds.left;
        r.top += bounds.top;
        r.bottom += bounds.top;
        let size = self.ui.glance_size(&t.key)?;
        Some((r, size))
    }
    fn over_source(&self, area: RECT) -> bool {
        let Some(t) = self.glance.target.as_ref() else {
            return false;
        };
        let Some(row) = self.slots.get(t.screen) else {
            return false;
        };
        // Isolated smoke tests send coordinates to a hidden Windows desktop.
        // On the interactive desktop revalidate the real foreground hit too.
        if self.mode.smoke {
            return true;
        }
        let at = native::cursor();
        at.x >= area.left
            && at.x < area.right
            && at.y >= area.top
            && at.y < area.bottom
            && !native::mouse_down()
            && unsafe { WindowFromPoint(at) } == row[t.widget as usize].raw
    }

    fn position_glance(&mut self, area: RECT, size: (i32, i32)) {
        let (point, dpi) = native::flyout_position(area, size);
        let Some(t) = &mut self.glance.target else {
            return;
        };
        let Some(win) = &mut self.glance.window else {
            self.hide_glance();
            return;
        };
        let bottom = point.y + px(size.1, dpi);
        // Keep even the first translucent frame outside the taskbar hit area.
        let home = Landing {
            x: point.x,
            y: point.y,
            gap: if bottom <= area.top {
                area.top - bottom
            } else {
                px(8, dpi)
            },
            travel: px(22, dpi),
        };
        let now = Instant::now();
        let slide = t
            .opened
            .get_or_insert_with(|| Slide::new(home, now, self.system_motion));
        let nearby = win.dpi == dpi && slide.home.x.abs_diff(home.x) <= px(size.0, dpi) as u32;
        slide.place(home, now, nearby && self.system_motion);
        if let Some((frame, _)) = slide.frame(now) {
            win.show_popup(frame, dpi);
        }
        self.advance_glance(now);
    }

    pub(super) fn tick_glance(&mut self) {
        let Some(t) = self.glance.target.as_ref() else {
            return;
        };
        let now = Instant::now();
        if t.opened.is_some() {
            self.advance_glance(now);
            return;
        }
        if let Some(wait) = t.pending(now) {
            self.glance_timer(wait);
            return;
        }
        let Some((area, size)) = self.glance_anchor() else {
            self.hide_glance();
            return;
        };
        if !self.over_source(area) {
            self.hide_glance();
            return;
        }
        if self.glance.window.is_none() {
            self.glance.window =
                Window::notification(&format!("{}.Glance", self.mode.class), Some(procedure));
        }
        self.position_glance(area, size);
    }
    pub(super) fn refresh_glance(&mut self, screen: usize, widget: Widget) {
        if !self.glance.source(screen, widget) {
            return;
        }
        let Some((area, size)) = self.glance_anchor() else {
            self.hide_glance();
            return;
        };
        if let Some(t) = &self.glance.target
            && t.opened.is_some()
        {
            if t.leave.is_none()
                && !self.pending_glance_click()
                && !self.over_source(area)
                && !self
                    .glance
                    .window
                    .as_ref()
                    .is_some_and(|w| w.contains(native::cursor()))
            {
                self.leave_glance();
                return;
            }
            self.position_glance(area, size);
        }
    }
    pub(super) fn check_glance(&mut self) {
        if self.glance.target.is_some() && self.glance_anchor().is_none() {
            self.hide_glance();
        }
    }
}

impl Host {
    pub(super) fn glance_event(&mut self, msg: u32, l: LPARAM) -> Option<LRESULT> {
        let win = self.glance.window.as_mut()?;
        let active = self.glance.target.as_ref().filter(|t| t.opened.is_some());
        if msg == native::RENDER {
            win.paint_glance(&self.ui, active.map(|t| &t.key), now());
            return Some(0);
        }
        if msg == WM_CLOSE || msg == WM_RBUTTONUP {
            self.dismiss_glance();
            return Some(0);
        }
        let target = active?;
        match msg {
            WM_MOUSEACTIVATE => return Some(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let hit = win.hit(l);
                if hit != win.focus {
                    win.focus = hit;
                    win.repaint();
                }
                if !self.mode.smoke {
                    watch_leave(win.raw);
                }
                self.enter_glance();
                unsafe {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
            }
            WM_LBUTTONDOWN => {
                self.glance.down = win.hit(l);
                self.enter_glance();
            }
            WM_LBUTTONUP => {
                if let Some(Action::Open(page)) = self.glance.down.take()
                    && win.hit(l) == Some(Action::Open(page))
                {
                    self.origin = target.screen;
                    self.anchor = Some(target.widget);
                    self.usage_action(Action::Open(page));
                    self.open_card(page, true);
                }
            }
            MOUSE_LEAVE => {
                self.glance.down = None;
                if win.focus.take().is_some() {
                    win.repaint();
                }
                self.leave_glance();
            }
            WM_CANCELMODE => self.hide_glance(),
            WM_ERASEBKGND => return Some(1),
            _ => return None,
        }
        Some(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dwell_scopes_profiles_displays_and_short_crossings() {
        let start = Instant::now();
        let ms = |n| start + Duration::from_millis(n);
        let mut target = Target {
            screen: 1,
            widget: Widget::Limits,
            key: Glance::Limit(1, Some("demo".into())),
            started: start,
            dwell: Duration::ZERO,
            opened: None,
            leave: None,
        };
        assert_eq!(target.pending(ms(0)), None);
        target.dwell = Duration::from_millis(3000);
        assert_eq!(target.pending(ms(2999)), Some(1));
        assert_eq!(target.pending(ms(3000)), None);
        target.dwell = Duration::from_millis(1000);
        assert_eq!(target.pending(ms(0)), Some(1000));
        assert_eq!(target.pending(ms(999)), Some(1));
        assert_eq!(target.pending(ms(1000)), None);
        assert!(target.matches(1, Widget::Limits, &Glance::Limit(1, Some("demo".into()))));
        assert!(!target.matches(1, Widget::Limits, &Glance::Limit(1, Some("second".into()))));
        assert!(!target.matches(1, Widget::Limits, &Glance::Limit(2, Some("demo".into()))));
        assert!(!target.matches(0, Widget::Limits, &target.key));
        target.opened = Some(Slide::new(
            Landing {
                x: 0,
                y: 0,
                gap: 8,
                travel: 22,
            },
            ms(1000),
            true,
        ));
        target.leave = Some(ms(1450));
        assert_eq!(target.pending(ms(1610)), Some(40));
        assert_eq!(target.pending(ms(1650)), None);
        let mut preview = Preview::default();
        assert_eq!(preview.open_action(1, Widget::Limits), None);
        assert!(!preview.can_expand(1, Some(Widget::Limits), Page::Limits));
        preview.target = Some(target);
        assert_eq!(
            preview.open_action(1, Widget::Limits),
            Some(Action::Open(Page::Limits))
        );
        assert!(preview.can_expand(1, Some(Widget::Limits), Page::Limits));
        assert!(!preview.can_expand(0, Some(Widget::Limits), Page::Limits));
        assert!(!preview.can_expand(1, Some(Widget::Battery), Page::Limits));
        assert!(!preview.can_expand(1, Some(Widget::Limits), Page::Battery));
        preview.target.as_mut().unwrap().opened = None;
        assert_eq!(preview.open_action(1, Widget::Limits), None);
        assert!(!preview.can_expand(1, Some(Widget::Limits), Page::Limits));
    }
}
