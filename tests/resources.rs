use barlets::storage::wide;
use windows_sys::Win32::UI::{Shell::ExtractIconExW, WindowsAndMessaging::DestroyIcon};
#[test]
fn application_supplies_its_own_large_and_small_windows_icons() {
    let path = wide(env!("CARGO_BIN_EXE_barlets"));
    let mut large = std::ptr::null_mut();
    let mut small = std::ptr::null_mut();
    // Both output buffers hold one caller-owned HICON.
    unsafe {
        let n = ExtractIconExW(path.as_ptr(), 0, &mut large, &mut small, 1);
        assert!(n > 0 && n != u32::MAX);
        assert!(!small.is_null() && !large.is_null());
        DestroyIcon(small);
        DestroyIcon(large);
    }
}
