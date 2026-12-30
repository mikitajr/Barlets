//! A single opt-in WM_HOTKEY registration. No keyboard hook, media session,
//! or persistent Core Audio worker is needed for system-wide microphone mute.
use super::*;
use barlets::{notice::Notice, shortcut::MicKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    id: i32,
    modifiers: u32,
}
impl Key {
    fn from_choice(choice: MicKey) -> Option<Self> {
        let (id, extra) = match choice {
            MicKey::Off => return None,
            MicKey::CtrlAltM => (0x341, MOD_ALT),
            MicKey::CtrlShiftM => (0x342, MOD_SHIFT),
        };
        Some(Self {
            id,
            modifiers: MOD_CONTROL | extra,
        })
    }
    fn matches(self, w: WPARAM, l: LPARAM) -> bool {
        w == self.id as usize
            && (l as u32 & !MOD_NOREPEAT) == ((u32::from(b'M') << 16) | self.modifiers)
    }
}
pub(super) struct Registration {
    hwnd: HWND,
    key: Key,
}
impl Drop for Registration {
    fn drop(&mut self) {
        // Owned by the UI thread, released before the message window is destroyed.
        unsafe {
            UnregisterHotKey(self.hwnd, self.key.id);
        }
    }
}

fn replace<T>(
    old: &mut Option<T>,
    next: Option<Key>,
    claim: impl FnOnce(Key) -> Option<T>,
) -> bool {
    // Claim a distinct ID first. If another application owns the new chord
    // the old registration and settings are left intact.
    *old = match next {
        None => None,
        Some(key) => match claim(key) {
            Some(reg) => Some(reg),
            None => return false,
        },
    };
    true
}

impl Host {
    pub(crate) fn set_mic_key(&mut self, choice: MicKey) -> bool {
        if self.mode.isolated() {
            return true;
        }
        let key = Key::from_choice(choice);
        if self.controls.key.as_ref().map(|reg| reg.key) == key {
            return true;
        }
        let hwnd = self.control.raw;
        replace(&mut self.controls.key, key, |key| {
            // MOD_NOREPEAT makes a held chord a single action.
            let ok = unsafe {
                RegisterHotKey(hwnd, key.id, key.modifiers | MOD_NOREPEAT, u32::from(b'M'))
            };
            (ok != 0).then(|| Registration { hwnd, key })
        })
    }

    pub(crate) fn mic_key_event(&mut self, w: WPARAM, l: LPARAM) {
        if self.mode.isolated()
            || self.ui.mic_busy()
            || !self
                .controls
                .key
                .as_ref()
                .is_some_and(|reg| reg.key.matches(w, l))
        {
            return;
        }
        if self.ui.recording_shortcut {
            self.message(barlets::tr!(audio_key_reserved));
            return;
        }
        if !self.ui.mic_pending.begin(MicPending::Shortcut) {
            return;
        }
        // Reuse a live binding. Keep its exact endpoint ID and toggle from
        // the worker's fresh GetMute reading, even if a callback is pending.
        if let Some(mic) = &self.ui.audio.mic
            && let Some(worker) = &mut self.controls.worker
        {
            if worker.microphone(mic.id, None) {
                self.refresh_mic();
            } else {
                self.mic_result(None);
            }
            return;
        }
        let tx = self.tx.clone();
        let task = std::thread::Builder::new()
            .name("mic-key".into())
            .spawn(move || {
                let result = mixer::Audio::toggle_microphone_once();
                tx.post(Update::MicResult(result));
            });
        if task.is_err() {
            self.mic_result(None);
        } else {
            self.refresh_mic();
        }
    }
    fn refresh_mic(&self) {
        if self.ui.cfg.microphone {
            self.repaint_widget(Widget::Microphone);
        }
        if self.page == Some(Page::Mixer)
            || self.page == Some(Page::Settings) && self.ui.section == Section::Sound
        {
            self.fly.repaint();
        }
    }
    pub(crate) fn mic_result(&mut self, muted: Option<bool>) {
        if !matches!(
            self.ui.mic_pending,
            MicPending::Button | MicPending::Shortcut
        ) {
            return;
        }
        // The issuing worker may have retired. Refresh the current epoch
        // with a new serial so queued, pre-write replies cannot unlock it.
        let waiting = self
            .controls
            .worker
            .as_mut()
            .is_some_and(worker::Mixer::refresh_capture);
        if !waiting && self.controls.worker.is_some() {
            self.ui.audio.mic = None;
        }
        let origin = self.ui.mic_pending.completed(waiting);
        self.refresh_mic();
        if origin == Some(MicPending::Button)
            && muted.is_none()
            && (self.page == Some(Page::Mixer)
                || self.page == Some(Page::Settings) && self.ui.section == Section::Sound)
        {
            self.message(barlets::tr!(audio_mic_failed));
        } else if (origin == Some(MicPending::Shortcut) || muted.is_none())
            && (self.ui.notice.is_none()
                || matches!(self.ui.notice, Some(Notice::Microphone { .. })))
        {
            self.show_notice(Notice::Microphone { muted });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn microphone_registration_cannot_mistake_another_chord_or_stale_id() {
        let a = Key::from_choice(MicKey::CtrlAltM).unwrap();
        let b = Key::from_choice(MicKey::CtrlShiftM).unwrap();
        let code = |key: Key| ((u32::from(b'M') << 16) | key.modifiers) as LPARAM;
        assert!(Key::from_choice(MicKey::Off).is_none());
        for key in [a, b] {
            assert!(key.matches(key.id as usize, code(key)));
            assert!(!key.matches(key.id as usize, code(key) + (1 << 16)));
            assert!(!key.matches(1, code(key)));
        }
        assert!(!b.matches(a.id as usize, code(a)));
        assert!(!a.matches(a.id as usize, code(b)));
    }
    #[test]
    fn microphone_registration_failure_retains_the_original_key() {
        let mut current = Key::from_choice(MicKey::CtrlShiftM);
        let old = current;
        let next = Key::from_choice(MicKey::CtrlAltM);
        assert!(!replace(&mut current, next, |_| None));
        assert_eq!(current, old);
        assert!(replace(&mut current, next, Some));
        assert_eq!(current, next);
        assert!(replace(&mut current, None, |_| panic!(
            "off cannot register"
        )));
        assert!(current.is_none());
    }
}
