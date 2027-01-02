//! Native resources live on the window thread and are never passed to data providers.
pub mod clipboard;
pub(crate) mod placement;
use barlets::{
    canvas::{Expansion, PageSlide, Surface, dip, px},
    model::anchor,
    notice::motion::Frame,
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
    turn: Option<Box<(PageSlide, std::time::Instant)>>,
    expansion: Option<Box<(Expansion, std::time::Instant)>>,
    queued: Cell<bool>,
    popup: Option<Frame>,
    pub dock_width: i32,
    pub dock_height: i32,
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
                    barlets::tr!(app_notice)
                } else if popup {
                    barlets::tr!(app_details)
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
            turn: None,
            expansion: None,
            queued: Cell::new(false),
            popup: None,
            dock_width: 0,
            dock_height: 0,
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
            turn: None,
            expansion: None,
            queued: Cell::new(false),
            popup: None,
            dock_width: 0,
            dock_height: 0,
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
        self.dock_width = size.0;
        self.dock_height = size.1;
        let h_px = px(size.1, bar.dpi);
        let y = if size.1 > 40 {
            bar.height - h_px
        } else {
            (bar.height - h_px) / 2
        };
        self.show(POINT { x, y }, size, bar.dpi, false);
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
    pub fn place_at(&self, pt: POINT) {
        if self.visible() {
            let r = self.rect();
            if r.left != pt.x || r.top != pt.y {
                unsafe {
                    SetWindowPos(
                        self.raw,
                        null_mut(),
                        pt.x,
                        pt.y,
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
        self.turn = None;
        self.expansion = None;
        self.popup = None;
        self.canvas = None;
        self.hits = Hits::default();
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
    pub(super) fn point_link(&self, ui: &mut Ui, pos: isize, extend: bool) {
        if let Some(canvas) = &self.canvas {
            ui.download_click(canvas, dip(pos as i16 as i32, self.dpi), extend)
        }
    }
    pub(super) fn point_proxy(&self, ui: &mut Ui, pos: isize, extend: bool) {
        if let Some(canvas) = &self.canvas
            && let Some(line) = ui.download_panel.proxy.as_mut()
            && let Some((r, _)) = self.hits.0.iter().find(|(_, action)| {
                *action == Action::Download(barlets::view::DownloadAction::EditProxy)
            })
        {
            let width = |v: &str| canvas.text_width(v, 13, 500);
            let visible = line.viewport(r.2 - 17, width);
            let x = dip(pos as i16 as i32, self.dpi) - r.0 - 13;
            line.point(line.closest(x, visible, width), extend);
        }
    }
    pub fn hit(&self, pos: isize) -> Option<Action> {
        self.hits.hit(
            dip(pos as i16 as i32, self.dpi),
            dip((pos >> 16) as i16 as i32, self.dpi),
        )
    }
    pub fn hide(&mut self) {
        if self.valid() && unsafe { GetWindowLongW(self.raw, GWL_STYLE) } as u32 & WS_VISIBLE != 0 {
            unsafe {
                ShowWindow(self.raw, SW_HIDE);
            }
        }
        self.turn = None;
        self.expansion = None;
        self.popup = None;
        self.canvas = None;
        self.hits = Hits::default();
        self.focus = None;
    }
    pub fn render_pending(&self) -> bool {
        self.queued.get()
    }
    pub fn repaint(&self) {
        if !self.queued.get() && (self.popup.is_some() || self.visible()) {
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
    pub fn start_turn(&mut self, ui: &Ui, forward: bool, now: i64) -> bool {
        self.turn = None;
        if !self.visible() {
            return false;
        }
        let (w, h) = ui.size(Some(Page::Settings));
        let expected = (px(w, self.dpi) as usize, px(h, self.dpi) as usize);
        if self
            .canvas
            .as_ref()
            .is_none_or(|s| s.size() != expected || s.dpi != self.dpi)
        {
            // Opening the full gallery from a compact device card changes the
            // window size. Render the outgoing settings pane without flashing it.
            self.canvas = Surface::new(w, h, self.dpi);
            if let Some(s) = self.canvas.as_mut() {
                ui.draw(s, Some(Page::Settings), now, None);
            }
        }
        let Some(slide) = self
            .canvas
            .as_ref()
            .and_then(|s| PageSlide::start(s, ui.settings_pane(), forward))
        else {
            return false;
        };
        self.turn = Some(Box::new((slide, std::time::Instant::now())));
        true
    }
    pub fn turning(&self) -> bool {
        self.turn.is_some()
    }
    pub fn end_turn(&mut self) -> bool {
        if let Some(turn) = self.turn.take() {
            if let Some(s) = self.canvas.as_mut() {
                turn.0.frame(s, u32::MAX);
            }
            return true;
        }
        false
    }
    pub fn step_turn(&mut self) -> bool {
        if self.queued.get() {
            return true;
        }
        if !self.visible() {
            return false;
        }
        if let Some(turn) = &self.turn
            && let Some(s) = &mut self.canvas
        {
            let running = turn
                .0
                .frame(s, turn.1.elapsed().as_millis().min(1000) as u32);
            // The UI thread owns both handles. No text layout on animation ticks.
            return unsafe { s.present(self.raw) } && running;
        }
        false
    }
    pub fn selection(&mut self, thumb: (f32, f32)) -> bool {
        if self.queued.get() {
            return true;
        }
        if self.visible()
            && let Some(s) = self.canvas.as_mut()
            && s.step_selector(thumb)
        {
            // The window and the small cached mask both belong to the UI thread.
            return unsafe { s.present(self.raw) };
        }
        false
    }
    pub fn animate(&mut self, ui: &Ui) {
        if self.render_pending() || !self.visible() {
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
    /// Prepare a card while hidden. The first complete frame is submitted
    /// before showing the window, so the previous item's pixels cannot flash.
    pub fn show_popup(&mut self, frame: Frame, dpi: u32) {
        self.dpi = dpi;
        self.popup = Some(frame);
        self.repaint();
    }
    pub fn move_popup(&mut self, frame: Frame) {
        if self.popup.is_none() || self.popup == Some(frame) {
            return;
        }
        self.popup = Some(frame);
        if !self.queued.get()
            && let Some(surface) = self.canvas.as_ref()
        {
            // Reuse the original DIB. Only the screen point, bottom edge
            // and constant opacity change during a transition.
            if !Self::submit(self.raw, surface, Some(frame)) {
                self.repaint();
            }
        }
    }
    fn submit(hwnd: HWND, surface: &Surface, frame: Option<Frame>) -> bool {
        // Both taskbar children and top-level cards are layered and owned by this thread.
        unsafe {
            match frame {
                Some(Frame { x, y, alpha, trim }) => {
                    surface.present_layer(hwnd, alpha, Some(POINT { x, y }), trim)
                }
                None => surface.present(hwnd),
            }
        }
    }
    pub fn paint(&mut self, ui: &Ui, page: Option<Page>, now: i64) {
        if self.expanding() {
            // Keep the landing frame current if async data arrives mid-unfurl
            // without changing dimensions (size changes go through retarget_expanding).
            self.queued.set(false);
            if let Some(page) = page
                && let Some(surface) = self.canvas.as_mut()
            {
                let (w, h) = ui.size(Some(page));
                let expected = (px(w, self.dpi) as usize, px(h, self.dpi) as usize);
                if surface.size() == expected && surface.dpi == self.dpi {
                    self.hits = ui.draw(surface, Some(page), now, self.focus);
                    self.focus = self.focus.filter(|action| self.hits.contains(*action));
                }
            }
            return;
        }
        let (mut w, mut h) = ui.size(page);
        if page == Some(Page::Strip(barlets::layout::Widget::Player)) {
            if self.dock_width > 0 && ui.players.len() > 1 {
                w = self.dock_width;
            }
            if self.dock_height > 0 {
                h = self.dock_height;
            }
        }
        self.paint_surface((w, h), page == Some(Page::Settings), |s, focus| {
            ui.draw(s, page, now, focus)
        });
    }
    pub fn expanding(&self) -> bool {
        self.expansion.is_some()
    }

    fn begin_expansion(
        &mut self,
        mut transition: Expansion,
        full: Surface,
        hits: Hits,
        dpi: u32,
        activate: bool,
        show: bool,
    ) -> bool {
        let first = transition.frame(&full, 0);
        unsafe {
            if !first.surface.present_region(
                self.raw,
                first.alpha,
                Some(POINT {
                    x: first.x,
                    y: first.y,
                }),
                first.size,
            ) {
                return false;
            }
            if show
                && SetWindowPos(
                    self.raw,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
                ) == 0
            {
                return false;
            }
            if activate {
                SetForegroundWindow(self.raw);
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(self.raw);
            }
        }
        self.dpi = dpi;
        self.canvas = Some(full);
        self.hits = hits;
        self.queued.set(false);
        self.expansion = Some(Box::new((transition, std::time::Instant::now())));
        true
    }

    pub fn collapse_to_glance(
        &mut self,
        small: Surface,
        small_hits: Hits,
        ui: &Ui,
        destination: (POINT, u32),
    ) -> bool {
        if !self.visible() {
            return false;
        }
        let captured = if let Some(prev_exp) = self.expansion.take() {
            let (mut old_exp, started) = *prev_exp;
            self.canvas.take().and_then(|old_target| {
                old_exp
                    .snapshot(&old_target, started.elapsed().as_millis().min(1000) as u32)
                    .map(|(surf, fr)| (surf, (fr.x, fr.y)))
            })
        } else {
            let bounds = self.rect();
            self.canvas.take().and_then(|prev| {
                let (w, h) = prev.size();
                if w as i32 == bounds.right - bounds.left && h as i32 == bounds.bottom - bounds.top
                {
                    Some((prev, (bounds.left, bounds.top)))
                } else {
                    None
                }
            })
        };
        let Some((large, start_pos)) = captured else {
            return false;
        };
        let (point, dpi) = destination;
        let Some(transition) = ui.collapse_glance(large, start_pos, &small, (point.x, point.y))
        else {
            return false;
        };
        self.begin_expansion(transition, small, small_hits, dpi, false, false)
    }

    pub fn adopt_landed_popup(
        &mut self,
        surface: Surface,
        hits: Hits,
        frame: Frame,
        dpi: u32,
    ) -> bool {
        if !Self::submit(self.raw, &surface, Some(frame)) {
            return false;
        }
        unsafe {
            if SetWindowPos(
                self.raw,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
            ) == 0
            {
                return false;
            }
        }
        self.dpi = dpi;
        self.popup = Some(frame);
        self.canvas = Some(surface);
        self.hits = hits;
        self.focus = None;
        self.queued.set(false);
        true
    }

    pub fn take_canvas(&mut self) -> Option<(Surface, Hits)> {
        Some((self.canvas.take()?, std::mem::take(&mut self.hits)))
    }

    pub fn retarget_expanding(
        &mut self,
        ui: &Ui,
        page: Page,
        destination: (POINT, u32),
        now: i64,
    ) -> bool {
        let Some((transition, _)) = self.expansion.as_deref_mut() else {
            return false;
        };
        let (point, dpi) = destination;
        let (w, h) = ui.size(Some(page));
        let Some(mut full) = Surface::new(w, h, dpi) else {
            return false;
        };
        let hits = ui.draw(&mut full, Some(page), now, self.focus);
        if !transition.retarget(&full, (point.x, point.y)) {
            return false;
        }
        self.dpi = dpi;
        self.canvas = Some(full);
        self.hits = hits;
        self.focus = self.focus.filter(|action| self.hits.contains(*action));
        self.queued.set(false);
        true
    }

    pub fn expand_from(
        &mut self,
        preview: &mut Window,
        ui: &Ui,
        page: Page,
        destination: (POINT, u32),
        activate: bool,
    ) -> bool {
        if self.visible() || !preview.visible() {
            return false;
        }
        let Some(mut frame) = preview.popup else {
            return false;
        };
        let bounds = preview.rect();
        let Some(small) = preview.canvas.take() else {
            return false;
        };
        let (w, h) = small.size();
        if w as i32 != bounds.right - bounds.left || (h as i32) < bounds.bottom - bounds.top {
            return false;
        }
        frame.x = bounds.left;
        frame.y = bounds.top;
        frame.trim = (h as i32 - (bounds.bottom - bounds.top)) as u32;
        let (point, dpi) = destination;
        let (w, h) = ui.size(Some(page));
        let Some(mut full) = Surface::new(w, h, dpi) else {
            return false;
        };
        let hits = ui.draw(&mut full, Some(page), super::now(), None);
        let Some(transition) = ui.expand_glance(small, frame, &full, (point.x, point.y)) else {
            return false;
        };
        // The receiving window is still hidden. Seed it with the exact last
        // preview frame, including a partial entrance, before retiring it.
        self.begin_expansion(transition, full, hits, dpi, activate, true)
    }

    pub fn step_expansion(&mut self, finish: bool) -> bool {
        let (Some((transition, started)), Some(full)) =
            (self.expansion.as_deref_mut(), self.canvas.as_ref())
        else {
            return false;
        };
        let ms = if finish {
            u32::MAX
        } else {
            started.elapsed().as_millis().min(1000) as u32
        };
        let frame = transition.frame(full, ms);
        // Both the window and the pre-rendered DIBs are owned by this UI thread.
        let ok = unsafe {
            frame.surface.present_region(
                self.raw,
                frame.alpha,
                Some(POINT {
                    x: frame.x,
                    y: frame.y,
                }),
                frame.size,
            )
        };
        if !ok || frame.finished {
            self.expansion = None;
            return false;
        }
        true
    }
    pub fn paint_glance(&mut self, ui: &Ui, key: Option<&barlets::view::Glance>, now: i64) {
        self.queued.set(false);
        if let Some(key) = key
            && let Some(size) = ui.glance_size(key)
        {
            self.paint_surface(size, false, |s, focus| ui.draw_glance(s, key, now, focus));
        }
    }
    fn paint_surface(
        &mut self,
        (w, h): (i32, i32),
        settings: bool,
        draw: impl FnOnce(&mut Surface, Option<Action>) -> Hits,
    ) {
        self.queued.set(false);
        let visible = self.visible();
        if !visible && self.popup.is_none() {
            return;
        }
        let expected = (px(w, self.dpi) as usize, px(h, self.dpi) as usize);
        if self
            .canvas
            .as_ref()
            .is_none_or(|s| s.size() != expected || s.dpi != self.dpi)
        {
            self.canvas = Surface::new(w, h, self.dpi);
        }
        if let Some(s) = self.canvas.as_mut() {
            self.hits = draw(s, self.focus);
            // Conditional controls can disappear between a press and a redraw.
            self.focus = self.focus.filter(|action| self.hits.contains(*action));
            if let Some(turn) = self.turn.as_mut()
                && settings
                && turn.0.target(s)
            {
                turn.0
                    .frame(s, turn.1.elapsed().as_millis().min(1000) as u32);
            }
            if !Self::submit(self.raw, s, self.popup) {
                eprintln!(
                    "Barlets could not present a native surface: {}",
                    std::io::Error::last_os_error()
                );
            } else if !visible {
                // UpdateLayeredWindow already applied the cropped size and physical position.
                unsafe {
                    SetWindowPos(
                        self.raw,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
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
mod desktop;
pub(crate) mod identify;
pub use desktop::{Desktop, Taskbar};
pub fn light_taskbar() -> bool {
    light_setting("SystemUsesLightTheme")
}
pub fn light_apps() -> bool {
    light_setting("AppsUseLightTheme")
}
fn light_setting(name: &str) -> bool {
    // Windows separates the taskbar and app preferences. Default to dark if unavailable.
    user_dword(
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        name,
    ) == Some(1)
}
fn user_dword(key: &str, name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::*;
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // The UTF-16 strings and DWORD buffer live for the entire synchronous call.
    let ok = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(key).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    (ok == ERROR_SUCCESS && size == size_of::<u32>() as u32).then_some(value)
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
    placement::place(info.rcWork, dpi, target, size, false)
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
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .into_iter()
        .any(|b| unsafe { GetAsyncKeyState(b as i32) < 0 })
}
pub fn xbuttons_down() -> (bool, bool) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_XBUTTON1, VK_XBUTTON2,
    };
    unsafe {
        (
            GetAsyncKeyState(VK_XBUTTON1 as i32) < 0,
            GetAsyncKeyState(VK_XBUTTON2 as i32) < 0,
        )
    }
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
        let tip = wide("Barlets");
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
