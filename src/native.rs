//! Native resources live on the window thread and are never passed to data providers.
use barlets::{
    canvas::{Surface, dip, px},
    model::anchor,
    storage::wide,
    view::{Action, Hits, Page, Ui},
};
use std::{
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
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
}
impl Window {
    pub fn new(class: &str, proc: WNDPROC, popup: bool) -> Option<Self> {
        let name = wide(class);
        // Only these two registered classes call our procedure. No pointers to stack data are stored.
        let raw = unsafe {
            let instance = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: name.as_ptr(),
                style: if popup { CS_DROPSHADOW } else { 0 },
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return None;
            }
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_TOPMOST | if popup { 0 } else { WS_EX_NOACTIVATE },
                name.as_ptr(),
                wide(if popup {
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
        })
    }
    pub fn rect(&self) -> RECT {
        let mut r = RECT::default();
        unsafe {
            GetWindowRect(self.raw, &mut r);
        }
        r
    }
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.raw) != 0 }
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
        unsafe {
            InvalidateRect(self.raw, null(), 0);
        }
    }
    pub fn paint(&mut self, ui: &Ui, page: Option<Page>, now: i64) {
        // BeginPaint and EndPaint are paired even on allocation failure.
        unsafe {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(self.raw, &mut ps);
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
                if !dc.is_null() {
                    s.present(dc);
                }
            }
            EndPaint(self.raw, &ps);
        }
    }
    pub fn show(&mut self, point: POINT, size: (i32, i32), dpi: u32, activate: bool, strip: bool) {
        self.dpi = dpi;
        let (w, h) = (px(size.0, dpi), px(size.1, dpi));
        // SetWindowRgn takes ownership on success. Never release a region it owns.
        unsafe {
            let d = px(if strip { 22 } else { 34 }, dpi);
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, d, d);
            if !region.is_null() && SetWindowRgn(self.raw, region, 0) == 0 {
                DeleteObject(region);
            }
            let border = DWMWA_COLOR_NONE;
            DwmSetWindowAttribute(
                self.raw,
                DWMWA_BORDER_COLOR as u32,
                (&raw const border).cast(),
                4,
            );
            SetWindowPos(
                self.raw,
                HWND_TOPMOST,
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
pub fn strip_position(pos: Option<(i32, i32)>, size: (i32, i32)) -> (POINT, u32) {
    let (x, y) = pos.unwrap_or((0, 0));
    let (info, dpi) = monitor(POINT { x, y });
    let bounds = info.rcMonitor;
    let work = info.rcWork;
    let (w, h) = (px(size.0, dpi), px(size.1, dpi));
    let gap = px(10, dpi);
    let (x, y) = if pos.is_some() {
        // If the user dragged onto the horizontal taskbar, align the strip with its centre.
        let center = y + h / 2;
        let y = if bounds.bottom > work.bottom && center >= work.bottom {
            (bounds.bottom + work.bottom - h) / 2
        } else if bounds.top < work.top && center < work.top {
            (bounds.top + work.top - h) / 2
        } else {
            y
        };
        (x, y)
    } else {
        (work.right - w - gap, work.bottom - h - gap)
    };
    (
        POINT {
            x: x.clamp(bounds.left, (bounds.right - w).max(bounds.left)),
            y: y.clamp(bounds.top, (bounds.bottom - h).max(bounds.top)),
        },
        dpi,
    )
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
pub fn system_motion() -> bool {
    let mut enabled = 1i32;
    unsafe {
        SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0);
    }
    enabled != 0
}
pub fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p);
    }
    p
}
pub fn fullscreen() -> bool {
    let mut state = 0;
    unsafe {
        SHQueryUserNotificationState(&mut state);
    }
    matches!(state, QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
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
        let mut rgba = [0u32; 32 * 32];
        let mut mask = [0xffu8; 32 * 4];
        for (x, height, color) in [
            (3, 16, 0xffc5acff),
            (13, 28, 0xffc0f76a),
            (23, 20, 0xffffa287),
        ] {
            for y in 16 - height / 2..16 + height / 2 {
                for col in x..x + 6 {
                    let i = y * 32 + col;
                    rgba[i] = color;
                    mask[i / 8] &= !(1 << (7 - i % 8));
                }
            }
        }
        let tip = wide("Barlets  ·  Лимиты, музыка и заряд");
        data.szTip[..tip.len()].copy_from_slice(&tip);
        // 32×32 pixel XOR data and one-bit AND mask remain valid through CreateIcon.
        unsafe {
            data.hIcon = CreateIcon(
                GetModuleHandleW(null()),
                32,
                32,
                1,
                32,
                mask.as_ptr(),
                rgba.as_ptr().cast(),
            );
            if data.hIcon.is_null() {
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
