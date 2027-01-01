//! Standard HID Power / Battery Strength fallback (`Usage Page 0x06 / Usage 0x20`,
//! `Usage Page 0x85 / Usage 0x66` RemainingCapacity, `Usage 0x44` Charging).
//! Inspects real HID report descriptors via `HidD_GetPreparsedData` + `HidP_GetValueCaps`;
//! never lists purely wired devices that don't declare battery value usages.
use super::DriverOutcome;
use crate::devices::catalog::{Channel, HidHandle, LogicalDevice};
use std::ptr::null_mut;
use windows_sys::Win32::Devices::HumanInterfaceDevice::*;

const PAGE_GENERIC_DEVICE: u16 = 0x06;
const USAGE_BATTERY_STRENGTH: u16 = 0x20;
const PAGE_BATTERY_SYSTEM: u16 = 0x85;
const USAGE_REMAINING_CAPACITY: u16 = 0x66;
const USAGE_CHARGING: u16 = 0x44;

struct BatteryCap {
    report_id: u8,
    page: u16,
    usage: u16,
    logical_min: i32,
    logical_max: i32,
    is_feature: bool,
    report_len: usize,
}

fn find_battery_caps(ch: &Channel) -> Vec<BatteryCap> {
    let Ok(h) = HidHandle::open_meta(ch) else {
        return Vec::new();
    };
    let mut preparsed = 0isize;
    if unsafe { !HidD_GetPreparsedData(h.raw_handle(), &mut preparsed) } || preparsed == 0 {
        return Vec::new();
    }
    let mut caps = HIDP_CAPS::default();
    let mut out = Vec::new();
    if unsafe { HidP_GetCaps(preparsed, &mut caps) } == HIDP_STATUS_SUCCESS {
        let mut scan =
            |rtype: HIDP_REPORT_TYPE, count: u16, is_feature: bool, report_len: usize| {
                if count == 0 || report_len == 0 {
                    return;
                }
                let mut len = count;
                let mut vcaps = vec![HIDP_VALUE_CAPS::default(); usize::from(count)];
                if unsafe { HidP_GetValueCaps(rtype, vcaps.as_mut_ptr(), &mut len, preparsed) }
                    != HIDP_STATUS_SUCCESS
                {
                    return;
                }
                for vc in &vcaps[..usize::from(len)] {
                    if vc.IsRange {
                        continue;
                    }
                    let usage = unsafe { vc.Anonymous.NotRange.Usage };
                    let is_level = (vc.UsagePage == PAGE_GENERIC_DEVICE
                        && usage == USAGE_BATTERY_STRENGTH)
                        || (vc.UsagePage == PAGE_BATTERY_SYSTEM
                            && usage == USAGE_REMAINING_CAPACITY);
                    let is_chg = vc.UsagePage == PAGE_BATTERY_SYSTEM && usage == USAGE_CHARGING;
                    if is_level || is_chg {
                        out.push(BatteryCap {
                            report_id: vc.ReportID,
                            page: vc.UsagePage,
                            usage,
                            logical_min: vc.LogicalMin,
                            logical_max: vc.LogicalMax,
                            is_feature,
                            report_len,
                        });
                    }
                }
            };
        scan(
            HidP_Input,
            caps.NumberInputValueCaps,
            false,
            usize::from(caps.InputReportByteLength),
        );
        scan(
            HidP_Feature,
            caps.NumberFeatureValueCaps,
            true,
            usize::from(caps.FeatureReportByteLength),
        );
    }
    unsafe {
        let _ = HidD_FreePreparsedData(preparsed);
    }
    out
}

pub fn matches(dev: &LogicalDevice) -> bool {
    dev.channels.iter().any(|ch| {
        find_battery_caps(ch).iter().any(|c| {
            (c.page == PAGE_GENERIC_DEVICE && c.usage == USAGE_BATTERY_STRENGTH)
                || (c.page == PAGE_BATTERY_SYSTEM && c.usage == USAGE_REMAINING_CAPACITY)
        })
    })
}

pub fn read(dev: &LogicalDevice) -> DriverOutcome {
    for ch in &dev.channels {
        let caps = find_battery_caps(ch);
        let Some(level_cap) = caps.iter().find(|c| {
            (c.page == PAGE_GENERIC_DEVICE && c.usage == USAGE_BATTERY_STRENGTH)
                || (c.page == PAGE_BATTERY_SYSTEM && c.usage == USAGE_REMAINING_CAPACITY)
        }) else {
            continue;
        };
        let Ok(h) = HidHandle::open_feature(ch) else {
            continue;
        };
        let mut preparsed = 0isize;
        if unsafe { !HidD_GetPreparsedData(h.raw_handle(), &mut preparsed) } || preparsed == 0 {
            continue;
        }
        let report = if level_cap.is_feature {
            h.get_feature(level_cap.report_id, level_cap.report_len, 250)
        } else {
            h.get_input_report(level_cap.report_id, level_cap.report_len)
        };
        let mut outcome = None;
        if let Ok(mut buf) = report
            && !buf.is_empty()
        {
            let rtype = if level_cap.is_feature {
                HidP_Feature
            } else {
                HidP_Input
            };
            let mut raw_val = 0u32;
            let st = unsafe {
                HidP_GetUsageValue(
                    rtype,
                    level_cap.page,
                    0,
                    level_cap.usage,
                    &mut raw_val,
                    preparsed,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                )
            };
            if st == HIDP_STATUS_SUCCESS {
                let lo = level_cap.logical_min.max(0) as u32;
                let hi = if level_cap.logical_max > level_cap.logical_min {
                    level_cap.logical_max as u32
                } else {
                    100
                };
                if raw_val >= lo && raw_val <= hi && raw_val > 0 {
                    let percent = if hi == 100 && lo == 0 {
                        raw_val as u8
                    } else if hi > lo {
                        (((raw_val - lo) as f32 * 100.0) / ((hi - lo) as f32))
                            .round()
                            .clamp(1.0, 100.0) as u8
                    } else {
                        0
                    };
                    let mut charging = false;
                    if let Some(chg_cap) = caps.iter().find(|c| {
                        c.page == PAGE_BATTERY_SYSTEM
                            && c.usage == USAGE_CHARGING
                            && c.report_id == level_cap.report_id
                            && c.is_feature == level_cap.is_feature
                    }) {
                        let mut cval = 0u32;
                        if unsafe {
                            HidP_GetUsageValue(
                                rtype,
                                chg_cap.page,
                                0,
                                chg_cap.usage,
                                &mut cval,
                                preparsed,
                                buf.as_mut_ptr().cast(),
                                buf.len() as u32,
                            )
                        } == HIDP_STATUS_SUCCESS
                        {
                            charging = cval != 0;
                        }
                    }
                    if (1..=100).contains(&percent) {
                        outcome = Some(DriverOutcome::Live {
                            percent,
                            charging,
                            mv: None,
                            model: None,
                        });
                    }
                }
            }
        }
        unsafe {
            let _ = HidD_FreePreparsedData(preparsed);
            let _ = null_mut::<u8>();
        }
        if let Some(out) = outcome {
            return out;
        }
    }
    DriverOutcome::Offline
}
