//! A single opt-in WM_HOTKEY registration. No keyboard hook, media session,
//! or persistent Core Audio worker is needed for system-wide microphone mute.
use super::*;
use barlets::{notice::Notice, shortcut::MicKey};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    vk: u32,
    modifiers: u32,
}
impl Key {
    fn from_choice(choice: MicKey) -> Option<Self> {
        let (ctrl, alt, shift, key) = choice.parts()?;
        let modifiers = (u32::from(ctrl) * MOD_CONTROL)
            | (u32::from(alt) * MOD_ALT)
            | (u32::from(shift) * MOD_SHIFT);
        Some(Self {
            vk: u32::from(key),
            modifiers,
        })
    }
    fn matches(self, id: i32, w: WPARAM, l: LPARAM) -> bool {
        w == id as usize
            && (l & !(MOD_NOREPEAT as LPARAM)) == ((self.vk << 16) | self.modifiers) as LPARAM
    }
}

fn next_id() -> i32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    // Stay in the application's 0..=0xbfff range. A fresh ID rejects queued
    // events even when the previous chord is cleared and then re-selected.
    static SERIAL: AtomicU32 = AtomicU32::new(0);
    0x1000 + (SERIAL.fetch_add(1, Ordering::Relaxed) % 0x8000) as i32
}

pub(super) struct Registration {
    hwnd: HWND,
    id: i32,
    key: Key,
}
impl Drop for Registration {
    fn drop(&mut self) {
        // Owned by the UI thread, released before the message window is destroyed.
        unsafe {
            UnregisterHotKey(self.hwnd, self.id);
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
            let id = next_id();
            // MOD_NOREPEAT makes a held chord a single action.
            let ok = unsafe { RegisterHotKey(hwnd, id, key.modifiers | MOD_NOREPEAT, key.vk) };
            (ok != 0).then(|| Registration { hwnd, id, key })
        })
    }

    pub(crate) fn mic_key_event(&mut self, w: WPARAM, l: LPARAM) {
        if self.mode.isolated()
            || !self
                .controls
                .key
                .as_ref()
                .is_some_and(|reg| reg.key.matches(reg.id, w, l))
        {
            return;
        }
        // An already registered chord goes to WM_HOTKEY instead of WM_KEYDOWN.
        // Accepting the current assignment must never toggle the microphone.
        if self.ui.recording_mic {
            self.ui.recording_mic = false;
            self.ui.status.clear();
            self.fly.repaint();
            return;
        }
        if self.ui.recording_shortcut {
            self.message(barlets::tr!(audio_key_reserved));
            return;
        }
        if self.ui.mic_busy() || !self.ui.mic_pending.begin(MicPending::Shortcut) {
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
        assert!(Key::from_choice(MicKey::Off).is_none());
        for (choice, code) in [
            (MicKey::CtrlAltM, 0x004d_0003),
            (MicKey::CtrlShiftM, 0x004d_0006),
            (
                MicKey::from_parts(false, false, false, VK_F8).unwrap(),
                0x0077_0000,
            ),
            (
                MicKey::from_parts(true, true, true, VK_K).unwrap(),
                0x004b_0007,
            ),
        ] {
            let key = Key::from_choice(choice).unwrap();
            let old = next_id();
            let id = next_id();
            assert!((0..=0xbfff).contains(&id));
            assert!(key.matches(id, id as usize, code));
            assert!(key.matches(id, id as usize, code | MOD_NOREPEAT as LPARAM));
            assert!(!key.matches(id, id as usize, code ^ (1 << 16)));
            assert!(!key.matches(id, id as usize, code ^ 1));
            assert!(!key.matches(id, old as usize, code));
        }
    }
    #[test]
    fn microphone_registration_failure_retains_the_original_key() {
        let mut current = Key::from_choice(MicKey::CtrlShiftM);
        let old = current;
        let next = Key::from_choice(MicKey::from_parts(true, false, false, VK_F9).unwrap());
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
