//! A single lazy, non-activating preview shared by all taskbars. Dwell time is
//! attached to the specific item, so movement within a long title is harmless.
use super::*;
use barlets::{canvas::dip, view::Glance};
use std::time::{Duration, Instant};
pub(super) const T_GLANCE: usize = 26;
const CROSSING: Duration = Duration::from_millis(200);
const FADE_MS: u32 = 120;

struct Target {
    screen: usize,
    widget: Widget,
    key: Glance,
    started: Instant,
    dwell: Duration,
    opened: Option<Instant>,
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
    pub(super) fn player(&self) -> Option<u64> {
        let t = self.target.as_ref()?;
        t.opened?;
        if let Glance::Player(id) = t.key {
            Some(id)
        } else {
            None
        }
    }
    fn source(&self, screen: usize, widget: Widget) -> bool {
        self.target
            .as_ref()
            .is_some_and(|t| t.screen == screen && t.widget == widget)
    }
}
impl Host {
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
        if old.opened.is_some() {
            if let Some(win) = &mut self.glance.window {
                win.hide();
            }
            if old.widget == Widget::Player {
                self.playback_clock();
            }
        }
    }
    fn enter_glance(&mut self) {
        if let Some(t) = &mut self.glance.target
            && t.leave.take().is_some()
        {
            unsafe {
                KillTimer(self.control.raw, T_GLANCE);
            }
            if let Some(win) = &mut self.glance.window {
                win.opacity(255);
            }
        }
    }
    fn leave_glance(&mut self) {
        if let Some(t) = &mut self.glance.target {
            if t.opened.is_none() {
                self.hide_glance();
                return;
            }
            if t.leave.is_none() {
                t.leave = Some(Instant::now());
                self.glance_timer(CROSSING.as_millis() as u32);
            }
        }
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
                let Some((_, key)) = slot.hits.glance(
                    dip(l as i16 as i32, slot.dpi),
                    dip((l >> 16) as i16 as i32, slot.dpi),
                ) else {
                    self.hide_glance();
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
                // Keep the popup and its backing surface when moving between
                // adjacent items in one strip. Never keep the last item's clicks.
                if delay == 0
                    && let Some(target) = self.glance.target.as_mut()
                    && target.screen == screen
                    && target.widget == widget
                    && target.opened.is_some()
                {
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
                    if widget == Widget::Player {
                        self.playback_clock();
                    }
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
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_CONTEXTMENU | WM_CANCELMODE
            | WM_CAPTURECHANGED => self.hide_glance(),
            _ => {}
        }
    }
    fn glance_anchor(&self) -> Option<(RECT, (i32, i32))> {
        if self.page.is_some()
            || self.drag.is_some()
            || self.down.is_some()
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
        if let Some(win) = self.glance.window.as_mut() {
            let r = win.rect();
            if !win.visible()
                || win.dpi != dpi
                || r.left != point.x
                || r.top != point.y
                || r.right - r.left != barlets::canvas::px(size.0, dpi)
                || r.bottom - r.top != barlets::canvas::px(size.1, dpi)
            {
                win.show(point, size, dpi, false);
            } else {
                win.repaint();
            }
        }
    }

    pub(super) fn tick_glance(&mut self) {
        let Some(t) = self.glance.target.as_ref() else {
            return;
        };
        let instant = Instant::now();
        if let Some(wait) = t.pending(instant) {
            self.glance_timer(wait);
            return;
        }
        if t.leave.is_some() {
            self.hide_glance();
            return;
        }
        let Some((area, size)) = self.glance_anchor() else {
            self.hide_glance();
            return;
        };
        // Instant mode paints the first frame at full opacity, including a
        // direct move from one profile or player to the next.
        let animate = self.system_motion && !t.dwell.is_zero();
        let start = if let Some(start) = t.opened {
            start
        } else {
            if !self.over_source(area) {
                self.hide_glance();
                return;
            }
            let media = t.widget == Widget::Player;
            if self.glance.window.is_none() {
                self.glance.window =
                    Window::notification(&format!("{}.Glance", self.mode.class), Some(procedure));
            }
            let Some(win) = &mut self.glance.window else {
                self.hide_glance();
                return;
            };
            win.opacity(if animate { 1 } else { 255 });
            if let Some(t) = &mut self.glance.target {
                t.opened = Some(instant);
            }
            self.position_glance(area, size);
            if media {
                self.playback_clock();
            }
            instant
        };
        if animate {
            let elapsed = instant
                .saturating_duration_since(start)
                .as_millis()
                .min(FADE_MS as u128) as u32;
            let inverse = FADE_MS - elapsed;
            let alpha = 255 - 254 * inverse * inverse / (FADE_MS * FADE_MS);
            if let Some(win) = &mut self.glance.window {
                win.opacity(alpha as u8);
            }
            if inverse > 0 {
                self.glance_timer(inverse.min(16));
            }
        }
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
                if let Some(action) = self.glance.down.take()
                    && win.hit(l) == Some(action)
                {
                    self.origin = target.screen;
                    self.anchor = Some(target.widget);
                    if !matches!(action, Action::PlayerControl(..)) {
                        self.hide_glance();
                    }
                    self.action(action);
                }
            }
            MOUSE_LEAVE => {
                self.glance.down = None;
                if win.focus.take().is_some() {
                    win.repaint();
                }
                self.leave_glance();
            }
            WM_RBUTTONUP | WM_CLOSE | WM_CANCELMODE => self.hide_glance(),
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
        target.opened = Some(ms(1000));
        target.leave = Some(ms(1450));
        assert_eq!(target.pending(ms(1610)), Some(40));
        assert_eq!(target.pending(ms(1650)), None);
    }
}
