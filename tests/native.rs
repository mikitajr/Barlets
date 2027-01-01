//! Windows interactive desktop. Messages are sent only to windows of our isolated demo process.
use barlets::{
    canvas::{R, Surface, dip, px},
    charge::{Change, Icon, Scope, Space, Weight},
    devices::Peripheral,
    i18n::Language,
    layout::{GAP, Widget},
    model::{Accent, Appearance, BatteryStyle, Density, Priority},
    music::{Player, Source},
    notice::Corner,
    screens::{NoticeScreen, Route},
    shortcut::HotkeyAction,
    storage::wide,
    view::{Action, Detail, DownloadAction as D, Hits, OutputMenu, Page, Section, Ui},
};
use std::{
    process::{Child, Command},
    ptr::{null, null_mut},
    sync::{Mutex, MutexGuard},
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
struct Owned(Child);
impl Drop for Owned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[track_caller]
fn wait(mut check: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(4);
    while !check() {
        assert!(Instant::now() < end, "expected native window state");
        sleep(Duration::from_millis(25))
    }
}
fn owned_window(parent: HWND, name: &str, child: &Child) -> Option<HWND> {
    let class = wide(name);
    let mut hwnd = null_mut();
    loop {
        // The NUL-terminated class name stays alive for the synchronous lookup.
        hwnd = unsafe { FindWindowExW(parent, hwnd, class.as_ptr(), null()) };
        if hwnd.is_null() {
            return None;
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == child.id() {
            return Some(hwnd);
        }
    }
}
#[track_caller]
fn find(name: &str, child: &Child) -> HWND {
    let slot = name.starts_with("Barlets.Smoke.v1.")
        && !name.ends_with(".Notification")
        && !name.ends_with(".Glance");
    let shell = wide(if name.contains(".Second.") {
        "Shell_SecondaryTrayWnd"
    } else {
        "Shell_TrayWnd"
    });
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        // Explorer can expose multiple secondary bars in any order. Never return
        // another process's window, even if its class matches the smoke class.
        let mut parent = null_mut();
        loop {
            if slot {
                parent = unsafe { FindWindowExW(null_mut(), parent, shell.as_ptr(), null()) };
                if parent.is_null() {
                    break;
                }
            }
            if let Some(hwnd) = owned_window(parent, name, child) {
                return hwnd;
            }
            if !slot {
                break;
            }
        }
        assert!(Instant::now() < end, "missing {name} in PID {}", child.id());
        sleep(Duration::from_millis(30));
    }
}
fn rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe {
        GetWindowRect(hwnd, &mut rect);
    }
    rect
}
#[track_caller]
fn send(hwnd: HWND, msg: u32, w: usize, l: isize) {
    assert_ne!(
        unsafe { PostMessageW(hwnd, msg, w, l) },
        0,
        "posting {msg:#x}"
    );
}
fn key(hwnd: HWND, code: u16) {
    send(hwnd, WM_KEYDOWN, code as usize, 0);
}
fn scale(hwnd: HWND, value: i32) -> i32 {
    px(value, unsafe { GetDpiForWindow(hwnd) })
}
fn point(x: i32, y: i32) -> isize {
    // Both coordinates are signed words. In particular a drag to the left
    // must not sign-extend its negative x into the high word.
    (x as u16 as usize | ((y as u16 as usize) << 16)) as isize
}
fn click(hwnd: HWND, x: i32, y: i32) {
    // Let the posted layout render its hit regions before the next simulated action.
    sleep(Duration::from_millis(100));
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let l = point(px(x, dpi), px(y, dpi));
    send(hwnd, WM_LBUTTONDOWN, 1, l);
    send(hwnd, WM_LBUTTONUP, 0, l);
}
fn synthetic() -> (MutexGuard<'static, ()>, Owned) {
    // All --smoke children use the same class and the same desktop slots.
    static SMOKE: Mutex<()> = Mutex::new(());
    let guard = SMOKE.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    barlets::i18n::set_language(Language::System);
    let child = Owned(
        Command::new(env!("CARGO_BIN_EXE_barlets"))
            .arg("--smoke")
            .spawn()
            .unwrap(),
    );
    (guard, child)
}
fn visible(hwnd: HWND) -> bool {
    unsafe { IsWindowVisible(hwnd) != 0 }
}
fn position(hwnd: HWND) -> (i32, i32) {
    let r = rect(hwnd);
    (r.left, r.top)
}
fn width(hwnd: HWND) -> i32 {
    let r = rect(hwnd);
    r.right - r.left
}
fn work_area(hwnd: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // The local struct is valid for this synchronous request.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    assert_ne!(unsafe { GetMonitorInfoW(monitor, &mut info) }, 0);
    info.rcWork
}

// Locate controls by their action in an in-memory copy of the demo layout.
// The tests still send genuine mouse messages and assert the resulting HWND
// geometry, without reading screen pixels or encoding another copy of the UI.
struct Panel {
    hwnd: HWND,
    hits: Hits,
}
const SAMPLE_TIME: i64 = 1_798_538_400;
impl Panel {
    #[track_caller]
    fn prepared(hwnd: HWND, page: Page, prepare: impl FnOnce(&mut Ui)) -> Self {
        wait(|| visible(hwnd));
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let area = work_area(hwnd);
        let mut ui = Ui::demo(SAMPLE_TIME);
        ui.max_width = dip(area.right - area.left, dpi) - 24;
        ui.max_height = dip(area.bottom - area.top, dpi) - 24;
        prepare(&mut ui);
        let (w, h) = ui.size(Some(page));
        wait(|| {
            let r = rect(hwnd);
            visible(hwnd) && r.right - r.left == px(w, dpi) && r.bottom - r.top == px(h, dpi)
        });
        let mut surface = Surface::new(w, h, dpi).unwrap();
        let hits = ui.draw(&mut surface, Some(page), SAMPLE_TIME, None);
        Self { hwnd, hits }
    }
    #[track_caller]
    fn page(hwnd: HWND, page: Page) -> Self {
        Self::prepared(hwnd, page, |_| {})
    }
    #[track_caller]
    fn settings(hwnd: HWND, section: Section, detail: Detail) -> Self {
        Self::prepared(hwnd, Page::Settings, |ui| {
            ui.section = section;
            ui.detail = detail;
        })
    }
    #[track_caller]
    fn target(&self, action: Action) -> R {
        let R(x, y, w, h) = self
            .hits
            .0
            .iter()
            .find_map(|&(r, a)| (a == action).then_some(r))
            .unwrap_or_else(|| panic!("missing {action:?}"));
        assert_eq!(self.hits.hit(x + w / 2, y + h / 2), Some(action));
        R(x, y, w, h)
    }
    #[track_caller]
    fn click(&self, action: Action) {
        let R(x, y, w, h) = self.target(action);
        click(self.hwnd, x + w / 2, y + h / 2);
    }
    #[track_caller]
    fn drag(&self, action: Action) {
        let R(x, y, w, h) = self.target(action);
        let at = |quarter| {
            point(
                scale(self.hwnd, x + w * quarter / 4),
                scale(self.hwnd, y + h / 2),
            )
        };
        sleep(Duration::from_millis(100));
        send(self.hwnd, WM_LBUTTONDOWN, 1, at(1));
        send(self.hwnd, WM_MOUSEMOVE, 1, at(3));
        send(self.hwnd, WM_LBUTTONUP, 0, at(2));
    }
    #[track_caller]
    fn tab(&self, section: Section) -> Self {
        if let Some(parent) = section.parent() {
            self.click(Action::Tab(parent));
            Self::settings(self.hwnd, parent, Detail::Main).click(Action::GoTo(section));
        } else {
            self.click(Action::Tab(section));
        }
        Self::settings(self.hwnd, section, Detail::Main)
    }
}
#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn release_notes_are_reachable_in_the_same_window_with_escape_and_back() {
    use barlets::updates::Release;
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let app = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::App);
    let anchor = position(fly);
    let select = |release| Action::Detail(Detail::Release(release));
    assert_eq!(Release::ALL[0], Release::V017);
    for (i, release) in Release::ALL.into_iter().enumerate() {
        assert_eq!(app.hits.contains(select(release)), i < 2);
    }
    app.click(select(Release::ALL[0]));
    sleep(Duration::from_millis(330));
    let notes = Panel::settings(fly, Section::App, Detail::Release(Release::ALL[0]));
    // The list shows the latest two versions. Older entries must remain
    // reachable from the detail page after the next stable release.
    notes.click(select(Release::ALL[1]));
    for pair in Release::ALL[1..].windows(2) {
        sleep(Duration::from_millis(330));
        Panel::settings(fly, Section::App, Detail::Release(pair[0])).click(select(pair[1]));
    }
    sleep(Duration::from_millis(240));
    assert_eq!(position(fly), anchor);
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(330));
    assert!(visible(fly), "escape should return to updates");
    app.click(select(Release::ALL[1]));
    sleep(Duration::from_millis(330));
    Panel::settings(fly, Section::App, Detail::Release(Release::ALL[1]))
        .click(select(Release::V017));
    sleep(Duration::from_millis(330));
    Panel::settings(fly, Section::App, Detail::Release(Release::V017))
        .click(Action::Detail(Detail::Main));
    sleep(Duration::from_millis(330));
    assert_eq!(position(fly), anchor);
    key(fly, VK_ESCAPE);
    assert!(visible(fly), "escape should return to general");
    Panel::settings(fly, Section::General, Detail::Main).click(Action::GoTo(Section::App));
    app.click(Action::GoTo(Section::General));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn mixer_drag_only_moves_the_widget_and_respects_layout_lock() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let display = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::Panel);
    display.click(Action::Mixer);
    let mixer = find("Barlets.Smoke.v1.Mixer", &owned.0);
    wait(|| visible(mixer));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    let origin = position(mixer);
    let at = |x, y| point(scale(mixer, 12 + x), scale(mixer, 18 + y));
    let meter = || owned_window(null_mut(), "Barlets.Smoke.v1.Volume", &owned.0);
    send(mixer, WM_LBUTTONDOWN, 1, at(0, 0));
    send(mixer, WM_MOUSEMOVE, 1, at(1, 1));
    sleep(Duration::from_millis(100));
    assert!(meter().is_none());
    // A diagonal drag is placement only, just like any other indicator.
    send(mixer, WM_MOUSEMOVE, 1, at(-340, -45));
    sleep(Duration::from_millis(120));
    if position(mixer) == origin {
        send(mixer, WM_MOUSEMOVE, 1, at(340, 45));
    }
    wait(|| position(mixer) != origin);
    assert!(meter().is_none());
    send(mixer, WM_CANCELMODE, 0, 0);
    wait(|| position(mixer) == origin);
    send(mixer, WM_RBUTTONUP, 0, 0);
    Panel::settings(fly, Section::Sound, Detail::Main)
        .tab(Section::Panel)
        .click(Action::Lock);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    send(mixer, WM_LBUTTONDOWN, 1, at(0, 0));
    send(mixer, WM_MOUSEMOVE, 1, at(48, 0));
    sleep(Duration::from_millis(160));
    assert!(meter().is_none());
    assert_eq!(position(mixer), origin);
    send(mixer, WM_LBUTTONUP, 0, at(48, 0));
    assert!(!visible(fly));
    let r = rect(mixer);
    send(
        mixer,
        WM_MOUSEWHEEL,
        120 << 16,
        point((r.left + r.right) / 2, (r.top + r.bottom) / 2),
    );
    wait(|| meter().is_some_and(visible));
    assert_eq!(position(mixer), origin);
    wait(|| meter().is_none());
    click(mixer, 12, 18);
    Panel::page(fly, Page::Mixer);
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn mixer_wheel_is_scoped_and_expires_without_opening_a_card() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let display = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::Panel);
    display.click(Action::Mixer);
    let mixer = find("Barlets.Smoke.v1.Mixer", &owned.0);
    wait(|| visible(mixer));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    let r = rect(mixer);
    let at = point((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    let overlay = || owned_window(null_mut(), "Barlets.Smoke.v1.Volume", &owned.0);
    let turn = |delta: i16, pos| send(mixer, WM_MOUSEWHEEL, (delta as u16 as usize) << 16, pos);
    // An out-of-bounds wheel event belongs to our own popup. Do not
    // let DefWindowProc forward a synthetic event to Explorer.
    send(
        fly,
        WM_MOUSEWHEEL,
        120 << 16,
        point(r.left - 10, r.top - 10),
    );
    turn(60, at);
    sleep(Duration::from_millis(150));
    assert!(overlay().is_none());
    turn(60, at);
    wait(|| overlay().is_some_and(visible));
    let meter = overlay().unwrap();
    let flags = unsafe { GetWindowLongW(meter, GWL_EXSTYLE) } as u32;
    assert_ne!(flags & WS_EX_NOACTIVATE, 0);
    assert_ne!(flags & WS_EX_TRANSPARENT, 0);
    assert_eq!(width(meter), scale(meter, Ui::METER_SIZE.0));
    let m = rect(meter);
    assert_eq!(m.bottom - m.top, scale(meter, Ui::METER_SIZE.1));
    assert!(m.bottom <= r.top || m.top >= r.bottom);
    assert!(!visible(fly));
    sleep(Duration::from_millis(720));
    turn(-120, at);
    sleep(Duration::from_millis(720));
    assert_eq!(overlay(), Some(meter), "the second notch extends the hold");
    wait(|| overlay().is_none());
    assert!(!visible(fly));
    click(mixer, 16, 20);
    Panel::page(fly, Page::Mixer);
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn hotkey_recorder_routes_cards_without_consuming_the_desktop_keyboard() {
    // The smoke child owns simulated registrations with the same IDs and
    // dispatch code. Never register a shortcut or access the real clipboard.
    use HotkeyAction as A;
    let (_guard, owned) = synthetic();
    let control = find("Barlets.Smoke.v1", &owned.0);
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    let trigger = |id, code| send(control, WM_HOTKEY, 0x1000 + id, point(0, i32::from(code)));
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let panel = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::Hotkeys);
    for (i, action) in A::ALL.into_iter().enumerate() {
        if action == A::Downloads {
            panel.click(Action::ToggleHotkey(action));
            key(fly, VK_ESCAPE);
            panel.click(Action::ToggleHotkey(action));
        } else {
            panel.click(Action::RecordHotkey(action));
        }
        key(fly, VK_F1 + i as u16);
    }
    // A real WM_HOTKEY from another row must stay inside the recorder.
    panel.click(Action::RecordHotkey(A::Battery));
    trigger(1, VK_F2);
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(100));
    assert!(visible(fly));
    Panel::settings(fly, Section::Hotkeys, Detail::Main);
    // Re-enter the existing chord. One Esc now closes Settings.
    panel.click(Action::RecordHotkey(A::Battery));
    trigger(2, VK_F3);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    trigger(0, VK_F1);
    Panel::page(fly, Page::Downloads);
    trigger(0, VK_F1);
    sleep(Duration::from_millis(100));
    assert!(visible(fly));
    for (i, page) in [
        Page::Limits,
        Page::Battery,
        Page::Media,
        Page::Mixer,
        Page::Speed,
        Page::Settings,
    ]
    .into_iter()
    .enumerate()
    {
        let id = i + 1;
        trigger(id, VK_F1 + id as u16);
        Panel::page(fly, page);
        trigger(id, VK_F1 + id as u16);
        wait(|| !visible(fly));
    }
    trigger(6, VK_F7);
    let keys = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Hotkeys;
        for (i, action) in A::ALL.into_iter().enumerate() {
            ui.cfg.set_hotkey(
                action,
                barlets::shortcut::Hotkey::from_parts(false, false, false, VK_F1 + i as u16)
                    .unwrap(),
            );
        }
    });
    // Pausing releases the key without deleting the chord. A stale event
    // cannot fire after the switch is toggled back on with a fresh ID.
    keys.click(Action::ToggleHotkey(A::Battery));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    trigger(2, VK_F3);
    sleep(Duration::from_millis(100));
    assert!(!visible(fly), "paused shortcut still dispatched");
    trigger(6, VK_F7);
    wait(|| visible(fly));
    keys.click(Action::ToggleHotkey(A::Battery));
    keys.click(Action::ClearHotkey(A::Limits));
    keys.click(Action::RecordHotkey(A::Downloads));
    key(fly, VK_DELETE);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    trigger(0, VK_F1);
    trigger(1, VK_F2);
    sleep(Duration::from_millis(140));
    assert!(!visible(fly), "retired hotkeys were still active");
    trigger(2, VK_F3);
    sleep(Duration::from_millis(100));
    assert!(!visible(fly), "stale key id remained live");
    trigger(8, VK_F3);
    Panel::page(fly, Page::Battery);
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn microphone_key_recorder_consumes_escape_and_accepts_a_function_key() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let sound = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::Sound);
    assert!(
        !sound
            .hits
            .contains(Action::RecordHotkey(HotkeyAction::Microphone))
    );
    let keys = sound.tab(Section::Hotkeys);
    let anchor = position(fly);
    keys.click(Action::RecordHotkey(HotkeyAction::Microphone));
    key(fly, VK_ESCAPE);
    send(fly, WM_KEYDOWN, VK_ESCAPE as usize, 1 << 30);
    sleep(Duration::from_millis(150));
    assert!(visible(fly));
    assert_eq!(position(fly), anchor);
    keys.click(Action::RecordHotkey(HotkeyAction::Microphone));
    key(fly, VK_F8);
    sleep(Duration::from_millis(150));
    assert!(visible(fly));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn charge_windows_keep_their_origin_while_the_strip_resizes() {
    let (_guard, owned) = synthetic();
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(battery));
    let initial = width(battery);
    let edge = rect(battery).right;
    click(battery, 18, 16);
    let card = Panel::page(fly, Page::Battery);
    let common = Detail::Battery(Scope::Common);
    card.click(Action::Detail(common));
    let gallery = Panel::settings(fly, Section::Panel, common);
    let fixed = position(fly);
    let tune = |change| gallery.click(Action::Tune(change));

    // Scale belongs to the taskbar. Individual glyphs, stroke and spacing
    // remain independent of it.
    tune(Change::Style(BatteryStyle::Number));
    wait(|| width(battery) > initial);
    let numeric = width(battery);
    assert_eq!(rect(battery).right, edge);
    assert_eq!(position(fly), fixed);
    tune(Change::Icon(Icon::Third));
    tune(Change::Weight(Weight::Bold));
    gallery.click(Action::Detail(Detail::Main));
    let panel = Panel::settings(fly, Section::Panel, Detail::Main);
    panel.click(Action::PanelScale(Density::Mini));
    wait(|| width(battery) < numeric);
    panel.click(Action::PanelScale(Density::Full));
    wait(|| width(battery) == numeric);
    panel.click(Action::Detail(common));
    tune(Change::Space(Space::Airy));
    wait(|| width(battery) > numeric);
    tune(Change::Reset);
    wait(|| width(battery) == initial);
    gallery.click(Action::Detail(Detail::Battery(Scope::Device(
        Peripheral::Mouse,
    ))));
    tune(Change::Style(BatteryStyle::Number));
    wait(|| width(battery) > initial && width(battery) < numeric);
    tune(Change::Reset);
    wait(|| width(battery) == initial);
    assert_eq!(position(fly), fixed, "custom mouse reset");
    gallery.click(Action::Detail(common));
    tune(Change::Style(BatteryStyle::Number));
    wait(|| width(battery) == numeric);
    key(fly, VK_ESCAPE);
    let taskbar = Panel::settings(fly, Section::Panel, Detail::Main);
    taskbar.click(Action::Detail(common));
    tune(Change::Style(BatteryStyle::Under));
    wait(|| width(battery) == initial);
    assert_eq!(position(fly), fixed, "gallery reopened through Taskbar");
    key(fly, VK_ESCAPE);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn taskbar_ai_style_is_local_but_scale_resizes_both_widgets_without_moving_settings() {
    let (_guard, owned) = synthetic();
    let strip = find("Barlets.Smoke.v1.Metrics", &owned.0);
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(strip) && visible(battery));
    let initial = width(strip);
    let edge = rect(strip).right;
    let battery_before = (position(battery), width(battery));
    click(strip, 16, 20);
    Panel::page(fly, Page::Limits).click(Action::Open(Page::Settings));
    let limits = Panel::settings(fly, Section::Limits, Detail::Main).tab(Section::Panel);
    let fixed = position(fly);
    limits.click(Action::PanelScale(Density::Mini));
    wait(|| width(strip) < initial && width(battery) < battery_before.1);
    assert_eq!(position(fly), fixed);
    limits.click(Action::PanelScale(Density::Full));
    wait(|| width(strip) == initial && width(battery) == battery_before.1);
    assert_eq!(position(fly), fixed);
    let main = limits.tab(Section::Panel);
    let common = Detail::LimitStyle(None);
    main.click(Action::Detail(common));
    let gallery = Panel::settings(fly, Section::Panel, common);
    let tune = |change| gallery.click(Action::Tune(change));
    sleep(Duration::from_millis(150));
    key(fly, VK_UP);
    key(fly, VK_RETURN);
    wait(|| width(strip) < initial);
    key(fly, VK_DOWN);
    key(fly, VK_RETURN);
    wait(|| width(strip) == initial);
    tune(Change::Style(BatteryStyle::Contour));
    wait(|| width(strip) < initial);
    let contour = width(strip);
    gallery.click(Action::Detail(Detail::Main));
    main.click(Action::PanelScale(Density::Mini));
    wait(|| width(strip) < contour);
    main.click(Action::PanelScale(Density::Full));
    wait(|| width(strip) == contour);
    main.click(Action::Detail(common));
    gallery.click(Action::Detail(Detail::LimitStyle(Some(0))));
    tune(Change::Style(BatteryStyle::Number));
    wait(|| width(strip) > contour && width(strip) < initial);
    gallery.click(Action::Detail(common));
    // Re-select the active common style with Codex still customized.
    tune(Change::Style(BatteryStyle::Contour));
    wait(|| width(strip) == contour);
    tune(Change::Reset);
    wait(|| width(strip) == initial);
    assert_eq!(rect(strip).right, edge);
    assert_eq!(position(fly), fixed);
    assert_eq!((position(battery), width(battery)), battery_before);
    key(fly, VK_ESCAPE);
    key(fly, VK_RETURN);
    tune(Change::Style(BatteryStyle::Dots));
    wait(|| width(strip) < initial);
    key(fly, VK_ESCAPE);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn bluetooth_switches_on_devices_and_opens_the_accessory_list() {
    let (_guard, owned) = synthetic();
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(battery));
    click(battery, 18, 16);
    Panel::page(fly, Page::Battery).click(Action::Open(Page::Settings));
    let devices = Panel::settings(fly, Section::Devices, Detail::Main);
    devices.click(Action::Bluetooth);
    devices.click(Action::Open(Page::Battery));
    // No real Bluetooth radio access in --smoke.
    let off = Panel::prepared(fly, Page::Battery, |ui| ui.cfg.bluetooth = false);
    off.click(Action::Open(Page::Settings));
    let devices_off = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Devices;
        ui.cfg.bluetooth = false;
    });
    assert!(
        !devices_off
            .hits
            .0
            .iter()
            .any(|e| e.1 == Action::Detail(Detail::Bluetooth))
    );
    devices_off.click(Action::Bluetooth);
    devices.click(Action::Detail(Detail::Bluetooth));
    let bluetooth = Panel::settings(fly, Section::Devices, Detail::Bluetooth);
    assert!(!bluetooth.hits.contains(Action::Bluetooth));
    assert!(bluetooth.hits.contains(Action::ReadDevices));
    key(fly, VK_ESCAPE);
    devices.click(Action::Bluetooth);
    devices_off.click(Action::Bluetooth);
    devices.click(Action::Open(Page::Battery));
    Panel::page(fly, Page::Battery).click(Action::Close);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn cancelled_mouse_press_cannot_fire_on_a_later_release() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let settings = Panel::settings(fly, Section::Player, Detail::Main);
    sleep(Duration::from_millis(160));
    let R(x, y, w, h) = settings.target(Action::Close);
    let close = point(scale(fly, x + w / 2), scale(fly, y + h / 2));
    for cancel in [0x02a3, WM_CANCELMODE, WM_CAPTURECHANGED] {
        send(fly, WM_LBUTTONDOWN, 1, close);
        send(fly, cancel, 0, 0);
        send(fly, WM_LBUTTONUP, 0, close);
        sleep(Duration::from_millis(140));
        assert!(visible(fly), "unpaired release after {cancel:#x}");
    }
    settings.click(Action::Close);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn language_choice_returns_focus_and_escape_dismisses_only_the_menu() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let general = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::General);
    let fixed = position(fly);
    general.click(Action::LanguageMenu);
    let menu = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::General;
        ui.language_menu = true;
    });
    for language in [
        Language::Uk,
        Language::Be,
        Language::Pl,
        Language::Es,
        Language::Ja,
        Language::System,
    ] {
        menu.click(Action::Language(language));
        // Enter should reopen the selector, whose Escape consumes only the menu.
        key(fly, VK_RETURN);
        key(fly, VK_ESCAPE);
        sleep(Duration::from_millis(150));
        assert!(visible(fly), "lost settings after selecting {language:?}");
        assert_eq!(position(fly), fixed);
        general.click(Action::LanguageMenu);
    }
    sleep(Duration::from_millis(150));
    key(fly, VK_DOWN);
    key(fly, VK_RETURN);
    // The first click outside the list dismisses it without activating the
    // underlying Close button. The next Escape must close settings.
    general.click(Action::LanguageMenu);
    general.click(Action::Close);
    sleep(Duration::from_millis(150));
    assert!(visible(fly), "click passed through the language menu");
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn independent_player_labels_are_edited_only_in_player_via_the_taskbar_link() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let music = Panel::settings(fly, Section::Player, Detail::Main);
    let anchor = position(fly);
    let mut model = Ui::demo(SAMPLE_TIME);
    let check = |ui: &Ui| {
        let expected = scale(player, ui.size(Some(Page::Strip(Widget::Player))).0);
        wait(|| visible(player) && (width(player) - expected).abs() <= 1);
        assert!(visible(fly));
        assert_eq!(position(fly), anchor);
    };
    check(&model);
    music.click(Action::FitTitle);
    model.cfg.fit_title = true;
    check(&model);
    for action in [
        Action::PlayerTitle,
        Action::PlayerArtist,
        Action::PlayerTitle,
        Action::PlayerArtist,
    ] {
        let panel = music.tab(Section::Panel);
        assert!(!panel.hits.contains(Action::PlayerArtist));
        assert!(!panel.hits.contains(Action::PlayerTitle));
        panel.click(Action::WidgetSettings(Widget::Player));
        music.click(action);
        match action {
            Action::PlayerTitle => model.cfg.set_player_title(!model.cfg.player_title()),
            Action::PlayerArtist => model.cfg.set_player_artist(!model.cfg.player_artist()),
            _ => unreachable!(),
        }
        check(&model);
    }
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn player_control_gap_previews_until_release_and_accepts_keyboard_adjustments() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let settings = Panel::settings(fly, Section::Player, Detail::Main);
    let fixed = width(player);
    settings.click(Action::FitTitle);
    wait(|| width(player) < fixed);
    let fitted = width(player);
    let initial = Ui::demo(SAMPLE_TIME).cfg.control_gap;
    let dynamic = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Player;
        ui.cfg.fit_title = true;
    });
    let R(x, y, w, h) = dynamic.target(Action::ControlGap(initial));
    let at = |v| point(scale(fly, v), scale(fly, y + h / 2));
    let start = at(x + 2);
    let end = at(x + w - 2);
    let expected =
        |gap| (width(player) - fitted - scale(player, gap - i32::from(initial))).abs() <= 1;
    sleep(Duration::from_millis(140));
    send(fly, WM_LBUTTONDOWN, 1, start);
    send(fly, WM_MOUSEMOVE, 1, end);
    sleep(Duration::from_millis(100));
    assert_eq!(
        width(player),
        fitted,
        "live preview must not resize the strip"
    );
    key(fly, VK_ESCAPE);
    send(fly, WM_LBUTTONUP, 0, end);
    sleep(Duration::from_millis(100));
    assert!(visible(fly));
    assert_eq!(width(player), fitted, "cancelled drag");
    send(fly, WM_LBUTTONDOWN, 1, start);
    send(fly, WM_MOUSEMOVE, 1, at(x + w / 2));
    send(fly, WM_LBUTTONUP, 0, end);
    wait(|| expected(32));
    // Capture release can generate a hover change even when no new control
    // has been selected. The keyboard still belongs to the edited slider.
    send(fly, WM_MOUSEMOVE, 0, point(4, 4));
    send(fly, 0x02a3, 0, 0); // WM_MOUSELEAVE
    key(fly, VK_HOME);
    wait(|| expected(0));
    key(fly, VK_RIGHT);
    key(fly, VK_RIGHT);
    key(fly, VK_RIGHT);
    wait(|| expected(3));
    key(fly, VK_TAB);
    key(fly, VK_END);
    sleep(Duration::from_millis(150));
    assert!(expected(3), "Tab must release the slider's keyboard focus");
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn media_sources_are_nested_and_keep_settings_pinned() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let settings = Panel::settings(fly, Section::Player, Detail::Main);
    let fixed = position(fly);
    let stable = || {
        sleep(Duration::from_millis(330));
        assert!(visible(fly));
        assert_eq!(position(fly), fixed);
    };
    settings.click(Action::Detail(Detail::Music));
    stable();
    let music = Panel::settings(fly, Section::Player, Detail::Music);
    // Clear all, choose Spotify alone, add another source, then restore all.
    music.click(Action::AllSources);
    music.click(Action::Source(Source::app(Player::Spotify)));
    music.click(Action::Source(Source::app(Player::Apple)));
    music.click(Action::Source(Source::app(Player::Browser)));
    music.click(Action::AllSources);
    stable();
    key(fly, VK_ESCAPE);
    stable();
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    // The media card and the settings tab lead to the same source picker.
    click(player, 19, 17);
    Panel::page(fly, Page::Media).click(Action::Detail(Detail::Music));
    Panel::settings(fly, Section::Player, Detail::Music);
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(330));
    assert!(visible(fly));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

// The drag starts inside the physical strip window. Its target is an absolute
// desktop left edge, converted to a signed client delta at the strip's own DPI.
#[track_caller]
fn drag_to(hwnd: HWND, target: i32) {
    let origin = position(hwnd);
    let x = scale(hwnd, 12);
    let y = scale(hwnd, 18);
    let grip = point(x, y);
    let offset = target - origin.0;
    assert!(i16::try_from(x + offset).is_ok());
    send(hwnd, WM_LBUTTONDOWN, 1, grip);
    send(hwnd, WM_MOUSEMOVE, 1, point(x + offset, y));
    wait(|| rect(hwnd).left != origin.0);
    send(hwnd, WM_LBUTTONUP, 0, grip);
    sleep(Duration::from_millis(150));
    assert_eq!(rect(hwnd).top, origin.1);
}

#[test]
#[ignore = "shows a non-interactive monitor number on each attached desktop for 2.4 seconds"]
fn identify_every_monitor_without_stealing_focus() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    Panel::settings(fly, Section::Player, Detail::Main)
        .tab(Section::Panel)
        .click(Action::Detail(Detail::Screens));
    let controls = Panel::prepared(fly, Page::Settings, |ui| {
        ui.detail = Detail::Screens;
        ui.section = Section::Panel;
        ui.displays.push(barlets::screens::Display {
            id: 1,
            width: 1920,
            height: 1080,
            dpi: 96,
            taskbar: true,
            ..Default::default()
        });
    });
    let count = unsafe { GetSystemMetrics(SM_CMONITORS) } as usize;
    let labels = || {
        let class = wide("Barlets.Smoke.v1.Identify");
        let mut hwnd = null_mut();
        let mut result = Vec::new();
        loop {
            hwnd = unsafe { FindWindowExW(null_mut(), hwnd, class.as_ptr(), null()) };
            if hwnd.is_null() {
                break;
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid == owned.0.id() && visible(hwnd) {
                result.push(hwnd)
            }
        }
        result
    };
    assert!(labels().is_empty());
    let owner = unsafe { GetForegroundWindow() };
    controls.click(Action::IdentifyScreens);
    wait(|| labels().len() == count);
    let mut monitors = std::collections::BTreeSet::new();
    for hwnd in labels() {
        let flags = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        let required = WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        assert_eq!(flags & required, required);
        assert!(
            monitors.insert(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) } as usize)
        );
    }
    assert_eq!(owner, unsafe { GetForegroundWindow() });
    assert_eq!(monitors.len(), count);
    wait(|| labels().is_empty());
    assert!(visible(fly));
    controls.click(Action::IdentifyScreens);
    wait(|| labels().len() == count);
    key(fly, VK_ESCAPE);
    wait(|| labels().is_empty());
    assert!(visible(fly));
    eprintln!(
        "Verified {} distinct monitors, non-activating labels, timeout and early dismissal",
        count
    );
}

#[test]
#[ignore = "requires two Explorer taskbars on the current Windows desktop"]
fn dual_taskbars_route_mirror_and_drag_independently() {
    let monitor = |h| unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
    let (_guard, owned) = synthetic();
    let control = find("Barlets.Smoke.v1", &owned.0);
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player) && visible(battery));
    send(player, WM_RBUTTONUP, 0, 0);
    let music = Panel::settings(fly, Section::Player, Detail::Main);
    let home = position(fly);
    // Keep room for the second strip and its drag lane even on a short rail.
    let full = width(player);
    music.click(Action::PlayerArtist);
    music.click(Action::PlayerTitle);
    wait(|| width(player) < full);
    music
        .tab(Section::Panel)
        .click(Action::Detail(Detail::Screens));
    let screens = Panel::settings(fly, Section::Panel, Detail::Screens);
    screens.click(Action::Route(Widget::Player, Route::Secondary));
    let other = find("Barlets.Smoke.v1.Second.Player", &owned.0);
    wait(|| visible(other) && !visible(player));
    assert_eq!(
        position(fly),
        home,
        "moving the anchor must not move settings"
    );
    assert_ne!(monitor(other), monitor(battery));
    let bar = unsafe { GetAncestor(other, GA_PARENT) };
    assert_ne!(bar, unsafe { GetAncestor(battery, GA_PARENT) });
    let safe = rect(bar).right - scale(bar, 128);
    assert!(rect(other).right <= safe);
    screens.click(Action::Route(Widget::Battery, Route::Both));
    let copy = find("Barlets.Smoke.v1.Second.Battery", &owned.0);
    wait(|| visible(copy) && visible(battery));
    assert_eq!(unsafe { GetAncestor(copy, GA_PARENT) }, bar);
    assert!(rect(copy).right <= safe);
    let first = position(battery);
    let origin = position(copy);
    drag_to(copy, origin.0 - scale(copy, 97));
    wait(|| !visible(fly));
    let moved = position(copy);
    assert!(moved.0 < origin.0 - scale(copy, 50));
    send(control, WM_DISPLAYCHANGE, 0, 0);
    sleep(Duration::from_millis(450));
    assert_eq!(position(battery), first);
    assert_eq!(position(copy), moved);
    click(copy, 12, 17);
    wait(|| visible(fly) && monitor(fly) == monitor(other));
    click(battery, 12, 17);
    wait(|| visible(fly) && monitor(fly) == monitor(battery));
    click(battery, 12, 17);
    wait(|| !visible(fly));
    send(other, WM_RBUTTONUP, 0, 0);
    wait(|| visible(fly) && monitor(fly) == monitor(other));
    let fixed = position(fly);
    // Recompute the hit regions on the other monitor (possibly a different DPI).
    Panel::settings(fly, Section::Player, Detail::Main)
        .tab(Section::Panel)
        .click(Action::Detail(Detail::Screens));
    let screens = Panel::settings(fly, Section::Panel, Detail::Screens);
    screens.click(Action::NoticeScreen(NoticeScreen::Secondary));
    screens.click(Action::AllPrimary);
    wait(|| visible(player) && !visible(other) && !visible(copy));
    assert_eq!(position(fly), fixed, "reset from secondary");
    screens.click(Action::NoticeScreen(NoticeScreen::Secondary));
    screens.tab(Section::Alerts).click(Action::TestNotice);
    let toast = find("Barlets.Smoke.v1.Notification", &owned.0);
    wait(|| visible(toast) && monitor(toast) == monitor(bar));
    assert_eq!(position(fly), fixed);
}

#[test]
#[ignore = "temporarily displays synthetic windows in this Windows desktop"]
fn native_clicks_anchor_the_flyout_and_release_resources() {
    let (_guard, mut owned) = synthetic();
    let control = find("Barlets.Smoke.v1", &owned.0);
    let strip = find("Barlets.Smoke.v1.Metrics", &owned.0);
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    let shell = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) };
    let bar = rect(shell);
    for hwnd in [player, strip, battery] {
        wait(|| visible(hwnd));
        assert_eq!(unsafe { GetAncestor(hwnd, GA_PARENT) }, shell);
        assert_ne!(
            unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_CHILD,
            0
        );
        let r = rect(hwnd);
        assert!(r.top >= bar.top && r.bottom <= bar.bottom);
    }
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    // Edges starts with AI immediately before the battery. Drag it left to
    // the player group and back, respecting any occupied space after Player.
    sleep(Duration::from_millis(150));
    let gap = scale(strip, i32::from(GAP));
    let origin = position(strip);
    let stationary = (position(player), position(battery));
    let mut beside_player = rect(player).right + gap;
    if let Some(downloads) = owned_window(shell, "Barlets.Smoke.v1.Downloads", &owned.0)
        && visible(downloads)
        && rect(downloads).left == beside_player
    {
        beside_player = rect(downloads).right + gap;
    }
    assert_eq!(rect(strip).right + gap, rect(battery).left);
    assert!(origin.0 > beside_player);
    drag_to(strip, beside_player + scale(strip, 2));
    assert!(!visible(fly));
    assert_eq!(rect(strip).left, beside_player);
    assert_eq!((position(player), position(battery)), stationary);
    drag_to(strip, origin.0 - scale(strip, 2));
    assert_eq!(position(strip), origin);
    assert_eq!((position(player), position(battery)), stationary);
    assert!(!visible(fly));

    click(strip, 47, 20);
    let limits = Panel::page(fly, Page::Limits);
    assert!(rect(fly).bottom <= rect(strip).top);
    limits.click(Action::Clock);
    limits.click(Action::Clock);
    limits.click(Action::Open(Page::Settings));
    let settings = Panel::settings(fly, Section::Limits, Detail::Main);
    // Isolated input may explore update options, never execute a network helper.
    let app = settings.tab(Section::App);
    app.click(Action::UpdateChecks);
    app.click(Action::UpdateChecks);
    app.click(Action::Automatic);
    app.click(Action::CheckNow);

    let alerts = app.tab(Section::Alerts);
    alerts.click(Action::NoticeDuration(5));
    alerts.click(Action::TestNotice);
    let toast = find("Barlets.Smoke.v1.Notification", &owned.0);
    wait(|| visible(toast));
    assert_ne!(
        unsafe { GetWindowLongW(toast, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE,
        0
    );
    assert_ne!(unsafe { GetForegroundWindow() }, toast);
    let work = work_area(shell);
    for corner in Corner::ALL {
        alerts.click(Action::NoticeCorner(corner));
        wait(|| {
            let area = rect(toast);
            let dx = if corner.right() {
                work.right - area.right
            } else {
                area.left - work.left
            };
            let dy = if corner.bottom() {
                work.bottom - area.bottom
            } else {
                area.top - work.top
            };
            visible(toast) && dx == scale(toast, 16) && dy == scale(toast, 16)
        });
        assert!(visible(fly));
    }
    Panel::prepared(toast, Page::Notice, |ui| {
        ui.notice = Some(barlets::notice::Notice::sample());
    })
    .click(Action::HideNotice);
    wait(|| !visible(toast));
    assert!(visible(fly));
    alerts.click(Action::TestNotice);
    wait(|| visible(toast));
    let until = Instant::now() + Duration::from_secs(7);
    while visible(toast) {
        assert!(Instant::now() < until, "preview dismissed on its deadline");
        sleep(Duration::from_millis(40));
    }
    assert!(visible(fly));

    let devices = alerts.tab(Section::Devices);
    // Edit only the isolated draft, cancel with Escape, then reopen and commit via Enter.
    let edit = Action::EditDevice(Peripheral::Headset);
    devices.click(edit);
    for v in "Временное".encode_utf16() {
        send(fly, WM_CHAR, v as usize, 0);
    }
    key(fly, VK_ESCAPE);
    key(fly, VK_HOME);
    sleep(Duration::from_millis(100));
    assert!(visible(fly));
    devices.click(edit);
    // On short monitors the editor scrolls into view when the draft opens.
    key(fly, VK_PRIOR);
    let draft = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Devices;
        ui.device_draft = Some(ui.cfg.profiles.edit(Peripheral::Headset));
    });
    draft.click(Action::Rank(0));
    draft.click(Action::DeviceLow(Some(30)));
    draft.click(Action::Rename);
    for v in "Гарнитура".encode_utf16() {
        send(fly, WM_CHAR, v as usize, 0);
    }
    key(fly, VK_RETURN);
    // The second row now contains the mouse. If the order wasn't applied,
    // that row would still toggle a wired keyboard and leave the width intact.
    let reordered = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Devices;
        let mut headset = ui.cfg.profiles.edit(Peripheral::Headset);
        headset.rank = 0;
        ui.cfg.profiles.apply(headset);
    });
    let initial = width(battery);
    let mouse = Action::Device(Peripheral::Mouse);
    reordered.click(mouse);
    wait(|| (width(battery) * 2 - initial).abs() <= 1);
    reordered.click(mouse);
    wait(|| width(battery) == initial);

    let music = reordered.tab(Section::Player);
    // Hiding a taskbar button must not invoke a transport or close the panel.
    let before = width(player);
    let next = Action::MediaButton(barlets::storage::MediaButton::Next);
    music.click(next);
    wait(|| width(player) < before);
    music.click(next);
    wait(|| width(player) == before);
    assert!(visible(fly));

    let ai = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::Limits);
    let original = width(strip);
    let provider = Action::ShowProvider(
        barlets::quota::CLIENTS
            .iter()
            .position(|&(id, _)| id == "claude")
            .unwrap(),
    );
    let mut demo = Ui::demo(SAMPLE_TIME);
    demo.cfg.toggle_provider("claude");
    let reduced = scale(strip, demo.size(Some(Page::Strip(Widget::Limits))).0);
    assert!(reduced < original);
    ai.click(provider);
    wait(|| width(strip) == reduced);
    ai.click(provider);
    wait(|| width(strip) == original);
    let fixed = position(fly);
    ai.click(Action::SelectPriority(Priority::Weekly));
    let panel = ai.tab(Section::Panel);
    for accent in Accent::ALL {
        panel.click(Action::Accent(accent));
    }
    let general = panel.tab(Section::General);
    for theme in [Appearance::Light, Appearance::System, Appearance::Dark] {
        general.click(Action::Theme(theme));
    }
    sleep(Duration::from_millis(100));
    assert_eq!(position(fly), fixed);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    click(strip, 32, 14);
    Panel::page(fly, Page::Limits);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    click(player, 86, 18);
    let media = Panel::page(fly, Page::Media);
    // The preview changes on drag. Only release issues a seek, in the mock session.
    media.drag(Action::Seek(demo.track.revision));
    key(fly, VK_LEFT);
    media.click(Action::Open(Page::Settings));
    let ai = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::Panel);
    ai.click(Action::Ai);
    wait(|| !visible(strip));
    ai.click(Action::Ai);
    wait(|| visible(strip));
    // These optional strips only interact with synthetic sessions.
    ai.click(Action::Speed);
    ai.click(Action::Mixer);
    ai.click(Action::Microphone);
    let speed = find("Barlets.Smoke.v1.Speed", &owned.0);
    let mixer = find("Barlets.Smoke.v1.Mixer", &owned.0);
    let mic = find("Barlets.Smoke.v1.Microphone", &owned.0);
    for hwnd in [speed, mixer, mic] {
        wait(|| visible(hwnd));
        assert_eq!(unsafe { GetAncestor(hwnd, GA_PARENT) }, shell);
    }
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    click(mic, 16, 19);
    click(mic, 16, 19);
    sleep(Duration::from_millis(120));
    assert!(!visible(fly));
    click(speed, 17, 20);
    Panel::page(fly, Page::Speed);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    click(mixer, 17, 20);
    let audio = Panel::page(fly, Page::Mixer);
    let picker = || {
        Panel::prepared(fly, Page::Mixer, |ui| {
            ui.outputs = Some(OutputMenu::example())
        })
    };
    audio.click(Action::Outputs(true));
    picker().click(Action::UseOutput(OutputMenu::example().data.entries[1].id));
    Panel::page(fly, Page::Mixer).click(Action::Outputs(true));
    picker();
    key(fly, VK_ESCAPE);
    let audio = Panel::page(fly, Page::Mixer);
    let channel = barlets::mixer::Snapshot::example().sessions[0].id;
    audio.drag(Action::Level(channel));
    key(fly, VK_RIGHT);
    audio.click(Action::Mute(channel));
    audio.click(Action::Open(Page::Settings));
    Panel::settings(fly, Section::Sound, Detail::Main)
        .tab(Section::General)
        .click(Action::Theme(Appearance::Light));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));

    // Explorer and other non-activating surfaces can take application activation even
    // when the popup receives no mouse messages at all. Exercise both close paths.
    click(battery, 20, 20);
    Panel::page(fly, Page::Battery);
    send(fly, WM_ACTIVATEAPP, 0, 0);
    wait(|| !visible(fly));
    click(battery, 20, 20);
    wait(|| visible(fly));
    click(battery, 20, 20);
    wait(|| !visible(fly));
    for _ in 0..10 {
        click(battery, 35, 18);
        Panel::page(fly, Page::Battery);
        key(fly, VK_ESCAPE);
        wait(|| !visible(fly));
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
    let data = base.join(barlets::storage::PROFILE);
    std::fs::create_dir(&data).unwrap();
    let prefs = data.join("settings.json");
    std::fs::write(
        &prefs,
        br#"{"media":false,"ai":false,"battery":false,"speed":true,"tray_only":true,"extended":false,"check_updates":false}"#,
    )
    .unwrap();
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

#[test]
#[ignore = "uses the isolated Windows taskbar and flyout"]
fn downloads_field_edits_a_link_and_opens_its_settings() {
    let (_guard, owned) = synthetic();
    let icon = find("Barlets.Smoke.v1.Downloads", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(icon));
    click(icon, 18, 20);
    wait(|| visible(fly));
    let height = || rect(fly).bottom - rect(fly).top;
    wait(|| height() == scale(fly, 218));
    for unit in "localhost".encode_utf16() {
        send(fly, WM_CHAR, unit as usize, 0)
    }
    key(fly, VK_RETURN);
    wait(|| height() == scale(fly, 250));
    key(fly, VK_BACK);
    wait(|| height() == scale(fly, 218));
    click(fly, 264, 83);
    click(fly, 301, 25);
    wait(|| width(fly) > scale(fly, 360));
    let settings = Panel::settings(fly, Section::Downloads, Detail::Main).tab(Section::Panel);
    settings.click(Action::Downloads);
    wait(|| !visible(icon));
    settings.click(Action::Downloads);
    wait(|| visible(icon));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires explicit opt-in, network and no ordinary running Barlets instance"]
fn download_button_completes_after_closing_the_card() {
    if std::env::var("BARLETS_DOWNLOAD_TEST").as_deref() != Ok("once") {
        return;
    }
    let class = barlets::storage::CLASS;
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        assert!(FindWindowW(wide(class).as_ptr(), null()).is_null());
    }
    let base = std::env::current_dir()
        .unwrap()
        .join(format!("target/transfer-qa-{}", std::process::id()));
    std::fs::create_dir(&base).unwrap();
    let data = base.join(barlets::storage::PROFILE);
    std::fs::create_dir(&data).unwrap();
    let prefs = data.join("settings.json");
    let config = serde_json::json!({"ai":false,"media":false,"microphone":false,"battery":false,"speed":false,"mixer":false,
        "check_updates":false,"downloads":true,"download_folder":base});
    std::fs::write(&prefs, serde_json::to_vec(&config).unwrap()).unwrap();
    let mut owned = Owned(
        Command::new(env!("CARGO_BIN_EXE_barlets"))
            .arg("--downloads")
            .env("PATH", "")
            .env("LOCALAPPDATA", &base)
            .spawn()
            .unwrap(),
    );
    let control = find(class, &owned.0);
    let fly = find(&format!("{class}.Flyout"), &owned.0);
    let shell = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) };
    wait(|| visible(fly));
    let icon = owned_window(shell, &format!("{class}.Downloads"), &owned.0).unwrap();
    wait(|| visible(icon));
    // The real picker is owned by the isolated test app. Closing it must not
    // dismiss the card, mutate the chosen folder or initiate a transfer.
    click(fly, 125, 132);
    let mut picker = null_mut();
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        let popup = unsafe { GetWindow(fly, GW_ENABLEDPOPUP) };
        if !popup.is_null() && popup != fly && visible(popup) {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(popup, &mut pid) };
            if pid == owned.0.id() {
                picker = popup;
                break;
            }
        }
        sleep(Duration::from_millis(45));
    }
    assert!(
        !picker.is_null(),
        "no dialog, visible={} height={} enabled={}",
        visible(fly),
        rect(fly).bottom - rect(fly).top,
        unsafe { IsWindowEnabled(fly) }
    );
    assert_eq!(unsafe { GetWindow(picker, GW_OWNER) }, fly);
    assert!(visible(fly));
    send(picker, WM_CLOSE, 0, 0);
    wait(|| !visible(picker) && unsafe { IsWindowEnabled(fly) != 0 });
    assert!(visible(fly));
    let after: serde_json::Value = serde_json::from_slice(&std::fs::read(&prefs).unwrap()).unwrap();
    assert_eq!(after["download_folder"], config["download_folder"]);
    eprintln!("Verified folder picker ownership, dismissal and original path");
    let file = base.join("flower.mp4");
    let height = || rect(fly).bottom - rect(fly).top;
    for unit in "https://developer.mozilla.org/shared-assets/videos/flower.mp4".encode_utf16() {
        send(fly, WM_CHAR, unit as usize, 0);
    }
    click(fly, 169, 179);
    wait(|| height() == scale(fly, 248));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    let deadline = Instant::now() + Duration::from_secs(30);
    while !file.is_file() && Instant::now() < deadline {
        sleep(Duration::from_millis(55))
    }
    assert!(file.is_file(), "No saved file after card dismissal");
    click(icon, 17, 20);
    wait(|| visible(fly) && height() == scale(fly, 248));
    click(fly, 70, 211);
    wait(|| height() == scale(fly, 218));
    let history = data.join("downloads.json");
    wait(|| history.is_file());
    let saved = std::fs::read_to_string(&history).unwrap();
    let records: Vec<barlets::download::history::Record> = serde_json::from_str(&saved).unwrap();
    assert_eq!(records.len(), 1);
    let entry = &records[0];
    assert_eq!(entry.result, barlets::download::history::Outcome::Saved);
    assert_eq!(entry.path.as_ref(), Some(&file));
    assert_eq!(entry.name, "flower.mp4");
    assert_eq!(entry.bytes, std::fs::metadata(&file).unwrap().len());
    assert!(!saved.contains("http") && !saved.contains("mozilla") && !saved.contains("proxy"));
    let setting = |name: &str| {
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&prefs).unwrap()).unwrap();
        v.get(name).cloned().unwrap_or_default()
    };
    click(fly, 260, 25);
    let list = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Downloads;
        ui.detail = Detail::History;
        ui.download_panel.history = barlets::download::history::Listing::sample(SAMPLE_TIME);
    });
    let confirm = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Downloads;
        ui.detail = Detail::History;
        ui.download_panel.confirming = true;
    });
    list.click(Action::Download(D::KeepHistory));
    wait(|| setting("download_history") == false);
    list.click(Action::Download(D::KeepHistory));
    wait(|| setting("download_history") == true);
    list.click(Action::Download(D::ClearHistory));
    confirm.click(Action::Download(D::ConfirmClear(false)));
    sleep(Duration::from_millis(180));
    assert_eq!(std::fs::read_to_string(&history).unwrap(), saved);
    list.click(Action::Download(D::ClearHistory));
    confirm.click(Action::Download(D::ConfirmClear(true)));
    wait(|| std::fs::read_to_string(&history).is_ok_and(|s| s.trim() == "[]"));
    assert!(file.is_file());
    eprintln!(
        "Verified a single entry without the origin, opt-out, cancellation and clearing without file deletion"
    );
    key(fly, VK_ESCAPE);
    let settings = Panel::settings(fly, Section::Downloads, Detail::Main);
    let editor = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Downloads;
        ui.download_panel.proxy = Some(Default::default());
    });
    settings.click(Action::Download(D::EditProxy));
    for unit in "127.0.0.1".encode_utf16() {
        send(fly, WM_CHAR, unit as usize, 0);
    }
    key(fly, VK_RETURN);
    sleep(Duration::from_millis(130));
    assert!(setting("download_proxy").is_null());
    for unit in ":51432".encode_utf16() {
        send(fly, WM_CHAR, unit as usize, 0);
    }
    key(fly, VK_RETURN);
    wait(|| setting("download_proxy") == "http://127.0.0.1:51432");
    settings.click(Action::Download(D::EditProxy));
    editor.click(Action::Download(D::ClearProxy));
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(130));
    assert_eq!(setting("download_proxy"), "http://127.0.0.1:51432");
    settings.click(Action::Download(D::EditProxy));
    editor.click(Action::Download(D::ClearProxy));
    editor.click(Action::Download(D::ApplyProxy));
    wait(|| setting("download_proxy").is_null());
    eprintln!("Verified invalid proxy rejection, canonical save, Esc and explicit clearing");
    if std::env::var("BARLETS_TOOLS_TEST").as_deref() == Ok("once") {
        install_from_download_settings(fly, &data);
    }
    send(control, WM_CLOSE, 0, 0);
    wait(|| owned.0.try_wait().unwrap().is_some());
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(bytes.get(4..8), Some(&b"ftyp"[..]));
    assert!(
        !std::fs::read_to_string(&prefs)
            .unwrap()
            .contains("flower.mp4")
    );
    eprintln!(
        "Verified {} bytes received with the card closed",
        bytes.len()
    );
    if std::env::var("BARLETS_TOOLS_TEST").as_deref() == Ok("once") {
        let tools = data.join("tools");
        for name in ["yt-dlp", "gallery-dl"] {
            let dir = tools.join(name);
            std::fs::remove_file(dir.join(format!("{name}.exe"))).unwrap();
            std::fs::remove_dir(dir).unwrap();
        }
        std::fs::remove_dir(tools).unwrap();
    }
    for path in [&file, &prefs, &history] {
        std::fs::remove_file(path).unwrap();
    }
    let _ = std::fs::remove_dir(&data);
    let _ = std::fs::remove_dir(&base);
}

// The app child has a disposable LOCALAPPDATA, an empty PATH and no existing tools.
// Exercise each button separately, including completion while the card is closed.
// The UI does not start either executable.
fn install_from_download_settings(fly: HWND, data: &std::path::Path) {
    use barlets::download::external::Tool;
    use sha2::{Digest, Sha256};
    let controls = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Downloads;
        ui.download_panel.tools = Some([false, false]);
    });
    for (tool, expected) in [
        (
            Tool::Video,
            "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6",
        ),
        (
            Tool::Gallery,
            "558efa58ac58504c2a2612f91598f6d60cd55d7a07bf7b075007c89ad2c68397",
        ),
    ] {
        let dir = data.join("tools").join(tool.name());
        let exe = dir.join(format!("{}.exe", tool.name()));
        assert!(!exe.exists());
        controls.click(Action::Download(D::Install(tool)));
        if tool == Tool::Gallery {
            key(fly, VK_ESCAPE);
            wait(|| !visible(fly));
        }
        let deadline = Instant::now() + Duration::from_secs(90);
        while !exe.is_file() {
            assert!(Instant::now() < deadline, "install failed for {tool:?}");
            sleep(Duration::from_millis(100));
        }
        let mut hash = Sha256::new();
        let size = std::io::copy(&mut std::fs::File::open(&exe).unwrap(), &mut hash).unwrap();
        assert_eq!(format!("{:x}", hash.finalize()), expected);
        eprintln!(
            "Verified installation of {} from the settings button, {} bytes",
            tool.name(),
            size
        );
        assert!(dir.read_dir().unwrap().count() == 1);
        sleep(Duration::from_millis(250));
    }
}

#[test]
#[ignore = "synthetic Windows taskbars and non-activating hover windows"]
fn item_hover_waits_for_the_specific_item_and_never_steals_focus() {
    let (_guard, owned) = synthetic();
    let holder = "Barlets.Smoke.v1.Glance";
    let metrics = find("Barlets.Smoke.v1.Metrics", &owned.0);
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    let downloads = find("Barlets.Smoke.v1.Downloads", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    let hover = |hwnd, x| {
        send(
            hwnd,
            WM_MOUSEMOVE,
            0,
            point(scale(hwnd, x), scale(hwnd, 20)),
        )
    };
    let leave = |hwnd| send(hwnd, 0x02a3, 0, 0);
    let pause = |ms| sleep(Duration::from_millis(ms));
    wait(|| visible(metrics) && visible(battery) && visible(player) && visible(downloads));
    pause(150);
    let ui = Ui::demo(SAMPLE_TIME);
    let page = Some(Page::Strip(Widget::Limits));
    let mut surface = Surface::new(ui.size(page).0, 40, 96).unwrap();
    let hits = ui.draw(&mut surface, page, SAMPLE_TIME, None);
    let first = hits.glance(3, 20).unwrap().0;
    let second = hits.glance(first.2 + 1, 20).unwrap().0;
    // A fresh profile must not wait for the former one-second delay.
    let entered = Instant::now();
    hover(metrics, first.0 + 2);
    let initial = find(holder, &owned.0);
    wait(|| visible(initial));
    assert!(
        entered.elapsed() < Duration::from_millis(750),
        "fresh hover should open immediately"
    );
    leave(metrics);
    wait(|| !visible(initial));

    send(player, WM_RBUTTONUP, 0, 0);
    let general = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::General);
    let R(x, y, w, h) = general.target(Action::HoverDelay(0));
    // The delay rail covers 0..3000 ms. One third of the usable span is 1 s.
    click(fly, x + 8 + (w - 16) / 3, y + h / 2);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));

    let foreground = unsafe { GetForegroundWindow() };
    hover(metrics, first.0 + 2);
    pause(620);
    hover(metrics, second.0 + 2);
    pause(520);
    assert!(owned_window(null_mut(), holder, &owned.0).is_none_or(|h| !visible(h)));
    hover(metrics, second.0 + 7);
    let mini = find(holder, &owned.0);
    wait(|| visible(mini));
    assert_ne!(
        unsafe { GetWindowLongW(mini, GWL_EXSTYLE) } as u32 & WS_EX_NOACTIVATE,
        0
    );
    assert_eq!(unsafe { GetForegroundWindow() }, foreground);
    assert!(rect(mini).bottom <= rect(metrics).top);
    assert!(!visible(fly));
    leave(metrics);
    pause(55);
    hover(mini, 12);
    pause(280);
    assert!(
        visible(mini),
        "a short crossing must keep the mini-card open"
    );
    click(mini, 35, 25);
    wait(|| visible(fly) && !visible(mini));
    hover(player, 8);
    pause(1150);
    assert!(!visible(mini));
    leave(player);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    for widget in [battery, downloads] {
        hover(widget, 5);
        wait(|| visible(mini));
        assert!(width(mini) < scale(mini, 320));
        assert!(!visible(fly));
        leave(widget);
        wait(|| !visible(mini));
    }
    hover(player, 5);
    pause(1120);
    assert!(
        !visible(mini) && !visible(fly),
        "player hover opened a menu"
    );
    leave(player);
    click(player, 8, 20);
    wait(|| visible(fly));
    Panel::page(fly, Page::Media);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "isolated native player buttons and drag threshold"]
fn transport_click_with_small_horizontal_motion_does_not_drag_the_widget() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    sleep(Duration::from_millis(150));
    let before = position(player);
    let at = |offset| point(width(player) - scale(player, offset), scale(player, 20));
    send(player, WM_LBUTTONDOWN, 1, at(21));
    send(player, WM_MOUSEMOVE, 1, at(7));
    sleep(Duration::from_millis(100));
    assert_eq!(
        position(player),
        before,
        "a transport button started moving the taskbar item"
    );
    send(player, WM_LBUTTONUP, 0, at(7));
    sleep(Duration::from_millis(120));
    assert!(!visible(fly));
    assert!(
        owned_window(null_mut(), "Barlets.Smoke.v1.Glance", &owned.0).is_none_or(|h| !visible(h))
    );
}

#[test]
#[ignore = "isolated native taskbars and synthetic hover-to-detail handoff"]
fn preview_click_expands_from_the_visible_card_without_a_gap() {
    let (_guard, owned) = synthetic();
    let mut motion = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut motion).cast(), 0) };
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    for click_strip in [false, true] {
        for part in ["Metrics", "Battery", "Downloads"] {
            let strip = find(&format!("Barlets.Smoke.v1.{part}"), &owned.0);
            wait(|| visible(strip));
            send(
                strip,
                WM_MOUSEMOVE,
                0,
                point(scale(strip, 6), scale(strip, 20)),
            );
            let mini = find("Barlets.Smoke.v1.Glance", &owned.0);
            wait(|| visible(mini));
            sleep(Duration::from_millis(300));
            let start = rect(mini);
            let from = (start.right - start.left, start.bottom - start.top);
            let mut sizes = vec![from];
            if click_strip {
                click(strip, 6, 20);
            } else {
                click(mini, 35, 25);
            }
            let now = Instant::now();
            while now.elapsed() < Duration::from_millis(460) {
                assert!(
                    visible(mini) || visible(fly),
                    "lost both windows while opening {part} (click_strip={click_strip})"
                );
                if visible(fly) {
                    let r = rect(fly);
                    assert!(r.bottom <= rect(strip).top);
                    let size = (r.right - r.left, r.bottom - r.top);
                    if sizes.last() != Some(&size) {
                        sizes.push(size);
                    }
                }
                sleep(Duration::from_millis(4));
            }
            eprintln!("{part} (click_strip={click_strip}) handoff {sizes:?}");
            assert!(visible(fly) && !visible(mini));
            let end = *sizes.last().unwrap();
            assert!(end.0 > from.0 && end.1 > from.1);
            if motion != 0 {
                assert!(
                    sizes.len() >= 5,
                    "no intermediate sizes for {part} (click_strip={click_strip})"
                );
                assert!(
                    sizes
                        .windows(2)
                        .all(|s| s[0].0 <= s[1].0 && s[0].1 <= s[1].1)
                );
            } else {
                assert_eq!(sizes, [from, end]);
            }
            key(fly, VK_ESCAPE);
            wait(|| !visible(fly));
            send(strip, 0x02a3, 0, 0);
        }
    }
}

#[test]
#[ignore = "synthetic Windows group, uses only demo transport actions"]
fn multiple_players_and_glyph_weights_are_reversible_in_settings() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    let single = width(player);
    send(player, WM_RBUTTONUP, 0, 0);
    let settings = Panel::settings(fly, Section::Player, Detail::Main);
    settings.click(Action::MultiplePlayers);
    wait(|| width(player) != single);
    let group_width = width(player);
    let general = settings.tab(Section::General);
    general.click(Action::ThinIcons(true));
    general.click(Action::ThinIcons(false));
    let music = general.tab(Section::Player);
    music.click(Action::MediaProgress);
    music.click(Action::MediaProgress);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    let hover_at = |x: i32| send(player, WM_MOUSEMOVE, 0, point(x, scale(player, 20)));
    hover_at(group_width / 2);
    hover_at(group_width - 4);
    sleep(Duration::from_millis(135));
    assert!(
        owned_window(null_mut(), "Barlets.Smoke.v1.Glance", &owned.0).is_none_or(|h| !visible(h)),
        "group hover opened a preview"
    );
    assert!(!visible(fly));
    click(player, 8, 20);
    wait(|| visible(fly));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    send(player, WM_RBUTTONUP, 0, 0);
    Panel::settings(fly, Section::Player, Detail::Main).click(Action::MultiplePlayers);
    wait(|| width(player) == single);
}

#[test]
#[ignore = "isolated popup motion on Windows synthetic taskbars"]
fn popup_motion_enters_from_below_and_returns_without_stealing_focus() {
    let (_guard, owned) = synthetic();
    let mut enabled = 1i32;
    // Read the same accessibility preference as the application, never change it.
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0) };
    let card = find("Barlets.Smoke.Flyout.v1", &owned.0);
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    wait(|| visible(player) && visible(battery));
    sleep(Duration::from_millis(150));
    let trace = |window, bottom, opening| {
        let start = Instant::now();
        let mut ys = Vec::new();
        while visible(window)
            && start.elapsed() < Duration::from_millis(if opening { 400 } else { 720 })
        {
            let r = rect(window);
            assert!(
                r.bottom <= bottom,
                "the animated edge must stay clear of the taskbar"
            );
            assert_ne!(unsafe { GetForegroundWindow() }, window);
            if ys.last() != Some(&r.top) {
                ys.push(r.top);
            }
            sleep(Duration::from_millis(5));
        }
        assert_eq!(visible(window), opening);
        eprintln!(
            "opening={opening}, system motion enabled={}, y={ys:?}",
            enabled != 0
        );
        if enabled != 0 {
            assert!(
                ys.len() >= 4,
                "expected intermediate native positions: {ys:?}"
            );
            assert!(
                ys.windows(2)
                    .all(|p| if opening { p[0] > p[1] } else { p[0] < p[1] }),
                "unexpected direction change: {ys:?}"
            );
        } else {
            assert!(ys.len() <= 1, "Windows motion disabled: {ys:?}");
        }
    };
    let enter = || {
        send(
            battery,
            WM_MOUSEMOVE,
            0,
            point(scale(battery, 8), scale(battery, 20)),
        )
    };
    enter();
    let mini = find("Barlets.Smoke.v1.Glance", &owned.0);
    wait(|| visible(mini));
    trace(mini, rect(battery).top, true);
    let settled = position(mini);
    if enabled != 0 {
        send(battery, 0x02a3, 0, 0);
        wait(|| visible(mini) && position(mini).1 > settled.1);
        enter();
        wait(|| visible(mini) && position(mini) == settled);
        sleep(Duration::from_millis(260));
        assert!(
            visible(mini),
            "a stale dismissal must not close a re-entered card"
        );
    }
    send(battery, 0x02a3, 0, 0);
    trace(mini, rect(battery).top, false);
    send(player, WM_RBUTTONUP, 0, 0);
    let alerts = Panel::settings(card, Section::Player, Detail::Main).tab(Section::Alerts);
    alerts.click(Action::TestNotice);
    let toast = find("Barlets.Smoke.v1.Notification", &owned.0);
    wait(|| visible(toast));
    let limit = work_area(toast).bottom;
    trace(toast, limit, true);
    send(toast, WM_RBUTTONUP, 0, 0);
    trace(toast, limit, false);
    // Duplicate close messages may arrive while the exit is in flight or
    // after it completes. They must never destroy the shared HWND.
    send(toast, WM_CLOSE, 0, 0);
    alerts.click(Action::TestNotice);
    wait(|| visible(toast));
    send(toast, WM_CLOSE, 0, 0);
    send(toast, WM_CLOSE, 0, 0);
    wait(|| !visible(toast));
    assert_ne!(unsafe { IsWindow(toast) }, 0);
    assert!(visible(card));
}

#[test]
#[ignore = "synthetic Windows hover stress, only queries the child process"]
fn instant_hover_reuses_the_popup_and_releases_old_graphics_objects() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetGuiResources};

    let (_guard, owned) = synthetic();
    let metrics = find("Barlets.Smoke.v1.Metrics", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    let holder = "Barlets.Smoke.v1.Glance";
    wait(|| visible(metrics));
    let ui = Ui::demo(SAMPLE_TIME);
    let page = Some(Page::Strip(Widget::Limits));
    let mut surface = Surface::new(ui.size(page).0, 40, 96).unwrap();
    let hits = ui.draw(&mut surface, page, SAMPLE_TIME, None);
    let (a, first) = hits.glance(3, 20).unwrap();
    let (b, second) = hits.glance(a.2 + 1, 20).unwrap();
    let height_a = ui.glance_size(first).unwrap().1;
    let height_b = ui.glance_size(second).unwrap().1;
    assert_ne!(height_a, height_b);
    let enter = |r: &R| {
        send(
            metrics,
            WM_MOUSEMOVE,
            0,
            point(scale(metrics, r.0 + 4), scale(metrics, 20)),
        )
    };
    sleep(Duration::from_millis(120));
    enter(a);
    let mini = find(holder, &owned.0);
    let check = |h| {
        wait(|| {
            let r = rect(mini);
            visible(mini) && (r.bottom - r.top) == scale(mini, h)
        })
    };
    let cycle = || {
        enter(b);
        check(height_b);
        enter(a);
        check(height_a);
    };
    let objects = || {
        // The child's owned process handle remains open until the test finishes.
        [GR_GDIOBJECTS, GR_USEROBJECTS]
            .map(|kind| unsafe { GetGuiResources(owned.0.as_raw_handle(), kind) })
    };
    check(height_a);
    for _ in 0..4 {
        cycle();
    }
    sleep(Duration::from_millis(100));
    let before = objects();
    assert!(before.into_iter().all(|n| n > 0));
    for _ in 0..64 {
        cycle();
    }
    sleep(Duration::from_millis(100));
    let after = objects();
    eprintln!("128 immediate switches, [GDI, USER] {before:?} -> {after:?}");
    assert_eq!(find(holder, &owned.0), mini);
    assert!(!visible(fly));
    for (a, b) in before.into_iter().zip(after) {
        assert!(b > 0 && b <= a + 3, "{before:?} -> {after:?}");
    }
    send(metrics, 0x02a3, 0, 0);
    wait(|| !visible(mini));
}
