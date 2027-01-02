//! Windows provides separate taskbar parents. Retain geometry only between
//! shell events, and never query Explorer from an animation tick.
use super::*;
use barlets::screens::Display;

pub struct Desktop {
    pub displays: Vec<Display>,
    pub bars: Vec<Option<Taskbar>>,
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            displays: vec![Display::default()],
            bars: vec![None],
        }
    }
}

// HMONITOR is used only while joining a single snapshot to Explorer's windows.
#[derive(Clone, Copy, Default)]
struct Monitor {
    handle: HMONITOR,
    primary: bool,
    display: Display,
}

// Fixed FNV-1a, independent of Rust's hasher and process seed. Zero is reserved
// for the disconnected placeholder. Never retain device paths or read EDID.
fn hash_id(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes
        .fold(0xcbf29ce484222325, |h, byte| {
            (h ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
        .max(1)
}

fn name_id(name: &[u16]) -> Option<u64> {
    let len = name.iter().position(|&n| n == 0)?;
    (len > 0).then(|| {
        hash_id(name[..len].iter().flat_map(|&unit| {
            let folded = if (65..=90).contains(&unit) {
                unit + 32
            } else {
                unit
            };
            folded.to_le_bytes()
        }))
    })
}

fn monitor_id(gdi: &[u16; 32]) -> u64 {
    let Some(fallback) = name_id(gdi) else {
        return 0;
    };
    let mut best = None::<u64>;
    // GetMonitorInfoW supplied this terminated adapter name. Each successful
    // call returns one monitor interface. Cloned outputs share a desktop, so
    // choose one active interface deterministically rather than by driver order.
    for index in 0.. {
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if unsafe {
            EnumDisplayDevicesW(
                gdi.as_ptr(),
                index,
                &mut device,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        } == 0
        {
            break;
        }
        if device.StateFlags & DISPLAY_DEVICE_ACTIVE != 0
            && device.StateFlags & DISPLAY_DEVICE_MIRRORING_DRIVER == 0
            && let Some(id) = name_id(&device.DeviceID)
        {
            best = Some(best.map_or(id, |other| other.min(id)));
        }
    }
    best.unwrap_or(fallback)
}

fn ordered(mut monitors: Vec<Monitor>) -> Vec<Monitor> {
    // Preserve the original nearest-secondary choice, even with negative
    // coordinates. Windows places the primary desktop origin at (0, 0).
    monitors.sort_unstable_by_key(|m| {
        let d = m.display;
        (
            !m.primary,
            i64::from(d.x).abs() + i64::from(d.y).abs(),
            d.x,
            d.y,
            d.id,
        )
    });
    let mut chosen: Vec<Monitor> = Vec::with_capacity(monitors.len());
    for mut m in monitors {
        let d = m.display;
        if m.handle.is_null()
            || !d.connected()
            || chosen.iter().any(|other| {
                other.handle == m.handle
                    || (other.primary && m.primary)
                    || (other.display.x, other.display.y) == (d.x, d.y)
            })
        {
            continue;
        }
        // Some virtual drivers expose no usable name or reuse a single ID.
        // Fall back to the origin only when the preferred identity is unusable.
        let used = |id| chosen.iter().any(|other| other.display.id == id);
        if d.id == 0 || used(d.id) {
            let mut id = hash_id(d.x.to_le_bytes().into_iter().chain(d.y.to_le_bytes()));
            while used(id) {
                id = id.wrapping_add(1).max(1);
            }
            m.display.id = id;
        }
        chosen.push(m);
    }
    if !chosen.first().is_some_and(|m| m.primary) {
        chosen.insert(0, Monitor::default());
    }
    chosen
}

unsafe extern "system" fn collect(mon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: MONITORINFOEXW starts with MONITORINFO; cbSize requests the extended name.
    if unsafe { GetMonitorInfoW(mon, (&raw mut info).cast()) } == 0 {
        return 1;
    }
    let r = info.monitorInfo.rcMonitor;
    let (Some(width), Some(height)) = (r.right.checked_sub(r.left), r.bottom.checked_sub(r.top))
    else {
        return 1;
    };
    if width <= 0 || height <= 0 {
        return 1;
    }
    let (mut dpi, mut other) = (96, 96);
    if unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dpi, &mut other) } < 0 {
        dpi = 96;
    }
    // SAFETY: EnumDisplayMonitors invokes this synchronously with a live exclusive Vec.
    let monitors = unsafe { &mut *(data as *mut Vec<Monitor>) };
    monitors.push(Monitor {
        handle: mon,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        display: Display {
            id: monitor_id(&info.szDevice),
            x: r.left,
            y: r.top,
            width,
            height,
            dpi: dpi.clamp(96, 768),
            taskbar: false,
        },
    });
    1
}

struct Shell<'a> {
    pid: u32,
    monitors: &'a [Monitor],
    bars: &'a mut [Option<Taskbar>],
}

fn secondary_slot(monitors: &[Monitor], handle: HMONITOR) -> Option<usize> {
    monitors
        .iter()
        .position(|m| m.handle == handle)
        .filter(|&i| i > 0)
}

unsafe extern "system" fn secondary_bar(hwnd: HWND, data: LPARAM) -> i32 {
    // SAFETY: EnumWindows runs synchronously, borrowing the lookup for this pass.
    // Only inspect class names of windows owned by the primary shell process.
    unsafe {
        let shell = &mut *(data as *mut Shell<'_>);
        let mut pid = 0;
        if GetWindowThreadProcessId(hwnd, &mut pid) == 0 || pid != shell.pid {
            return 1;
        }
        let mut class = [0u16; 32];
        let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32) as usize;
        if !class[..len]
            .iter()
            .copied()
            .eq("Shell_SecondaryTrayWnd".encode_utf16())
        {
            return 1;
        }
        let target = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if let Some(i) = secondary_slot(shell.monitors, target)
            && shell.bars[i].is_none()
        {
            shell.bars[i] = Taskbar::inspect(hwnd, i);
        }
        i32::from(shell.bars[1..].iter().any(Option::is_none))
    }
}

fn taskbars(monitors: &[Monitor]) -> Vec<Option<Taskbar>> {
    let mut bars: Vec<_> = monitors.iter().map(|_| None).collect();
    // EnumWindows visits top-level windows once. An Explorer restart cannot
    // cause a FindWindowEx cursor to loop or impose a fixed display limit.
    unsafe {
        let main = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
        let mut pid = 0;
        if main.is_null() || GetWindowThreadProcessId(main, &mut pid) == 0 || pid == 0 {
            return bars;
        }
        if !monitors[0].handle.is_null()
            && MonitorFromWindow(main, MONITOR_DEFAULTTONEAREST) == monitors[0].handle
        {
            bars[0] = Taskbar::inspect(main, 0);
        }
        if monitors.len() > 1 {
            let mut shell = Shell {
                pid,
                monitors,
                bars: &mut bars,
            };
            EnumWindows(Some(secondary_bar), &raw mut shell as LPARAM);
            // Read once per shell snapshot, never on a drag or paint tick.
            let widgets = user_dword(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced",
                "TaskbarDa",
            );
            for bar in bars.iter_mut().skip(1).flatten() {
                bar.reserve_secondary_corners(widgets);
            }
        }
    }
    bars
}

fn exposed_on(d: Display, r: RECT) -> bool {
    use barlets::model::on_screen;
    d.connected()
        && on_screen(r.top, r.bottom, d.y, d.y.saturating_add(d.height))
        && on_screen(r.left, r.right, d.x, d.x.saturating_add(d.width))
}

fn suppressed(state: QUERY_USER_NOTIFICATION_STATE) -> bool {
    matches!(
        state,
        QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_NOT_PRESENT | QUNS_PRESENTATION_MODE
    )
}

impl Desktop {
    pub fn inspect() -> Self {
        let mut monitors = Vec::new();
        // The vector lives through the final synchronous monitor callback.
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null(),
                Some(collect),
                &raw mut monitors as LPARAM,
            );
        }
        let monitors = ordered(monitors);
        let bars = taskbars(&monitors);
        let displays = monitors
            .into_iter()
            .zip(&bars)
            .map(|(m, bar)| Display {
                taskbar: bar.is_some(),
                ..m.display
            })
            .collect();
        Self { displays, bars }
    }

    pub fn exposed(&self) -> Vec<bool> {
        let mut state = 0;
        if unsafe { SHQueryUserNotificationState(&mut state) } >= 0 && suppressed(state) {
            return vec![false; self.displays.len()];
        }
        self.displays
            .iter()
            .zip(&self.bars)
            .map(|(&display, bar)| {
                bar.as_ref().is_some_and(|b| {
                    let mut r = RECT::default();
                    unsafe {
                        IsWindowVisible(b.raw) != 0
                            && GetWindowRect(b.raw, &mut r) != 0
                            && exposed_on(display, r)
                    }
                })
            })
            .collect()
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
    fn inspect(raw: HWND, screen: usize) -> Option<Self> {
        // Read direct child rectangles only. No UI Automation, input hooks or hidden item titles.
        unsafe {
            let secondary = screen != 0;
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
    fn reserve_secondary_corners(&mut self, widgets: Option<u32>) {
        use barlets::layout::Span;
        // XAML can draw the clock and Widgets without child HWNDs. Only free
        // the left corner when Explorer explicitly reports Widgets as off.
        if widgets != Some(0) {
            self.blocked.push(Span(0, px(68, self.dpi)));
        }
        let width = self.bounds.right - self.bounds.left;
        self.blocked.push(Span(width - px(152, self.dpi), width));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(id: usize, x: i32, y: i32) -> Monitor {
        Monitor {
            handle: std::ptr::without_provenance_mut(id),
            primary: id == 1,
            display: Display {
                id: id as u64,
                x,
                y,
                width: 1920,
                height: 1080,
                dpi: 96 + id as u32,
                taskbar: false,
            },
        }
    }

    fn displays(input: &[Monitor]) -> Vec<Display> {
        ordered(input.to_vec())
            .into_iter()
            .map(|m| m.display)
            .collect()
    }

    #[test]
    fn every_connected_monitor_keeps_its_id_and_dpi_after_shuffling() {
        for count in [1, 2, 4, 12, 39] {
            let mut input: Vec<_> = (0..count)
                .map(|n| monitor(n + 1, n as i32 * 1920, 0))
                .collect();
            let expected: Vec<_> = input.iter().map(|m| m.display).collect();
            input.reverse();
            for _ in 0..count {
                assert_eq!(displays(&input), expected);
                input.rotate_left(1);
            }
        }
    }

    #[test]
    fn nearest_secondary_preserves_legacy_distance_and_coordinate_ties() {
        let primary = monitor(1, 0, 0);
        let above = monitor(2, 0, -1080);
        let left = monitor(3, -1920, 0);
        let right = monitor(4, 1920, 0);
        let far = monitor(5, i32::MIN, 0);
        let mut input = [far, right, left, primary, above];
        for _ in 0..input.len() {
            assert_eq!(
                displays(&input),
                [primary, above, left, right, far].map(|m| m.display)
            );
            input.rotate_left(1);
        }
    }

    #[test]
    fn missing_primary_clones_and_invalid_rectangles_leave_no_spurious_slots() {
        let primary = monitor(1, 0, 0);
        let left = monitor(2, -1920, 0);
        let right = monitor(3, 1920, 0);
        let clone = monitor(4, 0, 0);
        let mut invalid = monitor(5, 0, -1);
        invalid.display.height = 0;
        assert_eq!(
            displays(&[clone, invalid, left, left, right, primary]),
            [primary.display, left.display, right.display],
        );
        assert_eq!(displays(&[right]), [Display::default(), right.display]);
        assert_eq!(displays(&[]), [Display::default()]);
        let default = Desktop::default();
        assert_eq!(default.displays.len(), 1);
        assert_eq!(default.bars.len(), 1);
    }

    #[test]
    fn missing_or_colliding_device_ids_are_distinct_and_nonzero() {
        let primary = monitor(1, 0, 0);
        let mut duplicate = monitor(2, 1920, 0);
        duplicate.display.id = primary.display.id;
        let mut missing = monitor(3, -1920, 0);
        missing.display.id = 0;
        let rows = displays(&[primary, duplicate, missing]);
        assert_eq!(rows, displays(&[missing, primary, duplicate]));
        assert_eq!(rows.len(), 3);
        for (i, row) in rows.iter().enumerate() {
            assert_ne!(row.id, 0);
            assert!(rows[..i].iter().all(|other| other.id != row.id));
        }
    }

    #[test]
    fn interface_hash_is_stable_across_case_and_ignores_buffer_padding() {
        let mut name = wide("DISPLAY#Test#1");
        name.extend_from_slice(&[12, 34]);
        assert_eq!(name_id(&name), Some(0xc6b0_9b5f_6e6a_0e20));
        assert_eq!(name_id(&name), name_id(&wide("display#test#1")));
        assert_ne!(name_id(&name), name_id(&wide("display#test#2")));
        assert_eq!(name_id(&[0; 128]), None);
        assert_eq!(name_id(&[65; 128]), None);
    }

    #[test]
    fn taskbar_lookup_preserves_gaps_and_rejects_primary_or_stale_handles() {
        let monitors = ordered(
            (1..=42)
                .rev()
                .map(|id| monitor(id, (id as i32 - 1) * 1920, 0))
                .collect(),
        );
        for i in [41, 5, 1, 13] {
            assert_eq!(secondary_slot(&monitors, monitors[i].handle), Some(i));
        }
        assert_eq!(secondary_slot(&monitors, monitors[0].handle), None);
        assert_eq!(secondary_slot(&monitors, null_mut()), None);
        assert_eq!(secondary_slot(&monitors, monitor(43, 0, 0).handle), None);
    }

    #[test]
    fn secondary_edge_tracks_widgets_without_moving_the_clock_or_overlapping_children() {
        use barlets::layout::{Anchor, Anchors, GAP, N, Span, Widget};
        let w = Widget::Brightness;
        let i = w as usize;
        for dpi in [96, 120, 144, 192, 288] {
            let scale = |x| px(x, dpi);
            let width = scale(1920);
            let mut widths = [0; N];
            widths[i] = scale(36);
            for (widgets, occupied, left) in [
                (Some(0), 0, 0),
                (Some(0), 96, 96),
                (Some(1), 0, 68),
                (None, 0, 68),
                (Some(2), 0, 68),
            ] {
                let mut bar = Taskbar {
                    raw: null_mut(),
                    dpi,
                    height: scale(48),
                    bounds: RECT {
                        left: -width,
                        right: 0,
                        top: -scale(48),
                        bottom: 0,
                    },
                    blocked: vec![Span(0, scale(occupied)), Span(scale(770), scale(1150))],
                };
                bar.reserve_secondary_corners(widgets);
                let rail = bar.rail(GAP);
                let anchors = Anchors([Anchor::Left(290); N]);
                let lane = rail.lane(w, widths, rail.arrange(widths, anchors)).unwrap();
                for snap in [true, false] {
                    let hit = lane.project(-width, snap);
                    assert_eq!(hit.x, scale(left) + scale(4));
                    let saved = lane.finish(anchors, hit);
                    assert_eq!(saved.0[i], Anchor::Left(0));
                    assert_eq!(rail.arrange(widths, saved)[i], Some(hit.x));
                    let right = lane.project(width, snap);
                    assert_eq!(right.x + widths[i], width - scale(152) - scale(4));
                }
            }
        }
    }

    #[test]
    fn exposure_uses_both_axes_and_global_notification_state() {
        let left = monitor(2, -1920, -1080).display;
        let bar = RECT {
            left: -1920,
            top: -48,
            right: 0,
            bottom: 0,
        };
        assert!(exposed_on(left, bar));
        assert!(!exposed_on(
            left,
            RECT {
                top: -2,
                bottom: 46,
                ..bar
            }
        ));
        assert!(!exposed_on(monitor(3, 0, -1080).display, bar));
        assert!(!exposed_on(Display::default(), bar));
        for state in [
            QUNS_BUSY,
            QUNS_RUNNING_D3D_FULL_SCREEN,
            QUNS_NOT_PRESENT,
            QUNS_PRESENTATION_MODE,
        ] {
            assert!(suppressed(state));
        }
        assert!(!suppressed(QUNS_ACCEPTS_NOTIFICATIONS));
    }
}
