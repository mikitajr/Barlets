//! Native Rust mouse (and shared receiver) battery drivers ported from Battery Hub (MIT):
//! `sinowealth`, `beken`, `mchose-mouse`, `rawm`, `rapoo`, `yjx`, `bitmouse`, `atk-holtek`,
//! `gearhub`, `bytech`, `bloody`, `darmoshark`, `cosmic-byte`, `zowie`, `msi-gm41`,
//! `glorious-v2`, `hs6209`, and `elecom`. Zero subprocesses — pure Win32 HID I/O.
use super::{DriverOutcome, DriverState};
use crate::devices::catalog::{Channel, HidError, HidHandle, LogicalDevice};
use std::{
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

// ============================================================================
// 1. SinoWealth (Glorious Model O/D/PRO, LAMZU, WLmouse, MCHOSE A5, Attack Shark R5/R6/R8/M5)
// ============================================================================

pub const GLORIOUS: u16 = 0x258a;
pub const GLORIOUS_MODELS: &[(u16, u16)] = &[
    (0x2011, 0x2022),
    (0x2013, 0x2024),
    (0x2012, 0x2023),
    (0x2014, 0x2025),
    (0x201b, 0x2035),
    (0x201c, 0x2036),
    (0x2019, 0x2033),
    (0x201a, 0x2034),
    (0x201d, 0x2039),
    (0x2018, 0x2031),
    (0x2015, 0x2027),
    (0x2017, 0x2029),
];
const SW_LAYOUT_VENDORS: &[u16] = &[0x373e, 0x37b0, 0x2023];
const SW_WLMOUSE: u16 = 0x36a7;
const SW_MCHOSE: u16 = 0x2023;
const SW_FFFF_PRODUCTS: &[(u16, u16)] = &[
    (0x373e, 0x0047),
    (0x373e, 0x0046),
    (0x373e, 0x0022),
    (0x373e, 0x0021),
    (0x373e, 0x003b),
    (0x373e, 0x003a),
    (0x373e, 0x0050),
    (0x373e, 0x0051),
];

fn is_glorious_wired(dev: &LogicalDevice) -> bool {
    dev.vid == GLORIOUS && GLORIOUS_MODELS.iter().any(|&(w, _)| w == dev.pid)
}

fn is_glorious(dev: &LogicalDevice) -> bool {
    dev.vid == GLORIOUS
        && GLORIOUS_MODELS
            .iter()
            .any(|&(w, r)| w == dev.pid || r == dev.pid)
}

fn sinowealth_channels(dev: &LogicalDevice) -> Vec<&Channel> {
    let gl = is_glorious(dev);
    let mut main: Vec<&Channel> = dev
        .channels
        .iter()
        .filter(|c| c.page == 0xffff || (gl && c.interface == Some(2)))
        .collect();
    main.sort_by_key(|c| u8::from(c.interface != Some(2)));
    if SW_FFFF_PRODUCTS.contains(&(dev.vid, dev.pid)) {
        let mut others: Vec<&Channel> = dev
            .channels
            .iter()
            .filter(|c| c.page >= 0xff00 && !main.iter().any(|m| m.path == c.path))
            .collect();
        others.sort_by_key(|c| u8::from(c.usage != 1));
        main.extend(others);
    }
    main
}

pub fn matches_sinowealth(dev: &LogicalDevice) -> bool {
    if is_glorious(dev) {
        return !sinowealth_channels(dev).is_empty();
    }
    if dev.vid == SW_WLMOUSE || SW_FFFF_PRODUCTS.contains(&(dev.vid, dev.pid)) {
        return dev.channels.iter().any(|c| c.page == 0xffff);
    }
    SW_LAYOUT_VENDORS.contains(&dev.vid)
        && dev.channels.iter().any(|c| c.page == 0xffa0)
        && dev.channels.iter().any(|c| c.page == 0xffff)
}

pub fn parse_sinowealth_reply(raw: &[u8], wired: bool, vid: u16) -> Option<DriverOutcome> {
    if raw.len() < 9 || raw[6] != 0x83 {
        return None;
    }
    if raw[1] == 0xa4 {
        return Some(DriverOutcome::Offline);
    }
    let mchose = vid == SW_MCHOSE && (1..=100).contains(&raw[8]);
    if raw[1] != 0xa1 && !(raw[1] == 0xa2 && vid == SW_WLMOUSE) && !mchose {
        return None;
    }
    if raw[8] > 100 {
        return None;
    }
    if raw[8] == 0 && !wired && vid != 0 && vid != GLORIOUS {
        return Some(DriverOutcome::Offline);
    }
    Some(DriverOutcome::Live {
        percent: raw[8].max(1),
        charging: raw[7] == 1 || (wired && raw[8] < 100),
        mv: None,
        model: None,
    })
}

pub fn read_sinowealth(dev: &LogicalDevice) -> DriverOutcome {
    let mut req = [0u8; 65];
    req[3] = 0x02;
    req[4] = 0x02;
    req[6] = 0x83;
    let wired = is_glorious_wired(dev);
    let mut last = DriverOutcome::Error;
    for ch in sinowealth_channels(dev) {
        let Ok(h) = HidHandle::open_feature(ch) else {
            continue;
        };
        if h.set_feature(&req, 250).is_err() {
            continue;
        }
        for _ in 0..6 {
            thread::sleep(Duration::from_millis(50));
            if let Ok(raw) = h.get_feature(0x00, 65, 250)
                && let Some(out) = parse_sinowealth_reply(&raw, wired, dev.vid)
            {
                if matches!(out, DriverOutcome::Offline) {
                    return DriverOutcome::Offline;
                }
                return out;
            }
        }
        last = DriverOutcome::Offline;
    }
    last
}

// ============================================================================
// 2. Beken / Xenta 2.4G & cables (`1D57` — Attack Shark, Delux, Inphic, IO)
// ============================================================================

pub const BEKEN_VID: u16 = 0x1d57;
const BEKEN_RX: u16 = 0xfa60;
const BEKEN_RX_R1: u16 = 0xfa61;
const BEKEN_RX_8K: u16 = 0xfa65;
pub const BEKEN_CABLES: &[u16] = &[
    0x2126, 0x2125, 0x22d7, 0x2158, 0x2414, 0x2120, 0x22d9, 0x2124, 0x22d6, 0x2111, 0x201c, 0x2155,
    0x2298, 0x2224, 0x22d8, 0x22da, 0x2416, 0x22dd, 0x22a9, 0x22a6, 0x211d, 0x211f, 0x2121, 0x215a,
    0x2299, 0x2297, 0x2122, 0x22db, 0x222c, 0x2412, 0x2055, 0x201b,
];
const BEKEN_TENS_MODELS: &[u8] = &[0x10, 0x4d, 0x85];
const BEKEN_FURY_TIERS: &[u8] = &[0x13, 0x33, 0x73, 0xf3, 0x17, 0x37, 0x77, 0xf7];

fn is_beken_vendor_ch(c: &Channel) -> bool {
    c.page != 0x01 && c.page != 0x0c
}

pub fn matches_beken(dev: &LogicalDevice) -> bool {
    if dev.vid != BEKEN_VID {
        return false;
    }
    let known = matches!(
        dev.pid,
        BEKEN_RX | BEKEN_RX_R1 | 0xfa55 | BEKEN_RX_8K | 0x2015 | 0x212c
    ) || BEKEN_CABLES.contains(&dev.pid);
    known && dev.channels.iter().any(is_beken_vendor_ch)
}

pub fn parse_beken_frame(f: &[u8], pid: u16) -> Option<(u8, bool, bool)> {
    if f.len() < 5 || f[0] != 0x03 {
        return None;
    }
    let g3_pro = f[1] == 0x0e;
    if f[1] == 0x00 && f[2] == 0x40 && BEKEN_FURY_TIERS.contains(&f[3]) {
        let cap = match f[3] >> 4 {
            0x1 => 25,
            0x3 => 50,
            0x7 => 75,
            _ => 100,
        };
        return Some((cap, false, false));
    }
    if (f[2] != 0x40 && f[2] != 0x41) || f[4] > 100 {
        return None;
    }
    let mut level = f[4];
    if matches!(pid, BEKEN_RX | BEKEN_RX_R1 | 0x2055 | 0x201b)
        && BEKEN_TENS_MODELS.contains(&f[1])
        && level <= 10
    {
        level = level.saturating_mul(10);
    }
    if pid == BEKEN_RX_8K && f[3] == 0x02 {
        return Some((100, false, g3_pro));
    }
    if level < 1 {
        return None;
    }
    let charging = f[3] == 0x03 || (f[1] == 0x4e && f[3] == 0x02);
    Some((level, charging, g3_pro))
}

fn pick_beken(frames: &[(u8, bool, bool)]) -> Option<(u8, bool)> {
    for pair in frames.windows(2) {
        if pair[0].0 == pair[1].0 && pair[0].1 == pair[1].1 {
            return Some((pair[1].0, pair[1].1));
        }
    }
    let last = *frames.last()?;
    let allow_lone_full = frames.iter().any(|x| x.2);
    if !allow_lone_full && frames.len() == 1 && last.0 == 100 && !last.1 {
        return None;
    }
    Some((last.0, last.1))
}

pub fn read_beken(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let status_chs: Vec<&Channel> = dev.channels.iter().filter(|c| c.page == 0x0a).collect();
    let channels: Vec<&Channel> = if status_chs.is_empty() {
        dev.channels
            .iter()
            .filter(|c| is_beken_vendor_ch(c))
            .collect()
    } else {
        status_chs
    };
    for ch in channels {
        let Ok(h) = state.listeners.acquire_rw_or_ro(ch) else {
            continue;
        };
        let queued: Vec<_> = h
            .drain_queued()
            .into_iter()
            .filter_map(|f| parse_beken_frame(&f, dev.pid))
            .collect();
        let stale = state
            .beken_last_read
            .get(&ch.path)
            .is_some_and(|t| t.elapsed() > Duration::from_secs(120));
        state
            .beken_last_read
            .insert(ch.path.clone(), Instant::now());
        if !queued.is_empty() && !stale {
            let last = *queued.last().unwrap();
            return DriverOutcome::Live {
                percent: last.0,
                charging: last.1,
                mv: None,
                model: None,
            };
        }
        let mut frames = Vec::new();
        let deadline = Instant::now() + Duration::from_millis(2400);
        let mut io_broken = false;
        while Instant::now() < deadline {
            match h.read_report(100) {
                Ok(raw) => {
                    if let Some(r) = parse_beken_frame(&raw, dev.pid) {
                        if r.2 {
                            return DriverOutcome::Live {
                                percent: r.0,
                                charging: r.1,
                                mv: None,
                                model: None,
                            };
                        }
                        frames.push(r);
                        if frames.len() > 1
                            && let Some((p, c)) = pick_beken(&frames)
                        {
                            return DriverOutcome::Live {
                                percent: p,
                                charging: c,
                                mv: None,
                                model: None,
                            };
                        }
                    }
                }
                Err(HidError::Timeout) => continue,
                Err(_) => {
                    io_broken = true;
                    break;
                }
            }
        }
        if io_broken {
            state.listeners.drop_path(&ch.path);
            continue;
        }
        if let Some((p, c)) = pick_beken(&frames) {
            return DriverOutcome::Live {
                percent: p,
                charging: c,
                mv: None,
                model: None,
            };
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 3. MCHOSE Realtek mice (`3837` / `5253` / `41E4:1101,1102` / `0BDA:4762`)
// ============================================================================

const MCHOSE_RT_PIDS: &[u16] = &[
    0x1001, 0x4150, 0x4022, 0x100a, 0x100b, 0x100c, 0x1009, 0x4010, 0x4011, 0x4015, 0x4016, 0x4018,
    0x4019, 0x4021, 0x4023, 0x4110, 0x401b,
];
const MCHOSE_RT_OTHER: &[(u16, u16)] = &[(0x41e4, 0x1101), (0x41e4, 0x1102), (0x0bda, 0x4762)];

fn mchose_rt_channels(dev: &LogicalDevice) -> Vec<&Channel> {
    dev.channels
        .iter()
        .filter(|c| matches!(c.page, 0xff01 | 0xff0b))
        .collect()
}

pub fn matches_mchose_mouse(dev: &LogicalDevice) -> bool {
    let known = (dev.vid == 0x3837 && MCHOSE_RT_PIDS.contains(&dev.pid))
        || dev.vid == 0x5253
        || MCHOSE_RT_OTHER.contains(&(dev.vid, dev.pid));
    known && !mchose_rt_channels(dev).is_empty()
}

pub fn parse_mchose_mouse_reply(raw: &[u8]) -> Option<DriverOutcome> {
    if raw.len() < 13 || raw[0] != 0x11 || (raw[1] ^ 0xff) != 0x06 {
        return None;
    }
    let level = raw[11] ^ 0xff;
    let charge = raw[12] ^ 0xff;
    if level == 0 {
        return Some(DriverOutcome::Offline);
    }
    if level > 100 {
        return None;
    }
    Some(DriverOutcome::Live {
        percent: level,
        charging: charge == 1,
        mv: None,
        model: None,
    })
}

pub fn read_mchose_mouse(dev: &LogicalDevice) -> DriverOutcome {
    let mut req = [0xffu8; 21];
    req[0] = 0x11;
    req[1] = 0x06 ^ 0xff;
    let mut last = DriverOutcome::Error;
    for ch in mchose_rt_channels(dev) {
        let Ok(h) = HidHandle::open_feature(ch) else {
            continue;
        };
        if h.set_feature(&req, 250).is_err() {
            continue;
        }
        for _ in 0..6 {
            thread::sleep(Duration::from_millis(30));
            if let Ok(raw) = h.get_feature(0x11, 21, 250)
                && let Some(out) = parse_mchose_mouse_reply(&raw)
            {
                return out;
            }
        }
        last = DriverOutcome::Offline;
    }
    last
}

// ============================================================================
// 4. RAWM Nordic mice (`1915:232a..`)
// ============================================================================

pub const RAWM_VID: u16 = 0x1915;
const RAWM_RX: &[u16] = &[0x232a, 0x232b, 0x2335, 0x2346, 0x234b];
pub const RAWM_CABLES: &[u16] = &[
    0x2328, 0x2329, 0x232c, 0x232d, 0x232e, 0x232f, 0x2330, 0x2331, 0x2332, 0x2334, 0x2336, 0x2337,
    0x2338, 0x2339, 0x234a,
];

fn rawm_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff00 && c.usage == 0x01)
}

pub fn matches_rawm(dev: &LogicalDevice) -> bool {
    dev.vid == RAWM_VID
        && (RAWM_RX.contains(&dev.pid) || RAWM_CABLES.contains(&dev.pid))
        && rawm_channel(dev).is_some()
}

fn rawm_packet(channel: u8, frame: &[u8]) -> [u8; 65] {
    let mut out = [0u8; 65];
    let mut pos = 1;
    if channel != 0xff {
        out[pos] = 0xc0 | channel;
        pos += 1;
    }
    out[pos] = 0x80 | (frame.len() as u8);
    pos += 1;
    let n = frame.len().min(65 - pos);
    out[pos..pos + n].copy_from_slice(&frame[..n]);
    out
}

fn rawm_query_frame(secs: u64) -> [u8; 13] {
    let mut f = [0u8; 13];
    f[0] = 0x01 | (((f.len() >> 4) & 0xf0) as u8);
    f[1] = (f.len() & 0xff) as u8;
    f[2] = 0x03;
    f[5..13].copy_from_slice(&secs.to_le_bytes());
    f
}

struct RawmFrame {
    channel: u8,
    cmd: u8,
    payload: Vec<u8>,
}

struct RawmReader {
    streams: std::collections::HashMap<u8, Vec<u8>>,
}

impl RawmReader {
    fn new() -> Self {
        Self {
            streams: std::collections::HashMap::new(),
        }
    }

    fn feed(&mut self, report: &[u8]) -> Vec<RawmFrame> {
        if report.is_empty() {
            return Vec::new();
        }
        let mut b = report;
        let mut channel = 0xffu8;
        if (b[0] & 0xc0) == 0xc0 {
            channel = b[0] & 0x3f;
            b = &b[1..];
        }
        if b.is_empty() || (b[0] & 0xc0) == 0x40 {
            return Vec::new();
        }
        let n = usize::from(b[0] & 0x3f).min(b.len().saturating_sub(1));
        let entry = self.streams.entry(channel).or_default();
        entry.extend_from_slice(&b[1..1 + n]);
        let mut frames = Vec::new();
        loop {
            let Some(at) = entry.windows(4).position(|w| w == [0xff, 0xff, 0xff, 0xff]) else {
                if entry.len() > 3 {
                    let drop = entry.len() - 3;
                    entry.drain(..drop);
                }
                break;
            };
            let start = at + 4;
            if entry.len() < start + 2 {
                entry.drain(..at);
                break;
            }
            let length = (usize::from(entry[start] & 0xf0) << 4) | usize::from(entry[start + 1]);
            if length < 2 {
                entry.drain(..start);
                continue;
            }
            if entry.len() < start + length {
                entry.drain(..at);
                break;
            }
            frames.push(RawmFrame {
                channel,
                cmd: entry[start] & 0x0f,
                payload: entry[start + 2..start + length].to_vec(),
            });
            entry.drain(..start + length);
        }
        frames
    }
}

fn rawm_extract_num(text: &str, key: &str) -> Option<u32> {
    let idx = text.find(key)?;
    let rest = text[idx + key.len()..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

fn parse_rawm_frame(frame: &RawmFrame) -> Option<(u8, bool)> {
    if frame.cmd == 0x0b && frame.payload.len() >= 3 && frame.payload[0] == 0x17 {
        let level = frame.payload[1];
        return (1..=100)
            .contains(&level)
            .then_some((level, frame.payload[2] == 1));
    }
    if frame.cmd != 0x02 {
        return None;
    }
    let end = frame
        .payload
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(frame.payload.len());
    let text = String::from_utf8_lossy(&frame.payload[..end]);
    let bat = rawm_extract_num(&text, "\"battery\"")?;
    if !(1..=100).contains(&bat) {
        return None;
    }
    let chr = rawm_extract_num(&text, "\"chr\"").unwrap_or(0) == 1;
    Some((bat as u8, chr))
}

pub fn read_rawm(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = rawm_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let mut reader = RawmReader::new();
    let mut pushed = None;
    for r in h.drain_queued() {
        for f in reader.feed(&r) {
            if f.channel == 0
                && let Some(v) = parse_rawm_frame(&f)
            {
                pushed = Some(v);
            }
        }
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ping = [0x0e, 0x04, 0x00, 0x00];
    let q = rawm_query_frame(now);
    let mut wait_for = |channel: u8, ms: u64, mut pick: Box<dyn FnMut(&RawmFrame) -> bool>| {
        let deadline = Instant::now() + Duration::from_millis(ms);
        let mut next_ping = Instant::now() + Duration::from_millis(80);
        while Instant::now() < deadline {
            if Instant::now() >= next_ping {
                let _ = h.write_report(&rawm_packet(channel, &ping), 120);
                next_ping = Instant::now() + Duration::from_millis(80);
            }
            if let Ok(raw) = h.read_report(80) {
                for f in reader.feed(&raw) {
                    if pick(&f) {
                        return true;
                    }
                }
            }
        }
        false
    };
    if h.write_report(&rawm_packet(0xff, &q), 200).is_err() {
        return DriverOutcome::Error;
    }
    if RAWM_CABLES.contains(&dev.pid) {
        let mut found = None;
        wait_for(
            0xff,
            2000,
            Box::new(|f| {
                if let Some(v) = parse_rawm_frame(f) {
                    found = Some(v);
                    true
                } else {
                    false
                }
            }),
        );
        return match found {
            Some((percent, charging)) => DriverOutcome::Live {
                percent,
                charging,
                mv: None,
                model: None,
            },
            None => DriverOutcome::Offline,
        };
    }
    let rx_ok = wait_for(
        0xff,
        1200,
        Box::new(|f| {
            if f.channel == 0
                && let Some(v) = parse_rawm_frame(f)
            {
                pushed = Some(v);
            }
            f.channel == 0xff && f.cmd == 0x02
        }),
    );
    if !rx_ok {
        return match pushed {
            Some((percent, charging)) => DriverOutcome::Live {
                percent,
                charging,
                mv: None,
                model: None,
            },
            None => DriverOutcome::Offline,
        };
    }
    let _ = h.write_report(&rawm_packet(0, &q), 200);
    let mut reading = None;
    wait_for(
        0,
        1800,
        Box::new(|f| {
            if f.channel == 0
                && let Some(v) = parse_rawm_frame(f)
            {
                reading = Some(v);
                true
            } else {
                false
            }
        }),
    );
    match reading.or(pushed) {
        Some((percent, charging)) => DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        },
        None => DriverOutcome::Offline,
    }
}

// ============================================================================
// 5. Rapoo VT / MT / V700DIY (`24AE`, native `HidD_GetInputReport` for `186A`)
// ============================================================================

const RAPOO_VID: u16 = 0x24ae;
const RAPOO_VT: &[u16] = &[
    0x1413, 0x1414, 0x1417, 0x14a1, 0x14a9, 0x4613, 0x4614, 0x46a1, 0x1b17, 0x1b18, 0x1b19, 0x1b12,
    0x1b13, 0x1b0c, 0x1b0d, 0x1b14, 0x1b0e, 0x1b0f, 0x1b15, 0x1b10, 0x1b11, 0x14a2, 0x1b0a, 0x1b09,
    0x1b04, 0x1b06, 0x1b07, 0x1b03, 0x1b05, 0x1b02, 0x1b0b, 0x1b08, 0x1b01, 0x1475, 0x1476, 0x146d,
    0x146e, 0x1477, 0x1470, 0x1471, 0x1478, 0x1473, 0x1474, 0x144a, 0x144b, 0x14a5, 0x14a6, 0x14a7,
    0x14a8, 0x14aa, 0x14a4, 0x146a, 0x1468, 0x145d, 0x1462, 0x1464, 0x145b, 0x1460, 0x1459, 0x146c,
    0x1466, 0x1453, 0x1410, 0x1420, 0x1415, 0x1444, 0x1422, 0x1423, 0x1412, 0x1411, 0x1421, 0x1451,
    0x1452, 0x1416, 0x1418, 0x1b20, 0x1b21, 0x1b24, 0x4b17, 0x4b18, 0x4b19, 0x4b12, 0x4b13, 0x4b0c,
    0x4b0d, 0x4b14, 0x4b0e, 0x4b0f, 0x4b15, 0x4b10, 0x4b11, 0x46a2, 0x4b0a, 0x4b09, 0x4b04, 0x4b06,
    0x4b07, 0x4b03, 0x4b05, 0x4b02, 0x4b0b, 0x4b08, 0x4b01, 0x4675, 0x4676, 0x466d, 0x466e, 0x4677,
    0x4670, 0x4671, 0x4678, 0x4673, 0x4674, 0x464a, 0x464b, 0x46a5, 0x46a6, 0x46a7, 0x46a8, 0x46aa,
    0x46a4, 0x466a, 0x4668, 0x465d, 0x4662, 0x4664, 0x465b, 0x4660, 0x4659, 0x466c, 0x4666, 0x4653,
    0x4610, 0x4620, 0x4615, 0x4644, 0x4622, 0x4623, 0x4612, 0x4611, 0x4621, 0x4651, 0x4652, 0x4616,
    0x4618, 0x4b20, 0x4b21, 0x4617, 0x46a9,
];
const RAPOO_OLD_VT: &[u16] = &[0x185a, 0x1200, 0x1215, 0x4415, 0x1244, 0x1233, 0x4433];
const RAPOO_ON_CTRL: &[u16] = &[
    0x4506, 0x1874, 0x4504, 0x1872, 0x4507, 0x1876, 0x4500, 0x1870, 0x4503, 0x1871, 0x4520, 0x186c,
    0x4c00, 0x1c00, 0x1907, 0x1924, 0x4805, 0x4806, 0x4807, 0x4824,
];
const RAPOO_LISTEN_ONLY_EXTRA: &[u16] = &[0x186a, 0x1205, 0x1905, 0x1906, 0x187b];

fn rapoo_is_listen_only(pid: u16) -> bool {
    RAPOO_LISTEN_ONLY_EXTRA.contains(&pid)
        || RAPOO_OLD_VT.contains(&pid)
        || RAPOO_ON_CTRL.contains(&pid)
}

fn rapoo_is_rare(pid: u16) -> bool {
    matches!(pid, 0x186a | 0x187b | 0x1205)
        || RAPOO_OLD_VT.contains(&pid)
        || matches!(
            pid,
            0x4506
                | 0x1874
                | 0x4504
                | 0x1872
                | 0x4507
                | 0x1876
                | 0x4500
                | 0x1870
                | 0x4503
                | 0x1871
                | 0x4520
                | 0x186c
                | 0x4c00
                | 0x1c00
        )
}

fn rapoo_status_channels(dev: &LogicalDevice) -> Vec<&Channel> {
    let listed: Vec<&Channel> = dev
        .channels
        .iter()
        .filter(|c| c.page == 0xff00 && c.usage == 0x02)
        .collect();
    if !listed.is_empty() {
        return listed;
    }
    if dev.pid == 0x187b || RAPOO_ON_CTRL.contains(&dev.pid) {
        return dev
            .channels
            .iter()
            .filter(|c| c.page == 0xff00 && c.usage == 0x0e)
            .collect();
    }
    Vec::new()
}

pub fn matches_rapoo(dev: &LogicalDevice) -> bool {
    dev.vid == RAPOO_VID
        && (RAPOO_VT.contains(&dev.pid) || rapoo_is_listen_only(dev.pid))
        && !rapoo_status_channels(dev).is_empty()
}

pub fn parse_rapoo_status(f: &[u8]) -> Option<(u8, bool)> {
    if f.len() >= 7 && f[0] == 0xbb && f[1] == 0xb0 {
        if (f[5] != 1 && f[5] != 2) || !(1..=100).contains(&f[6]) {
            return None;
        }
        return Some((f[6], f[5] == 2));
    }
    if f.len() >= 9 && f[0] == 0xbd {
        return ((f[7] == 1 || f[7] == 2) && (1..=100).contains(&f[8]))
            .then_some((f[8], f[7] == 2));
    }
    if f.len() < 9 || f[0] != 0x07 {
        return None;
    }
    if (f[1] & 0xf0) > 0x20 || (f[1] & 0x0f) > 2 {
        return None;
    }
    if f.len() == 19 && (f[1] & 0x0f) == 0 && (f[18] & 0x80) == 0 {
        return None;
    }
    if !(2..=100).contains(&f[8]) {
        return None;
    }
    Some((f[8], (f[7] & 0x02) != 0))
}

fn parse_rapoo_answer(r: &[u8]) -> Option<(u8, bool)> {
    let f = if r.first() == Some(&0xba) { &r[1..] } else { r };
    if f.len() < 3 || f[0] != 1 || !(1..=3).contains(&f[1]) || !(1..=100).contains(&f[2]) {
        return None;
    }
    Some((f[2], f[1] >= 2))
}

pub fn read_rapoo(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let status_chs = rapoo_status_channels(dev);
    if status_chs.is_empty() {
        return DriverOutcome::Unsupported;
    }
    // MT760PRO NearLink 186a: try native HidD_GetInputReport query first.
    if dev.pid == 0x186a
        && let Some(cmd_ch) = dev
            .channels
            .iter()
            .find(|c| c.page == 0xff00 && c.usage == 0x0e)
        && let Ok(h) = HidHandle::open_rw(cmd_ch)
        && h.write_report(&[0xba, 0xf7, 0xf8], 200).is_ok()
    {
        for _ in 0..4 {
            thread::sleep(Duration::from_millis(50));
            let raw = h
                .get_input_report(0xba, 32)
                .or_else(|_| h.get_input_report(0xba, 33));
            if let Ok(buf) = raw
                && let Some((percent, charging)) = parse_rapoo_answer(&buf)
            {
                return DriverOutcome::Live {
                    percent,
                    charging,
                    mv: None,
                    model: None,
                };
            }
        }
    }

    // Drain any queued status frames from persistent listener handles.
    let mut active_paths = Vec::new();
    for ch in &status_chs {
        if let Ok(h) = state.listeners.acquire_rw_or_ro(ch) {
            active_paths.push(ch.path.clone());
            let mut latest = None;
            for f in h.drain_queued() {
                if let Some(r) = parse_rapoo_status(&f) {
                    latest = Some(r);
                }
            }
            if let Some((percent, charging)) = latest {
                return DriverOutcome::Live {
                    percent,
                    charging,
                    mv: None,
                    model: None,
                };
            }
        }
    }

    let cmd_handle = if !rapoo_is_listen_only(dev.pid) {
        dev.channels
            .iter()
            .find(|c| c.page == 0xff00 && c.usage == 0x0e)
            .and_then(|c| HidHandle::open_rw(c).ok())
    } else {
        None
    };
    let mut unlock = [0u8; 33];
    unlock[0] = 0x06;
    unlock[1] = 0xa5;
    unlock[2] = 0xa3;

    let deadline = Instant::now() + Duration::from_millis(1800);
    let mut next_poke = Instant::now();
    while Instant::now() < deadline {
        if let Some(out) = &cmd_handle
            && Instant::now() >= next_poke
        {
            let _ = out.write_report(&unlock, 150);
            next_poke = Instant::now() + Duration::from_millis(900);
        }
        for ch in &status_chs {
            if let Ok(h) = state.listeners.acquire_rw_or_ro(ch)
                && let Ok(f) = h.read_report(80)
                && let Some((percent, charging)) = parse_rapoo_status(&f)
            {
                return DriverOutcome::Live {
                    percent,
                    charging,
                    mv: None,
                    model: None,
                };
            }
        }
    }
    if rapoo_is_rare(dev.pid) || !active_paths.is_empty() && rapoo_is_listen_only(dev.pid) {
        DriverOutcome::Waiting
    } else {
        DriverOutcome::Offline
    }
}

// ============================================================================
// 6. YJX (`A8A4`/`A8A5`/`A8A6`/`249A`, MCHOSE G3 A / G3 V2 / A7e, VGN YJX)
// ============================================================================

const YJX_VENDORS: &[u16] = &[0xa8a4, 0xa8a5, 0xa8a6, 0x249a];
const YJX_MCHOSE_G3V2: &[u16] = &[0x4245, 0x418c, 0x1008];
const YJX_MCHOSE_A7E: &[u16] = &[0x4012, 0x4013];
const YJX_VGN_PIDS: &[u16] = &[
    0x1001, 0x1a01, 0x1003, 0x1a03, 0x100a, 0x1a09, 0x100b, 0x1a0a, 0x1017, 0x1a14, 0x1019, 0x1a16,
];

fn yjx_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff01 && c.usage == 0x10)
}

fn is_yjx_g3v2(dev: &LogicalDevice) -> bool {
    dev.vid == 0x3837 && YJX_MCHOSE_G3V2.contains(&dev.pid)
}

fn is_yjx_g3a(dev: &LogicalDevice) -> bool {
    let low_m = dev.manufacturer.to_ascii_lowercase();
    let low_p = dev.display_product().to_ascii_lowercase();
    let mchose = matches!(dev.vid, 0x3837 | 0xa8a4 | 0xa8a5)
        || low_m.contains("mchose")
        || low_p.contains("mchose")
        || dev.manufacturer.contains("迈从")
        || dev.display_product().contains("迈从");
    mchose && (low_p.contains("g3a") || low_p.contains("g3 a"))
}

fn is_vgn_yjx(dev: &LogicalDevice) -> bool {
    (dev.vid == 0x391d && YJX_VGN_PIDS.contains(&dev.pid))
        || (dev.vid == 0x3837 && dev.pid == 0x4042)
}

pub fn matches_yjx(dev: &LogicalDevice) -> bool {
    (YJX_VENDORS.contains(&dev.vid)
        || is_yjx_g3a(dev)
        || is_yjx_g3v2(dev)
        || is_vgn_yjx(dev)
        || (dev.vid == 0x3837 && YJX_MCHOSE_A7E.contains(&dev.pid)))
        && yjx_channel(dev).is_some()
}

fn parse_yjx_reply(f: &[u8]) -> Option<DriverOutcome> {
    if f.len() < 10 || (f[0] != 0xaa && f[0] != 0xf0) || f[1] != 0x30 {
        return None;
    }
    if f[8] == 0 || f[8] > 100 {
        return Some(DriverOutcome::Offline);
    }
    Some(DriverOutcome::Live {
        percent: f[8],
        charging: f[9] == 1,
        mv: None,
        model: None,
    })
}

fn yjx_trim(req: &[u8]) -> &[u8] {
    let end = req
        .iter()
        .rposition(|&b| b != 0)
        .map(|i| i + 1)
        .unwrap_or(1);
    &req[..end]
}

pub fn read_yjx(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(ch) = yjx_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    if is_yjx_g3a(dev) || is_yjx_g3v2(dev) {
        let mut status_req = [0u8; 65];
        status_req[1] = 0x55;
        status_req[2] = 0xed;
        let online = h.exchange(&status_req, 700, None, |f| {
            if f.len() >= 9 && f[0] == 0xaa && f[1] == 0xed && (f[8] == 1 || f[8] == 2) {
                Some(f[8] == 2)
            } else {
                None
            }
        });
        if matches!(online, Ok(false)) {
            return DriverOutcome::Offline;
        }
    }

    let mut req = [0u8; 65];
    req[..9].copy_from_slice(&[0x00, 0x55, 0x30, 0xa5, 0x0b, 0x2e, 0x01, 0x01, 0x01]);
    let mut f0_req = [0u8; 64];
    f0_req[..3].copy_from_slice(&[0xf0, 0x30, 0x01]);
    let mut vgn_req = [0u8; 65];
    vgn_req[1] = 0x55;
    vgn_req[2] = 0x30;

    let mut ask = |r: &[u8]| -> Result<DriverOutcome, HidError> {
        if state.yjx_f0_paths.contains(&ch.path) {
            return h.exchange(&f0_req, 900, None, parse_yjx_reply);
        }
        match h.exchange(r, 900, None, parse_yjx_reply) {
            Ok(v) => Ok(v),
            Err(HidError::Refused) => match h.exchange(&f0_req, 900, None, parse_yjx_reply) {
                Ok(v) => {
                    state.yjx_f0_paths.insert(ch.path.clone());
                    Ok(v)
                }
                Err(HidError::Refused) => h.exchange(yjx_trim(r), 900, None, parse_yjx_reply),
                Err(e) => {
                    state.yjx_f0_paths.insert(ch.path.clone());
                    Err(e)
                }
            },
            Err(e) => Err(e),
        }
    };

    match ask(&req) {
        Ok(out) => out,
        Err(HidError::Timeout) if is_vgn_yjx(dev) => match ask(&vgn_req) {
            Ok(out) => out,
            Err(_) => DriverOutcome::Offline,
        },
        Err(HidError::Timeout) => DriverOutcome::Offline,
        Err(_) => DriverOutcome::Error,
    }
}

// ============================================================================
// 7. ATK BitMouse (`373B` with `0xFF05:0x0001`)
// ============================================================================

fn bitmouse_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff05 && c.usage == 0x01)
}

pub fn matches_bitmouse(dev: &LogicalDevice) -> bool {
    dev.vid == 0x373b && bitmouse_channel(dev).is_some()
}

fn bitmouse_req(cmd: u8) -> [u8; 64] {
    let mut data = [0u8; 63];
    data[1] = 0x72;
    data[2] = 0x02;
    data[4] = 0x01;
    data[5] = cmd;
    data[6] = 0x01;
    data[0] = data[1..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    let mut out = [0u8; 64];
    out[0] = 0x08;
    out[1..].copy_from_slice(&data);
    out
}

pub fn read_bitmouse(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = bitmouse_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let ask = |cmd: u8| {
        h.exchange(&bitmouse_req(cmd), 800, None, |f| {
            if f.len() >= 8 && f[5] == cmd && f[2] != 0xff && f[2] != 0x02 {
                Some(f[7])
            } else {
                None
            }
        })
    };
    let Ok(level) = ask(7) else {
        return DriverOutcome::Offline;
    };
    if !(1..=100).contains(&level) {
        return DriverOutcome::Offline;
    }
    let charging = ask(15).ok() == Some(1);
    DriverOutcome::Live {
        percent: level,
        charging,
        mv: None,
        model: None,
    }
}

// ============================================================================
// 8. ATK Holtek (`373B` with `0xFF10:0x0001`)
// ============================================================================

const ATK_HOLTEK_RX: &[u16] = &[0x10f0, 0x10f1, 0x1178, 0x100f, 0x1010];
pub const ATK_HOLTEK_CABLES: &[u16] = &[0x10d8, 0x10ec, 0x112d, 0x100d, 0x10c6];

fn atk_holtek_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff10 && c.usage == 0x01)
}

pub fn matches_atk_holtek(dev: &LogicalDevice) -> bool {
    dev.vid == 0x373b
        && (ATK_HOLTEK_RX.contains(&dev.pid) || ATK_HOLTEK_CABLES.contains(&dev.pid))
        && atk_holtek_channel(dev).is_some()
}

pub fn read_atk_holtek(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = atk_holtek_channel(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let _ = h.drain_queued();
    let req = [0x00, 0x82, 0, 0, 0, 0, 0, 0, 0];
    if h.set_feature(&req, 250).is_err() {
        return DriverOutcome::Error;
    }
    let on_cable = ATK_HOLTEK_CABLES.contains(&dev.pid);
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        if let Ok(f) = h.read_report(100)
            && f.len() >= 9
            && f[0] == 0x82
        {
            if !on_cable && f.len() >= 10 && f[9] == 0 {
                return DriverOutcome::Offline;
            }
            let level = f[8] & 0x7f;
            if !(1..=100).contains(&level) {
                if on_cable {
                    continue;
                }
                return DriverOutcome::Offline;
            }
            return DriverOutcome::Live {
                percent: level,
                charging: f[8] >= 0x80,
                mv: None,
                model: None,
            };
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 9. GearHub / YICHIP / MicLink / Rongyuan (`3151` + other dongles)
// ============================================================================

const GEARHUB_OTHER: &[(u16, u16)] = &[
    (0x0db0, 0x197e),
    (0x0db0, 0x8e9a),
    (0x145f, 0x0376),
    (0x145f, 0x038d),
    (0x25aa, 0x2008),
    (0x25aa, 0x4008),
    (0x25aa, 0x4018),
    (0x342d, 0xe3e0),
    (0x342d, 0xe3e1),
    (0x342d, 0xe3e2),
    (0x342d, 0xe3e6),
    (0x342d, 0xe3e7),
    (0x342d, 0xe3e8),
    (0x342d, 0xe3f5),
    (0x342d, 0xe3f6),
    (0x342d, 0xe3f7),
    (0x342d, 0xe3fb),
    (0x342d, 0xe3fc),
    (0x342d, 0xe3fd),
    (0x347a, 0xa302),
    (0x347a, 0xa305),
    (0x379a, 0x1804),
    (0x379a, 0x1807),
    (0x38a9, 0x0002),
    (0x374a, 0xa205),
    (0x374a, 0xa217),
    (0x374a, 0xa220),
    (0x374a, 0xa223),
    (0x374a, 0xa226),
    (0x374a, 0xa229),
    (0x374a, 0xa234),
    (0x374a, 0xa237),
    (0x374a, 0xa251),
    (0x374a, 0xa263),
    (0x374a, 0xa268),
    (0x374a, 0xa311),
    (0x374a, 0xa314),
    (0x374a, 0xa319),
    (0x374a, 0xa322),
    (0x374a, 0xa329),
    (0x391d, 0x1a04),
    (0x391d, 0x1a08),
    (0x391d, 0x1a0e),
    (0x391d, 0x1a13),
    (0x391d, 0x1a25),
    (0x391d, 0x1a2b),
    (0x391d, 0x1a41),
    (0x391d, 0x1a4e),
    (0x391d, 0x2a05),
    (0x391d, 0x2a07),
    (0x391d, 0x2a0f),
    (0x379a, 0x3334),
    (0x379a, 0x3337),
    (0x379a, 0x3346),
    (0x379a, 0x3349),
    (0x379a, 0x3358),
    (0x379a, 0x3611),
    (0x379a, 0x3627),
    (0x379a, 0x3900),
    (0x379a, 0x3903),
    (0x379a, 0x1810),
    (0x379a, 0xd001),
    (0x38ee, 0x0000),
    (0x38ee, 0x0002),
    (0x38ee, 0x0004),
    (0x38ee, 0x0039),
    (0x38ee, 0x0052),
    (0x046a, 0x012f),
    (0x374a, 0xa272),
    (0x374a, 0xa281),
    (0x374a, 0xa355),
    (0x374a, 0xa364),
    (0x391d, 0x1a34),
    (0x145f, 0x03b5),
    (0x145f, 0x03b6),
    (0x14a5, 0xc045),
    (0x39ab, 0x7001),
    (0x39ab, 0x9019),
];
pub const GEARHUB_KB_DONGLES: &[(u16, u16)] = &[
    (0x379a, 0x3627),
    (0x379a, 0x1810),
    (0x38ee, 0x0000),
    (0x38ee, 0x0002),
    (0x38ee, 0x0004),
    (0x046a, 0x012f),
    (0x374a, 0xa272),
    (0x374a, 0xa281),
    (0x374a, 0xa364),
];

fn gearhub_ch(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xffff && c.usage == 0x02)
}

pub fn gearhub_is_keyboard(dev: &LogicalDevice) -> bool {
    if GEARHUB_KB_DONGLES.contains(&(dev.vid, dev.pid)) {
        return true;
    }
    let low = dev.display_product().to_ascii_lowercase();
    low.contains("keyboard") || low.ends_with(" kb") || low.contains(" kb ")
}

pub fn matches_gearhub(dev: &LogicalDevice) -> bool {
    if GEARHUB_OTHER.contains(&(dev.vid, dev.pid)) {
        return gearhub_ch(dev).is_some();
    }
    dev.vid == 0x3151
        && dev
            .channels
            .iter()
            .any(|c| c.page == 0xffff && c.usage == 0x01)
        && gearhub_ch(dev).is_some()
}

pub fn read_gearhub(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = gearhub_ch(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_feature(ch) else {
        return DriverOutcome::Error;
    };
    let mut req = [0u8; 65];
    req[1] = 0xf7;
    req[8] = 0x08;
    let default_kb = gearhub_is_keyboard(dev);
    for _ in 0..5 {
        if h.set_feature(&req, 200).is_err() {
            return DriverOutcome::Error;
        }
        thread::sleep(Duration::from_millis(15));
        if let Ok(f) = h.get_feature(0, 65, 200)
            && f.len() >= 8
            && f[1] != 0xf7
            && !f[1..6].iter().all(|&b| b == 0)
        {
            let is_kb = match f[7] {
                1 => true,
                2 => false,
                _ => default_kb,
            };
            let (level, link) = if is_kb { (f[2], f[4]) } else { (f[3], f[5]) };
            if is_kb && f[7] == 0 && f[1] == f[2] && (1..=100).contains(&level) {
                return DriverOutcome::Live {
                    percent: level,
                    charging: false,
                    mv: None,
                    model: None,
                };
            }
            if link != 0 {
                return DriverOutcome::Offline;
            }
            if (1..=100).contains(&level) {
                return DriverOutcome::Live {
                    percent: level,
                    charging: false,
                    mv: None,
                    model: None,
                };
            }
        }
        thread::sleep(Duration::from_millis(40));
    }
    DriverOutcome::Offline
}

// ============================================================================
// 10. BY Tech (`372E` + MCHOSE G7 Max `41E4:1001/1003/1204`)
// ============================================================================

const BYTECH_MCHOSE_PIDS: &[u16] = &[0x1001, 0x1003, 0x1204];

fn bytech_ch(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff00 && c.usage == 0x01)
}

pub fn matches_bytech(dev: &LogicalDevice) -> bool {
    if dev.vid == 0x41e4 {
        return BYTECH_MCHOSE_PIDS.contains(&dev.pid) && bytech_ch(dev).is_some();
    }
    dev.vid == 0x372e && bytech_ch(dev).is_some() && dev.channels.iter().any(|c| c.page == 0xff06)
}

pub fn read_bytech(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = bytech_ch(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_feature(ch) else {
        return DriverOutcome::Error;
    };
    let mut req = [0u8; 64];
    req[..7].copy_from_slice(&[0x03, 0x22, 0x50, 0x00, 0x02, 0x4f, 0x81]);
    if h.set_feature(&req, 250).is_err() {
        return DriverOutcome::Error;
    }
    for wait in [20u64, 40, 40, 40, 40, 250, 250] {
        thread::sleep(Duration::from_millis(wait));
        if let Ok(f) = h.get_feature(3, 64, 250)
            && f.len() >= 7
            && f[0] == 0x03
            && f[4] == 0x02
            && !(f[2] == 0x50 && f[5] == 0x4f)
        {
            let level = f[6] & 0x7f;
            if (1..=100).contains(&level) {
                return DriverOutcome::Live {
                    percent: level,
                    charging: (f[6] & 0x80) != 0 && level < 100,
                    mv: None,
                    model: None,
                };
            }
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 11. Bloody / A4Tech (`1956`)
// ============================================================================

pub fn matches_bloody(dev: &LogicalDevice) -> bool {
    dev.vid == 0x1956 && dev.has_collection(0xff02, 0x01) && dev.has_collection(0xff01, 0x01)
}

pub fn read_bloody(dev: &LogicalDevice) -> DriverOutcome {
    let Some(cmd_ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff02 && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let Some(st_ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff01 && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(out_h) = HidHandle::open_feature(cmd_ch) else {
        return DriverOutcome::Error;
    };
    let Ok(in_h) = HidHandle::open_rw(st_ch).or_else(|_| HidHandle::open_ro(st_ch)) else {
        return DriverOutcome::Error;
    };
    let _ = in_h.drain_queued();
    let reqs = [
        [0x00, 0x80, 0, 0, 0, 0, 0, 0, 0x7f],
        [0x00, 0x80, 0xff, 0, 0, 0, 0, 0, 0x80],
    ];
    let deadline = Instant::now() + Duration::from_millis(2200);
    let mut next_poke = Instant::now();
    while Instant::now() < deadline {
        if Instant::now() >= next_poke {
            for r in &reqs {
                let _ = out_h.set_feature(r, 200);
            }
            next_poke = Instant::now() + Duration::from_millis(700);
        }
        if let Ok(f) = in_h.read_report(100)
            && f.len() >= 4
            && f[0] == 0x06
            && f[1] == 0x56
        {
            if f[2] == 0xff {
                return DriverOutcome::Offline;
            }
            if (1..=100).contains(&f[2]) {
                return DriverOutcome::Live {
                    percent: f[2],
                    charging: f[3] == 1 && f[2] < 100,
                    mv: None,
                    model: None,
                };
            }
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 12. Darmoshark (`248A`)
// ============================================================================

const DARMOSHARK_PIDS: &[u16] = &[0xff10, 0xff12, 0xff18, 0xff30, 0xff31];
const DARMOSHARK_RX: &[u16] = &[0xff30, 0xff31];

fn darmoshark_ch(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0x008c && c.usage == 0x01)
}

pub fn matches_darmoshark(dev: &LogicalDevice) -> bool {
    dev.vid == 0x248a && DARMOSHARK_PIDS.contains(&dev.pid) && darmoshark_ch(dev).is_some()
}

pub fn read_darmoshark(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = darmoshark_ch(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_feature(ch) else {
        return DriverOutcome::Error;
    };
    let ask = |cmd: u8| -> Vec<u8> {
        let mut req = [0u8; 21];
        req[0] = 0x51;
        req[1] = cmd;
        if h.set_feature(&req, 200).is_err() {
            return Vec::new();
        }
        for _ in 0..8 {
            thread::sleep(Duration::from_millis(75));
            if let Ok(f) = h.get_feature(0x51, 21, 200)
                && f.len() >= 2
                && f[0] == 0x51
                && f[1] == cmd
            {
                return f;
            }
        }
        Vec::new()
    };
    let on_rx = DARMOSHARK_RX.contains(&dev.pid);
    if on_rx {
        let _ = ask(0x03);
    }
    for _ in 0..3 {
        let f = ask(0x06);
        if f.len() >= 12 && f[0] == 0x51 && f[1] == 0x06 && f[2] == 1 {
            if on_rx && f[10] != 0 && (f[10] & 0x08) == 0 {
                return DriverOutcome::Offline;
            }
            if (1..=100).contains(&f[11]) {
                let charging = f.get(12).copied() == Some(1);
                return DriverOutcome::Live {
                    percent: f[11],
                    charging,
                    mv: None,
                    model: None,
                };
            }
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 13. Cosmic Byte Aether (`248A:5B4A/5B49`) + PixArt (`093A:522C/622C`)
// ============================================================================

fn is_pixart_mouse(dev: &LogicalDevice) -> bool {
    if dev.vid != 0x093a {
        return false;
    }
    let low = dev.display_product().trim().to_ascii_lowercase();
    match dev.pid {
        0x522c => {
            low.starts_with("lunacy another one")
                || (low.starts_with("incott") && low.ends_with("8k wireless mouse"))
                || low == "sc900pro"
                || low == "sc900 pro"
        }
        0x622c => low == "sc900pro" || low == "sc900 pro",
        _ => false,
    }
}

pub fn matches_cosmic_byte(dev: &LogicalDevice) -> bool {
    ((dev.vid == 0x248a && matches!(dev.pid, 0x5b4a | 0x5b49)) || is_pixart_mouse(dev))
        && dev.has_collection(0xff05, 0x01)
}

fn parse_pixart_frame(f: &[u8]) -> Option<(u8, bool)> {
    if f.len() < 3 || f[0] != 0x09 {
        return None;
    }
    let level = f[1] & 0x7f;
    if !(2..=100).contains(&level) {
        return None;
    }
    let charging = f[1] >= 0x80;
    if charging && ((f[2] >> 4) > 5 || (f[2] & 0x0f) > 6) {
        return None;
    }
    Some((level, charging))
}

pub fn read_cosmic_byte(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    if is_pixart_mouse(dev) {
        let chs: Vec<&Channel> = dev
            .channels
            .iter()
            .filter(|c| c.page == 0xff05 && c.usage == 0x01)
            .collect();
        for ch in &chs {
            if let Ok(h) = state.listeners.acquire_rw_or_ro(ch) {
                let mut latest = None;
                for f in h.drain_queued() {
                    if let Some(r) = parse_pixart_frame(&f) {
                        latest = Some(r);
                    }
                }
                if let Some((percent, charging)) = latest {
                    return DriverOutcome::Live {
                        percent,
                        charging,
                        mv: None,
                        model: None,
                    };
                }
            }
        }
        let deadline = Instant::now() + Duration::from_millis(1000);
        while Instant::now() < deadline {
            for ch in &chs {
                if let Ok(h) = state.listeners.acquire_rw_or_ro(ch)
                    && let Ok(f) = h.read_report(80)
                    && let Some((percent, charging)) = parse_pixart_frame(&f)
                {
                    return DriverOutcome::Live {
                        percent,
                        charging,
                        mv: None,
                        model: None,
                    };
                }
            }
        }
        return DriverOutcome::Waiting;
    }

    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff05 && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = state.listeners.acquire_rw_or_ro(ch) else {
        return DriverOutcome::Error;
    };
    let is_cable = dev.pid == 0x5b49;
    let parse = |f: &[u8]| -> Option<DriverOutcome> {
        if f.len() < 2 || f[0] != 0x09 || !(1..=100).contains(&f[1]) {
            return None;
        }
        if is_cable {
            Some(DriverOutcome::UsbNoBattery { model: None })
        } else {
            Some(DriverOutcome::Live {
                percent: f[1],
                charging: false,
                mv: None,
                model: None,
            })
        }
    };
    let mut latest = None;
    for f in h.drain_queued() {
        if let Some(r) = parse(&f) {
            latest = Some(r);
        }
    }
    if let Some(out) = latest {
        return out;
    }
    if state.cosmic_greeted.insert(ch.path.clone()) {
        let _ = h.set_feature(&[0x09, 0x81, 0x01, 0, 0, 0, 0, 0, 0], 150);
    }
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        if let Ok(f) = h.read_report(100)
            && let Some(out) = parse(&f)
        {
            return out;
        }
    }
    if is_cable {
        DriverOutcome::UsbNoBattery { model: None }
    } else {
        DriverOutcome::Waiting
    }
}

// ============================================================================
// 14. BenQ ZOWIE DW (`04A5:800A/8008/800D`)
// ============================================================================

const ZOWIE_CURVE: &[(u16, u8)] = &[
    (3500, 0),
    (3680, 10),
    (3760, 25),
    (3890, 50),
    (4000, 75),
    (4200, 100),
];

pub fn matches_zowie(dev: &LogicalDevice) -> bool {
    dev.vid == 0x04a5
        && matches!(dev.pid, 0x800a | 0x8008 | 0x800d)
        && dev.channels.iter().any(|c| c.page == 0xff03)
        && dev.channels.iter().any(|c| c.page == 0xff04)
}

fn zowie_percent(mv: u16) -> u8 {
    if mv <= ZOWIE_CURVE[0].0 {
        return 0;
    }
    for pair in ZOWIE_CURVE.windows(2) {
        let (v0, p0) = pair[0];
        let (v1, p1) = pair[1];
        if mv <= v1 {
            let pct = f32::from(p0) + f32::from(p1 - p0) * f32::from(mv - v0) / f32::from(v1 - v0);
            return pct.round().clamp(0.0, 100.0) as u8;
        }
    }
    100
}

pub fn read_zowie(dev: &LogicalDevice) -> DriverOutcome {
    let Some(cmd_ch) = dev.channels.iter().find(|c| c.page == 0xff03) else {
        return DriverOutcome::Unsupported;
    };
    let Some(rep_ch) = dev.channels.iter().find(|c| c.page == 0xff04) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(out_h) = HidHandle::open_rw(cmd_ch) else {
        return DriverOutcome::Error;
    };
    let Ok(in_h) = HidHandle::open_rw(rep_ch).or_else(|_| HidHandle::open_ro(rep_ch)) else {
        return DriverOutcome::Error;
    };
    let _ = in_h.drain_queued();
    let mut req = [0u8; 16];
    req[0] = 0x08;
    req[1] = 0xb4;
    req[2] = 0x15;
    if out_h.write_report(&req, 200).is_err() {
        return DriverOutcome::Error;
    }
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        if let Ok(f) = in_h.read_report(100)
            && f.len() >= 5
            && f[0] == 0x09
            && f[1] != 0xe6
            && f[4] == 0xc8
        {
            let mv = (u16::from(f[1]) * 256 + u16::from(f[2])) * 10;
            if mv == 0 {
                return DriverOutcome::Offline;
            }
            return DriverOutcome::Live {
                percent: zowie_percent(mv),
                charging: dev.pid == 0x800d || mv >= 4250,
                mv: Some(mv),
                model: None,
            };
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 15. MSI GM41 Lightweight Wireless (`0DB0:0D4C/0D4B`)
// ============================================================================

pub fn matches_msi_gm41(dev: &LogicalDevice) -> bool {
    dev.vid == 0x0db0 && matches!(dev.pid, 0x0d4c | 0x0d4b) && dev.has_collection(0xff10, 0x06)
}

#[allow(clippy::approx_constant)]
fn parse_msi_gm41(f: &[u8], pid: u16) -> Option<(u8, bool)> {
    let o = if f.first() == Some(&0xa0) {
        0
    } else if f.get(1) == Some(&0xa0) {
        1
    } else {
        return None;
    };
    if f.len() < o + 4 {
        return None;
    }
    let raw = u16::from_le_bytes([f[o + 1], f[o + 2]]);
    let cap = ((f32::from(raw) - 1693.0) / 3.14).trunc().clamp(1.0, 100.0) as u8;
    Some((cap, pid == 0x0d4b || f[o + 3] > 0))
}

pub fn read_msi_gm41(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff10 && c.usage == 0x06)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = state.listeners.acquire_rw_or_ro(ch) else {
        return DriverOutcome::Error;
    };
    let mut latest = None;
    for f in h.drain_queued() {
        if let Some(r) = parse_msi_gm41(&f, dev.pid) {
            latest = Some(r);
        }
    }
    if let Some((percent, charging)) = latest {
        return DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        };
    }
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        if let Ok(f) = h.read_report(100)
            && let Some((percent, charging)) = parse_msi_gm41(&f, dev.pid)
        {
            return DriverOutcome::Live {
                percent,
                charging,
                mv: None,
                model: None,
            };
        }
    }
    DriverOutcome::Waiting
}

// ============================================================================
// 16. Glorious Model O/D 2 Wireless (`093A:822D/824D/826D/822A/824A/826A`)
// ============================================================================

const GLORIOUS_V2_PIDS: &[u16] = &[0x822d, 0x824d, 0x826d, 0x822a, 0x824a, 0x826a];

pub fn matches_glorious_v2(dev: &LogicalDevice) -> bool {
    dev.vid == 0x093a && GLORIOUS_V2_PIDS.contains(&dev.pid) && dev.has_collection(0xff00, 0xff00)
}

pub fn read_glorious_v2(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff00 && c.usage == 0xff00)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = state.listeners.acquire_rw_or_ro(ch) else {
        return DriverOutcome::Error;
    };
    let parse = |f: &[u8]| {
        (f.len() >= 4 && f[0] == 0x06 && f[1] == 0xfb && f[2] <= 100).then_some((f[2], f[3] != 0))
    };
    let mut latest = None;
    for f in h.drain_queued() {
        if let Some(r) = parse(&f) {
            latest = Some(r);
        }
    }
    if let Some((percent, charging)) = latest {
        return DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        };
    }
    let deadline = Instant::now() + Duration::from_millis(1000);
    while Instant::now() < deadline {
        if let Ok(f) = h.read_report(100)
            && let Some((percent, charging)) = parse(&f)
        {
            return DriverOutcome::Live {
                percent,
                charging,
                mv: None,
                model: None,
            };
        }
    }
    DriverOutcome::Waiting
}

// ============================================================================
// 17. HS6209 receivers (`1EA7`, `32C2`, `145F:0326`, `2B89:0043`) — native SetOutputReport
// ============================================================================

const HS6209_IDS: &[(u16, u16)] = &[
    (0x1ea7, 0x0064),
    (0x1ea7, 0x0066),
    (0x1ea7, 0x0067),
    (0x1ea7, 0x0169),
    (0x32c2, 0x0012),
    (0x32c2, 0x0018),
    (0x32c2, 0x0064),
    (0x32c2, 0x0066),
    (0x145f, 0x0326),
    (0x2b89, 0x0043),
];

fn hs6209_ch(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xffb5 && (c.usage == 0 || c.usage == 0x01))
}

pub fn matches_hs6209(dev: &LogicalDevice) -> bool {
    HS6209_IDS.contains(&(dev.vid, dev.pid)) && hs6209_ch(dev).is_some()
}

pub fn read_hs6209(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = hs6209_ch(dev) else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let _ = h.drain_queued();
    let status_cmd = [0xb5, 0x01, 0, 0, 0, 0, 0, 0];
    let reg_cmd = [0xb5, 0x05, 0, 0, 0, 0, 0, 0];
    let mut link = None;

    let parse = |f: &[u8], link: &mut Option<u8>| -> Option<u8> {
        if f.len() < 4 || f[0] != 0xb5 {
            return None;
        }
        if f[1] == 0x01 {
            let level = f[3] & 0x7f;
            return (1..=100).contains(&level).then_some(level);
        }
        if f.len() >= 8 && f[1] == 0x67 {
            *link = Some(f[7]);
        } else if f.len() >= 7 && f[1] == 0x05 && f[2] == 0x94 {
            *link = Some(f[6]);
        }
        None
    };

    // 1. Plain write
    let plain_end = Instant::now() + Duration::from_millis(1000);
    let mut next_poke = Instant::now();
    while Instant::now() < plain_end {
        if Instant::now() >= next_poke {
            let _ = h.write_report(&status_cmd, 150);
            next_poke = Instant::now() + Duration::from_millis(450);
        }
        if let Ok(f) = h.read_report(80)
            && let Some(percent) = parse(&f, &mut link)
        {
            return DriverOutcome::Live {
                percent,
                charging: false,
                mv: None,
                model: None,
            };
        }
    }

    // 2. Native HidD_SetOutputReport control transfer (zero PowerShell!)
    if h.set_output_report(&status_cmd).is_ok() {
        let ctrl_end = Instant::now() + Duration::from_millis(900);
        while Instant::now() < ctrl_end {
            if let Ok(f) = h.read_report(80)
                && let Some(percent) = parse(&f, &mut link)
            {
                return DriverOutcome::Live {
                    percent,
                    charging: false,
                    mv: None,
                    model: None,
                };
            }
        }
    }

    if link.is_none() {
        let _ = h.write_report(&reg_cmd, 150);
        let link_end = Instant::now() + Duration::from_millis(500);
        while link.is_none() && Instant::now() < link_end {
            if let Ok(f) = h.read_report(80)
                && let Some(percent) = parse(&f, &mut link)
            {
                return DriverOutcome::Live {
                    percent,
                    charging: false,
                    mv: None,
                    model: None,
                };
            }
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 18. ELECOM BlueLED Bluetooth Mouse (`056E:00E5`) — native HidD_GetInputReport
// ============================================================================

pub fn matches_elecom(dev: &LogicalDevice) -> bool {
    dev.vid == 0x056e && dev.pid == 0x00e5 && dev.has_collection(0x0c, 0x01)
}

pub fn read_elecom(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0x0c && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_feature(ch) else {
        return DriverOutcome::Error;
    };
    let Ok(r) = h.get_input_report(0x03, 8) else {
        return DriverOutcome::Offline;
    };
    if r.len() >= 2 && r[0] == 0x03 && (1..=100).contains(&r[1]) {
        DriverOutcome::Live {
            percent: r[1],
            charging: false,
            mv: None,
            model: None,
        }
    } else {
        DriverOutcome::Offline
    }
}
