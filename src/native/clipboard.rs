//! Only explicit paste commands may request a bounded Unicode field.
use barlets::storage::wide;
use windows_sys::Win32::{
    Foundation::*,
    System::{DataExchange::*, Memory::*},
};
const CF_UNICODETEXT: u32 = 13;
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
pub fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

/// One explicit request. Never block the UI for a delayed clipboard renderer
/// or substitute newer contents when a second application holds it open.
pub fn hotkey_text(expected: u32, bound: usize) -> Option<String> {
    for delay_ms in [0, 8, 16, 32] {
        if delay_ms != 0 {
            std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        }
        if let Some(clipboard) = Clipboard::open(std::ptr::null_mut()) {
            if sequence() != expected || unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0
            {
                return None;
            }
            return clipboard.text(bound);
        }
    }
    None
}

fn unicode_text(slice: &[u16]) -> Option<String> {
    let n = slice.iter().position(|&w| w == 0)?;
    String::from_utf16(&slice[..n]).ok()
}

pub fn paste(hwnd: HWND, bound: usize) -> Option<String> {
    Clipboard::open(hwnd)?.text(bound)
}

impl Clipboard {
    fn text(&self, bound: usize) -> Option<String> {
        // Require the terminating NUL. Cutting off a URL can change its destination.
        unsafe {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return None;
            }
            let length = (GlobalSize(handle) / 2).min(bound);
            if length < 2 {
                return None;
            }
            let p = GlobalLock(handle).cast::<u16>();
            if p.is_null() {
                return None;
            }
            let text = unicode_text(std::slice::from_raw_parts(p, length));
            GlobalUnlock(handle);
            text
        }
    }
}
pub fn copy(hwnd: HWND, text: &str) -> bool {
    let Some(_clipboard) = Clipboard::open(hwnd) else {
        return false;
    };
    let text = wide(text);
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clipboard_text_is_bounded_and_rejects_malformed_utf16_without_partial_paste() {
        let data = wide("https://example.org/песня?id=demo");
        let text = unicode_text(&data).unwrap();
        let mut draft = barlets::download::State::default();
        assert!(draft.prefill_link(&text));
        assert_eq!(draft.link.value(), "https://example.org/песня?id=demo");
        assert!(unicode_text(&data[..data.len() - 1]).is_none());
        assert!(unicode_text(&[0xd800, 0]).is_none());
        assert!(unicode_text(&[0xdc00, 0]).is_none());
        assert!(unicode_text(&[]).is_none());
        assert_eq!(unicode_text(&[65, 0, 66]).as_deref(), Some("A"));
    }
}
