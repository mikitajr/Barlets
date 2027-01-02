//! Win32 resources are owned and used exclusively by the demand worker.
//! Discovery and validation never change a monitor setting.
mod wmi;
use super::{Backend, Bounds, Display, Failure, MAX_DISPLAYS, Status, Target};
use std::{
    mem::size_of,
    sync::atomic::{AtomicU64, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, LPARAM, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::{EDD_GET_DEVICE_INTERFACE_NAME, MONITORINFOF_PRIMARY},
};

#[repr(C)]
#[derive(Clone, Copy)]
struct PhysicalMonitor {
    handle: HANDLE,
    description: [u16; 128],
}
impl Default for PhysicalMonitor {
    fn default() -> Self {
        Self {
            handle: std::ptr::null_mut(),
            description: [0; 128],
        }
    }
}
#[allow(non_snake_case)]
#[link(name = "dxva2")]
unsafe extern "system" {
    fn GetNumberOfPhysicalMonitorsFromHMONITOR(monitor: HMONITOR, count: *mut u32) -> i32;
    fn GetPhysicalMonitorsFromHMONITOR(
        monitor: HMONITOR,
        count: u32,
        monitors: *mut PhysicalMonitor,
    ) -> i32;
    fn DestroyPhysicalMonitor(monitor: HANDLE) -> i32;
    fn GetMonitorBrightness(
        monitor: HANDLE,
        min: *mut u32,
        current: *mut u32,
        max: *mut u32,
    ) -> i32;
    fn SetMonitorBrightness(monitor: HANDLE, value: u32) -> i32;
}
struct Physical(HANDLE);
impl Drop for Physical {
    fn drop(&mut self) {
        // DXVA2 can return slot zero for the first physical display. The
        // enumeration API's BOOL conveys success. Release every acquired slot.
        unsafe {
            DestroyPhysicalMonitor(self.0);
        }
    }
}
/// Some displays accept a write before they are ready to report its value.
/// The worker schedules only a read for these, never another write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Confirmed(u8),
    AwaitingRead(u8),
}

struct Ddc {
    physical: Physical,
    min: u32,
    max: u32,
}
impl Ddc {
    fn read(&self) -> Result<u8, Failure> {
        let (mut min, mut current, mut max) = (0, 0, 0);
        // The worker retains the physical monitor handle throughout this call.
        if unsafe { GetMonitorBrightness(self.physical.0, &mut min, &mut current, &mut max) } == 0
            || min != self.min
            || max != self.max
        {
            return Err(Failure::Read);
        }
        percentage(min, current, max).ok_or(Failure::Read)
    }
    fn write(&self, value: u8) -> Result<Level, Failure> {
        let raw = raw_value(self.min, self.max, value).ok_or(Failure::Write)?;
        // Both explicit gestures and scheduled steps validate generation
        // and topology first. Never change gamma, contrast or power policy.
        if unsafe { SetMonitorBrightness(self.physical.0, raw) } == 0 {
            return Err(Failure::Write);
        }
        // Compare the readback with the representable hardware step.
        percentage(self.min, raw, self.max)
            .map(Level::AwaitingRead)
            .ok_or(Failure::Write)
    }
}
#[derive(Clone, PartialEq, Eq)]
struct Logical {
    handle: HMONITOR,
    gdi: [u16; 32],
    interfaces: Vec<String>,
    name: String,
    bounds: Bounds,
    screen_id: u64,
    primary: bool,
}
fn wide_text(value: &[u16]) -> String {
    String::from_utf16_lossy(&value[..value.iter().position(|v| *v == 0).unwrap_or(value.len())])
}
fn clean_name(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(72)
        .collect()
}
// Match native::desktop's fixed local identity. Interface paths and WMI
// instance names stay in this worker and never enter preferences or logs.
fn name_id(name: &str) -> u64 {
    name.encode_utf16()
        .flat_map(|unit| {
            let unit = if (65..=90).contains(&unit) {
                unit + 32
            } else {
                unit
            };
            unit.to_le_bytes()
        })
        .fold(0xcbf29ce484222325u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
        })
        .max(1)
}
unsafe extern "system" fn collect(handle: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    // EnumDisplayMonitors calls synchronously with the exclusive Vec provided
    // by topology(); no pointer survives this callback.
    let rows = unsafe { &mut *(data as *mut Vec<Logical>) };
    if rows.len() >= MAX_DISPLAYS {
        return 1;
    }
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(handle, (&raw mut info).cast()) } == 0 {
        return 1;
    }
    let rect = info.monitorInfo.rcMonitor;
    let (Some(width), Some(height)) = (
        rect.right.checked_sub(rect.left),
        rect.bottom.checked_sub(rect.top),
    ) else {
        return 1;
    };
    if width <= 0 || height <= 0 {
        return 1;
    }
    let mut interfaces = Vec::new();
    let mut name = String::new();
    for index in 0..MAX_DISPLAYS as u32 {
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if unsafe {
            EnumDisplayDevicesW(
                info.szDevice.as_ptr(),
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
        {
            let path = wide_text(&device.DeviceID);
            if !path.is_empty() {
                interfaces.push(path);
            }
            if name.is_empty() {
                name = clean_name(&wide_text(&device.DeviceString));
            }
        }
    }
    interfaces.sort_unstable();
    interfaces.dedup();
    let screen_id = interfaces
        .iter()
        .map(|name| name_id(name))
        .min()
        .unwrap_or_else(|| name_id(&wide_text(&info.szDevice)));
    rows.push(Logical {
        handle,
        gdi: info.szDevice,
        interfaces,
        name,
        screen_id,
        bounds: Bounds {
            x: rect.left,
            y: rect.top,
            width,
            height,
        },
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    });
    1
}
fn topology() -> Option<Vec<Logical>> {
    let mut rows = Vec::<Logical>::new();
    if unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            (&raw mut rows) as LPARAM,
        )
    } == 0
    {
        return None;
    }
    rows.sort_unstable_by_key(|row| {
        (
            !row.primary,
            i64::from(row.bounds.x).abs() + i64::from(row.bounds.y).abs(),
            row.bounds.x,
            row.bounds.y,
            row.screen_id,
        )
    });
    Some(rows)
}
enum Route {
    Ddc(Ddc),
    Internal(wmi::Panel),
    Unsupported,
}
struct Binding {
    target: Target,
    route: Route,
}
/// No thread or timer is created here. Keep this value on its creating worker.
pub struct Monitors {
    epoch: u64,
    logical: Vec<Logical>,
    bindings: Vec<Binding>,
    wmi: Option<wmi::Wmi>,
}
impl Monitors {
    pub fn discover(epoch: u64, current: &AtomicU64) -> (Self, Vec<Display>, bool) {
        let found = topology();
        let ok = found.is_some();
        let logical = found.unwrap_or_default();
        let mut this = Self {
            epoch,
            logical,
            bindings: Vec::new(),
            wmi: None,
        };
        let mut displays = Vec::new();
        for (index, row) in this.logical.iter().enumerate() {
            if current.load(Ordering::Acquire) != epoch {
                break;
            }
            let target = Target {
                epoch,
                id: index as u64 + 1,
            };
            let mut display = Display {
                target,
                screen_id: row.screen_id,
                stable: row.interfaces.len() == 1,
                name: row.name.clone(),
                bounds: row.bounds,
                ..Display::default()
            };
            let (route, status, value, name) = if this
                .logical
                .iter()
                .filter(|other| other.screen_id == row.screen_id)
                .count()
                > 1
            {
                (Route::Unsupported, Status::Ambiguous, None, String::new())
            } else {
                ddc(row, current, epoch)
            };
            display.status = status;
            display.value = value;
            if !name.is_empty() {
                display.name = name
            }
            if matches!(route, Route::Ddc(_)) {
                display.backend = Backend::Ddc
            }
            displays.push(display);
            this.bindings.push(Binding { target, route });
        }
        // DDC-only setups never start WMI. Panel discovery is read-only.
        if displays.iter().any(|d| d.status == Status::Unsupported)
            && current.load(Ordering::Acquire) == epoch
            && let Ok(wmi) = wmi::Wmi::open()
        {
            if current.load(Ordering::Acquire) == epoch
                && let Ok(panels) = wmi.panels(current, epoch)
            {
                for (index, display) in displays.iter_mut().enumerate() {
                    if display.status != Status::Unsupported {
                        continue;
                    }
                    let row = &this.logical[index];
                    if row.interfaces.len() != 1 {
                        continue;
                    }
                    let matching: Vec<_> = panels
                        .iter()
                        .filter(|panel| same_instance(&row.interfaces[0], &panel.instance))
                        .collect();
                    if let [panel] = matching.as_slice() {
                        display.backend = Backend::Internal;
                        display.status = Status::Ready;
                        display.value = Some(panel.value);
                        this.bindings[index].route = Route::Internal((*panel).clone());
                    }
                }
            }
            if this
                .bindings
                .iter()
                .any(|binding| matches!(binding.route, Route::Internal(_)))
            {
                this.wmi = Some(wmi);
            }
        }
        let unchanged = current.load(Ordering::Acquire) == epoch && this.valid_topology();
        if !unchanged {
            for d in &mut displays {
                d.status = Status::Stale;
                d.pending = None;
            }
        }
        (this, displays, ok && unchanged)
    }
    pub fn valid_topology(&self) -> bool {
        topology().is_some_and(|now| now == self.logical)
    }
    fn route(&self, target: Target, current: &AtomicU64) -> Result<&Route, Failure> {
        if target.epoch != self.epoch
            || current.load(Ordering::Acquire) != self.epoch
            || !self.valid_topology()
        {
            return Err(Failure::Topology);
        }
        let binding = self
            .bindings
            .iter()
            .find(|row| row.target == target)
            .ok_or(Failure::Topology)?;
        if current.load(Ordering::Acquire) != self.epoch {
            return Err(Failure::Topology);
        }
        Ok(&binding.route)
    }

    /// Compare cached hardware capabilities only. Real writes always pass
    /// through route() again, including during an animated transition.
    pub fn same_step(&self, target: Target, old: u8, new: u8) -> bool {
        let Some(row) = self.bindings.iter().find(|row| row.target == target) else {
            return false;
        };
        match &row.route {
            Route::Ddc(d) => raw_value(d.min, d.max, old) == raw_value(d.min, d.max, new),
            Route::Internal(panel) => panel.same_step(old, new),
            Route::Unsupported => false,
        }
    }

    pub fn read_back(&self, target: Target, current: &AtomicU64) -> Result<Level, Failure> {
        match self.route(target, current)? {
            Route::Ddc(ddc) => ddc.read().map(Level::Confirmed),
            _ => Err(Failure::Topology),
        }
    }

    pub fn apply(&self, target: Target, value: u8, current: &AtomicU64) -> Result<Level, Failure> {
        match self.route(target, current)? {
            Route::Ddc(ddc) => ddc.write(value),
            Route::Internal(panel) => self
                .wmi
                .as_ref()
                .ok_or(Failure::Write)?
                .write(panel, value, current, self.epoch, || self.valid_topology())
                .map(Level::Confirmed),
            Route::Unsupported => Err(Failure::Write),
        }
    }
}
fn ddc(row: &Logical, current: &AtomicU64, epoch: u64) -> (Route, Status, Option<u8>, String) {
    // Physical monitor ordering is not a documented identity. Cloned outputs
    // and tiled monitors with several handles cannot safely route a slider.
    if row.interfaces.len() > 1 {
        return (Route::Unsupported, Status::Ambiguous, None, String::new());
    }
    if row.interfaces.is_empty() {
        return (Route::Unsupported, Status::Unavailable, None, String::new());
    }
    let mut count = 0;
    if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(row.handle, &mut count) } == 0 || count == 0
    {
        return (Route::Unsupported, Status::Unsupported, None, String::new());
    }
    if count != 1 {
        return (Route::Unsupported, Status::Ambiguous, None, String::new());
    }
    let mut physical = PhysicalMonitor::default();
    let ok = unsafe { GetPhysicalMonitorsFromHMONITOR(row.handle, 1, &mut physical) } != 0;
    if !ok {
        return (Route::Unsupported, Status::Unsupported, None, String::new());
    }
    let owned = Physical(physical.handle);
    let probe = || {
        let (mut min, mut value, mut max) = (0, 0, 0);
        // The acquired physical handle is retained throughout both attempts.
        if unsafe { GetMonitorBrightness(owned.0, &mut min, &mut value, &mut max) } == 0 {
            return None;
        }
        Some((min, percentage(min, value, max)?, max))
    };
    // A card can open while the monitor is processing its previous command.
    // Retry a failed initial read once, on this worker only.
    let reading = probe().or_else(|| {
        if current.load(Ordering::Acquire) != epoch {
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        if current.load(Ordering::Acquire) != epoch {
            return None;
        }
        probe()
    });
    let Some((min, value, max)) = reading else {
        return (Route::Unsupported, Status::Unsupported, None, String::new());
    };
    let name = clean_name(&wide_text(&physical.description));
    (
        Route::Ddc(Ddc {
            physical: owned,
            min,
            max,
        }),
        Status::Ready,
        Some(value),
        name,
    )
}
fn percentage(min: u32, value: u32, max: u32) -> Option<u8> {
    if max <= min || !(min..=max).contains(&value) {
        return None;
    }
    let range = u64::from(max - min);
    Some(((u64::from(value - min) * 100 + range / 2) / range) as u8)
}
fn raw_value(min: u32, max: u32, value: u8) -> Option<u32> {
    if max <= min {
        return None;
    }
    Some((u64::from(min) + (u64::from(max - min) * u64::from(value.min(100)) + 50) / 100) as u32)
}
/// Match interface \\?\DISPLAY#MODEL#INSTANCE#{GUID} to WMI's
/// DISPLAY\MODEL\INSTANCE_0. Never match just a model name or enumeration index.
fn same_instance(interface: &str, wmi: &str) -> bool {
    let Some(path) = interface.strip_prefix("\\\\?\\") else {
        return false;
    };
    let mut fields = path.split('#');
    let (Some(kind), Some(model), Some(instance)) = (fields.next(), fields.next(), fields.next())
    else {
        return false;
    };
    if !kind.eq_ignore_ascii_case("DISPLAY") || model.is_empty() || instance.is_empty() {
        return false;
    }
    let wmi = wmi
        .rsplit_once('_')
        .filter(|(_, suffix)| !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()))
        .map_or(wmi, |(stem, _)| stem);
    format!("DISPLAY\\{model}\\{instance}").eq_ignore_ascii_case(wmi)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Read-only display detection. Never sets brightness or writes a VCP value."]
    fn probe_brightness_read_only() {
        let start = std::time::Instant::now();
        let epoch = AtomicU64::new(1);
        let (monitors, displays, ok) = Monitors::discover(1, &epoch);
        eprintln!(
            "brightness read-only topology={ok} monitors={} ready={} DDC={} internal={} read_ms={}",
            displays.len(),
            displays.iter().filter(|d| d.compatible()).count(),
            displays
                .iter()
                .filter(|d| d.backend == Backend::Ddc)
                .count(),
            displays
                .iter()
                .filter(|d| d.backend == Backend::Internal)
                .count(),
            start.elapsed().as_millis()
        );
        for (i, d) in displays.iter().enumerate() {
            eprintln!("display {} {:?} {:?}", i + 1, d.backend, d.status);
        }
        assert!(ok);
        assert!(
            displays
                .iter()
                .all(|d| d.value.is_none_or(|n| n <= 100)
                    && (!d.compatible() || d.shown().is_some()))
        );
        assert!(monitors.valid_topology());
        for binding in &monitors.bindings {
            if let Route::Ddc(ddc) = &binding.route {
                assert!(ddc.read().is_ok_and(|value| value <= 100));
            }
        }
    }
    #[test]
    fn raw_ranges_round_trip_without_overflow_or_assumed_zero_minimum() {
        for (min, max) in [(0, 100), (20, 220), (u32::MAX - 100, u32::MAX)] {
            for value in [0, 1, 50, 99, 100] {
                assert_eq!(
                    percentage(min, raw_value(min, max, value).unwrap(), max),
                    Some(value)
                );
            }
        }
        assert_eq!(percentage(0, 101, 100), None);
        assert_eq!(percentage(1, 1, 1), None);
        assert_eq!(raw_value(3, 2, 50), None);
    }
    #[test]
    fn internal_panel_mapping_requires_exact_model_and_instance() {
        let path = r"\\?\DISPLAY#AUO1234#5&abc&0&UID256#{guid}";
        assert!(same_instance(path, r"DISPLAY\AUO1234\5&ABC&0&UID256_0"));
        assert!(!same_instance(path, r"DISPLAY\AUO1234\5&abc&0&UID257_0"));
        assert!(!same_instance(path, r"DISPLAY\AUO1235\5&abc&0&UID256_0"));
        assert!(!same_instance("", r"DISPLAY\AUO1234\5&abc&0&UID256_0"));
        assert!(!same_instance(
            path,
            r"DISPLAY\AUO1234\5&abc&0&UID256_extra"
        ));
    }
}
