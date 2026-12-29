//! Windows provides separate taskbar parents. Retain geometry only between
//! shell events, and never query Explorer from an animation tick.
use super::*;
use barlets::screens::{Display, Screen};

#[derive(Default)]
pub struct Desktop {
    pub displays: [Display; 2],
    pub bars: [Option<Taskbar>; 2],
}

unsafe extern "system" fn collect(mon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: EnumDisplayMonitors invokes this synchronously with a live exclusive array.
    let displays = unsafe { &mut *(data as *mut [Display; 2]) };
    if unsafe { GetMonitorInfoW(mon, &mut info) } == 0 {
        return 1;
    }
    let r = info.rcMonitor;
    let (width, height) = (r.right - r.left, r.bottom - r.top);
    if width <= 0 || height <= 0 {
        return 1;
    }
    let slot = if info.dwFlags & MONITORINFOF_PRIMARY != 0 {
        0
    } else {
        1
    };
    let d = &mut displays[slot];
    // Two roles. If more monitors exist, choose the same additional display
    // irrespective of Windows' enumeration order, closest to the primary origin.
    let key = |x: i32, y: i32| (i64::from(x).abs() + i64::from(y).abs(), x, y);
    if !d.connected() || key(r.left, r.top) < key(d.x, d.y) {
        let (mut dpi, mut other) = (96, 96);
        unsafe {
            GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut other);
        }
        *d = Display {
            x: r.left,
            y: r.top,
            width,
            height,
            dpi: dpi.clamp(96, 768),
            taskbar: false,
        };
    }
    1
}
impl Desktop {
    pub fn inspect() -> Self {
        let mut desk = Self::default();
        // Only accept secondary bars from the same shell process as the primary.
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(collect),
                &raw mut desk.displays as LPARAM,
            );
            let main = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
            let mut pid = 0;
            if main.is_null() || GetWindowThreadProcessId(main, &mut pid) == 0 || pid == 0 {
                return desk;
            }
            desk.bars[0] = Taskbar::inspect(main, Screen::Primary);
            desk.displays[0].taskbar = desk.bars[0].is_some();
            let second = &mut desk.displays[1];
            if second.connected() {
                let (x, y) = second.midpoint();
                let target = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL);
                let name = wide("Shell_SecondaryTrayWnd");
                let mut after = null_mut();
                for _ in 0..32 {
                    after = FindWindowExW(null_mut(), after, name.as_ptr(), null());
                    if after.is_null() {
                        break;
                    }
                    let mut owner = 0;
                    GetWindowThreadProcessId(after, &mut owner);
                    if owner == pid
                        && !target.is_null()
                        && MonitorFromWindow(after, MONITOR_DEFAULTTONEAREST) == target
                        && let Some(bar) = Taskbar::inspect(after, Screen::Secondary)
                    {
                        desk.bars[1] = Some(bar);
                        second.taskbar = true;
                        break;
                    }
                }
            }
        }
        desk
    }
    pub fn exposed(&self) -> [bool; 2] {
        let mut state = 0;
        if unsafe { SHQueryUserNotificationState(&mut state) } >= 0
            && matches!(
                state,
                QUNS_BUSY
                    | QUNS_RUNNING_D3D_FULL_SCREEN
                    | QUNS_NOT_PRESENT
                    | QUNS_PRESENTATION_MODE
            )
        {
            return [false; 2];
        }
        std::array::from_fn(|i| {
            self.bars[i].as_ref().is_some_and(|b| {
                let mut r = RECT::default();
                let d = self.displays[i];
                unsafe {
                    IsWindowVisible(b.raw) != 0
                        && GetWindowRect(b.raw, &mut r) != 0
                        && barlets::model::on_screen(r.top, r.bottom, d.y, d.y + d.height)
                }
            })
        })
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
    fn inspect(raw: HWND, screen: Screen) -> Option<Self> {
        // Read direct child rectangles only. No UI Automation, input hooks or hidden item titles.
        unsafe {
            let secondary = screen == Screen::Secondary;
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
                    "ReBarWindow32" | "MSTaskSwWClass" | "WorkerW"
                        if secondary || name == "ReBarWindow32" =>
                    {
                        // ReBar excludes Start, Search and overflow controls on Windows 11.
                        // Leave a conservative guard on both sides of the reported task list.
                        center = true;
                        guard = px(164, dpi);
                    }
                    _ => {}
                }
                blocked.push(barlets::layout::Span(l - guard, r + guard));
            }
            if secondary {
                // In the secondary XAML bar, neither clock nor widgets has a child HWND.
                // Leave their corners free even on builds exposing only the app list.
                blocked.push(barlets::layout::Span(0, px(68, dpi)));
                blocked.push(barlets::layout::Span(width - px(152, dpi), width));
            }
            if !center || (!secondary && !tray) {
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
