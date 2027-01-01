//! Compx 20-byte report 0x13 keyboard receivers (AULA, MCHOSE, VGN, HATOR, Royal Kludge)
//! with native Win32 HidD_SetOutputReport control-transfer fallback (zero PowerShell!).
use super::{DriverOutcome, DriverState, compx_mouse};
use crate::devices::catalog::{Channel, HidError, HidHandle, LogicalDevice};
use std::{
    thread,
    time::{Duration, Instant},
};

const LENGTH: usize = 20;

const KNOWN_IDS: &[(u16, u16)] = &[
    (0x3554, 0xfa09),
    (0x41e4, 0x2001),
    (0x41e4, 0x2004),
    (0x3837, 0x201b),
    (0x391d, 0x2a01),
    (0x391d, 0x2a02),
    (0x258a, 0x027b),
    (0x258a, 0x024f),
    (0x258a, 0x027f),
    (0x258a, 0x0150),
    (0x258a, 0x0233),
    (0x258a, 0x01bb),
    (0x379a, 0xa006),
];

pub fn is_candidate_vid(vid: u16) -> bool {
    KNOWN_IDS.iter().any(|&(v, _)| v == vid)
}

fn channel_of(dev: &LogicalDevice) -> Option<&Channel> {
    dev.channels
        .iter()
        .find(|c| c.page == 0xff02 && (c.usage == 0 || c.usage == 2))
}

pub fn matches(dev: &LogicalDevice) -> bool {
    KNOWN_IDS.contains(&(dev.vid, dev.pid)) && channel_of(dev).is_some()
}

pub fn build_frame(command: u8, arg: u8) -> [u8; LENGTH] {
    let mut f = [0u8; LENGTH];
    f[0] = 0x13;
    f[1] = command;
    f[2] = arg;
    f[LENGTH - 1] = f[..LENGTH - 1].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompxKbFrame {
    Ack,
    Offline,
    Reading { percent: u8, charging: bool },
}

pub fn parse_frame(f: &[u8]) -> Option<CompxKbFrame> {
    if f.len() < LENGTH || f[0] != 0x13 {
        return None;
    }
    let sum = f[..LENGTH - 1].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    if sum != f[LENGTH - 1] {
        return None;
    }
    let (level, flags) = if (f[1] & 0x7f) == 0x4a && f[2] == 0x01 && f[3] == 0x00 && f[4] == 0x02 {
        (f[5], f[6])
    } else if f[1] == 0x0a && f[2] == 0x01 && f[4] == 0x04 && f[5] == 0x05 {
        (f[6], f[7])
    } else if f[1] == 0x0a && f[2] == 0x01 && f[4] == 0x04 && f[5] == 0x02 && f[6] == 0x00 {
        return Some(CompxKbFrame::Offline);
    } else if (f[1] & 0x7f) == 0x05 && f[2] == 0x01 && (f[4] & 0x0f) > 0 {
        return Some(CompxKbFrame::Ack);
    } else {
        return None;
    };
    if !(1..=100).contains(&level) {
        return None;
    }
    Some(CompxKbFrame::Reading {
        percent: level,
        charging: (flags & 0xf0) != 0 && (flags & 0x0f) == 0,
    })
}

pub fn read(dev: &LogicalDevice, state: &mut DriverState) -> DriverOutcome {
    let Some(ch) = channel_of(dev) else {
        return DriverOutcome::Unsupported;
    };
    if state.compx_mouse_receivers.contains(&ch.path) {
        let out = compx_mouse::read_mouse(dev, state);
        if !matches!(
            out,
            DriverOutcome::Live { .. } | DriverOutcome::Offline | DriverOutcome::Asleep
        ) {
            state.compx_mouse_receivers.remove(&ch.path);
        }
        return out;
    }
    let Ok(h) = HidHandle::open_rw(ch) else {
        return DriverOutcome::Error;
    };
    let _ = h.drain_queued();
    let requests = [
        build_frame(0x05, 0x01),
        build_frame(0x4a, 0x01),
        build_frame(0x4a, 0x00),
    ];
    let mut answered = false;

    // Pass 1: plain WriteFile
    let deadline = Instant::now() + Duration::from_millis(800);
    let mut next_poke = Instant::now();
    while Instant::now() < deadline {
        if Instant::now() >= next_poke {
            for r in &requests {
                let _ = h.write_report(r, 150);
            }
            next_poke = Instant::now() + Duration::from_millis(350);
        }
        match h.read_report(80) {
            Ok(frame) if !frame.is_empty() => match parse_frame(&frame) {
                Some(CompxKbFrame::Ack) => answered = true,
                Some(CompxKbFrame::Offline) => return DriverOutcome::Offline,
                Some(CompxKbFrame::Reading { percent, charging }) => {
                    return DriverOutcome::Live {
                        percent,
                        charging,
                        mv: None,
                        model: None,
                    };
                }
                None => {}
            },
            Ok(_) | Err(HidError::Timeout) => continue,
            Err(_) => break,
        }
    }

    // Pass 2: native Win32 HidD_SetOutputReport control transfer (zero PowerShell!)
    for r in &requests {
        let _ = h.set_output_report(r);
        thread::sleep(Duration::from_millis(45));
    }
    let ctrl_deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < ctrl_deadline {
        match h.read_report(80) {
            Ok(frame) if !frame.is_empty() => match parse_frame(&frame) {
                Some(CompxKbFrame::Ack) => answered = true,
                Some(CompxKbFrame::Offline) => return DriverOutcome::Offline,
                Some(CompxKbFrame::Reading { percent, charging }) => {
                    return DriverOutcome::Live {
                        percent,
                        charging,
                        mv: None,
                        model: None,
                    };
                }
                None => {}
            },
            Ok(_) | Err(HidError::Timeout) => continue,
            Err(_) => break,
        }
    }

    if answered {
        return DriverOutcome::Offline;
    }
    // 3554:fa09 also carries VXE/Compx mice speaking report 0x08.
    if dev.vid == 0x3554 {
        let out = compx_mouse::read_mouse(dev, state);
        if matches!(out, DriverOutcome::Live { .. }) {
            state.compx_mouse_receivers.insert(ch.path.clone());
        }
        return out;
    }
    DriverOutcome::Offline
}
