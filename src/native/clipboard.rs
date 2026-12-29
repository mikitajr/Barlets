//! Only explicit paste commands may request a short Unicode field on the UI thread.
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
pub fn paste(hwnd: HWND, bound: usize) -> Option<String> {
    // Read a bounded UTF-16 field only on explicit paste. Reject missing NULs instead of truncating IDs.
    let _clipboard = Clipboard::open(hwnd)?;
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
        let slice = std::slice::from_raw_parts(p, length);
        let id = slice
            .iter()
            .position(|&w| w == 0)
            .and_then(|n| String::from_utf16(&slice[..n]).ok());
        GlobalUnlock(handle);
        id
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
