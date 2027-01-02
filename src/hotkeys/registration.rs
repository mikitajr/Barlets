//! Registration lifetime and WM_HOTKEY validation. The owner window belongs
//! to the UI thread and remains alive until the registry has been dropped.
use barlets::shortcut::{Hotkey, HotkeyAction as Target};
use windows_sys::Win32::{Foundation::*, UI::Input::KeyboardAndMouse::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    vk: u32,
    modifiers: u32,
}
impl Key {
    fn from_choice(choice: Hotkey) -> Option<Self> {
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

struct Registration {
    hwnd: HWND,
    id: i32,
    key: Key,
}
impl Drop for Registration {
    fn drop(&mut self) {
        // Owned by the UI thread, released before the message window is destroyed.
        if !self.hwnd.is_null() {
            unsafe {
                UnregisterHotKey(self.hwnd, self.id);
            }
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

#[derive(Default)]
pub(crate) struct Registrations([Option<Registration>; Target::ALL.len()]);

impl Registrations {
    pub(super) fn lookup(&self, w: WPARAM, l: LPARAM) -> Option<Target> {
        Target::ALL.into_iter().find(|&action| {
            self.0[action as usize]
                .as_ref()
                .is_some_and(|r| r.key.matches(r.id, w, l))
        })
    }

    pub(super) fn set(&mut self, hwnd: HWND, action: Target, choice: Hotkey) -> bool {
        let key = Key::from_choice(choice);
        // Enforce one owner even for isolated dispatch, without relying on
        // Win32 to reject a duplicate chord after settings are restored.
        if key.is_some()
            && Target::ALL.into_iter().any(|other| {
                other != action && self.0[other as usize].as_ref().map(|r| r.key) == key
            })
        {
            return false;
        }
        let reg = &mut self.0[action as usize];
        if reg.as_ref().map(|r| r.key) == key {
            return true;
        }
        replace(reg, key, |key| {
            let id = next_id();
            // The isolated renderer uses private dispatch only. Never register
            // thread or machine-wide keys on behalf of a demo window.
            let ok = hwnd.is_null()
                || unsafe { RegisterHotKey(hwnd, id, key.modifiers | MOD_NOREPEAT, key.vk) != 0 };
            ok.then(|| Registration { hwnd, id, key })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;
    #[test]
    fn registration_ids_route_exactly_one_action_and_expire_on_rebind() {
        let mut keys = Registrations::default();
        for (i, action) in Target::ALL.into_iter().enumerate() {
            let code = VK_F1 + i as u16 + u16::from(i >= 11);
            let key = Hotkey::from_parts(false, false, false, code).unwrap();
            assert!(keys.set(null_mut(), action, key));
            let id = keys.0[action as usize].as_ref().unwrap().id as usize;
            let l = isize::from(code as i16) << 16;
            assert_eq!(keys.lookup(id, l), Some(action));
            assert_eq!(keys.lookup(id, l ^ 1), None);
            assert!(keys.set(null_mut(), action, key));
            assert_eq!(keys.lookup(id, l), Some(action));
            assert!(keys.set(null_mut(), action, Hotkey::Off));
            assert_eq!(keys.lookup(id, l), None);
            assert!(keys.set(null_mut(), action, key));
            assert_eq!(keys.lookup(id, l), None);
        }
        assert_eq!(keys.0.iter().flatten().count(), Target::ALL.len());
    }

    #[test]
    fn registration_cannot_mistake_another_chord_or_stale_id() {
        assert!(Key::from_choice(Hotkey::Off).is_none());
        for (choice, code) in [
            (Hotkey::CtrlAltM, 0x004d_0003),
            (Hotkey::CtrlShiftM, 0x004d_0006),
            (
                Hotkey::from_parts(false, false, false, VK_F8).unwrap(),
                0x0077_0000,
            ),
            (
                Hotkey::from_parts(true, true, true, VK_K).unwrap(),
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
    fn registration_failure_retains_the_original_key() {
        let mut current = Key::from_choice(Hotkey::CtrlShiftM);
        let old = current;
        let next = Key::from_choice(Hotkey::from_parts(true, false, false, VK_F9).unwrap());
        assert!(!replace(&mut current, next, |_| None));
        assert_eq!(current, old);
        assert!(replace(&mut current, next, Some));
        assert_eq!(current, next);
        assert!(replace(&mut current, None, |_| panic!(
            "off cannot register"
        )));
        assert!(current.is_none());
    }

    #[test]
    fn all_commands_start_unregistered() {
        let keys = Registrations::default();
        assert_eq!(keys.0.len(), Target::ALL.len());
        assert!(keys.0.iter().all(Option::is_none));
        assert_eq!(keys.lookup(0x1000, 0), None);
    }

    #[test]
    fn duplicate_chords_are_rejected_without_displacing_a_registration() {
        let mut keys = Registrations::default();
        for target in [
            Target::Brightness,
            Target::Timers,
            Target::System,
            Target::NextProfile,
        ] {
            let own = Hotkey::from_parts(false, false, false, VK_F13).unwrap();
            assert!(keys.set(null_mut(), Target::Microphone, Hotkey::CtrlAltM));
            assert!(keys.set(null_mut(), target, own));
            let original = keys.0[target as usize].as_ref().unwrap().id;
            assert!(!keys.set(null_mut(), target, Hotkey::CtrlAltM));
            assert_eq!(keys.0[target as usize].as_ref().unwrap().id, original);
            assert_eq!(
                keys.lookup(original as usize, (VK_F13 as isize) << 16),
                Some(target)
            );
            assert!(keys.set(null_mut(), Target::Microphone, Hotkey::Off));
            assert!(keys.set(null_mut(), target, Hotkey::CtrlAltM));
            assert_eq!(
                keys.lookup(original as usize, (VK_F13 as isize) << 16),
                None
            );
            assert!(keys.set(null_mut(), target, Hotkey::Off));
        }
    }
}
