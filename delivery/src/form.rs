#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WizardMode {
    Install,
    Repair,
    Remove,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Ready,
    Working,
    Failed,
    Done,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Close,
    Startup,
    Desktop,
    Reports,
    Primary,
    Cancel,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Tab(bool),
    Enter,
    Space,
    Escape,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    None,
    Submit,
    Dismiss,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Form {
    pub mode: WizardMode,
    pub phase: Phase,
    pub focus: Option<Control>,
    pub startup: bool,
    pub desktop: bool,
    /// Absent in offline builds and during removal.
    pub reports: Option<bool>,
}

impl Form {
    pub fn new(mode: WizardMode, startup: bool, desktop: bool) -> Self {
        Self {
            mode,
            phase: Phase::Ready,
            focus: None,
            startup,
            desktop,
            reports: None,
        }
    }

    pub fn with_reports(mut self, supported: bool, saved: bool) -> Self {
        self.reports = match self.mode {
            WizardMode::Install if supported => Some(true),
            WizardMode::Repair if supported => Some(saved),
            _ => None,
        };
        self
    }

    pub fn available(&self, c: Control) -> bool {
        self.controls().contains(&c)
    }

    pub fn key(&mut self, k: Key) -> Effect {
        if self.phase == Phase::Working {
            return Effect::None;
        }
        match k {
            Key::Tab(reverse) => {
                self.move_focus(reverse);
                Effect::None
            }
            Key::Enter => match self.focus {
                Some(c) => self.activate(c),
                None if self.mode != WizardMode::Remove || self.phase == Phase::Done => {
                    self.activate(Control::Primary)
                }
                None => Effect::None,
            },
            Key::Space => self.focus.map_or(Effect::None, |c| self.activate(c)),
            Key::Escape => Effect::Dismiss,
        }
    }

    pub fn activate(&mut self, c: Control) -> Effect {
        if !self.available(c) {
            return Effect::None;
        }
        match (self.phase, c) {
            (Phase::Ready | Phase::Failed, Control::Startup) => {
                self.startup = !self.startup;
                Effect::None
            }
            (Phase::Ready | Phase::Failed, Control::Desktop) => {
                self.desktop = !self.desktop;
                Effect::None
            }
            (Phase::Ready | Phase::Failed, Control::Reports) => {
                self.reports = self.reports.map(|value| !value);
                Effect::None
            }
            (Phase::Ready | Phase::Failed, Control::Primary) => {
                self.phase = Phase::Working;
                self.focus = None;
                Effect::Submit
            }
            (Phase::Ready | Phase::Failed, Control::Cancel | Control::Close)
            | (Phase::Done, Control::Primary | Control::Close) => Effect::Dismiss,
            _ => Effect::None,
        }
    }

    pub fn finish(&mut self, success: bool) {
        if self.phase != Phase::Working {
            return;
        }
        self.phase = if success { Phase::Done } else { Phase::Failed };
        self.focus = None;
    }

    fn controls(&self) -> &'static [Control] {
        use Control::{Cancel, Close, Desktop, Primary, Reports, Startup};
        match (self.phase, self.mode) {
            (Phase::Working, _) => &[],
            (Phase::Done, _) => &[Primary, Close],
            (Phase::Ready | Phase::Failed, WizardMode::Remove) => &[Cancel, Close, Primary],
            (Phase::Ready | Phase::Failed, WizardMode::Install | WizardMode::Repair) => {
                if self.reports.is_some() {
                    &[Startup, Desktop, Reports, Primary, Cancel, Close]
                } else {
                    &[Startup, Desktop, Primary, Cancel, Close]
                }
            }
        }
    }

    fn move_focus(&mut self, reverse: bool) {
        let items = self.controls();
        if items.is_empty() {
            return;
        }
        let next = match self.focus.and_then(|c| items.iter().position(|&x| x == c)) {
            Some(i) if reverse => (i + items.len() - 1) % items.len(),
            Some(i) => (i + 1) % items.len(),
            None if reverse => items.len() - 1,
            None => 0,
        };
        self.focus = Some(items[next]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use {
        Control::*,
        Effect::{Dismiss, None as NoOp, Submit},
        WizardMode::{Install, Remove, Repair},
    };

    fn cycle(f: &mut Form, reverse: bool, n: usize) -> Vec<Control> {
        (0..n)
            .map(|_| {
                assert_eq!(f.key(Key::Tab(reverse)), NoOp);
                f.focus.unwrap()
            })
            .collect()
    }

    #[test]
    fn only_a_fresh_interactive_install_defaults_to_sharing() {
        for (mode, supported, saved, expected) in [
            (Install, true, false, Some(true)),
            (Install, true, true, Some(true)),
            (Repair, true, false, Some(false)),
            (Repair, true, true, Some(true)),
            (Install, false, false, None),
            (Repair, false, true, None),
            (Remove, true, true, None),
        ] {
            let f = Form::new(mode, false, false).with_reports(supported, saved);
            assert_eq!(f.reports, expected);
            assert_eq!(f.available(Reports), expected.is_some());
            assert!(!f.desktop && !f.startup);
        }
    }

    #[test]
    fn reports_are_a_keyboard_choice_and_retry_does_not_restore_the_default() {
        let mut f = Form::new(Install, false, false).with_reports(true, false);
        assert_eq!(cycle(&mut f, false, 3), [Startup, Desktop, Reports]);
        assert_eq!(f.key(Key::Space), NoOp);
        assert_eq!(f.reports, Some(false));
        assert_eq!(cycle(&mut f, false, 1), [Primary]);
        assert_eq!(f.key(Key::Enter), Submit);
        assert_eq!(f.activate(Reports), NoOp);
        f.finish(false);
        assert_eq!(f.reports, Some(false));
        assert_eq!(cycle(&mut f, true, 4), [Close, Cancel, Primary, Reports]);
        assert_eq!(f.key(Key::Enter), NoOp);
        assert_eq!(f.reports, Some(true));
        assert_eq!(f.activate(Reports), NoOp);
        assert_eq!(f.activate(Primary), Submit);
        f.finish(true);
        assert!(!f.available(Reports));
        assert_eq!(f.reports, Some(false));
        let mut cancel = Form::new(Install, false, false).with_reports(true, false);
        assert_eq!(cancel.key(Key::Escape), Dismiss);
        assert_eq!(cancel.phase, Phase::Ready);
    }

    #[test]
    fn default_focus_and_initial_keys() {
        for mode in [Install, Repair] {
            let mut f = Form::new(mode, true, false);
            assert_eq!(
                (f.phase, f.focus, f.startup, f.desktop),
                (Phase::Ready, None, true, false)
            );
            assert_eq!(f.key(Key::Space), NoOp);
            assert_eq!(f.key(Key::Enter), Submit);
            assert_eq!((f.phase, f.focus), (Phase::Working, None));
        }
        let mut r = Form::new(Remove, true, true);
        assert_eq!(r.key(Key::Enter), NoOp);
        assert_eq!(r.key(Key::Space), NoOp);
        assert_eq!((r.phase, r.focus), (Phase::Ready, None));
        assert_eq!(r.key(Key::Escape), Dismiss);
    }

    #[test]
    fn tab_traversal_and_stale_focus() {
        let mut f = Form::new(Install, false, false);
        assert_eq!(
            cycle(&mut f, false, 6),
            [Startup, Desktop, Primary, Cancel, Close, Startup]
        );
        assert_eq!(
            cycle(&mut f, true, 5),
            [Close, Cancel, Primary, Desktop, Startup]
        );
        let mut r = Form::new(Remove, false, false);
        assert_eq!(cycle(&mut r, false, 4), [Cancel, Close, Primary, Cancel]);
        assert_eq!(cycle(&mut r, true, 3), [Primary, Close, Cancel]);
        r.focus = Some(Startup);
        assert_eq!(cycle(&mut r, false, 1), [Cancel]);
        r.focus = Some(Desktop);
        assert_eq!(cycle(&mut r, true, 1), [Primary]);
    }

    #[test]
    fn checkboxes_and_absent_controls() {
        let mut f = Form::new(Repair, false, true);
        assert_eq!(cycle(&mut f, false, 1), [Startup]);
        assert_eq!(f.key(Key::Space), NoOp);
        assert_eq!((f.startup, f.desktop), (true, true));
        assert_eq!(f.activate(Desktop), NoOp);
        assert_eq!((f.startup, f.desktop), (true, false));
        assert_eq!(cycle(&mut f, false, 1), [Desktop]);
        assert_eq!(f.key(Key::Enter), NoOp);
        assert_eq!((f.startup, f.desktop), (true, true));
        for c in [Cancel, Close] {
            assert_eq!(f.activate(c), Dismiss);
        }
        let mut r = Form::new(Remove, false, false);
        for c in [Startup, Desktop] {
            assert!(!r.available(c) && r.activate(c) == NoOp);
            r.focus = Some(c);
            assert_eq!(r.key(Key::Enter), NoOp);
            assert_eq!(r.key(Key::Space), NoOp);
        }
        assert_eq!((r.startup, r.desktop), (false, false));
    }

    #[test]
    fn working_failed_done_and_remove_retry() {
        let mut f = Form::new(Install, false, true);
        f.finish(true);
        assert_eq!(f.phase, Phase::Ready);
        assert_eq!(f.activate(Primary), Submit);
        assert_eq!((f.phase, f.focus), (Phase::Working, None));
        for k in [
            Key::Tab(false),
            Key::Tab(true),
            Key::Enter,
            Key::Space,
            Key::Escape,
        ] {
            assert_eq!(f.key(k), NoOp);
        }
        for c in [Close, Startup, Desktop, Reports, Primary, Cancel] {
            assert!(!f.available(c) && f.activate(c) == NoOp);
        }
        f.finish(false);
        assert_eq!(
            (f.phase, f.focus, f.startup, f.desktop),
            (Phase::Failed, None, false, true)
        );
        assert_eq!(f.activate(Startup), NoOp);
        assert!(f.startup);
        assert_eq!(f.key(Key::Enter), Submit);
        f.finish(true);
        assert_eq!((f.phase, f.focus), (Phase::Done, None));
        assert_eq!(f.key(Key::Enter), Dismiss);
        assert_eq!(cycle(&mut f, false, 3), [Primary, Close, Primary]);
        for c in [Startup, Desktop, Reports, Cancel] {
            assert!(!f.available(c) && f.activate(c) == NoOp);
        }
        for c in [Primary, Close] {
            assert_eq!(f.activate(c), Dismiss);
        }
        assert_eq!(f.key(Key::Escape), Dismiss);
        let mut r = Form::new(Remove, false, false);
        for (expected, k) in [(Cancel, Key::Enter), (Close, Key::Space)] {
            assert_eq!(cycle(&mut r, false, 1), [expected]);
            assert_eq!(r.key(k), Dismiss);
        }
        assert_eq!(cycle(&mut r, false, 1), [Primary]);
        assert_eq!(r.key(Key::Space), Submit);
        r.finish(false);
        assert_eq!((r.phase, r.focus), (Phase::Failed, None));
        assert_eq!(r.key(Key::Enter), NoOp);
        assert_eq!(r.key(Key::Space), NoOp);
        assert_eq!(r.activate(Primary), Submit);
        r.finish(true);
        assert_eq!(r.phase, Phase::Done);
        assert_eq!(r.key(Key::Enter), Dismiss);
        for c in [Primary, Close] {
            assert_eq!(r.activate(c), Dismiss);
        }
        assert_eq!(r.key(Key::Escape), Dismiss);
    }
}
