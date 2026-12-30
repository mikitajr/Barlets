//! The spacing preview belongs to the settings card. Only a finished gesture
//! or a keyboard adjustment changes the saved player layout.
use super::*;
use barlets::{
    canvas::{R, dip},
    model::Density,
};

const MAX_GAP: u8 = 32;

#[derive(Clone, Copy)]
pub(super) struct Gap {
    bar: R,
    dpi: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Preview(u8),
    Commit(u8),
    Cancel,
}

fn enabled(page: Option<Page>, ui: &Ui) -> bool {
    page == Some(Page::Settings)
        && ui.section == Section::Player
        && ui.detail == Detail::Main
        && ui.cfg.fit_title
        && ui.cfg.density[Widget::Player as usize] != Density::Mini
}

fn adjusted(current: u8, key: u16) -> Option<u8> {
    match key {
        VK_LEFT | VK_DOWN => Some(current.saturating_sub(1)),
        VK_RIGHT | VK_UP => Some(current.saturating_add(1).min(MAX_GAP)),
        VK_HOME => Some(0),
        VK_END => Some(MAX_GAP),
        _ => None,
    }
}

impl Gap {
    fn step(self, msg: u32, l: LPARAM, valid: bool) -> Step {
        if !valid
            || self.bar.2 <= 16
            || !matches!(msg, WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP)
        {
            return Step::Cancel;
        }
        // The signed client coordinate may be outside the window under capture.
        // The drawn thumb travels between two 8-DIP insets.
        let x = i64::from(dip(l as i16 as i32, self.dpi));
        let span = i64::from(self.bar.2 - 16);
        let offset = (x - i64::from(self.bar.0) - 8).clamp(0, span);
        let value = ((offset * i64::from(MAX_GAP) + span / 2) / span) as u8;
        if msg == WM_LBUTTONUP {
            Step::Commit(value)
        } else {
            Step::Preview(value)
        }
    }
}

impl Host {
    pub(super) fn cancel_gap(&mut self) {
        self.ui.gap_focused = false;
        if self.gap.take().is_none() {
            return;
        }
        self.ui.gap_preview = None;
        // Release only our capture. Clear the gesture first because releasing
        // it can synchronously deliver WM_CAPTURECHANGED to this same window.
        unsafe {
            if GetCapture() == self.fly.raw {
                ReleaseCapture();
            }
        }
        self.fly.repaint();
    }

    fn commit_gap(&mut self, value: u8) {
        let action = Action::ControlGap(value);
        self.fly.focus = Some(action);
        if value != self.ui.cfg.control_gap {
            self.action(action);
        }
        // ReleaseCapture can immediately send mouse-move and leave messages.
        // Hover may change while this control still owns keyboard input.
        self.ui.gap_focused = true;
    }

    pub(super) fn gap_keys(&mut self, key: u16) -> bool {
        if self.gap.is_some() {
            match key {
                VK_ESCAPE => self.cancel_gap(),
                VK_TAB | VK_PRIOR | VK_NEXT => {
                    self.cancel_gap();
                    return false;
                }
                _ => {
                    return adjusted(self.ui.cfg.control_gap, key).is_some()
                        || matches!(key, VK_RETURN | VK_SPACE);
                }
            }
            return true;
        }
        if self.ui.gap_focused && matches!(key, VK_TAB | VK_PRIOR | VK_NEXT) {
            self.ui.gap_focused = false;
            self.fly.focus = self
                .fly
                .hits
                .0
                .iter()
                .find_map(|&(_, a)| matches!(a, Action::ControlGap(_)).then_some(a));
            return false;
        }
        if !self.ui.gap_focused && !matches!(self.fly.focus, Some(Action::ControlGap(_))) {
            return false;
        }
        // Enter and Space must not replay a stale painted value.
        if matches!(key, VK_RETURN | VK_SPACE) {
            return true;
        }
        if !enabled(self.page, &self.ui) {
            return false;
        }
        let Some(value) = adjusted(self.ui.cfg.control_gap, key) else {
            return false;
        };
        self.commit_gap(value);
        true
    }

    fn gap_bar(&self) -> Option<R> {
        self.fly
            .hits
            .0
            .iter()
            .find_map(|&(r, action)| matches!(action, Action::ControlGap(_)).then_some(r))
    }

    pub(super) fn gap_event(&mut self, msg: u32, l: LPARAM) -> bool {
        if self.ui.gap_focused
            && matches!(
                msg,
                WM_LBUTTONDOWN | WM_KILLFOCUS | WM_CANCELMODE | WM_MOUSEWHEEL
            )
        {
            self.ui.gap_focused = false;
            self.fly.repaint();
        }
        if msg == WM_LBUTTONDOWN && self.gap.is_none() {
            if !matches!(self.fly.hit(l), Some(Action::ControlGap(_))) {
                return false;
            }
            self.down = None;
            let Some(bar) = self.gap_bar().filter(|_| enabled(self.page, &self.ui)) else {
                return true;
            };
            self.gap = Some(Gap {
                bar,
                dpi: self.fly.dpi,
            });
            self.fly.focus = Some(Action::ControlGap(self.ui.cfg.control_gap));
            // This HWND belongs to the calling UI thread. Check ownership
            // below because SetCapture returns the previous capture owner.
            unsafe {
                SetCapture(self.fly.raw);
            }
        }
        let Some(gap) = self.gap else { return false };
        match msg {
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_KILLFOCUS => {
                self.cancel_gap();
                return false;
            }
            WM_MOUSEWHEEL | MOUSE_LEAVE => return true,
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_CANCELMODE | WM_CAPTURECHANGED => {}
            _ => return false,
        }
        let valid = enabled(self.page, &self.ui)
            && self.fly.dpi == gap.dpi
            && self.gap_bar() == Some(gap.bar)
            && unsafe { GetCapture() } == self.fly.raw;
        match gap.step(msg, l, valid) {
            Step::Cancel => self.cancel_gap(),
            Step::Preview(value) => {
                if self.ui.gap_preview != Some(value) {
                    self.ui.gap_preview = Some(value);
                    self.fly.repaint();
                }
            }
            Step::Commit(value) => {
                self.cancel_gap();
                self.commit_gap(value);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use barlets::canvas::px;

    #[test]
    fn drag_previews_each_position_and_commits_only_on_release() {
        for dpi in [96, 120, 144, 192, 240] {
            let gap = Gap {
                bar: R(108, 72, 272, 36),
                dpi,
            };
            let at = |x| (px(x, dpi) as LPARAM & 0xffff) | (87 << 16);
            assert_eq!(gap.step(WM_LBUTTONDOWN, at(116), true), Step::Preview(0));
            for value in 0..=32 {
                let position = at(116 + 8 * value);
                assert_eq!(
                    gap.step(WM_MOUSEMOVE, position, true),
                    Step::Preview(value as u8)
                );
            }
            assert_eq!(gap.step(WM_MOUSEMOVE, at(-123), true), Step::Preview(0));
            assert_eq!(gap.step(WM_MOUSEMOVE, at(800), true), Step::Preview(32));
            assert_eq!(gap.step(WM_LBUTTONUP, at(212), true), Step::Commit(12));
        }
    }

    #[test]
    fn capture_loss_or_a_stale_row_never_commits() {
        let gap = Gap {
            bar: R(98, 80, 166, 36),
            dpi: 96,
        };
        assert_eq!(gap.step(WM_MOUSEMOVE, 181, true), Step::Preview(16));
        assert_eq!(gap.step(WM_LBUTTONUP, 230, false), Step::Cancel);
        assert_eq!(gap.step(WM_CANCELMODE, 230, true), Step::Cancel);
        assert_eq!(gap.step(WM_CAPTURECHANGED, 230, true), Step::Cancel);
    }

    #[test]
    fn keyboard_steps_are_bounded_and_leave_tab_navigation_alone() {
        for (key, value) in [
            (VK_LEFT, 13),
            (VK_DOWN, 13),
            (VK_RIGHT, 15),
            (VK_UP, 15),
            (VK_HOME, 0),
            (VK_END, 32),
        ] {
            assert_eq!(adjusted(14, key), Some(value));
        }
        assert_eq!(adjusted(0, VK_LEFT), Some(0));
        assert_eq!(adjusted(32, VK_UP), Some(32));
        assert_eq!(adjusted(14, VK_TAB), None);
    }

    #[test]
    fn only_a_visible_auto_width_player_accepts_spacing_changes() {
        let mut ui = Ui {
            section: Section::Player,
            ..Default::default()
        };
        let page = Some(Page::Settings);
        ui.cfg.fit_title = true;
        for density in [Density::Full, Density::Compact, Density::Mini] {
            ui.cfg.density[Widget::Player as usize] = density;
            assert_eq!(enabled(page, &ui), density != Density::Mini);
        }
        ui.cfg.density[Widget::Player as usize] = Density::Compact;
        assert!(!enabled(Some(Page::Media), &ui));
        ui.cfg.fit_title = false;
        assert!(!enabled(page, &ui));
        ui.cfg.fit_title = true;
        ui.detail = Detail::Music;
        assert!(!enabled(page, &ui));
        ui.detail = Detail::Main;
        ui.section = Section::Sound;
        assert!(!enabled(page, &ui));
    }
}
