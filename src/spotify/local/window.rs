//! The Chromium accessibility tree can keep its pre-click state indefinitely
//! while Spotify is minimized. Only wake it for a user request, never a scan.
use super::{Outcome, Reader, Request, Task};
use std::time::{Duration, Instant};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
        WindowsAndMessaging::{
            GetForegroundWindow, GetWindowPlacement, IsIconic, IsWindowVisible, SW_SHOWMINNOACTIVE,
            SW_SHOWNOACTIVATE, SetWindowPlacement, ShowWindowAsync, WINDOWPLACEMENT,
            WPF_ASYNCWINDOWPLACEMENT,
        },
    },
};

fn should_restore(task: Task, minimized: bool) -> bool {
    minimized && matches!(task, Task::Set(_) | Task::Inspect)
}

fn may_minimize(unchanged: bool, active: bool, before: Option<u32>, now: Option<u32>) -> bool {
    unchanged && (!active || (before.is_some() && before == now))
}

// Only compare activity timestamps. Never read which keys were pressed.
fn last_input() -> Option<u32> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    (unsafe { GetLastInputInfo(&mut info) } != 0).then_some(info.dwTime)
}

fn placement(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut pos = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    (unsafe { GetWindowPlacement(hwnd, &mut pos) } != 0).then_some(pos)
}

pub(super) struct Restored<'a> {
    client: &'a Reader,
    original: WINDOWPLACEMENT,
    input: Option<u32>,
}

pub(super) fn prepare<'a>(
    client: &'a Reader,
    request: &Request,
) -> Result<Option<Restored<'a>>, Outcome> {
    let hwnd = client.hwnd as HWND;
    if !should_restore(request.task, unsafe { IsIconic(hwnd) } != 0) {
        return Ok(None);
    }
    let original = placement(hwnd).ok_or(Outcome::Unavailable)?;
    if !client.valid()
        || !request.gate.current(request.id)
        || unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) == 0 }
    {
        return Err(Outcome::Cancelled);
    }
    let input = last_input();
    if unsafe { ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE) } == 0 {
        return Err(Outcome::Unavailable);
    }
    let restore = Restored {
        client,
        original,
        input,
    };
    // This runs on the short-lived UIA worker. Allow one animation and a
    // renderer update before matching the current song and its button.
    let start = Instant::now();
    while unsafe { IsIconic(hwnd) } != 0 {
        if start.elapsed() >= Duration::from_millis(450) {
            return Err(Outcome::Unavailable);
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    std::thread::sleep(Duration::from_millis(210));
    if !client.valid()
        || !request.gate.current(request.id)
        || unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 }
    {
        return Err(Outcome::Cancelled);
    }
    Ok(Some(restore))
}

impl Drop for Restored<'_> {
    fn drop(&mut self) {
        let hwnd = self.client.hwnd as HWND;
        if !self.client.valid() || unsafe { IsWindowVisible(hwnd) == 0 } {
            return;
        }
        let Some(now) = placement(hwnd) else { return };
        let a = self.original.rcNormalPosition;
        let b = now.rcNormalPosition;
        let same = (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom);
        let active = unsafe { GetForegroundWindow() == hwnd };
        if may_minimize(same, active, self.input, last_input()) {
            self.original.showCmd = SW_SHOWMINNOACTIVE as u32;
            self.original.flags |= WPF_ASYNCWINDOWPLACEMENT;
            unsafe {
                SetWindowPlacement(hwnd, &self.original);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_user_action_can_wake_a_minimized_client() {
        for task in [Task::Set(false), Task::Set(true), Task::Inspect] {
            assert!(should_restore(task, true));
            assert!(!should_restore(task, false));
        }
        for task in [
            Task::Read,
            Task::AfterKey {
                before: Some(false),
                window: 7,
            },
        ] {
            assert!(!should_restore(task, true));
        }
    }

    #[test]
    fn leave_user_owned_or_replaced_windows_alone() {
        assert!(may_minimize(true, false, Some(10), Some(11)));
        assert!(may_minimize(true, true, Some(10), Some(10)));
        assert!(!may_minimize(true, true, Some(10), Some(11)));
        assert!(!may_minimize(true, true, None, None));
        assert!(!may_minimize(false, false, Some(10), Some(10)));
        assert!(!may_minimize(false, true, Some(10), Some(10)));
    }
}
