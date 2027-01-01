//! Logitech HID++ 2.0 / 1.0 battery & Lightspeed/Bolt multi-slot 0xB5 receiver expansion.
//! Derived from Battery Hub `hidpp.js` & `lightspeed.js` (MIT) and Linux `hid-logitech-hidpp.c`.
use super::{DriverOutcome, DriverState};
use crate::devices::{
    DeviceKind,
    catalog::{Channel, HidError, HidHandle, LogicalDevice, ReceiverSlot, from_voltage},
};
use std::time::{Duration, Instant};

pub const LOGITECH: u16 = 0x046d;
const LONG: u8 = 0x11;
const LONG_LEN: usize = 20;
const SHORT: u8 = 0x10;
const SW_ID: u8 = 0x0b;
const IDENTIFY_SW: u8 = 0x0c;
const ROOT_IDX: u8 = 0x00;
const ERR_IDX: u8 = 0xff;
const OLD_ERR_IDX: u8 = 0x8f;
const DIRECT: u8 = 0xff;
const REPLY_MS: u32 = 350;

const FEAT_DEVICE_INFO: u16 = 0x0003;
const FEAT_UNIFIED_BATTERY: u16 = 0x1004;
const FEAT_BATTERY_STATUS: u16 = 0x1000;
const FEAT_BATTERY_VOLTAGE: u16 = 0x1001;

const BOLT: u16 = 0xc548;
const MULTI_RECEIVERS: &[u16] = &[0xc547, 0xc54d, 0xc545, BOLT];
const SINGLE_RECEIVERS: &[u16] = &[0xc539, 0xc53f, 0xc543, 0xc541, 0xc53d];

const CELL_CURVE: &[(u16, u8)] = &[
    (4190, 100),
    (4060, 90),
    (3980, 80),
    (3920, 70),
    (3870, 60),
    (3830, 50),
    (3790, 40),
    (3760, 30),
    (3730, 20),
    (3690, 10),
    (3500, 0),
];

fn long_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff00 && c.usage == 0x02)
        .or_else(|| {
            dev.channels
                .iter()
                .find(|c| c.page == 0xff43 && c.usage == 0x0202)
        })
        .or_else(|| {
            dev.channels
                .iter()
                .find(|c| c.page == 0xff43 && c.usage == 0x0302)
        })
}

fn short_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff00 && c.usage == 0x01)
}

pub fn matches(dev: &LogicalDevice) -> bool {
    dev.vid == LOGITECH && long_channel(dev).is_some()
}

pub fn is_single_receiver(dev: &LogicalDevice) -> bool {
    dev.vid == LOGITECH && SINGLE_RECEIVERS.contains(&dev.pid)
}

pub fn kind_of(dev: &LogicalDevice) -> DeviceKind {
    if let Some(slot) = dev.receiver_slot {
        return match slot.kind_code {
            1 => DeviceKind::Keyboard,
            _ => DeviceKind::Mouse,
        };
    }
    let low = dev.display_product().to_ascii_lowercase();
    if low.contains("keyboard")
        || low.contains("keys")
        || low.contains("g915")
        || low.contains("g515")
        || low.contains("g715")
        || low.contains("g613")
    {
        DeviceKind::Keyboard
    } else if low.contains("headset") || low.contains("pro x") && !low.contains("superlight") {
        DeviceKind::Headset
    } else {
        DeviceKind::Mouse
    }
}

fn is_multi_receiver(dev: &LogicalDevice) -> bool {
    dev.vid == LOGITECH
        && MULTI_RECEIVERS.contains(&dev.pid)
        && short_channel(dev).is_some()
        && long_channel(dev).is_some()
}

/// Expand multi-device Logitech Lightspeed & Bolt receivers via HID++ 1.0 register 0xB5.
pub fn expand_receivers(devices: Vec<LogicalDevice>) -> Vec<LogicalDevice> {
    let mut out = Vec::with_capacity(devices.len());
    for dev in devices {
        if !is_multi_receiver(&dev) {
            out.push(dev);
            continue;
        }
        let children = scan_receiver_children(&dev);
        if children.is_empty() {
            out.push(dev);
        } else {
            out.extend(children);
        }
    }
    out
}

fn scan_receiver_children(parent: &LogicalDevice) -> Vec<LogicalDevice> {
    let (Some(short), Some(long)) = (short_channel(parent), long_channel(parent)) else {
        return Vec::new();
    };
    let (Ok(hs), Ok(hl)) = (HidHandle::open_rw(short), HidHandle::open_rw(long)) else {
        return Vec::new();
    };
    let bolt = parent.pid == BOLT;
    let ask_b5 = |sub: u8, p1: u8| -> Option<Vec<u8>> {
        let _ = hs.drain_queued();
        let _ = hl.drain_queued();
        let req = [SHORT, 0xff, 0x83, 0xb5, sub, p1, 0x00];
        hs.write_report(&req, 200).ok()?;
        let deadline = Instant::now() + Duration::from_millis(280);
        while Instant::now() < deadline {
            if let Ok(f) = hl.read_report(40)
                && f.len() >= 6
                && f[0] == LONG
                && f[1] == 0xff
                && f[2] == 0x83
                && f[3] == 0xb5
                && f[4] == sub
            {
                return Some(f[4..].to_vec());
            }
            if let Ok(f) = hs.read_report(20)
                && f.len() >= 6
                && f[0] == SHORT
                && f[1] == 0xff
                && f[2] == OLD_ERR_IDX
                && f[3] == 0x83
                && f[4] == 0xb5
            {
                return None;
            }
        }
        None
    };

    let mut children = Vec::new();
    for slot in 1u8..=6 {
        let pairing = if bolt {
            ask_b5(0x50 + slot, 0x00).and_then(|p| {
                if p.len() < 4 {
                    return None;
                }
                let wpid = u16::from_le_bytes([p[2], p[3]]);
                (wpid != 0).then_some((wpid, p[1] & 0x0f))
            })
        } else {
            ask_b5(0x20 + slot - 1, 0x00).and_then(|p| {
                if p.len() < 8 {
                    return None;
                }
                let wpid = u16::from_be_bytes([p[3], p[4]]);
                (wpid != 0).then_some((wpid, p[7]))
            })
        };
        let Some((wpid, kind_code)) = pairing else {
            continue;
        };
        let name = if bolt {
            ask_b5(0x60 + slot, 0x01).and_then(|p| {
                let len = usize::from(*p.get(2)?).min(14);
                let s = String::from_utf8_lossy(p.get(3..3 + len)?);
                let t = s.trim_end_matches('\0').trim();
                (!t.is_empty()).then(|| t.to_owned())
            })
        } else {
            ask_b5(0x40 + slot - 1, 0x00).and_then(|p| {
                let len = usize::from(*p.get(1)?);
                let s = String::from_utf8_lossy(p.get(2..2 + len)?);
                let t = s.trim_end_matches('\0').trim();
                (!t.is_empty()).then(|| t.to_owned())
            })
        };
        let mut child = parent.clone();
        child.id = format!("{}:{:04x}", parent.id, wpid);
        child.product = name.unwrap_or_else(|| match kind_code {
            1 => "Logitech keyboard".into(),
            2 => "Logitech mouse".into(),
            _ => "Logitech device".into(),
        });
        child.receiver_slot = Some(ReceiverSlot {
            slot,
            wpid,
            kind_code,
        });
        if !children.iter().any(|c: &LogicalDevice| c.id == child.id) {
            children.push(child);
        }
    }
    children
}

fn build_long(dev_idx: u8, feat_idx: u8, func: u8, params: &[u8], sw: u8) -> [u8; LONG_LEN] {
    let mut r = [0u8; LONG_LEN];
    r[0] = LONG;
    r[1] = dev_idx;
    r[2] = feat_idx;
    r[3] = (func << 4) | (sw & 0x0f);
    let n = params.len().min(LONG_LEN - 4);
    r[4..4 + n].copy_from_slice(&params[..n]);
    r
}

enum CallErr {
    Off,
    Refused,
    Timeout,
    Io,
}

fn call_long(
    h: &HidHandle,
    dev_idx: u8,
    feat_idx: u8,
    func: u8,
    params: &[u8],
    sw: u8,
) -> Result<Vec<u8>, CallErr> {
    let req = build_long(dev_idx, feat_idx, func, params, sw);
    let fnsw = (func << 4) | (sw & 0x0f);
    match h.exchange(&req, REPLY_MS, None, |f| {
        if f.len() < 6 || f[1] != dev_idx {
            return None;
        }
        if f[2] == ERR_IDX || f[2] == OLD_ERR_IDX {
            if f[3] != feat_idx || f[4] != fnsw {
                return None;
            }
            if f[2] == OLD_ERR_IDX && matches!(f[5], 0x04 | 0x08 | 0x09) {
                return Some(Err(CallErr::Off));
            }
            return Some(Err(CallErr::Refused));
        }
        if f[2] == feat_idx && f[3] == fnsw {
            return Some(Ok(f[4..].to_vec()));
        }
        None
    }) {
        Ok(res) => res,
        Err(HidError::Timeout) => Err(CallErr::Timeout),
        Err(_) => Err(CallErr::Io),
    }
}

pub fn parse_unified(p: &[u8]) -> Option<(u8, bool)> {
    if p.len() < 3 {
        return None;
    }
    let mut cap = p[0];
    if cap == 0 {
        cap = if p[1] & 8 != 0 {
            100
        } else if p[1] & 4 != 0 {
            50
        } else if p[1] & 2 != 0 {
            20
        } else if p[1] & 1 != 0 {
            5
        } else {
            0
        };
    }
    let full = p[2] == 3;
    Some((if full { 100 } else { cap.min(100) }, matches!(p[2], 1..=3)))
}

pub fn parse_status(p: &[u8]) -> Option<(u8, bool)> {
    if p.len() < 3 {
        return None;
    }
    let full = p[2] == 3;
    Some((
        if full { 100 } else { p[0].min(100) },
        matches!(p[2], 1..=4),
    ))
}

pub fn parse_voltage(p: &[u8]) -> Option<(u8, bool, u16)> {
    if p.len() < 3 {
        return None;
    }
    let mv = u16::from_be_bytes([p[0], p[1]]);
    let charging = (p[2] & 0x80) != 0 && (p[2] & 0x07) < 2;
    let cap = if charging && (p[2] & 0x07) == 1 {
        100
    } else {
        from_voltage(mv, CELL_CURVE)
    };
    Some((cap, charging, mv))
}

fn read_hidpp10(short_ch: &Channel, slots: &[u8]) -> Option<DriverOutcome> {
    let h = HidHandle::open_rw(short_ch).ok()?;
    for &dev_idx in slots {
        for reg in [0x0du8, 0x07u8] {
            let req = [SHORT, dev_idx, 0x81, reg, 0, 0, 0];
            let ans = h.exchange(&req, REPLY_MS, None, |f| {
                if f.len() < 7 || f[0] != SHORT || f[1] != dev_idx {
                    return None;
                }
                if f[2] == OLD_ERR_IDX && f[3] == 0x81 && f[4] == reg {
                    return Some(Err(f[5]));
                }
                if f[2] == 0x81 && f[3] == reg {
                    return Some(Ok([f[4], f[5], f[6]]));
                }
                None
            });
            match ans {
                Ok(Ok(p)) => {
                    let (cap, chg) = if reg == 0x0d {
                        let st = p[2] & 0xf0;
                        let full = st == 0x90;
                        (if full { 100 } else { p[0].min(100) }, st == 0x50 || full)
                    } else {
                        let full = matches!(p[1], 0x22 | 0x26);
                        let lvl = match p[0] {
                            7 => 90,
                            5 | 6 => 50,
                            3 | 4 => 20,
                            1 | 2 => 5,
                            _ => 0,
                        };
                        (
                            if full { 100 } else { lvl },
                            matches!(p[1], 0x21 | 0x24 | 0x25) || full,
                        )
                    };
                    if cap > 0 {
                        return Some(DriverOutcome::Live {
                            percent: cap,
                            charging: chg,
                            mv: None,
                            model: None,
                        });
                    }
                }
                Ok(Err(0x04 | 0x08 | 0x09)) => return Some(DriverOutcome::Offline),
                Ok(Err(0x02)) => continue,
                _ => break,
            }
        }
    }
    None
}

pub fn identity_from_info(p: &[u8]) -> Option<String> {
    if p.len() < 13 {
        return None;
    }
    let unit = &p[1..5];
    if unit.iter().all(|&b| b == 0) || unit.iter().all(|&b| b == 0xff) {
        return None;
    }
    let mut models = String::with_capacity(12);
    for &b in &p[7..13] {
        models.push_str(&format!("{b:02x}"));
    }
    let mut u = String::with_capacity(8);
    for &b in unit {
        u.push_str(&format!("{b:02x}"));
    }
    Some(format!("logi:{models}:{u}"))
}

pub fn identify(dev: &LogicalDevice) -> Option<String> {
    let ch = long_channel(dev)?;
    let slots: Vec<u8> = if let Some(slot) = dev.receiver_slot {
        vec![slot.slot]
    } else if !dev
        .display_product()
        .to_ascii_lowercase()
        .contains("receiver")
    {
        vec![DIRECT]
    } else if is_single_receiver(dev) {
        vec![1, 2, 3, 4, 5, 6]
    } else {
        return None;
    };
    let h = HidHandle::open_rw(ch).ok()?;
    for dev_idx in slots {
        let Ok(p) = call_long(
            &h,
            dev_idx,
            ROOT_IDX,
            0,
            &[(FEAT_DEVICE_INFO >> 8) as u8, FEAT_DEVICE_INFO as u8],
            IDENTIFY_SW,
        ) else {
            continue;
        };
        let idx = *p.first()?;
        if idx == 0 {
            return None;
        }
        let info = call_long(&h, dev_idx, idx, 0, &[], IDENTIFY_SW).ok()?;
        return identity_from_info(&info);
    }
    None
}

pub fn read(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(ch) = long_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let slots: Vec<u8> = if let Some(slot) = dev.receiver_slot {
        vec![slot.slot]
    } else if dev
        .display_product()
        .to_ascii_lowercase()
        .contains("receiver")
    {
        vec![1, 2, 3, 4, 5, 6]
    } else {
        vec![DIRECT, 1, 2, 3, 4, 5, 6]
    };

    let mut saw_off = false;
    let mut saw_direct_reply = false;
    let mut silent_slots = Vec::new();
    for dev_idx in slots {
        for (feat, func) in [
            (FEAT_UNIFIED_BATTERY, 1u8),
            (FEAT_BATTERY_STATUS, 0u8),
            (FEAT_BATTERY_VOLTAGE, 0u8),
        ] {
            match call_long(
                &h,
                dev_idx,
                ROOT_IDX,
                0,
                &[(feat >> 8) as u8, feat as u8],
                SW_ID,
            ) {
                Ok(p) if !p.is_empty() && p[0] != 0 => {
                    let fidx = p[0];
                    if let Ok(bp) = call_long(&h, dev_idx, fidx, func, &[], SW_ID) {
                        let parsed = match feat {
                            FEAT_UNIFIED_BATTERY => parse_unified(&bp).map(|(c, ch)| (c, ch, None)),
                            FEAT_BATTERY_STATUS => parse_status(&bp).map(|(c, ch)| (c, ch, None)),
                            _ => parse_voltage(&bp).map(|(c, ch, mv)| (c, ch, Some(mv))),
                        };
                        if let Some((cap, charging, mv)) = parsed {
                            let route_key = dev.id.clone();
                            if cap > 0 {
                                state.hidpp_last_level.insert(route_key, cap);
                                return DriverOutcome::Live {
                                    percent: cap,
                                    charging,
                                    mv,
                                    model: None,
                                };
                            }
                            if charging && let Some(&last) = state.hidpp_last_level.get(&route_key)
                            {
                                return DriverOutcome::Live {
                                    percent: last,
                                    charging: true,
                                    mv,
                                    model: None,
                                };
                            }
                            return DriverOutcome::Waiting;
                        }
                    }
                }
                Ok(_) => {
                    if dev_idx == DIRECT {
                        saw_direct_reply = true;
                    }
                    continue;
                }
                Err(CallErr::Off) => {
                    saw_off = true;
                    break;
                }
                Err(CallErr::Timeout) => {
                    if dev_idx != DIRECT {
                        silent_slots.push(dev_idx);
                    }
                    break;
                }
                Err(CallErr::Refused) => break,
                Err(CallErr::Io) => return DriverOutcome::Error,
            }
        }
    }
    if !silent_slots.is_empty()
        && let Some(short) = short_channel(dev)
        && let Some(out) = read_hidpp10(short, &silent_slots)
    {
        return out;
    }
    if saw_off || !silent_slots.is_empty() {
        DriverOutcome::Offline
    } else if saw_direct_reply {
        DriverOutcome::Unsupported
    } else {
        DriverOutcome::Error
    }
}
