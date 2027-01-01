//! Typed parsers and dynamic request builders for all 531 declarative Battery Hub table entries.
//! Pure byte parsing with bounds checks and zero subprocesses.
#![allow(clippy::too_many_lines)]

use crate::devices::catalog::{from_voltage, scale_range};
use std::sync::atomic::{AtomicU8, AtomicU16, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogiCurve {
    G533,
    G535,
    G633,
    G733Afe,
    G733Ab5,
    G733B1f,
    GPro,
    ProXWireless,
}

impl LogiCurve {
    fn points(self) -> &'static [(u16, u8)] {
        match self {
            Self::G533 => &[
                (4200, 100),
                (3850, 50),
                (3790, 30),
                (3750, 20),
                (3680, 5),
                (3330, 0),
            ],
            Self::G535 => &[
                (4175, 100),
                (3817, 50),
                (3766, 30),
                (3730, 20),
                (3664, 5),
                (3310, 0),
            ],
            Self::G633 => &[
                (4100, 100),
                (3950, 80),
                (3850, 60),
                (3750, 40),
                (3650, 20),
                (3500, 10),
                (3450, 5),
                (3300, 0),
            ],
            Self::G733Afe => &[
                (3871, 100),
                (3850, 95),
                (3836, 90),
                (3825, 85),
                (3814, 80),
                (3805, 75),
                (3797, 70),
                (3790, 65),
                (3783, 60),
                (3777, 55),
                (3768, 50),
                (3755, 45),
                (3745, 40),
                (3736, 35),
                (3725, 30),
                (3709, 25),
                (3688, 20),
                (3683, 15),
                (3678, 10),
                (3626, 5),
                (3460, 0),
            ],
            Self::G733Ab5 => &[
                (4175, 100),
                (4127, 95),
                (4086, 90),
                (4054, 85),
                (4001, 80),
                (3968, 75),
                (3944, 70),
                (3914, 65),
                (3875, 60),
                (3840, 55),
                (3818, 50),
                (3800, 45),
                (3783, 40),
                (3771, 35),
                (3759, 30),
                (3744, 25),
                (3725, 20),
                (3695, 15),
                (3675, 10),
                (3630, 5),
                (3341, 0),
            ],
            Self::G733B1f => &[
                (4107, 100),
                (4063, 95),
                (4024, 90),
                (3978, 85),
                (3961, 80),
                (3934, 75),
                (3902, 70),
                (3860, 65),
                (3837, 60),
                (3819, 55),
                (3804, 50),
                (3791, 45),
                (3780, 40),
                (3769, 35),
                (3752, 30),
                (3734, 25),
                (3719, 20),
                (3693, 15),
                (3681, 10),
                (3640, 5),
                (3309, 0),
            ],
            Self::GPro => &[
                (4150, 100),
                (3830, 50),
                (3780, 30),
                (3740, 20),
                (3670, 5),
                (3320, 0),
            ],
            Self::ProXWireless => &[
                (4102, 100),
                (4046, 95),
                (3993, 90),
                (3950, 85),
                (3916, 80),
                (3877, 75),
                (3838, 70),
                (3809, 65),
                (3789, 60),
                (3772, 55),
                (3759, 50),
                (3747, 45),
                (3736, 40),
                (3722, 35),
                (3707, 30),
                (3687, 25),
                (3661, 20),
                (3644, 15),
                (3549, 10),
                (3427, 5),
                (3293, 0),
            ],
        }
    }
}

const CLOUD_FLIGHT_CURVE: &[(u16, u8)] = &[
    (3975, 100),
    (3900, 80),
    (3800, 50),
    (3700, 25),
    (3648, 8),
    (0, 0),
];
const STINGER_CORE_CURVE: &[(u16, u8)] = &[
    (4121, 100),
    (4042, 90),
    (3954, 80),
    (3905, 70),
    (3838, 60),
    (3785, 50),
    (3763, 40),
    (3738, 30),
    (3700, 20),
    (3651, 10),
    (3517, 0),
];
const STINGER_CORE_CHARGING_CURVE: &[(u16, u8)] = &[
    (4130, 100),
    (4090, 90),
    (4050, 80),
    (4000, 70),
    (3967, 60),
    (3946, 50),
    (3930, 40),
    (3916, 30),
    (3871, 20),
    (3831, 10),
    (3400, 0),
];
const LI_ION: &[(u16, u8)] = &[
    (4150, 100),
    (4000, 85),
    (3900, 70),
    (3800, 55),
    (3700, 35),
    (3600, 20),
    (3500, 8),
    (3320, 0),
];
const FINALMOUSE_CURVE: &[(u16, u8)] = &[
    (4380, 100),
    (4170, 75),
    (3880, 50),
    (3740, 25),
    (3660, 10),
    (3620, 5),
    (3000, 0),
];
const SYN_CURVE: &[(u16, u8)] = &[
    (4080, 100),
    (4040, 97),
    (4000, 92),
    (3960, 86),
    (3920, 78),
    (3900, 74),
    (3880, 70),
    (3840, 66),
    (3820, 63),
    (3800, 60),
    (3780, 53),
    (3760, 45),
    (3740, 34),
    (3720, 26),
    (3700, 20),
    (3680, 15),
    (3660, 11),
    (3640, 7),
    (3600, 3),
    (3500, 0),
];
const ZOWIE_CURVE: &[(u16, u8)] = &[
    (4200, 100),
    (4000, 75),
    (3890, 50),
    (3760, 25),
    (3680, 10),
    (3500, 0),
];
const GENESIS_STEPS: &[(u16, u8)] = &[
    (4200, 100),
    (4100, 90),
    (4000, 80),
    (3900, 70),
    (3800, 60),
    (3700, 50),
    (3500, 40),
    (3400, 30),
    (3200, 20),
];
const NOVA_DISCRETE: &[u16] = &[0x2202, 0x2206, 0x220a, 0x223a, 0x227a, 0x22a4];

#[derive(Clone, Copy, Debug)]
pub enum DynReq {
    IfNoCapSonix0,
    IfNoCapSonix24,
    Raw81,
    NuphyFunc,
    Qhw,
    CenturionBridge,
    CenturionCable,
    LogiProX2,
    IfNoCapKeychron1k,
    Yxt(u8),
    Delux,
    HyzenIfOnline,
    HyzenCheckOff,
    Astro3Fallback(bool),
}

#[derive(Clone, Debug, Default)]
pub struct StepCtx {
    pub capacity: Option<u8>,
    pub charging: Option<bool>,
    pub mv: Option<u16>,
    pub battery_idx: u8,
    pub nuphy_mode: u8,
    pub fm_charging: Option<bool>,
    pub hyzen_off: bool,
    pub docked: bool,
    pub buds: u8,
    pub first_tx: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepPart {
    Skip,
    Ack,
    Offline,
    NoLevel,
    Reading {
        capacity: Option<u8>,
        charging: Option<bool>,
        mv: Option<u16>,
    },
}

impl StepPart {
    fn cap(capacity: u8) -> Self {
        Self::Reading {
            capacity: Some(capacity.min(100)),
            charging: None,
            mv: None,
        }
    }
    fn both(capacity: u8, charging: bool) -> Self {
        Self::Reading {
            capacity: Some(capacity.min(100)),
            charging: Some(charging),
            mv: None,
        }
    }
    fn level_in(level: u8, charging: Option<bool>) -> Self {
        if (1..=100).contains(&level) {
            Self::Reading {
                capacity: Some(level),
                charging,
                mv: None,
            }
        } else {
            Self::Skip
        }
    }
    fn charging(c: bool) -> Self {
        Self::Reading {
            capacity: None,
            charging: Some(c),
            mv: None,
        }
    }
    fn with_mv(capacity: u8, charging: Option<bool>, mv: u16) -> Self {
        Self::Reading {
            capacity: Some(capacity.min(100)),
            charging,
            mv: Some(mv),
        }
    }
}

pub enum DynReqOut {
    Skip,
    Offline,
    Bytes(Vec<u8>),
}

fn pad(prefix: &[u8], len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len.max(prefix.len())];
    out[..prefix.len()].copy_from_slice(prefix);
    out
}

pub fn build_dyn_req(req: DynReq, ctx: &StepCtx) -> DynReqOut {
    match req {
        DynReq::IfNoCapSonix0 => {
            if ctx.capacity.is_some() {
                DynReqOut::Skip
            } else {
                DynReqOut::Bytes(vec![0x00, 0xaa, 0x10, 0x18, 0, 0, 0, 0, 0])
            }
        }
        DynReq::IfNoCapSonix24 => {
            if ctx.capacity.is_some() {
                DynReqOut::Skip
            } else {
                DynReqOut::Bytes(vec![0x00, 0xaa, 0x10, 0x18, 24, 0, 0, 1, 0])
            }
        }
        DynReq::Raw81 => raw81_request()
            .map(|mut p| {
                let mut v = Vec::with_capacity(p.len() + 1);
                v.push(0x00);
                v.append(&mut p);
                DynReqOut::Bytes(v)
            })
            .unwrap_or(DynReqOut::Skip),
        DynReq::NuphyFunc => {
            let off = u16::from(ctx.nuphy_mode) * 64 + 32;
            let lo = (off & 0xff) as u8;
            let hi = (off >> 8) as u8;
            let sum = 1u8.wrapping_add(lo).wrapping_add(hi);
            DynReqOut::Bytes(vec![0x00, 0x55, 0x05, 0x00, sum, 0x01, lo, hi, 0x00])
        }
        DynReq::Qhw => {
            static SEQ: AtomicU8 = AtomicU8::new(0);
            let s = SEQ.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            let mut f = vec![0x4d, 1, 3, 0, 4, 9, 0, s, 0];
            let xor = f[2..8].iter().fold(0u8, |a, &b| a ^ b);
            f[8] = xor;
            DynReqOut::Bytes(f)
        }
        DynReq::CenturionBridge => {
            if ctx.battery_idx == 0 {
                DynReqOut::Skip
            } else {
                DynReqOut::Bytes(pad(
                    &[
                        0x50,
                        0x23,
                        0x08,
                        0x00,
                        0x03,
                        0x1a,
                        0x00,
                        0x03,
                        0x00,
                        ctx.battery_idx,
                        0x0a,
                    ],
                    64,
                ))
            }
        }
        DynReq::CenturionCable => {
            if ctx.battery_idx == 0 {
                DynReqOut::Skip
            } else {
                DynReqOut::Bytes(pad(&[0x50, 0x23, 0x03, 0x00, ctx.battery_idx, 0x0a], 64))
            }
        }
        DynReq::LogiProX2 => {
            if ctx.battery_idx == 0 {
                DynReqOut::Skip
            } else {
                DynReqOut::Bytes(pad(
                    &[
                        0x51,
                        0x08,
                        0x00,
                        0x03,
                        0x1a,
                        0x00,
                        0x03,
                        0x00,
                        ctx.battery_idx,
                        0x0a,
                    ],
                    64,
                ))
            }
        }
        DynReq::IfNoCapKeychron1k => {
            if ctx.capacity.is_some() {
                DynReqOut::Skip
            } else {
                DynReqOut::Bytes(pad(&[0x51, 0x06], 21))
            }
        }
        DynReq::Yxt(selector) => {
            static SEQ: AtomicU8 = AtomicU8::new(0);
            let s = (SEQ.fetch_add(1, Ordering::Relaxed) % 255) + 1;
            DynReqOut::Bytes(pad(&[0x06, 0x00, selector, 0x81, s, 0, 0, 0, 0x03], 41))
        }
        DynReq::Delux => {
            static SEQ: AtomicU8 = AtomicU8::new(0);
            let s = SEQ.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
            DynReqOut::Bytes(pad(&[0x0c, 0x01, 0x20, 0x00, s], 33))
        }
        DynReq::HyzenIfOnline => {
            if ctx.hyzen_off {
                DynReqOut::Skip
            } else {
                DynReqOut::Bytes(pad(&[0x04, 0x00, 0x00, 0x1a], 32))
            }
        }
        DynReq::HyzenCheckOff => {
            if ctx.hyzen_off {
                DynReqOut::Offline
            } else {
                DynReqOut::Skip
            }
        }
        DynReq::Astro3Fallback(lead_zero) => {
            if ctx.capacity.is_some() {
                DynReqOut::Skip
            } else if lead_zero {
                DynReqOut::Bytes(pad(&[0x00, 0x02, 0x72, 0x01, 0x01], 65))
            } else {
                DynReqOut::Bytes(pad(&[0x02, 0x72, 0x01, 0x01], 64))
            }
        }
    }
}

fn is_raw81_window(b: u8) -> bool {
    matches!(b, 0x5a | 0x5b | 0x5c | 0x61)
}

fn crc16_ccitt(bytes: &[u8]) -> u16 {
    let mut crc = 0xffffu16;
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

fn raw81_request() -> Option<Vec<u8>> {
    static COUNTER: AtomicU16 = AtomicU16::new(1);
    let body_cmd = [0x13u8, 0x02];
    let mut body = [0u8; 25];
    body[..body_cmd.len()].copy_from_slice(&body_cmd);
    let mut mask = 0u8;
    while is_raw81_window(mask) || body.iter().any(|&b| is_raw81_window(b ^ mask)) {
        mask = mask.checked_add(1)?;
    }
    for _ in 0..4096 {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let session = ((n % 254) + 1) as u8;
        let seq = n.wrapping_mul(257);
        if session == 0x81
            || is_raw81_window(session)
            || is_raw81_window((seq >> 8) as u8)
            || is_raw81_window(seq as u8)
        {
            continue;
        }
        let header = [0xc6, session, (seq >> 8) as u8, seq as u8];
        let mut tail = [0u8; 26];
        tail[0] = mask;
        for (i, &b) in body.iter().enumerate() {
            tail[1 + i] = b ^ mask;
        }
        let mut crc_in = [0u8; 30];
        crc_in[..4].copy_from_slice(&header);
        crc_in[4..].copy_from_slice(&tail);
        let crc = crc16_ccitt(&crc_in);
        let mut pkt = Vec::with_capacity(32);
        pkt.extend_from_slice(&header);
        pkt.push((crc >> 8) as u8);
        pkt.push(crc as u8);
        pkt.extend_from_slice(&tail);
        let sum = pkt.iter().fold(0x81u8, |a, &b| a.wrapping_add(b));
        if !pkt.iter().any(|&b| is_raw81_window(b)) && !is_raw81_window(sum) {
            return Some(pkt);
        }
    }
    None
}

#[derive(Clone, Copy, Debug)]
pub enum Parser {
    Noop,
    Arctis1,
    Arctis7,
    Arctis7Link,
    Arctis7Plus,
    Arctis9,
    NovaWireless,
    Nova7,
    Nova4,
    ArctisProLink,
    ArctisProLevel,
    ArctisNovaPro,
    ArctisNovaOmni,
    ArctisGameBuds,
    HyperxAlphaLink,
    HyperxAlphaCharge,
    HyperxAlphaLevel,
    HyperxCloudFlight,
    HyperxCloudFlightSLevel,
    HyperxCloudFlightSCharge,
    HyperxCloud3Level,
    HyperxCloud3Charge,
    Hyperx01c0Level,
    Hyperx01c0Charge,
    HyperxCloud2Level,
    HyperxCloud2Charge,
    HyperxFlight2,
    HyperxCoreLink,
    HyperxCore(bool),
    HyperxAlpha2Link,
    HyperxAlpha2Level,
    HyperxHeartbeat(u8),
    Bragi {
        target: u8,
        prop: u8,
    },
    Olh {
        source: u8,
        prop: u8,
    },
    SlipstreamV2 {
        endpoint: u8,
        prop: u8,
    },
    VanguardCable(u8),
    CorsairVoidLegacy,
    MchoseStatus,
    MisiomAries,
    MchoseStatusCharge4,
    MchoseV9Pro291d,
    IqunixStatus,
    DarkProjectHs5,
    McHeadset,
    Astro4Link,
    Astro4Level,
    Astro5,
    Astro3Link,
    Astro3Level,
    Astro3Fallback,
    MchoseG75V2,
    AsusKeyboard(usize),
    AsusKeyboardShifted,
    LofreeLink,
    LofreeLevel,
    AlienwareKb,
    AlumixTkl,
    Ganss3075,
    AsusMouse,
    AsusMouseQuarters,
    HuaweiCd28,
    MsiVersa,
    MsiForge,
    Alienware620,
    Alienware720,
    Alienware610,
    GigabyteAorus,
    NordicBattery,
    NordicCable,
    AulaF108,
    Ganss3104,
    Ganss3104Sonix,
    SonixInfo,
    SonixInfo24,
    Raw81Battery,
    Ak820Fallback,
    BytechKeyboard,
    AjazzMkbms,
    AulaCableSonix,
    Era75(u8),
    NuphyMode,
    NuphyBatteryDyn,
    NuphyBatteryFixed,
    NuphyWh80,
    AjazzAj200,
    Aj179,
    KeychronNapeLink,
    KeychronNapeLevel,
    KeychronMouse,
    GameSirNova2,
    GameSirNovaVision,
    GameSirCyclone3,
    BigBigWon,
    LeadJoy,
    GameSirSuperNova,
    BeitongKp70a,
    Beitong,
    MchoseQhw,
    Hecate {
        report: u8,
        link_always: bool,
    },
    EvisionPower,
    EweadnDk,
    IcefallG375,
    AjazzAj159Nl(bool),
    BlackSharkV3(u8),
    RazerMediaTek(u8),
    RazerCharging(u8),
    RazerBarracudaChromaCharge,
    RazerBlackShark2020,
    RazerNariUltimate,
    BlackSharkV3x(u8),
    RazerAiroha {
        cmd0: u8,
        cmd1: u8,
    },
    RazerHammerheadLink,
    RazerHammerheadLevel,
    LogiHidppVoltage {
        cmd0: u8,
        cmd1: u8,
        curve: LogiCurve,
    },
    EposBtd800,
    StrixGo,
    StrixGoCable,
    AsusDelta2Level,
    AsusDelta2Charge,
    AsusCetraSpeedNovaLevel,
    AsusCetraSpeedNovaCharge,
    AsusCetraOpenLevel,
    AsusCetraOpenCharge,
    AsusDelta2XLevel,
    AsusDelta2XCharge,
    AsusTufH3,
    CenturionBridgeIndex,
    CenturionBridgeLevel(usize),
    CenturionG325Fallback,
    CenturionCableIndex,
    CenturionCableLevel,
    LogiProX2Index,
    LogiProX2Level,
    LogiProX2Legacy,
    Gsky,
    Maono,
    RedragonLink,
    RedragonPower,
    YealinkBt51,
    GenesisZircon,
    SmxBonobo,
    SmxBonoboCable,
    MelGeek,
    Jabra,
    LenovoVoip,
    LogiG321,
    PolyBt600,
    PolyBt700,
    JblV1Link,
    JblV1Level,
    ApexProLink,
    ApexProLevel(u8),
    EvgaX20,
    AtkHechiLink,
    AtkHechiLevel,
    DareuTg,
    Akko25a7Mode,
    Akko25a7Battery,
    Royalaxe25a7,
    Shinetek(bool),
    AtkEvisionStart,
    AtkEvisionPower,
    PmoAck,
    PmoLevel,
    PmoCableLevel,
    Keychron1k,
    AtkDuckbill,
    MchoseV3,
    VgnExtreme,
    VgnKing,
    PulsarFusion2(u8),
    Zebronics,
    Aerox3Gen2(u8),
    Rival650,
    Rival650Cable,
    RivalPro,
    AsusStrixCarry,
    AsusRaikiri2,
    MsiVersaPro,
    NzxtLiftElite,
    CoolerMasterMm,
    VaxeeLevel,
    VaxeeLevelCable,
    VaxeeChargeEq1,
    VaxeeChargeNonZero,
    CrocirisX7,
    DarkrimShadow,
    Ninjutso(u8),
    GwolvesOld,
    GwolvesNew,
    Yxt(bool),
    YxtCy,
    DeluxM800,
    Rival3,
    AeroxMouse(u8),
    Finalmouse(u8),
    FractalScape,
    FractalScapeCable,
    SonixCable,
    SonixMouse,
    BytechMouseAck,
    BytechMouseLevel,
    AtkHfdLink,
    AtkHfdLevel,
    Rainy75V2,
    HyzenLink,
    HyzenLevel(bool),
    AulaF68,
    Ch585,
    SoraV2(bool),
    Scyrox395a,
    PulsarChosenX,
    Darmoshark8k,
    Triaina,
    TriainaCable,
    AulaMouse,
    AulaSc580,
    ZowieEcCw(bool),
    HecateG5mPro,
    InzoneMouse(u8),
    RoccatKonePro,
    XiaomiMiMouse4,
    MchoseG3Old,
    RapooSe,
    RapooM510,
    RapooUltraV2,
    VgnRyCable,
    RkMg6Pro,
    IqunixQ101,
    IqunixQ101Cable,
    JblV3(u8),
    EposH3Pro(u8),
    XpAir {
        target: u8,
        cmd: u8,
        op: u8,
    },
    RoccatSynMax,
    PulseExploreLink,
    PulseExploreName,
    PulseExploreLevel,
    HatorHeadsetLink,
    HatorHeadsetLevel,
    AkkoVerge(u8),
    HecateBuds,
    EdifierHaloSpace,
    IkfV11,
    VgnSirenV2,
    HollylandLarkA1,
    HollylandLarkM2,
    RodeGo(u8),
    RodeMicro(u8),
    Inphic,
}

fn hyperx_charging(state: u8) -> StepPart {
    match state {
        1 => StepPart::charging(true),
        2 => StepPart::charging(false),
        _ => StepPart::Skip,
    }
}

fn bragi_prop(prop: u8, val: u16) -> StepPart {
    match prop {
        0x0f => {
            if (10..=1000).contains(&val) {
                StepPart::cap(((val + 5) / 10).min(100) as u8)
            } else {
                StepPart::Skip
            }
        }
        0x10 => match val {
            1 => StepPart::charging(true),
            2 | 3 => StepPart::charging(false),
            _ => StepPart::Skip,
        },
        _ => StepPart::Ack,
    }
}

fn mchose_status(f: &[u8]) -> StepPart {
    if f.len() < 4 || f[0] != 0x55 {
        return StepPart::Skip;
    }
    if f[1] == 0x0a {
        return StepPart::Offline;
    }
    if f[1] != 0x65 {
        return StepPart::Skip;
    }
    if f[3] == 26 {
        return StepPart::Offline;
    }
    if !(2..=4).contains(&f[3]) || f[2] < 1 {
        return StepPart::Skip;
    }
    StepPart::both(f[2].min(100), f[3] == 3)
}

fn asus_mouse(f: &[u8]) -> StepPart {
    let o = usize::from(f.first() == Some(&0x03));
    if f.len() < o + 2 {
        return StepPart::Skip;
    }
    if f[o] == 0xff && f[o + 1] == 0xaa {
        return StepPart::Offline;
    }
    if f.len() < o + 10 || f[o] != 0x12 || f[o + 1] != 0x07 {
        return StepPart::Skip;
    }
    let charging = f[o + 9] != 0;
    if f[o + 4] > 100 || (f[o + 4] == 0 && !charging) {
        return StepPart::Offline;
    }
    StepPart::both(f[o + 4], charging)
}

fn asus_keyboard(f: &[u8], level_at: usize) -> StepPart {
    if f.len() >= 2 && f[0] == 0xff && f[1] == 0xaa {
        return StepPart::Offline;
    }
    if f.len() >= 7 && f[0] == 0x12 && f[5] == 0xff && f[6] == 0xaa {
        return StepPart::Offline;
    }
    if f.len() < 9.max(level_at + 1) || f[0] != 0x12 || f[1] != 0x01 {
        return StepPart::Skip;
    }
    StepPart::level_in(f[level_at], Some(f[8] == 1))
}

fn aerox_battery(f: &[u8]) -> StepPart {
    if f.len() < 2 {
        return StepPart::Skip;
    }
    let raw = f[1] & 0x7f;
    if raw == 0 || raw > 21 {
        return StepPart::Offline;
    }
    StepPart::both((raw - 1) * 5, (f[1] & 0x80) != 0)
}

fn nordic_battery(f: &[u8]) -> StepPart {
    if f.len() < 64 || (f[0] & 0x3f) != 0x01 || (f[3] != 0x01 && f[3] != 0x03) {
        return StepPart::Skip;
    }
    let alt = f[6] == 0x15 && f[7] == 0x19;
    let level = if alt { f[11] } else { f[6] };
    if !(1..=100).contains(&level) {
        return StepPart::Skip;
    }
    let state = if alt { f[10] } else { f[5] };
    if state <= 3 {
        StepPart::both(level, state == 1 || state == 3)
    } else {
        StepPart::cap(level)
    }
}

fn epos_crc(bytes: &[u8]) -> u8 {
    let mut c = 0xffu8;
    for &b in bytes {
        c ^= b;
        for _ in 0..8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
        }
    }
    c
}

fn strix_go(f: &[u8]) -> StepPart {
    if f.len() < 13 || f[0] != 0xff {
        return StepPart::Skip;
    }
    if f[1] == 0x00 {
        return StepPart::Offline;
    }
    if f[1] != 0x1b {
        return StepPart::Skip;
    }
    let charging = f[9] == 0x0a;
    let raw = u16::from_le_bytes([f[11], f[12]]);
    if !(2500..=4500).contains(&raw) {
        return if raw == 0 {
            StepPart::Offline
        } else {
            StepPart::Skip
        };
    }
    let mv = raw.saturating_sub(if charging { 160 } else { 0 });
    let cap = if mv >= 4100 {
        100
    } else if mv >= 3800 {
        75
    } else if mv >= 3700 {
        50
    } else if mv >= 3500 {
        25
    } else {
        10
    };
    StepPart::with_mv(cap, Some(charging), mv)
}

fn smx_bonobo(f: &[u8]) -> StepPart {
    if f.len() < 6 || f[2] != 0xfa || f[3] != 0x48 {
        return StepPart::Skip;
    }
    let raw = u16::from_le_bytes([f[4], f[5]]);
    if raw == 0 {
        return StepPart::Skip;
    }
    let pct = ((100.0 * (f32::from(raw) - 750.0)) / 235.0)
        .round()
        .clamp(0.0, 100.0) as u8;
    StepPart::cap(pct)
}

fn yxt_battery(f: &[u8], on_cable: bool) -> StepPart {
    if f.len() < 12 || f[0] != 0x06 || f[3] != 0x81 || f[5] != 0x00 || f[8] == 0x00 {
        return StepPart::Skip;
    }
    if f[9] == 0 && f[10] == 0 && f[11] == 0 {
        return StepPart::Skip;
    }
    if f[9] == 0 && !on_cable {
        return StepPart::Offline;
    }
    StepPart::level_in(f[10] & 0x7f, Some((f[10] & 0x80) != 0))
}

fn nuphy_battery(f: &[u8], off: u16, pid: u16) -> StepPart {
    if pid == 0x2620 && f.len() >= 3 && f[0] == 0xaa && f[1] == 0x05 && f[2] == 0xff {
        return StepPart::NoLevel;
    }
    if f.len() < 9
        || f[0] != 0xaa
        || f[1] != 0x05
        || f[4] != 1
        || f[5] != (off & 0xff) as u8
        || f[6] != (off >> 8) as u8
        || f[7] != 0
    {
        return StepPart::Skip;
    }
    let sum = f[4..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    if sum != f[3] {
        return StepPart::Skip;
    }
    let value = f[8] ^ f[2];
    StepPart::level_in(value & 0x7f, Some((value & 0x80) != 0))
}

fn centurion_off(f: &[u8]) -> bool {
    (f[4] == 0x03 && f[5] == 0 && f[6] == 0 && f[7] == 0)
        || (f[4] == 0xff && f[5] == 0x03 && f[6] == 0x1a)
}

fn lowest_buds(levels: &[u8], charging: Option<bool>) -> StepPart {
    match levels
        .iter()
        .copied()
        .filter(|&v| (1..=100).contains(&v))
        .min()
    {
        Some(v) => StepPart::level_in(v, charging),
        None => StepPart::Offline,
    }
}

fn beitong_decode(b: u8) -> u8 {
    const S: [u8; 16] = [
        0x0, 0xa, 0x6, 0xf, 0x1, 0xc, 0x2, 0x9, 0xe, 0x3, 0x7, 0xd, 0x4, 0xb, 0x5, 0x8,
    ];
    let hi = S.iter().position(|&v| v == (b >> 4)).unwrap_or(0) as u8;
    (hi << 4) | ((b & 0x0f) ^ 0x08)
}

fn parse_leadjoy_msgpack(bytes: &[u8]) -> Option<(u8, bool)> {
    // Minimal iterative/recursive decoder matching table.js readMsgPack for { c: 14, e: 0/null, r: { mb, cs } }.
    enum Val {
        Int(i32),
        Bool(bool),
        Null,
        Str(String),
        Map(Vec<(String, Val)>),
        Arr,
    }
    fn read_val(b: &[u8], i: &mut usize, depth: u8) -> Option<Val> {
        if depth > 4 || *i >= b.len() {
            return None;
        }
        let tag = b[*i];
        *i += 1;
        if tag <= 0x7f {
            return Some(Val::Int(i32::from(tag)));
        }
        if tag >= 0xe0 {
            return Some(Val::Int(i32::from(tag) - 256));
        }
        if (tag & 0xf0) == 0x80 {
            let n = usize::from(tag & 0x0f);
            let mut m = Vec::with_capacity(n);
            for _ in 0..n {
                let k = match read_val(b, i, depth + 1)? {
                    Val::Str(s) => s,
                    _ => String::new(),
                };
                let v = read_val(b, i, depth + 1)?;
                m.push((k, v));
            }
            return Some(Val::Map(m));
        }
        if (tag & 0xf0) == 0x90 {
            let n = usize::from(tag & 0x0f);
            for _ in 0..n {
                let _ = read_val(b, i, depth + 1)?;
            }
            return Some(Val::Arr);
        }
        if (tag & 0xe0) == 0xa0 {
            let n = usize::from(tag & 0x1f);
            let slice = b.get(*i..*i + n)?;
            *i += n;
            return Some(Val::Str(String::from_utf8_lossy(slice).into_owned()));
        }
        match tag {
            0xc0 => Some(Val::Null),
            0xc2 => Some(Val::Bool(false)),
            0xc3 => Some(Val::Bool(true)),
            0xcc | 0xd0 => {
                let v = *b.get(*i)?;
                *i += 1;
                Some(Val::Int(i32::from(v)))
            }
            0xcd | 0xd1 => {
                let hi = *b.get(*i)?;
                let lo = *b.get(*i + 1)?;
                *i += 2;
                Some(Val::Int(i32::from(u16::from_be_bytes([hi, lo]))))
            }
            _ => None,
        }
    }
    let mut i = 0;
    let Val::Map(root) = read_val(bytes, &mut i, 0)? else {
        return None;
    };
    let mut c_ok = false;
    let mut err_ok = true;
    let mut mb = None;
    let mut cs = false;
    for (k, v) in root {
        match (k.as_str(), v) {
            ("c", Val::Int(14)) => c_ok = true,
            ("e", Val::Null | Val::Int(0) | Val::Bool(false)) => {}
            ("e", _) => err_ok = false,
            ("r", Val::Map(inner)) => {
                for (ik, iv) in inner {
                    match (ik.as_str(), iv) {
                        ("mb", Val::Int(x)) if (1..=100).contains(&x) => mb = Some(x as u8),
                        ("cs", Val::Int(1)) => cs = true,
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    (c_ok && err_ok).then_some((mb?, cs))
}

pub fn run_parser(parser: Parser, f: &[u8], pid: u16, ctx: &mut StepCtx) -> StepPart {
    match parser {
        Parser::Noop => StepPart::Skip,
        Parser::Arctis1 => {
            if f.len() < 4 || f[0] != 0x06 || f[1] != 0x12 {
                StepPart::Skip
            } else if f[2] == 0x01 {
                StepPart::Offline
            } else {
                StepPart::cap(f[3])
            }
        }
        Parser::Arctis7 => {
            if f.len() < 3 || f[0] != 0x06 || f[1] != 0x18 {
                StepPart::Skip
            } else if f[2] == 0 {
                StepPart::Offline
            } else {
                StepPart::cap(f[2])
            }
        }
        Parser::Arctis7Link => {
            if f.len() < 3 || f[0] != 0x06 || f[1] != 0x14 {
                StepPart::Skip
            } else if f[2] == 0x03 {
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::Arctis7Plus => {
            if f.len() < 4 || f[0] != 0xb0 {
                StepPart::Skip
            } else if f[1] == 0x01 || f[1] == 0x02 {
                StepPart::Offline
            } else {
                StepPart::both(scale_range(f[2], 0, 4), f[3] == 0x01)
            }
        }
        Parser::Arctis9 => {
            if f.len() < 5 {
                StepPart::Skip
            } else if f[0] == 0x55 || f[0] == 0x03 || (f[0] == 0xaa && f[1] != 0x01) {
                StepPart::Offline
            } else if f[0] != 0xaa {
                StepPart::Skip
            } else if f[4] == 0xff {
                StepPart::Offline
            } else {
                StepPart::both(scale_range(f[3], 0x64, 0x9a), f[4] == 0x01)
            }
        }
        Parser::NovaWireless => {
            if f.len() < 5 || f[0] != 0xb0 {
                StepPart::Skip
            } else if f[1] != 0x03 {
                StepPart::Offline
            } else {
                StepPart::both(f[3], f[4] == 0x01)
            }
        }
        Parser::Nova7 => {
            if f.len() < 4 || f[0] != 0xb0 {
                StepPart::Skip
            } else if f[1] == 0x01 || f[1] == 0x02 || f[3] == 0x00 {
                StepPart::Offline
            } else {
                let cap = if NOVA_DISCRETE.contains(&pid) {
                    scale_range(f[2], 0, 4)
                } else {
                    f[2].min(100)
                };
                StepPart::both(cap, f[3] == 0x01 || f[3] == 0x02)
            }
        }
        Parser::Nova4 => {
            if f.len() < 4 || f[0] != 0xb0 {
                StepPart::Skip
            } else if f[1] != 0x03 {
                StepPart::Offline
            } else if f[2] > 4 {
                StepPart::Skip
            } else {
                StepPart::both(scale_range(f[2], 0, 4), f[3] == 0x01)
            }
        }
        Parser::ArctisProLink => {
            if f.len() < 2 || f[1] != 0x02 {
                StepPart::Skip
            } else if f[0] == 0x04 {
                StepPart::Ack
            } else if f[0] == 0x02 {
                StepPart::Offline
            } else {
                StepPart::Skip
            }
        }
        Parser::ArctisProLevel => {
            if f.len() < 2 || f[1] != 0x00 || f[0] > 4 {
                StepPart::Skip
            } else {
                StepPart::cap(f[0] * 25)
            }
        }
        Parser::ArctisNovaPro => {
            if f.len() < 16 || f[0] != 0x06 || f[1] != 0xb0 {
                StepPart::Skip
            } else if f[15] == 0x01 {
                StepPart::Offline
            } else if f[6] > 8 || (f[6] == 0 && f[15] == 0) {
                StepPart::Skip
            } else {
                StepPart::both(scale_range(f[6], 0, 8), f[15] == 0x02)
            }
        }
        Parser::ArctisNovaOmni => {
            if f.len() < 16 || f[0] != 0x01 || f[1] != 0xb0 {
                StepPart::Skip
            } else if f[14] == 0x01 || (pid == 0x2290 && (f[14] == 0x02 || f[14] == 0x04)) {
                StepPart::Offline
            } else if f[6] > 100 {
                StepPart::Skip
            } else if f[15] == 0x01 || f[6] == 0 {
                StepPart::Offline
            } else {
                StepPart::both(f[6], f[15] == 0x02)
            }
        }
        Parser::ArctisGameBuds => {
            if f.len() < 7 || f[0] != 0xb0 {
                return StepPart::Skip;
            }
            let buds = [
                if f[3] == 3 { f[5] } else { 0 },
                if f[4] == 3 { f[6] } else { 0 },
            ];
            lowest_buds(&buds, Some(false))
        }
        Parser::HyperxAlphaLink => {
            if f.len() < 4 || f[0] != 0x21 || f[1] != 0xbb || f[2] != 0x03 {
                StepPart::Skip
            } else if f[3] == 0x01 {
                StepPart::Offline
            } else {
                StepPart::Ack
            }
        }
        Parser::HyperxAlphaCharge => {
            if f.len() < 4 || f[0] != 0x21 || f[1] != 0xbb || f[2] != 0x0c {
                StepPart::Skip
            } else {
                StepPart::charging(f[3] == 0x01)
            }
        }
        Parser::HyperxAlphaLevel => {
            if f.len() < 4 || f[0] != 0x21 || f[1] != 0xbb || f[2] != 0x0b {
                StepPart::Skip
            } else if f[3] > 0 {
                StepPart::cap(f[3])
            } else if ctx.charging == Some(true) {
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::HyperxCloudFlight => {
            if f.len() != 15 && f.len() != 20 {
                return StepPart::Skip;
            }
            let mv = u16::from_be_bytes([f[3], f[4]]);
            if mv < 3000 {
                return StepPart::Skip;
            }
            StepPart::with_mv(from_voltage(mv, CLOUD_FLIGHT_CURVE), Some(mv > 0x100b), mv)
        }
        Parser::HyperxCloudFlightSLevel => {
            if f.len() < 8 || f[0] == 0x0a || f[2] != 0xbb || f[3] != 0x02 {
                StepPart::Skip
            } else if f[7] == 0 || f[7] > 100 {
                StepPart::Offline
            } else {
                StepPart::cap(f[7])
            }
        }
        Parser::HyperxCloudFlightSCharge => {
            if f.len() < 5 || f[0] == 0x0a || f[2] != 0xbb || f[3] != 0x03 {
                StepPart::Skip
            } else {
                hyperx_charging(f[4])
            }
        }
        Parser::HyperxCloud3Level => {
            if f.len() < 5 || f[0] != 0x66 || f[1] != 0x89 || (f[2] == 0 && f[3] == 0 && f[4] == 0)
            {
                StepPart::Skip
            } else if f[4] > 100 {
                StepPart::Offline
            } else {
                StepPart::cap(f[4])
            }
        }
        Parser::HyperxCloud3Charge => {
            if f.len() < 3 || f[0] != 0x66 || (f[1] != 0x8a && f[1] != 0x0c) {
                StepPart::Skip
            } else {
                hyperx_charging(f[2])
            }
        }
        Parser::Hyperx01c0Level => {
            if f.len() < 9 || f[0] != 0x0c || f[5] != 0x06 || (f[6] == 0 && f[7] == 0 && f[8] == 0)
            {
                StepPart::Skip
            } else if f[6] > 100 {
                StepPart::Offline
            } else {
                StepPart::cap(f[6])
            }
        }
        Parser::Hyperx01c0Charge => {
            if f.len() < 7 || f[0] != 0x0c || f[5] != 0x48 {
                StepPart::Skip
            } else {
                hyperx_charging(f[6])
            }
        }
        Parser::HyperxCloud2Level => {
            if f.len() < 8
                || f[0] != 0x06
                || f[1] != 0xff
                || f[2] != 0xbb
                || f[3] != 0x02
                || (f[5] == 0 && f[6] == 0 && f[7] == 0)
                || f[7] > 100
            {
                StepPart::Skip
            } else {
                StepPart::cap(f[7])
            }
        }
        Parser::HyperxCloud2Charge => {
            if f.len() < 8 || f[0] != 0x06 || f[1] != 0xff || f[2] != 0xbb || f[3] != 0x03 {
                StepPart::Skip
            } else {
                StepPart::charging(f[4] == 1)
            }
        }
        Parser::HyperxFlight2 => {
            if f.len() >= 4 && f[0] == 0x51 && f[1] == 0x02 && (1..=100).contains(&f[2]) {
                StepPart::both(f[2], f[3] == 1)
            } else if f.len() >= 4 && f[0] == 0xfb && f[1] == 0x13 && (1..=100).contains(&f[3]) {
                StepPart::cap(f[3])
            } else {
                StepPart::Skip
            }
        }
        Parser::HyperxCoreLink => {
            if f.len() < 13 || f[0] != 0xff || f[1] != 0x0c || f[2] != 0x05 {
                StepPart::Skip
            } else if f[11] == 1 {
                StepPart::Ack
            } else if f[11] == 3 {
                StepPart::Offline
            } else {
                StepPart::Skip
            }
        }
        Parser::HyperxCore(stinger) => {
            if f.len() < 13 || f[0] != 0xff || f[1] != 0x12 || f[3] != 0xfe {
                return StepPart::Skip;
            }
            let mv = u16::from_le_bytes([f[11], f[12]]);
            if !(2500..=4500).contains(&mv) {
                return if mv == 0 {
                    StepPart::Offline
                } else {
                    StepPart::Skip
                };
            }
            if f[9] == 0x06 && stinger {
                return StepPart::with_mv(100, Some(false), mv);
            }
            let charging = f[9] == 0x05;
            let curve = if stinger {
                if charging {
                    STINGER_CORE_CHARGING_CURVE
                } else {
                    STINGER_CORE_CURVE
                }
            } else {
                CLOUD_FLIGHT_CURVE
            };
            StepPart::with_mv(from_voltage(mv, curve), Some(charging), mv)
        }
        Parser::HyperxAlpha2Link => {
            if f.len() < 3 || f[0] != 0x53 || f[1] != 0x01 {
                StepPart::Skip
            } else if f[2] != 0 {
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::HyperxAlpha2Level => {
            if f.len() < 4 || f[0] != 0x51 || f[1] != 0x02 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[2], Some(f[3] == 1))
            }
        }
        Parser::HyperxHeartbeat(kind) => {
            if f.len() < 6 || f[0] != 0x51 || f[1] != 0 || f[2] != 0 || f[3] != kind {
                StepPart::Skip
            } else {
                StepPart::level_in(f[4], Some(f[5] == 1))
            }
        }
        Parser::Bragi { target, prop } => {
            if f.len() < 6 || f[0] != 0x01 || f[2] != 0x02 {
                return StepPart::Skip;
            }
            let want_src = u8::from(target == 0x09);
            if f[1] != want_src {
                return if f[3] == 0x05 {
                    StepPart::Offline
                } else {
                    StepPart::Skip
                };
            }
            if f[3] == 0x05 {
                return StepPart::Offline;
            }
            if f[3] != 0x00 {
                return StepPart::Skip;
            }
            bragi_prop(prop, u16::from_le_bytes([f[4], f[5]]))
        }
        Parser::Olh { source, prop } => {
            if f.len() < 5 || f[0] != source || f[1] != 0x02 {
                return StepPart::Skip;
            }
            if f[2] == 0x05 {
                return StepPart::Offline;
            }
            if f[2] != 0x00 {
                return StepPart::Skip;
            }
            bragi_prop(prop, u16::from_le_bytes([f[3], f[4]]))
        }
        Parser::SlipstreamV2 { endpoint, prop } => {
            if f.len() < 7 || f[0] != endpoint || f[2] != 0x01 || f[3] != 0x02 {
                return StepPart::Skip;
            }
            if f[4] != 0x00 {
                return StepPart::Offline;
            }
            bragi_prop(prop, u16::from_le_bytes([f[5], f[6]]))
        }
        Parser::VanguardCable(prop) => {
            if f.len() < 7 || f[0] != 0x00 || f[2] > 0x01 || f[3] != 0x02 || f[4] != 0x00 {
                StepPart::Skip
            } else {
                bragi_prop(prop, u16::from_le_bytes([f[5], f[6]]))
            }
        }
        Parser::CorsairVoidLegacy => {
            if f.len() < 5 || f[0] != 100 {
                StepPart::Skip
            } else if f[4] == 0 {
                StepPart::Offline
            } else {
                StepPart::both(f[2] & 0x7f, f[4] == 4 || f[4] == 5)
            }
        }
        Parser::MchoseStatus => mchose_status(f),
        Parser::MisiomAries => {
            if f.len() < 3 || f[0] != 0x55 || f[1] != 0x70 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[2], None)
            }
        }
        Parser::MchoseStatusCharge4 => match mchose_status(f) {
            StepPart::Reading {
                capacity,
                charging: _,
                mv,
            } if f.get(3) == Some(&4) => StepPart::Reading {
                capacity,
                charging: Some(true),
                mv,
            },
            other => other,
        },
        Parser::MchoseV9Pro291d => match mchose_status(f) {
            StepPart::Skip => {
                if f.len() >= 4 && f[0] == 0x55 && f[1] == 0x65 && f[3] == 0 {
                    StepPart::level_in(f[2], Some(false))
                } else {
                    StepPart::Skip
                }
            }
            other => other,
        },
        Parser::IqunixStatus => {
            if f.len() >= 3 && f[0] == 0x55 && f[1] == 0x65 {
                if f[2] == 0xfe {
                    return StepPart::Offline;
                }
                if f[2] > 100 {
                    return StepPart::Skip;
                }
            }
            mchose_status(f)
        }
        Parser::DarkProjectHs5 => {
            if f.len() < 4 || f[0] != 0x55 || f[1] != 0x65 || f[2] != 0x01 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[3], None)
            }
        }
        Parser::McHeadset => {
            if f.len() < 10 || f[0] != 0x55 || f[1] != 0xaa || f[5] != 0x00 {
                return StepPart::Skip;
            }
            let reply = f[6] == 0x01 && f[7] == 0x0b;
            let pushed = f[6] == 0x04 && f[7] == 0x22;
            if !reply && !pushed {
                return StepPart::Skip;
            }
            if f[8] == 0 {
                return StepPart::Offline;
            }
            StepPart::both(f[9] & 0x7f, (f[9] & 0x80) != 0)
        }
        Parser::Astro4Link => {
            if f.len() < 4 || f[0] != 0x02 || f[1] != 0x02 {
                StepPart::Skip
            } else if f[3] & 0x02 != 0 {
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::Astro4Level => {
            if f.len() < 4 || f[0] != 0x02 || f[1] != 0x02 || (f[3] & 0x7f) <= 3 {
                StepPart::Skip
            } else {
                StepPart::both(f[3] & 0x7f, (f[3] & 0x80) != 0)
            }
        }
        Parser::Astro5 => {
            if f.len() < 9
                || f[0] != 0x02
                || f[1] != 0x0c
                || f[2] <= 3
                || f[4] != 0x06
                || f[6] > 100
            {
                StepPart::Skip
            } else {
                StepPart::both(f[6], f[8] != 0)
            }
        }
        Parser::Astro3Link => {
            if f.len() < 4 || f[0] != 0x02 || f[1] != 0x02 {
                StepPart::Skip
            } else if f[3] & 0x03 != 0 {
                ctx.docked = (f[3] & 0x01) != 0;
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::Astro3Level => {
            if f.len() < 4 || f[0] != 0x02 {
                StepPart::Skip
            } else if f[1] == 0x01 {
                StepPart::Ack
            } else if f[1] != 0x02 || (f[3] & 0x7f) <= 3 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[3] & 0x7f, Some((f[3] & 0x80) != 0))
            }
        }
        Parser::Astro3Fallback => {
            if f.len() < 18
                || f[0] != 0x02
                || f[1] != 0x02
                || (f[2] & 0x3f) < 16
                || f[15] != 0x02
                || f[16] != 0x04
            {
                StepPart::Skip
            } else {
                let lvl = f[17] & 0x7f;
                let chg = (f[17] & 0x80) != 0 || (ctx.docked && lvl < 100);
                StepPart::level_in(lvl, Some(chg))
            }
        }
        Parser::MchoseG75V2 => {
            if f.len() < 41
                || f[0] != 0xaa
                || f[1] != 0x05
                || f[5] != 0
                || f[6] != 0
                || (f[40] & 0x7f) == 0
            {
                StepPart::Skip
            } else {
                StepPart::both(f[40] & 0x7f, (f[40] & 0x80) != 0)
            }
        }
        Parser::AsusKeyboard(at) => asus_keyboard(f, at),
        Parser::AsusKeyboardShifted => {
            let g = if f.first() == Some(&0x02) { &f[1..] } else { f };
            asus_keyboard(g, 5)
        }
        Parser::LofreeLink => {
            if f.len() < 7 || f[0] != 0x08 || f[1] != 0x03 {
                StepPart::Skip
            } else if f[6] == 1 {
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::LofreeLevel => {
            if f.len() < 8 || f[0] != 0x08 || f[1] != 0x04 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[6], Some(f[7] != 0))
            }
        }
        Parser::AlienwareKb => {
            let o = usize::from(f.first() == Some(&0x00));
            if f.len() < o + 4 || f[o] != 0x0e || f[o + 1] != 0xa1 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[o + 2], Some(f[o + 3] == 0x04))
            }
        }
        Parser::AlumixTkl => {
            if f.len() < 10 || f[0] != 0x07 || f[1] != 0x05 || f[2] != 0xa1 || f[6] != 0x8b {
                StepPart::Skip
            } else {
                StepPart::level_in(f[9], None)
            }
        }
        Parser::Ganss3075 => {
            let o = usize::from(f.len() >= 2 && f[0] == 0x00 && f[1] == 0x55);
            if f.len() < o + 27 || f[o] != 0x55 || f[o + 1] != 0x10 || f[o + 2] != 0x18 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[o + 25], Some(f[o + 26] == 1 || f[o + 26] == 2))
            }
        }
        Parser::AsusMouse => asus_mouse(f),
        Parser::AsusMouseQuarters => match asus_mouse(f) {
            StepPart::Reading {
                capacity: Some(c),
                charging,
                mv,
            } if c <= 4 => StepPart::Reading {
                capacity: Some(c * 25),
                charging,
                mv,
            },
            StepPart::Offline => StepPart::Offline,
            _ => StepPart::Skip,
        },
        Parser::HuaweiCd28 => {
            if f.len() < 10 || f[0] != 0x05 || f[3] != 0x1a || f[7] == 0xff || f[7] == 0xfe {
                StepPart::Skip
            } else if f[8] == 0 {
                StepPart::Offline
            } else {
                StepPart::both(f[8].min(100), f[9] > 0)
            }
        }
        Parser::MsiVersa => {
            if f.len() < 15 || f[0] != 0x0f || f[1] != 0x20 || (f[14] & 0x7f) > 100 {
                StepPart::Skip
            } else if f[14] == 0 {
                StepPart::Offline
            } else {
                StepPart::both(f[14] & 0x7f, (f[14] & 0x80) != 0)
            }
        }
        Parser::MsiForge => {
            if f.len() < 4 || f[0] != 0x20 || f[1] != 0x01 || f[2] != 0x00 || f[3] > 100 {
                StepPart::Skip
            } else if f[3] == 0 {
                StepPart::Offline
            } else {
                StepPart::cap(f[3])
            }
        }
        Parser::Alienware620 => {
            if f.len() < 12 || f[0] != 0xc0 || f[1] != 0x0a {
                StepPart::Skip
            } else if f[2] == 0x03 {
                StepPart::Offline
            } else {
                StepPart::level_in(f[10], Some((1..=3).contains(&f[11])))
            }
        }
        Parser::Alienware720 => {
            if f.len() < 12 || f[0] != 0xc0 || f[1] != 0x0a {
                StepPart::Skip
            } else if f[2] == 0x03 {
                StepPart::Offline
            } else if f[2] < 4 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[5], Some(f[4] == 2))
            }
        }
        Parser::Alienware610 => {
            if f.len() < 12 || f[0] != 0xc0 || f[1] != 0x0a || f[2] == 0x03 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[10], Some(f[6] == 1))
            }
        }
        Parser::GigabyteAorus => {
            let o = if f.first() == Some(&0x30) {
                0
            } else if f.get(1) == Some(&0x30) {
                1
            } else {
                return StepPart::Skip;
            };
            if f.len() < o + 4 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[o + 1], Some(f[o + 2] != 1 && f[o + 3] != 1))
            }
        }
        Parser::NordicBattery => nordic_battery(f),
        Parser::NordicCable => match nordic_battery(f) {
            StepPart::Reading {
                capacity: Some(c), ..
            } if c >= 100 => StepPart::charging(true),
            other => other,
        },
        Parser::AulaF108 => {
            if f.len() >= 4 && f[0] == 0x20 && f[1] == 0x01 && f[2] == 0x00 && f[3] >= 1 {
                StepPart::cap(f[3].min(100))
            } else {
                StepPart::Skip
            }
        }
        Parser::Ganss3104 => {
            if f.len() >= 4 && f[0] == 0x20 && f[1] == 0x01 && f[2] == 0x00 {
                StepPart::level_in(f[3], None)
            } else {
                StepPart::Skip
            }
        }
        Parser::Ganss3104Sonix => {
            let o = usize::from(f.len() >= 2 && f[0] == 0x00 && f[1] == 0x55);
            if f.len() < o + 27
                || f[o] != 0x55
                || f[o + 1] != 0x10
                || f[o + 3] != 0
                || f[o + 4] != 0
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[o + 25], Some(f[o + 26] == 1 || f[o + 26] == 2))
            }
        }
        Parser::SonixInfo => {
            if f.len() > 26 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 0 && f[4] == 0 {
                StepPart::level_in(f[25], Some(f[26] == 1 || f[26] == 2))
            } else {
                StepPart::Skip
            }
        }
        Parser::SonixInfo24 => {
            if f.len() >= 4 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 24 {
                StepPart::Ack
            } else {
                StepPart::Skip
            }
        }
        Parser::Raw81Battery => {
            if f.len() < 31 || f[0] != 0x07 || f[1] != 0x13 || f[2] != 0x02 || (f[6] & 0x08) != 0 {
                return StepPart::Skip;
            }
            let permille = u16::from_le_bytes([f[24], f[25]]);
            let cap = if permille <= 1000 {
                ((permille + 5) / 10) as u8
            } else if f[5] <= 100 {
                f[5]
            } else {
                return StepPart::Skip;
            };
            let mv = u16::from_le_bytes([f[26], f[27]]);
            StepPart::Reading {
                capacity: Some(cap),
                charging: Some(f[30] == 2),
                mv: (mv > 0 && mv < 0xffff).then_some(mv),
            }
        }
        Parser::Ak820Fallback => {
            if f.len() < 4 || f[0] != 0x20 || f[1] != 0x01 || f[2] != 0x00 {
                StepPart::Skip
            } else if f[3] == 0 {
                StepPart::NoLevel
            } else {
                StepPart::cap(f[3].min(100))
            }
        }
        Parser::BytechKeyboard => {
            let o = usize::from(f.first() == Some(&0x09));
            if f.len() < o + 8 || f[o] != 0x87 || f[o + 1] != 0 || f[o + 3] != 0x01 || f[o + 4] != 0
            {
                return StepPart::Skip;
            }
            if !(2..=56).contains(&f[o + 5]) {
                return StepPart::Skip;
            }
            StepPart::level_in(f[o + 6], Some((f[o + 7] & 0xf0) != 0))
        }
        Parser::AjazzMkbms => {
            let o = if f.len() >= 4 && f[1] == 0x55 && f[3] == 0x80 {
                1
            } else if f.len() >= 3 && f[0] == 0x55 && f[2] == 0x80 {
                0
            } else {
                return StepPart::Skip;
            };
            if f.len() < o + 40 {
                return StepPart::Skip;
            }
            if f[o + 3] == 0xff && f[o + 4] == 0xff && f[o + 5] == 0xff {
                return StepPart::Offline;
            }
            if f[o + 3] != 0x20 {
                return StepPart::Skip;
            }
            let flags = f[o + 4];
            let plugged = (flags & 0x80) != 0;
            let full = plugged && (flags & 0x40) != 0;
            let lvl = if full { 100 } else { f[o + 5] };
            StepPart::level_in(lvl, Some(plugged && !full))
        }
        Parser::AulaCableSonix => {
            if f.len() > 26 && f[0] == 0x55 && f[1] == 0x10 && f[3] == 0 && f[4] == 0 {
                StepPart::level_in(f[25], Some(f[25] < 100))
            } else {
                StepPart::Skip
            }
        }
        Parser::Era75(b0) => {
            if f.len() < 10 || f[0] != b0 || f[1] != 0x16 || f[2] != 0 || f[5] < 1 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8], Some(f[9] == 1 || f[9] == 2))
            }
        }
        Parser::NuphyMode => {
            if pid == 0x2620 && f.len() >= 3 && f[0] == 0xaa && f[1] == 0x04 && f[2] == 0xff {
                return StepPart::NoLevel;
            }
            if f.len() < 9 || f[0] != 0xaa || f[1] != 0x04 || f[5] != 0 || f[6] != 0 {
                return StepPart::Skip;
            }
            let mode = f[8] ^ f[2];
            ctx.nuphy_mode = if mode <= 7 { mode } else { 0 };
            StepPart::Ack
        }
        Parser::NuphyBatteryDyn => nuphy_battery(f, u16::from(ctx.nuphy_mode) * 64 + 32, pid),
        Parser::NuphyBatteryFixed => nuphy_battery(f, 0x20, pid),
        Parser::NuphyWh80 => {
            if f.len() < 64
                || f[0] != 0xaa
                || f[1] != 0x05
                || f[4] != 0x36
                || f[5] != 0x40
                || f[6] != 0
            {
                return StepPart::Skip;
            }
            let sum = f[4..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
            if sum != f[3] {
                return StepPart::Skip;
            }
            StepPart::level_in((f[40] ^ f[2]) & 0x7f, None)
        }
        Parser::AjazzAj200 => {
            if f.len() < 21
                || (f[0] != 0x0a && f[0] != 0x0b)
                || f[1] != 0x13
                || f[2] < 18
                || f[3] != 0
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[18], Some(f[17] == 1 && f[20] != 1))
            }
        }
        Parser::Aj179 => {
            if f.len() < 15 || f[0] != 0x10 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[13], Some((f[12] & 1) == 1))
            }
        }
        Parser::KeychronNapeLink => {
            if pid == 0x0440 {
                return StepPart::Ack;
            }
            if f.len() < 17 || f[0] != 0xb2 {
                return StepPart::Skip;
            }
            for o in [2usize, 7, 12] {
                let spid = u16::from_le_bytes([f[o + 2], f[o + 3]]);
                if spid == 0x0440 {
                    return if f[o + 4] == 1 {
                        StepPart::Ack
                    } else {
                        StepPart::Offline
                    };
                }
            }
            StepPart::Skip
        }
        Parser::KeychronNapeLevel => {
            if f.len() < 4 || f[0] != 0xa7 || f[1] != 0x31 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[2], Some(f[3] == 1))
            }
        }
        Parser::KeychronMouse => {
            if f.len() >= 6 && f[0] == 0xb6 && f[1] == 0xe2 {
                if f[3] != 1 {
                    StepPart::Skip
                } else {
                    StepPart::level_in(f[5], Some(f[4] != 0))
                }
            } else if f.len() < 21 || f[0] != 0xb4 || f[1] != 0x06 {
                StepPart::Skip
            } else {
                let lvl = f[20] & 0x7f;
                if lvl == 0 || lvl > 100 {
                    StepPart::Offline
                } else {
                    StepPart::both(lvl, f[20] >= 0x80)
                }
            }
        }
        Parser::GameSirNova2 => {
            if f.len() < 19 || f[0] == 0xf4 {
                StepPart::Skip
            } else if f[18] == 0xff {
                StepPart::charging(true)
            } else if f[18] >= 1 {
                StepPart::both(f[18].min(100), false)
            } else {
                StepPart::Skip
            }
        }
        Parser::GameSirNovaVision => {
            if f.len() < 19 || f[0] == 0xf4 {
                StepPart::Skip
            } else if f[18] == 0xff {
                StepPart::charging(true)
            } else {
                StepPart::level_in(f[18] & 0x7f, Some((f[18] & 0x80) != 0))
            }
        }
        Parser::GameSirCyclone3 => {
            if f.len() < 23 || f[0] != 0x20 || f[1] != 0x00 || f[2] != 0x23 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[21], Some(f[22] == 1))
            }
        }
        Parser::BigBigWon => {
            if f.len() < 6 || f[0] != 0xa5 || f[1] != 0x06 || f[2] != 0x04 {
                return StepPart::Skip;
            }
            let sum = f[..5].iter().fold(0u8, |a, &b| a.wrapping_add(b));
            if sum != f[5] {
                StepPart::Skip
            } else {
                StepPart::level_in(f[3], Some(f[4] == 1))
            }
        }
        Parser::LeadJoy => {
            if f.len() < 6 || f[0] != 0xa5 || f[2] != 0xcc {
                return StepPart::Skip;
            }
            match parse_leadjoy_msgpack(&f[3..]) {
                Some((cap, chg)) => StepPart::both(cap, chg),
                None => StepPart::Skip,
            }
        }
        Parser::GameSirSuperNova => {
            if f.len() < 15 || f[0] != 0x06 || f[2] != 0x0a || f[3] != 0x01 {
                StepPart::Skip
            } else if f[13] == 0xff {
                StepPart::charging(true)
            } else if f[13] >= 1 {
                StepPart::both(f[13].min(100), false)
            } else {
                StepPart::Skip
            }
        }
        Parser::BeitongKp70a => {
            if f.len() < 5 || f[0] != 0x02 || f[1] != 0x15 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[2], Some((f[4] & 0x0f) == 1))
            }
        }
        Parser::Beitong => {
            if f.len() < 5 || f[0] != 0x02 || (f[1] != 0x15 && f[1] != 0xad) {
                return StepPart::Skip;
            }
            let (lvl, state) = if f[1] == 0xad {
                (beitong_decode(f[2]), beitong_decode(f[4]))
            } else {
                (f[2], f[4])
            };
            StepPart::level_in(lvl, Some((state & 0x0f) == 1))
        }
        Parser::MchoseQhw => {
            if f.len() < 10
                || f[0] != 0x4d
                || f[1] != 1
                || f[2] != 3
                || f[3] != 2
                || f[4] != 4
                || f[5] != 9
                || f[8] > 2
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[9], Some(f[8] == 1))
            }
        }
        Parser::Hecate {
            report,
            link_always,
        } => {
            if f.len() < 8
                || f[0] != report
                || f[1] != 0x35
                || f[2] != 0xbb
                || f[3] < 3
                || f[4] != 0
            {
                return StepPart::Skip;
            }
            if report == 0xd0 && f[5] != 1 && (link_always || f[6] == 0) {
                return StepPart::Offline;
            }
            let lvl = f[6] % 101;
            if lvl < 1 {
                return StepPart::Skip;
            }
            if f[3] >= 4 {
                StepPart::both(lvl, f[7] % 3 == 1)
            } else {
                StepPart::cap(lvl)
            }
        }
        Parser::EvisionPower => {
            if f.len() < 10 || f[1] != 0x01 || f[2] != 0x00 {
                StepPart::Skip
            } else if f[8] == 0 {
                StepPart::Offline
            } else {
                StepPart::both(f[8].min(100), f[9] > 0)
            }
        }
        Parser::EweadnDk => {
            let o = if f.len() >= 2 && f[0] == 0x06 && f[1] == 0x1f {
                1
            } else if f.first() == Some(&0x1f) {
                0
            } else {
                return StepPart::Skip;
            };
            if f.len() < o + 10 || f[o + 1] != 0x00 {
                return StepPart::Skip;
            }
            if f[o + 8] == 2 {
                StepPart::both(100, false)
            } else {
                StepPart::level_in(f[o + 7], Some(f[o + 8] == 1))
            }
        }
        Parser::IcefallG375 => {
            let o = if f.len() >= 2 && f[0] == 0x06 && f[1] == 0x1f {
                1
            } else if f.first() == Some(&0x1f) {
                0
            } else {
                return StepPart::Skip;
            };
            if f.len() < o + 9 || f[o + 6] != 0x55 {
                return StepPart::Skip;
            }
            let lvl = f[o + 7];
            StepPart::level_in(lvl, Some(f[o + 8] != 0 && lvl < 100))
        }
        Parser::AjazzAj159Nl(wired) => {
            if f.len() >= 8 && f[0] == 0x06 && f[1] == 0xfa && f[2] == 0x03 && f[5] == 0x03 {
                return StepPart::level_in(f[6], Some(wired && f[7] == 1));
            }
            if f.len() < 14 || f[0] != 0x06 || f[1] != 0x05 || (f[7] == 0 && f[8] == 0) {
                StepPart::Skip
            } else {
                StepPart::level_in(f[13], None)
            }
        }
        Parser::BlackSharkV3(domain) => {
            if f.len() < 14
                || f[0] != 0x02
                || f[1] != 0x02
                || f[2] != 0x60
                || (f[9] != domain && f[9] != 0x80)
                || f[10] != 0x21
                || (f[11] != 0x01 && f[11] != 0x02)
                || f[12] != 0x01
            {
                StepPart::Skip
            } else if f[13] == 0 || f[13] > 100 {
                StepPart::Offline
            } else {
                StepPart::cap(f[13])
            }
        }
        Parser::RazerMediaTek(domain) => {
            if f.len() < 14
                || f[0] != 0x02
                || (f[2] & 0xe0) != 0x60
                || (f[9] != domain && f[9] != 0x80)
                || f[10] != 0x21
                || (f[11] != 0x01 && f[11] != 0x02)
                || f[12] != 0x01
            {
                StepPart::Skip
            } else if f[13] == 0 || f[13] > 100 {
                StepPart::Offline
            } else {
                StepPart::cap(f[13])
            }
        }
        Parser::RazerCharging(domain) => {
            if f.len() < 14
                || f[0] != 0x02
                || (f[2] & 0xe0) != 0x60
                || (f[9] != domain && f[9] != 0x80)
                || f[10] != 0x2a
                || (f[11] != 0x01 && f[11] != 0x02)
                || f[12] != 0x01
                || f[13] > 1
            {
                StepPart::Skip
            } else {
                StepPart::charging(f[13] == 1)
            }
        }
        Parser::RazerBarracudaChromaCharge => {
            if f.len() < 14 || f[0] != 0x02 || f[10] != 0x2a || f[12] != 0x01 || f[13] > 1 {
                StepPart::Skip
            } else {
                StepPart::charging(f[13] == 1)
            }
        }
        Parser::RazerBlackShark2020 => {
            if f.len() < 14 || f[0] != 0xff || f[1] != 0x0f || f[3] != 0xfe {
                return StepPart::Skip;
            }
            let mv = u16::from_be_bytes([f[12], f[13]]);
            if mv == 0 {
                return StepPart::Offline;
            }
            let nari = pid == 0x051c;
            if f[11] == 0x06 || (nari && f[9] == 0x06) {
                return StepPart::with_mv(100, Some(false), mv);
            }
            StepPart::with_mv(
                from_voltage(mv, LI_ION),
                Some(f[11] == 0x09 || (nari && f[9] == 0x05)),
                mv,
            )
        }
        Parser::RazerNariUltimate => {
            if f.len() < 15 || f[0] != 0xff || f[1] != 0x0f || f[3] != 0xfe {
                return StepPart::Skip;
            }
            let mv = u16::from_be_bytes([f[12], f[13]]);
            if mv == 0 {
                return StepPart::Offline;
            }
            if f[11] == 0x06 || f[9] == 0x06 {
                return StepPart::with_mv(100, Some(false), mv);
            }
            let cap = if (1..=100).contains(&f[14]) {
                f[14]
            } else {
                from_voltage(mv, LI_ION)
            };
            StepPart::with_mv(cap, Some(f[11] == 0x09 || f[9] == 0x05), mv)
        }
        Parser::BlackSharkV3x(cmd) => {
            if f.len() < 63
                || f[0] != 0x07
                || f[1] != 0x02
                || f[2] != 0x03
                || f[7] != 0x07
                || f[8] != cmd
            {
                return StepPart::Skip;
            }
            let xor = f[3..61].iter().fold(0u8, |a, &b| a ^ b);
            if xor != f[62] {
                return StepPart::Skip;
            }
            if cmd == 0x80 {
                if (1..=100).contains(&f[10]) {
                    StepPart::cap(f[10])
                } else {
                    StepPart::Offline
                }
            } else {
                StepPart::charging(f[10] == 1)
            }
        }
        Parser::RazerAiroha { cmd0, cmd1 } => {
            if f.len() < 11
                || f[0] != 0x02
                || f[1] != 0x02
                || f[2] != 0x60
                || f[7] != cmd0
                || f[8] != cmd1
            {
                return StepPart::Skip;
            }
            match (cmd0, cmd1) {
                (0x00, 0x87) => StepPart::Ack,
                (0x07, 0x80) => {
                    if f[10] == 0 {
                        StepPart::Offline
                    } else {
                        StepPart::cap(f[10])
                    }
                }
                (0x07, 0x84) => {
                    if f[10] > 5 {
                        StepPart::Skip
                    } else {
                        StepPart::charging(matches!(f[10], 1 | 4 | 5))
                    }
                }
                _ => StepPart::Skip,
            }
        }
        Parser::RazerHammerheadLink => {
            if f.len() < 11
                || f[0] != 0x02
                || f[1] != 0x02
                || f[2] != 0x02
                || f[7] != 0x18
                || f[8] != 0x9a
                || f[9] != 0x01
            {
                return StepPart::Skip;
            }
            let buds = f[10] & 0x03;
            if buds != 0 {
                ctx.buds = buds;
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::RazerHammerheadLevel => {
            if f.len() < 11
                || f[0] != 0x02
                || f[1] != 0x02
                || f[2] != 0x03
                || f[7] != 0x07
                || f[8] != 0x80
            {
                return StepPart::Skip;
            }
            let lvls = [
                if ctx.buds & 1 != 0 { f[9] } else { 0xff },
                if ctx.buds & 2 != 0 { f[10] } else { 0xff },
            ];
            match lvls.into_iter().filter(|&v| (1..=100).contains(&v)).min() {
                Some(v) => StepPart::cap(v),
                None => StepPart::Skip,
            }
        }
        Parser::LogiHidppVoltage { cmd0, cmd1, curve } => {
            if f.len() < 7 || (f[0] != 0x11 && f[0] != 0x10) {
                return StepPart::Skip;
            }
            if f[2] == 0xff {
                return if f[3] == cmd0 && f[4] == cmd1 {
                    StepPart::Offline
                } else {
                    StepPart::Skip
                };
            }
            if f[2] != cmd0 || f[3] != cmd1 {
                return StepPart::Skip;
            }
            let pts = curve.points();
            let mv = u16::from_be_bytes([f[4], f[5]]);
            if mv < pts.last().map_or(3200, |p| p.0) {
                return StepPart::Offline;
            }
            StepPart::with_mv(from_voltage(mv, pts), Some(f[6] == 0x03), mv)
        }
        Parser::EposBtd800 => {
            if f.len() < 19 || f[0] != 0x01 || f[1] != 0xeb || f[2] != 0xfe {
                return StepPart::Skip;
            }
            let len = usize::from(u16::from_le_bytes([f[9], f[10]]));
            if len < 4
                || 13 + len > f.len()
                || f[13] != 0x12
                || f[14] != 0
                || f[15] != 0x03
                || f[16] != 0
            {
                return StepPart::Skip;
            }
            if f[5] == 0x05 && f[6] == 0x30 {
                return StepPart::Offline;
            }
            if len < 6 || f[7] != 4 || epos_crc(&f[13..13 + len]) != f[11] || f[17] > 100 {
                return StepPart::Skip;
            }
            StepPart::cap(f[17])
        }
        Parser::StrixGo => strix_go(f),
        Parser::StrixGoCable => match strix_go(f) {
            StepPart::Reading { capacity, mv, .. } => StepPart::Reading {
                capacity,
                charging: Some(true),
                mv,
            },
            other => other,
        },
        Parser::AsusDelta2Level => {
            if f.len() < 9 || f[0] != 0xcc {
                StepPart::Skip
            } else if (f[1] == 0xff && f[2] == 0xaa)
                || (f[1] == 0x12 && f[2] == 0x07 && f[5] == 0xff && f[6] == 0xaa)
            {
                StepPart::Offline
            } else if f[1] != 0x12 || f[2] != 0x07 || f[6] > 100 {
                StepPart::Skip
            } else {
                StepPart::cap(f[6])
            }
        }
        Parser::AsusDelta2Charge => {
            if f.len() < 6 || f[0] != 0xcc {
                StepPart::Skip
            } else if f[1] == 0xff && f[2] == 0xaa {
                StepPart::Ack
            } else if f[1] != 0x12 || f[2] != 0x08 {
                StepPart::Skip
            } else if f[5] == 0xff {
                StepPart::Ack
            } else {
                StepPart::charging(f[5] == 1)
            }
        }
        Parser::AsusCetraSpeedNovaLevel => {
            if f.len() < 9 || f[0] != 0xcc {
                StepPart::Skip
            } else if f[1] == 0xff && f[2] == 0xaa {
                StepPart::Offline
            } else if f[1] != 0x12 || f[2] != 0x07 {
                StepPart::Skip
            } else if f[5] == 0xff && f[6] == 0xaa {
                StepPart::Offline
            } else {
                lowest_buds(&[f[6], f[7]], None)
            }
        }
        Parser::AsusCetraSpeedNovaCharge => {
            if f.len() < 6 || f[0] != 0xcc {
                StepPart::Skip
            } else if f[1] == 0xff && f[2] == 0xaa {
                StepPart::Ack
            } else if f[1] != 0x12 || f[2] != 0x08 {
                StepPart::Skip
            } else if f[5] == 0xff {
                StepPart::Ack
            } else {
                StepPart::charging((f[5] & 0x03) != 0)
            }
        }
        Parser::AsusCetraOpenLevel => {
            if f.len() < 8 || f[0] != 0xcc {
                StepPart::Skip
            } else if f[1] == 0xff && f[2] == 0xaa {
                StepPart::Offline
            } else if f[1] != 0x12 || f[2] != 0x12 {
                StepPart::Skip
            } else {
                lowest_buds(&[f[5], f[6]], None)
            }
        }
        Parser::AsusCetraOpenCharge => {
            if f.len() < 6 || f[0] != 0xcc || f[1] != 0x12 || f[2] != 0x11 {
                StepPart::Skip
            } else {
                StepPart::charging((f[5] & 0x03) != 0)
            }
        }
        Parser::AsusDelta2XLevel => {
            if f.len() < 6 || f[0] != 0xcc {
                StepPart::Skip
            } else if f[1] == 0xff && f[2] == 0xaa {
                StepPart::Offline
            } else if f[1] != 0x12 || f[2] != 0x12 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[5], None)
            }
        }
        Parser::AsusDelta2XCharge => {
            if f.len() < 6 || f[0] != 0xcc || f[1] != 0x12 || f[2] != 0x11 {
                StepPart::Skip
            } else {
                StepPart::charging(f[5] == 1)
            }
        }
        Parser::AsusTufH3 => {
            if f.len() < 13 || f[0] != 0xff || f[1] != 0x12 || f[3] != 0xfe || f[9] == 0x0a {
                return StepPart::Skip;
            }
            let mv = u16::from_le_bytes([f[11], f[12]]);
            if !(2500..=4500).contains(&mv) {
                return if mv == 0 {
                    StepPart::Offline
                } else {
                    StepPart::Skip
                };
            }
            let q = ((from_voltage(mv, LI_ION) as u16).div_ceil(25) * 25).min(100) as u8;
            StepPart::with_mv(q, Some(f[9] == 0x05), mv)
        }
        Parser::CenturionBridgeIndex => {
            if f.len() < 12 || f[0] != 0x50 || f[1] != 0x23 {
                StepPart::Skip
            } else if centurion_off(f) {
                StepPart::Offline
            } else if f[4] != 0x03 || f[5] != 0x10 || f[9] != 0x00 || f[10] != 0x0a || f[11] == 0 {
                StepPart::Skip
            } else {
                ctx.battery_idx = f[11];
                StepPart::Ack
            }
        }
        Parser::CenturionBridgeLevel(at) => {
            if f.len() < 14 || f[0] != 0x50 || f[1] != 0x23 {
                StepPart::Skip
            } else if centurion_off(f) {
                StepPart::Offline
            } else if f[4] != 0x03 || f[5] != 0x10 || f[9] != ctx.battery_idx || f[10] != 0x0a {
                StepPart::Skip
            } else {
                StepPart::level_in(f[at], Some(f[13] == 1 || f[13] == 2))
            }
        }
        Parser::CenturionG325Fallback => {
            if f.len() < 14
                || f[0] != 0x50
                || f[1] != 0x23
                || f[2] != 0x0b
                || f[5] != 0x10
                || f[9] != 0x07
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[12], Some(f[13] == 1 || f[13] == 2))
            }
        }
        Parser::CenturionCableIndex => {
            if f.len() < 7
                || f[0] != 0x50
                || f[1] != 0x23
                || f[2] == 0x05
                || f[4] != 0x00
                || f[5] != 0x0a
                || f[6] == 0
            {
                StepPart::Skip
            } else {
                ctx.battery_idx = f[6];
                StepPart::Ack
            }
        }
        Parser::CenturionCableLevel => {
            if f.len() < 9
                || f[0] != 0x50
                || f[1] != 0x23
                || f[4] != ctx.battery_idx
                || f[5] != 0x0a
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[6], Some(f[8] == 1 || f[8] == 2))
            }
        }
        Parser::LogiProX2Index => {
            if f.len() < 11 || f[0] != 0x51 {
                StepPart::Skip
            } else if f[1] == 0x05 && f[4] == 0x00 && f[6] == 0x00 {
                StepPart::Offline
            } else if f[3] != 0x03 || f[4] != 0x10 || f[8] != 0x00 || f[9] != 0x0a || f[10] == 0 {
                StepPart::Skip
            } else {
                ctx.battery_idx = f[10];
                StepPart::Ack
            }
        }
        Parser::LogiProX2Level => {
            if f.len() < 13 || f[0] != 0x51 {
                StepPart::Skip
            } else if f[1] == 0x05 && f[4] == 0x00 && f[6] == 0x00 {
                StepPart::Offline
            } else if f[3] != 0x03 || f[4] != 0x10 || f[8] != ctx.battery_idx || f[9] != 0x0a {
                StepPart::Skip
            } else {
                StepPart::level_in(f[10], Some(f[12] == 1 || f[12] == 2))
            }
        }
        Parser::LogiProX2Legacy => {
            if f.len() < 13 || f[0] != 0x51 {
                StepPart::Skip
            } else if f[1] == 0x05 && f[6] == 0x00 {
                StepPart::Offline
            } else if f[1] != 0x0b || f[8] != 0x04 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[10], Some(f[12] == 0x02))
            }
        }
        Parser::Gsky => {
            let o = if f.first() == Some(&0x05) {
                0
            } else if f.get(1) == Some(&0x05) {
                1
            } else {
                return StepPart::Skip;
            };
            if f.len() < o + 9
                || f[o + 1] != 0xa1
                || f[o + 2] != 0x01
                || f[o + 3] != 0x0a
                || f[o + 5] != 0x8b
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[o + 8], None)
            }
        }
        Parser::Maono => {
            let i = if f.first() == Some(&0xc4) {
                0
            } else if f.len() >= 2 && (f[0] == 0x4b || f[0] == 0x00) && f[1] == 0xc4 {
                1
            } else {
                return StepPart::Skip;
            };
            if f.len() < i + 9 {
                return StepPart::Skip;
            }
            let len = usize::from(u16::from_le_bytes([f[i + 1], f[i + 2]]));
            if len < 11 || f[i + 3] != 0x00 || (f[i + 4] != 0x03 && f[i + 4] != 0x04) {
                return StepPart::Skip;
            }
            let limit = f.len().min(i + len);
            let mut cap: Option<u8> = None;
            let mut chg: Option<bool> = None;
            let mut off = false;
            let mut k = i + 5;
            while k + 3 < limit {
                let id = u16::from_le_bytes([f[k], f[k + 1]]);
                if id == 0x0042 {
                    if (1..=100).contains(&f[k + 2]) {
                        cap = Some(f[k + 2]);
                    } else {
                        off = true;
                    }
                } else if id == 0x0049 && (cap.is_some() || off) {
                    chg = Some(f[k + 2] == 1);
                }
                k += 4;
            }
            if off && cap.is_none() {
                StepPart::Offline
            } else if cap.is_some() {
                StepPart::Reading {
                    capacity: cap,
                    charging: chg,
                    mv: None,
                }
            } else {
                StepPart::Skip
            }
        }
        Parser::RedragonLink => {
            if f.len() < 3 || f[0] != 0x05 || f[1] != 0x80 {
                StepPart::Skip
            } else if f[2] == 0x01 {
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::RedragonPower => {
            if f.len() < 4 || f[0] != 0x05 || f[1] != 0x90 || (f[2] != 0x10 && f[2] != 0x11) {
                StepPart::Skip
            } else {
                StepPart::level_in(f[3], Some(f[2] == 0x10 && f[3] < 100))
            }
        }
        Parser::YealinkBt51 => {
            if f.len() < 15
                || f[0] != 0xc8
                || (f[1] >> 3) != 7
                || (f[1] & 1) == 0
                || (f[1] & 4) != 0
                || (u16::from_le_bytes([f[2], f[3]]) & 0x3ff) < 16
                || f[4] != 0x0a
                || f[5] != 0x00
                || f[8] != 0x02
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[13], Some(f[14] == 1))
            }
        }
        Parser::GenesisZircon => {
            if f.len() < 7 || f[3] != 0x48 {
                return StepPart::Skip;
            }
            if f[4] == 0 && f[5] == 0 && f[6] == 0 {
                return StepPart::Offline;
            }
            let mv = (u32::from(u16::from_le_bytes([f[4], f[5]])) * 990 / 240) as u16;
            let cap = GENESIS_STEPS
                .iter()
                .find(|&&(v, _)| mv >= v)
                .map_or(10, |&(_, p)| p);
            StepPart::both(cap, f[6] != 0)
        }
        Parser::SmxBonobo => smx_bonobo(f),
        Parser::SmxBonoboCable => match smx_bonobo(f) {
            StepPart::Reading { capacity, mv, .. } => StepPart::Reading {
                capacity,
                charging: Some(true),
                mv,
            },
            other => other,
        },
        Parser::MelGeek => {
            let o = [1usize, 0].into_iter().find(|&i| {
                f.len() >= i + 2
                    && ((f[i] == 0x10 && f[i + 1] == 0x60) || (f[i] == 0xf0 && f[i + 1] == 0xb0))
            });
            let Some(o) = o else {
                return StepPart::Skip;
            };
            if f.len() < o + 11 {
                return StepPart::Skip;
            }
            let cur = if f[o + 2] > 19 && f.len() >= o + 17 {
                u16::from_le_bytes([f[o + 15], f[o + 16]])
            } else {
                0
            };
            StepPart::level_in(f[o + 10], Some(f[o + 9] == 8 || (cur > 0 && cur < 0x8000)))
        }
        Parser::Jabra => {
            if f.len() < 9 || f[0] != 0x05 || (f[4] >> 6) != 3 || f[3] != 0x5a {
                return StepPart::Skip;
            }
            if f[5] == 0xfe {
                return if matches!(f[6], 0xf3..=0xf5) {
                    StepPart::Offline
                } else {
                    StepPart::Skip
                };
            }
            if f[5] != 0x12 || f[6] != 0x02 {
                return StepPart::Skip;
            }
            StepPart::level_in(f[8], Some((f[7] & 0x01) != 0))
        }
        Parser::LenovoVoip => {
            if f.len() < 8 || f[0] != 0x27 || f[1] != 0x01 {
                StepPart::Skip
            } else if f[2] != 0 {
                StepPart::Offline
            } else {
                StepPart::level_in(f[7], None)
            }
        }
        Parser::LogiG321 => {
            if f.len() < 15 || f[0] != 0x27 || f[1] != 0x2b || f[2] != 0x00 || f[3] != 0x0b {
                StepPart::Skip
            } else {
                StepPart::level_in(f[14], None)
            }
        }
        Parser::PolyBt600 => {
            if f.len() < 14
                || f[0] != 0x07
                || f[1] != 0x01
                || f[2] != 0x01
                || f[3] != 0x10
                || f[5] != 0x02
                || f[8] != 0x03
                || f[9] != 0x0a
                || f[10] != 0x1a
                || f[12] < 2
                || f[11] >= f[12]
            {
                StepPart::Skip
            } else {
                let pct = (f32::from(f[11]) / f32::from(f[12] - 1) * 100.0).round() as u8;
                StepPart::both(pct.min(100), f[13] != 0)
            }
        }
        Parser::PolyBt700 => {
            if f.len() < 14
                || f[1] != 0x01
                || f[2] != 0x01
                || f[3] != 0x10
                || f[5] != 0x02
                || f[8] != 0x03
                || f[9] != 0x0a
                || f[10] != 0x1a
                || f[12] < 2
                || f[11] >= f[12]
            {
                StepPart::Skip
            } else {
                let pct = (f32::from(f[11]) / f32::from(f[12] - 1) * 100.0).round() as u8;
                StepPart::both(pct.min(100), f[13] != 0)
            }
        }
        Parser::JblV1Link => {
            if f.len() < 2 || f[0] != 0x68 {
                StepPart::Skip
            } else if f[1] == 1 {
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::JblV1Level => {
            if f.len() < 2 || f[0] != 0x49 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[1], None)
            }
        }
        Parser::ApexProLink => {
            if f.len() < 2 || f[0] != 0xbc {
                StepPart::Skip
            } else if f[1] == 0x01 {
                StepPart::Ack
            } else {
                StepPart::Offline
            }
        }
        Parser::ApexProLevel(cmd) => {
            if f.len() < 2 || f[0] != cmd {
                StepPart::Skip
            } else {
                aerox_battery(f)
            }
        }
        Parser::EvgaX20 => {
            if f.len() < 9 {
                StepPart::Skip
            } else if f[1] == 0xa4 {
                StepPart::Offline
            } else if f[1] != 0xa1 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8], Some(f[7] == 1))
            }
        }
        Parser::AtkHechiLink => {
            if f.len() < 5 || f[0] != 0x0b || f[1] != 0x14 {
                StepPart::Skip
            } else if f[4] == 0 {
                StepPart::Offline
            } else {
                StepPart::Ack
            }
        }
        Parser::AtkHechiLevel => {
            if f.len() < 19 || f[0] != 0x0b || f[1] != 0x13 || f[18] < 1 {
                StepPart::Skip
            } else {
                StepPart::both(f[18].min(100), f[17] == 1)
            }
        }
        Parser::DareuTg => {
            let g = if f.len() == 65 || (!f.is_empty() && (f[0] == 0x0a || (f[0] & 0x0f) == 0)) {
                &f[1..]
            } else {
                f
            };
            if g.len() < 9
                || (g[0] & 0x0f) != 2
                || g[2] != 0x07
                || g[3] != 0x80
                || g[7] > 100
                || g[8] > 100
            {
                return StepPart::Skip;
            }
            let chg = g[6] == 1 || g[6] == 2;
            if g[7] == 0 {
                if chg {
                    StepPart::charging(true)
                } else {
                    StepPart::Offline
                }
            } else {
                StepPart::both(g[7], chg)
            }
        }
        Parser::Akko25a7Mode => {
            let g = if f.first() == Some(&0) { &f[1..] } else { f };
            if g.len() >= 2 && g[0] == 0xaa && g[1] == 0x55 {
                StepPart::Ack
            } else {
                StepPart::Skip
            }
        }
        Parser::Akko25a7Battery => {
            let g = if f.first() == Some(&0) { &f[1..] } else { f };
            if g.len() < 4 || g[0] > 1 || g[1] < 1 || g[1] > 100 || g[2] > 1 || g[3] > 1 {
                StepPart::Skip
            } else if g[0] == 1 && g[2] == 0 {
                StepPart::both(g[1], false)
            } else {
                StepPart::Offline
            }
        }
        Parser::Royalaxe25a7 => {
            let g = if f.first() == Some(&0) { &f[1..] } else { f };
            if g.len() < 6 || g[1] < 1 || g[1] > 100 || g[2] > 1 {
                StepPart::Skip
            } else if g[0] == 0 {
                StepPart::Offline
            } else if g[0] == 1 && g[3] == 1 && g[4] == 0 && g[5] == 1 {
                StepPart::both(g[1], g[2] == 1)
            } else {
                StepPart::Skip
            }
        }
        Parser::Shinetek(wired) => {
            if f.len() < 8
                || f[0] != 0xaa
                || f[1] != 0x55
                || f[2] != 0xcc
                || f[3] != 0x33
                || f[4] != 0x0e
            {
                return StepPart::Skip;
            }
            if f[6] == 0 {
                return if wired {
                    StepPart::Skip
                } else {
                    StepPart::Offline
                };
            }
            if f[6] > 3 {
                return StepPart::Skip;
            }
            StepPart::level_in(f[5], (f[7] == 1).then_some(true))
        }
        Parser::AtkEvisionStart => {
            if f.len() < 10 || f[0] != 0xaa || f[5] != 0x01 || f[6] != 0 {
                StepPart::Skip
            } else if f[2] == 0xff {
                StepPart::Offline
            } else {
                StepPart::Ack
            }
        }
        Parser::AtkEvisionPower => {
            if f.len() < 10 || f[0] != 0xaa || f[5] != 0x02 || f[6] != 0 {
                return StepPart::Skip;
            }
            if f[2] == 0xff {
                return StepPart::Offline;
            }
            let chg = f[9] == 2;
            if f[8] == 0 && !chg {
                StepPart::Offline
            } else if f[8] == 0 {
                StepPart::charging(true)
            } else {
                StepPart::both(f[8].min(100), chg)
            }
        }
        Parser::PmoAck => {
            if f.len() >= 9 && f[0] == 0xaa && f[1] == 0x10 && f[7] == 0x55 {
                StepPart::Ack
            } else {
                StepPart::Skip
            }
        }
        Parser::PmoLevel => {
            if f.len() < 9 || f[0] != 0xaa || f[1] != 0x30 || f[7] != 0x55 || f[8] < 1 {
                StepPart::Skip
            } else {
                StepPart::both(f[8].min(100), f.get(9).is_some_and(|&v| v > 0))
            }
        }
        Parser::PmoCableLevel => {
            if f.len() < 9 || f[0] != 0xaa || f[1] != 0x30 || f[7] != 0x55 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8], Some(true))
            }
        }
        Parser::Keychron1k => {
            if f.len() < 13 || f[0] != 0x51 || f[1] != 0x06 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[11], Some((f[12] & 3) != 0))
            }
        }
        Parser::AtkDuckbill => {
            if f.len() < 7 || f[0] != 0x02 || f[3] != 0x01 {
                StepPart::Skip
            } else if f[6] == 2 {
                StepPart::Offline
            } else {
                StepPart::level_in(f[5], Some(f[6] == 1))
            }
        }
        Parser::MchoseV3 => {
            if f.len() < 21 || f[0] != 0x4d || f[4] != 0x00 || f[5] != 0x09 || f[8] == 0xff {
                StepPart::Skip
            } else {
                StepPart::level_in(f[20], Some(f[19] == 1))
            }
        }
        Parser::VgnExtreme => {
            if f.len() < 4 || f[0] != 0xa0 || f[1] != 0x02 || f[2] != 0x25 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[3], None)
            }
        }
        Parser::VgnKing => {
            if f.len() < 18 || f[0] != 0x20 || f[8] != 0x08 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[17], None)
            }
        }
        Parser::PulsarFusion2(reg) => {
            if f.len() < 8 || f[2] != 0x08 || f[3] != reg {
                return StepPart::Skip;
            }
            if f[1] == 0x05 {
                return StepPart::Offline;
            }
            if f[1] != 0x01 {
                return StepPart::Skip;
            }
            if reg == 0x81 {
                if f[7] == 0xff {
                    StepPart::Offline
                } else {
                    StepPart::level_in(f[7], None)
                }
            } else {
                StepPart::charging(f[7] == 1)
            }
        }
        Parser::Zebronics => {
            if f.len() < 6 || f[0] != 0x06 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[5], None)
            }
        }
        Parser::Aerox3Gen2(op) => {
            if f.len() < 3 || f[0] != op || f[2] == 0xff || f[2] > 100 {
                StepPart::Skip
            } else if f[2] == 0 {
                StepPart::Offline
            } else {
                StepPart::both(f[2], f[1] == 1)
            }
        }
        Parser::Rival650 => {
            if f.len() < 3 {
                StepPart::Skip
            } else if f[0] == 0 || f[0] > 100 || (f[0] == 0x40 && f[1] == 0xff) {
                StepPart::Offline
            } else {
                StepPart::both(f[0], f[2] != 0)
            }
        }
        Parser::Rival650Cable => {
            if f.len() < 3 || f[0] == 0 || f[0] > 100 || (f[0] == 0x40 && f[1] == 0xff) {
                StepPart::Skip
            } else {
                StepPart::both(f[0], f[2] != 0)
            }
        }
        Parser::RivalPro => {
            if f.len() < 3 || f[0] != 0x92 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[2], None)
            }
        }
        Parser::AsusStrixCarry => {
            if f.len() >= 2 && f[0] == 0xff && f[1] == 0xaa {
                StepPart::Offline
            } else if f.len() < 7 || f[0] != 0x12 || f[1] != 0x07 || !(1..=4).contains(&f[6]) {
                StepPart::Skip
            } else {
                StepPart::cap(f[6] * 25)
            }
        }
        Parser::AsusRaikiri2 => {
            if f.len() >= 3 && f[0] == 0xb0 && f[1] == 0xff && f[2] == 0xaa {
                StepPart::Offline
            } else if f.len() < 11 || f[0] != 0xb0 || f[1] != 0x12 || f[2] != 0x04 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[5], Some(f[10] == 1))
            }
        }
        Parser::MsiVersaPro => {
            if f.len() < 10 || f[6] != 0x05 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8], Some(f[9] == 0x01))
            }
        }
        Parser::NzxtLiftElite => {
            if f.len() < 27 || f[0] != 0x4e || f[1] != 0x02 || f[2] != 0x97 {
                return StepPart::Skip;
            }
            let lvl = u16::from_le_bytes([f[17], f[18]]);
            if (1..=100).contains(&lvl) {
                StepPart::both(lvl as u8, (f[22] & 1) != 0)
            } else {
                StepPart::Skip
            }
        }
        Parser::CoolerMasterMm => {
            if f.len() < 12 || f[0] != 0x47 || f[1] != 0x81 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[10], Some(f[11] != 0))
            }
        }
        Parser::VaxeeLevel | Parser::VaxeeLevelCable => {
            if f.len() < 6 || f[0] != 0x0e || f[1] != 0xa5 || f[2] != 0x0b || f[3] == 0x03 {
                StepPart::Skip
            } else if (1..=20).contains(&f[5]) {
                if matches!(parser, Parser::VaxeeLevelCable) {
                    StepPart::both(f[5] * 5, true)
                } else {
                    StepPart::cap(f[5] * 5)
                }
            } else {
                StepPart::Skip
            }
        }
        Parser::VaxeeChargeEq1 | Parser::VaxeeChargeNonZero => {
            if f.len() < 6 || f[0] != 0x0e || f[1] != 0xa5 || f[2] != 0x10 || f[3] == 0x03 {
                StepPart::Skip
            } else {
                let chg = if matches!(parser, Parser::VaxeeChargeEq1) {
                    f[5] == 1
                } else {
                    f[5] != 0
                };
                StepPart::charging(chg)
            }
        }
        Parser::CrocirisX7 => {
            if f.len() < 8 || f[0] != 0x55 || f[1] != 0x12 {
                StepPart::Skip
            } else if (f[7] & 0x0f) != 1 || f[5] == 0 {
                StepPart::Offline
            } else if f[5] > 100 {
                StepPart::Skip
            } else {
                StepPart::both(f[5], f[4] != 0)
            }
        }
        Parser::DarkrimShadow => {
            if f.len() < 12 || f[0] != 0xfe || f[1] != 0x03 || f[2] != 0x10 || f[4] != 0x02 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[11] & 0x7f, Some((f[11] & 0x80) != 0))
            }
        }
        Parser::Ninjutso(cmd) => {
            if f.len() < 9 || f[0] != 0x06 || f[1] != cmd {
                return StepPart::Skip;
            }
            match cmd {
                0x13 => {
                    if f[8] == 1 {
                        StepPart::Ack
                    } else {
                        StepPart::Offline
                    }
                }
                0x12 => StepPart::level_in(f[8], None),
                0x11 => StepPart::charging(f[8] != 0),
                _ => StepPart::Skip,
            }
        }
        Parser::GwolvesOld => {
            for o in 0..=2 {
                if f.len() >= o + 6 && f[o] == 0xa1 && f[o + 1] == 0x02 && f[o + 2] == 0x8f {
                    return StepPart::level_in(f[o + 5], Some(f[o + 4] == 1));
                }
                if f.len() >= o + 3 && f[o] == 0xa0 && f[o + 1] == 0x02 && f[o + 2] == 0x8f {
                    return StepPart::Offline;
                }
            }
            StepPart::Skip
        }
        Parser::GwolvesNew => {
            for o in 0..=1 {
                if f.len() >= o + 8
                    && (f[o] == 0xa1 || f[o] == 0xa2)
                    && f[o + 3] == 0x02
                    && f[o + 5] == 0x83
                {
                    return StepPart::level_in(f[o + 7], Some(f[o + 6] == 1));
                }
            }
            StepPart::Skip
        }
        Parser::Yxt(on_cable) => yxt_battery(f, on_cable),
        Parser::YxtCy => {
            if f.get(2) == Some(&0x10) {
                yxt_battery(f, false)
            } else {
                StepPart::Skip
            }
        }
        Parser::DeluxM800 => {
            if f.len() < 20 || f[0] != 0x0c || f[2] != 0x20 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[18], Some(f[19] == 1))
            }
        }
        Parser::Rival3 => {
            if f.len() < 3 {
                StepPart::Skip
            } else if f[0] > 100 || f[1] == 0xff {
                StepPart::Offline
            } else if f[0] == 0 || f[1] != 0 || (pid == 0x1830 && f[2] > 1) {
                StepPart::Skip
            } else {
                StepPart::both(f[0], f[2] != 0)
            }
        }
        Parser::AeroxMouse(echo) => {
            if f.len() < 2 {
                StepPart::Skip
            } else if f[0] == 0x40 && f[1] == 0xff {
                StepPart::Offline
            } else if f[0] != echo {
                StepPart::Skip
            } else {
                aerox_battery(f)
            }
        }
        Parser::Finalmouse(report) => {
            if f.len() < 5 || f[0] != report || usize::from(f[1]) != usize::from(f[3]) + 2 {
                return StepPart::Skip;
            }
            let cmd = f[2] & 0x7f;
            let len = usize::from(f[3]);
            let from_mv = |mv: u16, chg: Option<bool>| {
                if (2500..=4600).contains(&mv) {
                    StepPart::with_mv(from_voltage(mv, FINALMOUSE_CURVE), chg, mv)
                } else {
                    StepPart::Skip
                }
            };
            match cmd {
                0x24 if len >= 1 => {
                    if f[4] == 0 {
                        StepPart::Offline
                    } else {
                        StepPart::Skip
                    }
                }
                0x25 if len >= 1 => {
                    ctx.fm_charging = Some(f[4] == 1);
                    StepPart::Skip
                }
                0x26 if len >= 1 => {
                    if len >= 3 && f.len() >= 7 && f[4] == 0 && f[5] == 0 && f[6] == 0 {
                        return StepPart::Skip;
                    }
                    if f[4] <= 100 {
                        StepPart::Reading {
                            capacity: Some(f[4]),
                            charging: ctx.fm_charging,
                            mv: None,
                        }
                    } else if len >= 3 && f.len() >= 7 {
                        from_mv(u16::from_le_bytes([f[5], f[6]]), ctx.fm_charging)
                    } else {
                        StepPart::Skip
                    }
                }
                0x05 if len >= 2 && f.len() >= 6 => {
                    from_mv(u16::from_le_bytes([f[4], f[5]]), ctx.fm_charging)
                }
                _ => StepPart::Skip,
            }
        }
        Parser::FractalScape => {
            if f.len() < 20 || f[0] != 0x02 || f[1] != 0xf1 || f[2] != 0x21 || f[3] != 0 {
                StepPart::Skip
            } else if f[19] != 1 {
                StepPart::Offline
            } else {
                StepPart::level_in(f[15], f.get(23).map(|&v| v == 1))
            }
        }
        Parser::FractalScapeCable => {
            if f.len() < 24 || f[0] != 0x02 || f[1] != 0xf1 || f[2] != 0x21 || f[3] != 0 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[15], Some(f[23] == 1))
            }
        }
        Parser::SonixCable => {
            if f.len() < 27 || f[0] != 0x55 || f[1] != 0x10 || f[3] != 0 || f[4] != 0 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[25], Some(f[26] == 1 || f[26] == 2))
            }
        }
        Parser::SonixMouse => {
            if f.len() < 5 || f[0] != 0x55 {
                StepPart::Skip
            } else if f[1] == 0xfb && f[2] == 0x02 {
                StepPart::level_in(f[4], Some(f[3] == 1))
            } else if f.len() >= 27 && f[1] == 0xa0 {
                StepPart::level_in(f[25], Some(f[26] == 1))
            } else {
                StepPart::Skip
            }
        }
        Parser::BytechMouseAck => {
            if f.len() >= 2 && f[0] == 0x08 && f[1] == 0xfd {
                StepPart::Ack
            } else {
                StepPart::Skip
            }
        }
        Parser::BytechMouseLevel => {
            if f.len() < 7 || f[0] != 0x08 || (f[1] != 0x29 && f[2] != 0) || (f[3] & 0x10) != 0 {
                return StepPart::Skip;
            }
            if f[1] == 0x29 && f[2] == 0x05 {
                return StepPart::level_in(f[5] & 0x7f, Some(f[5] >= 0x80));
            }
            if f[1] != 0x02 || (f[4] & 0x80) != 0 || f.len() < 8 {
                return StepPart::Skip;
            }
            if f[6] != 1 {
                StepPart::Offline
            } else {
                StepPart::level_in(f[7] & 0x7f, Some(f[7] >= 0x80))
            }
        }
        Parser::AtkHfdLink => {
            if f.len() < 3 || (f[0] != 0xaa && f[0] != 0x55) || f[1] != 0xfd {
                StepPart::Skip
            } else if f[2] == 1 {
                StepPart::Ack
            } else if f[2] == 2 {
                StepPart::Offline
            } else {
                StepPart::Skip
            }
        }
        Parser::AtkHfdLevel => {
            if f.len() < 5 || f[0] != 0x02 || f[1] != 0x96 || f[2] != 0x24 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[3], Some(f[4] != 0))
            }
        }
        Parser::Rainy75V2 => {
            if f.len() < 6
                || f[0] != 0xbe
                || f[1] != 0xbb
                || !matches!(f[2], 0x06 | 0x00 | 0x0a | 0x0e)
                || f[5] != 0xed
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[3], Some(f[4] == 2))
            }
        }
        Parser::HyzenLink => {
            if f.len() < 9 || f[0] != 0x04 || f[3] != 0xaa {
                StepPart::Skip
            } else {
                if f[8] == 0 {
                    ctx.hyzen_off = true;
                }
                StepPart::Ack
            }
        }
        Parser::HyzenLevel(receiver) => {
            if f.len() < 9 || f[0] != 0x04 || f[3] != 0x1a {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8], (!receiver).then_some(true))
            }
        }
        Parser::AulaF68 => {
            if f.len() < 10 || f[0] != 0x06 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8], Some((f[9] >> 4) == 1))
            }
        }
        Parser::Ch585 => {
            if f.len() < 5
                || f[0] != 0x03
                || !matches!(f[1], 0x53 | 0x51)
                || (f[2] != 0x40 && f[2] != 0x41)
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[4], Some(f[3] == 3))
            }
        }
        Parser::SoraV2(wired) => {
            if f.len() < 13 || f[0] != 0x05 || f[1] != 0x15 || f[9] > 100 {
                return StepPart::Skip;
            }
            if f[9] == 0 && f[10] == 0 && f[11] == 0 && f[12] == 0 {
                return StepPart::Skip;
            }
            if !wired && f[12] == 0 {
                return StepPart::Skip;
            }
            StepPart::both(if f[9] == 0 { 100 } else { f[9] }, f[10] != 0)
        }
        Parser::Scyrox395a => {
            if f.len() < 63 || f[0] != 0x08 || f[1] != 0x2e || f[62] != 0 {
                StepPart::Skip
            } else if f[6] != 1 {
                if f[4] != 0 {
                    StepPart::Offline
                } else {
                    StepPart::Skip
                }
            } else {
                StepPart::level_in(f[4], Some(f[5] == 1))
            }
        }
        Parser::PulsarChosenX => {
            if f.first() == Some(&0xa3) {
                StepPart::Offline
            } else if f.len() < 7 || f[0] != 0xb4 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[1], Some(f[6] == 1))
            }
        }
        Parser::Darmoshark8k => {
            if f.len() >= 64 && f[0] == 0x01 && f[2] == 0x87 && f[3] == 0x03 && f[4] == 0 {
                StepPart::Offline
            } else {
                nordic_battery(f)
            }
        }
        Parser::Triaina | Parser::TriainaCable => {
            if f.len() < 64 || (f[0] & 0x3f) != 0x01 || (f[3] != 1 && f[3] != 3) {
                StepPart::Skip
            } else if f[4] != 1 {
                StepPart::Offline
            } else {
                StepPart::level_in(
                    f[11],
                    matches!(parser, Parser::TriainaCable).then_some(true),
                )
            }
        }
        Parser::AulaMouse => {
            if f.len() < 20 || f[0] != 0x0b || f[1] != 0x81 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[18], Some(f[17] == 1 && f[19] != 1))
            }
        }
        Parser::AulaSc580 => {
            if f.len() < 22 || f[0] != 0x0c || f[2] != 0x20 || f[3] != 0 || f[6] == 0 || f[21] == 0
            {
                StepPart::Skip
            } else {
                StepPart::level_in(f[18], Some(f[19] == 1))
            }
        }
        Parser::ZowieEcCw(wired) => {
            if f.len() < 4 || f[3] != 0xec {
                return StepPart::Skip;
            }
            let mv = u16::from_le_bytes([f[0], f[1]]);
            if mv == 0 {
                return StepPart::Offline;
            }
            if !(2500..=4500).contains(&mv) || f[2] > 100 {
                return StepPart::Skip;
            }
            let cap = if f[2] > 0 {
                f[2]
            } else {
                from_voltage(mv, ZOWIE_CURVE)
            };
            StepPart::with_mv(cap, wired.then_some(true), mv)
        }
        Parser::HecateG5mPro => {
            if f.len() < 34 || f[0] != 0xa1 || f[1] != 0x02 || f[27] != 0x25 || f[31] != 0x26 {
                StepPart::Skip
            } else if f[29] == 0xbc {
                StepPart::Ack
            } else {
                StepPart::level_in(f[29], Some((f[33] == 1 || f[33] == 3) && f[29] < 100))
            }
        }
        Parser::InzoneMouse(idx) => {
            if f.len() < 5 || f[0] != 0xa0 || f[1] != idx || f[3] == 0 {
                return StepPart::Skip;
            }
            match idx {
                0x03 => match f[4] {
                    0xdd => StepPart::Offline,
                    0xcc => StepPart::Ack,
                    _ => StepPart::Skip,
                },
                0x04 => match f[4] {
                    0 => StepPart::cap(15),
                    1 => StepPart::cap(40),
                    2 => StepPart::cap(65),
                    3 => StepPart::cap(90),
                    _ => StepPart::Skip,
                },
                0x09 => StepPart::charging(f[4] == 1),
                _ => StepPart::Skip,
            }
        }
        Parser::RoccatKonePro => {
            if f.len() < 11 || f[0] != 0x90 || f[1] != 0x0a {
                StepPart::Skip
            } else if f[2] == 0x03 {
                StepPart::Offline
            } else if f[2] != 0x04 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[10], Some(f[6] == 1))
            }
        }
        Parser::XiaomiMiMouse4 => {
            let o = if f.first() == Some(&0x16) {
                0
            } else if f.get(1) == Some(&0x16) {
                1
            } else {
                return StepPart::Skip;
            };
            if f.len() < o + 4 || f[o + 1] != 0x02 || f[o + 2] != 0x01 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[o + 3], None)
            }
        }
        Parser::MchoseG3Old => {
            if f.len() < 4 || f[0] != 0x09 || f[1] != 0x0a {
                StepPart::Skip
            } else if f[2] == 0x02 && f[3] == 0 {
                StepPart::Offline
            } else if f[2] == 0x05 {
                StepPart::level_in(f[3], Some(false))
            } else {
                StepPart::Skip
            }
        }
        Parser::RapooSe => {
            if f.len() < 19 || f[0] != 0x08 || (f[18] & 0x80) == 0 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8], Some(f[7] == 2))
            }
        }
        Parser::RapooM510 => {
            if f.len() < 7 || f[0] != 0xbc || f[1] == 0xff || (f[5] != 1 && f[5] != 2) {
                StepPart::Skip
            } else {
                StepPart::level_in(f[6], Some(f[5] == 2))
            }
        }
        Parser::RapooUltraV2 => {
            if f.len() < 10 || f[0] != 0x04 || f[3] != 0xad || f[7] != 0 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8], Some(f[9] == 1))
            }
        }
        Parser::VgnRyCable => {
            if f.len() < 3 || (f.len() >= 9 && f[1] == 0x8a && f[8] == 0x75) {
                StepPart::Skip
            } else {
                StepPart::level_in(f[2], Some(true))
            }
        }
        Parser::RkMg6Pro => {
            if f.len() < 11
                || (f[0] & 0x1f) != 1
                || (f[1] & 0x0f) != 1
                || f[2] != 2
                || (f[3] & 0x10) == 0
            {
                return StepPart::Skip;
            }
            let lvl = u16::from_le_bytes([f[6], f[7]]);
            if (1..=100).contains(&lvl) {
                StepPart::both(lvl as u8, f[10] == 1)
            } else {
                StepPart::Skip
            }
        }
        Parser::IqunixQ101 => {
            if f.len() < 10 || f[0] != 0x82 {
                StepPart::Skip
            } else if f[9] != 1 {
                StepPart::Offline
            } else {
                StepPart::level_in(f[8] & 0x7f, Some(f[8] >= 0x80))
            }
        }
        Parser::IqunixQ101Cable => {
            if f.len() < 9 || f[0] != 0x82 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[8] & 0x7f, Some(f[8] >= 0x80))
            }
        }
        Parser::JblV3(key) => {
            if f.len() < 16
                || f[0] != 0x86
                || f[2] != 0xdd
                || f[3] != 0x01
                || (f[10] & 0x80) != 0
                || f[11] != key
                || f[12] != 0
                || (f[13] | f[14]) == 0
            {
                return StepPart::Skip;
            }
            if key == 0x35 {
                if (f[15] & 0x80) != 0 {
                    StepPart::Ack
                } else {
                    StepPart::Offline
                }
            } else {
                let raw = f[15] & 0x7f;
                if raw > 100 {
                    return StepPart::Skip;
                }
                let cap = if raw > 6 {
                    raw
                } else {
                    ((f32::from(raw) * 100.0 / 6.0).round() as u8).max(5)
                };
                StepPart::level_in(cap, Some((f[15] & 0x80) != 0))
            }
        }
        Parser::EposH3Pro(from) => {
            if f.len() < 19 || f[0] != 0x01 || f[1] != 0xeb || f[2] != 0xfe {
                return StepPart::Skip;
            }
            let len = usize::from(u16::from_le_bytes([f[9], f[10]]));
            if len < 4 || 13 + len > f.len() || f[13] != 0x12 || f[15] != 0x03 {
                return StepPart::Skip;
            }
            if f[5] == 0x05 && f[6] == 0x30 {
                return StepPart::Offline;
            }
            if len < 6 || f[7] != from || epos_crc(&f[13..13 + len]) != f[11] {
                return StepPart::Skip;
            }
            StepPart::level_in(f[17], None)
        }
        Parser::XpAir { target, cmd, op } => {
            if f.len() < 14 || f[0] != 0x06 || f[2] != cmd || f[3] != 0x08 {
                return StepPart::Skip;
            }
            match (cmd, op) {
                (0x00, 0x04) => StepPart::Ack,
                (0x00, 0x05) => {
                    if f[13] == 1 {
                        StepPart::Ack
                    } else {
                        StepPart::Offline
                    }
                }
                (0x44, 0x07) => {
                    if f[6] > 1 {
                        StepPart::Skip
                    } else {
                        StepPart::level_in(f[7], Some(target == 0 || f[6] == 0))
                    }
                }
                _ => StepPart::Skip,
            }
        }
        Parser::RoccatSynMax => {
            if f.len() < 11 || f[0] != 0x8a || f[1] != 0x83 || f[2] != 0x06 || f[3] != 0x02 {
                return StepPart::Skip;
            }
            let mv = u16::from_le_bytes([f[6], f[7]]);
            if !(2500..=4500).contains(&mv) {
                return StepPart::Skip;
            }
            StepPart::with_mv(from_voltage(mv, SYN_CURVE).max(1), Some(f[10] == 1), mv)
        }
        Parser::PulseExploreLink => {
            if f.len() < 2 || f[0] != 0x82 {
                StepPart::Skip
            } else if f[1] == 0 {
                StepPart::Offline
            } else {
                StepPart::Ack
            }
        }
        Parser::PulseExploreName => {
            if f.len() < 14 || f[0] != 0xa0 {
                StepPart::Skip
            } else if &f[1..14] != b"PULSE Explore" {
                StepPart::NoLevel
            } else {
                StepPart::Ack
            }
        }
        Parser::PulseExploreLevel => {
            if f.len() < 56 || f[0] != 0xb0 {
                StepPart::Skip
            } else {
                let nib = |n: u8| ((u16::from(n) * 100 + 7) / 15) as u8;
                lowest_buds(&[nib(f[55] & 0x0f), nib(f[55] >> 4)], None)
            }
        }
        Parser::HatorHeadsetLink => {
            if f.len() < 11 || f[0] != 0xce || f[2] != 0xaa || f[3] != 0xcc {
                return StepPart::Skip;
            }
            let on = if f[8] == 0x02 && f[9] <= 1 {
                Some(f[9])
            } else if f[1] == 0x09 && f[6] == 0 && f[9] == 0x02 && f[10] <= 1 {
                Some(f[10])
            } else {
                None
            };
            match on {
                Some(1) => StepPart::Ack,
                Some(0) => StepPart::Offline,
                _ => StepPart::Skip,
            }
        }
        Parser::HatorHeadsetLevel => {
            if f.len() < 11 || f[0] != 0xce || f[1] != 0xea || f[6] != 0xff || f[9] != 0x07 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[10] & 0x7f, Some((f[10] & 0x80) != 0))
            }
        }
        Parser::AkkoVerge(cmd) => {
            if f.len() < 5 || f[0] != 0x02 || f[1] != cmd || f[2] != 0x01 {
                StepPart::Skip
            } else if cmd == 0x10 {
                if f[4] == 1 {
                    StepPart::Ack
                } else {
                    StepPart::Offline
                }
            } else if f[3] != 0 {
                StepPart::Skip
            } else {
                StepPart::level_in(f[4], None)
            }
        }
        Parser::HecateBuds => {
            if f.len() < 8 || f[0] != 0xd0 || f[1] != 0x35 || f[2] != 0xbb || f[3] < 4 {
                return StepPart::Skip;
            }
            let b0 = if f[5] & 1 != 0 { f[6] } else { 0 };
            let b1 = if f[5] & 2 != 0 { f[7] } else { 0 };
            lowest_buds(
                &[b0 & 0x7f, b1 & 0x7f],
                Some((b0 & 0x80) != 0 || (b1 & 0x80) != 0),
            )
        }
        Parser::EdifierHaloSpace => {
            if f.len() < 8 || f[0] != 0x2f || f[1] != 0xbb || f[2] != 0xec || f[3] != 0xd0 {
                return StepPart::Skip;
            }
            let sum = f[1..7].iter().fold(0u8, |a, &b| a.wrapping_add(b));
            if sum != f[7] {
                StepPart::Skip
            } else {
                StepPart::level_in(f[6] ^ 0xa5, None)
            }
        }
        Parser::IkfV11 => {
            if f.len() < 14
                || f[0] != 0x03
                || f[1] != 0x55
                || (f[2] & 0x80) == 0
                || f[6] != 0xff
                || f[9] != 0x0c
            {
                return StepPart::Skip;
            }
            let end = 9 + usize::from(f[8]);
            if f.get(end) != Some(&0xaa) {
                StepPart::Skip
            } else {
                StepPart::level_in(f[10], None)
            }
        }
        Parser::VgnSirenV2 => {
            if f.len() < 5 || f.len() >= 64 || f[0] != 0x02 || f[1] != 0x0b || f[2] != 0x01 {
                StepPart::Skip
            } else if f[4] == 0xff {
                StepPart::cap(10)
            } else if f[4] <= 9 {
                StepPart::cap((f[4] + 1) * 10)
            } else {
                StepPart::Skip
            }
        }
        Parser::HollylandLarkA1 => {
            if f.len() < 11 || f[0] != 0x05 || f[2] != 0xbb || f[3] != 0xdd || f[4] != 0x1f {
                StepPart::Skip
            } else {
                lowest_buds(
                    &[
                        if f[7] != 0 { f[9] } else { 0 },
                        if f[8] != 0 { f[10] } else { 0 },
                    ],
                    None,
                )
            }
        }
        Parser::HollylandLarkM2 => {
            if f.len() < 11
                || f[0] != 0x55
                || f[1] != 0xbb
                || f[2] != 0xdd
                || f[3] != 0x10
                || f[4] != 0x80
            {
                StepPart::Skip
            } else {
                lowest_buds(
                    &[
                        if f[7] != 0 { f[9] } else { 0 },
                        if f[8] != 0 { f[10] } else { 0 },
                    ],
                    None,
                )
            }
        }
        Parser::RodeGo(which) => {
            if f.len() < 26 || f[0] != 0x0a || f[1] != which || (f[2] != 0x41 && f[2] != 0x4e) {
                return StepPart::Skip;
            }
            let v = if f[2] == 0x41 { f[25] } else { 0 };
            if which == 0x0b {
                ctx.first_tx = v;
                StepPart::Ack
            } else {
                lowest_buds(&[v, ctx.first_tx], None)
            }
        }
        Parser::RodeMicro(which) => {
            if f.len() < 13 || f[0] != 0x02 || f[1] != 0x55 || f[12] != which {
                return StepPart::Skip;
            }
            let v = if f[3] != 0 { f[10] } else { 0 };
            if which == 0x01 {
                ctx.first_tx = v;
                StepPart::Ack
            } else {
                lowest_buds(&[v, ctx.first_tx], None)
            }
        }
        Parser::Inphic => {
            if f.len() < 10 || f[0] != 0x0e || f[1] != 0x20 {
                StepPart::Skip
            } else if (f[9] & 0x80) == 0 {
                StepPart::Offline
            } else {
                StepPart::level_in(f[8] & 0x7f, Some((f[8] & 0x80) != 0))
            }
        }
    }
}
