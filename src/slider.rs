//! Mouse capture, keyboard steps and cancellation for the settings sliders.
//! Only a completed gesture changes a preference.
use super::*;
use barlets::brightness::schedule::Edit;
use barlets::canvas::{R, dip};
#[cfg(test)]
use barlets::model::Density;

use barlets::storage::{HOVER_STEP_MS, HOVER_STEPS};
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Spacing,
    Hover,
    Daylight(usize),
}
impl Kind {
    fn from_action(action: Action) -> Option<Self> {
        match action {
            Action::ControlGap(_) => Some(Self::Spacing),
            Action::HoverDelay(_) => Some(Self::Hover),
            Action::Daylight(Edit::Level(i, _)) if i < 3 => Some(Self::Daylight(i)),
            _ => None,
        }
    }
    fn max(self) -> u8 {
        match self {
            Self::Spacing => 32,
            Self::Hover => HOVER_STEPS,
            Self::Daylight(_) => 100,
        }
    }
    fn value(self, ui: &Ui) -> u8 {
        match self {
            Self::Spacing => ui.cfg.control_gap,
            Self::Daylight(i) => ui
                .daylight
                .as_ref()
                .map_or(0, |ed| ed.draft.points[i].level),
            Self::Hover => (ui.cfg.hover_delay_ms / HOVER_STEP_MS) as u8,
        }
    }
    fn action(self, step: u8) -> Action {
        match self {
            Self::Spacing => Action::ControlGap(step),
            Self::Daylight(i) => Action::Daylight(Edit::Level(i, step)),
            Self::Hover => Action::HoverDelay(u16::from(step) * HOVER_STEP_MS),
        }
    }
    fn enabled(self, page: Option<Page>, ui: &Ui) -> bool {
        page == Some(Page::Settings)
            && !ui.language_menu
            && match self {
                Self::Spacing => {
                    ui.section == Section::Player
                        && ui.detail == Detail::PlayerLook
                        && ui.has_control_gap()
                }
                Self::Hover => ui.section == Section::General && ui.detail == Detail::Main,
                Self::Daylight(i) => {
                    i < 3 && ui.detail == Detail::Daylight && ui.daylight.is_some()
                }
            }
    }
    fn adjusted(self, current: u8, key: u16) -> Option<u8> {
        match key {
            VK_LEFT | VK_DOWN => Some(current.saturating_sub(1)),
            VK_RIGHT | VK_UP => Some(current.saturating_add(1).min(self.max())),
            VK_HOME => Some(0),
            VK_END => Some(self.max()),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Slider {
    kind: Kind,
    bar: R,
    dpi: u32,
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Preview(u8),
    Commit(u8),
    Cancel,
}

impl Slider {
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
        let value = ((offset * i64::from(self.kind.max()) + span / 2) / span) as u8;
        if msg == WM_LBUTTONUP {
            Step::Commit(value)
        } else {
            Step::Preview(value)
        }
    }
}

impl Host {
    pub(super) fn cancel_slider(&mut self) {
        self.ui.slider_focused = false;
        if self.slider.take().is_none() {
            return;
        }
        self.ui.gap_preview = None;
        self.ui.hover_preview = None;
        if let Some(editor) = self.ui.daylight.as_mut() {
            editor.preview = None;
        }
        // Release only our capture. Clear the gesture first because releasing
        // it can synchronously deliver WM_CAPTURECHANGED to this same window.
        unsafe {
            if GetCapture() == self.fly.raw {
                ReleaseCapture();
            }
        }
        self.fly.repaint();
    }

    fn commit_slider(&mut self, kind: Kind, value: u8) {
        let action = kind.action(value);
        self.fly.focus = Some(action);
        if value != kind.value(&self.ui) {
            self.action(action);
        }
        // ReleaseCapture can immediately send mouse-move and leave messages.
        // Hover may change while this control still owns keyboard input.
        self.ui.slider_focused = true;
    }

    pub(super) fn slider_keys(&mut self, key: u16) -> bool {
        if let Some(slider) = self.slider {
            match key {
                VK_ESCAPE => self.cancel_slider(),
                VK_TAB | VK_PRIOR | VK_NEXT => {
                    self.cancel_slider();
                    return false;
                }
                _ => {
                    return slider.kind.adjusted(0, key).is_some()
                        || matches!(key, VK_RETURN | VK_SPACE);
                }
            }
            return true;
        }
        if !self.ui.slider_focused && self.fly.focus.and_then(Kind::from_action).is_none() {
            return false;
        }
        let Some((kind, _, action)) = self.slider_row(self.fly.focus.and_then(Kind::from_action))
        else {
            return false;
        };
        if self.ui.slider_focused && matches!(key, VK_TAB | VK_PRIOR | VK_NEXT) {
            self.ui.slider_focused = false;
            self.fly.focus = Some(action);
            return false;
        }
        if matches!(key, VK_RETURN | VK_SPACE) {
            return true;
        }
        let Some(step) = kind.adjusted(kind.value(&self.ui), key) else {
            return false;
        };
        self.commit_slider(kind, step);
        true
    }

    fn slider_row(&self, desired: Option<Kind>) -> Option<(Kind, R, Action)> {
        self.fly.hits.0.iter().find_map(|&(r, action)| {
            let kind = Kind::from_action(action)?;
            (kind.enabled(self.page, &self.ui)
                && desired.is_none_or(|v| v == kind)
                && (desired.is_some() || !matches!(kind, Kind::Daylight(_))))
            .then_some((kind, r, action))
        })
    }

    pub(super) fn settings_slider_event(&mut self, msg: u32, l: LPARAM) -> bool {
        if self.ui.slider_focused
            && matches!(
                msg,
                WM_LBUTTONDOWN | WM_KILLFOCUS | WM_CANCELMODE | WM_MOUSEWHEEL
            )
        {
            self.ui.slider_focused = false;
            self.fly.repaint();
        }
        if msg == WM_LBUTTONDOWN && self.slider.is_none() {
            let Some(desired) = self.fly.hit(l).and_then(Kind::from_action) else {
                return false;
            };
            self.down = None;
            let Some((kind, bar, action)) = self.slider_row(Some(desired)) else {
                return true;
            };
            self.slider = Some(Slider {
                bar,
                dpi: self.fly.dpi,
                kind,
            });
            self.fly.focus = Some(action);
            // This HWND belongs to the calling UI thread. Check ownership
            // below because SetCapture returns the previous capture owner.
            unsafe {
                SetCapture(self.fly.raw);
            }
        }
        let Some(slider) = self.slider else {
            return false;
        };
        match msg {
            WM_DISPLAYCHANGE | WM_DPICHANGED | WM_KILLFOCUS => {
                self.cancel_slider();
                return false;
            }
            WM_MOUSEWHEEL | MOUSE_LEAVE => return true,
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_CANCELMODE | WM_CAPTURECHANGED => {}
            _ => return false,
        }
        let valid = self.fly.dpi == slider.dpi
            && self
                .slider_row(Some(slider.kind))
                .is_some_and(|(kind, r, _)| kind == slider.kind && r == slider.bar)
            && unsafe { GetCapture() } == self.fly.raw;
        match slider.step(msg, l, valid) {
            Step::Cancel => self.cancel_slider(),
            Step::Preview(value) => {
                let at = match slider.kind {
                    Kind::Spacing => &mut self.ui.gap_preview,
                    Kind::Hover => &mut self.ui.hover_preview,
                    Kind::Daylight(i) => {
                        if let Some(editor) = self.ui.daylight.as_mut()
                            && editor.preview != Some((i, value))
                        {
                            editor.finish_clock(true);
                            editor.preview = Some((i, value));
                            self.fly.repaint();
                        }
                        return true;
                    }
                };
                if *at != Some(value) {
                    *at = Some(value);
                    self.fly.repaint();
                }
            }
            Step::Commit(value) => {
                self.cancel_slider();
                self.commit_slider(slider.kind, value);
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
            let gap = Slider {
                kind: Kind::Spacing,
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
    fn hover_adjustment_reaches_every_step_and_respects_the_language_menu() {
        let kind = Kind::Hover;
        let mut ui = Ui {
            section: Section::General,
            ..Default::default()
        };
        assert!(kind.enabled(Some(Page::Settings), &ui));
        assert_eq!(kind.action(0), Action::HoverDelay(0));
        assert_eq!(kind.action(30), Action::HoverDelay(3000));
        assert_eq!(kind.adjusted(29, VK_RIGHT), Some(30));
        assert_eq!(kind.adjusted(30, VK_UP), Some(30));
        assert_eq!(kind.adjusted(2, VK_HOME), Some(0));
        assert_eq!(kind.adjusted(0, VK_END), Some(30));
        for dpi in [96, 120, 144, 192, 240] {
            let slider = Slider {
                bar: R(100, 50, 166, 36),
                dpi,
                kind,
            };
            for i in 0..=30 {
                let x = px(108 + 5 * i, dpi);
                assert_eq!(
                    slider.step(WM_LBUTTONUP, x as LPARAM, true),
                    Step::Commit(i as u8)
                );
            }
        }
        ui.language_menu = true;
        assert!(!kind.enabled(Some(Page::Settings), &ui));
    }

    #[test]
    fn capture_loss_or_a_stale_row_never_commits() {
        let gap = Slider {
            kind: Kind::Spacing,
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
            assert_eq!(Kind::Spacing.adjusted(14, key), Some(value));
        }
        assert_eq!(Kind::Spacing.adjusted(0, VK_LEFT), Some(0));
        assert_eq!(Kind::Spacing.adjusted(32, VK_UP), Some(32));
        assert_eq!(Kind::Spacing.adjusted(14, VK_TAB), None);
    }

    #[test]
    fn only_a_visible_auto_width_player_accepts_spacing_changes() {
        let mut ui = Ui {
            section: Section::Player,
            detail: Detail::PlayerLook,
            ..Default::default()
        };
        let page = Some(Page::Settings);
        ui.cfg.fit_title = true;
        for density in [Density::Full, Density::Compact, Density::Mini] {
            ui.cfg.density[Widget::Player as usize] = density;
            assert_eq!(Kind::Spacing.enabled(page, &ui), density != Density::Mini);
        }
        ui.cfg.density[Widget::Player as usize] = Density::Compact;
        assert!(!Kind::Spacing.enabled(Some(Page::Media), &ui));
        ui.cfg.fit_title = false;
        assert!(!Kind::Spacing.enabled(page, &ui));
        ui.cfg.fit_title = true;
        ui.detail = Detail::Music;
        assert!(!Kind::Spacing.enabled(page, &ui));
        ui.detail = Detail::Main;
        assert!(!Kind::Spacing.enabled(page, &ui));
        ui.detail = Detail::PlayerLook;
        ui.section = Section::Sound;
        assert!(!Kind::Spacing.enabled(page, &ui));
    }
}
