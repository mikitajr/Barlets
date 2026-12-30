//! Native single-screen setup, repair and removal. Painting and UI state
//! remain on this thread. Filesystem, COM and readiness work run off-thread.
use crate::{
    appearance::{Screen, W},
    desktop::Windows,
    files::{Bundle, Error, Options, Result, Slot, State},
    form::{Control, Effect, Form, Key, Phase, WizardMode},
    shell,
    transaction::{self, Request},
};
use barlets::{
    canvas::{dip, px},
    i18n::{Language, set_language},
    storage::wide,
    usage,
};
use std::{
    cell::RefCell,
    process::Command,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};
const CLASS: &str = "Barlets.Setup.v1";

#[derive(Clone, Copy)]
pub enum Job {
    Install(&'static Bundle<'static>),
    Remove(Slot),
    #[cfg(test)]
    Preview,
}
impl Job {
    fn form(self) -> Result<Screen> {
        #[cfg(test)]
        if matches!(self, Self::Preview) {
            return Ok(Screen::new(
                Form::new(WizardMode::Install, false, false).with_reports(true, false),
                None,
            ));
        }
        let tree = shell::tree()?;
        let state = tree.read()?;
        let mode = match self {
            Self::Install(_) if state.is_some() => WizardMode::Repair,
            Self::Install(_) => WizardMode::Install,
            Self::Remove(slot) if state.is_some_and(|s| s.active == slot) => WizardMode::Remove,
            Self::Remove(_) => return Err(Error::Conflict),
            #[cfg(test)]
            Self::Preview => unreachable!(),
        };
        let options = state.map(|s: State| s.options).unwrap_or_default();
        let saved =
            mode == WizardMode::Repair && state.is_some_and(|s| tree.reports_enabled(s.active));
        let mut screen = Screen::new(
            Form::new(mode, options.startup, options.desktop)
                .with_reports(usage::available(), saved),
            state.map(|s| s.active),
        );
        if mode == WizardMode::Install {
            screen.portable_pid = crate::desktop::portable_offer(barlets::storage::CLASS);
        }
        Ok(screen)
    }
    fn execute(self, request: Request, portable_pid: Option<u32>) -> Result<()> {
        match self {
            Self::Install(b) => {
                let mut system = Windows::interactive(portable_pid);
                let result = transaction::install(&shell::tree()?, &mut system, b, request);
                if result.is_err() {
                    system.restore_portable()?;
                }
                result.map(|_| ())
            }
            Self::Remove(slot) => {
                transaction::uninstall(&shell::tree()?, &mut Windows::default(), slot)
            }
            #[cfg(test)]
            Self::Preview => Ok(()),
        }
    }
}
struct App {
    screen: Screen,
    job: Job,
    dpi: u32,
    down: Option<Control>,
    wait: Option<Receiver<Result<()>>>,
    motion: bool,
}
thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}
fn fit(dpi: u32, area: &RECT, height: i32) -> u32 {
    let mw = (area.right - area.left - 16).max(0) as u32 * 96 / W as u32;
    let mh = (area.bottom - area.top - 16).max(0) as u32 * 96 / height as u32;
    dpi.min(mw).min(mh).clamp(48, 768)
}
fn area_for(window: HWND) -> RECT {
    // Use this monitor's work area, including negative secondary offsets.
    let mut m = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut m);
    }
    m.rcWork
}
fn animations() -> bool {
    let mut on = 0i32;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) != 0
            && on != 0
    }
}
impl App {
    fn draw(&self, window: HWND) -> bool {
        // This UI thread exclusively owns the layered window.
        self.screen
            .draw(self.dpi)
            .is_some_and(|s| unsafe { s.present(window) })
    }
    fn complete(&mut self, window: HWND, result: Result<()>) {
        unsafe {
            KillTimer(window, 1);
        }
        self.wait = None;
        self.screen.form.finish(result.is_ok());
        self.screen.error = result.err();
        self.screen.hover = None;
        self.draw(window);
    }
    fn act(&mut self, window: HWND, effect: Effect, primary: bool) {
        match effect {
            Effect::None => {
                self.draw(window);
            }
            Effect::Dismiss => {
                if primary
                    && self.screen.form.phase == Phase::Done
                    && matches!(self.job, Job::Install(_))
                    && let Ok(tree) = shell::tree()
                    && tree.read().ok().flatten().is_some()
                {
                    let _ = Command::new(tree.launcher()).arg("--settings").spawn();
                }
                unsafe {
                    PostQuitMessage(0);
                }
            }
            Effect::Submit => {
                let (tx, rx) = mpsc::channel();
                let options = Options {
                    startup: self.screen.form.startup,
                    desktop: self.screen.form.desktop,
                };
                let request = Request::Interactive {
                    options,
                    shown: self.screen.current,
                    reports: self.screen.form.reports.unwrap_or(false),
                };
                let job = self.job;
                let portable_pid = self.screen.portable_pid;
                self.screen.hover = None;
                self.draw(window);
                // Only the active transaction needs a timer. No window handle or
                // pointer crosses the thread boundary, even during cancellation.
                if unsafe { SetTimer(window, 1, if self.motion { 50 } else { 150 }, None) } == 0 {
                    self.complete(window, Err(Error::Io));
                    return;
                }
                if thread::Builder::new()
                    .name("setup".into())
                    .spawn(move || {
                        let _ = tx.send(job.execute(request, portable_pid));
                    })
                    .is_ok()
                {
                    self.wait = Some(rx);
                } else {
                    self.complete(window, Err(Error::Io));
                }
            }
        }
    }
    fn handle(&mut self, window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let at = |value: isize| (value as i16 as i32, (value >> 16) as i16 as i32);
        let (x, y) = at(l);
        let hit = |s: &Self| s.screen.hit(dip(x, s.dpi), dip(y, s.dpi));
        match msg {
            WM_NCHITTEST => {
                let mut pt = POINT { x, y };
                unsafe {
                    ScreenToClient(window, &mut pt);
                }
                let lx = dip(pt.x, self.dpi);
                let ly = dip(pt.y, self.dpi);
                return Some(if ly < 60 && self.screen.hit(lx, ly).is_none() {
                    HTCAPTION
                } else {
                    HTCLIENT
                } as isize);
            }
            WM_NCLBUTTONDBLCLK => {}
            WM_SETCURSOR if self.screen.hover.is_some() && l as u16 == HTCLIENT as u16 => {
                unsafe {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
                return Some(1);
            }
            WM_MOUSEMOVE => {
                let next = hit(self);
                if self.screen.hover.is_none() && next.is_some() {
                    let mut leave = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: window,
                        dwHoverTime: 0,
                    };
                    unsafe {
                        TrackMouseEvent(&mut leave);
                    }
                }
                if next != self.screen.hover {
                    self.screen.hover = next;
                    self.draw(window);
                }
            }
            windows_sys::Win32::UI::Controls::WM_MOUSELEAVE => {
                if self.screen.hover.take().is_some() {
                    self.draw(window);
                }
            }
            WM_LBUTTONDOWN => {
                self.down = hit(self);
                if self.down.is_some() {
                    unsafe {
                        SetCapture(window);
                    }
                }
                if self.screen.form.focus.take().is_some() {
                    self.draw(window);
                }
            }
            WM_LBUTTONUP => {
                let down = self.down.take();
                if down.is_some() {
                    unsafe {
                        ReleaseCapture();
                    }
                }
                if let Some(c) = down
                    && Some(c) == hit(self)
                {
                    let effect = self.screen.form.activate(c);
                    self.act(window, effect, c == Control::Primary);
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                self.down = None;
            }
            WM_KEYDOWN => {
                let key = match w as u16 {
                    VK_TAB => Key::Tab(unsafe { GetKeyState(VK_SHIFT as i32) } < 0),
                    VK_RETURN => Key::Enter,
                    VK_SPACE => Key::Space,
                    VK_ESCAPE => Key::Escape,
                    _ => return None,
                };
                if l & (1 << 30) == 0 || matches!(key, Key::Tab(_)) {
                    self.screen.hover = None;
                    let primary = matches!(key, Key::Enter | Key::Space)
                        && self.screen.form.focus.is_none_or(|c| c == Control::Primary);
                    let effect = self.screen.form.key(key);
                    self.act(window, effect, primary);
                }
            }
            WM_TIMER if w == 1 => match self.wait.as_ref()?.try_recv() {
                Ok(v) => self.complete(window, v),
                Err(TryRecvError::Disconnected) => self.complete(window, Err(Error::Io)),
                Err(TryRecvError::Empty) if self.motion => {
                    self.screen.frame = self.screen.frame.wrapping_add(2);
                    self.draw(window);
                }
                Err(TryRecvError::Empty) => {}
            },
            WM_CLOSE => {
                let effect = self.screen.form.key(Key::Escape);
                self.act(window, effect, false);
            }
            WM_DPICHANGED if l != 0 => {
                // Windows passes a RECT valid for the duration of this message.
                let rect = unsafe { *(l as *const RECT) };
                self.dpi = fit(w as u16 as u32, &area_for(window), self.screen.height());
                unsafe {
                    SetWindowPos(
                        window,
                        null_mut(),
                        rect.left,
                        rect.top,
                        px(W, self.dpi),
                        px(self.screen.height(), self.dpi),
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.draw(window);
            }
            WM_SETTINGCHANGE => {
                self.motion = animations();
            }
            _ => return None,
        }
        Some(0)
    }
}
unsafe extern "system" fn procedure(window: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Win32 sends nested messages on capture and size changes. Do not enter
    // mutable Rust state twice in the same stack.
    let answer = APP.with(|s| s.try_borrow_mut().ok()?.as_mut()?.handle(window, msg, w, l));
    answer.unwrap_or_else(|| unsafe { DefWindowProcW(window, msg, w, l) })
}

// Read just the preference, with the same size limit as the main app.
// Unknown options in an older or newer settings file are immaterial.
fn saved_language(reader: impl std::io::Read) -> Option<Language> {
    #[derive(serde::Deserialize)]
    struct Preference {
        language: Language,
    }
    let bytes = barlets::storage::bounded(reader).ok()?;
    Some(serde_json::from_slice::<Preference>(&bytes).ok()?.language)
}

pub fn show(job: Job) -> Result<()> {
    set_language(Language::System);
    let screen = job.form()?;
    #[cfg(not(test))]
    if (screen.current.is_some() || screen.portable_pid.is_some())
        && let Ok(folder) = barlets::storage::folder()
        && let Ok(file) = std::fs::File::open(folder.join("settings.json"))
        && let Some(language) = saved_language(file)
    {
        set_language(language);
    }
    let name = wide(CLASS);
    // All HWNDs and class registrations are released before this thread exits.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let module = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: module,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: LoadIconW(module, 1usize as _),
            lpszClassName: name.as_ptr(),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::Shell);
        }
        let caption = if matches!(job, Job::Remove(_)) {
            barlets::tr!(setup_remove_caption)
        } else {
            barlets::tr!(setup_install_caption)
        };
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_APPWINDOW,
            name.as_ptr(),
            wide(caption).as_ptr(),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            0,
            0,
            1,
            1,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if window.is_null() {
            UnregisterClassW(name.as_ptr(), module);
            return Err(Error::Shell);
        }
        let area = area_for(window);
        let dpi = fit(GetDpiForWindow(window).max(96), &area, screen.height());
        let (width, height) = (px(W, dpi), px(screen.height(), dpi));
        let x = area.left + (area.right - area.left - width) / 2;
        let y = area.top + (area.bottom - area.top - height) / 2;
        SetWindowPos(
            window,
            null_mut(),
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let app = App {
            screen,
            job,
            dpi,
            down: None,
            wait: None,
            motion: animations(),
        };
        let mut result = Err(Error::Shell);
        if app.draw(window) {
            APP.with(|s| s.replace(Some(app)));
            ShowWindow(window, SW_SHOWNORMAL);
            SetForegroundWindow(window);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            // The wizard has already shown any operation error inline. Closing
            // that screen is an explicit dismissal, not a second error dialog.
            APP.with(|s| s.take());
            result = Ok(());
        }
        DestroyWindow(window);
        UnregisterClassW(name.as_ptr(), module);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_reads_only_a_valid_bounded_language_preference() {
        assert_eq!(
            saved_language(br#"{"language":"en","future_option":42}"#.as_slice()),
            Some(Language::En)
        );
        for sample in ["{}", r#"{"language":"unknown"}"#, "unreadable"] {
            assert_eq!(saved_language(sample.as_bytes()), None);
        }
        let oversized = format!(
            r#"{{"language":"en","padding":"{}"}}"#,
            " ".repeat(barlets::storage::LIMIT as usize)
        );
        assert_eq!(saved_language(oversized.as_bytes()), None);
    }
    #[test]
    fn short_screens_do_not_hide_either_button() {
        for work in [430, 505, 720, 1080, 1800] {
            let area = RECT {
                left: -900,
                right: 0,
                top: -600,
                bottom: -600 + work,
            };
            for h in [crate::appearance::H, Job::Preview.form().unwrap().height()] {
                let dpi = fit(192, &area, h);
                assert!(px(h, dpi) <= work - 16 && px(W, dpi) <= 884);
            }
        }
    }
    #[test]
    #[ignore = "Opens an isolated setup window, with file and shell operations disabled"]
    fn native_setup_uses_real_input_and_closes() {
        use std::time::{Duration, Instant};
        let check = thread::spawn(|| {
            let until = Instant::now() + Duration::from_secs(8);
            let window = loop {
                assert!(Instant::now() < until);
                thread::sleep(Duration::from_millis(50));
                let hwnd = unsafe { FindWindowW(wide(CLASS).as_ptr(), null()) };
                let mut pid = 0;
                if !hwnd.is_null()
                    && unsafe {
                        GetWindowThreadProcessId(hwnd, &mut pid);
                        IsWindowVisible(hwnd) != 0
                    }
                    && pid == std::process::id()
                {
                    break hwnd;
                }
            };
            let mut r = RECT::default();
            unsafe {
                GetWindowRect(window, &mut r);
            }
            let height = Job::Preview.form().unwrap().height();
            let dpi = fit(
                unsafe { GetDpiForWindow(window) },
                &area_for(window),
                height,
            );
            let x = px(370, dpi);
            let y = px(height - 43, dpi);
            unsafe {
                PostMessageW(window, WM_KEYDOWN, VK_TAB as usize, 0);
                PostMessageW(window, WM_KEYDOWN, VK_SPACE as usize, 0);
                for m in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                    PostMessageW(window, m, 0, ((y << 16) | x) as isize);
                }
            }
            thread::sleep(Duration::from_millis(750));
            unsafe {
                PostMessageW(window, WM_KEYDOWN, VK_ESCAPE as usize, 0);
            }
            assert_eq!(r.right - r.left, px(W, dpi));
            assert_eq!(r.bottom - r.top, px(height, dpi));
        });
        show(Job::Preview).unwrap();
        check.join().unwrap();
    }
}
