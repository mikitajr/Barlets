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
#[track_caller]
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
        hwnd = unsafe {
            if name.ends_with("Metrics")
                || name.ends_with("Player")
                || name.ends_with("Battery")
                || name.ends_with("Speed")
                || name.ends_with("Mixer")
                || name.ends_with("Microphone")
            {
                let shell = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
                FindWindowExW(shell, std::ptr::null_mut(), wide(name).as_ptr(), null())
            } else {
                FindWindowW(wide(name).as_ptr(), null())
            }
        };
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
    let control = find("Barlets.Smoke.v1", &owned.0);
    let strip = find("Barlets.Smoke.v1.Metrics", &owned.0);
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    let shell = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) };
    let bar = rect(shell);
    for hwnd in [player, strip, battery] {
        wait(|| unsafe { IsWindowVisible(hwnd) != 0 });
        assert_eq!(unsafe { GetAncestor(hwnd, GA_PARENT) }, shell);
        assert_ne!(
            unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_CHILD,
            0
        );
        let r = rect(hwnd);
        assert!(r.top >= bar.top && r.bottom <= bar.bottom);
    }
    assert!(rect(player).right <= rect(strip).left);
    sleep(Duration::from_millis(200));
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| unsafe { IsWindowVisible(strip) != 0 });
    let visible = || unsafe { IsWindowVisible(fly) != 0 };
    let height = || rect(fly).bottom - rect(fly).top;
    let scale = |v| px(v, unsafe { GetDpiForWindow(fly) });
    // The test simulates a held left button. The cursor on the real desktop stays put.
    let delta = |x: i32| (x as u16 as usize | ((scale(18) as usize) << 16)) as isize;
    let origin = rect(strip).left;
    assert!((origin - rect(player).right - scale(4)).abs() <= 1);
    let old_top = rect(strip).top;
    let old_battery = rect(battery).left;
    send(strip, WM_LBUTTONDOWN, 1, delta(scale(18)));
    send(strip, WM_MOUSEMOVE, 1, delta(scale(92)));
    wait(|| rect(strip).left > origin + scale(40));
    let moved = rect(strip).left;
    send(strip, WM_LBUTTONUP, 0, delta(scale(18)));
    sleep(Duration::from_millis(120));
    assert!(!visible());
    assert_eq!(rect(strip).left, moved);
    assert_eq!(rect(strip).top, old_top);
    assert_eq!(rect(battery).left, old_battery);
    send(strip, WM_LBUTTONDOWN, 1, delta(scale(18)));
    send(strip, WM_MOUSEMOVE, 1, delta(origin - moved + scale(20)));
    wait(|| rect(strip).left == origin);
    send(strip, WM_LBUTTONUP, 0, delta(scale(18)));
    sleep(Duration::from_millis(70));
    assert!(!visible());
    click(strip, 47, 20);
    wait(|| visible() && height() == scale(438));
    assert!(rect(fly).bottom <= rect(strip).top);
    click(fly, 204, 20);
    click(fly, 204, 20);
    click(fly, 334, 22);
    wait(|| visible() && height() == scale(536));
    let tab = |section: barlets::view::Section| {
        click(fly, 100, 92 + 42 * section as i32);
        sleep(Duration::from_millis(125));
        assert!(visible() && height() == scale(536));
    };
    use barlets::view::Section;
    tab(Section::App);
    // Isolated input may explore update options, never execute a network helper.
    click(fly, 666, 222);
    click(fly, 666, 222);
    click(fly, 605, 268);
    click(fly, 572, 34);
    assert!(visible() && height() == scale(536));
    tab(Section::Alerts);
    click(fly, 447, 150);
    click(fly, 570, 34);
    let toast = find("Barlets.Smoke.v1.Notification", &owned.0);
    wait(|| unsafe { IsWindowVisible(toast) != 0 });
    assert_ne!(
        unsafe { GetWindowLongW(toast, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE,
        0
    );
    assert_ne!(unsafe { GetForegroundWindow() }, toast);
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    assert_ne!(
        unsafe {
            GetMonitorInfoW(
                MonitorFromWindow(shell, MONITOR_DEFAULTTONEAREST),
                &mut info,
            )
        },
        0
    );
    let work = info.rcWork;
    for (x, y, right, bottom) in [
        (470, 276, false, false),
        (617, 277, true, false),
        (474, 328, false, true),
        (616, 328, true, true),
    ] {
        click(fly, x, y);
        wait(|| {
            let area = rect(toast);
            let dx = if right {
                work.right - area.right
            } else {
                area.left - work.left
            };
            let dy = if bottom {
                work.bottom - area.bottom
            } else {
                area.top - work.top
            };
            dx == scale(16) && dy == scale(16)
        });
        assert!(visible());
    }
    click(toast, 303, 22);
    wait(|| unsafe { IsWindowVisible(toast) == 0 });
    assert!(visible());
    click(fly, 570, 34);
    wait(|| unsafe { IsWindowVisible(toast) != 0 });
    let until = Instant::now() + Duration::from_secs(7);
    while unsafe { IsWindowVisible(toast) != 0 } {
        assert!(Instant::now() < until, "preview dismissed on its deadline");
        sleep(Duration::from_millis(40));
    }
    assert!(visible());
    tab(Section::Devices);
    // Edit only the isolated draft, cancel with Escape, then reopen and commit via Enter.
    click(fly, 610, 219);
    sleep(Duration::from_millis(100));
    for v in "Временное".encode_utf16() {
        send(fly, WM_CHAR, v as usize, 0);
    }
    send(fly, WM_KEYDOWN, 27, 0);
    sleep(Duration::from_millis(100));
    assert!(visible() && height() == scale(536));
    click(fly, 610, 219);
    sleep(Duration::from_millis(100));
    click(fly, 447, 372);
    click(fly, 652, 418);
    click(fly, 325, 322);
    for v in "Гарнитура".encode_utf16() {
        send(fly, WM_CHAR, v as usize, 0);
    }
    send(fly, WM_KEYDOWN, 13, 0);
    sleep(Duration::from_millis(120));
    // With the headset now first, switching off its row leaves one wireless mouse.
    let battery_width = || rect(battery).right - rect(battery).left;
    assert_eq!(battery_width(), scale(84));
    click(fly, 664, 139);
    wait(|| battery_width() == scale(42));
    click(fly, 664, 139);
    wait(|| battery_width() == scale(84));
    tab(Section::Player);
    // The local editor must cancel on Escape without closing the panel or invoking Spotify.
    click(fly, 590, 477);
    wait(|| visible() && height() == scale(492));
    click(fly, 178, 109);
    send(fly, WM_KEYDOWN, 27, 0);
    sleep(Duration::from_millis(100));
    assert!(visible() && height() == scale(492));
    click(fly, 24, 25);
    wait(|| visible() && height() == scale(536));
    tab(Section::Limits);
    let width = || rect(strip).right - rect(strip).left;
    let original = width();
    click(fly, 655, 486);
    wait(|| width() == scale(140));
    click(fly, 655, 486);
    wait(|| width() == original);
    let fixed = rect(fly).left;
    click(fly, 540, 141);
    tab(Section::General);
    click(fly, 408, 135);
    sleep(Duration::from_millis(100));
    assert_eq!(rect(fly).left, fixed);
    send(fly, WM_KEYDOWN, 27, 0);
    wait(|| !visible());
    click(strip, 32, 14);
    wait(|| visible() && height() == scale(438));
    send(fly, WM_KEYDOWN, 27, 0);
    wait(|| !visible());
    click(player, 86, 18);
    wait(|| visible() && height() == scale(308));
    // The preview changes on drag. Only release issues a seek, in the mock session.
    let at = |x: i32| (scale(x) as u16 as usize | ((scale(143) as usize) << 16)) as isize;
    send(fly, WM_LBUTTONDOWN, 1, at(100));
    send(fly, WM_MOUSEMOVE, 1, at(234));
    send(fly, WM_LBUTTONUP, 0, at(193));
    send(fly, WM_KEYDOWN, 37, 0);
    click(fly, 300, 26);
    wait(|| height() == scale(536));
    tab(Section::Limits);
    click(fly, 658, 97);
    wait(|| unsafe { IsWindowVisible(strip) == 0 });
    click(fly, 658, 97);
    wait(|| unsafe { IsWindowVisible(strip) != 0 });
    // All optional strips use the same Explorer child-window path. The synthetic
    // audio controls do not touch the user's output, mic or application sessions.
    tab(Section::Network);
    click(fly, 660, 100);
    tab(Section::Sound);
    click(fly, 662, 103);
    click(fly, 662, 395);
    let speed = find("Barlets.Smoke.v1.Speed", &owned.0);
    let mixer = find("Barlets.Smoke.v1.Mixer", &owned.0);
    let mic = find("Barlets.Smoke.v1.Microphone", &owned.0);
    for hwnd in [speed, mixer, mic] {
        wait(|| unsafe { IsWindowVisible(hwnd) != 0 });
        assert_eq!(unsafe { GetAncestor(hwnd, GA_PARENT) }, shell);
    }
    send(fly, WM_KEYDOWN, 27, 0);
    wait(|| !visible());
    // Mute twice in the demo. These changes do not leave the synthetic snapshot.
    click(mic, 16, 19);
    click(mic, 16, 19);
    sleep(Duration::from_millis(120));
    assert!(!visible());
    click(speed, 17, 20);
    wait(|| visible() && height() == scale(451));
    send(fly, WM_KEYDOWN, 27, 0);
    wait(|| !visible());
    click(mixer, 17, 20);
    wait(|| visible() && height() == scale(458));
    let point = |x: i32| (scale(x) as u16 as usize | ((scale(237) as usize) << 16)) as isize;
    send(fly, WM_LBUTTONDOWN, 1, point(100));
    send(fly, WM_MOUSEMOVE, 1, point(300));
    send(fly, WM_LBUTTONUP, 0, point(244));
    send(fly, WM_KEYDOWN, 39, 0);
    click(fly, 37, 226);
    click(fly, 292, 22);
    wait(|| visible() && height() == scale(536));
    click(fly, 127, 446);
    send(fly, WM_KEYDOWN, 27, 0);
    wait(|| !visible());
    // Explorer and other non-activating surfaces can take application activation even
    // when the popup receives no mouse messages at all. Exercise both close paths.
    click(battery, 20, 20);
    wait(|| visible() && height() == scale(344));
    send(fly, WM_ACTIVATEAPP, 0, 0);
    wait(|| !visible());
    click(battery, 20, 20);
    wait(visible);
    click(battery, 20, 20);
    wait(|| !visible());
    for _ in 0..10 {
        click(battery, 35, 18);
        wait(|| visible() && height() == scale(344));
        send(fly, WM_KEYDOWN, 27, 0);
        wait(|| !visible());
    }
    send(control, WM_CLOSE, 0, 0);
    let end = Instant::now() + Duration::from_secs(5);
    while owned.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end);
        sleep(Duration::from_millis(20));
    }
    assert!(owned.0.wait().unwrap().success());
}

#[test]
#[ignore = "opt-in single quick transfer to speed.cloudflare.com, up to 12 MB"]
fn one_quick_test_from_the_button() {
    // All ignored offline tests can still safely be run together. Networking needs
    // an explicit second opt-in and a desktop where no ordinary instance exists.
    if std::env::var("BARLETS_BUTTON_TEST").as_deref() != Ok("once") {
        eprintln!("No network request. Set BARLETS_BUTTON_TEST=once to exercise the button.");
        return;
    }
    let class = barlets::storage::CLASS;
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        assert!(
            FindWindowW(wide(class).as_ptr(), null()).is_null(),
            "exit the normal app first"
        );
    }
    let base = std::env::current_dir()
        .unwrap()
        .join(format!("target/transfer-{}", std::process::id()));
    std::fs::create_dir(&base).unwrap();
    let data = base.join("Barlets");
    std::fs::create_dir(&data).unwrap();
    let prefs = data.join("settings.json");
    std::fs::write(&prefs,br#"{"media":false,"ai":false,"battery":false,"speed":true,"tray_only":true,"extended":false}"#).unwrap();
    let mut owned = Owned(
        Command::new(env!("CARGO_BIN_EXE_barlets"))
            .arg("--speed")
            .env("LOCALAPPDATA", &base)
            .spawn()
            .unwrap(),
    );
    let control = find(class, &owned.0);
    let fly = find(&format!("{class}.Flyout"), &owned.0);
    wait(|| unsafe { IsWindowVisible(fly) != 0 });
    sleep(Duration::from_millis(650));
    let file = data.join("speed.json");
    assert!(!file.exists());
    assert!(unsafe { IsWindowVisible(fly) != 0 });
    click(fly, 170, 270);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(49) && !file.exists() {
        sleep(Duration::from_millis(100));
    }
    send(control, WM_CLOSE, 0, 0);
    let cleanup = Instant::now();
    while owned.0.try_wait().unwrap().is_none() {
        assert!(cleanup.elapsed() < Duration::from_secs(3));
        sleep(Duration::from_millis(35));
    }
    let rows = std::fs::read(&file).ok();
    for path in [&file, &prefs] {
        if path.is_file() {
            std::fs::remove_file(path).unwrap();
        }
    }
    std::fs::remove_dir(&data).unwrap();
    std::fs::remove_dir(&base).unwrap();
    let bytes = rows.expect("quick test did not return a result");
    let values: Vec<barlets::speed::Reading> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(values.len(), 1);
    let report = values[0].report;
    assert!(report.plausible() && report.bytes <= 12_000_000);
    eprintln!(
        "one result in {:.2}s, down {:.1} Mbps, up {:.1} Mbps, latency {:.1} ms, jitter {:.1} ms, payload {} B",
        start.elapsed().as_secs_f64(),
        report.down_mbps,
        report.up_mbps,
        report.latency_ms,
        report.jitter_ms,
        report.bytes
    );
}

#[test]
#[ignore = "temporarily uses the real local devices with isolated settings"]
fn resume_and_replug_schedule_one_device_read_per_burst() {
    use std::{io::Read, process::Stdio};
    // Simulate notifications only for the test window. No system power, device,
    // settings or radio state changes, and no refresh of external accounts.
    let mut owned = Owned(
        Command::new(env!("CARGO_BIN_EXE_barlets"))
            .args(["--sample", "live", "50"])
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let control = find(&format!("Barlets.Sample.{}", owned.0.id()), &owned.0);
    sleep(Duration::from_secs(2));
    for _ in 0..4 {
        send(control, WM_POWERBROADCAST, PBT_APMRESUMESUSPEND as usize, 0);
    }
    sleep(Duration::from_secs(2));
    for _ in 0..6 {
        send(control, WM_DEVICECHANGE, DBT_DEVNODES_CHANGED as usize, 0);
        send(
            control,
            WM_POWERBROADCAST,
            PBT_APMRESUMEAUTOMATIC as usize,
            0,
        );
    }
    sleep(Duration::from_secs(2));
    send(control, WM_CLOSE, 0, 0);
    let deadline = Instant::now() + Duration::from_secs(4);
    while owned.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline);
        sleep(Duration::from_millis(20));
    }
    let mut report = String::new();
    owned
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut report)
        .unwrap();
    assert!(owned.0.wait().unwrap().success());
    let reads = report
        .split_whitespace()
        .find_map(|s| s.strip_prefix("hid_attempts="));
    assert_eq!(reads, Some("3"), "{report}");
}
