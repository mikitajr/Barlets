//! A bounded set of opt-in Win32 registrations owned by the UI thread.
//! No input hook, keyboard polling or background listener.
use super::*;
use barlets::shortcut::{Hotkey, HotkeyAction as Target, Modifiers, Recording};

mod registration;
pub(super) use registration::Registrations;

fn current_modifiers(smoke: bool) -> Modifiers {
    // Posted smoke keys have no physical keyboard state. Do not mix in
    // modifier keys held by the desktop user while exercising the recorder.
    if smoke {
        return Modifiers::default();
    }
    let down = |v: u16| unsafe { GetKeyState(v as i32) < 0 };
    Modifiers {
        ctrl: down(VK_CONTROL),
        alt: down(VK_MENU),
        shift: down(VK_SHIFT),
        win: down(VK_LWIN) || down(VK_RWIN),
    }
}

impl Host {
    fn register_hotkey(&mut self, action: Target, choice: Hotkey) -> bool {
        let owner = if self.mode.isolated() {
            null_mut()
        } else {
            self.control.raw
        };
        self.hotkeys.set(owner, action, choice)
    }

    pub(super) fn restore_hotkeys(&mut self) {
        for action in Target::ALL {
            let key = self.ui.cfg.active_hotkey(action);
            self.ui.key_unavailable[action as usize] = !self.register_hotkey(action, key);
        }
    }

    fn can_assign(&self, action: Target) -> bool {
        self.page == Some(Page::Settings)
            && self.ui.detail == Detail::Main
            && (self.ui.section == Section::Hotkeys
                || (self.ui.section == Section::Sound && action == Target::Microphone))
    }

    pub(super) fn start_recording(&mut self, action: Target) {
        if !self.can_assign(action) {
            return;
        }
        self.ui.key_press = None;
        self.ui.key_conflict = None;
        let current = self.ui.recording.map(|r| r.action);
        self.ui.recording = (current != Some(action)).then(|| Recording {
            action,
            held: current_modifiers(self.mode.smoke),
        });
        self.ui.status.clear();
        self.fly.focus = Some(Action::RecordHotkey(action));
        self.fly.repaint();
    }

    pub(super) fn toggle_hotkey(&mut self, action: Target) {
        if !self.can_assign(action) {
            return;
        }
        let key = self.ui.cfg.hotkey(action);
        if key == Hotkey::Off {
            self.end_slide();
            self.start_recording(action);
            return;
        }
        self.ui.recording = None;
        let enabled = self.ui.cfg.active_hotkey(action) == Hotkey::Off;
        let next = if enabled { key } else { Hotkey::Off };
        if !self.try_hotkey(action, next) {
            self.end_slide();
            return;
        }
        self.ui.cfg.enable_hotkey(action, enabled);
        self.ui.key_press = None;
        self.ui.status.clear();
        self.fly.focus = Some(Action::ToggleHotkey(action));
        self.save();
        self.fly.repaint();
    }

    fn try_hotkey(&mut self, action: Target, next: Hotkey) -> bool {
        self.ui.key_conflict = self.ui.cfg.conflicting_hotkey(action, next);
        if let Some(other) = self.ui.key_conflict {
            self.message(&barlets::tr!(hotkey_conflict, action = other.title()));
            return false;
        }
        // Keep both the saved setting and the live registration until Win32
        // has accepted the replacement. Failed attempts can be retried in place.
        if !self.register_hotkey(action, next) {
            self.message(barlets::tr!(app_key_busy));
            return false;
        }
        self.ui.key_unavailable[action as usize] = false;
        true
    }

    pub(super) fn bind_hotkey(&mut self, action: Target, next: Hotkey) {
        if !self.can_assign(action) || !self.try_hotkey(action, next) {
            return;
        }
        self.ui.key_press = (next != Hotkey::Off && self.system_motion)
            .then(|| (action, std::time::Instant::now()));
        self.ui.recording = None;
        self.ui.status.clear();
        self.fly.focus = Some(Action::RecordHotkey(action));
        if self.ui.cfg.hotkey(action) != next || self.ui.cfg.active_hotkey(action) != next {
            self.ui.cfg.set_hotkey(action, next);
            self.save();
        }
        self.fly.repaint();
    }

    pub(super) fn record_key(&mut self, key: u16, pressed: bool) {
        let Some(record) = self.ui.recording.as_mut() else {
            return;
        };
        let held = current_modifiers(self.mode.smoke);
        if held != record.held {
            record.held = held;
            self.fly.repaint();
        }
        if !pressed
            || matches!(
                key,
                VK_SHIFT
                    | VK_MENU
                    | VK_CONTROL
                    | VK_LWIN
                    | VK_RWIN
                    | VK_LCONTROL
                    | VK_RCONTROL
                    | VK_LSHIFT
                    | VK_RSHIFT
                    | VK_LMENU
                    | VK_RMENU
            )
        {
            return;
        }
        let action = record.action;
        if key == VK_ESCAPE {
            self.start_recording(action);
        } else if !held.win
            && let Some(combo) = Hotkey::capture(held.ctrl, held.alt, held.shift, key)
        {
            self.bind_hotkey(action, combo);
        } else {
            self.ui.key_conflict = None;
            self.message(barlets::tr!(cfg_key_hint));
        }
    }

    pub(super) fn hotkey_event(&mut self, w: WPARAM, l: LPARAM) {
        let Some(action) = self.hotkeys.lookup(w, l) else {
            return;
        };
        // A registered key becomes WM_HOTKEY instead of WM_KEYDOWN. During
        // capture it is an assignment attempt, never a microphone toggle.
        if let Some(record) = self.ui.recording {
            self.bind_hotkey(record.action, self.ui.cfg.hotkey(action));
            return;
        }
        if action == Target::Microphone {
            if !self.mode.isolated() {
                self.toggle_mic_key();
            }
            return;
        }
        self.open_hotkey(action);
    }

    fn open_hotkey(&mut self, action: Target) {
        // Do not discard an edit, interfere with a modal picker, or move a
        // window under a pointer gesture. An active transfer is not modal.
        if self.profile_dialog_open()
            || self.ui.download.folder_busy
            || self.drag.is_some()
            || self.card_drag.is_some()
            || self.down.is_some()
            || self.scrub.is_some()
            || self.slider.is_some()
            || self.ui.device_draft.is_some()
            || self.ui.accounts.edit.is_some()
            || self.ui.download_panel.proxy.is_some()
        {
            return;
        }
        if action == Target::NextProfile {
            self.next_profile();
            return;
        }
        let Some(page) = action.page() else { return };
        if page != Page::Downloads && self.page == Some(page) {
            self.close();
            return;
        }
        let at = native::cursor();
        self.origin = screen_at(&self.ui.displays, at);
        self.anchor = None;
        self.clear_nav();
        self.open(page);
        if page == Page::Downloads {
            self.prefill_download();
        }
    }
}

fn screen_at(displays: &[barlets::screens::Display], at: POINT) -> usize {
    displays
        .iter()
        .position(|d| {
            d.connected()
                && (d.x..d.x.saturating_add(d.width)).contains(&at.x)
                && (d.y..d.y.saturating_add(d.height)).contains(&at.y)
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hotkeys_follow_the_cursor_over_negative_and_stacked_displays() {
        let display = |x, y| barlets::screens::Display {
            x,
            y,
            width: 1920,
            height: 1080,
            ..Default::default()
        };
        let screens = [
            display(0, 0),
            display(-1920, 0),
            display(0, -1080),
            display(1920, 0),
        ];
        for (x, y, want) in [
            (-1, 15, 1),
            (24, -1, 2),
            (0, 0, 0),
            (1920, 0, 3),
            (9000, 9000, 0),
        ] {
            assert_eq!(screen_at(&screens, POINT { x, y }), want);
        }
    }
}
