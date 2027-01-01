//! Connected Bluetooth charge levels reported by Windows. No active radio discovery.
use crate::storage::wide;
use std::{
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, DeviceQuery::*, Properties::*},
        Foundation::DEVPROPKEY,
    },
    core::GUID,
};

#[derive(Clone, PartialEq, Eq)]
pub struct Accessory {
    /// Opaque local preference key. Never send names or container IDs to disk.
    pub key: u64,
    pub name: String,
    pub percent: u8,
}

impl std::fmt::Debug for Accessory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Accessory")
            .field("percent", &self.percent)
            .finish_non_exhaustive()
    }
}

// Stable FNV-1a over the canonical byte order of the Windows container GUID.
// This only identifies a local selection. Zero is reserved for an invalid key.
pub(crate) fn local_key(container: windows_core::GUID) -> u64 {
    let mut key = 0xcbf2_9ce4_8422_2325u64;
    for byte in container.to_u128().to_be_bytes() {
        key = (key ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
    }
    key.max(1)
}

const BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x49cd1f76_5626_4b17_a4e8_18b4aa1a2213),
    pid: 10,
};
// Alternative battery property exposed by some Bluetooth device drivers.
const FALLBACK: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
    pid: 2,
};

fn percent(kind: u32, bytes: &[u8]) -> Option<u8> {
    let value = match (kind, bytes) {
        (DEVPROP_TYPE_BYTE, [v]) => *v,
        (DEVPROP_TYPE_UINT32, b) => u8::try_from(u32::from_le_bytes(b.try_into().ok()?)).ok()?,
        _ => return None,
    };
    (value <= 100).then_some(value)
}
fn friendly(kind: u32, bytes: &[u8]) -> Option<String> {
    if kind != DEVPROP_TYPE_STRING || bytes.len() % 2 != 0 {
        return None;
    }
    let units = bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .take_while(|v| *v != 0);
    let mut name: String = char::decode_utf16(units)
        .flatten()
        .filter(|&c| !super::alias::is_ignored(c))
        .skip_while(|c| c.is_whitespace())
        .take(56)
        .collect();
    name.truncate(name.trim_end().len());
    (!name.is_empty()).then_some(name)
}
fn node_property<T>(
    deadline: Instant,
    node: u32,
    key: &DEVPROPKEY,
    decode: impl FnOnce(u32, &[u8]) -> Option<T>,
) -> Option<T> {
    if Instant::now() >= deadline {
        return None;
    }
    let mut buffer = [0; 1024];
    let mut len = buffer.len() as u32;
    let mut kind = 0;
    // The configuration manager writes at most len bytes into our stack buffer.
    let status =
        unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, buffer.as_mut_ptr(), &mut len, 0) };
    if status != CR_SUCCESS {
        return None;
    }
    decode(kind, buffer.get(..len as usize)?)
}

fn id(g: GUID) -> windows_core::GUID {
    windows_core::GUID::from_values(g.data1, g.data2, g.data3, g.data4)
}
fn container(kind: u32, bytes: &[u8]) -> Option<windows_core::GUID> {
    if kind != DEVPROP_TYPE_GUID || bytes.len() != size_of::<GUID>() {
        return None;
    }
    // GUID is a plain struct of integers. Device property buffers need not be aligned.
    let value = id(unsafe { bytes.as_ptr().cast::<GUID>().read_unaligned() });
    (!matches!(value.to_u128(), 0 | 0xffff_ffff_ffff_ffff)).then_some(value)
}
#[derive(Default)]
struct Details {
    connected: bool,
    name: Option<String>,
    charge: Option<u8>,
}
impl Details {
    fn add(&mut self, key: DEVPROPKEY, kind: u32, data: &[u8]) {
        let is = |prop: DEVPROPKEY| key.pid == prop.pid && id(key.fmtid) == id(prop.fmtid);
        if is(DEVPKEY_DeviceContainer_IsConnected) {
            self.connected = kind == DEVPROP_TYPE_BOOLEAN && data == [DEVPROP_TRUE];
        } else if is(DEVPKEY_DeviceContainer_FriendlyName) {
            self.name = friendly(kind, data);
        } else if is(BATTERY) {
            self.charge = percent(kind, data);
        }
    }
    fn finish(
        self,
        node: u32,
        deadline: Instant,
        container: windows_core::GUID,
    ) -> Option<Accessory> {
        if !self.connected {
            return None;
        }
        let percent = self
            .charge
            .or_else(|| node_property(deadline, node, &FALLBACK, percent))?;
        let name = self
            .name
            .or_else(|| node_property(deadline, node, &DEVPKEY_Device_FriendlyName, friendly))
            .unwrap_or_else(|| "Bluetooth".into());
        Some(Accessory {
            key: local_key(container),
            name,
            percent,
        })
    }
}

fn accessory(node: u32, container: windows_core::GUID, deadline: Instant) -> Option<Accessory> {
    let lookup = wide(&format!("{{{container:?}}}"));
    let keys = [
        DEVPKEY_DeviceContainer_IsConnected,
        DEVPKEY_DeviceContainer_FriendlyName,
        BATTERY,
    ]
    .map(|key| DEVPROPCOMPKEY {
        Key: key,
        Store: DEVPROP_STORE_SYSTEM,
        LocaleName: null(),
    });
    let mut count = 0;
    let mut props = null_mut();
    let mut details = Details::default();
    // Only the synchronous query owns these values. No buffer escapes it.
    unsafe {
        let hr = DevGetObjectProperties(
            DevObjectTypeDeviceContainer,
            lookup.as_ptr(),
            0,
            keys.len() as u32,
            keys.as_ptr(),
            &mut count,
            &mut props,
        );
        if hr < 0 || props.is_null() {
            return None;
        }
        if count as usize <= keys.len() {
            for p in std::slice::from_raw_parts(props, count as usize) {
                if !p.Buffer.is_null() && (1..=1024).contains(&p.BufferSize) {
                    let bytes =
                        std::slice::from_raw_parts(p.Buffer.cast::<u8>(), p.BufferSize as usize);
                    details.add(p.CompKey.Key, p.Type, bytes);
                }
            }
        }
        DevFreeObjectProperties(count, props);
    }
    details.finish(node, deadline, container)
}

fn nodes(bus: &str, deadline: Instant) -> Vec<u16> {
    let name = wide(bus);
    let flags = CM_GETIDLIST_FILTER_PRESENT | CM_GETIDLIST_FILTER_ENUMERATOR;
    for _ in 0..3 {
        if Instant::now() >= deadline {
            break;
        }
        let mut size = 0;
        // Size and fill can race a new device. Retry only on an undersized buffer.
        unsafe {
            if CM_Get_Device_ID_List_SizeW(&mut size, name.as_ptr(), flags) != CR_SUCCESS
                || !(2..=65536).contains(&size)
                || Instant::now() >= deadline
            {
                break;
            }
            let mut list = vec![0; size as usize];
            match CM_Get_Device_ID_ListW(name.as_ptr(), list.as_mut_ptr(), size, flags) {
                CR_SUCCESS => return list,
                CR_BUFFER_SMALL => continue,
                _ => break,
            }
        }
    }
    Vec::new()
}
const MAX_ACCESSORIES: usize = 8;
const SCAN_LIMIT: Duration = Duration::from_millis(600);

fn scan(deadline: Instant, emit: &mut dyn FnMut(Accessory) -> bool) {
    let mut seen = Vec::new();
    for bus in ["BTHENUM", "BTHLE"] {
        let mut prefix = wide(&format!(r"{bus}\DEV_"));
        prefix.pop();
        let list = nodes(bus, deadline);
        for path in list.split_inclusive(|v| *v == 0) {
            if Instant::now() >= deadline {
                return;
            }
            if path.last() != Some(&0) || !path.starts_with(&prefix) {
                continue;
            }
            // A complete NUL-terminated device ID in the list is valid for this call.
            let mut node = 0;
            if unsafe { CM_Locate_DevNodeW(&mut node, path.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) }
                != CR_SUCCESS
            {
                continue;
            }
            let Some(value) = node_property(deadline, node, &DEVPKEY_Device_ContainerId, container)
            else {
                continue;
            };
            if Instant::now() >= deadline {
                return;
            }
            if !seen.contains(&value)
                && let Some(item) = accessory(node, value, deadline)
            {
                seen.push(value);
                if !emit(item) {
                    return;
                }
            }
        }
    }
}

// CM_* and DevGetObjectProperties do not take a timeout. A blocked system call
// may outlive this poll. Keep a single permit across worker restarts and release
// it only when that query exits, including on thread creation failure.
static SCANNING: AtomicBool = AtomicBool::new(false);
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        SCANNING.store(false, Ordering::Release);
    }
}

fn read_with(
    scan: impl FnOnce(Instant, &mut dyn FnMut(Accessory) -> bool) + Send + 'static,
) -> (Vec<Accessory>, bool) {
    if SCANNING.swap(true, Ordering::Acquire) {
        return (Vec::new(), false);
    }
    let permit = Permit;
    let deadline = Instant::now() + SCAN_LIMIT;
    let (send, receive) = mpsc::sync_channel(MAX_ACCESSORIES + 1);
    let started = thread::Builder::new()
        .name("Bluetooth".into())
        .spawn(move || {
            let mut count = 0;
            scan(deadline, &mut |item| {
                count += 1;
                Instant::now() < deadline
                    && send.try_send(Some(item)).is_ok()
                    && count < MAX_ACCESSORIES
            });
            // A closed channel alone can also mean a panicked driver wrapper.
            drop(permit);
            if Instant::now() < deadline {
                let _ = send.try_send(None);
            }
        });
    if started.is_err() {
        return (Vec::new(), false);
    }
    // Keep devices already read if a later driver stalls. A fresh channel per
    // request prevents late replies from being reused after disabling Bluetooth.
    let mut data = Vec::new();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match receive.recv_timeout(left) {
            Ok(Some(item)) => data.push(item),
            Ok(None) => return (data, true),
            Err(_) => break,
        }
    }
    (data, false)
}

/// Partial measurements remain usable but must not acknowledge a successful refresh.
pub fn read() -> (Vec<Accessory>, bool) {
    read_with(scan)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SAMPLE: windows_core::GUID =
        windows_core::GUID::from_u128(0x00112233_4455_6677_8899_aabbccddeeff);
    #[test]
    fn local_key_survives_rename_and_distinguishes_same_named_accessories() {
        let level = |container, name: &str| {
            Details {
                connected: true,
                name: Some(name.into()),
                charge: Some(33),
            }
            .finish(0, Instant::now(), container)
            .unwrap()
        };
        let first = level(SAMPLE, "Phone");
        let renamed = level(SAMPLE, "Telephone");
        let other = level(
            windows_core::GUID::from_u128(0x00112234_4455_6677_8899_aabbccddeeff),
            "Phone",
        );
        // Compatibility fixture: a saved selection must survive binary upgrades.
        assert_eq!(first.key, 0x52a3_9b8a_741b_3ef5);
        assert_eq!(first.key, renamed.key);
        assert_ne!(other.key, first.key);
        assert_ne!(other.key, 0);
    }

    #[test]
    fn diagnostic_output_omits_personal_device_names() {
        let item = Accessory {
            key: 12345,
            name: "My private headphones".into(),
            percent: 77,
        };
        assert!(!format!("{item:?}").contains(&item.name));
    }

    #[test]
    fn stalled_driver_cannot_delay_other_readings_or_start_overlapping_scans() {
        let (resume, wait) = mpsc::channel();
        let (finished, done) = mpsc::channel();
        let started = Instant::now();
        let (current, complete) = read_with(move |_, emit| {
            emit(Accessory {
                key: 1,
                name: "First".into(),
                percent: 0,
            });
            let _ = wait.recv_timeout(Duration::from_secs(3));
            let accepted = emit(Accessory {
                key: 2,
                name: "Late".into(),
                percent: 25,
            });
            let _ = finished.send(accepted);
        });
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(!complete, "a partial result is not a successful refresh");
        assert_eq!(
            current,
            [Accessory {
                key: 1,
                name: "First".into(),
                percent: 0
            }]
        );
        let (duplicate, complete) = read_with(|_, emit| {
            emit(Accessory {
                key: 3,
                name: "Duplicate".into(),
                percent: 91,
            });
        });
        assert!(duplicate.is_empty());
        assert!(!complete, "a skipped request is not a successful refresh");
        resume.send(()).unwrap();
        assert!(!done.recv_timeout(Duration::from_secs(2)).unwrap());

        // The helper releases its permit as the scan closure returns.
        let finished = Instant::now();
        while SCANNING.load(Ordering::Acquire) {
            assert!(finished.elapsed() < Duration::from_secs(2));
            thread::yield_now();
        }
        let (recovered, complete) = read_with(|_, emit| {
            for percent in 1..=12 {
                if !emit(Accessory {
                    key: percent.into(),
                    name: "Reconnected".into(),
                    percent,
                }) {
                    break;
                }
            }
        });
        assert!(complete);
        assert!(read_with(|_, _| {}).1, "an empty scan can still succeed");
        assert_eq!(
            recovered.iter().map(|a| a.percent).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6, 7, 8]
        );
    }

    #[test]
    fn only_a_connected_typed_device_can_publish_a_level() {
        let mut d = Details::default();
        d.add(BATTERY, DEVPROP_TYPE_BYTE, &[0]);
        d.add(
            DEVPKEY_DeviceContainer_IsConnected,
            DEVPROP_TYPE_BYTE,
            &[255],
        );
        assert!(!d.connected);
        d.add(
            DEVPKEY_DeviceContainer_IsConnected,
            DEVPROP_TYPE_BOOLEAN,
            &[DEVPROP_TRUE],
        );
        assert!(d.connected);
        d.name = Some("BT".into());
        assert_eq!(d.finish(0, Instant::now(), SAMPLE).unwrap().percent, 0);
    }
    #[test]
    fn typed_values_distinguish_zero_from_no_reading() {
        assert_eq!(percent(DEVPROP_TYPE_BYTE, &[0]), Some(0));
        assert_eq!(
            percent(DEVPROP_TYPE_UINT32, &100_u32.to_le_bytes()),
            Some(100)
        );
        assert_eq!(percent(DEVPROP_TYPE_UINT32, &256_u32.to_le_bytes()), None);
        assert_eq!(percent(DEVPROP_TYPE_BYTE, &[101]), None);
        assert_eq!(percent(DEVPROP_TYPE_BOOLEAN, &[1]), None);
        assert_eq!(percent(DEVPROP_TYPE_BYTE, &[]), None);
        assert_eq!(percent(DEVPROP_TYPE_UINT32, &[0]), None);
        assert_eq!(percent(DEVPROP_TYPE_BYTE, &[5, 0]), None);
    }
    #[test]
    fn invisible_bluetooth_names_fall_back_to_a_readable_label() {
        let encoded = "\u{feff}\u{200b}\u{200e}\u{2060}\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert_eq!(friendly(DEVPROP_TYPE_STRING, &encoded), None);
    }
    #[test]
    fn unicode_names_are_bounded_and_do_not_control_layout() {
        let encode = |s: &str| {
            s.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            friendly(
                DEVPROP_TYPE_STRING,
                &encode("  My\nЛевая\u{202e}🎧 \0unused")
            ),
            Some("MyЛевая🎧".to_owned())
        );
        assert_eq!(
            friendly(DEVPROP_TYPE_STRING, &encode(&"ю".repeat(72)))
                .unwrap()
                .chars()
                .count(),
            56
        );
        assert_eq!(friendly(DEVPROP_TYPE_UINT32, &encode("A")), None);
        assert_eq!(friendly(DEVPROP_TYPE_STRING, &[1]), None);
        assert_eq!(friendly(DEVPROP_TYPE_STRING, &[0, 0]), None);
    }
    #[test]
    #[ignore = "read the current Windows device properties once"]
    fn read_bluetooth_counts_only() {
        let start = std::time::Instant::now();
        let (data, complete) = read();
        eprintln!(
            "Windows Bluetooth devices with a reported charge = {}, completed = {complete}, took {:?}",
            data.len(),
            start.elapsed()
        );
        assert!(
            data.len() <= 8
                && data
                    .iter()
                    .all(|d| d.percent <= 100 && (1..=56).contains(&d.name.chars().count()))
        );
    }
}
