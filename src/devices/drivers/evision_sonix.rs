//! EVision / Sonix / Telink keyboards & mice:
//! - WOBKEY Rainy 75 (`320F:5055` wired sequenced 0x1A + `320F:5088` fixed radio, preserving Barlets' strict echo checks)
//! - CHERRY UWB (`046A:0142` / `0144`)
//! - Akko / Telink (`0xFF1C:0x0092`)
//! - BY Tech 8K keyboard receivers (`372E:106C`, `373B:1242`/`1244`/`1255`)
use super::DriverOutcome;
use crate::devices::{
    DeviceKind,
    catalog::{Channel, HidError, HidHandle, LogicalDevice},
    peripherals::parse_keyboard,
};
use std::{
    sync::atomic::{AtomicU8, AtomicU16, Ordering},
    time::{Duration, Instant},
};

pub const RAINY_VID: u16 = 0x320f;
pub const RAINY_WIRE: u16 = 0x5055;
pub const RAINY_RADIO: u16 = 0x5088;

const CHERRY_VID: u16 = 0x046a;
const CHERRY_PIDS: &[u16] = &[0x0142, 0x0144];
const ATK_8K_PIDS: &[u16] = &[0x1242, 0x1244, 0x1255];

fn ff1c_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff1c && c.usage == 0x92)
}

pub fn matches_rainy75(dev: &LogicalDevice) -> bool {
    if dev.vid != RAINY_VID || ff1c_channel(dev).is_none() {
        return false;
    }
    let name = dev.display_product();
    (dev.pid == RAINY_WIRE && name == "Rainy 75")
        || (dev.pid == RAINY_RADIO && matches!(name, "Wireless Gaming Keyboard" | "Rainy 75"))
}

pub fn read_rainy75(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = ff1c_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let model = if dev.display_product() == "Rainy 75" {
        Some("WOBKEY Rainy 75".to_owned())
    } else {
        None
    };
    if dev.pid == RAINY_WIRE {
        if !(ch.out_len == 64 && matches!(ch.in_len, 32 | 64)) {
            return DriverOutcome::UsbNoBattery { model };
        }
        let Ok(h) = HidHandle::open_rw(ch) else {
            return DriverOutcome::UsbNoBattery { model };
        };
        static SEQ: AtomicU16 = AtomicU16::new(1);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed).max(1);
        let mut q = [0u8; 64];
        q[0] = 4;
        q[1..3].copy_from_slice(&seq.to_le_bytes());
        q[3] = 0x1a;
        if h.write_report(&q, 200).is_err() {
            return DriverOutcome::UsbNoBattery { model };
        }
        let start = Instant::now();
        for _ in 0..5 {
            let rem = 450u32.saturating_sub(start.elapsed().as_millis() as u32);
            if rem == 0 {
                break;
            }
            match h.read_report(rem) {
                Ok(reply) => {
                    if let Some(b) = parse_keyboard(&reply, seq) {
                        return DriverOutcome::Live {
                            percent: b.percent,
                            charging: b.charging,
                            mv: None,
                            model,
                        };
                    }
                    if reply.len() >= 3
                        && reply[1..3] == seq.to_le_bytes()
                        && (reply.len() == 8 || reply == q)
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        return DriverOutcome::UsbNoBattery { model };
    }

    // Rainy75 320F:5088 radio receiver
    if (ch.in_len, ch.out_len) != (64, 64) {
        return DriverOutcome::Error;
    }
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let mut q = [0u8; 64];
    q[..5].copy_from_slice(&[4, 0, 0, 0x1a, 6]);
    if h.write_report(&q, 160).is_err() {
        return DriverOutcome::Error;
    }
    let start = Instant::now();
    for _ in 0..4 {
        let rem = 210u32.saturating_sub(start.elapsed().as_millis() as u32);
        if rem == 0 {
            break;
        }
        match h.read_report(rem) {
            Ok(reply) => {
                if let Some(b) = parse_keyboard(&reply, 0) {
                    return DriverOutcome::Live {
                        percent: b.percent,
                        charging: b.charging,
                        mv: None,
                        model,
                    };
                }
            }
            Err(HidError::Timeout) => break,
            Err(_) => return DriverOutcome::Error,
        }
    }
    DriverOutcome::Offline
}

// ---- CHERRY UWB (046A:0142 / 0144) ----

pub fn matches_cherry(dev: &LogicalDevice) -> bool {
    dev.vid == CHERRY_VID && CHERRY_PIDS.contains(&dev.pid) && ff1c_channel(dev).is_some()
}

pub fn read_cherry(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = ff1c_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    if dev.pid != 0x0142 {
        let mut req = [0u8; 64];
        req[..4].copy_from_slice(&[0x04, 0xaa, 0x00, 0xaa]);
        if let Ok(Some(false)) = h.exchange(&req, 900, None, |f| {
            if f.len() < 9 || f[0] != 0x04 || f[3] != 0xaa {
                return None;
            }
            if f[7] == 0xff || f[7] == 0xfe {
                return Some(None);
            }
            Some(Some(f[7] == 0x00 && f[8] == 0xff))
        }) {
            return DriverOutcome::Offline;
        }
    }
    for (cmd, sum) in [(0x9au8, 0xa0u8), (0x1au8, 0x20u8)] {
        let mut req = [0u8; 64];
        req[..5].copy_from_slice(&[0x04, sum, 0x00, cmd, 0x06]);
        match h.exchange(&req, 1000, None, |f| {
            if f.len() < 10 || f[0] != 0x04 || f[3] != cmd {
                return None;
            }
            if f[7] == 0xff || f[7] == 0xfe {
                return Some(Err(true)); // unsupported
            }
            if f[7] != 0x00 || f[8] == 0 || f[8] > 100 {
                return Some(Err(false)); // offline
            }
            Some(Ok((f[8], f[9] == 1)))
        }) {
            Ok(Ok((percent, charging))) => {
                return DriverOutcome::Live {
                    percent,
                    charging,
                    mv: None,
                    model: None,
                };
            }
            Ok(Err(true)) => continue,
            Ok(Err(false)) => return DriverOutcome::Offline,
            Err(_) => return DriverOutcome::Offline,
        }
    }
    DriverOutcome::Offline
}

// ---- Akko / Telink (0xFF1C:0x0092) ----

pub fn matches_akko(dev: &LogicalDevice) -> bool {
    !matches!(dev.vid, 0x24ae | 0x388d) && ff1c_channel(dev).is_some()
}

pub fn akko_kind(dev: &LogicalDevice) -> DeviceKind {
    let low = dev.display_product().to_ascii_lowercase();
    if low.contains("keyboard") || low.contains(" kbd ") {
        DeviceKind::Keyboard
    } else {
        DeviceKind::Mouse
    }
}

fn parse_akko_reply(f: &[u8]) -> Option<Result<(u8, bool), bool>> {
    // Ok((cap, chg)), Err(true) = refused, Err(false) = offline
    if f.len() < 10 || f[0] != 0x04 || f[3] != 0x1a {
        return None;
    }
    if f[7] == 0xff || f[7] == 0xfe {
        return Some(Err(true));
    }
    if f[8] > 100 {
        return None;
    }
    if f[8] == 0 {
        return Some(Err(false));
    }
    Some(Ok((f[8], f[9] == 1)))
}

pub fn read_akko(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = ff1c_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let req_plain = [0x04, 0x00, 0x00, 0x1a, 0x06, 0, 0, 0];
    let req_sum = [0x04, 0x20, 0x00, 0x1a, 0x06, 0, 0, 0];
    let req_short = [0x04, 0x1c, 0x00, 0x1a, 0x02, 0, 0, 0];
    let req_cherry = [0x04, 0x72, 0x00, 0x1a, 0x03, 0, 0, 0x55];

    if akko_kind(dev) == DeviceKind::Keyboard {
        let req = if dev.vid == CHERRY_VID {
            &req_cherry
        } else {
            &req_plain
        };
        for _ in 0..8 {
            match h.exchange(req, 160, None, parse_akko_reply) {
                Ok(Ok((percent, charging))) => {
                    return DriverOutcome::Live {
                        percent,
                        charging,
                        mv: None,
                        model: None,
                    };
                }
                Ok(Err(false)) => return DriverOutcome::Offline,
                _ => {}
            }
        }
        return DriverOutcome::Offline;
    }

    if dev.vid == RAINY_VID && matches!(dev.pid, 0x2261 | 0x222e) {
        let mut havit = [0u8; 64];
        havit[..5].copy_from_slice(&[0x04, 0x20, 0x00, 0x1a, 0x06]);
        havit[32] = 0x02;
        if let Ok(Ok((percent, charging))) = h.exchange(&havit, 900, None, |f| {
            if f.len() >= 10
                && f[0] == 0x04
                && (matches!(f[3], 0xfe | 0xff) || matches!(f[7], 0xfe | 0xff))
            {
                return Some(Err(false));
            }
            parse_akko_reply(f)
        }) {
            return DriverOutcome::Live {
                percent,
                charging,
                mv: None,
                model: None,
            };
        }
    }

    let forms: Vec<&[u8]> = if dev.vid == CHERRY_VID {
        vec![&req_cherry, &req_sum]
    } else if dev.vid == 0x17ef && matches!(dev.pid, 0x6198 | 0x6197) {
        vec![
            &[0x04, 0x32, 0x00, 0x1a, 0x18, 0, 0, 0],
            &[0x04, 0x52, 0x00, 0x1a, 0x38, 0, 0, 0],
        ]
    } else if dev.vid == RAINY_VID {
        vec![&req_plain, &req_sum, &req_short]
    } else {
        vec![&req_plain, &req_sum]
    };

    let mut saw_off = false;
    for req in forms {
        match h.exchange(req, 700, None, parse_akko_reply) {
            Ok(Ok((percent, charging))) => {
                return DriverOutcome::Live {
                    percent,
                    charging,
                    mv: None,
                    model: None,
                };
            }
            Ok(Err(false)) => {
                saw_off = true;
                if dev.vid != RAINY_VID {
                    break;
                }
            }
            _ => {}
        }
    }
    let _ = saw_off;
    DriverOutcome::Offline
}

// ---- BY Tech 8K keyboard receivers (`372E:106C`, `373B:1242`/`1244`/`1255`) ----

fn bytech8k_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff60 && c.usage == 0x61)
}

pub fn matches_bytech8k(dev: &LogicalDevice) -> bool {
    ((dev.vid == 0x372e && dev.pid == 0x106c)
        || (dev.vid == 0x373b && ATK_8K_PIDS.contains(&dev.pid)))
        && bytech8k_channel(dev).is_some()
}

fn low_sum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

fn b8k_valid(f: &[u8]) -> bool {
    if f.len() < 6 || f[0] != 0x09 || f[1] != 0x66 {
        return false;
    }
    let len = usize::from(f[4] & 0x7f);
    len <= 14 && f.len() > 5 + len && f[5 + len] == low_sum(&f[1..5 + len])
}

fn b8k_ack(f: &[u8]) -> [u8; 20] {
    let mut out = [0u8; 20];
    let b4 = f[4] & 0x80;
    out[0] = 0x09;
    out[1] = f[1];
    out[2] = f[2];
    out[3] = f[3];
    out[4] = b4;
    out[5] = f[1].wrapping_add(f[2]).wrapping_add(f[3]).wrapping_add(b4);
    out
}

fn b8k_parse(f: &[u8]) -> Option<(u8, bool)> {
    let len = usize::from(f[4] & 0x7f);
    if !b8k_valid(f) || len < 4 || (f[3] & 0x7f) != 1 {
        return None;
    }
    let decode = |val: u8, flags: u8| {
        if !(1..=100).contains(&val) {
            return None;
        }
        if (flags & 0x0f) != 0 {
            Some((100, false))
        } else {
            Some((val, (flags & 0xf0) != 0))
        }
    };
    if f[5] == 0xfe && f[6] == 0x05 {
        return decode(f[7], f[8]);
    }
    let p = if f[5] == 0x09 && f[6] == 0x87 { 6 } else { 5 };
    if f.len() < p + 8 || f[p] != 0x87 || f[p + 1] != 0x00 || len < p + 3 {
        return None;
    }
    decode(f[p + 6], f[p + 7])
}

pub fn read_bytech8k(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = bytech8k_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let mut reading = None;
    let handle_frame = |f: &[u8], reading: &mut Option<(u8, bool)>| -> bool {
        if !b8k_valid(f) {
            return false;
        }
        let plen = f[4] & 0x7f;
        if plen > 0 {
            let _ = h.write_report(&b8k_ack(f), 100);
        }
        if let Some(r) = b8k_parse(f) {
            *reading = Some(r);
        }
        plen == 0
    };
    for f in h.drain_queued() {
        handle_frame(&f, &mut reading);
    }
    if let Some((percent, charging)) = reading {
        return DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        };
    }

    static SYNC: AtomicU8 = AtomicU8::new(1);
    let mut cmd = [0u8; 64];
    cmd[0] = 0x09;
    cmd[1] = 0x87;
    cmd[4] = 0x01;
    cmd[63] = 0xffu8.wrapping_sub(low_sum(&cmd[..63]));
    let base_sync = SYNC.fetch_add(5, Ordering::Relaxed);
    for i in 0..5usize {
        let s = base_sync.wrapping_add(i as u8) & 7;
        let payload = &cmd[i * 14..(i * 14 + 14).min(64)];
        let mut pkt = [0u8; 20];
        pkt[0] = 0x09;
        pkt[1] = 0x66;
        pkt[2] = 5 | ((s & 4) << 5);
        pkt[3] = (i as u8 + 1) | ((s & 2) << 6);
        pkt[4] = (payload.len() as u8) | ((s & 1) << 7);
        pkt[5..5 + payload.len()].copy_from_slice(payload);
        pkt[5 + payload.len()] = low_sum(&pkt[1..5 + payload.len()]);
        for _ in 0..2 {
            if h.write_report(&pkt, 150).is_err() {
                break;
            }
            let ack_end = Instant::now() + Duration::from_millis(120);
            let mut acked = false;
            while !acked && Instant::now() < ack_end {
                if let Ok(f) = h.read_report(40)
                    && !f.is_empty()
                {
                    acked = handle_frame(&f, &mut reading);
                }
            }
            if acked {
                break;
            }
        }
    }
    let reply_end = Instant::now() + Duration::from_millis(900);
    while reading.is_none() && Instant::now() < reply_end {
        if let Ok(f) = h.read_report(80)
            && !f.is_empty()
        {
            handle_frame(&f, &mut reading);
        }
    }
    match reading {
        Some((percent, charging)) => DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        },
        None => DriverOutcome::Offline,
    }
}
