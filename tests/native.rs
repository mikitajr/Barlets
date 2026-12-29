//! Windows interactive desktop. Messages are sent only to windows of our isolated demo process.
use barlets::{canvas::px, storage::wide};
use std::{
    process::{Child, Command},
    ptr::null,
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};
struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn wait(check: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(4);
    while !check() {
        assert!(Instant::now() < end, "expected native window state");
        sleep(Duration::from_millis(25))
    }
}
fn find(name: &str, child: &Child) -> HWND {
    let mut hwnd: HWND = std::ptr::null_mut();
    let end = Instant::now() + Duration::from_secs(3);
    while hwnd.is_null() && Instant::now() < end {
        // Windows are labelled with an isolated class and PID checked before use.
        hwnd = unsafe { FindWindowW(wide(name).as_ptr(), null()) };
        sleep(Duration::from_millis(30));
    }
    assert!(!hwnd.is_null(), "missing {name}");
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    assert_eq!(pid, child.id());
    hwnd
}
fn rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut rect);
    }
    rect
}
fn send(hwnd: HWND, msg: u32, w: usize, l: isize) {
    unsafe {
        PostMessageW(hwnd, msg, w, l);
    }
}
fn click(hwnd: HWND, x: i32, y: i32) {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let l = (px(x, dpi) | (px(y, dpi) << 16)) as isize;
    send(hwnd, WM_LBUTTONDOWN, 1, l);
    send(hwnd, WM_LBUTTONUP, 0, l);
}
#[test]
#[ignore = "temporarily displays synthetic windows in this Windows desktop"]
fn native_clicks_anchor_the_flyout_and_release_resources() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut owned = Owned(
        Command::new(env!("CARGO_BIN_EXE_barlets"))
            .arg("--smoke")
            .spawn()
            .unwrap(),
    );
    let strip = find("Barlets.Smoke.v1", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| unsafe { IsWindowVisible(strip) != 0 });
    let visible = || unsafe { IsWindowVisible(fly) != 0 };
    let height = || rect(fly).bottom - rect(fly).top;
    let scale = |v| px(v, unsafe { GetDpiForWindow(fly) });
    click(strip, 144, 20);
    wait(|| visible() && height() == scale(424));
    assert!(rect(fly).bottom <= rect(strip).top);
    send(fly, WM_KEYDOWN, 27, 0);
    wait(|| !visible());
    click(strip, 312, 18);
    wait(|| visible() && height() == scale(354));
    click(fly, 313, 28);
    wait(|| height() == scale(510));
    let before = rect(strip).right - rect(strip).left;
    click(fly, 334, 209);
    wait(|| rect(strip).right - rect(strip).left < before);
    click(fly, 334, 209);
    wait(|| rect(strip).right - rect(strip).left == before);
    click(fly, 300, 82);
    send(fly, WM_KEYDOWN, 27, 0);
    wait(|| !visible());
    for _ in 0..10 {
        click(strip, 63, 18);
        wait(|| visible() && height() == scale(330));
        send(fly, WM_KEYDOWN, 27, 0);
        wait(|| !visible());
    }
    send(strip, WM_CLOSE, 0, 0);
    let end = Instant::now() + Duration::from_secs(5);
    while owned.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end);
        sleep(Duration::from_millis(20));
    }
    assert!(owned.0.wait().unwrap().success());
}
