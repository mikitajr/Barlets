//! Dynamic `xinput1_4.dll` wireless Xbox / XInput controller battery polling.
//! Pure Win32 (`LoadLibraryW` + `GetProcAddress`), zero subprocesses, skips wired/disconnected pads.
use std::sync::OnceLock;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

const BATTERY_DEVTYPE_GAMEPAD: u8 = 0x00;
const BATTERY_TYPE_DISCONNECTED: u8 = 0x00;
const BATTERY_TYPE_WIRED: u8 = 0x01;
const BATTERY_LEVEL_EMPTY: u8 = 0x00;
const BATTERY_LEVEL_LOW: u8 = 0x01;
const BATTERY_LEVEL_MEDIUM: u8 = 0x02;
const BATTERY_LEVEL_FULL: u8 = 0x03;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputBatteryInformation {
    battery_type: u8,
    battery_level: u8,
}

type FnGetBattery = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInformation) -> u32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XInputController {
    pub slot: u8,
    pub percent: u8,
}

fn load_fn() -> Option<FnGetBattery> {
    static FN: OnceLock<Option<FnGetBattery>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let name: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
        let module = LoadLibraryW(name.as_ptr());
        if module.is_null() {
            return None;
        }
        let proc = GetProcAddress(module, c"XInputGetBatteryInformation".as_ptr().cast())?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            FnGetBattery,
        >(proc))
    })
}

pub fn map_level(level: u8) -> Option<u8> {
    match level {
        BATTERY_LEVEL_EMPTY => Some(5),
        BATTERY_LEVEL_LOW => Some(25),
        BATTERY_LEVEL_MEDIUM => Some(55),
        BATTERY_LEVEL_FULL => Some(100),
        _ => None,
    }
}

/// Polls XInput slots `0..4` for wireless controllers with battery telemetry.
/// Skips `BATTERY_TYPE_DISCONNECTED` and `BATTERY_TYPE_WIRED` (pure wired pads).
pub fn poll_wireless() -> Vec<XInputController> {
    let Some(get_bat) = load_fn() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for slot in 0..4u32 {
        let mut info = XInputBatteryInformation::default();
        let rc = unsafe { get_bat(slot, BATTERY_DEVTYPE_GAMEPAD, &mut info) };
        if rc != 0 {
            continue;
        }
        if matches!(
            info.battery_type,
            BATTERY_TYPE_DISCONNECTED | BATTERY_TYPE_WIRED
        ) {
            continue;
        }
        if let Some(percent) = map_level(info.battery_level) {
            out.push(XInputController {
                slot: slot as u8,
                percent,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_xinput_battery_levels() {
        assert_eq!(map_level(BATTERY_LEVEL_EMPTY), Some(5));
        assert_eq!(map_level(BATTERY_LEVEL_LOW), Some(25));
        assert_eq!(map_level(BATTERY_LEVEL_MEDIUM), Some(55));
        assert_eq!(map_level(BATTERY_LEVEL_FULL), Some(100));
        assert_eq!(map_level(99), None);
    }
}
