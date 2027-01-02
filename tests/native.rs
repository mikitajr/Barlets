//! Windows interactive desktop. Messages are sent only to windows of our isolated demo process.
use barlets::{
    canvas::{R, Surface, dip, px},
    charge::{Change, Scope, Space, Weight},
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
// Taskbar height and the group's fallback width come from Explorer.
fn player_strip(hwnd: HWND, leading: bool, count: usize) -> Panel {
    let mut ui = Ui::demo(SAMPLE_TIME);
    ui.cfg.controls_left = leading;
    barlets::view::sample::players(&mut ui, count);
    let r = rect(hwnd);
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let mut s = Surface::new(dip(r.right - r.left, dpi), dip(r.bottom - r.top, dpi), dpi).unwrap();
    let hits = ui.draw(&mut s, Some(Page::Strip(Widget::Player)), SAMPLE_TIME, None);
    Panel { hwnd, hits }
}

fn click_player_cover(hwnd: HWND) {
    let panel = player_strip(hwnd, true, 1);
    let R(x, _, w, _) = panel.target(Action::Open(Page::Media));
    click(hwnd, x + 17.min(w / 2), 20);
}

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
    fn bottom(hwnd: HWND, section: Section, detail: Detail) -> Self {
        key(hwnd, VK_END);
        Self::prepared(hwnd, Page::Settings, |ui| {
            ui.section = section;
            ui.detail = detail;
            ui.scroll = ui.max_scroll();
        })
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
fn notice_close_survives_a_queued_mouse_leave_but_requires_release_on_the_button() {
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let app = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::App);
    let alerts = app.tab(Section::Alerts);
    alerts.click(Action::TestNotice);
    let toast = find("Barlets.Smoke.v1.Notification", &owned.0);
    let preview = Panel::prepared(toast, Page::Notice, |ui| {
        ui.notice = Some(barlets::notice::Notice::sample());
    });
    let R(x, y, w, h) = preview.target(Action::HideNotice);
    let close = point(scale(toast, x + w / 2), scale(toast, y + h / 2));
    sleep(Duration::from_millis(330));
    send(toast, WM_LBUTTONDOWN, 1, close);
    send(toast, WM_LBUTTONUP, 0, point(-6, -6));
    sleep(Duration::from_millis(250));
    assert!(visible(toast));
    send(toast, WM_LBUTTONDOWN, 1, close);
    send(toast, WM_CANCELMODE, 0, 0);
    send(toast, WM_LBUTTONUP, 0, close);
    sleep(Duration::from_millis(250));
    assert!(visible(toast));
    send(toast, WM_LBUTTONDOWN, 1, close);
    // Hover tracking may post WM_MOUSELEAVE while a press is in progress.
    send(toast, 0x02a3, 0, 0);
    send(toast, WM_LBUTTONUP, 0, close);
    let deadline = Instant::now() + Duration::from_secs(2);
    while visible(toast) {
        assert!(
            Instant::now() < deadline,
            "close click lost after hover left"
        );
        sleep(Duration::from_millis(25));
    }
    assert!(visible(fly));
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
    assert_eq!(Release::ALL[0], Release::V0110);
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
        .click(select(Release::ALL[0]));
    sleep(Duration::from_millis(330));
    Panel::settings(fly, Section::App, Detail::Release(Release::ALL[0]))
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
fn pin_survives_focus_loss_and_drag_but_not_escape_or_another_card() {
    let (_guard, owned) = synthetic();
    let battery = find("Barlets.Smoke.v1.Battery", &owned.0);
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(battery));
    click(battery, 20, 20);
    let panel = Panel::page(fly, Page::Battery);
    panel.click(Action::Pin);
    send(fly, WM_ACTIVATEAPP, 0, 0);
    sleep(Duration::from_millis(310));
    assert!(visible(fly));
    let before = position(fly);
    let at = |y| point(scale(fly, 36), scale(fly, y));
    send(fly, WM_LBUTTONDOWN, 1, at(24));
    send(fly, WM_MOUSEMOVE, 1, at(-40));
    send(fly, WM_LBUTTONUP, 0, at(24));
    wait(|| position(fly).1 < before.1 - 20);
    send(fly, WM_KILLFOCUS, 0, 0);
    sleep(Duration::from_millis(180));
    assert!(visible(fly));
    panel.click(Action::Pin);
    send(fly, WM_ACTIVATEAPP, 0, 0);
    wait(|| !visible(fly));
    click(battery, 20, 20);
    Panel::page(fly, Page::Battery).click(Action::Pin);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    click_player_cover(player);
    Panel::page(fly, Page::Media);
    send(fly, WM_ACTIVATEAPP, 0, 0);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn profiles_and_visibility_keep_their_own_slots_and_settings_anchor() {
    use barlets::{visibility::Mode, workspaces::Profile};
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    let metrics = find("Barlets.Smoke.v1.Metrics", &owned.0);
    wait(|| visible(player) && visible(metrics));
    send(player, WM_RBUTTONUP, 0, 0);
    let panel = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::Panel);
    let fixed = position(fly);
    panel.click(Action::Detail(Detail::Visibility));
    let visibility = Panel::settings(fly, Section::Panel, Detail::Visibility);
    visibility.click(Action::Smart(Widget::Player, Mode::Hidden));
    wait(|| !visible(player));
    visibility.click(Action::Smart(Widget::Player, Mode::Always));
    wait(|| visible(player));
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(340));
    panel.click(Action::Detail(Detail::Profiles));
    let profiles = Panel::settings(fly, Section::Panel, Detail::Profiles);
    profiles.click(Action::Profile(Profile::Gaming));
    let monitor = find("Barlets.Smoke.v1.System", &owned.0);
    wait(|| !visible(player) && !visible(metrics) && visible(monitor));
    profiles.click(Action::Profile(Profile::Work));
    wait(|| visible(player) && visible(metrics) && !visible(monitor));
    profiles.click(Action::Profile(Profile::Recording));
    wait(|| !visible(player) && !visible(metrics));
    profiles.click(Action::Profile(Profile::Everyday));
    wait(|| visible(player) && visible(metrics));
    assert_eq!(position(fly), fixed);
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(250));
    assert!(visible(fly));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn tools_have_real_slots_and_timer_stays_active_outside_the_card() {
    use barlets::timers::{Command as C, Tab};
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    Panel::settings(fly, Section::Player, Detail::Main)
        .tab(Section::Panel)
        .click(Action::ShowTools);
    let panel = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Panel;
        ui.scroll = ui.max_scroll();
    });
    sleep(Duration::from_millis(330));
    for widget in [Widget::Brightness, Widget::Timers, Widget::System] {
        panel.click(Action::Tool(widget));
    }
    let timer = find("Barlets.Smoke.v1.Timers", &owned.0);
    let monitor = find("Barlets.Smoke.v1.System", &owned.0);
    let brightness = find("Barlets.Smoke.v1.Brightness", &owned.0);
    wait(|| visible(timer) && visible(monitor) && visible(brightness));
    key(fly, VK_HOME);
    sleep(Duration::from_millis(330));
    Panel::settings(fly, Section::Panel, Detail::Main).click(Action::Detail(Detail::Visibility));
    let vis = Panel::settings(fly, Section::Panel, Detail::Visibility);
    vis.click(Action::Smart(
        Widget::Timers,
        barlets::visibility::Mode::Auto,
    ));
    wait(|| !visible(timer));
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(340));
    let bottom = Panel::bottom(fly, Section::Panel, Detail::Main);
    sleep(Duration::from_millis(330));
    bottom.click(Action::WidgetSettings(Widget::Timers));
    let card = Panel::page(fly, Page::Timers);
    // An abandoned draft must not close the card or arm anything.
    card.click(Action::EditClock(None));
    key(fly, b'1' as u16);
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(210));
    assert!(visible(fly) && !visible(timer));
    // Type 00:02. Starting the component must show it, and its one-shot
    // expiration must hide it again without closing the in-card notice.
    for digit in b"0002" {
        key(fly, *digit as u16);
    }
    key(fly, VK_RETURN);
    card.click(Action::Time(C::CountdownToggle));
    wait(|| visible(timer));
    wait(|| !visible(timer));
    let finished = Panel::prepared(fly, Page::Timers, |ui| {
        ui.timers.notice = Some(barlets::timers::Notice::Countdown);
    });
    finished.click(Action::Time(C::Dismiss));
    let card = Panel::page(fly, Page::Timers);
    card.click(Action::Time(C::SetCountdown(300)));
    card.click(Action::Time(C::CountdownToggle));
    wait(|| visible(timer));
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(340));
    if visible(fly) {
        key(fly, VK_ESCAPE);
    }
    wait(|| !visible(fly));
    assert!(visible(timer));
    click(timer, 12, 17);
    let card = Panel::page(fly, Page::Timers);
    card.click(Action::Time(C::CountdownReset));
    wait(|| !visible(timer));
    card.click(Action::Time(C::Tab(Tab::Stopwatch)));
    let stopwatch = Panel::prepared(fly, Page::Timers, |ui| ui.timers.tab = Tab::Stopwatch);
    assert!(!stopwatch.hits.contains(Action::Time(C::StopwatchReset)));
    stopwatch.click(Action::Time(C::StopwatchToggle));
    wait(|| visible(timer));
    let running = Panel::prepared(fly, Page::Timers, |ui| {
        ui.timers.tab = Tab::Stopwatch;
        ui.timers
            .command(C::StopwatchToggle, barlets::timers::Clock::now());
    });
    running.click(Action::Time(C::StopwatchToggle));
    let paused = Panel::prepared(fly, Page::Timers, |ui| {
        ui.timers.tab = Tab::Stopwatch;
        ui.timers.stopwatch.elapsed_ms = 250;
    });
    paused.click(Action::Time(C::StopwatchReset));
    wait(|| !visible(timer));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    click(monitor, 14, 17);
    Panel::page(fly, Page::System).click(Action::Open(Page::Settings));
    wait(|| visible(fly));
    let editor = Panel::settings(fly, Section::Appearance, Detail::Widget(Widget::System));
    let mut model = Ui::demo(SAMPLE_TIME);
    let origin = position(fly);
    for metric in [2, 1, 0, 0, 1, 2] {
        let change = barlets::storage::WidgetChange::SystemMetric(metric);
        editor.click(Action::WidgetStyle(change));
        model.cfg.icons.change(change);
        let expected = model.size(Some(Page::Strip(Widget::System))).0;
        wait(|| visible(monitor) && width(monitor) == scale(monitor, expected));
        assert_eq!(position(fly), origin);
    }
    editor.click(Action::ShowTools);
    sleep(Duration::from_millis(330));
    panel.click(Action::Tool(Widget::System));
    wait(|| !visible(monitor));
    panel.click(Action::Close);
    wait(|| !visible(fly));
    click(brightness, 14, 17);
    let bright_card = Panel::page(fly, Page::Brightness);
    bright_card.click(Action::Detail(Detail::Daylight));
    let daily = Panel::settings(fly, Section::Appearance, Detail::Daylight);
    use barlets::brightness::schedule::Edit;
    use barlets::timers::Field;
    daily.click(Action::Daylight(Edit::Clock(1, Field::Hours)));
    for digit in b"1930" {
        key(fly, *digit as u16);
    }
    key(fly, VK_RETURN);
    daily.drag(Action::Daylight(Edit::Level(2, 10)));
    daily.click(Action::Daylight(Edit::Toggle));
    // No monitor handles in a smoke process. The disabled Apply button
    // must not close the editor or enable a schedule without targets.
    daily.click(Action::Daylight(Edit::Apply));
    sleep(Duration::from_millis(160));
    assert!(visible(fly) && rect(fly).right - rect(fly).left > scale(fly, 380));
    daily.click(Action::Daylight(Edit::Toggle));
    daily.click(Action::Daylight(Edit::Apply));
    Panel::page(fly, Page::Brightness);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    send(brightness, WM_RBUTTONUP, 0, 0);
    let look = Panel::settings(fly, Section::Appearance, Detail::Widget(Widget::Brightness));
    look.click(Action::Brightness(
        barlets::brightness::Command::ToggleLinked,
    ));
    look.click(Action::Detail(Detail::Daylight));
    let schedule = Panel::settings(fly, Section::Appearance, Detail::Daylight);
    schedule.click(Action::Daylight(Edit::Reset));
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(330));
    look.tab(Section::Panel).click(Action::ShowTools);
    sleep(Duration::from_millis(330));
    panel.click(Action::Tool(Widget::Brightness));
    wait(|| !visible(brightness));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "requires an interactive desktop with the Explorer taskbar"]
fn transport_switches_sides_and_shift_wheel_does_not_open_mixer() {
    use barlets::media::Transport;
    let (_guard, owned) = synthetic();
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(player));
    for (i, controls_left) in [true, false, true].into_iter().enumerate() {
        if i > 0 {
            send(player, WM_RBUTTONUP, 0, 0);
            let settings = Panel::settings(fly, Section::Player, Detail::Main);
            settings.click(Action::ControlsLeft(controls_left));
            key(fly, VK_ESCAPE);
            wait(|| !visible(fly));
        }
        let panel = player_strip(player, controls_left, 1);
        let R(x, _, w, _) = panel.target(Action::Control(Transport::Next));
        let R(cover, _, open_w, _) = panel.target(Action::Open(Page::Media));
        if controls_left {
            assert_eq!(x + w, cover);
            assert_eq!(panel.target(Action::Control(Transport::Previous)).0, 0);
        } else {
            assert_eq!(cover, 0);
            assert!(x >= cover + open_w);
        }
        click(player, x + w / 2, 18);
        sleep(Duration::from_millis(180));
        assert!(
            !visible(fly),
            "transport click opened the card, controls_left={controls_left}"
        );
        click(player, cover + 18, 18);
        Panel::page(fly, Page::Media);
        key(fly, VK_ESCAPE);
        wait(|| !visible(fly));
    }
    let r = rect(player);
    let pos = point((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    for delta in [60i16, 60, 120, -120, -120] {
        send(
            player,
            WM_MOUSEWHEEL,
            ((delta as u16 as usize) << 16) | 0x04,
            pos,
        );
    }
    sleep(Duration::from_millis(280));
    assert!(!visible(fly));
    assert!(
        owned_window(null_mut(), "Barlets.Smoke.v1.Volume", &owned.0).is_none_or(|h| !visible(h))
    );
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
    // F12 is reserved for the debugger. The last row uses F13.
    let chord = |i: usize| VK_F1 + i as u16 + u16::from(i >= 11);
    let mut bottom = None;
    for (i, action) in A::ALL.into_iter().enumerate() {
        if action == A::Brightness {
            bottom = Some(Panel::bottom(fly, Section::Hotkeys, Detail::Main));
        }
        let panel = bottom.as_ref().unwrap_or(&panel);
        if action == A::Downloads {
            panel.click(Action::ToggleHotkey(action));
            key(fly, VK_ESCAPE);
            panel.click(Action::ToggleHotkey(action));
        } else {
            panel.click(Action::RecordHotkey(action));
        }
        key(fly, chord(i));
    }
    key(fly, VK_HOME);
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
    for (id, page) in [(8, Page::Brightness), (9, Page::Timers), (10, Page::System)] {
        trigger(id, chord(id));
        Panel::page(fly, page);
        trigger(id, chord(id));
        wait(|| !visible(fly));
    }
    trigger(6, VK_F7);
    let keys = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Hotkeys;
        for (i, action) in A::ALL.into_iter().enumerate() {
            ui.cfg.set_hotkey(
                action,
                barlets::shortcut::Hotkey::from_parts(false, false, false, chord(i)).unwrap(),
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
    trigger(A::ALL.len(), VK_F3);
    Panel::page(fly, Page::Battery);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    trigger(11, chord(11));
    trigger(11, chord(11));
    wait(|| !visible(player));
    trigger(11, chord(11));
    trigger(11, chord(11));
    wait(|| visible(player));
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
    let gallery = Panel::settings(fly, Section::Appearance, common);
    let fixed = position(fly);
    let tune = |change| gallery.click(Action::Tune(change));

    // Scale belongs to the taskbar. Individual glyphs, stroke and spacing
    // remain independent of it.
    tune(Change::Style(BatteryStyle::Number));
    wait(|| width(battery) > initial);
    let numeric = width(battery);
    assert_eq!(rect(battery).right, edge);
    assert_eq!(position(fly), fixed);
    use barlets::storage::{DeviceFamily, DeviceGlyph};
    let mouse = Detail::DeviceIcons(DeviceFamily::Mouse, Some(Scope::Common));
    gallery.click(Action::Detail(mouse));
    let picker = Panel::settings(fly, Section::Appearance, mouse);
    picker.click(Action::DeviceGlyph(DeviceFamily::Mouse, DeviceGlyph::Third));
    assert_eq!(width(battery), numeric);
    assert_eq!(position(fly), fixed);
    picker.click(Action::Detail(common));
    tune(Change::Weight(Weight::Bold));
    gallery.click(Action::Detail(Detail::Main));
    let panel = gallery.tab(Section::Panel);
    panel.click(Action::PanelScale(Density::Mini));
    wait(|| width(battery) < numeric);
    panel.click(Action::PanelScale(Density::Full));
    wait(|| width(battery) == numeric);
    panel.tab(Section::Appearance).click(Action::Detail(common));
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
    let styles = Panel::settings(fly, Section::Appearance, Detail::Main);
    styles.click(Action::Detail(common));
    tune(Change::Style(BatteryStyle::Under));
    wait(|| width(battery) == initial);
    assert_eq!(position(fly), fixed, "gallery reopened through Appearance");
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
    let main = limits.tab(Section::Appearance);
    let common = Detail::LimitStyle(None);
    main.click(Action::Detail(common));
    let gallery = Panel::settings(fly, Section::Appearance, common);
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
    let taskbar = main.tab(Section::Panel);
    taskbar.click(Action::PanelScale(Density::Mini));
    wait(|| width(strip) < contour);
    taskbar.click(Action::PanelScale(Density::Full));
    wait(|| width(strip) == contour);
    taskbar
        .tab(Section::Appearance)
        .click(Action::Detail(common));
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
    let _ = Panel::page(fly, Page::Battery);
    key(fly, VK_ESCAPE);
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
    music.click(Action::Detail(Detail::PlayerLook));
    let look = Panel::settings(fly, Section::Player, Detail::PlayerLook);
    look.click(Action::FitTitle);
    look.click(Action::Detail(Detail::Main));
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
    settings.click(Action::Detail(Detail::PlayerLook));
    Panel::settings(fly, Section::Player, Detail::PlayerLook).click(Action::FitTitle);
    wait(|| width(player) < fixed);
    let fitted = width(player);
    let initial = Ui::demo(SAMPLE_TIME).cfg.control_gap;
    let dynamic = Panel::prepared(fly, Page::Settings, |ui| {
        ui.section = Section::Player;
        ui.detail = Detail::PlayerLook;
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
    click_player_cover(player);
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
    // Recompute the hit regions on the other monitor (possibly a different DPI).
    let other_settings = Panel::settings(fly, Section::Player, Detail::Main);
    let fixed = position(fly);
    other_settings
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
    let panel = ai.tab(Section::Appearance);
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
    // The cover opens the card even when controls come first.
    click_player_cover(player);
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
    ai.click(Action::Speaker);
    ai.click(Action::Microphone);
    // Fresh settings follow the five minute Auto rule. The isolated desktop
    // has no active or recent microphone sessions and never captures input.
    use barlets::visibility::Mode;
    ai.click(Action::Detail(Detail::Visibility));
    let visibility = Panel::settings(fly, Section::Panel, Detail::Visibility);
    assert!(
        owned_window(shell, "Barlets.Smoke.v1.Microphone", &owned.0)
            .is_none_or(|hwnd| !visible(hwnd))
    );
    visibility.click(Action::Smart(Widget::Microphone, Mode::Always));
    let mic_preview = find("Barlets.Smoke.v1.Microphone", &owned.0);
    wait(|| visible(mic_preview));
    visibility.click(Action::Smart(Widget::Microphone, Mode::Auto));
    wait(|| !visible(mic_preview));
    visibility.click(Action::Smart(Widget::Microphone, Mode::Always));
    key(fly, VK_ESCAPE);
    sleep(Duration::from_millis(340));
    let speed = find("Barlets.Smoke.v1.Speed", &owned.0);
    let mixer = find("Barlets.Smoke.v1.Mixer", &owned.0);
    let speaker = find("Barlets.Smoke.v1.Speaker", &owned.0);
    let mic = find("Barlets.Smoke.v1.Microphone", &owned.0);
    for hwnd in [speed, mixer, speaker, mic] {
        wait(|| visible(hwnd));
        assert_eq!(unsafe { GetAncestor(hwnd, GA_PARENT) }, shell);
    }
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    click(speaker, 16, 19);
    sleep(Duration::from_millis(80));
    assert!(!visible(fly));
    click(speaker, 16, 19);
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
#[ignore = "opens a synthetic settings-only window on an isolated Windows desktop"]
fn interactive_settings_sample_does_not_dock_and_exits_with_the_window() {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut owned = Owned(
        Command::new(env!("CARGO_BIN_EXE_barlets"))
            .args(["--sample", "settings-only"])
            .spawn()
            .unwrap(),
    );
    let class = format!("Barlets.Sample.{}", owned.0.id());
    let fly = find(&format!("{class}.Flyout"), &owned.0);
    let player = Panel::settings(fly, Section::Player, Detail::Main);
    let anchor = position(fly);
    player.click(Action::Detail(Detail::PlayerLook));
    Panel::settings(fly, Section::Player, Detail::PlayerLook).click(Action::Detail(Detail::Main));
    let appearance = player.tab(Section::Appearance);
    let downloads = appearance.tab(Section::Downloads);
    downloads.click(Action::StyleFor(Widget::Downloads));
    Panel::settings(fly, Section::Appearance, Detail::Widget(Widget::Downloads)).click(
        Action::DownloadIcon(barlets::storage::DownloadIcon::DownCircle),
    );
    key(fly, VK_ESCAPE);
    assert_eq!(position(fly), anchor);
    downloads.click(Action::Open(Page::Downloads));
    Panel::page(fly, Page::Downloads).click(Action::Open(Page::Settings));
    let shell = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), null()) };
    assert!(!shell.is_null());
    for role in [
        "Player",
        "Metrics",
        "Downloads",
        "Mixer",
        "Battery",
        "Speed",
    ] {
        assert!(owned_window(shell, &format!("{class}.{role}"), &owned.0).is_none());
    }
    downloads.click(Action::Close);
    wait(|| owned.0.try_wait().unwrap().is_some_and(|s| s.success()));
}

#[test]
#[ignore = "opens only the synthetic settings and mixer windows"]
fn appearance_shortcuts_and_output_picker_return_to_their_caller() {
    let (_guard, owned) = synthetic();
    let icon = find("Barlets.Smoke.v1.Downloads", &owned.0);
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);
    wait(|| visible(icon));
    send(icon, WM_RBUTTONUP, 0, 0);
    let downloads = Panel::settings(fly, Section::Downloads, Detail::Main);
    let anchor = position(fly);
    downloads.click(Action::StyleFor(Widget::Downloads));
    let appearance = Panel::settings(fly, Section::Appearance, Detail::Widget(Widget::Downloads));
    appearance.click(Action::DownloadIcon(
        barlets::storage::DownloadIcon::CloudDown,
    ));
    assert_eq!(position(fly), anchor);
    key(fly, VK_ESCAPE);
    downloads.click(Action::Open(Page::Downloads));
    Panel::page(fly, Page::Downloads).click(Action::Open(Page::Settings));
    let sound = downloads.tab(Section::Sound);
    use barlets::storage::{DeviceFamily, DeviceGlyph};
    let icons = |f| Detail::DeviceIcons(f, None);
    sound.click(Action::Detail(icons(DeviceFamily::Microphone)));
    let microphone = Panel::settings(fly, Section::Sound, icons(DeviceFamily::Microphone));
    microphone.click(Action::DeviceGlyph(
        DeviceFamily::Microphone,
        DeviceGlyph::Second,
    ));
    microphone.click(Action::Detail(icons(DeviceFamily::Controller)));
    let gamepad = Panel::settings(fly, Section::Sound, icons(DeviceFamily::Controller));
    gamepad.click(Action::DeviceGlyph(
        DeviceFamily::Controller,
        DeviceGlyph::Fourth,
    ));
    gamepad.click(Action::ThinIcons(true));
    gamepad.click(Action::ResetDeviceGlyph(DeviceFamily::Controller));
    gamepad.click(Action::Detail(Detail::Main));
    assert_eq!(position(fly), anchor);
    let picker = || {
        Panel::prepared(fly, Page::Mixer, |ui| {
            ui.outputs = Some(OutputMenu::example())
        })
    };
    sound.click(Action::Outputs(true));
    picker();
    key(fly, VK_ESCAPE);
    Panel::settings(fly, Section::Sound, Detail::Main).click(Action::Outputs(true));
    picker().click(Action::UseOutput(OutputMenu::example().data.entries[1].id));
    Panel::settings(fly, Section::Sound, Detail::Main).click(Action::Open(Page::Mixer));
    Panel::page(fly, Page::Mixer);
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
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
    let empty = Panel::page(fly, Page::Downloads);
    let initial = height();
    assert!(empty.hits.contains(Action::Download(D::Field)));
    for unit in "localhost".encode_utf16() {
        send(fly, WM_CHAR, unit as usize, 0)
    }
    key(fly, VK_RETURN);
    wait(|| height() > initial);
    key(fly, VK_BACK);
    wait(|| height() == initial);
    click(fly, 264, 83);
    empty.click(Action::Open(Page::Settings));
    wait(|| width(fly) > scale(fly, 360));
    Panel::settings(fly, Section::Downloads, Detail::Main).tab(Section::Panel);
    let settings = Panel::bottom(fly, Section::Panel, Detail::Main);
    settings.click(Action::Downloads);
    wait(|| !visible(icon));
    settings.click(Action::Downloads);
    wait(|| visible(icon));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
}

#[test]
#[ignore = "Network, opt-in and a private Windows desktop. Uses only public MDN fixtures and an empty disposable profile."]
fn queue_keeps_a_free_input_and_completes_after_dismissal() {
    if std::env::var("BARLETS_QUEUE_TEST").as_deref() != Ok("once") {
        return;
    }
    use barlets::download::history::{Outcome, Record};
    use std::fs;
    let class = barlets::storage::CLASS;
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        assert!(
            FindWindowW(wide(class).as_ptr(), null()).is_null(),
            "use an isolated desktop"
        );
    }
    let base = std::env::current_dir()
        .unwrap()
        .join(format!("target/queue-qa-{}", std::process::id()));
    fs::create_dir(&base).unwrap();
    let data = base.join(barlets::storage::PROFILE);
    fs::create_dir(&data).unwrap();
    let prefs = data.join("settings.json");
    let history = data.join("downloads.json");
    let config = serde_json::json!({"ai":false,"media":false,"microphone":false,"battery":false,"speed":false,
       "mixer":false,"speaker":false,"bluetooth":false,"check_updates":false,"downloads":true,
       "download_history":true,"download_all":false,"download_folder":base});
    fs::write(&prefs, serde_json::to_vec(&config).unwrap()).unwrap();
    let mut owned = Owned(
        Command::new(env!("CARGO_BIN_EXE_barlets"))
            .arg("--downloads")
            .env("PATH", "")
            .env("LOCALAPPDATA", &base)
            .env("APPDATA", &base)
            .spawn()
            .unwrap(),
    );
    let control = find(class, &owned.0);
    let fly = find(&format!("{class}.Flyout"), &owned.0);
    wait(|| visible(fly));
    let height = || rect(fly).bottom - rect(fly).top;
    let before = height();
    for link in [
        "https://developer.mozilla.org/shared-assets/videos/flower.mp4",
        "https://developer.mozilla.org/shared-assets/audio/t-rex-roar.mp3",
    ] {
        for unit in link.encode_utf16() {
            send(fly, WM_CHAR, unit as usize, 0);
        }
        key(fly, VK_RETURN);
    }
    // A live row + a pending row below the untouched composer.
    wait(|| height() >= before + scale(fly, 180));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));
    let limit = Instant::now() + Duration::from_secs(60);
    let records = loop {
        if let Ok(raw) = fs::read_to_string(&history)
            && let Ok(done) = serde_json::from_str::<Vec<Record>>(&raw)
            && done.len() == 2
        {
            assert!(!raw.contains("https:") && !raw.contains("mozilla"));
            break done;
        }
        assert!(
            Instant::now() < limit,
            "both public transfers should finish"
        );
        sleep(Duration::from_millis(80));
    };
    assert!(!visible(fly));
    assert_eq!(records[0].name, "t-rex-roar.mp3");
    assert_eq!(records[1].name, "flower.mp4");
    for item in &records {
        assert_eq!(item.result, Outcome::Saved);
        assert_eq!(item.path.as_ref(), Some(&base.join(&item.name)));
        let bytes = fs::metadata(base.join(&item.name)).unwrap().len();
        assert_eq!(bytes, item.bytes);
        assert!(bytes > 1000);
        eprintln!("{} saved {} bytes", item.name, bytes);
    }
    assert!(
        fs::read_dir(&base)
            .unwrap()
            .flatten()
            .all(|e| e.path().extension().is_none_or(|x| x != "part"))
    );
    send(control, WM_CLOSE, 0, 0);
    wait(|| owned.0.try_wait().unwrap().is_some());
    for name in ["flower.mp4", "t-rex-roar.mp3"] {
        fs::remove_file(base.join(name)).unwrap();
    }
    for path in [history, prefs] {
        fs::remove_file(path).unwrap();
    }
    let _ = fs::remove_dir(&data);
    let _ = fs::remove_dir(&base);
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
    click_player_cover(player);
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
    let ui = Ui::demo(SAMPLE_TIME);
    let page = Some(Page::Strip(Widget::Player));
    let dpi = unsafe { GetDpiForWindow(player) };
    let (w, h) = ui.size(page);
    let mut s = Surface::new(w, h, dpi).unwrap();
    let hits = ui.draw(&mut s, page, SAMPLE_TIME, None);
    let button = hits
        .0
        .iter()
        .find(|e| e.1 == Action::Control(barlets::media::Transport::Next))
        .unwrap()
        .0;
    let at = |offset| {
        point(
            scale(player, button.0 + button.2 - offset),
            scale(player, 20),
        )
    };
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
#[ignore = "isolated native taskbars: mirror reverse collapse and instant non-glance open"]
fn preview_roundtrip_collapses_back_to_hover_card_and_non_glance_opens_instantly() {
    let (_guard, owned) = synthetic();
    let mut motion = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut motion).cast(), 0) };
    let fly = find("Barlets.Smoke.Flyout.v1", &owned.0);

    // Part A: Widgets with hover mini-previews expand smoothly and mirror-collapse
    // back to the live hover preview when clicked again without closing.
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

        // 1st click: hover preview -> full card.
        let mut grow_sizes = vec![from];
        click(strip, 6, 20);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_millis(460) {
            assert!(
                visible(mini) || visible(fly),
                "gap during forward expand for {part}"
            );
            if visible(fly) {
                let r = rect(fly);
                assert!(r.bottom <= rect(strip).top);
                let size = (r.right - r.left, r.bottom - r.top);
                if grow_sizes.last() != Some(&size) {
                    grow_sizes.push(size);
                }
            }
            sleep(Duration::from_millis(4));
        }
        assert!(
            visible(fly) && !visible(mini),
            "{part} did not finish expanding"
        );
        let expanded = *grow_sizes.last().unwrap();
        assert!(expanded.0 > from.0 && expanded.1 > from.1);
        if motion != 0 {
            assert!(
                grow_sizes.len() >= 5,
                "expected smooth forward sizes for {part}: {grow_sizes:?}"
            );
            assert!(
                grow_sizes
                    .windows(2)
                    .all(|s| s[0].0 <= s[1].0 && s[0].1 <= s[1].1),
                "non-monotone forward sizes for {part}: {grow_sizes:?}"
            );
        }

        // 2nd click without closing: full card -> mirror-reverse collapse back to hover preview.
        let mut shrink_sizes = vec![expanded];
        click(strip, 6, 20);
        let t1 = Instant::now();
        while t1.elapsed() < Duration::from_millis(460) {
            assert!(
                visible(fly) || visible(mini),
                "1-frame gap during reverse collapse for {part}"
            );
            if visible(fly) {
                let r = rect(fly);
                assert!(
                    r.bottom <= rect(strip).top,
                    "{part} crossed taskbar during collapse: {} vs {}",
                    r.bottom,
                    rect(strip).top
                );
                let size = (r.right - r.left, r.bottom - r.top);
                if shrink_sizes.last() != Some(&size) {
                    shrink_sizes.push(size);
                }
            }
            if visible(mini) {
                assert!(rect(mini).bottom <= rect(strip).top);
            }
            sleep(Duration::from_millis(4));
        }
        eprintln!("{part} reverse collapse sizes: {shrink_sizes:?}");
        assert!(
            !visible(fly) && visible(mini),
            "{part} did not land cleanly back on hover preview"
        );
        let landed = rect(mini);
        assert_eq!(
            (landed.right - landed.left, landed.bottom - landed.top),
            from,
            "{part} landed mini-preview geometry mismatch"
        );
        if motion != 0 {
            assert!(
                shrink_sizes.len() >= 5,
                "expected smooth reverse collapse sizes for {part}: {shrink_sizes:?}"
            );
            assert!(
                shrink_sizes
                    .windows(2)
                    .all(|s| s[0].0 >= s[1].0 && s[0].1 >= s[1].1),
                "non-monotone reverse collapse sizes for {part}: {shrink_sizes:?}"
            );
        }

        // 3rd click: landed hover preview re-expands smoothly back into the full card.
        click(strip, 6, 20);
        let t2 = Instant::now();
        while t2.elapsed() < Duration::from_millis(460) {
            assert!(
                visible(fly) || visible(mini),
                "gap during re-expand for {part}"
            );
            sleep(Duration::from_millis(4));
        }
        assert!(visible(fly) && !visible(mini), "{part} failed to re-expand");
        let reopened = rect(fly);
        assert_eq!(
            (
                reopened.right - reopened.left,
                reopened.bottom - reopened.top
            ),
            expanded
        );
        key(fly, VK_ESCAPE);
        wait(|| !visible(fly));
        send(strip, 0x02a3, 0, 0);
        wait(|| !visible(mini));
    }

    // Part B: Widgets/menus without hover mini-previews open immediately at full landed size.
    let player = find("Barlets.Smoke.v1.Player", &owned.0);
    wait(|| visible(player));
    send(player, WM_RBUTTONUP, 0, 0);
    let panel = Panel::settings(fly, Section::Player, Detail::Main).tab(Section::Panel);
    panel.click(Action::Mixer);
    panel.click(Action::Speed);
    let mixer = find("Barlets.Smoke.v1.Mixer", &owned.0);
    let speed = find("Barlets.Smoke.v1.Speed", &owned.0);
    wait(|| visible(mixer) && visible(speed));
    key(fly, VK_ESCAPE);
    wait(|| !visible(fly));

    let checks: [(&str, HWND, bool, Page); 4] = [
        ("Player", player, false, Page::Media),
        ("Mixer", mixer, false, Page::Mixer),
        ("Speed", speed, false, Page::Speed),
        ("Settings (right-click)", player, true, Page::Settings),
    ];
    for (label, strip, right_click, page) in checks {
        if right_click {
            send(strip, WM_RBUTTONUP, 0, 0);
        } else if strip == player {
            click_player_cover(player);
        } else {
            click(strip, 12, 20);
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while !visible(fly) {
            assert!(Instant::now() < deadline, "{label} did not become visible");
            sleep(Duration::from_millis(1));
        }
        let first_rect = rect(fly);
        let first_size = (
            first_rect.right - first_rect.left,
            first_rect.bottom - first_rect.top,
        );
        let dpi = unsafe { GetDpiForWindow(fly) };
        let area = work_area(fly);
        let mut ui = Ui::demo(SAMPLE_TIME);
        ui.cfg.mixer = true;
        ui.cfg.speed = true;
        ui.section = Section::Player;
        ui.max_width = dip(area.right - area.left, dpi) - 24;
        ui.max_height = dip(area.bottom - area.top, dpi) - 24;
        let (w, h) = ui.size(Some(page));
        let expected = (px(w, dpi), px(h, dpi));
        assert_eq!(
            first_size, expected,
            "{label} animated instead of opening directly at full landed size"
        );
        assert!(
            owned_window(null_mut(), "Barlets.Smoke.v1.Glance", &owned.0)
                .is_none_or(|h| !visible(h)),
            "{label} unexpectedly opened a glance preview"
        );
        sleep(Duration::from_millis(120));
        let settled = rect(fly);
        assert_eq!(
            (settled.right - settled.left, settled.bottom - settled.top),
            expected,
            "{label} changed size after opening"
        );
        key(fly, VK_ESCAPE);
        wait(|| !visible(fly));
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
    let appearance = settings.tab(Section::Appearance);
    appearance.click(Action::ThinIcons(true));
    appearance.click(Action::ThinIcons(false));
    let music = appearance.tab(Section::Player);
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
    let group = player_strip(player, true, 3);
    group.click(Action::OpenPlayer(Ui::demo(SAMPLE_TIME).track.session_id));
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
