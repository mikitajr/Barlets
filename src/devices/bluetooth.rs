//! Connected Bluetooth charge levels reported by Windows. No active radio discovery.
use crate::storage::wide;
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, DeviceQuery::*, Properties::*},
        Foundation::DEVPROPKEY,
    },
    core::GUID,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accessory {
    pub name: String,
    pub percent: u8,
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
    let name: String = char::decode_utf16(units)
        .flatten()
        .filter(|&c| {
            !c.is_control() && !matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(56)
        .collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}
fn node_property<T>(
    node: u32,
    key: &DEVPROPKEY,
    decode: impl FnOnce(u32, &[u8]) -> Option<T>,
) -> Option<T> {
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
    fn finish(self, node: u32) -> Option<Accessory> {
        if !self.connected {
            return None;
        }
        let percent = self
            .charge
            .or_else(|| node_property(node, &FALLBACK, percent))?;
        let name = self
            .name
            .or_else(|| node_property(node, &DEVPKEY_Device_FriendlyName, friendly))
            .unwrap_or_else(|| "Bluetooth".into());
        Some(Accessory { name, percent })
    }
}

fn accessory(node: u32, container: windows_core::GUID) -> Option<Accessory> {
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
    details.finish(node)
}

fn nodes(bus: &str) -> Vec<u16> {
    let name = wide(bus);
    let flags = CM_GETIDLIST_FILTER_PRESENT | CM_GETIDLIST_FILTER_ENUMERATOR;
    for _ in 0..3 {
        let mut size = 0;
        // Size and fill can race a new device. Retry only on an undersized buffer.
        unsafe {
            if CM_Get_Device_ID_List_SizeW(&mut size, name.as_ptr(), flags) != CR_SUCCESS
                || !(2..=65536).contains(&size)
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
pub fn read() -> Vec<Accessory> {
    let mut seen = Vec::new();
    let mut data = Vec::new();
    for bus in ["BTHENUM", "BTHLE"] {
        let mut prefix = wide(&format!(r"{bus}\DEV_"));
        prefix.pop();
        let list = nodes(bus);
        for path in list.split_inclusive(|v| *v == 0) {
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
            let Some(value) = node_property(node, &DEVPKEY_Device_ContainerId, container) else {
                continue;
            };
            if !seen.contains(&value)
                && let Some(item) = accessory(node, value)
            {
                seen.push(value);
                data.push(item);
                if data.len() == 8 {
                    return data;
                }
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(d.finish(0).unwrap().percent, 0);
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
        let data = read();
        eprintln!(
            "Windows Bluetooth devices with a reported charge = {}, took {:?}",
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
