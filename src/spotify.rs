//! Explicit desktop commands. No background clipboard watch, input hooks or private API.
//! The client ID is public. Refresh and access credentials stay inside the OAuth helper.
use super::*;
use std::path::Path;
use windows_sys::Win32::{
    System::{
        DataExchange::*,
        Memory::*,
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
    UI::Shell::ShellExecuteW,
};
const CF_UNICODETEXT: u32 = 13;
const CALLBACK: &str = "http://127.0.0.1:8000/callback";
const DASHBOARD: &str = "https://developer.spotify.com/dashboard";
pub fn public_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|v| v.is_ascii_hexdigit())
}
pub fn built_in() -> Option<&'static str> {
    option_env!("BARLETS_SPOTIFY_CLIENT_ID").filter(|val| public_id(val))
}
pub fn connected() -> bool {
    storage::folder().is_ok_and(|base| base.join("spotify.dpapi").is_file())
}
pub fn dashboard(hwnd: HWND) -> bool {
    // Only the fixed Spotify developer dashboard is opened.
    unsafe {
        ShellExecuteW(
            hwnd,
            null(),
            wide(DASHBOARD).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        ) as isize
            > 32
    }
}
struct Clipboard;
impl Clipboard {
    fn open(owner: HWND) -> Option<Self> {
        if unsafe { OpenClipboard(owner) } != 0 {
            Some(Self)
        } else {
            None
        }
    }
}
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}
pub fn client_id(hwnd: HWND) -> Option<String> {
    if let Some(id) = built_in() {
        return Some(id.to_owned());
    }
    // Called exclusively by the Paste Client ID button. Read at most 40 UTF-16 code units.
    let _clipboard = Clipboard::open(hwnd)?;
    unsafe {
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            return None;
        }
        let length = (GlobalSize(handle) / 2).min(40);
        if length < 33 {
            return None;
        }
        let p = GlobalLock(handle).cast::<u16>();
        if p.is_null() {
            return None;
        }
        let slice = std::slice::from_raw_parts(p, length);
        let id = slice
            .iter()
            .position(|&w| w == 0)
            .and_then(|n| String::from_utf16(&slice[..n]).ok());
        GlobalUnlock(handle);
        let id = id?;
        public_id(id.trim()).then(|| id.trim().to_owned())
    }
}
pub fn copy_callback(hwnd: HWND) -> bool {
    let Some(_clipboard) = Clipboard::open(hwnd) else {
        return false;
    };
    let text = wide(CALLBACK);
    // Windows takes ownership only after successful SetClipboardData.
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if mem.is_null() {
            return false;
        }
        let p = GlobalLock(mem).cast::<u16>();
        if p.is_null() {
            GlobalFree(mem);
            return false;
        }
        std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
        GlobalUnlock(mem);
        if EmptyClipboard() == 0 || SetClipboardData(CF_UNICODETEXT, mem).is_null() {
            GlobalFree(mem);
            return false;
        }
        true
    }
}
fn spotify_path(path: &Path) -> bool {
    let Some(local) = std::env::var_os("APPDATA") else {
        return false;
    };
    let classic = Path::new(&local).join("Spotify/Spotify.exe");
    if path == classic {
        return true;
    }
    let Some(base) = std::env::var_os("ProgramFiles") else {
        return false;
    };
    let Some(dir) = path.parent() else {
        return false;
    };
    if path
        .file_name()
        .is_none_or(|n| !n.eq_ignore_ascii_case("Spotify.exe"))
    {
        return false;
    }
    dir.parent() == Some(Path::new(&base).join("WindowsApps").as_path())
        && dir.file_name().and_then(|v| v.to_str()).is_some_and(|s| {
            s.starts_with("SpotifyAB.SpotifyMusic_") && s.ends_with("__zpdnekdrzrea0")
        })
}
fn verify_client(window: HWND) -> bool {
    // Query only the image path. No access to the process address space, titles or playlists.
    unsafe {
        let mut pid = 0;
        if GetWindowThreadProcessId(window, &mut pid) == 0 || pid == 0 {
            return false;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut path = [0u16; 1024];
        let mut count = path.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut count) != 0;
        CloseHandle(h);
        ok && String::from_utf16(&path[..count as usize]).is_ok_and(|v| spotify_path(Path::new(&v)))
    }
}
fn desktop() -> Option<HWND> {
    // Fail closed on ambiguous windows. Never take the first browser with a matching title.
    let mut found = None;
    for class in ["Chrome_WidgetWin_1", "Chrome_WidgetWin_0"] {
        let name = wide(class);
        let mut w = null_mut();
        loop {
            w = unsafe { FindWindowExW(null_mut(), w, name.as_ptr(), null()) };
            if w.is_null() {
                break;
            }
            if unsafe { IsWindowVisible(w) } == 0 || !verify_client(w) {
                continue;
            }
            if found.replace(w).is_some() {
                return None;
            }
        }
    }
    found
}
fn idle_modifiers() -> bool {
    [VK_SHIFT, VK_MENU, VK_CONTROL, VK_LWIN, VK_RWIN, VK_B]
        .into_iter()
        .all(|key| unsafe { GetAsyncKeyState(key as i32) >= 0 })
}
fn chord() -> [INPUT; 6] {
    [
        (VK_MENU, 0),
        (VK_SHIFT, 0),
        (VK_B, 0),
        (VK_B, KEYEVENTF_KEYUP),
        (VK_SHIFT, KEYEVENTF_KEYUP),
        (VK_MENU, KEYEVENTF_KEYUP),
    ]
    .map(|(key, action)| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: action,
                ..Default::default()
            },
        },
    })
}
/// This is Spotify's *toggle* command. It never asserts that the track was saved.
/// It runs only if explicitly chosen or if the user opted into this specific shortcut.
pub fn desktop_toggle() -> Result<(), &'static str> {
    let target = desktop().ok_or("Откройте приложение Spotify на этом ПК")?;
    if !idle_modifiers() {
        return Err("Отпустите клавиши и повторите");
    }
    let keys = chord();
    unsafe {
        if IsIconic(target) != 0 {
            ShowWindowAsync(target, SW_RESTORE);
        }
        if GetForegroundWindow() != target && SetForegroundWindow(target) == 0 {
            return Err("Откройте Spotify и повторите");
        }
        // Never inject a chord into a different foreground window. Windows serializes
        // all six events in one call. Do not retry if the operation is incomplete.
        if !verify_client(target)
            || !idle_modifiers()
            || IsIconic(target) != 0
            || GetForegroundWindow() != target
        {
            return Err("В Spotify нажмите Alt + Shift + B");
        }
        if SendInput(keys.len() as u32, keys.as_ptr(), size_of::<INPUT>() as i32)
            != keys.len() as u32
        {
            return Err("Spotify не принял сочетание клавиш");
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accept_only_a_public_id_shape() {
        assert!(public_id("1234567890abcdef1234567890abcdef"));
        for text in [
            "",
            "xyz",
            "abc def",
            "https://example.com",
            "1234567890abcdef1234567890abcdef!",
        ] {
            assert!(!public_id(text))
        }
    }
    #[test]
    fn matching_does_not_trust_a_window_name() {
        assert!(!spotify_path(Path::new("C:/tmp/Spotify.exe")));
        assert!(!spotify_path(Path::new("Spotify.exe")));
    }
    #[test]
    fn chord_has_exactly_three_balanced_keys_and_no_extra_steps() {
        let keys = chord();
        for (i, key) in [VK_MENU, VK_SHIFT, VK_B].into_iter().enumerate() {
            // All INPUTs were initialized as KEYBDINPUT by chord().
            unsafe {
                assert_eq!(keys[i].Anonymous.ki.wVk, key);
                assert_eq!(keys[i].Anonymous.ki.dwFlags, 0);
                assert_eq!(keys[5 - i].Anonymous.ki.wVk, key);
                assert_eq!(keys[5 - i].Anonymous.ki.dwFlags, KEYEVENTF_KEYUP);
            }
        }
    }
    #[test]
    #[ignore = "requires one open Spotify desktop client; does not activate or control it"]
    fn check_desktop_target() {
        let w = desktop().expect("unambiguous official Spotify window");
        assert!(verify_client(w));
    }
}
