//! Match only the candidate receiver collections. No raw key or mouse events are registered.
use std::{
    io,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Devices::HumanInterfaceDevice::*, Foundation::*, Storage::FileSystem::*, UI::Input::*,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Id(u16, u16);

const MOUSE: Id = Id(0x373b, 0x11fe);
const KEY_WIRE: Id = Id(0x320f, 0x5055);
const KEY_RADIO: Id = Id(0x320f, 0x5088);
const HYPERX: Id = Id(0x0951, 0x173f);
const CANDIDATES: [Id; 4] = [MOUSE, KEY_RADIO, KEY_WIRE, HYPERX];

struct Collection {
    id: Id,
    path: Vec<u16>,
    page: u16,
    usage: u16,
}

fn collections() -> io::Result<Vec<Collection>> {
    let mut list = Vec::new();
    let mut count = 0;
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    // Windows writes no more than count records. A hot-plug during enumeration can require a retry.
    for _ in 0..3 {
        if unsafe { GetRawInputDeviceList(null_mut(), &mut count, size) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        if count == 0 {
            return Ok(Vec::new());
        }
        list.resize(count as usize, RAWINPUTDEVICELIST::default());
        let n = unsafe { GetRawInputDeviceList(list.as_mut_ptr(), &mut count, size) };
        if n == u32::MAX {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_INSUFFICIENT_BUFFER as i32) {
                continue;
            }
            return Err(error);
        }
        return Ok(list[..n as usize].iter().filter_map(collection).collect());
    }
    Err(io::Error::other("HID device list is changing"))
}

fn collection(item: &RAWINPUTDEVICELIST) -> Option<Collection> {
    if item.dwType != RIM_TYPEHID {
        return None;
    }
    let mut bytes = size_of::<RID_DEVICE_INFO>() as u32;
    let mut info = RID_DEVICE_INFO {
        cbSize: bytes,
        ..Default::default()
    };
    // Only read the HID member after validating the tag on the returned union.
    unsafe {
        if GetRawInputDeviceInfoW(
            item.hDevice,
            RIDI_DEVICEINFO,
            (&raw mut info).cast(),
            &mut bytes,
        ) == u32::MAX
            || info.dwType != RIM_TYPEHID
        {
            return None;
        }
        let h = info.Anonymous.hid;
        let id = Id(
            h.dwVendorId.try_into().ok()?,
            h.dwProductId.try_into().ok()?,
        );
        if !CANDIDATES.contains(&id) || h.usUsagePage < 0xff00 {
            return None;
        }
        let mut len = 0;
        if GetRawInputDeviceInfoW(item.hDevice, RIDI_DEVICENAME, null_mut(), &mut len) == u32::MAX
            || !(1..=32768).contains(&len)
        {
            return None;
        }
        let mut path = vec![0u16; len as usize + 1];
        if GetRawInputDeviceInfoW(
            item.hDevice,
            RIDI_DEVICENAME,
            path.as_mut_ptr().cast(),
            &mut len,
        ) == u32::MAX
        {
            return None;
        }
        Some(Collection {
            id,
            path,
            page: h.usUsagePage,
            usage: h.usUsage,
        })
    }
}

impl Collection {
    fn open(&self, access: u32) -> io::Result<(OwnedHandle, HIDP_CAPS, String)> {
        // The path is NUL terminated. Use shared access so the OS and existing apps can keep using the device.
        unsafe {
            let raw = CreateFileW(
                self.path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                null_mut(),
            );
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let file = OwnedHandle::from_raw_handle(raw);
            let mut attrs = HIDD_ATTRIBUTES {
                Size: size_of::<HIDD_ATTRIBUTES>() as u32,
                ..Default::default()
            };
            if !HidD_GetAttributes(file.as_raw_handle(), &mut attrs) {
                return Err(io::Error::last_os_error());
            }
            let mut data = 0;
            if !HidD_GetPreparsedData(raw, &mut data) {
                return Err(io::Error::last_os_error());
            }
            let mut caps = HIDP_CAPS::default();
            let status = HidP_GetCaps(data, &mut caps);
            HidD_FreePreparsedData(data);
            if status != HIDP_STATUS_SUCCESS
                || Id(attrs.VendorID, attrs.ProductID) != self.id
                || caps.UsagePage != self.page
                || caps.Usage != self.usage
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "HID identity changed",
                ));
            }
            let mut buf = [0u16; 128];
            if !HidD_GetProductString(raw, buf.as_mut_ptr().cast(), size_of::<[u16; 128]>() as u32)
            {
                return Err(io::Error::last_os_error());
            }
            let len = buf.iter().position(|&w| w == 0).unwrap_or(buf.len());
            Ok((file, caps, String::from_utf16_lossy(&buf[..len])))
        }
    }
}

pub fn inspect() -> io::Result<()> {
    for c in collections()? {
        print!(
            "{:04X}:{:04X} {:04X}:{:04X} ",
            c.id.0, c.id.1, c.page, c.usage
        );
        match c.open(0) {
            Ok((_, caps, name)) => println!(
                "in={} out={} feature={} {}",
                caps.InputReportByteLength,
                caps.OutputReportByteLength,
                caps.FeatureReportByteLength,
                name
            ),
            Err(error) => println!("{error}"),
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reading {
    Live(Battery),
    NoLink,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Display {
    Live(Battery),
    LastKnown(u8),
    #[default]
    Unknown,
}

impl Display {
    /// Only a live sample can assert that the mouse is charging.
    pub fn observe(self, sample: Option<Reading>) -> Self {
        match sample {
            Some(Reading::Live(b)) => Self::Live(b),
            Some(Reading::NoLink) | None => match self {
                Self::Live(b) => Self::LastKnown(b.percent),
                other => other,
            },
        }
    }
}

// Fixed COMPX GetBatteryLevel report. No writable addresses, configuration or pairing commands.
// Wire format: https://github.com/S1berla/vxe-r1-pro-max-battery/blob/main/docs/protocol.md
const QUERY: [u8; 17] = [8, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x49];
const LINK: [u8; 17] = [8, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x4a];

fn online(frame: &[u8; 17]) -> io::Result<bool> {
    if frame[..3] != [8, 3, 0]
        || frame[5] != 1
        || frame[6] > 1
        || frame.iter().copied().fold(0u8, u8::wrapping_add) != 0x55
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Invalid link response",
        ));
    }
    Ok(frame[6] == 1)
}

fn parse(frame: &[u8]) -> Option<Battery> {
    if frame.len() != QUERY.len()
        || frame[..3] != [8, 4, 0]
        || frame[5] != 2
        || frame[6] > 100
        || frame[7] > 1
        || frame.iter().copied().fold(0u8, u8::wrapping_add) != 0x55
    {
        return None;
    }
    Some(Battery {
        percent: frame[6],
        charging: frame[7] == 1,
    })
}

pub struct Receiver(Collection);
impl Receiver {
    pub fn find() -> io::Result<Self> {
        let candidates = collections()?;
        let mut mouse = candidates
            .into_iter()
            .filter(|c| c.id == MOUSE && c.page == 0xff02 && c.usage == 2);
        let c = mouse.next().ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "373B:11FE FF02:0002 not found")
        })?;
        if mouse.next().is_some() {
            return Err(io::Error::other("Multiple matching receivers"));
        }
        let (_, caps, product) = c.open(0)?;
        Self::validate(&caps, &product)?;
        Ok(Self(c))
    }

    pub fn read(&self) -> io::Result<Reading> {
        let (file, caps, product) = self.0.open(GENERIC_READ | GENERIC_WRITE)?;
        Self::validate(&caps, &product)?;
        Self::read_handle(&file)
    }

    fn validate(caps: &HIDP_CAPS, product: &str) -> io::Result<()> {
        if caps.InputReportByteLength != 17
            || caps.OutputReportByteLength != 17
            || product != "Wireless mouse 8k NANO dongle-L"
        {
            return Err(io::Error::other("Unexpected receiver or report layout"));
        }
        Ok(())
    }

    fn read_handle(file: &OwnedHandle) -> io::Result<Reading> {
        let link = request(file, LINK)?;
        if !online(&link)? {
            return Ok(Reading::NoLink);
        }
        let reply = request(file, QUERY)?;
        parse(&reply)
            .map(Reading::Live)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid battery response"))
    }
}

fn request(file: &OwnedHandle, mut packet: [u8; 17]) -> io::Result<[u8; 17]> {
    let cmd = packet[1];
    exchange(file, &mut packet, true, 250)
        .map_err(|e| io::Error::new(e.kind(), format!("HID {cmd:02x} send: {e}")))?;
    let mut reply = [0; 17];
    exchange(file, &mut reply, false, 600)
        .map_err(|e| io::Error::new(e.kind(), format!("HID {cmd:02x} receive: {e}")))?;
    Ok(reply)
}

fn exchange(device: &OwnedHandle, packet: &mut [u8], send: bool, timeout: u32) -> io::Result<()> {
    let direction = if send {
        Operation::Write
    } else {
        Operation::Read
    };
    let n = transfer(device, packet, direction, timeout)?;
    if n == packet.len() {
        Ok(())
    } else {
        Err(io::Error::other("Short HID transfer"))
    }
}
#[derive(Clone, Copy)]
pub(super) enum Operation {
    Write,
    Read,
    SetFeature,
    GetFeature,
}
pub(super) fn transfer(
    device: &OwnedHandle,
    packet: &mut [u8],
    op: Operation,
    timeout: u32,
) -> io::Result<usize> {
    use windows_sys::Win32::System::IO::*;
    // From the Windows SDK hidclass.h. Feature reports use the same request number
    // with different transfer directions. There is one outstanding request on each handle.
    const HID_FEATURE: u32 = (0x0b << 16) | (100 << 2);
    let handle = device.as_raw_handle();
    let mut event = OVERLAPPED::default();
    let mut bytes = 0;
    let n = packet.len() as u32;
    // The RAII handle and buffer both outlive the operation. On timeout, cancel and drain
    // before either can be released. No status request is made on a keyboard input collection.
    unsafe {
        let started = match op {
            Operation::Write => WriteFile(handle, packet.as_ptr(), n, null_mut(), &mut event),
            Operation::Read => ReadFile(handle, packet.as_mut_ptr(), n, null_mut(), &mut event),
            Operation::SetFeature => DeviceIoControl(
                handle,
                HID_FEATURE | 1,
                packet.as_ptr().cast(),
                n,
                null_mut(),
                0,
                null_mut(),
                &mut event,
            ),
            Operation::GetFeature => DeviceIoControl(
                handle,
                HID_FEATURE | 2,
                null(),
                0,
                packet.as_mut_ptr().cast(),
                n,
                null_mut(),
                &mut event,
            ),
        };
        if started == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(error);
            }
        }
        if GetOverlappedResultEx(handle, &event, &mut bytes, timeout, 0) == 0 {
            let error = io::Error::last_os_error();
            CancelIoEx(handle, &event);
            GetOverlappedResult(handle, &event, &mut bytes, 1);
            return Err(error);
        }
    }
    Ok(bytes as usize)
}
mod alias;
pub mod bluetooth;
pub mod cable;
pub mod catalog;
pub mod drivers;
mod profiles;
pub use alias::NameEdit;
pub use profiles::{DeviceDraft, Profiles};
mod low;
pub use low::LowCharge;
mod history;
pub use history::{DeviceBook, DeviceState, ExtraDevice, History, LastReading};
mod peripherals;
pub use peripherals::{
    Connection, DeviceKind, DeviceSlot, ModelName, Peripheral, Product, Sample, ScanReport,
    discover_all, discover_devices, poll_devices,
};
#[cfg(test)]
use peripherals::{parse_headset, parse_keyboard, voltage_level};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn link_and_battery_queries_are_distinct() {
        let mut reply = LINK;
        reply[5] = 1;
        reply[16] -= 1;
        assert!(!online(&reply).unwrap());
        reply[6] = 1;
        reply[16] -= 1;
        assert!(online(&reply).unwrap());
        assert!(parse(&reply).is_none());
        reply[7] = 3;
        assert!(online(&reply).is_err());
        assert!(online(&response(0, 0)).is_err());
    }
    #[test]
    fn a_silent_mouse_never_becomes_a_false_zero_or_live_charging() {
        let offline = Some(Reading::NoLink);
        assert_eq!(Display::Unknown.observe(offline), Display::Unknown);
        let live = Battery {
            percent: 36,
            charging: true,
        };
        let state = Display::Unknown.observe(Some(Reading::Live(live)));
        assert_eq!(state, Display::Live(live));
        assert_eq!(state.observe(None), Display::LastKnown(36));
        assert_eq!(state.observe(offline), Display::LastKnown(36));
        let empty = Battery {
            percent: 0,
            charging: false,
        };
        assert_eq!(
            state.observe(offline).observe(Some(Reading::Live(empty))),
            Display::Live(empty)
        );
    }
    fn response(pct: u8, charging: u8) -> [u8; 17] {
        let mut bytes = [0u8; 17];
        bytes[..8].copy_from_slice(&[8, 4, 0, 0, 0, 2, pct, charging]);
        bytes[16] = bytes[..16].iter().copied().fold(0x55, u8::wrapping_sub);
        bytes
    }
    #[test]
    fn distinguishes_empty_full_unknown() {
        for p in [0, 20, 99, 100] {
            for c in [0, 1] {
                assert_eq!(
                    parse(&response(p, c)),
                    Some(Battery {
                        percent: p,
                        charging: c == 1
                    })
                );
            }
        }
        assert_eq!(parse(&response(101, 1)), None);
        assert_eq!(parse(&response(0, 2)), None);
        assert_eq!(parse(&response(255, 0)), None);
        assert_eq!(parse(&QUERY), None);
    }
    #[test]
    fn rejects_truncated_and_damaged_packets() {
        let frame = response(77, 1);
        for n in 0..frame.len() {
            assert_eq!(parse(&frame[..n]), None);
            let mut corrupted = frame;
            corrupted[n] ^= 1;
            assert_eq!(parse(&corrupted), None);
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "Lists only candidate vendor collections and report IDs, never input events"]
fn vendor_reports() {
    use std::collections::BTreeSet;
    for c in collections().unwrap() {
        if c.id == MOUSE {
            continue;
        }
        let Ok((file, caps, name)) = c.open(0) else {
            continue;
        };
        let mut data = 0;
        // The HID parser reads only the report descriptor and owns the temporary block.
        unsafe {
            assert!(HidD_GetPreparsedData(file.as_raw_handle(), &mut data));
            for (kind, label, mut count, mut buttons) in [
                (
                    HidP_Input,
                    "in",
                    caps.NumberInputValueCaps,
                    caps.NumberInputButtonCaps,
                ),
                (
                    HidP_Output,
                    "out",
                    caps.NumberOutputValueCaps,
                    caps.NumberOutputButtonCaps,
                ),
                (
                    HidP_Feature,
                    "feature",
                    caps.NumberFeatureValueCaps,
                    caps.NumberFeatureButtonCaps,
                ),
            ] {
                let mut ids = BTreeSet::new();
                if count > 0 {
                    let mut values = vec![HIDP_VALUE_CAPS::default(); count as usize];
                    if HidP_GetValueCaps(kind, values.as_mut_ptr(), &mut count, data)
                        == HIDP_STATUS_SUCCESS
                    {
                        for v in values.iter().take(count as usize) {
                            ids.insert((v.ReportID, v.BitSize as u32 * v.ReportCount as u32));
                        }
                    }
                }
                if buttons > 0 {
                    let mut values = vec![HIDP_BUTTON_CAPS::default(); buttons as usize];
                    if HidP_GetButtonCaps(kind, values.as_mut_ptr(), &mut buttons, data)
                        == HIDP_STATUS_SUCCESS
                    {
                        for v in values.iter().take(buttons as usize) {
                            ids.insert((v.ReportID, 0));
                        }
                    }
                }
                if !ids.is_empty() {
                    println!(
                        "{} {:04x}:{:04x} {label} report_id,bits={ids:?}",
                        name, c.page, c.usage
                    );
                }
            }
            HidD_FreePreparsedData(data);
        }
    }
}

#[cfg(test)]
mod peripheral_tests {
    use super::*;
    #[test]
    fn rainy_matches_id_sequence_status_and_bounds() {
        let mut sample = [0u8; 64];
        sample[..10].copy_from_slice(&[4, 0x71, 0x02, 0x1a, 0, 0, 0, 0, 66, 2]);
        assert_eq!(
            parse_keyboard(&sample, 0x271),
            Some(Battery {
                percent: 66,
                charging: true
            })
        );
        assert_eq!(parse_keyboard(&sample[..8], 0x271), None);
        assert!(parse_keyboard(&sample, 0x1234).is_none());
        for (i, bad) in [(0, 5), (3, 4), (5, 1), (6, 2), (8, 250), (9, 9)] {
            let mut s = sample;
            s[i] = bad;
            assert!(parse_keyboard(&s, 0x271).is_none());
        }
    }
    #[test]
    fn hyperx_uses_millivolts_not_byte_ten_and_discards_old_frames() {
        let mut sample = [0u8; 64];
        sample[..13].copy_from_slice(&[
            0xff, 0x12, 0x05, 0xfe, 0x0c, 4, 0x1f, 0x0b, 1, 3, 5, 0xc9, 0x0e,
        ]);
        let got = parse_headset(&sample).unwrap();
        assert_eq!(got.mv, Some(3785));
        assert_eq!(
            got.battery.unwrap(),
            Battery {
                percent: 50,
                charging: false
            }
        );
        sample[9] = 6;
        assert_eq!(
            parse_headset(&sample).unwrap().battery.unwrap().percent,
            100
        );
        for (i, bad) in [(0, 0), (1, 1), (2, 0), (9, 0xff), (12, 0)] {
            let mut s = sample;
            s[i] = bad;
            assert!(parse_headset(&s).is_none());
        }
        assert!(parse_headset(&sample[..11]).is_none());
        assert_eq!(voltage_level(4042, false), 90);
        for state in [false, true] {
            let mut prev = 0;
            for mv in 3200..=4250 {
                let p = voltage_level(mv, state);
                assert!(p >= prev && p <= 100);
                prev = p;
            }
        }
    }
    #[test]
    #[ignore = "read-only battery requests on all connected wireless peripherals"]
    fn read_known_peripherals() {
        let report = discover_all([true; 3], [false; 3], true, &[]);
        for (i, s) in report.primary.iter().enumerate() {
            println!("primary[{i}] {} {s:?}", s.label(Peripheral::ALL[i]));
        }
        for e in &report.extras {
            println!(
                "extra[{:016x}] {:?} {} {:?}",
                e.key,
                e.kind,
                e.state.sample.kind_label(e.kind),
                e.state.sample
            );
        }
        println!("bt_container_keys={}", report.bt_container_keys.len());
        assert!(
            report
                .primary
                .iter()
                .all(|s| s.battery.is_none_or(|b| b.percent <= 100))
        );
        assert!(
            report
                .extras
                .iter()
                .all(|e| e.state.sample.battery.is_none_or(|b| b.percent <= 100))
        );
    }
}

#[test]
#[ignore = "check only the HyperX status and voltage on the connected receiver"]
fn live_hyperx() {
    for _ in 0..3 {
        println!("HyperX {:?}", poll_devices([false, false, true])[2]);
        std::thread::sleep(std::time::Duration::from_millis(330));
    }
}

#[cfg(test)]
mod history_tests {
    use super::*;
    #[test]
    fn sequenced_keyboard_echo_with_padding_has_no_zero_percent_reading() {
        let mut reply = [0; 32];
        reply[..4].copy_from_slice(&[4, 1, 0, 0x1a]);
        reply[31] = 0xff;
        assert_eq!(parse_keyboard(&reply, 1), None);
    }

    #[test]
    fn clock_rollback_discards_a_future_last_reading_until_reconnected() {
        let mut book = DeviceBook::default();
        let mut input = [Sample::default(); 3];
        input[0] = Sample {
            connection: Connection::Wireless,
            product: None,
            model: ModelName::default(),
            battery: Some(Battery {
                percent: 18,
                charging: true,
            }),
            mv: None,
        };
        book.observe(input, 1000);
        let sleeping = [Sample::status(Connection::NoLink); 3];
        book.observe(sleeping, 1050);
        assert_eq!(book.0[0].display(), Display::LastKnown(18));
        assert!(book.observe(sleeping, 900));
        assert_eq!(book.0[0].display(), Display::Unknown);
        assert_eq!(book.history()[0], None);
        book.observe(input, 901);
        assert_eq!(
            book.0[0].display(),
            Display::Live(input[0].battery.unwrap())
        );
    }

    #[test]
    fn out_of_range_live_readings_do_not_replace_the_last_valid_level() {
        let mut book = DeviceBook::default();
        let mut samples = [Sample::default(); 3];
        for (now, percent, mv) in [(500, 60, 3838), (600, 101, 3900), (700, 0, 0)] {
            samples[2] = Sample {
                connection: Connection::Wireless,
                product: None,
                model: ModelName::default(),
                battery: Some(Battery {
                    percent,
                    charging: false,
                }),
                mv: Some(mv),
            };
            book.observe(samples, now);
            assert_eq!(book.history()[2].unwrap().seen, 500);
        }
        assert_eq!(book.0[2].display(), Display::LastKnown(60));
    }

    #[test]
    fn disconnected_data_cannot_refresh_an_old_level_or_charging_flag() {
        let mut book = DeviceBook::default();
        let mut samples = [Sample::default(); 3];
        samples[2] = Sample {
            connection: Connection::Wireless,
            product: None,
            model: ModelName::default(),
            battery: Some(Battery {
                percent: 67,
                charging: true,
            }),
            mv: Some(3990),
        };
        book.observe(samples, 500);
        samples[2].connection = Connection::NoLink;
        book.observe(samples, 800);
        assert_eq!(book.0[2].display(), Display::LastKnown(67));
        assert_eq!(book.0[2].sample, Sample::status(Connection::NoLink));
        assert_eq!(book.history()[2].unwrap().seen, 500);
    }

    #[test]
    fn no_radio_echo_can_turn_into_zero_percent() {
        let mut echo = [0u8; 64];
        echo[..4].copy_from_slice(&[4, 1, 1, 0x1a]);
        assert_eq!(parse_keyboard(&echo, 257), None);
        echo[4] = 2;
        assert_eq!(
            parse_keyboard(&echo, 257),
            Some(Battery {
                percent: 0,
                charging: false
            })
        );
    }
    #[test]
    fn last_sample_is_marked_offline_and_never_charging_after_restart() {
        let mut book = DeviceBook::default();
        let mut s = [Sample::default(); 3];
        s[2] = Sample {
            connection: Connection::Wireless,
            product: None,
            model: ModelName::default(),
            battery: Some(Battery {
                percent: 58,
                charging: true,
            }),
            mv: Some(3829),
        };
        book.observe(s, 500);
        let history = book.history();
        assert_eq!(history[2].unwrap().mv, Some(3829));
        let mut loaded = DeviceBook::from_history(history, 510);
        assert!(loaded.0[2].sample.battery.is_none());
        assert_eq!(loaded.0[2].display(), Display::LastKnown(58));
        loaded.observe([Sample::status(Connection::NoLink); 3], 520);
        assert_eq!(loaded.0[2].display(), Display::LastKnown(58));
        assert_eq!(
            DeviceBook::from_history(history, 500 + 86400 * 8).0[2].display(),
            Display::Unknown
        );
    }
}
