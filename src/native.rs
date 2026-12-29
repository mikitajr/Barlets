//! Native resources live on the window thread and are never passed to data providers.
pub mod clipboard;
use barlets::{
    canvas::{Surface, dip, px},
    model::anchor,
    storage::wide,
    view::{Action, Hits, Page, Ui},
};
use std::{
    cell::Cell,
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
};
pub const TRAY: u32 = WM_APP + 2;
pub struct Window {
    pub raw: HWND,
    pub dpi: u32,
    pub hits: Hits,
    pub focus: Option<Action>,
    canvas: Option<Surface>,
    queued: Cell<bool>,
    opacity: u8,
    embedded: bool,
    class: String,
}

pub const RENDER: u32 = WM_APP + 12;
impl Window {
    pub fn new(class: &str, proc: WNDPROC, popup: bool) -> Option<Self> {
        Self::create(class, proc, popup, false)
    }
    pub fn notification(class: &str, proc: WNDPROC) -> Option<Self> {
        Self::create(class, proc, true, true)
    }
    fn create(class: &str, proc: WNDPROC, popup: bool, notice: bool) -> Option<Self> {
        let name = wide(class);
        let raw = unsafe {
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return None;
            }
            // The controller remains hidden. Only explicit cards acquire focus.
            CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | if popup {
                        WS_EX_TOPMOST | WS_EX_LAYERED | if notice { WS_EX_NOACTIVATE } else { 0 }
                    } else {
                        WS_EX_NOACTIVATE
                    },
                name.as_ptr(),
                wide(if notice {
                    "Barlets • Уведомление"
                } else if popup {
                    "Barlets • Подробности"
                } else {
                    "Barlets"
                })
                .as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if raw.is_null() {
            return None;
        }
        Some(Self {
            raw,
            dpi: 96,
            hits: Default::default(),
            focus: None,
            canvas: None,
            queued: Cell::new(false),
            opacity: 255,
            embedded: false,
            class: class.into(),
        })
    }
    pub fn slot(class: String, proc: WNDPROC) -> Self {
        let name = wide(&class);
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: GetModuleHandleW(null()),
                hCursor: LoadCursorW(null_mut(), IDC_HAND),
                lpszClassName: name.as_ptr(),
                ..Default::default()
            };
            RegisterClassW(&wc);
        }
        Self {
            raw: null_mut(),
            dpi: 96,
            hits: Default::default(),
            focus: None,
            canvas: None,
            queued: Cell::new(false),
            opacity: 255,
            embedded: true,
            class,
        }
    }
    fn valid(&self) -> bool {
        if self.raw.is_null() {
            return false;
        }
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(self.raw, &mut pid);
        }
        pid == std::process::id()
    }
    pub fn dock(&mut self, bar: &Taskbar, x: Option<i32>, size: (i32, i32)) {
        let Some(x) = x else {
            self.hide();
            return;
        };
        if !self.valid() || unsafe { GetAncestor(self.raw, GA_PARENT) } != bar.raw {
            self.destroy();
            // The child is owned and rendered by Barlets. No code runs inside Explorer,
            // no Explorer-owned HWND is reparented or resized. The OS clips it to its parent.
            unsafe {
                self.raw = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_NOPARENTNOTIFY,
                    wide(&self.class).as_ptr(),
                    wide("Barlets").as_ptr(),
                    WS_CHILD | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    bar.raw,
                    null_mut(),
                    GetModuleHandleW(null()),
                    null(),
                )
            }
            if self.raw.is_null() {
                eprintln!("child failed {}", std::io::Error::last_os_error());
                return;
            }
        }
        self.show(
            POINT {
                x,
                y: (bar.height - px(size.1, bar.dpi)) / 2,
            },
            size,
            bar.dpi,
            false,
        );
    }
    pub fn slide(&self, x: i32) {
        if self.visible() {
            // x is a taskbar-client coordinate projected into an unoccupied span.
            unsafe {
                let mut p = POINT::default();
                ClientToScreen(self.raw, &mut p);
                ScreenToClient(GetAncestor(self.raw, GA_PARENT), &mut p);
                if p.x != x {
                    SetWindowPos(
                        self.raw,
                        null_mut(),
                        x,
                        p.y,
                        0,
                        0,
                        SWP_NOZORDER | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOSENDCHANGING,
                    );
                }
            }
        }
    }
    pub fn destroy(&mut self) {
        if self.valid() {
            unsafe {
                DestroyWindow(self.raw);
            }
        }
        self.raw = null_mut();
        self.queued.set(false);
        self.canvas = None;
        self.hits.0.clear();
    }
    pub fn rect(&self) -> RECT {
        let mut r = RECT::default();
        if self.valid() {
            unsafe {
                GetWindowRect(self.raw, &mut r);
            }
        }
        r
    }
    pub fn visible(&self) -> bool {
        self.valid() && unsafe { IsWindowVisible(self.raw) != 0 }
    }
    pub fn contains(&self, pt: POINT) -> bool {
        if !self.visible() {
            return false;
        }
        let r = self.rect();
        pt.x >= r.left && pt.x < r.right && pt.y >= r.top && pt.y < r.bottom
    }
    pub fn hit(&self, pos: isize) -> Option<Action> {
        self.hits.hit(
            dip(pos as i16 as i32, self.dpi),
            dip((pos >> 16) as i16 as i32, self.dpi),
        )
    }
    pub fn hide(&mut self) {
        if self.visible() {
            unsafe {
                ShowWindow(self.raw, SW_HIDE);
            }
        }
        self.canvas = None;
        self.hits.0.clear();
        self.focus = None;
    }
    pub fn repaint(&self) {
        if !self.queued.get() && self.visible() {
            self.queued
                .set(unsafe { PostMessageW(self.raw, RENDER, 0, 0) != 0 });
        }
    }
    pub fn has_sheen(&self) -> bool {
        self.canvas.as_ref().is_some_and(Surface::has_sheen) && self.visible()
    }
    pub fn shimmer(&mut self, frame: u32) -> bool {
        if self.queued.get() || !self.has_sheen() {
            return false;
        }
        if let Some(s) = self.canvas.as_mut()
            && s.shimmer(frame)
        {
            // The UI thread owns both handles. No full repaint for a successful update.
            if unsafe { s.present(self.raw) } {
                return true;
            }
            self.repaint();
        }
        false
    }
    pub fn animate(&mut self, ui: &Ui) {
        if !self.visible() {
            return;
        }
        if let Some(s) = self.canvas.as_mut() {
            ui.draw_motion(s, self.focus);
            // The UI thread owns both the backing DIB and the taskbar child.
            if unsafe { s.present(self.raw) } {
                return;
            }
        }
        self.repaint();
    }
    pub fn opacity(&mut self, value: u8) {
        if self.opacity == value {
            return;
        }
        self.opacity = value;
        if self.visible()
            && let Some(s) = self.canvas.as_ref()
        {
            // The backing surface is unchanged throughout the entire fade.
            unsafe {
                s.present_alpha(self.raw, value);
            }
        }
    }
    pub fn paint(&mut self, ui: &Ui, page: Option<Page>, now: i64) {
        self.queued.set(false);
        if !self.visible() {
            return;
        }
        let (w, h) = ui.size(page);
        let expected = (px(w, self.dpi) as usize, px(h, self.dpi) as usize);
        if self
            .canvas
            .as_ref()
            .is_none_or(|s| s.size() != expected || s.dpi != self.dpi)
        {
            self.canvas = Surface::new(w, h, self.dpi);
        }
        if let Some(s) = self.canvas.as_mut() {
            self.hits = ui.draw(s, page, now, self.focus);
            // Both the card and the taskbar elements are always layered, owned by this thread.
            if !unsafe { s.present_alpha(self.raw, self.opacity) } {
                eprintln!(
                    "Barlets could not present a native surface: {}",
                    std::io::Error::last_os_error()
                );
            }
        }
    }
    pub fn show(&mut self, point: POINT, size: (i32, i32), dpi: u32, activate: bool) {
        self.dpi = dpi;
        let (w, h) = (px(size.0, dpi), px(size.1, dpi));
        unsafe {
            let sibling = if self.embedded {
                HWND_TOP
            } else {
                HWND_TOPMOST
            };
            SetWindowPos(
                self.raw,
                sibling,
                point.x,
                point.y,
                w,
                h,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
            if activate {
                SetForegroundWindow(self.raw);
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(self.raw);
            }
        }
        self.repaint();
    }
}
pub struct Taskbar {
    pub raw: HWND,
    pub dpi: u32,
    pub height: i32,
    pub bounds: RECT,
    blocked: Vec<barlets::layout::Span>,
}
impl Taskbar {
    pub fn inspect() -> Option<Self> {
        // Read direct child rectangles only. No UI Automation, input hooks or hidden item titles.
        unsafe {
            let raw = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
            if raw.is_null() {
                return None;
            }
            let dpi = GetDpiForWindow(raw);
            let mut bounds = RECT::default();
            if GetWindowRect(raw, &mut bounds) == 0 || dpi == 0 {
                return None;
            }
            let height = bounds.bottom - bounds.top;
            let width = bounds.right - bounds.left;
            if width < height || height < px(32, dpi) || height > px(110, dpi) {
                return None;
            }
            let mut blocked = Vec::new();
            let mut center = false;
            let mut tray = false;
            let mut next = GetWindow(raw, GW_CHILD);
            for _ in 0..256 {
                let hwnd = next;
                if hwnd.is_null() {
                    break;
                }
                next = GetWindow(hwnd, GW_HWNDNEXT);
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid == std::process::id() || IsWindowVisible(hwnd) == 0 {
                    continue;
                }
                let mut r = RECT::default();
                if GetWindowRect(hwnd, &mut r) == 0
                    || r.right <= r.left
                    || r.bottom <= bounds.top
                    || r.top >= bounds.bottom
                {
                    continue;
                }
                let mut class = [0u16; 128];
                let len = GetClassNameW(hwnd, class.as_mut_ptr(), 128) as usize;
                let name = String::from_utf16_lossy(&class[..len]);
                let (l, r) = (r.left - bounds.left, r.right - bounds.left);
                let mut guard = 0;
                match name.as_str() {
                    "Windows.UI.Composition.DesktopWindowContentBridge"
                    | "Windows.UI.Input.InputSite.WindowClass" => continue,
                    "TrayNotifyWnd" => tray = true,
                    "ReBarWindow32" => {
                        // ReBar excludes Start, Search and overflow controls on Windows 11.
                        // Leave a conservative guard on both sides of the reported task list.
                        center = true;
                        guard = px(164, dpi);
                    }
                    _ => {}
                }
                blocked.push(barlets::layout::Span(l - guard, r + guard));
            }
            if !center || !tray {
                return None;
            }
            Some(Self {
                raw,
                dpi,
                height,
                bounds,
                blocked,
            })
        }
    }
    pub fn rail(&self, gap: u8) -> barlets::layout::Rail {
        barlets::layout::Rail::new(
            self.bounds.right - self.bounds.left,
            self.dpi,
            i32::from(gap),
            self.blocked.clone(),
        )
    }
}
pub fn light_taskbar() -> bool {
    use windows_sys::Win32::System::Registry::*;
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // Query only Windows' system colour preference, with a dark fallback.
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("SystemUsesLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    ok == 0 && value == 1
}
pub fn monitor(pt: POINT) -> (MONITORINFO, u32) {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut other) = (96, 96);
    unsafe {
        let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(mon, &mut info);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
    }
    (info, dpi.clamp(96, 768))
}
pub fn flyout_position(target: RECT, size: (i32, i32)) -> (POINT, u32) {
    let mid = POINT {
        x: (target.left + target.right) / 2,
        y: (target.bottom + target.top) / 2,
    };
    let (info, dpi) = monitor(mid);
    let area = info.rcWork;
    let gap = px(8, dpi);
    let (w, h) = (px(size.0, dpi), px(size.1, dpi));
    let x = anchor(mid.x, w, area.left + gap, area.right - gap);
    let above = target.top - gap - h;
    let y = if above >= area.top + gap {
        above
    } else {
        target.bottom + gap
    };
    let y = y.clamp(area.top + gap, (area.bottom - h - gap).max(area.top + gap));
    (POINT { x, y }, dpi)
}
/// Called on shell events, never on a frame tick. No window text is inspected.
pub fn taskbar_exposed() -> bool {
    unsafe {
        let bar = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
        let mut r = RECT::default();
        if bar.is_null() || IsWindowVisible(bar) == 0 || GetWindowRect(bar, &mut r) == 0 {
            return false;
        }
        let (screen, _) = monitor(POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        });
        if !barlets::model::on_screen(
            r.top,
            r.bottom,
            screen.rcMonitor.top,
            screen.rcMonitor.bottom,
        ) {
            return false;
        }
        let mut state = 0;
        SHQueryUserNotificationState(&mut state) < 0
            || !matches!(
                state,
                QUNS_BUSY
                    | QUNS_RUNNING_D3D_FULL_SCREEN
                    | QUNS_NOT_PRESENT
                    | QUNS_PRESENTATION_MODE
            )
    }
}
pub fn notifications_allowed() -> bool {
    let mut state = 0;
    // Ask the shell before showing unsolicited notifications, including presentation mode.
    unsafe {
        SHQueryUserNotificationState(&mut state) >= 0
            && matches!(state, QUNS_ACCEPTS_NOTIFICATIONS | QUNS_APP)
    }
}
pub fn system_motion() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0);
    }
    enabled != 0
}
pub fn mouse_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    // Use only the high bit, which reflects current physical state. No global
    // hooks, button capture or input redirection to the popup.
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2]
        .into_iter()
        .any(|b| unsafe { GetAsyncKeyState(b as i32) < 0 })
}
pub fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p);
    }
    p
}
pub fn tray_rect(hwnd: HWND) -> RECT {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    let mut r = RECT::default();
    if unsafe { Shell_NotifyIconGetRect(&id, &mut r) } < 0 {
        let cur = cursor();
        return RECT {
            left: cur.x,
            top: cur.y,
            right: cur.x,
            bottom: cur.y,
        };
    }
    r
}
pub struct Tray(NOTIFYICONDATAW);
impl Tray {
    pub fn add(hwnd: HWND) -> Option<Self> {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_TIP | NIF_ICON | NIF_SHOWTIP,
            uCallbackMessage: TRAY,
            ..Default::default()
        };
        let tip = wide("Barlets  ·  Лимиты, музыка и заряд");
        data.szTip[..tip.len()].copy_from_slice(&tip);
        // Resource 1 contains native small sizes. LoadIconMetric returns a caller-owned icon.
        unsafe {
            use windows_sys::Win32::UI::Controls::{LIM_SMALL, LoadIconMetric};
            if LoadIconMetric(
                GetModuleHandleW(null()),
                std::ptr::without_provenance::<u16>(1),
                LIM_SMALL,
                &mut data.hIcon,
            ) < 0
                || data.hIcon.is_null()
            {
                return None;
            }
            let icon = Self(data);
            if Shell_NotifyIconW(NIM_ADD, &icon.0) == 0 {
                DestroyIcon(icon.0.hIcon);
                std::mem::forget(icon);
                return None;
            }
            let mut data = icon.0;
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            Shell_NotifyIconW(NIM_SETVERSION, &data);
            Some(icon)
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.0);
            DestroyIcon(self.0.hIcon);
        }
    }
}
