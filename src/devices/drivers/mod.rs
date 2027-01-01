//! Universal multi-vendor HID, PnP and XInput battery driver registry.
//! Derived in part from Battery Hub (MIT, https://github.com/battery-hub/battery-hub).
pub mod compx_kb;
pub mod compx_mouse;
pub mod controllers;
pub mod evision_sonix;
pub mod headsets;
pub mod hid_power;
pub mod hidpp;
pub mod mice;
pub mod razer;
pub mod razer_devices;
pub mod table_data;
pub mod table_parsers;
pub mod tabled;
pub mod xinput;

use crate::devices::{
    DeviceKind,
    catalog::{ListenerPool, LogicalDevice, RawHidEntry},
};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DriverId {
    Rainy75,
    HyperxCloudCore,
    CompxKb,
    Bytech8k,
    CompxMouse,
    MchoseHeadset,
    MchoseMouse,
    Sinowealth,
    Beken,
    Bitmouse,
    Yjx,
    Cherry,
    Akko,
    Rapoo,
    GloriousV2,
    Rawm,
    Gearhub,
    Bytech,
    MsiGm41,
    Bloody,
    Darmoshark,
    CosmicByte,
    Zowie,
    TurtleBeach,
    CorsairNxp,
    AtkHoltek,
    RogOmni,
    Hs6209,
    Tabled,
    Audeze,
    BarracudaX,
    LogitechF2,
    LogitechG435,
    HyperxInstantPair,
    Pulse3d,
    Razer,
    Inzone,
    Playstation,
    Nintendo,
    Controllers,
    Elecom,
    Hidpp,
    HidPower,
}

impl DriverId {
    pub fn same_driver_on_cable(self) -> bool {
        matches!(
            self,
            Self::CompxMouse
                | Self::CompxKb
                | Self::MchoseMouse
                | Self::Sinowealth
                | Self::Beken
                | Self::Bitmouse
                | Self::Yjx
                | Self::Akko
                | Self::Cherry
                | Self::Rapoo
                | Self::GloriousV2
                | Self::Gearhub
                | Self::Bytech
                | Self::Bloody
                | Self::AtkHoltek
                | Self::Controllers
        )
    }

    pub fn family_prefix(self) -> &'static str {
        match self {
            Self::CompxMouse => "kysona",
            Self::CompxKb => "compx",
            Self::MchoseMouse => "mchose-mouse",
            Self::Sinowealth => "sinowealth",
            Self::Beken => "beken",
            Self::Bitmouse => "bitmouse",
            Self::Yjx => "yjx",
            Self::Akko => "akko",
            Self::Cherry => "cherry",
            Self::Rapoo => "rapoo",
            Self::GloriousV2 => "glorious-v2",
            Self::Gearhub => "gearhub",
            Self::Bytech => "bytech",
            Self::Bloody => "bloody",
            Self::AtkHoltek => "atkHoltek",
            Self::Controllers => "controllers",
            _ => "other",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriverOutcome {
    Live {
        percent: u8,
        charging: bool,
        mv: Option<u16>,
        model: Option<String>,
    },
    /// Confirmed wireless peripheral plugged in over USB cable, reporting no live % over cable.
    UsbNoBattery {
        model: Option<String>,
    },
    /// Dongle / receiver is live, peripheral is turned off or out of range.
    Offline,
    /// Peripheral is asleep / idle.
    Asleep,
    /// Push-only peripheral hasn't sent its periodic report yet; keep handle open.
    Waiting,
    Unsupported,
    Error,
}

#[derive(Default)]
pub struct DriverState {
    pub listeners: ListenerPool,
    pub taken_report_id: HashMap<Vec<u16>, u8>,
    pub last_wake: HashMap<Vec<u16>, Instant>,
    pub compx_split: HashSet<Vec<u16>>,
    pub compx_feature_only: HashSet<Vec<u16>>,
    pub compx_mouse_receivers: HashSet<Vec<u16>>,
    pub hidpp_last_level: HashMap<String, u8>,
    pub razer_working: HashMap<String, Vec<u16>>,
    pub beken_last_read: HashMap<Vec<u16>, Instant>,
    pub yjx_f0_paths: HashSet<Vec<u16>>,
    pub cosmic_greeted: HashSet<Vec<u16>>,
    pub pulse3d_state: HashMap<Vec<u16>, headsets::Pulse3dState>,
    pub g435_quiet_until: HashMap<String, Instant>,
    pub dock_levels: HashMap<String, u8>,
    pub cable_powered: HashSet<String>,
}

/// Fast Stage-1 filter operating on raw `GetRawInputDeviceList` entries before opening any handle.
/// Returns true if the VID (or standard battery/gamepad/BT usage) could possibly belong to any
/// supported wireless peripheral. Never opens handles for unrelated USB hubs, touchscreens, or
/// non-battery wired devices.
pub(crate) fn is_candidate_raw(e: &RawHidEntry) -> bool {
    if e.vid == 0 {
        return false;
    }
    if e.is_bluetooth {
        return true;
    }
    // Standard HID Power / Battery Strength collections or gamepads (PlayStation / Switch / SInput / Luna)
    if matches!(e.page, 0x06 | 0x85) || (e.page == 0x01 && matches!(e.usage, 0x04 | 0x05)) {
        return true;
    }
    if tabled::is_candidate_vid(e.vid) {
        return true;
    }
    // Dedicated driver VIDs + companion / cable VIDs
    matches!(
        e.vid,
        0x046d // Logitech
            | 0x1532 // Razer
            | 0x373b // ATK / VXE / MADLIONS
            | 0x3554 // Compx / Kysona / AULA / VGN
            | 0x3710 // Pulsar
            | 0x391d // VGN
            | 0x320f // WOBKEY / EVision / Sonix
            | 0x0951 // HyperX (Kingston)
            | 0x03f0 // HyperX (HP)
            | 0x046a // CHERRY / Xtrfy
            | 0x3662 // Pwnage
            | 0x33e4 // G-Wolves
            | 0x3367 // Dareu
            | 0x14a5 // HATOR / Rongyuan
            | 0x35bb // Hecate
            | 0x1b1c // Corsair
            | 0x3770 // Waizowl
            | 0x3299 // Redragon
            | 0x258a // SinoWealth / Glorious / AULA / Royal Kludge
            | 0x373e // LAMZU / Attack Shark
            | 0x37b0 // LAMZU
            | 0x2023 // MCHOSE A5
            | 0x36a7 // WLmouse
            | 0x1d57 // Beken / Xenta
            | 0x3837 // MCHOSE
            | 0x5253 // MCHOSE Alt
            | 0x41e4 // MCHOSE G7 / A5 V2 / Compx
            | 0x0bda // Realtek (MCHOSE G3)
            | 0x1915 // RAWM Nordic
            | 0x24ae // Rapoo
            | 0xa8a4 | 0xa8a5 | 0xa8a6 | 0x249a // YJX
            | 0x3151 // YICHIP / GearHub
            | 0x0db0 // MSI
            | 0x145f // Trust
            | 0x25aa | 0x342d | 0x347a | 0x374a | 0x379a | 0x38a9 | 0x38ee | 0x39ab // GearHub / Akko / MonsGeek / Hator
            | 0x372e // BY Tech
            | 0x1956 // Bloody / A4Tech
            | 0x248a // Darmoshark / Cosmic Byte
            | 0x093a // PixArt / Glorious V2
            | 0x04a5 // BenQ ZOWIE
            | 0x1ea7 | 0x32c2 | 0x2b89 // HS6209
            | 0x056e // ELECOM
            | 0x0b05 // ASUS ROG
            | 0x3329 // Audeze
            | 0x413c // Alienware
            | 0x34f0 // Skullcandy
            | 0x10f5 // Turtle Beach
            | 0x054c // Sony PlayStation / INZONE / PULSE 3D
            | 0x12ba // Sony licensed Gold / Platinum
            | 0x9886 // ASTRO
            | 0x057e | 0x0e6f | 0x0f0d // Nintendo / PDP / HORI
            | 0x37d7 // Flydigi
            | 0x2dc8 // 8BitDo
            | 0x20bc // BEITONG
            | 0x17ef // Lenovo Legion Go
            | 0x28de // Valve Steam Controller
            | 0x0955 // NVIDIA SHIELD
            | 0x0171 // Amazon Luna
            | 0x3537 // GameSir
            | 0x2e8a | 0x38d2 // SInput
            | 0x31e3 // Wooting / Akko / EVision
            | 0x0c45 // Sonix / Akko
    )
}

/// Detects the matching battery driver in strict Battery Hub precedence, with Barlets' exact
/// WOBKEY Rainy 75 and HyperX Cloud Core Wireless rules preserved first and standard HID Power
/// checked as final fallback.
pub fn detect_driver(dev: &LogicalDevice) -> Option<DriverId> {
    if evision_sonix::matches_rainy75(dev) {
        return Some(DriverId::Rainy75);
    }
    if headsets::matches_hyperx_cloud_core(dev) {
        return Some(DriverId::HyperxCloudCore);
    }
    if compx_kb::matches(dev) {
        return Some(DriverId::CompxKb);
    }
    if evision_sonix::matches_bytech8k(dev) {
        return Some(DriverId::Bytech8k);
    }
    if compx_mouse::matches(dev) {
        return Some(DriverId::CompxMouse);
    }
    if headsets::matches_mchose_headset(dev) {
        return Some(DriverId::MchoseHeadset);
    }
    if mice::matches_mchose_mouse(dev) {
        return Some(DriverId::MchoseMouse);
    }
    if mice::matches_sinowealth(dev) {
        return Some(DriverId::Sinowealth);
    }
    if mice::matches_beken(dev) {
        return Some(DriverId::Beken);
    }
    if mice::matches_bitmouse(dev) {
        return Some(DriverId::Bitmouse);
    }
    if mice::matches_yjx(dev) {
        return Some(DriverId::Yjx);
    }
    if evision_sonix::matches_cherry(dev) {
        return Some(DriverId::Cherry);
    }
    if evision_sonix::matches_akko(dev) {
        return Some(DriverId::Akko);
    }
    if mice::matches_rapoo(dev) {
        return Some(DriverId::Rapoo);
    }
    if mice::matches_glorious_v2(dev) {
        return Some(DriverId::GloriousV2);
    }
    if mice::matches_rawm(dev) {
        return Some(DriverId::Rawm);
    }
    if mice::matches_gearhub(dev) {
        return Some(DriverId::Gearhub);
    }
    if mice::matches_bytech(dev) {
        return Some(DriverId::Bytech);
    }
    if mice::matches_msi_gm41(dev) {
        return Some(DriverId::MsiGm41);
    }
    if mice::matches_bloody(dev) {
        return Some(DriverId::Bloody);
    }
    if mice::matches_darmoshark(dev) {
        return Some(DriverId::Darmoshark);
    }
    if mice::matches_cosmic_byte(dev) {
        return Some(DriverId::CosmicByte);
    }
    if mice::matches_zowie(dev) {
        return Some(DriverId::Zowie);
    }
    if headsets::matches_turtle_beach(dev) {
        return Some(DriverId::TurtleBeach);
    }
    if headsets::matches_corsair_nxp(dev) {
        return Some(DriverId::CorsairNxp);
    }
    if mice::matches_atk_holtek(dev) {
        return Some(DriverId::AtkHoltek);
    }
    if headsets::matches_rog_omni(dev) {
        return Some(DriverId::RogOmni);
    }
    if mice::matches_hs6209(dev) {
        return Some(DriverId::Hs6209);
    }
    if tabled::matches(dev) {
        return Some(DriverId::Tabled);
    }
    if headsets::matches_audeze(dev) {
        return Some(DriverId::Audeze);
    }
    if razer::matches_barracuda_x(dev) {
        return Some(DriverId::BarracudaX);
    }
    if headsets::matches_logitech_f2(dev) {
        return Some(DriverId::LogitechF2);
    }
    if headsets::matches_logitech_g435(dev) {
        return Some(DriverId::LogitechG435);
    }
    if headsets::matches_hyperx_instant_pair(dev) {
        return Some(DriverId::HyperxInstantPair);
    }
    if headsets::matches_pulse3d(dev) {
        return Some(DriverId::Pulse3d);
    }
    if razer::matches_razer(dev) {
        return Some(DriverId::Razer);
    }
    if headsets::matches_inzone(dev) {
        return Some(DriverId::Inzone);
    }
    if controllers::matches_playstation(dev) {
        return Some(DriverId::Playstation);
    }
    if controllers::matches_nintendo(dev) {
        return Some(DriverId::Nintendo);
    }
    if controllers::matches_controllers(dev) {
        return Some(DriverId::Controllers);
    }
    if mice::matches_elecom(dev) {
        return Some(DriverId::Elecom);
    }
    if hidpp::matches(dev) {
        return Some(DriverId::Hidpp);
    }
    if hid_power::matches(dev) {
        return Some(DriverId::HidPower);
    }
    None
}

pub fn device_kind(driver: DriverId, dev: &LogicalDevice) -> DeviceKind {
    match driver {
        DriverId::Rainy75
        | DriverId::CompxKb
        | DriverId::Bytech8k
        | DriverId::Cherry
        | DriverId::CorsairNxp => DeviceKind::Keyboard,
        DriverId::HyperxCloudCore
        | DriverId::MchoseHeadset
        | DriverId::Audeze
        | DriverId::BarracudaX
        | DriverId::LogitechF2
        | DriverId::LogitechG435
        | DriverId::HyperxInstantPair
        | DriverId::Pulse3d
        | DriverId::Inzone => DeviceKind::Headset,
        DriverId::CompxMouse
        | DriverId::MchoseMouse
        | DriverId::Sinowealth
        | DriverId::Beken
        | DriverId::Bitmouse
        | DriverId::Yjx
        | DriverId::GloriousV2
        | DriverId::Rawm
        | DriverId::Bytech
        | DriverId::MsiGm41
        | DriverId::Bloody
        | DriverId::Darmoshark
        | DriverId::CosmicByte
        | DriverId::Zowie
        | DriverId::TurtleBeach
        | DriverId::AtkHoltek
        | DriverId::Hs6209
        | DriverId::Elecom => DeviceKind::Mouse,
        DriverId::Playstation | DriverId::Nintendo => DeviceKind::Controller,
        DriverId::Controllers => {
            if controllers::is_retro87_keyboard(dev) {
                DeviceKind::Keyboard
            } else {
                DeviceKind::Controller
            }
        }
        DriverId::Akko => evision_sonix::akko_kind(dev),
        DriverId::Rapoo => {
            if matches!(
                dev.pid,
                0x1905 | 0x1906 | 0x1907 | 0x1924 | 0x4805 | 0x4806 | 0x4807 | 0x4824
            ) {
                DeviceKind::Keyboard
            } else {
                DeviceKind::Mouse
            }
        }
        DriverId::Gearhub => {
            if mice::gearhub_is_keyboard(dev) {
                DeviceKind::Keyboard
            } else {
                DeviceKind::Mouse
            }
        }
        DriverId::RogOmni => {
            if dev.pid == 0x1d54 {
                DeviceKind::Keyboard
            } else {
                DeviceKind::Mouse
            }
        }
        DriverId::Razer => razer_devices::find(dev.pid)
            .map(|r| r.kind)
            .unwrap_or(DeviceKind::Mouse),
        DriverId::Hidpp => hidpp::kind_of(dev),
        DriverId::Tabled => tabled::find_entry(dev)
            .map(|e| e.kind)
            .unwrap_or_else(|| infer_kind_from_hid(dev)),
        DriverId::HidPower => infer_kind_from_hid(dev),
    }
}

fn infer_kind_from_hid(dev: &LogicalDevice) -> DeviceKind {
    let low = dev.display_product().to_ascii_lowercase();
    if low.contains("headset")
        || low.contains("headphone")
        || low.contains("earbud")
        || low.contains("audio")
    {
        return DeviceKind::Headset;
    }
    if low.contains("controller")
        || low.contains("gamepad")
        || low.contains("dualsense")
        || low.contains("dualshock")
        || low.contains("joy-con")
        || dev
            .channels
            .iter()
            .any(|c| c.page == 0x01 && matches!(c.usage, 0x04 | 0x05))
    {
        return DeviceKind::Controller;
    }
    if low.contains("keyboard")
        || (dev.has_collection(0x01, 0x06) && !dev.has_collection(0x01, 0x02))
    {
        return DeviceKind::Keyboard;
    }
    DeviceKind::Mouse
}

/// Optional cross-transport hardware identity (`logi:<unitId>` or `mac:<btAddr>`).
pub fn hardware_identity(driver: DriverId, dev: &LogicalDevice) -> Option<String> {
    match driver {
        DriverId::Hidpp => hidpp::identify(dev),
        DriverId::Playstation => controllers::identify_playstation(dev),
        _ => None,
    }
}

/// Executes a read-only battery probe for the matched driver.
pub fn read_device(
    driver: DriverId,
    dev: &LogicalDevice,
    state: &mut DriverState,
) -> DriverOutcome {
    match driver {
        DriverId::Rainy75 => evision_sonix::read_rainy75(dev),
        DriverId::HyperxCloudCore => headsets::read_hyperx_cloud_core(dev),
        DriverId::CompxKb => compx_kb::read(dev, state),
        DriverId::Bytech8k => evision_sonix::read_bytech8k(dev),
        DriverId::CompxMouse => compx_mouse::read(dev, state),
        DriverId::MchoseHeadset => headsets::read_mchose_headset(dev, state),
        DriverId::MchoseMouse => mice::read_mchose_mouse(dev),
        DriverId::Sinowealth => mice::read_sinowealth(dev),
        DriverId::Beken => mice::read_beken(dev, state),
        DriverId::Bitmouse => mice::read_bitmouse(dev),
        DriverId::Yjx => mice::read_yjx(dev, state),
        DriverId::Cherry => evision_sonix::read_cherry(dev),
        DriverId::Akko => evision_sonix::read_akko(dev),
        DriverId::Rapoo => mice::read_rapoo(dev, state),
        DriverId::GloriousV2 => mice::read_glorious_v2(dev, state),
        DriverId::Rawm => mice::read_rawm(dev),
        DriverId::Gearhub => mice::read_gearhub(dev),
        DriverId::Bytech => mice::read_bytech(dev),
        DriverId::MsiGm41 => mice::read_msi_gm41(dev, state),
        DriverId::Bloody => mice::read_bloody(dev),
        DriverId::Darmoshark => mice::read_darmoshark(dev),
        DriverId::CosmicByte => mice::read_cosmic_byte(dev, state),
        DriverId::Zowie => mice::read_zowie(dev),
        DriverId::TurtleBeach => headsets::read_turtle_beach(dev),
        DriverId::CorsairNxp => headsets::read_corsair_nxp(dev, state),
        DriverId::AtkHoltek => mice::read_atk_holtek(dev),
        DriverId::RogOmni => headsets::read_rog_omni(dev),
        DriverId::Hs6209 => mice::read_hs6209(dev),
        DriverId::Tabled => tabled::read(dev, state),
        DriverId::Audeze => headsets::read_audeze(dev),
        DriverId::BarracudaX => razer::read_barracuda_x(dev),
        DriverId::LogitechF2 => headsets::read_logitech_f2(dev, state),
        DriverId::LogitechG435 => headsets::read_logitech_g435(dev, state),
        DriverId::HyperxInstantPair => headsets::read_hyperx_instant_pair(dev),
        DriverId::Pulse3d => headsets::read_pulse3d(dev, state),
        DriverId::Razer => razer::read_razer(dev, state),
        DriverId::Inzone => headsets::read_inzone(dev),
        DriverId::Playstation => controllers::read_playstation(dev),
        DriverId::Nintendo => controllers::read_nintendo(dev),
        DriverId::Controllers => controllers::read_controllers(dev, state),
        DriverId::Elecom => mice::read_elecom(dev),
        DriverId::Hidpp => hidpp::read(dev, state),
        DriverId::HidPower => hid_power::read(dev),
    }
}
