//! Razer 90-byte feature report protocol (118 OpenRazer PIDs + Mouse Dock Pro + controllers)
//! and Razer Barracuda X / Pro / BlackShark V2 Pro (2023) Airoha RACE headset protocol.
use super::{DriverOutcome, DriverState, razer_devices};
use crate::devices::catalog::{Channel, HidHandle, LogicalDevice};
use std::{
    sync::atomic::{AtomicU8, Ordering},
    thread,
    time::{Duration, Instant},
};

pub const RAZER: u16 = 0x1532;
const REPORT_SIZE: usize = 90;
const CLASS_MISC: u8 = 0x07;
const CMD_BATTERY: u8 = 0x80;
const CMD_CHARGING: u8 = 0x84;
const STATUS_NEW: u8 = 0x00;
const STATUS_BUSY: u8 = 0x01;
const STATUS_OK: u8 = 0x02;
const STATUS_FAILURE: u8 = 0x03;
const STATUS_TIMEOUT: u8 = 0x04;
const STATUS_NOT_SUPPORTED: u8 = 0x05;

fn pad_report_id(pid: u16) -> Option<u8> {
    match pid {
        0x0a4c | 0x1025 | 0x1027 | 0x1030 | 0x1032 => Some(4),
        0x0a57 | 0x0a59 | 0x0a74 | 0x0a78 => Some(10),
        _ => None,
    }
}

pub fn matches_razer(dev: &LogicalDevice) -> bool {
    dev.vid == RAZER && razer_devices::find(dev.pid).is_some()
}

pub fn build_request(tx_id: u8, cmd_id: u8, cmd_class: u8, data_size: u8) -> [u8; REPORT_SIZE] {
    let mut r = [0u8; REPORT_SIZE];
    r[1] = tx_id;
    r[5] = data_size;
    r[6] = cmd_class;
    r[7] = cmd_id;
    r[88] = r[2..88].iter().fold(0u8, |a, &b| a ^ b);
    r
}

pub fn parse_reply(report: &[u8], cmd_id: u8, cmd_class: u8) -> Option<&[u8]> {
    if report.len() < REPORT_SIZE
        || report[0] != STATUS_OK
        || report[6] != cmd_class
        || report[7] != cmd_id
    {
        return None;
    }
    Some(&report[8..88])
}

enum AskErr {
    Offline,
    Unsupported,
    Io,
}

fn ask_razer(
    h: &HidHandle,
    tx_id: u8,
    cmd_id: u8,
    cmd_class: u8,
    data_size: u8,
    report_id: u8,
) -> Result<[u8; 80], AskErr> {
    let mut send_buf = [0u8; REPORT_SIZE + 1];
    send_buf[0] = report_id;
    send_buf[1..].copy_from_slice(&build_request(tx_id, cmd_id, cmd_class, data_size));
    let mut timeouts = 0u8;
    for _ in 0..4 {
        if h.set_feature(&send_buf, 200).is_err() {
            return Err(AskErr::Io);
        }
        let mut fresh = 0u8;
        for _ in 0..8 {
            thread::sleep(Duration::from_millis(35));
            let Ok(raw) = h.get_feature(report_id, REPORT_SIZE + 1, 200) else {
                return Err(AskErr::Io);
            };
            if raw.len() < REPORT_SIZE + 1 {
                continue;
            }
            let report = &raw[1..];
            match report[0] {
                STATUS_BUSY => continue,
                STATUS_NEW => {
                    fresh += 1;
                    if fresh >= 3 {
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            if report[6] != cmd_class || report[7] != cmd_id {
                break;
            }
            if let Some(args) = parse_reply(report, cmd_id, cmd_class) {
                let mut out = [0u8; 80];
                out.copy_from_slice(args);
                return Ok(out);
            }
            match report[0] {
                STATUS_TIMEOUT => {
                    timeouts += 1;
                    if timeouts >= 2 {
                        return Err(AskErr::Offline);
                    }
                    break;
                }
                STATUS_FAILURE => break,
                STATUS_NOT_SUPPORTED => return Err(AskErr::Unsupported),
                _ => return Err(AskErr::Unsupported),
            }
        }
    }
    Err(AskErr::Offline)
}

fn read_docked_model(h: &HidHandle, tx_id: u8) -> Option<String> {
    let args = ask_razer(h, tx_id, 0xbf, 0x00, 0x1f, 0).ok()?;
    let pid = u16::from_be_bytes([args[2], args[3]]);
    if pid == 0 || pid == 0xffff {
        return None;
    }
    razer_devices::find(pid).map(|d| d.name.to_owned())
}

pub fn read_razer(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(entry) = razer_devices::find(dev.pid) else {
        return DriverOutcome::Unsupported;
    };
    let pad_rid = pad_report_id(dev.pid);
    let mut channels: Vec<&Channel> = dev
        .channels
        .iter()
        .filter(|c| pad_rid.is_none() || c.interface == Some(1))
        .collect();
    if let Some(working_path) = state.razer_working.get(&dev.id)
        && let Some(pos) = channels.iter().position(|c| &c.path == working_path)
    {
        let ch = channels.remove(pos);
        channels.insert(0, ch);
    } else {
        channels.sort_by_key(|c| {
            let is_mouse = c.page == 0x01 && c.usage == 0x02;
            (c.interface.unwrap_or(99), !is_mouse)
        });
    }

    let rid = pad_rid.unwrap_or(0);
    let mut saw_off = false;
    for ch in channels {
        let Ok(h) = HidHandle::open_feature(ch) else {
            continue;
        };
        match ask_razer(&h, entry.tx_id, CMD_BATTERY, CLASS_MISC, 0x02, rid) {
            Ok(lvl) => {
                let chg = ask_razer(&h, entry.tx_id, CMD_CHARGING, CLASS_MISC, 0x02, rid)
                    .map(|a| a[1] != 0)
                    .unwrap_or(false);
                if lvl[1] == 0 {
                    return if pad_rid.is_some() && chg {
                        DriverOutcome::Waiting
                    } else {
                        DriverOutcome::Offline
                    };
                }
                let pct = ((u16::from(lvl[1]) * 100 + 127) / 255).min(100) as u8;
                state.razer_working.insert(dev.id.clone(), ch.path.clone());
                let model = if dev.pid == 0x00a4 {
                    read_docked_model(&h, entry.tx_id).or_else(|| Some(entry.name.to_owned()))
                } else {
                    Some(entry.name.to_owned())
                };
                return DriverOutcome::Live {
                    percent: pct,
                    charging: chg,
                    mv: None,
                    model,
                };
            }
            Err(AskErr::Offline) => {
                saw_off = true;
                break;
            }
            Err(AskErr::Unsupported | AskErr::Io) => {}
        }
    }
    state.razer_working.remove(&dev.id);
    if saw_off {
        DriverOutcome::Offline
    } else {
        DriverOutcome::Error
    }
}

// ---- Razer Barracuda X / Pro / BlackShark V2 Pro (2023) Airoha RACE ----

const MACRONIX: u16 = 0x0552;
const YSTECH_IDS: &[u16] = &[0x0550, 0x054e];
const BLACKSHARK_IDS: &[u16] = &[0x0555, 0x0583, 0x0584, 0x0a49];
const BARRACUDA_PRO_IDS: &[u16] = &[0x053a, 0x0539, 0x053c, 0x053b];
const BARRACUDA_CURVE: [u16; 11] = [
    3300, 3680, 3750, 3790, 3830, 3870, 3910, 3960, 4020, 4080, 4150,
];

pub fn matches_barracuda_x(dev: &LogicalDevice) -> bool {
    dev.vid == RAZER
        && (dev.pid == MACRONIX
            || YSTECH_IDS.contains(&dev.pid)
            || BLACKSHARK_IDS.contains(&dev.pid)
            || BARRACUDA_PRO_IDS.contains(&dev.pid))
        && dev.channels.iter().any(|c| c.page == 0xff00)
}

pub fn crc16_xmodem(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in bytes {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn race_frame(pid: u16, race: &[u8]) -> Vec<u8> {
    if pid == MACRONIX {
        let mut out = Vec::with_capacity(3 + race.len());
        out.extend_from_slice(&[0x01, 0x80, race.len() as u8]);
        out.extend_from_slice(race);
        return out;
    }
    let mut out = vec![0u8; 64];
    if BARRACUDA_PRO_IDS.contains(&pid) {
        out[0] = 0x01;
        out[1] = 0x80;
        out[2] = race.len() as u8;
        let n = race.len().min(61);
        out[3..3 + n].copy_from_slice(&race[..n]);
        return out;
    }
    out[0] = 0x02;
    out[1] = 0x80;
    out[2] = race.len() as u8;
    let n = race.len().min(59);
    out[5..5 + n].copy_from_slice(&race[..n]);
    if !BLACKSHARK_IDS.contains(&pid) {
        let crc = crc16_xmodem(&out);
        out[3] = (crc & 0xff) as u8;
        out[4] = (crc >> 8) as u8;
    }
    out
}

fn find_race_reply(pid: u16, report: &[u8], pred: impl Fn(&[u8]) -> bool) -> Option<&[u8]> {
    let (off, len) = if pid == MACRONIX || BARRACUDA_PRO_IDS.contains(&pid) {
        if report.len() < 3 || report[0] != 0x01 || report[1] != 0x80 {
            return None;
        }
        (3usize, usize::from(report[2]))
    } else {
        if report.len() < 2 || report[0] != 0x02 {
            return None;
        }
        (2usize, usize::from(report[1]))
    };
    let end = (off + len).min(report.len());
    let mut pos = off;
    while pos + 10 <= end {
        if report[pos] != 0x50 || report[pos + 1] != 0x49 {
            return None;
        }
        let f_len = usize::from(u16::from_le_bytes([report[pos + 8], report[pos + 9]]));
        let f_end = pos + 10 + f_len;
        if f_end > end {
            return None;
        }
        let frame = &report[pos..f_end];
        if frame.len() >= 13 && pred(frame) {
            return Some(frame);
        }
        pos = f_end;
    }
    None
}

fn race_ask(
    h: &HidHandle,
    pid: u16,
    group: u8,
    body: &[u8],
    custom_cmd: Option<u8>,
) -> Option<Vec<u8>> {
    static SEQ: AtomicU8 = AtomicU8::new(0);
    let direct = BLACKSHARK_IDS.contains(&pid) || BARRACUDA_PRO_IDS.contains(&pid);
    let seq = if direct {
        if BARRACUDA_PRO_IDS.contains(&pid) {
            0x08
        } else {
            0x00
        }
    } else {
        (SEQ.fetch_add(1, Ordering::Relaxed) % 127) + 1
    };
    let mut race = Vec::with_capacity(4 + body.len());
    race.extend_from_slice(&[0x50, 0x41, group, seq]);
    race.extend_from_slice(body);
    let out = race_frame(pid, &race);
    for _ in 0..2 {
        if h.write_report(&out, 200).is_err() {
            return None;
        }
        let deadline = Instant::now() + Duration::from_millis(550);
        while Instant::now() < deadline {
            let rem = deadline
                .saturating_duration_since(Instant::now())
                .as_millis()
                .clamp(1, 100) as u32;
            if let Ok(frame) = h.read_report(rem)
                && let Some(found) = find_race_reply(pid, &frame, |f| match custom_cmd {
                    Some(cmd) => f[2] == 0x08 && f[10] == cmd && f[11] == 0x01,
                    None => f[10] == group && f[11] == (0x80 | seq),
                })
            {
                return Some(found.to_vec());
            }
        }
    }
    None
}

fn barracuda_percent(mv: u16) -> u8 {
    if mv <= BARRACUDA_CURVE[0] {
        return 0;
    }
    for i in 1..BARRACUDA_CURVE.len() {
        if mv < BARRACUDA_CURVE[i] {
            let lo = BARRACUDA_CURVE[i - 1];
            let hi = BARRACUDA_CURVE[i];
            return ((i - 1) * 10) as u8 + ((u32::from(mv - lo) * 10) / u32::from(hi - lo)) as u8;
        }
    }
    100
}

pub fn read_barracuda_x(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = dev.channels.iter().find(|c| c.page == 0xff00) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let _ = h.drain_queued();
    let pid = dev.pid;
    let direct = BLACKSHARK_IDS.contains(&pid) || BARRACUDA_PRO_IDS.contains(&pid);
    if direct {
        let seq = if BARRACUDA_PRO_IDS.contains(&pid) {
            0x08
        } else {
            0x00
        };
        let remote = race_frame(pid, &[0x50, 0x41, 0x0e, seq, 0x02, 0xe1, 0x01]);
        let local = race_frame(pid, &[0x50, 0x41, 0x0e, seq, 0x02, 0xe1, 0x00]);
        for _ in 0..2 {
            let _ = h.write_report(&remote, 200);
            thread::sleep(Duration::from_millis(35));
        }
        let pct = race_ask(&h, pid, 0x08, &[0x03, 0x21, 0, 0], Some(0x21))
            .and_then(|r| (r.len() >= 14 && r[12] >= 1).then_some(r[13]))
            .filter(|&p| p <= 100);
        let chg = race_ask(&h, pid, 0x08, &[0x03, 0x2a, 0, 0], Some(0x2a))
            .and_then(|r| (r.len() >= 14 && r[12] >= 1).then_some(r[13] == 1))
            .unwrap_or(false);
        let _ = h.write_report(&local, 150);
        return match pct {
            Some(percent) => DriverOutcome::Live {
                percent,
                charging: chg,
                mv: None,
                model: None,
            },
            None => DriverOutcome::Offline,
        };
    }

    if pid == MACRONIX {
        if h.write_report(&[0x01, 0x40], 200).is_err() {
            return DriverOutcome::Error;
        }
        let mut ok = false;
        let dl = Instant::now() + Duration::from_millis(500);
        while Instant::now() < dl {
            if let Ok(r) = h.read_report(80)
                && r.len() >= 4
                && r[0] == 0x01
                && r[1] == 0x40
            {
                ok = r[2] == 0x01 && r[3] == 0x01;
                break;
            }
        }
        if !ok {
            return DriverOutcome::Offline;
        }
    }

    let Some(remote) = race_ask(&h, pid, 0x0e, &[0x02, 0xe1, 0x01], None) else {
        let _ = race_ask(&h, pid, 0x0e, &[0x02, 0xe1, 0x00], None);
        return DriverOutcome::Offline;
    };
    if remote.get(12) != Some(&0x00) {
        let _ = race_ask(&h, pid, 0x0e, &[0x02, 0xe1, 0x00], None);
        return DriverOutcome::Offline;
    }
    let result = if let Some(percent) = race_ask(&h, pid, 0x08, &[0x03, 0x21, 0, 0], Some(0x21))
        .and_then(|r| (r.len() >= 14 && r[12] >= 1).then_some(r[13]))
        .filter(|&p| p <= 100)
    {
        let charging = race_ask(&h, pid, 0x08, &[0x03, 0x2a, 0, 0], Some(0x2a))
            .and_then(|r| (r.len() >= 14 && r[12] >= 1).then_some(r[13] == 1))
            .unwrap_or(false);
        DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        }
    } else if let Some(mv) = race_ask(&h, pid, 0x06, &[0x01, 0x00, 0x31], None).and_then(|r| {
        if r.len() >= 15 && r[12] == 0x00 {
            let v = u16::from_le_bytes([r[13], r[14]]);
            (2500..=4500).contains(&v).then_some(v)
        } else {
            None
        }
    }) {
        DriverOutcome::Live {
            percent: barracuda_percent(mv).max(1),
            charging: mv >= 4180,
            mv: Some(mv),
            model: None,
        }
    } else {
        DriverOutcome::Offline
    };
    let _ = race_ask(&h, pid, 0x0e, &[0x02, 0xe1, 0x00], None);
    result
}
