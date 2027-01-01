//! Fast 2-stage native Win32 HID enumeration, PnP container/bus-description lookup,
//! logical device grouping, and bounded overlapped HID transport (zero subprocesses).
use std::{
    collections::{HashMap, HashSet},
    io,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, HumanInterfaceDevice::*, Properties::*},
        Foundation::*,
        Storage::FileSystem::*,
        UI::Input::*,
    },
    core::GUID,
};

#[derive(Clone, Debug)]
pub struct Channel {
    pub path: Vec<u16>,
    pub path_str: String,
    pub page: u16,
    pub usage: u16,
    pub interface: Option<i32>,
    pub in_len: u16,
    pub out_len: u16,
    pub feat_len: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReceiverSlot {
    pub slot: u8,
    pub wpid: u16,
    pub kind_code: u8,
}

#[derive(Clone, Debug)]
pub struct LogicalDevice {
    pub id: String,
    pub vid: u16,
    pub pid: u16,
    pub product: String,
    pub manufacturer: String,
    pub serial: String,
    pub bus_desc: String,
    pub container: Option<windows_core::GUID>,
    pub container_key: Option<u64>,
    pub is_bluetooth: bool,
    pub channels: Vec<Channel>,
    pub receiver_slot: Option<ReceiverSlot>,
    pub expanded_parent: bool,
}

impl LogicalDevice {
    pub fn find_channel(&self, page: u16, usage: Option<u16>) -> Option<&Channel> {
        let on_page = || self.channels.iter().filter(|c| c.page == page);
        if let Some(u) = usage {
            on_page()
                .find(|c| c.usage == u)
                .or_else(|| on_page().next())
        } else {
            on_page().next()
        }
    }

    pub fn has_collection(&self, page: u16, usage: u16) -> bool {
        self.channels
            .iter()
            .any(|c| c.page == page && c.usage == usage)
    }

    pub fn display_product(&self) -> &str {
        if !self.product.is_empty() {
            &self.product
        } else if !self.bus_desc.is_empty() {
            &self.bus_desc
        } else {
            ""
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct RawHidEntry {
    pub vid: u16,
    pub pid: u16,
    pub page: u16,
    pub usage: u16,
    pub path: Vec<u16>,
    pub path_str: String,
    pub interface: Option<i32>,
    pub is_bluetooth: bool,
}

/// Stage 1: enumerate all HID collections via GetRawInputDeviceList + RIDI_DEVICEINFO
/// without opening any device handles.
pub(crate) fn enumerate_raw(
    mut keep: impl FnMut(&RawHidEntry) -> bool,
) -> io::Result<Vec<RawHidEntry>> {
    let mut list = Vec::new();
    let mut count = 0u32;
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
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
        let mut out = Vec::new();
        for item in &list[..n as usize] {
            if let Some(entry) = raw_entry(item)
                && keep(&entry)
            {
                out.push(entry);
            }
        }
        return Ok(out);
    }
    Err(io::Error::other("HID device list is changing"))
}

fn raw_entry(item: &RAWINPUTDEVICELIST) -> Option<RawHidEntry> {
    if item.dwType != RIM_TYPEHID {
        return None;
    }
    let mut bytes = size_of::<RID_DEVICE_INFO>() as u32;
    let mut info = RID_DEVICE_INFO {
        cbSize: bytes,
        ..Default::default()
    };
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
        let vid = u16::try_from(h.dwVendorId).ok()?;
        let pid = u16::try_from(h.dwProductId).ok()?;
        let mut len = 0u32;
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
        let nul = path.iter().position(|&c| c == 0).unwrap_or(path.len());
        path.truncate(nul);
        path.push(0);
        let path_str = String::from_utf16_lossy(&path[..nul]);
        let interface = interface_of_path(&path_str);
        let is_bluetooth = is_bluetooth_path(&path_str);
        Some(RawHidEntry {
            vid,
            pid,
            page: h.usUsagePage,
            usage: h.usUsage,
            path,
            path_str,
            interface,
            is_bluetooth,
        })
    }
}

pub(crate) fn interface_of_path(path: &str) -> Option<i32> {
    let lower = path.to_ascii_lowercase();
    let idx = lower.find("&mi_")?;
    let hex = lower.get(idx + 4..idx + 6)?;
    i32::from_str_radix(hex, 16).ok()
}

pub(crate) fn is_bluetooth_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("00001124-0000-1000-8000-00805f9b34fb")
        || lower.contains("00001812-0000-1000-8000-00805f9b34fb")
        || lower.contains("bthledevice")
        || lower.contains("bthenum")
}

pub(crate) fn instance_of_path(path: &str) -> Option<String> {
    let mut parts = path.split('#');
    let head = parts.next()?;
    let second = parts.next()?;
    let third = parts.next()?;
    if !head.to_ascii_lowercase().ends_with("hid") {
        return None;
    }
    Some(format!("HID\\{second}\\{third}").to_ascii_uppercase())
}

fn guid_from_sys(g: GUID) -> windows_core::GUID {
    windows_core::GUID::from_values(g.data1, g.data2, g.data3, g.data4)
}

fn devnode_guid(node: u32, key: &DEVPROPKEY) -> Option<windows_core::GUID> {
    let mut buf = [0u8; 32];
    let mut len = buf.len() as u32;
    let mut kind = 0u32;
    let status =
        unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, buf.as_mut_ptr(), &mut len, 0) };
    if status != CR_SUCCESS || kind != DEVPROP_TYPE_GUID || len as usize != size_of::<GUID>() {
        return None;
    }
    let g = guid_from_sys(unsafe { buf.as_ptr().cast::<GUID>().read_unaligned() });
    (!matches!(g.to_u128(), 0 | 0xffff_ffff_ffff_ffff)).then_some(g)
}

fn devnode_string(node: u32, key: &DEVPROPKEY) -> Option<String> {
    let mut buf = [0u8; 512];
    let mut len = buf.len() as u32;
    let mut kind = 0u32;
    let status =
        unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, buf.as_mut_ptr(), &mut len, 0) };
    if status != CR_SUCCESS || kind != DEVPROP_TYPE_STRING || len < 2 || len % 2 != 0 {
        return None;
    }
    let units = buf[..len as usize]
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .take_while(|&w| w != 0);
    let s: String = char::decode_utf16(units).flatten().collect();
    let trimmed = s.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn is_generic_bus_desc(s: &str) -> bool {
    let low = s.trim().to_ascii_lowercase();
    low.is_empty()
        || matches!(
            low.as_str(),
            "usb composite device"
                | "usb input device"
                | "hid-compliant device"
                | "hid-compliant mouse"
                | "hid-compliant vendor-defined device"
                | "hid keyboard device"
        )
}

/// Direct CfgMgr32 PnP lookup for ContainerId and BusReportedDeviceDesc (zero subprocesses).
pub(crate) fn pnp_details(path_str: &str) -> (Option<windows_core::GUID>, Option<String>) {
    let Some(inst) = instance_of_path(path_str) else {
        return (None, None);
    };
    let wide: Vec<u16> = inst.encode_utf16().chain([0]).collect();
    let mut node = 0u32;
    if unsafe { CM_Locate_DevNodeW(&mut node, wide.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) }
        != CR_SUCCESS
    {
        return (None, None);
    }
    let container = devnode_guid(node, &DEVPKEY_Device_ContainerId);
    let mut bus_desc = devnode_string(node, &DEVPKEY_Device_BusReportedDeviceDesc)
        .filter(|s| !is_generic_bus_desc(s));
    if bus_desc.is_none() {
        let mut cur = node;
        for _ in 0..2 {
            let mut parent = 0u32;
            if unsafe { CM_Get_Parent(&mut parent, cur, 0) } != CR_SUCCESS {
                break;
            }
            if let Some(desc) = devnode_string(parent, &DEVPKEY_Device_BusReportedDeviceDesc)
                .filter(|s| !is_generic_bus_desc(s))
            {
                bus_desc = Some(desc);
                break;
            }
            cur = parent;
        }
    }
    (container, bus_desc)
}

struct Metadata {
    caps: HIDP_CAPS,
    product: String,
    manufacturer: String,
    serial: String,
}

fn read_hid_string(
    raw: HANDLE,
    query: unsafe extern "system" fn(HANDLE, *mut core::ffi::c_void, u32) -> bool,
) -> String {
    let mut buf = [0u16; 128];
    if unsafe { query(raw, buf.as_mut_ptr().cast(), size_of::<[u16; 128]>() as u32) } {
        let len = buf.iter().position(|&w| w == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len]).trim().to_owned()
    } else {
        String::new()
    }
}

fn open_metadata(entry: &RawHidEntry) -> Option<Metadata> {
    unsafe {
        let raw = CreateFileW(
            entry.path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if raw == INVALID_HANDLE_VALUE {
            return None;
        }
        let file = OwnedHandle::from_raw_handle(raw);
        let mut attrs = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        if !HidD_GetAttributes(file.as_raw_handle(), &mut attrs)
            || attrs.VendorID != entry.vid
            || attrs.ProductID != entry.pid
        {
            return None;
        }
        let mut preparsed = 0;
        if !HidD_GetPreparsedData(file.as_raw_handle(), &mut preparsed) {
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        let status = HidP_GetCaps(preparsed, &mut caps);
        HidD_FreePreparsedData(preparsed);
        if status != HIDP_STATUS_SUCCESS {
            return None;
        }
        let product = read_hid_string(file.as_raw_handle(), HidD_GetProductString);
        let manufacturer = read_hid_string(file.as_raw_handle(), HidD_GetManufacturerString);
        let serial = read_hid_string(file.as_raw_handle(), HidD_GetSerialNumberString);
        Some(Metadata {
            caps,
            product,
            manufacturer,
            serial,
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct EnrichedChannel {
    pub vid: u16,
    pub pid: u16,
    pub product: String,
    pub manufacturer: String,
    pub serial: String,
    pub bus_desc: String,
    pub container: Option<windows_core::GUID>,
    pub is_bluetooth: bool,
    pub channel: Channel,
}

/// Stage 2: inspect metadata & PnP container for candidate collections and group into LogicalDevices.
pub(crate) fn list_logical_devices(
    keep: impl FnMut(&RawHidEntry) -> bool,
) -> io::Result<Vec<LogicalDevice>> {
    let raw = enumerate_raw(keep)?;
    let mut enriched = Vec::with_capacity(raw.len());
    for entry in raw {
        let Some(meta) = open_metadata(&entry) else {
            continue;
        };
        let (container, bus_desc) = pnp_details(&entry.path_str);
        enriched.push(EnrichedChannel {
            vid: entry.vid,
            pid: entry.pid,
            product: meta.product,
            manufacturer: meta.manufacturer,
            serial: meta.serial,
            bus_desc: bus_desc.unwrap_or_default(),
            container,
            is_bluetooth: entry.is_bluetooth,
            channel: Channel {
                path: entry.path,
                path_str: entry.path_str,
                page: entry.page,
                usage: entry.usage,
                interface: entry.interface,
                in_len: meta.caps.InputReportByteLength,
                out_len: meta.caps.OutputReportByteLength,
                feat_len: meta.caps.FeatureReportByteLength,
            },
        });
    }
    Ok(group_devices(enriched))
}

/// Faithful native port of BatteryHub's catalog.js `groupDevices` + `shareSerialless`.
pub(crate) fn group_devices(raw: Vec<EnrichedChannel>) -> Vec<LogicalDevice> {
    let with_serial: HashSet<(u16, u16)> = raw
        .iter()
        .filter(|e| !e.serial.is_empty())
        .map(|e| (e.vid, e.pid))
        .collect();

    let mut order: Vec<String> = Vec::new();
    let mut groups: HashMap<String, LogicalDevice> = HashMap::new();

    for item in raw {
        let base = format!("{}:{}:", item.vid, item.pid);
        let key = if !item.serial.is_empty() {
            format!("{base}{}", item.serial)
        } else if with_serial.contains(&(item.vid, item.pid)) {
            base
        } else if let Some(c) = item.container {
            let hex = format!("{:032x}", c.to_u128());
            format!("{base}~{}", &hex[..12])
        } else {
            base
        };

        let entry = groups.entry(key.clone()).or_insert_with(|| {
            order.push(key.clone());
            let mut product = item.product.trim().replace('_', " ");
            if product.is_empty() && !item.bus_desc.is_empty() {
                product = item.bus_desc.trim().replace('_', " ");
            }
            if product.is_empty()
                && item.vid == 0x1532
                && let Some(name) = super::drivers::razer_devices::fallback_name(item.pid)
            {
                product = name;
            }
            LogicalDevice {
                id: key,
                vid: item.vid,
                pid: item.pid,
                product,
                manufacturer: item.manufacturer.clone(),
                serial: item.serial.clone(),
                bus_desc: item.bus_desc.clone(),
                container: item.container,
                container_key: item.container.map(super::bluetooth::local_key),
                is_bluetooth: item.is_bluetooth,
                channels: Vec::new(),
                receiver_slot: None,
                expanded_parent: false,
            }
        });
        if entry.product.is_empty() && !item.product.is_empty() {
            entry.product = item.product.trim().replace('_', " ");
        }
        if entry.bus_desc.is_empty() && !item.bus_desc.is_empty() {
            entry.bus_desc = item.bus_desc;
        }
        if entry.container.is_none() && item.container.is_some() {
            entry.container = item.container;
            entry.container_key = item.container.map(super::bluetooth::local_key);
        }
        entry.is_bluetooth |= item.is_bluetooth;
        entry.channels.push(item.channel);
    }

    let mut out: Vec<LogicalDevice> = order
        .into_iter()
        .filter_map(|k| groups.remove(&k))
        .collect();
    share_serialless(&mut out);
    out
}

fn share_serialless(devices: &mut [LogicalDevice]) {
    let mut additions: Vec<(usize, Vec<Channel>)> = Vec::new();
    for (bi, bare) in devices.iter().enumerate() {
        if !bare.serial.is_empty() {
            continue;
        }
        let mut named_iter = devices.iter().enumerate().filter(|&(ni, g)| {
            ni != bi && !g.serial.is_empty() && g.vid == bare.vid && g.pid == bare.pid
        });
        let Some((ni, into)) = named_iter.next() else {
            continue;
        };
        if named_iter.next().is_some() {
            continue;
        }
        let extra: Vec<Channel> = bare
            .channels
            .iter()
            .filter(|c| {
                !into.channels.iter().any(|o| {
                    o.path == c.path
                        || (o.page == c.page && o.usage == c.usage && o.interface == c.interface)
                })
            })
            .cloned()
            .collect();
        if !extra.is_empty() {
            additions.push((ni, extra));
        }
    }
    for (idx, chans) in additions {
        devices[idx].channels.extend(chans);
    }
}

/// Stable opaque 64-bit FNV-1a key (never 0) for local device identity.
pub fn stable_key(seed: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in seed.as_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
    }
    hash.max(1)
}

#[derive(Debug)]
pub enum HidError {
    Timeout,
    Refused,
    ReadUnsupported,
    Io(io::Error),
}

impl HidError {
    pub fn is_timeout(&self) -> bool {
        matches!(self, Self::Timeout)
    }
    pub fn is_refused(&self) -> bool {
        matches!(self, Self::Refused)
    }
    pub fn is_read_fail(&self) -> bool {
        matches!(self, Self::ReadUnsupported | Self::Refused | Self::Io(_))
    }
}

impl From<io::Error> for HidError {
    fn from(err: io::Error) -> Self {
        match err.raw_os_error() {
            Some(x) if x == WAIT_TIMEOUT as i32 => Self::Timeout,
            Some(x)
                if x == ERROR_INVALID_PARAMETER as i32
                    || x == ERROR_INVALID_USER_BUFFER as i32
                    || x == ERROR_GEN_FAILURE as i32
                    || x == ERROR_NOT_SUPPORTED as i32
                    || x == ERROR_INVALID_FUNCTION as i32
                    || x == ERROR_CRC as i32 =>
            {
                Self::Refused
            }
            _ => Self::Io(err),
        }
    }
}

pub struct HidHandle {
    handle: OwnedHandle,
    pub in_len: u16,
    pub out_len: u16,
    pub feat_len: u16,
}

impl HidHandle {
    pub fn open_rw(channel: &Channel) -> Result<Self, HidError> {
        Self::open_mode(channel, GENERIC_READ | GENERIC_WRITE, FILE_FLAG_OVERLAPPED)
    }

    pub fn open_ro(channel: &Channel) -> Result<Self, HidError> {
        Self::open_mode(channel, GENERIC_READ, FILE_FLAG_OVERLAPPED)
    }

    pub fn open_meta(channel: &Channel) -> Result<Self, HidError> {
        Self::open_mode(channel, 0, 0)
    }

    /// Open RW if possible, else meta (0) for feature/control-report-only channels.
    pub fn open_feature(channel: &Channel) -> Result<Self, HidError> {
        Self::open_rw(channel).or_else(|_| Self::open_mode(channel, 0, FILE_FLAG_OVERLAPPED))
    }

    fn open_mode(channel: &Channel, access: u32, flags: u32) -> Result<Self, HidError> {
        unsafe {
            let raw = CreateFileW(
                channel.path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                flags,
                null_mut(),
            );
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error().into());
            }
            let handle = OwnedHandle::from_raw_handle(raw);
            Ok(Self {
                handle,
                in_len: channel.in_len,
                out_len: channel.out_len,
                feat_len: channel.feat_len,
            })
        }
    }

    pub fn raw_handle(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    pub fn write_report(&self, data: &[u8], timeout_ms: u32) -> Result<(), HidError> {
        if self.out_len == 0 {
            return Err(HidError::Refused);
        }
        let target_len = self.out_len as usize;
        if data.len() > target_len && data[target_len..].iter().any(|&b| b != 0) {
            return Err(HidError::Refused);
        }
        let mut buf = vec![0u8; target_len];
        let copy_len = data.len().min(target_len);
        buf[..copy_len].copy_from_slice(&data[..copy_len]);
        let n = super::transfer(&self.handle, &mut buf, super::Operation::Write, timeout_ms)?;
        if n == 0 {
            Err(HidError::Refused)
        } else {
            Ok(())
        }
    }

    /// Reads one HID input report. Matches Windows hidapi convention: strips a leading
    /// 0x00 byte (unnumbered report ID) when `n > 1 && buf[0] == 0x00`.
    pub fn read_report(&self, timeout_ms: u32) -> Result<Vec<u8>, HidError> {
        let raw = self.read_report_raw(timeout_ms)?;
        if raw.len() > 1 && raw[0] == 0x00 {
            Ok(raw[1..].to_vec())
        } else {
            Ok(raw)
        }
    }

    pub fn read_report_raw(&self, timeout_ms: u32) -> Result<Vec<u8>, HidError> {
        if self.in_len == 0 {
            return Err(HidError::ReadUnsupported);
        }
        let mut buf = vec![0u8; self.in_len as usize];
        let n = super::transfer(&self.handle, &mut buf, super::Operation::Read, timeout_ms)?;
        buf.truncate(n);
        Ok(buf)
    }

    /// Drains already-buffered input reports from Windows' HID ring buffer without blocking.
    pub fn drain_queued(&self) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        for _ in 0..32 {
            match self.read_report(0) {
                Ok(frame) if !frame.is_empty() => out.push(frame),
                _ => break,
            }
        }
        out
    }

    pub fn set_feature(&self, data: &[u8], timeout_ms: u32) -> Result<(), HidError> {
        if self.feat_len == 0 && data.is_empty() {
            return Err(HidError::Refused);
        }
        let target_len = if self.feat_len > 0
            && (data.len() <= self.feat_len as usize
                || data[self.feat_len as usize..].iter().all(|&b| b == 0))
        {
            self.feat_len as usize
        } else {
            data.len()
        };
        let mut buf = vec![0u8; target_len];
        let copy_len = data.len().min(target_len);
        buf[..copy_len].copy_from_slice(&data[..copy_len]);
        match super::transfer(
            &self.handle,
            &mut buf,
            super::Operation::SetFeature,
            timeout_ms,
        ) {
            Ok(_) => Ok(()),
            Err(e) => {
                // Direct HidD_SetFeature fallback for non-overlapped handles.
                if unsafe {
                    HidD_SetFeature(
                        self.handle.as_raw_handle(),
                        buf.as_mut_ptr().cast(),
                        buf.len() as u32,
                    )
                } {
                    Ok(())
                } else {
                    Err(e.into())
                }
            }
        }
    }

    /// Keeps byte 0 (the report ID, even when 0x00), matching hidapi's getFeatureReport.
    pub fn get_feature(
        &self,
        report_id: u8,
        desired_len: usize,
        timeout_ms: u32,
    ) -> Result<Vec<u8>, HidError> {
        let primary_len = desired_len.max(self.feat_len as usize).max(2);
        let attempt = |len: usize| -> Result<Vec<u8>, HidError> {
            let mut buf = vec![0u8; len];
            buf[0] = report_id;
            match super::transfer(
                &self.handle,
                &mut buf,
                super::Operation::GetFeature,
                timeout_ms,
            ) {
                Ok(n) => {
                    buf.truncate(n.max(1));
                    Ok(buf)
                }
                Err(e) => {
                    buf.fill(0);
                    buf[0] = report_id;
                    if unsafe {
                        HidD_GetFeature(
                            self.handle.as_raw_handle(),
                            buf.as_mut_ptr().cast(),
                            buf.len() as u32,
                        )
                    } {
                        Ok(buf)
                    } else {
                        Err(e.into())
                    }
                }
            }
        };
        match attempt(primary_len) {
            Ok(v) => Ok(v),
            Err(e) if desired_len > 0 && desired_len != primary_len => {
                attempt(desired_len).or(Err(e))
            }
            Err(e) if self.feat_len > 0 && (self.feat_len as usize) != primary_len => {
                attempt(self.feat_len as usize).or(Err(e))
            }
            Err(e) => Err(e),
        }
    }

    /// Direct Win32 HidD_SetOutputReport (USB control transfer) — zero PowerShell!
    pub fn set_output_report(&self, data: &[u8]) -> Result<(), HidError> {
        let len = data.len().max(self.out_len as usize);
        if len == 0 {
            return Err(HidError::Refused);
        }
        let mut buf = vec![0u8; len];
        buf[..data.len()].copy_from_slice(data);
        if unsafe {
            HidD_SetOutputReport(
                self.handle.as_raw_handle(),
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
            )
        } {
            Ok(())
        } else {
            Err(io::Error::last_os_error().into())
        }
    }

    /// Direct Win32 HidD_GetInputReport — zero PowerShell! Keeps byte 0 (report ID).
    pub fn get_input_report(&self, report_id: u8, size: usize) -> Result<Vec<u8>, HidError> {
        let primary = size.max(self.in_len as usize).max(2);
        let try_size = |len: usize| -> Result<Vec<u8>, HidError> {
            let mut buf = vec![0u8; len];
            buf[0] = report_id;
            if unsafe {
                HidD_GetInputReport(
                    self.handle.as_raw_handle(),
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                )
            } {
                Ok(buf)
            } else {
                Err(io::Error::last_os_error().into())
            }
        };
        match try_size(primary) {
            Ok(v) => Ok(v),
            Err(e) if size > 0 && size != primary => try_size(size).or(Err(e)),
            Err(e) => Err(e),
        }
    }

    /// Write one request and wait up to `timeout_ms` for a matching input report.
    pub fn exchange<T>(
        &self,
        request: &[u8],
        timeout_ms: u32,
        again_ms: Option<u32>,
        mut accept: impl FnMut(&[u8]) -> Option<T>,
    ) -> Result<T, HidError> {
        let _ = self.drain_queued();
        self.write_report(request, 250)?;
        let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
        let mut last_send = Instant::now();
        while Instant::now() < deadline {
            if let Some(interval) = again_ms
                && last_send.elapsed() >= Duration::from_millis(u64::from(interval))
            {
                let _ = self.write_report(request, 200);
                last_send = Instant::now();
            }
            let remain = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .clamp(1, 100) as u32;
            match self.read_report(remain) {
                Ok(frame) if !frame.is_empty() => {
                    if let Some(value) = accept(&frame) {
                        return Ok(value);
                    }
                }
                Ok(_) | Err(HidError::Timeout) => continue,
                Err(e) => return Err(e),
            }
        }
        Err(HidError::Timeout)
    }
}

/// Bounded cache of open HID read handles for passive push-only devices (max 8 handles).
/// Because `transfer()` always cancels and drains on timeout, closing handles is always safe.
#[derive(Default)]
pub struct ListenerPool {
    handles: HashMap<Vec<u16>, HidHandle>,
}

impl ListenerPool {
    pub fn acquire_rw_or_ro(&mut self, channel: &Channel) -> Result<&HidHandle, HidError> {
        if !self.handles.contains_key(&channel.path) {
            if self.handles.len() >= 8
                && let Some(first) = self.handles.keys().next().cloned()
            {
                self.handles.remove(&first);
            }
            let h = HidHandle::open_rw(channel).or_else(|_| HidHandle::open_ro(channel))?;
            self.handles.insert(channel.path.clone(), h);
        }
        Ok(self.handles.get(&channel.path).expect("inserted"))
    }

    pub fn drop_path(&mut self, path: &[u16]) {
        self.handles.remove(path);
    }

    pub fn retain_paths(&mut self, active: &HashSet<Vec<u16>>) {
        self.handles.retain(|k, _| active.contains(k));
    }
}

pub fn scale_range(value: u8, min: u8, max: u8) -> u8 {
    if max <= min {
        return 0;
    }
    let num = (f32::from(value) - f32::from(min)) * 100.0 / (f32::from(max) - f32::from(min));
    num.clamp(0.0, 100.0).round() as u8
}

/// Linearly interpolates percentage from a descending `(millivolts, percent)` curve.
pub fn from_voltage(mv: u16, points: &[(u16, u8)]) -> u8 {
    if points.is_empty() {
        return 0;
    }
    if mv >= points[0].0 {
        return points[0].1;
    }
    for pair in points.windows(2) {
        let (hi_v, hi_p) = pair[0];
        let (lo_v, lo_p) = pair[1];
        if mv >= lo_v {
            let span = hi_v.saturating_sub(lo_v);
            if span == 0 {
                return lo_p;
            }
            let frac =
                f32::from(mv - lo_v) * f32::from(hi_p.saturating_sub(lo_p)) / f32::from(span);
            return (f32::from(lo_p) + frac).round().clamp(0.0, 100.0) as u8;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_hid_path_interface_instance_and_bluetooth() {
        let p = r"\\?\HID#VID_373B&PID_11F2&MI_01&Col02#7&1234&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert_eq!(interface_of_path(p), Some(1));
        assert_eq!(
            instance_of_path(p).as_deref(),
            Some(r"HID\VID_373B&PID_11F2&MI_01&COL02\7&1234&0&0001")
        );
        assert!(!is_bluetooth_path(p));

        let bt = r"\\?\HID#{00001124-0000-1000-8000-00805f9b34fb}_VID&0002054c_PID&0ce6#8&2a3b4c5d&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";
        assert!(is_bluetooth_path(bt));
    }

    #[test]
    fn share_serialless_copies_missing_collections_to_unique_serial_group() {
        let mk = |serial: &str, page: u16, usage: u16, path: &str| EnrichedChannel {
            vid: 0x1532,
            pid: 0x009c,
            product: "Razer Mouse".into(),
            manufacturer: String::new(),
            serial: serial.into(),
            bus_desc: String::new(),
            container: None,
            is_bluetooth: false,
            channel: Channel {
                path: path.encode_utf16().chain([0]).collect(),
                path_str: path.into(),
                page,
                usage,
                interface: Some(0),
                in_len: 16,
                out_len: 16,
                feat_len: 91,
            },
        };
        let grouped = group_devices(vec![mk("SER123", 0xff00, 1, "p1"), mk("", 0x01, 2, "p2")]);
        let named = grouped.iter().find(|d| d.serial == "SER123").unwrap();
        assert_eq!(named.channels.len(), 2);
        assert!(named.has_collection(0x01, 2));
    }

    #[test]
    fn two_serialless_dongles_stay_separate_by_container_id() {
        let c1 = windows_core::GUID::from_u128(0x1111_2222_3333_4444_5555_6666_7777_8888);
        let c2 = windows_core::GUID::from_u128(0x9999_aaaa_bbbb_cccc_dddd_eeee_ffff_0000);
        let mk = |c, path: &str| EnrichedChannel {
            vid: 0x373b,
            pid: 0x11fe,
            product: "Dongle".into(),
            manufacturer: String::new(),
            serial: String::new(),
            bus_desc: String::new(),
            container: Some(c),
            is_bluetooth: false,
            channel: Channel {
                path: path.encode_utf16().chain([0]).collect(),
                path_str: path.into(),
                page: 0xff02,
                usage: 2,
                interface: Some(1),
                in_len: 17,
                out_len: 17,
                feat_len: 0,
            },
        };
        let grouped = group_devices(vec![mk(c1, "p1"), mk(c2, "p2")]);
        assert_eq!(grouped.len(), 2);
        assert_ne!(grouped[0].id, grouped[1].id);
        assert_ne!(grouped[0].container_key, grouped[1].container_key);
    }
}
