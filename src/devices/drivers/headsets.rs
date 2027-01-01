//! Native Rust headset & keyboard/receiver battery drivers:
//! - Barlets' exact HyperX Cloud Core Wireless (`0951:173F`, strict link check + voltage curve)
//! - HyperX Instant Pair (`03F0:01BF/01C5`)
//! - ASUS ROG Omni / SpeedNova / KD300 (`0B05:1ACE/1AD0/1D54`)
//! - Audeze Maxwell / Skullcandy / Alienware AW920H / Turtle Beach Stealth 500P/600/700/Pro II (native `HidD_SetOutputReport` / `HidD_GetInputReport`)
//! - Sony INZONE Buds / H5 / H9 II (`054C:0EC2/0EBF/0FA8`)
//! - Sony PULSE 3D / Gold / Platinum (`054C:0D5E`, `12BA:0035/0050`, native `HidD_GetInputReport`)
//! - Logitech G735 & ASTRO A30 (`F2` wrapper)
//! - Logitech G435 (`046D:0ADF`, Airoha RACE voltage)
//! - MCHOSE V9 Turbo+ (`3837:600A`)
//! - Turtle Beach Burst II Air / Pure Air (`10F5:5004/5002/5012/5010`)
//! - CORSAIR K63 Wireless NXP (`1B1C:1B50`)
use super::{DriverOutcome, DriverState, razer};
use crate::devices::{
    catalog::{Channel, HidError, HidHandle, LogicalDevice, from_voltage},
    peripherals::parse_headset,
};
use std::{
    sync::atomic::{AtomicU8, AtomicU16, Ordering},
    thread,
    time::{Duration, Instant},
};

// ============================================================================
// 1. Barlets exact HyperX Cloud Core Wireless (`0951:173F`)
// ============================================================================

pub fn matches_hyperx_cloud_core(dev: &LogicalDevice) -> bool {
    dev.vid == 0x0951
        && dev.pid == 0x173f
        && dev.display_product() == "HyperX Cloud Core Wireless HID"
        && dev
            .channels
            .iter()
            .any(|c| c.page == 0xff00 && c.usage == 1 && c.feat_len == 64)
}

pub fn read_hyperx_cloud_core(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff00 && c.usage == 1 && c.feat_len == 64)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_feature(ch) else {
        return DriverOutcome::Error;
    };
    let query = |command: &[u8], header: [u8; 3]| -> Option<Vec<u8>> {
        let mut req = [0u8; 64];
        req[..command.len()].copy_from_slice(command);
        h.set_feature(&req, 200).ok()?;
        let start = Instant::now();
        for _ in 0..10 {
            thread::sleep(Duration::from_millis(17));
            if let Ok(out) = h.get_feature(0xff, 64, 170)
                && out.len() >= 12
                && out[..3] == header
            {
                return Some(out);
            }
            if start.elapsed() >= Duration::from_millis(200) {
                break;
            }
        }
        None
    };
    let query_link = [
        0xff, 7, 0, 0xfd, 4, 0, 0, 2, 0x82, 3, 5, 0x29, 0x0f, 0, 0, 3, 0x68, 0x10,
    ];
    let query_cell = [0xff, 7, 0, 0xfd, 4, 0x0c, 0xf1, 2, 1, 4, 0xf0, 0x0c];
    match query(&query_link, [0xff, 0x0c, 5]).map(|d| d[11]) {
        Some(1) => {}
        Some(3) => return DriverOutcome::Offline,
        _ => return DriverOutcome::Error,
    }
    if let Some(raw) = query(&query_cell, [0xff, 0x12, 5])
        && let Some(sample) = parse_headset(&raw)
        && let Some(b) = sample.battery
    {
        return DriverOutcome::Live {
            percent: b.percent,
            charging: b.charging,
            mv: sample.mv,
            model: Some("HyperX Cloud Core Wireless".to_owned()),
        };
    }
    DriverOutcome::Error
}

// ============================================================================
// 2. HyperX Instant Pair (`03F0:01BF/01C5`)
// ============================================================================

pub fn matches_hyperx_instant_pair(dev: &LogicalDevice) -> bool {
    dev.vid == 0x03f0 && matches!(dev.pid, 0x01bf | 0x01c5) && dev.has_collection(0xff90, 0xff00)
}

pub fn read_hyperx_instant_pair(dev: &LogicalDevice) -> DriverOutcome {
    let chs: Vec<&Channel> = [0xff90u16, 0xffa0]
        .iter()
        .filter_map(|&p| {
            dev.channels
                .iter()
                .find(|c| c.page == p && c.usage == 0xff00)
        })
        .collect();
    let mut handles = Vec::new();
    for ch in chs {
        if let Ok(h) = HidHandle::open_rw(ch) {
            handles.push(h);
        }
    }
    if handles.is_empty() {
        return DriverOutcome::Error;
    }

    type SlotReply = Option<Option<(u8, &'static str)>>;
    let ask = |req_bytes: &[u8], parse: &dyn Fn(&[u8]) -> SlotReply| {
        for h in &handles {
            let _ = h.drain_queued();
        }
        let mut pkt = [0u8; 64];
        pkt[..req_bytes.len()].copy_from_slice(req_bytes);
        if handles[0].write_report(&pkt, 200).is_err() {
            return None;
        }
        let deadline = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < deadline {
            for h in &handles {
                if let Ok(f) = h.read_report(50)
                    && !f.is_empty()
                    && let Some(res) = parse(&f)
                {
                    return Some(res);
                }
            }
        }
        None
    };

    let found = ask(&[0x70, 0x02], &|f| {
        if f.len() < 27 || f[0] != 0x71 || f[1] != 0x02 {
            return None;
        }
        for slot in 1..=2u8 {
            let o = 3 + usize::from(slot) * 8;
            let vid = u16::from_le_bytes([f[o + 2], f[o + 3]]);
            let pid = u16::from_le_bytes([f[o + 4], f[o + 5]]);
            if f[o + 1] == 1 && vid == 0x03f0 {
                let model = match pid {
                    0x05be => "HyperX Cloud III S Wireless",
                    0x0bc1 => "HyperX Cloud Flight 2 Wireless",
                    _ => continue,
                };
                return Some(Some((slot, model)));
            }
        }
        Some(None)
    });
    let Some(Some((slot, model))) = found else {
        return DriverOutcome::Offline;
    };
    let cmd = 0x02 | (slot << 6);
    let mut pkt = [0u8; 64];
    pkt[0] = 0x50;
    pkt[1] = cmd;
    for h in &handles {
        let _ = h.drain_queued();
    }
    if handles[0].write_report(&pkt, 200).is_err() {
        return DriverOutcome::Error;
    }
    let deadline = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < deadline {
        for h in &handles {
            if let Ok(f) = h.read_report(50)
                && f.len() >= 4
                && f[0] == 0x51
                && f[1] == cmd
                && (1..=100).contains(&f[2])
            {
                return DriverOutcome::Live {
                    percent: f[2],
                    charging: f[3] == 1,
                    mv: None,
                    model: Some(model.to_owned()),
                };
            }
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 3. ASUS ROG OMNI / SPEEDNOVA / KD300 (`0B05:1ACE/1AD0/1D54`)
// ============================================================================

pub fn matches_rog_omni(dev: &LogicalDevice) -> bool {
    dev.vid == 0x0b05
        && matches!(dev.pid, 0x1ace | 0x1ad0 | 0x1d54)
        && dev.channels.iter().any(|c| c.page >= 0xff00)
}

pub fn read_rog_omni(dev: &LogicalDevice) -> DriverOutcome {
    let vendor: Vec<&Channel> = dev.channels.iter().filter(|c| c.page >= 0xff00).collect();
    let slots: [(&str, u16, [u8; 3], bool); 2] = [
        ("mi_02&col03", 0xff01, [0x03, 0x12, 0x07], true),
        ("mi_02&col02", 0xff00, [0x02, 0x12, 0x01], false),
    ];
    let mut answered = false;
    for (sub, page, head, is_mouse) in slots {
        let mut cands: Vec<&Channel> = vendor
            .iter()
            .copied()
            .filter(|c| {
                if dev.pid == 0x1ace {
                    c.path_str.to_ascii_lowercase().contains(sub)
                } else {
                    c.page == page
                }
            })
            .collect();
        if cands.is_empty() {
            cands = vendor.clone();
        }
        let mut req = [0u8; 64];
        req[..3].copy_from_slice(&head);
        for ch in cands {
            let Ok(h) = HidHandle::open_rw(ch) else {
                continue;
            };
            let res = h.exchange(&req, 900, None, |f| {
                if f.len() < 3 || f[0] != head[0] {
                    return None;
                }
                if f[1] == 0xff && f[2] == 0xaa {
                    return Some(None);
                }
                if is_mouse {
                    if f.len() >= 11 && f[1] == 0x12 && f[2] == 0x07 {
                        if !(1..=100).contains(&f[5]) {
                            return Some(None);
                        }
                        return Some(Some((f[5], f[10] != 0)));
                    }
                } else if f.len() >= 10 && f[1] == 0x12 && f[2] == 0x01 {
                    if !(1..=100).contains(&f[6]) {
                        return Some(None);
                    }
                    return Some(Some((f[6], f[9] == 1)));
                }
                None
            });
            if let Ok(got) = res {
                answered = true;
                if let Some((percent, charging)) = got {
                    return DriverOutcome::Live {
                        percent,
                        charging,
                        mv: None,
                        model: None,
                    };
                }
                break;
            }
        }
    }
    if answered {
        DriverOutcome::Offline
    } else {
        DriverOutcome::Error
    }
}

// ============================================================================
// 4. Audeze Maxwell / Skullcandy / Alienware AW920H / Turtle Beach CoAP Tunnel
//    100% Native Win32 HidD_SetOutputReport / HidD_GetInputReport (zero PowerShell!)
// ============================================================================

const AUDEZE_PRODUCTS: &[(u16, u16)] = &[
    (0x3329, 0x4b19),
    (0x3329, 0x4b18),
    (0x3329, 0x4b29),
    (0x3329, 0x4b28),
    (0x3329, 0x4b1e),
    (0x3329, 0x4ba9),
    (0x3329, 0x4b1a),
    (0x413c, 0xa529),
    (0x413c, 0xa515),
    (0x34f0, 0x3210),
    (0x34f0, 0x5310),
    (0x34f0, 0x5320),
    (0x34f0, 0x3311),
    (0x34f0, 0x3221),
    (0x34f0, 0x3223),
    (0x10f5, 0x2280),
    (0x10f5, 0x223c),
    (0x10f5, 0x2232),
    (0x10f5, 0x2275),
    (0x10f5, 0x224c),
    (0x10f5, 0x225a),
    (0x10f5, 0x2238),
    (0x10f5, 0x2242),
];
const TB_TUNNEL_700: &[u16] = &[0x2250, 0x2251, 0x2253, 0x2262, 0x2267];
const TB_TUNNEL_PRO2: &[u16] = &[
    0x229b, 0x229c, 0x229d, 0x229e, 0x2283, 0x2284, 0x2285, 0x2286, 0x2287, 0x2288, 0x2289, 0x225e,
    0x2260,
];
const AUDEZE_CABLES: &[(u16, u16)] = &[
    (0x3329, 0x4b1e),
    (0x3329, 0x4b1a),
    (0x10f5, 0x2253),
    (0x10f5, 0x229e),
    (0x10f5, 0x2286),
    (0x10f5, 0x2289),
    (0x10f5, 0x2260),
];

fn audeze_tunnel_kind(dev: &LogicalDevice) -> Option<&'static str> {
    if dev.vid != 0x10f5 {
        return None;
    }
    if TB_TUNNEL_700.contains(&dev.pid) {
        Some("stealth700")
    } else if TB_TUNNEL_PRO2.contains(&dev.pid) {
        Some("proII")
    } else {
        None
    }
}

pub fn matches_audeze(dev: &LogicalDevice) -> bool {
    if audeze_tunnel_kind(dev).is_some() {
        return dev.has_collection(0xff13, 0x01);
    }
    AUDEZE_PRODUCTS.contains(&(dev.vid, dev.pid))
}

fn race_msg(msg_type: u8, cmd: [u8; 2], body: &[u8]) -> Vec<u8> {
    let len = (body.len() + 2) as u16;
    let mut m = Vec::with_capacity(6 + body.len());
    m.extend_from_slice(&[
        0x05,
        msg_type,
        (len & 0xff) as u8,
        (len >> 8) as u8,
        cmd[0],
        cmd[1],
    ]);
    m.extend_from_slice(body);
    m
}

fn wrap_out6(route: u8, msg: &[u8]) -> [u8; 62] {
    let mut pkt = [0u8; 62];
    pkt[0] = 0x06;
    pkt[1] = msg.len() as u8;
    pkt[2] = route;
    let n = msg.len().min(59);
    pkt[3..3 + n].copy_from_slice(&msg[..n]);
    pkt
}

fn run_input_dialog(
    ch: &Channel,
    steps: &[(Vec<u8>, bool, u64, usize, u64)],
    stop_on_gsi: bool,
) -> Result<Vec<Vec<u8>>, HidError> {
    let h = HidHandle::open_rw(ch).or_else(|_| HidHandle::open_feature(ch))?;
    let mut reports = Vec::new();
    let mut acc_text = String::new();
    for (req, use_ctrl, pause_ms, reads, gap_ms) in steps {
        let mut pkt = vec![0u8; 62.max(req.len())];
        pkt[..req.len()].copy_from_slice(req);
        if *use_ctrl || h.write_report(&pkt, 200).is_err() {
            h.set_output_report(&pkt)?;
        }
        if *pause_ms > 0 {
            thread::sleep(Duration::from_millis(*pause_ms));
        }
        for _ in 0..*reads {
            if let Ok(r) = h.get_input_report(0x07, 62) {
                if stop_on_gsi && r.len() > 3 && r[0] == 0x07 && r[1] > 0 {
                    let end = (3 + usize::from(r[1])).min(r.len());
                    acc_text.push_str(&String::from_utf8_lossy(&r[3..end]));
                }
                reports.push(r);
                if stop_on_gsi
                    && acc_text.contains("\"GSI\"")
                    && acc_text.contains("\"240\"")
                    && acc_text.contains("}}")
                {
                    return Ok(reports);
                }
            }
            if *gap_ms > 0 {
                thread::sleep(Duration::from_millis(*gap_ms));
            }
        }
    }
    Ok(reports)
}

fn parse_audeze_race(reports: &[Vec<u8>]) -> Option<DriverOutcome> {
    let mut stream = Vec::new();
    for r in reports {
        if r.len() > 3 && r[1] > 0 {
            let end = (3 + usize::from(r[1])).min(r.len());
            stream.extend_from_slice(&r[3..end]);
        }
    }
    let mut i = 0;
    while i + 4 <= stream.len() {
        if stream[i] != 0x05 {
            i += 1;
            continue;
        }
        let kind = stream[i + 1];
        let size = usize::from(u16::from_le_bytes([stream[i + 2], stream[i + 3]]));
        if i + 4 + size > stream.len() {
            break;
        }
        let body = &stream[i + 4..i + 4 + size];
        if body.len() >= 3 && body[0] == 0xd6 && body[1] == 0x0c {
            if kind == 0x5d && body.len() >= 5 && body[2] == 0x00 {
                return if (1..=100).contains(&body[4]) {
                    Some(DriverOutcome::Live {
                        percent: body[4],
                        charging: false,
                        mv: None,
                        model: None,
                    })
                } else {
                    Some(DriverOutcome::Offline)
                };
            }
            if kind == 0x5b && body[2] != 0x00 {
                return Some(DriverOutcome::Offline);
            }
        }
        i += 4 + size;
    }
    None
}

fn parse_aw920(reports: &[Vec<u8>]) -> Option<DriverOutcome> {
    for f in reports {
        if f.len() < 14 || f[1] != 0xc0 || f[2] != 0x0a {
            continue;
        }
        let xor = f[3..13].iter().fold(0u8, |a, &b| a ^ b);
        if f[13] != xor {
            continue;
        }
        let level = if f[8] == 1 { f[11] } else { f[6] };
        if (1..=100).contains(&level) {
            return Some(DriverOutcome::Live {
                percent: level,
                charging: f[7] == 1,
                mv: None,
                model: None,
            });
        }
    }
    None
}

fn parse_tb_tunnel(reports: &[Vec<u8>], says_charging: bool) -> Option<DriverOutcome> {
    let mut text = String::new();
    for r in reports {
        if r.len() > 3 && r[0] == 0x07 && r[1] > 0 {
            let end = (3 + usize::from(r[1])).min(r.len());
            text.push_str(&String::from_utf8_lossy(&r[3..end]));
        }
    }
    let start = text.rfind("\"GSI\"")?;
    let slice = &text[start..];
    let val = |key: &str| -> Option<u32> {
        let pat = format!("\"{key}\"");
        let idx = slice.find(&pat)?;
        let rest = slice[idx + pat.len()..]
            .trim_start()
            .strip_prefix(':')?
            .trim_start();
        let rest = rest.strip_prefix('"').unwrap_or(rest);
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse().ok()
    };
    if val("230") == Some(0) {
        return Some(DriverOutcome::Offline);
    }
    let level = val("240")?;
    if !(1..=100).contains(&level) {
        return None;
    }
    let charging = says_charging && val("250") == Some(1);
    Some(DriverOutcome::Live {
        percent: level as u8,
        charging,
        mv: None,
        model: None,
    })
}

fn read_tb_tunnel(dev: &LogicalDevice, kind: &str) -> DriverOutcome {
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff13 && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let gsi = [0xb3, 0x47, 0x53, 0x49];
    let steps: Vec<(Vec<u8>, bool, u64, usize, u64)> = match kind {
        "stealth700" => {
            let s1 = wrap_out6(0x00, &race_msg(0x5a, [0x42, 0x99], &[])).to_vec();
            let mut b2 = vec![0x40, 0x01, 0x00, 0x01];
            b2.extend_from_slice(&gsi);
            let s2 = wrap_out6(0x00, &race_msg(0x5a, [0x02, 0x99], &b2)).to_vec();
            vec![(s1, false, 200, 4, 0), (s2, false, 0, 20, 25)]
        }
        "stealth600" => {
            static TOKEN: AtomicU8 = AtomicU8::new(1);
            let t = TOKEN.fetch_add(1, Ordering::Relaxed);
            let mut b = vec![
                0x48,
                0x01,
                t,
                t.wrapping_add(17),
                0x11,
                0x22,
                0x33,
                0x44,
                0x55,
                0x66,
                0x77,
                t.wrapping_mul(3),
            ];
            b.extend_from_slice(&gsi);
            let s1 = wrap_out6(0x00, &race_msg(0x5a, [0x02, 0x99], &b)).to_vec();
            vec![(s1, true, 0, 16, 45)]
        }
        _ => {
            let ask = |id: [u8; 3], name: [u8; 3]| {
                let mut b = vec![
                    0x48, 0x01, id[0], id[1], id[2], 0, 0, 0, 0, 0, 0, 0, 0x61, 0x00, 0x53,
                ];
                b.extend_from_slice(&name);
                wrap_out6(0x00, &race_msg(0x5a, [0x02, 0x99], &b)).to_vec()
            };
            vec![
                (ask([0xc0, 0x4a, 0x01], [0x49, 0x6e, 0x66]), false, 0, 8, 45),
                (
                    ask([0x44, 0x14, 0x04], [0x47, 0x53, 0x49]),
                    false,
                    0,
                    14,
                    45,
                ),
                (ask([0x44, 0x11, 0x01], [0x47, 0x53, 0x49]), false, 0, 6, 45),
            ]
        }
    };
    let Ok(reports) = run_input_dialog(ch, &steps, true) else {
        return DriverOutcome::Error;
    };
    match parse_tb_tunnel(&reports, kind != "stealth700") {
        Some(DriverOutcome::Live {
            percent,
            charging,
            mv,
            model,
        }) => DriverOutcome::Live {
            percent,
            charging: charging || AUDEZE_CABLES.contains(&(dev.vid, dev.pid)),
            mv,
            model,
        },
        Some(other) => other,
        None => DriverOutcome::Offline,
    }
}

fn read_audeze_race(dev: &LogicalDevice) -> DriverOutcome {
    let mut chs: Vec<&Channel> = dev.channels.iter().collect();
    chs.sort_by_key(|c| {
        if c.page == 0xff13 && c.usage == 0x01 {
            0u8
        } else if c.page >= 0xff00 {
            1
        } else {
            2
        }
    });
    let is_aw920 = dev.vid == 0x413c && dev.pid == 0xa515;
    let on_cable = AUDEZE_CABLES.contains(&(dev.vid, dev.pid));
    let race_req = wrap_out6(0x80, &race_msg(0x5a, [0xd6, 0x0c], &[0x00])).to_vec();
    let aw_steps = [(vec![0x06, 0xc0, 0x0a], true, 50u64, 8usize, 35u64)];
    let race_steps = [(race_req, false, 30u64, 8usize, 30u64)];

    for ch in chs {
        let steps = if is_aw920 {
            &aw_steps[..]
        } else {
            &race_steps[..]
        };
        let Ok(reports) = run_input_dialog(ch, steps, false) else {
            continue;
        };
        let parsed = if is_aw920 {
            parse_aw920(&reports)
        } else {
            parse_audeze_race(&reports)
        };
        if let Some(DriverOutcome::Live {
            percent,
            charging,
            mv,
            model,
        }) = parsed
        {
            return DriverOutcome::Live {
                percent,
                charging: charging || on_cable,
                mv,
                model,
            };
        }
        return DriverOutcome::Offline;
    }
    DriverOutcome::Error
}

pub fn read_audeze(dev: &LogicalDevice) -> DriverOutcome {
    if let Some(kind) = audeze_tunnel_kind(dev) {
        return read_tb_tunnel(dev, kind);
    }
    let is_stealth600 = dev.vid == 0x10f5 && dev.pid != 0x2280;
    if !is_stealth600 {
        return read_audeze_race(dev);
    }
    let tunnel_first = matches!(dev.pid, 0x2232 | 0x223c);
    let first = if tunnel_first {
        read_tb_tunnel(dev, "stealth600")
    } else {
        read_audeze_race(dev)
    };
    if matches!(first, DriverOutcome::Live { .. }) {
        return first;
    }
    let second = if tunnel_first {
        read_audeze_race(dev)
    } else {
        read_tb_tunnel(dev, "stealth600")
    };
    if matches!(second, DriverOutcome::Live { .. }) {
        second
    } else {
        first
    }
}

// ============================================================================
// 5. Sony INZONE Buds / H5 / H9 II (`054C:0EC2 / 0EBF / 0FA8`)
// ============================================================================

const INZONE_HEADSETS: &[u16] = &[0x0ebf, 0x0fa8];

pub fn matches_inzone(dev: &LogicalDevice) -> bool {
    if dev.vid != 0x054c {
        return false;
    }
    if INZONE_HEADSETS.contains(&dev.pid) {
        return dev.has_collection(0xff04, 0x01) || dev.has_collection(0xff04, 0x02);
    }
    dev.pid == 0x0ec2 && dev.has_collection(0xff04, 0x01)
}

fn inzone_req(tid: u16) -> [u8; 64] {
    let mut pkt = [0u8; 64];
    pkt[..11].copy_from_slice(&[
        0x02, 0x0c, 0x01, 0x00, 0xfc, 0x08, 0x96, 0xc3, 0x41, 0x04, 0x01,
    ]);
    pkt[11] = (tid & 0xff) as u8;
    pkt[12] = (tid >> 8) as u8;
    pkt[13] = pkt[6..13].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    pkt
}

pub fn read_inzone(dev: &LogicalDevice) -> DriverOutcome {
    static TID: AtomicU16 = AtomicU16::new(0x4000);
    let next_tid = || {
        let t = TID.fetch_add(1, Ordering::Relaxed);
        if t == 0 { 1 } else { t }
    };

    if INZONE_HEADSETS.contains(&dev.pid) {
        let mut silent = false;
        for usage in [0x01u16, 0x02] {
            let Some(ch) = dev
                .channels
                .iter()
                .find(|c| c.page == 0xff04 && c.usage == usage)
            else {
                continue;
            };
            let Ok(h) = HidHandle::open_rw(ch) else {
                continue;
            };
            for _ in 0..2 {
                let tid = next_tid();
                let res = h.exchange(&inzone_req(tid), 900, None, |f| {
                    if f.len() < 16 || f[0] != 0x02 {
                        return None;
                    }
                    let len = usize::from(f[1]);
                    if len + 1 >= f.len()
                        || f[9] != 0x04
                        || f[10] != 0x10
                        || f[11] != (tid & 0xff) as u8
                        || f[12] != (tid >> 8) as u8
                    {
                        return None;
                    }
                    let sum = f[5..=len].iter().fold(0u8, |a, &b| a.wrapping_add(b));
                    if f[len + 1] != sum {
                        return None;
                    }
                    if f[14] == 0xff {
                        return Some(DriverOutcome::Offline);
                    }
                    (f[14] <= 100).then_some(DriverOutcome::Live {
                        percent: f[14],
                        charging: f[13] != 0,
                        mv: None,
                        model: None,
                    })
                });
                match res {
                    Ok(out) => return out,
                    Err(HidError::Timeout) => silent = true,
                    Err(_) => break,
                }
            }
        }
        return if silent {
            DriverOutcome::Offline
        } else {
            DriverOutcome::Error
        };
    }

    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff04 && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    for _ in 0..2 {
        let tid = next_tid();
        let res = h.exchange(&inzone_req(tid), 900, None, |f| {
            if f.len() < 20
                || f[0] != 0x02
                || f[9] != 0x04
                || f[10] != 0x10
                || f[11] != (tid & 0xff) as u8
                || f[12] != (tid >> 8) as u8
            {
                return None;
            }
            let sum = f[5..19].iter().fold(0u8, |a, &b| a.wrapping_add(b));
            if f[19] != sum {
                return None;
            }
            let left = (f[14] <= 100).then_some(f[14]);
            let right = (f[16] <= 100).then_some(f[16]);
            let min = match (left, right) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            Some(min)
        });
        match res {
            Ok(Some(percent)) => {
                return DriverOutcome::Live {
                    percent,
                    charging: false,
                    mv: None,
                    model: None,
                };
            }
            Ok(None) => return DriverOutcome::Offline,
            Err(HidError::Timeout) => continue,
            Err(_) => return DriverOutcome::Error,
        }
    }
    DriverOutcome::Offline
}

// ============================================================================
// 6. Sony PULSE 3D / Gold / Platinum (`054C:0D5E`, `12BA:0035/0050`)
// ============================================================================

#[derive(Clone, Copy, Default)]
pub struct Pulse3dState {
    pub percent: Option<u8>,
    pub charging: bool,
    pub connected: bool,
    pub asked: bool,
}

pub fn matches_pulse3d(dev: &LogicalDevice) -> bool {
    ((dev.vid == 0x054c && dev.pid == 0x0d5e)
        || (dev.vid == 0x12ba && matches!(dev.pid, 0x0035 | 0x0050)))
        && dev.has_collection(0xff01, 0x20)
}

fn pulse3d_remember(st: &mut Pulse3dState, f: &[u8]) {
    if f.len() < 8 || f[0] != 0xb0 {
        return;
    }
    st.connected = (f[4] & 0x08) != 0;
    if f[3] == 0x80 {
        st.charging = true;
    } else if f[3] <= 100 {
        st.percent = Some(f[3]);
        st.charging = false;
    }
}

pub fn read_pulse3d(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff01 && c.usage == 0x20)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = state.listeners.acquire_rw_or_ro(ch) else {
        return DriverOutcome::Error;
    };
    let entry = state.pulse3d_state.entry(ch.path.clone()).or_default();
    for f in h.drain_queued() {
        pulse3d_remember(entry, &f);
    }
    if !entry.asked {
        entry.asked = true;
        if let Ok(r) = h.get_input_report(0xb0, 8) {
            pulse3d_remember(entry, &r);
        }
    }
    if !entry.connected {
        return if entry.percent.is_some() {
            DriverOutcome::Offline
        } else {
            DriverOutcome::Waiting
        };
    }
    match entry.percent {
        Some(p) if p >= 1 => DriverOutcome::Live {
            percent: p,
            charging: entry.charging,
            mv: None,
            model: None,
        },
        _ => DriverOutcome::Waiting,
    }
}

// ============================================================================
// 7. Logitech G735 & ASTRO A30 (`F2` wrapper on `0xFF03:0x0001`)
// ============================================================================

const F2_HEADER: [u8; 16] = [
    0xf2, 0x01, 0x05, 0x1e, 0xfa, 0x82, 0x40, 0xce, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x00,
];
const F2_SW: u8 = 0x0b;

pub fn matches_logitech_f2(dev: &LogicalDevice) -> bool {
    ((dev.vid == 0x046d && dev.pid == 0x0ad8)
        || (dev.vid == 0x9886 && matches!(dev.pid, 0x0062 | 0x0050 | 0x004f)))
        && dev.has_collection(0xff03, 0x01)
}

fn f2_event_of(r: &[u8]) -> Option<(u8, bool)> {
    if r.len() < 21
        || r[0] != 0xf2
        || r[1] != 0x00
        || r[9] != 0xf2
        || r[10] != 0x00
        || r[11] != 6
        || r[16] != 0x02
        || r[17] != 0x00
        || !(1..=100).contains(&r[18])
        || r[19] > 100
    {
        return None;
    }
    Some((r[18], r[20] == 1 || r[20] == 2))
}

pub fn read_logitech_f2(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff03 && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let is_astro = dev.vid == 0x9886;
    let Ok(h) = state.listeners.acquire_rw_or_ro(ch) else {
        return DriverOutcome::Error;
    };
    let mut event = None;
    let mut call = |index: u8, func: u8, params: &[u8]| -> Option<Result<Vec<u8>, u8>> {
        for f in h.drain_queued() {
            if is_astro && let Some(ev) = f2_event_of(&f) {
                event = Some(ev);
            }
        }
        let mut req = Vec::with_capacity(18 + params.len());
        req.extend_from_slice(&F2_HEADER);
        req.push(index);
        req.push((func << 4) | F2_SW);
        req.extend_from_slice(params);
        let _ = h.write_report(&req, 200);
        let fnsw = (func << 4) | F2_SW;
        let deadline = Instant::now() + Duration::from_millis(850);
        while Instant::now() < deadline {
            if let Ok(r) = h.read_report(80) {
                if is_astro && let Some(ev) = f2_event_of(&r) {
                    event = Some(ev);
                }
                if r.len() >= 20 && r[0] == 0xf2 && r[1] == 0x00 {
                    let m = &r[16..];
                    if m[0] == index && m[1] == fnsw {
                        return Some(Ok(m[2..].to_vec()));
                    }
                    if m[0] == 0xff && m[1] == index && m[2] == fnsw {
                        return Some(Err(m[3]));
                    }
                }
            }
        }
        None
    };

    let feat = call(0x00, 0, &[0x01, 0x04]);
    match feat {
        Some(Ok(data)) if data.first().copied().unwrap_or(0) != 0 => {
            if let Some(Ok(bat)) = call(data[0], 0, &[])
                && !bat.is_empty()
                && (1..=100).contains(&bat[0])
            {
                let charging = bat.get(2).copied().is_some_and(|s| s == 1 || s == 2);
                return DriverOutcome::Live {
                    percent: bat[0],
                    charging,
                    mv: None,
                    model: None,
                };
            }
            if is_astro && let Some((percent, charging)) = event {
                return DriverOutcome::Live {
                    percent,
                    charging,
                    mv: None,
                    model: None,
                };
            }
            DriverOutcome::Offline
        }
        Some(Err(code)) if code != 0x05 => DriverOutcome::Offline,
        _ => {
            if is_astro {
                if let Some((percent, charging)) = event {
                    DriverOutcome::Live {
                        percent,
                        charging,
                        mv: None,
                        model: None,
                    }
                } else {
                    DriverOutcome::Waiting
                }
            } else {
                DriverOutcome::Offline
            }
        }
    }
}

// ============================================================================
// 8. Logitech G435 (`046D:0ADF`, Airoha RACE voltage)
// ============================================================================

const G435_CURVE: &[(u16, u8)] = &[
    (4200, 100),
    (4150, 95),
    (4100, 90),
    (4050, 85),
    (4000, 80),
    (3950, 75),
    (3900, 70),
    (3850, 62),
    (3800, 55),
    (3750, 45),
    (3700, 35),
    (3650, 25),
    (3600, 15),
    (3550, 10),
    (3500, 5),
    (3400, 0),
];
const G435_START: [u8; 19] = [
    0x50, 0x41, 0x06, 0x01, 0x0d, 0x00, 0x25, 0x34, 0x12, 0x5a, 0x5a, 0x01, 0x00, 0x00, 0x00, 0xf0,
    0x00, 0x00, 0x00,
];

pub fn matches_logitech_g435(dev: &LogicalDevice) -> bool {
    dev.vid == 0x046d && dev.pid == 0x0adf && dev.has_collection(0xff00, 0x01)
}

fn g435_frame(cmd: u8, body: &[u8]) -> [u8; 65] {
    let mut f = [0u8; 64];
    f[0] = cmd;
    f[1] = body.len() as u8;
    let n = body.len().min(60);
    f[4..4 + n].copy_from_slice(&body[..n]);
    let crc = razer::crc16_xmodem(&f);
    f[2] = (crc & 0xff) as u8;
    f[3] = (crc >> 8) as u8;
    let mut out = [0u8; 65];
    out[1..].copy_from_slice(&f);
    out
}

pub fn read_logitech_g435(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    if state
        .g435_quiet_until
        .get(&dev.id)
        .is_some_and(|&t| Instant::now() < t)
    {
        return DriverOutcome::Offline;
    }
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff00 && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    static SEQ: AtomicU8 = AtomicU8::new(2);
    let next_seq = || {
        let s = SEQ.fetch_add(1, Ordering::Relaxed);
        if s >= 0x7f {
            SEQ.store(2, Ordering::Relaxed);
            2
        } else {
            s.max(2)
        }
    };
    let send = |cmd: u8, body: &[u8], wait: u64| {
        let res = h.write_report(&g435_frame(cmd, body), 200);
        if wait > 0 {
            thread::sleep(Duration::from_millis(wait));
        }
        res
    };
    let mut mv = None;
    let ok = send(0x84, &[0x01], 50).is_ok()
        && send(0x85, &[0x01], 50).is_ok()
        && send(0x80, &G435_START, 400).is_ok()
        && send(0x80, &[0x50, 0x41, 0x0e, next_seq(), 0x01, 0xe0], 110).is_ok()
        && send(0x80, &[0x50, 0x41, 0x0e, next_seq(), 0x02, 0xe1, 0x01], 110).is_ok()
        && send(0x80, &[0x50, 0x41, 0x0e, next_seq(), 0x01, 0xe0], 110).is_ok();
    if ok {
        let _ = h.drain_queued();
        let seq = next_seq();
        if send(0x80, &[0x50, 0x41, 0x06, seq, 0x01, 0x00, 0x31], 0).is_ok() {
            let dl = Instant::now() + Duration::from_millis(750);
            while mv.is_none() && Instant::now() < dl {
                if let Ok(frame) = h.read_report(100) {
                    for w in frame.windows(8) {
                        if w[..6] == [0x00, 0x07, 0x00, 0x06, seq, 0x00] {
                            let v = u16::from_le_bytes([w[6], w[7]]);
                            if (2500..=4500).contains(&v) {
                                mv = Some(v);
                                break;
                            }
                        }
                    }
                }
            }
        }
    }
    let _ = send(0x85, &[0x02], 0);
    if let Some(v) = mv {
        state.g435_quiet_until.remove(&dev.id);
        DriverOutcome::Live {
            percent: from_voltage(v, G435_CURVE),
            charging: false,
            mv: Some(v),
            model: None,
        }
    } else {
        state.g435_quiet_until.insert(
            dev.id.clone(),
            Instant::now() + Duration::from_secs(15 * 60),
        );
        DriverOutcome::Offline
    }
}

// ============================================================================
// 9. MCHOSE V9 Turbo+ Headset (`3837:600A`)
// ============================================================================

pub fn matches_mchose_headset(dev: &LogicalDevice) -> bool {
    dev.vid == 0x3837 && dev.pid == 0x600a
}

pub fn read_mchose_headset(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let chs: Vec<&Channel> = dev
        .channels
        .iter()
        .filter(|c| c.page == 0xff90 || c.page >= 0xff00)
        .collect();
    let parse = |f: &[u8]| -> Option<DriverOutcome> {
        if f.len() < 4 || f[0] != 0x55 || f[1] != 0x65 {
            return None;
        }
        if f[2] == 0 || f[3] == 0x1a {
            return Some(DriverOutcome::Offline);
        }
        if (2..=4).contains(&f[3]) && f[2] <= 100 {
            return Some(DriverOutcome::Live {
                percent: f[2],
                charging: f[3] == 3,
                mv: None,
                model: None,
            });
        }
        None
    };
    for ch in chs {
        let Ok(h) = state.listeners.acquire_rw_or_ro(ch) else {
            continue;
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
        if ch.page == 0xff90 {
            let _ = h.write_report(&[0x55, 0x65, 0x01], 150);
            let dl = Instant::now() + Duration::from_millis(800);
            while Instant::now() < dl {
                if let Ok(f) = h.read_report(80)
                    && let Some(out) = parse(&f)
                {
                    return out;
                }
            }
        }
    }
    DriverOutcome::Waiting
}

// ============================================================================
// 10. Turtle Beach Burst II Air / Pure Air (`10F5:5004/5002/5012/5010`)
// ============================================================================

pub const TB_MOUSE_CABLES: &[u16] = &[0x5002, 0x5010];

pub fn tb_mouse_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x5004 | 0x5002 => Some("Turtle Beach Burst II Air"),
        0x5012 | 0x5010 => Some("Turtle Beach Pure Air"),
        _ => None,
    }
}

pub fn matches_turtle_beach(dev: &LogicalDevice) -> bool {
    dev.vid == 0x10f5
        && matches!(dev.pid, 0x5004 | 0x5002 | 0x5012 | 0x5010)
        && dev.has_collection(0xff00, 0x01)
}

pub fn read_turtle_beach(dev: &LogicalDevice) -> DriverOutcome {
    let Some(ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xff00 && c.usage == 0x01)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(h) = HidHandle::open_feature(ch) else {
        return DriverOutcome::Error;
    };
    let target = u8::from(!TB_MOUSE_CABLES.contains(&dev.pid));
    let xfer = |cmd: u8, payload: &[u8]| -> Option<Vec<u8>> {
        let mut pkt = [0u8; 64];
        pkt[0] = 3;
        pkt[2] = cmd;
        pkt[3] = payload.len() as u8;
        pkt[5] = target;
        let n = payload.len().min(58);
        pkt[6..6 + n].copy_from_slice(&payload[..n]);
        pkt[1] = pkt[2..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
        h.set_feature(&pkt, 200).ok()?;
        thread::sleep(Duration::from_millis(50));
        let rep = h.get_feature(3, 64, 200).ok()?;
        if rep.len() < 5 || rep[0] != 3 || rep[1] != cmd || rep[2] != 0 {
            return None;
        }
        let blen = usize::from(rep[3]);
        if rep.len() < 5 + blen {
            return None;
        }
        let body = &rep[5..5 + blen];
        if body == [0xc0, 0x02] {
            return None;
        }
        Some(body.to_vec())
    };
    let work = || -> DriverOutcome {
        let header = [0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 10, 0x00, 0x00];
        let Some(ans) = xfer(0x82, &header) else {
            return DriverOutcome::Offline;
        };
        if ans.len() < 9 || ans[..9] != header[..9] {
            return DriverOutcome::Offline;
        }
        let mut req2 = [0u8; 58];
        req2[0] = 0x81;
        let Some(chunk) = xfer(0x82, &req2) else {
            return DriverOutcome::Offline;
        };
        if chunk.len() >= 11 && chunk[0] == 0x81 && chunk[6] <= 100 {
            DriverOutcome::Live {
                percent: chunk[6],
                charging: chunk[8] != 0,
                mv: None,
                model: tb_mouse_name(dev.pid).map(str::to_owned),
            }
        } else {
            DriverOutcome::Offline
        }
    };
    if target == 0 {
        return work();
    }
    if xfer(0x80, &[]).is_none() {
        return DriverOutcome::Offline;
    }
    let out = work();
    let _ = xfer(0x81, &[]);
    out
}

// ============================================================================
// 11. CORSAIR K63 Wireless NXP (`1B1C:1B50`)
// ============================================================================

pub fn matches_corsair_nxp(dev: &LogicalDevice) -> bool {
    dev.vid == 0x1b1c && dev.pid == 0x1b50 && dev.has_collection(0xffc2, 0x03)
}

pub fn read_corsair_nxp(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    const LEVELS: [u8; 5] = [0, 15, 30, 50, 100];
    let Some(listen_ch) = dev
        .channels
        .iter()
        .find(|c| c.page == 0xffc2 && c.usage == 0x03)
    else {
        return DriverOutcome::Unsupported;
    };
    let Ok(in_h) = state.listeners.acquire_rw_or_ro(listen_ch) else {
        return DriverOutcome::Error;
    };
    let parse = |f: &[u8]| -> Option<(u8, bool)> {
        if f.len() < 6 || f[0] != 0x0e || f[1] != 0x50 {
            return None;
        }
        let lvl = usize::from(f[4]);
        let st = f[5];
        if !(1..=4).contains(&lvl) || !(1..=3).contains(&st) {
            return None;
        }
        Some((LEVELS[lvl], st == 2))
    };
    let mut heard = None;
    for f in in_h.drain_queued() {
        if let Some(r) = parse(&f) {
            heard = Some(r);
        }
    }
    if let Some((percent, charging)) = heard {
        return DriverOutcome::Live {
            percent,
            charging,
            mv: None,
            model: None,
        };
    }

    let ask_chs: Vec<&Channel> = [0x04u16, 0x03]
        .iter()
        .filter_map(|&u| {
            dev.channels
                .iter()
                .find(|c| c.page == 0xffc2 && c.usage == u)
        })
        .collect();
    let mut long_req = [0u8; 65];
    long_req[1] = 0x0e;
    long_req[2] = 0x50;
    let short_req = [0x0e, 0x50];
    let reqs: [&[u8]; 2] = [&long_req, &short_req];
    for req in reqs {
        let mut wrote = false;
        for ch in &ask_chs {
            let res = if ch.path == listen_ch.path {
                in_h.write_report(req, 150)
            } else if let Ok(h) = HidHandle::open_rw(ch) {
                h.write_report(req, 150)
            } else {
                Err(HidError::Refused)
            };
            if res.is_ok() {
                wrote = true;
                break;
            }
        }
        if !wrote {
            continue;
        }
        let dl = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < dl {
            if let Ok(f) = in_h.read_report(100)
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
    }
    DriverOutcome::Offline
}
