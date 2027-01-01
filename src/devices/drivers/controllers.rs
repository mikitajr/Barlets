//! Native Rust HID game controller battery drivers ported from Battery Hub (MIT):
//! - Sony DualSense / DualSense Edge / DualShock 4 (+ USB pairing report MAC identity)
//! - Nintendo Switch Pro / Joy-Con / licensed pads
//! - Flydigi Vader/Apex + Dock, 8BitDo (D-input / Ultimate 2 dongle / 3C+ / Retro 87),
//!   BEITONG Zeus, Lenovo Legion Go, Steam Controller (2015 / 2026 / Puck),
//!   NVIDIA SHIELD, Amazon Luna, SInput, GameSir Cyclone 2 & G7 Pro 8K.
use super::{DriverOutcome, DriverState};
use crate::devices::catalog::{Channel, HidHandle, LogicalDevice};
use std::{
    sync::atomic::{AtomicU8, Ordering},
    time::{Duration, Instant},
};

// ============================================================================
// 1. Sony PlayStation (DualSense / DualSense Edge / DualShock 4)
// ============================================================================

const SONY_VID: u16 = 0x054c;
const DUALSENSE_PIDS: &[u16] = &[0x0ce6, 0x0df2];
const DUALSHOCK4_PIDS: &[u16] = &[0x05c4, 0x09cc, 0x0ba0];

fn ps_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0x01 && c.usage == 0x05)
}

pub fn matches_playstation(dev: &LogicalDevice) -> bool {
    dev.vid == SONY_VID
        && (DUALSENSE_PIDS.contains(&dev.pid) || DUALSHOCK4_PIDS.contains(&dev.pid))
        && ps_channel(dev).is_some()
}

fn ps_level(units: u8) -> u8 {
    (units.saturating_mul(10).saturating_add(5)).min(100)
}

pub fn parse_dualsense(frame: &[u8], bt: bool) -> Option<DriverOutcome> {
    let want = if bt { 0x31 } else { 0x01 };
    let idx = if bt { 54 } else { 53 };
    if frame.len() <= idx || frame[0] != want {
        return None;
    }
    let status = frame[idx];
    let units = status & 0x0f;
    match status >> 4 {
        0x0 => Some(DriverOutcome::Live {
            percent: ps_level(units),
            charging: false,
            mv: None,
            model: None,
        }),
        0x1 => Some(DriverOutcome::Live {
            percent: ps_level(units),
            charging: true,
            mv: None,
            model: None,
        }),
        0x2 => Some(DriverOutcome::Live {
            percent: 100,
            charging: true,
            mv: None,
            model: None,
        }),
        _ => None,
    }
}

pub fn parse_dualshock4(frame: &[u8], bt: bool, adapter: bool) -> Option<DriverOutcome> {
    let want = if bt { 0x11 } else { 0x01 };
    let idx = if bt { 32 } else { 30 };
    if frame.len() <= idx || frame[0] != want {
        return None;
    }
    if adapter && !bt && frame.len() > 31 && (frame[31] & 0x04) != 0 {
        return Some(DriverOutcome::Offline);
    }
    let status = frame[idx];
    if !bt && !adapter && status == 0 {
        return Some(DriverOutcome::UsbNoBattery { model: None });
    }
    let units = status & 0x0f;
    let cable = (status & 0x10) != 0;
    if !cable {
        return Some(DriverOutcome::Live {
            percent: ps_level(units.min(10)),
            charging: false,
            mv: None,
            model: None,
        });
    }
    if units <= 10 {
        Some(DriverOutcome::Live {
            percent: ps_level(units),
            charging: true,
            mv: None,
            model: None,
        })
    } else if units == 11 {
        Some(DriverOutcome::Live {
            percent: 100,
            charging: true,
            mv: None,
            model: None,
        })
    } else {
        None
    }
}

pub fn read_playstation(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = ps_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch).or_else(|_| HidHandle::open_ro(ch)) else {
        return DriverOutcome::Error;
    };
    let _ = h.drain_queued();
    let is_ds = DUALSENSE_PIDS.contains(&dev.pid);
    let is_adapter = dev.pid == 0x0ba0;
    let bt = dev.is_bluetooth;
    let mut asked_full = false;
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        if let Ok(frame) = h.read_report(100)
            && !frame.is_empty()
        {
            let parsed = if is_ds {
                parse_dualsense(&frame, bt)
            } else {
                parse_dualshock4(&frame, bt, is_adapter)
            };
            if let Some(out) = parsed {
                return out;
            }
            if bt && frame[0] == 0x01 && !asked_full {
                asked_full = true;
                let _ = h.get_feature(0x05, 41, 200);
            }
        }
    }
    DriverOutcome::Offline
}

/// Returns hardware MAC identity `mac:<12hex>` from DualSense/DS4 pairing feature report.
pub fn identify_playstation(dev: &LogicalDevice) -> Option<String> {
    let ch = ps_channel(dev)?;
    let (id, size) = if DUALSENSE_PIDS.contains(&dev.pid) {
        (0x09u8, 20usize)
    } else {
        (0x12u8, 16usize)
    };
    let h = HidHandle::open_feature(ch).ok()?;
    let rep = h.get_feature(id, size, 200).ok()?;
    if rep.len() < 7 {
        return None;
    }
    let bytes = &rep[1..7];
    if bytes.iter().all(|&b| b == 0) || bytes.iter().all(|&b| b == 0xff) {
        return None;
    }
    Some(format!(
        "mac:{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[5], bytes[4], bytes[3], bytes[2], bytes[1], bytes[0]
    ))
}

// ============================================================================
// 2. Nintendo Switch Pro / Joy-Con / Licensed Pads
// ============================================================================

const NINTENDO_IDS: &[(u16, u16)] = &[
    (0x057e, 0x2009),
    (0x057e, 0x2006),
    (0x057e, 0x2007),
    (0x057e, 0x2017),
    (0x057e, 0x2019),
    (0x057e, 0x201e),
    (0x0e6f, 0x018c),
    (0x0e6f, 0x0186),
    (0x0f0d, 0x00f6),
];

fn nintendo_ch(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0x01 && matches!(c.usage, 0x05 | 0x04))
}

pub fn matches_nintendo(dev: &LogicalDevice) -> bool {
    NINTENDO_IDS.contains(&(dev.vid, dev.pid)) && nintendo_ch(dev).is_some()
}

pub fn read_nintendo(dev: &LogicalDevice) -> DriverOutcome {
    const LEVELS: [u8; 5] = [10, 25, 50, 75, 100];
    let Some(ch) = nintendo_ch(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    static CNT: AtomicU8 = AtomicU8::new(0);
    let cnt = CNT.fetch_add(1, Ordering::Relaxed) & 0x0f;
    let req = [
        0x01, cnt, 0x00, 0x01, 0x40, 0x40, 0x00, 0x01, 0x40, 0x40, 0x02,
    ];
    match h.exchange(&req, 1500, None, |f| {
        if f.len() < 3 || (f[0] != 0x21 && f[0] != 0x30) {
            return None;
        }
        let lvl = usize::from(f[2] >> 5);
        (lvl <= 4).then_some((LEVELS[lvl], (f[2] & 0x10) != 0))
    }) {
        Ok((percent, charging)) => DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        },
        Err(_) => DriverOutcome::Offline,
    }
}

// ============================================================================
// 3. Multi-Vendor HID Controllers (Flydigi, 8BitDo, BEITONG, Legion Go,
//    Steam, SHIELD, Luna, SInput, GameSir Cyclone 2 / G7 Pro 8K)
// ============================================================================

const FLYDIGI_VID: u16 = 0x37d7;
const FLYDIGI_PIDS: &[u16] = &[0x2401, 0x2501, 0x2502, 0x2414, 0x2601];
const EIGHTBITDO_VID: u16 = 0x2dc8;
const EIGHTBITDO_PIDS: &[u16] = &[0x6012, 0x6011, 0x202f, 0x2067, 0x6009, 0x202e];
const BEITONG_ZEUS: &[u16] = &[
    0x5073, 0x5074, 0x5076, 0x5077, 0x500b, 0x502c, 0x502f, 0x5104, 0x5105, 0x5106, 0x5107,
];
const SINPUT_IDS: &[(u16, u16)] = &[
    (0x2e8a, 0x10c6),
    (0x2e8a, 0x10df),
    (0x2e8a, 0x10dd),
    (0x2e8a, 0x10e0),
    (0x2e8a, 0x10e5),
    (0x38d2, 0x1014),
];
const GAMESIR_VID: u16 = 0x3537;
const GAMESIR_C2: &[u16] = &[0x0575, 0x101d, 0x102a, 0x1053, 0x100b];
const GAMESIR_G7: &[u16] = &[
    0x10b7, 0x10b9, 0x10cd, 0x10ce, 0x10c5, 0x10c6, 0x10fd, 0x10fe, 0x10c7, 0x10c8, 0x10c9, 0x10ca,
    0x10cb, 0x10cc, 0x1032, 0x1033, 0x1034, 0x1035, 0x1036, 0x1037, 0x0913, 0x0914, 0x0929, 0x092a,
    0x0927, 0x0928, 0x10fb, 0x10fc, 0x10b8, 0x6701, 0x108e, 0x109f,
];

fn pad_ch(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0x01 && matches!(c.usage, 0x05 | 0x04))
}

fn is_cyclone2(dev: &LogicalDevice) -> bool {
    GAMESIR_C2.contains(&dev.pid)
        && (dev.pid != 0x0575
            || dev
                .display_product()
                .to_ascii_lowercase()
                .contains("cyclone"))
}

pub fn is_retro87_keyboard(dev: &LogicalDevice) -> bool {
    dev.vid == EIGHTBITDO_VID
        && pad_ch(dev).is_none()
        && matches!(dev.pid, 0x202e | 0x2028)
        && dev.has_collection(0xffa0, 0x01)
}

pub fn matches_controllers(dev: &LogicalDevice) -> bool {
    let pad = pad_ch(dev).is_some();
    if dev.vid == FLYDIGI_VID && (FLYDIGI_PIDS.contains(&dev.pid) || dev.pid == 0x6001) {
        return dev.has_collection(0xffa0, 0x01);
    }
    if dev.vid == EIGHTBITDO_VID {
        if dev.pid == 0x2069 || (!pad && matches!(dev.pid, 0x202e | 0x2028)) {
            return dev.has_collection(0xffa0, 0x01);
        }
        if (EIGHTBITDO_PIDS.contains(&dev.pid) && pad)
            || (dev.pid == 0x310b && dev.has_collection(0xff7a, 0x01))
        {
            return true;
        }
    }
    if dev.vid == 0x20bc && BEITONG_ZEUS.contains(&dev.pid) {
        return dev.has_collection(0xff00, 0x02);
    }
    if dev.vid == 0x17ef && (0x61eb..=0x61ee).contains(&dev.pid) {
        return dev.has_collection(0xffa0, 0x03);
    }
    if dev.vid == 0x28de {
        if dev.pid == 0x1142 {
            return dev.channels.iter().any(|c| c.page == 0xff00);
        }
        if (0x1302..=0x1305).contains(&dev.pid) {
            return dev.channels.iter().any(|c| c.page >= 0xff00) || pad;
        }
    }
    if dev.vid == 0x0955 && matches!(dev.pid, 0x7210 | 0x7214) {
        return pad || !dev.channels.is_empty();
    }
    if dev.vid == 0x0171 && dev.pid == 0x0419 {
        return pad;
    }
    if dev.vid == GAMESIR_VID && (is_cyclone2(dev) || GAMESIR_G7.contains(&dev.pid)) {
        return dev.channels.iter().any(|c| c.page == 0xfff0);
    }
    if SINPUT_IDS.contains(&(dev.vid, dev.pid)) {
        return pad;
    }
    false
}

fn ctrl_listen<T>(
    ch: &Channel,
    state: &mut DriverState,
    ms: u64,
    requests: &[&[u8]],
    repoke_ms: u64,
    mut parse: impl FnMut(&[u8]) -> Option<T>,
) -> Option<T> {
    let h = state.listeners.acquire_rw_or_ro(ch).ok()?;
    let queued = h.drain_queued();
    if requests.is_empty() {
        let mut last = None;
        for f in &queued {
            if let Some(v) = parse(f) {
                last = Some(v);
            }
        }
        if last.is_some() {
            return last;
        }
    }
    let dl = Instant::now() + Duration::from_millis(ms);
    let mut next = Instant::now();
    let mut turn = 0usize;
    while Instant::now() < dl {
        if !requests.is_empty() && Instant::now() >= next {
            let r = requests[turn % requests.len()];
            turn += 1;
            let _ = h.write_report(r, 150);
            next = Instant::now() + Duration::from_millis(repoke_ms);
        }
        if let Ok(f) = h.read_report(80)
            && !f.is_empty()
            && let Some(v) = parse(&f)
        {
            return Some(v);
        }
    }
    None
}

pub fn read_controllers(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    // Flydigi pads
    if dev.vid == FLYDIGI_VID && FLYDIGI_PIDS.contains(&dev.pid) {
        let Some(ch) = dev
            .channels
            .iter()
            .find(|c| c.page == 0xffa0 && c.usage == 0x01)
        else {
            return DriverOutcome::Unsupported;
        };
        let id = if dev.pid == 0x2501 { 0x03 } else { 0x00 };
        let r1 = [id, 0x5a, 0xa5, 0x01, 0x02, 0x03];
        let r2 = [id, 0x5a, 0xa5, 0x01, 0x02, 0x00];
        let pid = dev.pid;
        return ctrl_listen(ch, state, 1200, &[&r1, &r2], 450, |f| {
            let r = if f.len() >= 3 && f[1] == 0x5a && f[2] == 0xa5 {
                &f[1..]
            } else {
                f
            };
            if r.len() < 12 || r[0] != 0x5a || r[1] != 0xa5 || r[2] != 0x01 {
                return None;
            }
            let st = r[11] >> 4;
            if st > 2 {
                return None;
            }
            if st == 2 {
                return Some(DriverOutcome::Live {
                    percent: 100,
                    charging: false,
                    mv: None,
                    model: None,
                });
            }
            let level = (r[11] & 0x0f).saturating_mul(if pid == 0x2502 { 10 } else { 20 });
            (1..=100).contains(&level).then_some(DriverOutcome::Live {
                percent: level,
                charging: st == 1,
                mv: None,
                model: None,
            })
        })
        .unwrap_or(DriverOutcome::Offline);
    }

    // Flydigi Dock
    if dev.vid == FLYDIGI_VID && dev.pid == 0x6001 {
        let Some(ch) = dev
            .channels
            .iter()
            .find(|c| c.page == 0xffa0 && c.usage == 0x01)
        else {
            return DriverOutcome::Unsupported;
        };
        let got = ctrl_listen(ch, state, 1200, &[], 0, |f| {
            let r = if f.len() >= 2 && f[0] != 0x5a && f[1] == 0x5a {
                &f[1..]
            } else {
                f
            };
            if r.len() < 9 || r[0] != 0x5a || r[1] != 0xa5 || r[2] != 0xef {
                return None;
            }
            if r[7] != 1 {
                return Some(Err(()));
            }
            if (1..=5).contains(&r[8]) {
                return Some(Ok(Some(r[8] * 20)));
            }
            (r[8] == 6).then_some(Ok(None))
        });
        return match got {
            Some(Err(())) => DriverOutcome::Offline,
            Some(Ok(Some(percent))) => {
                state.dock_levels.insert(dev.id.clone(), percent);
                DriverOutcome::Live {
                    percent,
                    charging: false,
                    mv: None,
                    model: None,
                }
            }
            Some(Ok(None)) => match state.dock_levels.get(&dev.id).copied() {
                Some(percent) => DriverOutcome::Live {
                    percent,
                    charging: true,
                    mv: None,
                    model: None,
                },
                None => DriverOutcome::Waiting,
            },
            None => DriverOutcome::Waiting,
        };
    }

    // 8BitDo Ultimate 3C+ / Retro 87
    if dev.vid == EIGHTBITDO_VID
        && (dev.pid == 0x2069 || (pad_ch(dev).is_none() && matches!(dev.pid, 0x202e | 0x2028)))
    {
        let Some(ch) = dev
            .channels
            .iter()
            .find(|c| c.page == 0xffa0 && c.usage == 0x01)
        else {
            return DriverOutcome::Unsupported;
        };
        if dev.pid == 0x2069 {
            return ctrl_listen(ch, state, 1200, &[&[0x81, 0x85, 0xc0]], 450, |f| {
                (f.len() >= 22
                    && f[0] == 0x02
                    && matches!(f[1], 0x04 | 0x05)
                    && f[4] == 0xc0
                    && (1..=100).contains(&f[21]))
                .then_some(DriverOutcome::Live {
                    percent: f[21],
                    charging: false,
                    mv: None,
                    model: None,
                })
            })
            .unwrap_or(DriverOutcome::Offline);
        }
        return ctrl_listen(ch, state, 1200, &[&[0x81, 0x04, 0x0a]], 450, |f| {
            if f.len() < 3 || f[0] != 0x02 || f[1] != 0x04 {
                return None;
            }
            if f[2] == 0xc0 {
                return Some(DriverOutcome::Offline);
            }
            (f.len() >= 11 && f[3] == 0x0a && (1..=100).contains(&f[10])).then_some(
                DriverOutcome::Live {
                    percent: f[10],
                    charging: false,
                    mv: None,
                    model: None,
                },
            )
        })
        .unwrap_or(DriverOutcome::Offline);
    }

    // 8BitDo D-input + 310b Ultimate 2 dongle
    if dev.vid == EIGHTBITDO_VID {
        if EIGHTBITDO_PIDS.contains(&dev.pid)
            && let Some(ch) = pad_ch(dev)
            && let Some(out) = ctrl_listen(ch, state, 1000, &[], 0, |f| {
                if f.len() < 15 || !matches!(f[0], 0x01 | 0x03 | 0x04) {
                    return None;
                }
                let lvl = f[14] & 0x7f;
                (1..=100).contains(&lvl).then_some(DriverOutcome::Live {
                    percent: lvl,
                    charging: lvl < 100 && (f[14] & 0x80) != 0,
                    mv: None,
                    model: None,
                })
            })
        {
            return out;
        }
        if dev.pid == 0x310b
            && let Some(ch) = dev
                .channels
                .iter()
                .find(|c| c.page == 0xff7a && c.usage == 0x01)
        {
            let kind = ctrl_listen(ch, state, 1000, &[&[0x81, 0x04, 0x00, 0x01]], 400, |f| {
                (f.len() >= 24 && f[0] == 0x02 && f[1] == 0x04 && f[4] != 0x21 && f[5] == 0x01)
                    .then(|| u16::from_le_bytes([f[22], f[23]]))
            });
            if kind == Some(0x6013) {
                return ctrl_listen(
                    ch,
                    state,
                    1000,
                    &[&[0x81, 0x04, 0x21, 0x01, 0x00, 0x00, 0x06]],
                    400,
                    |f| {
                        if f.len() < 19
                            || f[0] != 0x02
                            || f[1] != 0x04
                            || f[4] != 0x21
                            || f[5] != 0x01
                        {
                            return None;
                        }
                        let lvl = f[18] & 0x7f;
                        (1..=100).contains(&lvl).then_some(DriverOutcome::Live {
                            percent: lvl,
                            charging: lvl < 100 && (f[18] & 0x80) != 0,
                            mv: None,
                            model: None,
                        })
                    },
                )
                .unwrap_or(DriverOutcome::Offline);
            }
        }
        return DriverOutcome::Offline;
    }

    // BEITONG Zeus
    if dev.vid == 0x20bc && BEITONG_ZEUS.contains(&dev.pid) {
        let Some(ch) = dev
            .channels
            .iter()
            .find(|c| c.page == 0xff00 && c.usage == 0x02)
        else {
            return DriverOutcome::Unsupported;
        };
        const LVLS: [u8; 5] = [0, 50, 80, 100, 100];
        return ctrl_listen(ch, state, 1200, &[], 0, |f| {
            if f.len() < 24 || f[0] != 0x04 {
                return None;
            }
            if f[23] == 0x50 || (f[1] == 0 && f[23] == 0x10) {
                return Some(DriverOutcome::Offline);
            }
            let lvl = LVLS.get(usize::from(f[1] & 0x07)).copied().unwrap_or(0);
            (lvl > 0).then_some(DriverOutcome::Live {
                percent: lvl,
                charging: false,
                mv: None,
                model: None,
            })
        })
        .unwrap_or(DriverOutcome::Waiting);
    }

    // Lenovo Legion Go
    if dev.vid == 0x17ef && (0x61eb..=0x61ee).contains(&dev.pid) {
        let Some(ch) = dev
            .channels
            .iter()
            .find(|c| c.page == 0xffa0 && c.usage == 0x03)
        else {
            return DriverOutcome::Unsupported;
        };
        return ctrl_listen(ch, state, 1200, &[], 0, |f| {
            if f.len() < 9 || f[0] != 0x04 || f[2] != 0x74 {
                return None;
            }
            let sides: Vec<(u8, u8)> = [(f[5], f[6]), (f[7], f[8])]
                .into_iter()
                .filter(|&(l, s)| (1..=100).contains(&l) && matches!(s, 1 | 3 | 4))
                .collect();
            let &(percent, st) = sides.iter().min_by_key(|x| x.0)?;
            Some(DriverOutcome::Live {
                percent,
                charging: st != 1,
                mv: None,
                model: None,
            })
        })
        .unwrap_or(DriverOutcome::Waiting);
    }

    // Steam Controllers
    if dev.vid == 0x28de {
        if dev.pid == 0x1142 {
            let Some(ch) = dev.channels.iter().find(|c| c.page == 0xff00) else {
                return DriverOutcome::Unsupported;
            };
            return ctrl_listen(ch, state, 1200, &[], 0, |f| {
                if f.len() < 15 || f[0] != 0x01 || f[1] != 0x00 {
                    return None;
                }
                if f[2] == 0x03 && f[4] == 0x01 {
                    return Some(DriverOutcome::Offline);
                }
                (f[2] == 0x04 && (1..=100).contains(&f[14])).then_some(DriverOutcome::Live {
                    percent: f[14],
                    charging: false,
                    mv: None,
                    model: None,
                })
            })
            .unwrap_or(DriverOutcome::Waiting);
        }
        let parse_2026 = |f: &[u8]| {
            (f.len() >= 3 && f[0] == 0x43 && (1..=100).contains(&f[2]) && matches!(f[1], 1 | 2 | 4))
                .then_some(DriverOutcome::Live {
                    percent: f[2],
                    charging: f[1] == 2,
                    mv: None,
                    model: None,
                })
        };
        if matches!(dev.pid, 0x1304 | 0x1305) {
            let mut slots: Vec<&Channel> = dev
                .channels
                .iter()
                .filter(|c| c.page == 0xff00 && c.usage == 0x01)
                .collect();
            slots.sort_by_key(|c| c.interface.unwrap_or(99));
            for ch in slots {
                if let Some(out) = ctrl_listen(ch, state, 500, &[], 0, parse_2026) {
                    return out;
                }
            }
            return DriverOutcome::Waiting;
        }
        let ch = dev
            .channels
            .iter()
            .find(|c| c.page >= 0xff00)
            .or_else(|| pad_ch(dev));
        return ch
            .and_then(|c| ctrl_listen(c, state, 1200, &[], 0, parse_2026))
            .unwrap_or(DriverOutcome::Waiting);
    }

    // NVIDIA SHIELD
    if dev.vid == 0x0955 && matches!(dev.pid, 0x7210 | 0x7214) {
        let Some(ch) = pad_ch(dev).or_else(|| dev.channels.first()) else {
            return DriverOutcome::Unsupported;
        };
        static SEQ: AtomicU8 = AtomicU8::new(0);
        let r1 = [0x04, 0x07, SEQ.fetch_add(1, Ordering::Relaxed)];
        let pid = dev.pid;
        let Some(percent) = ctrl_listen(ch, state, 1100, &[&r1], 450, |f| {
            if f.len() < 6 || f[0] != 0x03 || f[1] != 0x07 {
                return None;
            }
            if pid == 0x7214 && f.len() > 14 && (1..=100).contains(&f[14]) {
                return Some(f[14]);
            }
            (f[5] <= 5).then_some(f[5] * 20)
        }) else {
            return DriverOutcome::Offline;
        };
        let r2 = [0x04, 0x3a, SEQ.fetch_add(1, Ordering::Relaxed)];
        let charging = ctrl_listen(ch, state, 600, &[&r2], 450, |f| {
            (f.len() >= 6 && f[0] == 0x03 && f[1] == 0x3a).then_some(f[3] != 0)
        })
        .unwrap_or(false);
        return DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        };
    }

    // Amazon Luna
    if dev.vid == 0x0171 && dev.pid == 0x0419 {
        let Some(ch) = pad_ch(dev) else {
            return DriverOutcome::Unsupported;
        };
        return ctrl_listen(ch, state, 1100, &[], 0, |f| {
            (f.len() >= 2 && f[0] == 0x04 && f[1] > 0).then(|| DriverOutcome::Live {
                percent: ((f32::from(f[1]) / 255.0) * 100.0).round() as u8,
                charging: false,
                mv: None,
                model: None,
            })
        })
        .unwrap_or(DriverOutcome::Waiting);
    }

    // GameSir Cyclone 2 / G7 Pro 8K
    if dev.vid == GAMESIR_VID && (is_cyclone2(dev) || GAMESIR_G7.contains(&dev.pid)) {
        let is_g7 = GAMESIR_G7.contains(&dev.pid);
        let mut chs: Vec<&Channel> = dev.channels.iter().filter(|c| c.page == 0xfff0).collect();
        chs.sort_by_key(|c| u8::from(c.usage != 0x40));
        let hbs: &[&[u8]] = if dev.pid == 0x6701 {
            &[&[0x0f, 0x0b, 0x00], &[0x0f, 0xf2, 0x00]]
        } else {
            &[&[0x0f, 0xf2, 0x00]]
        };
        let mut empty = false;
        for ch in chs {
            for hb in hbs {
                if let Some(out) = ctrl_listen(ch, state, 1000, &[hb], 450, |f| {
                    if f.len() >= 37
                        && f[0] == 0x12
                        && f[1] == 0
                        && f[2] == 0
                        && f[3] == 0
                        && f[4] == 0
                        && f[36] == 0
                    {
                        empty = true;
                        return None;
                    }
                    if f.len() < 37 || f[0] != 0x12 || !(1..=100).contains(&f[36]) {
                        return None;
                    }
                    let chg = if is_g7 { (f[35] & 1) == 1 } else { f[35] == 1 };
                    Some(DriverOutcome::Live {
                        percent: f[36],
                        charging: chg,
                        mv: None,
                        model: None,
                    })
                }) {
                    return out;
                }
            }
        }
        let _ = empty;
        return DriverOutcome::Offline;
    }

    // SInput
    if SINPUT_IDS.contains(&(dev.vid, dev.pid)) {
        let Some(ch) = pad_ch(dev) else {
            return DriverOutcome::Unsupported;
        };
        return ctrl_listen(ch, state, 1000, &[], 0, |f| {
            if f.len() < 3 || f[0] != 0x01 || !matches!(f[1], 2..=4) {
                return None;
            }
            if f[1] == 3 {
                return Some(DriverOutcome::Live {
                    percent: 100,
                    charging: false,
                    mv: None,
                    model: None,
                });
            }
            (1..=100).contains(&f[2]).then_some(DriverOutcome::Live {
                percent: f[2],
                charging: f[1] == 2,
                mv: None,
                model: None,
            })
        })
        .unwrap_or(DriverOutcome::Waiting);
    }

    DriverOutcome::Unsupported
}
