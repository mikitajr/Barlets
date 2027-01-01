//! Compx / VXE / ATK / Kysona / Pulsar / Scyrox / Dareu / Redragon wireless & cable mouse protocol.
//! Derived from Battery Hub `kysona.js` (MIT) and Linux `hid-kysona.c` / `hid-pulsar.c`.
use super::{DriverOutcome, DriverState, compx_kb, tabled};
use crate::devices::catalog::{Channel, HidError, HidHandle, LogicalDevice};
use std::{
    thread,
    time::{Duration, Instant},
};

const USAGE_PAGE_COMMAND: u16 = 0xff02;
pub const BATTERY_REQUEST: [u8; 17] = [0x08, 0x04, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x49];
pub const STATUS_REQUEST: [u8; 17] = [0x08, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x4a];
const FRAME_LEN: usize = 17;
const OFF_ANSWERS: u8 = 2;

const VGN: u16 = 0x391d;
const VGN_COMPX_PIDS: &[u16] = &[
    0x1005, 0x1a05, 0x101d, 0x1a1a, 0x1032, 0x102d, 0x1034, 0x1a2f, 0x1035, 0x1a30, 0x1036, 0x1a31,
    0x1038, 0x1a32, 0x1039, 0x1a33,
];

const PULSAR: u16 = 0x3710;
const VOLTAGE_LEVEL_IDS: &[(u16, u16)] = &[
    (0x3554, 0xf54c),
    (0x3554, 0xf54f),
    (0x3554, 0xf54d),
    (0x3554, 0xf517),
    (0x3554, 0xf5f4),
    (0x3554, 0xf5f7),
    (0x3554, 0xf515),
    (0x3554, 0xf5f6),
];

const PULSAR_MV: [u16; 21] = [
    3050, 3420, 3480, 3540, 3600, 3660, 3720, 3760, 3800, 3840, 3880, 3920, 3940, 3960, 3980, 4000,
    4020, 4040, 4060, 4080, 4110,
];

const TENTHS_PIDS: &[u16] = &[0xfa3f, 0xfa07, 0xfa08, 0xfa4a, 0xfa55, 0xfa56];

const OTHER_BRANDS: &[(u16, u16)] = &[
    (0x046a, 0x0330),
    (0x046a, 0x0332),
    (0x3662, 0x2012),
    (0x3662, 0x2011),
    (0x3710, 0x5406),
    (0x3710, 0x3414),
    (0x3710, 0x3510),
    (0x3710, 0x3527),
    (0x3710, 0x5504),
    (0x3710, 0x7507),
    (0x33e4, 0x3854),
    (0x3367, 0x1961),
    (0x3367, 0x1960),
    (0x3367, 0x1962),
    (0x14a5, 0xc009),
    (0x14a5, 0xc010),
    (0x35bb, 0xd3fb),
    (0x1b1c, 0x2b2a),
    (0x1b1c, 0x2b34),
    (0x1b1c, 0x2b35),
    (0x1b1c, 0x2b28),
    (0x1b1c, 0x2b29),
    (0x1b1c, 0x2b25),
    (0x3770, 0x0200),
    (0x3770, 0x0100),
    (0x3299, 0x00a7),
    (0x3299, 0x00a6),
];

const PULSAR_MORE: &[u16] = &[
    0x5501, 0x5502, 0x5503, 0x5407, 0x5601, 0x5603, 0x3415, 0x3501, 0x3502, 0x3503, 0x3504, 0x3505,
    0x3506, 0x3507, 0x3508, 0x3509, 0x3511, 0x3512, 0x3513, 0x3514, 0x3515, 0x3516, 0x3517, 0x3518,
    0x3519, 0x3520, 0x3521, 0x3522, 0x3523, 0x3524, 0x3525, 0x3526, 0x3528, 0x3529, 0x3601, 0x3603,
    0x3604, 0x3605, 0x3606, 0x3607, 0x3608, 0x3609, 0x3610, 0x3611, 0x3612, 0x3613, 0x3614, 0x3615,
    0x3618, 0x3619, 0x7501, 0x7502, 0x7503, 0x7504, 0x7505, 0x7506, 0x7508, 0x7509, 0x7510, 0x7601,
    0x7602, 0x7603, 0x7604, 0x7605, 0x9502, 0x9503, 0x9601,
];
const GWOLVES_MORE: &[u16] = &[
    0x3850, 0x2791, 0x5391, 0x3591, 0x5618, 0x5619, 0x5418, 0x5419, 0x5219, 0x4718, 0x4719, 0x3619,
    0x3519, 0x1619, 0x2719, 0x2619, 0x4219, 0x2119, 0x1719, 0x9929,
];
const DAREU_MORE: &[u16] = &[
    0x1074, 0x1084, 0x1108, 0x1107, 0x1114, 0x1115, 0x1112, 0x1117, 0x1118, 0x1283, 0x1135, 0x1134,
    0x1136, 0x1154, 0x1153, 0x1185, 0x1196, 0x1217, 0x1156, 0x1155, 0x1165, 0x1168, 0x1181, 0x1182,
    0x1163, 0x1298, 0x1305, 0x1319, 0x1335, 0x1175, 0x1174, 0x1193, 0x1244, 0x1271, 0x1219, 0x1218,
    0x1220, 0x1233, 0x1235, 0x1287, 0x1304, 0x1328, 0x1227, 0x1226, 0x1238, 0x1237, 0x1295, 0x1316,
    0x1337, 0x1246, 0x1245, 0x1259, 0x1284, 0x1286, 0x1302, 0x1303, 0x1329, 0x1257, 0x1250, 0x1258,
    0x1289, 0x1261, 0x1260, 0x1264, 0x1265, 0x1299, 0x1330, 0x1334, 0x1288, 0x1301, 0x1333, 0x1332,
    0x1090,
];
const HATOR_MORE: &[u16] = &[
    0x3308, 0x3307, 0x3319, 0x3318, 0x3322, 0x3321, 0x0cf0, 0x0cef, 0x3331, 0x3330, 0x3328, 0x3327,
    0x3608, 0x3607, 0x3901, 0x3900, 0x3904, 0x3903, 0x3907, 0x3906, 0x3930, 0x3929, 0x0cec, 0x0ceb,
];
const HECATE_MORE: &[u16] = &[
    0xd3fc, 0xd018, 0xd013, 0xd012, 0xd017, 0xd016, 0xd011, 0xd010, 0xd3fa, 0xd3fd,
];

fn is_other_brand(vid: u16, pid: u16) -> bool {
    OTHER_BRANDS.contains(&(vid, pid))
        || (vid == PULSAR && PULSAR_MORE.contains(&pid))
        || (vid == 0x33e4 && GWOLVES_MORE.contains(&pid))
        || (vid == 0x260d && DAREU_MORE.contains(&pid))
        || (vid == 0x379a && HATOR_MORE.contains(&pid))
        || (vid == 0x35bb && HECATE_MORE.contains(&pid))
}

pub fn is_candidate_vid(vid: u16) -> bool {
    matches!(
        vid,
        0x3554
            | 0x373b
            | 0x25a7
            | 0x260d
            | 0x379a
            | 0x391d
            | 0x3710
            | 0x33e4
            | 0x3367
            | 0x14a5
            | 0x35bb
            | 0x046a
            | 0x3662
            | 0x1b1c
            | 0x3770
            | 0x3299
    )
}

fn has_compx_layout(dev: &LogicalDevice) -> bool {
    !dev.channels.iter().any(|c| c.page == 0xffb1)
        && dev.channels.iter().any(|c| {
            c.page == 0xff02
                && c.usage == 0x0002
                && ((c.in_len == 17 && c.out_len == 17)
                    || dev.has_collection(0xff04, 0x0002)
                    || dev.has_collection(0xff06, 0x0002))
        })
}

fn answer_channel(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels.iter().find(|c| c.page == 0xff01)
}

pub fn matches(dev: &LogicalDevice) -> bool {
    if compx_kb::matches(dev) || tabled::find_entry(dev).is_some() {
        return false;
    }
    if dev.vid == VGN {
        return VGN_COMPX_PIDS.contains(&dev.pid) && dev.has_collection(0xff02, 0x0002);
    }
    if is_other_brand(dev.vid, dev.pid) {
        return dev.has_collection(0xff02, 0x0002);
    }
    if dev.vid == 0x3554 {
        return dev.find_channel(USAGE_PAGE_COMMAND, None).is_some();
    }
    if matches!(dev.vid, 0x373b | 0x25a7 | 0x260d | 0x379a) && has_compx_layout(dev) {
        return true;
    }
    dev.vid == 0x25a7 && dev.has_collection(0xff02, 0x0002) && answer_channel(dev).is_some()
}

pub fn pulsar_level(mv: u16, charging: bool) -> Option<u8> {
    if mv == 0 {
        return None;
    }
    let Some(step) = PULSAR_MV.iter().position(|&top| mv < top) else {
        return Some(if charging { 99 } else { 100 });
    };
    if step == 0 {
        return None;
    }
    let low = PULSAR_MV[step - 1];
    let mut level =
        f32::from(mv - low) / (f32::from(PULSAR_MV[step] - low) / 5.0) + 5.0 * (step - 1) as f32;
    if level == 0.0 || level == 15.0 {
        level += 1.0;
    }
    let rounded = level.round() as u8;
    (rounded > 0).then_some(rounded.min(100))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CompxFrame {
    pub percent: u8,
    pub charging: bool,
    pub wired: bool,
    pub mv: Option<u16>,
}

pub fn parse_frame(f: &[u8], tenths: bool, two_charges: bool) -> Option<CompxFrame> {
    if f.len() < 8 || f[1] != 0x04 {
        return None;
    }
    if f[0] == 0x08 {
        let mut cap = f[6];
        if !(1..=100).contains(&cap) {
            return None;
        }
        if tenths && cap <= 10 {
            cap *= 10;
        }
        let wired = f[7] == 1 || (two_charges && f[7] == 2);
        let charging = cap < 100 && wired;
        let mv = (f.len() >= 10)
            .then(|| u16::from_be_bytes([f[8], f[9]]))
            .filter(|&v| (2500..=4500).contains(&v));
        return Some(CompxFrame {
            percent: cap,
            charging,
            wired,
            mv,
        });
    }
    if f[0] == 0x09 {
        let mut cap = f[6] & 0x7f;
        if (tenths || f[5] == 0x01 || f[4] == 0x0a) && cap <= 10 {
            cap *= 10;
        }
        if !(1..=100).contains(&cap) {
            return None;
        }
        let wired = f[7] != 0 || (f[6] & 0x80) != 0;
        let charging = cap < 100 && wired;
        return Some(CompxFrame {
            percent: cap,
            charging,
            wired,
            mv: None,
        });
    }
    None
}

pub fn parse_status(f: &[u8]) -> Option<bool> {
    if f.len() < FRAME_LEN || (f[0] != 0x08 && f[0] != 0x09) || f[1] != 0x03 || f[6] > 1 {
        return None;
    }
    let sum = f[..FRAME_LEN - 1]
        .iter()
        .fold(0u8, |a, &b| a.wrapping_add(b));
    if 0x55u8.wrapping_sub(sum) != f[FRAME_LEN - 1] {
        return None;
    }
    Some(f[6] == 1)
}

fn uses_voltage(dev: &LogicalDevice) -> bool {
    dev.vid == PULSAR || VOLTAGE_LEVEL_IDS.contains(&(dev.vid, dev.pid))
}

fn apply_voltage(dev: &LogicalDevice, mut r: CompxFrame, state: &mut DriverState) -> DriverOutcome {
    if r.wired {
        state.cable_powered.insert(dev.id.clone());
    } else {
        state.cable_powered.remove(&dev.id);
    }
    if uses_voltage(dev)
        && let Some(mv) = r.mv
        && let Some(lvl) = pulsar_level(mv, r.charging)
    {
        r.percent = lvl;
    }
    DriverOutcome::Live {
        percent: r.percent,
        charging: r.charging,
        mv: None, // Compx reports direct percent (no ≈ prefix needed)
        model: None,
    }
}

fn read_by_input(ch: &Channel, tenths: bool, two_charges: bool) -> Result<CompxFrame, ReadFail> {
    let h = HidHandle::open_rw(ch).map_err(|_| ReadFail::Io)?;
    if h.in_len == 0 {
        return Err(ReadFail::NoInput);
    }
    let _ = h.drain_queued();
    let deadline = Instant::now() + Duration::from_millis(1200);
    let mut next_poke = Instant::now();
    let mut pokes = 0u8;
    let mut connected: Option<bool> = None;
    let mut off_in_a_row = 0u8;
    while Instant::now() < deadline {
        if Instant::now() >= next_poke {
            let send_battery = connected == Some(true) || (connected.is_none() && pokes % 2 == 1);
            let req = if send_battery {
                &BATTERY_REQUEST
            } else {
                &STATUS_REQUEST
            };
            if h.write_report(req, 200).is_err() {
                return Err(ReadFail::Io);
            }
            if connected == Some(true) {
                // Next retry re-checks link status in case the mouse just went to sleep.
                connected = None;
            }
            pokes = pokes.wrapping_add(1);
            next_poke = Instant::now() + Duration::from_millis(300);
        }
        match h.read_report(80) {
            Ok(frame) if !frame.is_empty() => {
                if let Some(r) = parse_frame(&frame, tenths, two_charges) {
                    return Ok(r);
                }
                match parse_status(&frame) {
                    Some(true) => {
                        if connected != Some(true) {
                            next_poke = Instant::now();
                        }
                        connected = Some(true);
                        off_in_a_row = 0;
                    }
                    Some(false) => {
                        connected = Some(false);
                        off_in_a_row += 1;
                        if off_in_a_row >= OFF_ANSWERS {
                            return Err(ReadFail::Asleep);
                        }
                    }
                    None => {}
                }
            }
            Ok(_) | Err(HidError::Timeout) => continue,
            Err(HidError::ReadUnsupported) => return Err(ReadFail::NoInput),
            Err(_) => return Err(ReadFail::Io),
        }
    }
    Err(ReadFail::Timeout)
}

fn read_split(
    cmd_ch: &Channel,
    ans_ch: &Channel,
    tenths: bool,
    two_charges: bool,
) -> Result<CompxFrame, ReadFail> {
    let out = HidHandle::open_feature(cmd_ch).map_err(|_| ReadFail::Io)?;
    let inp = HidHandle::open_rw(ans_ch)
        .or_else(|_| HidHandle::open_ro(ans_ch))
        .map_err(|_| ReadFail::Io)?;
    let _ = inp.drain_queued();
    let mut by_write = false;
    let send = |req: &[u8], by_w: &mut bool| -> Result<(), HidError> {
        if !*by_w {
            if out.set_feature(req, 200).is_ok() {
                return Ok(());
            }
            *by_w = true;
        }
        out.write_report(req, 200)
    };
    let deadline = Instant::now() + Duration::from_millis(1200);
    let mut next_poke = Instant::now();
    let mut connected: Option<bool> = None;
    let mut off_in_a_row = 0u8;
    while Instant::now() < deadline {
        if Instant::now() >= next_poke {
            let _ = send(&STATUS_REQUEST, &mut by_write);
            if connected != Some(false) {
                let _ = send(&BATTERY_REQUEST, &mut by_write);
            }
            next_poke = Instant::now() + Duration::from_millis(350);
        }
        match inp.read_report(80) {
            Ok(frame) if !frame.is_empty() => {
                if let Some(r) = parse_frame(&frame, tenths, two_charges) {
                    return Ok(r);
                }
                match parse_status(&frame) {
                    Some(true) => {
                        connected = Some(true);
                        off_in_a_row = 0;
                    }
                    Some(false) => {
                        connected = Some(false);
                        off_in_a_row += 1;
                        if off_in_a_row >= OFF_ANSWERS {
                            return Err(ReadFail::Asleep);
                        }
                    }
                    None => {}
                }
            }
            Ok(_) | Err(HidError::Timeout) => continue,
            Err(_) => return Err(ReadFail::Io),
        }
    }
    Err(ReadFail::Timeout)
}

fn ask_feature(h: &HidHandle, req: &[u8; 17]) -> Result<Vec<u8>, ReadFail> {
    h.set_feature(req, 200).map_err(|_| ReadFail::Io)?;
    for _ in 0..4 {
        thread::sleep(Duration::from_millis(80));
        if let Ok(ans) = h.get_feature(req[0], FRAME_LEN, 200)
            && !(ans.len() >= req.len() && ans[..req.len()] == req[..])
        {
            return Ok(ans);
        }
    }
    Ok(Vec::new())
}

fn read_by_feature(ch: &Channel, tenths: bool, two_charges: bool) -> Result<CompxFrame, ReadFail> {
    let h = HidHandle::open_feature(ch).map_err(|_| ReadFail::Io)?;
    let deadline = Instant::now() + Duration::from_millis(1200);
    let mut off_in_a_row = 0u8;
    while Instant::now() < deadline {
        let st_frame = ask_feature(&h, &STATUS_REQUEST)?;
        if parse_status(&st_frame) == Some(false) {
            off_in_a_row += 1;
            if off_in_a_row >= OFF_ANSWERS {
                return Err(ReadFail::Asleep);
            }
        } else {
            off_in_a_row = 0;
            let bat_frame = ask_feature(&h, &BATTERY_REQUEST)?;
            if let Some(r) = parse_frame(&bat_frame, tenths, two_charges) {
                return Ok(r);
            }
        }
        thread::sleep(Duration::from_millis(120));
    }
    Err(ReadFail::Timeout)
}

enum ReadFail {
    Asleep,
    NoInput,
    Timeout,
    Io,
}

pub fn read_mouse(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let main = dev.find_channel(USAGE_PAGE_COMMAND, None);
    let Some(main_ch) = main else {
        return DriverOutcome::Unsupported;
    };
    let mut channels = vec![main_ch];
    for c in &dev.channels {
        if c.path != main_ch.path && c.page >= 0xff00 {
            channels.push(c);
        }
    }
    let answers = answer_channel(dev);
    let tenths = TENTHS_PIDS.contains(&dev.pid);
    let two_charges = dev.vid == 0x260d || dev.vid == 0x1b1c;
    let mut saw_timeout = false;

    for (idx, ch) in channels.iter().enumerate() {
        let ans = if idx == 0 { answers } else { None };
        let res = if let Some(a) = ans
            && state.compx_split.contains(&ch.path)
        {
            read_split(ch, a, tenths, two_charges)
        } else if state.compx_feature_only.contains(&ch.path) {
            read_by_feature(ch, tenths, two_charges)
        } else {
            match read_by_input(ch, tenths, two_charges) {
                Ok(r) => Ok(r),
                Err(ReadFail::NoInput | ReadFail::Io) => {
                    if let Some(a) = ans {
                        match read_split(ch, a, tenths, two_charges) {
                            Ok(r) => {
                                state.compx_split.insert(ch.path.clone());
                                Ok(r)
                            }
                            Err(ReadFail::Asleep) => Err(ReadFail::Asleep),
                            Err(_) => {
                                let fr = read_by_feature(ch, tenths, two_charges);
                                if fr.is_ok() {
                                    state.compx_feature_only.insert(ch.path.clone());
                                }
                                fr
                            }
                        }
                    } else {
                        let fr = read_by_feature(ch, tenths, two_charges);
                        if fr.is_ok() {
                            state.compx_feature_only.insert(ch.path.clone());
                        }
                        fr
                    }
                }
                Err(other) => Err(other),
            }
        };
        match res {
            Ok(r) => return apply_voltage(dev, r, state),
            Err(ReadFail::Asleep) => return DriverOutcome::Asleep,
            Err(ReadFail::Timeout) => saw_timeout = true,
            Err(ReadFail::NoInput | ReadFail::Io) => {}
        }
    }
    if saw_timeout {
        DriverOutcome::Offline
    } else {
        DriverOutcome::Error
    }
}

pub fn read(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    if compx_kb::matches(dev) {
        return compx_kb::read(dev, state);
    }
    read_mouse(dev, state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_ch(page: u16, usage: u16, in_len: u16, out_len: u16) -> Channel {
        Channel {
            path: Vec::new(),
            path_str: String::new(),
            page,
            usage,
            interface: Some(1),
            in_len,
            out_len,
            feat_len: 0,
        }
    }

    #[test]
    fn atk_usb_cable_ff02_ff06_matches_and_nearlink_ffb1_does_not() {
        let mut dev = LogicalDevice {
            id: "373b:11f2:".into(),
            vid: 0x373b,
            pid: 0x11f2,
            product: "ATK A9 ULTRA MAX 2.0".into(),
            manufacturer: String::new(),
            serial: String::new(),
            bus_desc: String::new(),
            container: None,
            container_key: None,
            is_bluetooth: false,
            channels: vec![
                mk_ch(0xff02, 0x0002, 17, 17),
                mk_ch(0xff06, 0x0002, 49, 49),
                mk_ch(0xff05, 0x0000, 8, 0),
                mk_ch(0xff03, 0x0000, 8, 0),
            ],
            receiver_slot: None,
            expanded_parent: false,
        };
        assert!(matches(&dev));
        dev.channels.push(mk_ch(0xffb1, 0x0001, 64, 64));
        assert!(!matches(&dev));
    }

    #[test]
    fn parses_real_atk_full_on_cable_reply_with_wired_power_flag() {
        let frame = [
            0x08, 0x04, 0x00, 0x00, 0x00, 0x02, 0x64, 0x01, 0x11, 0x0f, 0, 0, 0, 0, 0, 0, 0xc2,
        ];
        let parsed = parse_frame(&frame, false, false).unwrap();
        assert_eq!(parsed.percent, 100);
        assert!(!parsed.charging);
        assert!(parsed.wired);
        assert_eq!(parsed.mv, Some(4367));
    }
}
