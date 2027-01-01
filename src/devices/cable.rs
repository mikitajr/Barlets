//! 3-tier universal wireless dongle ↔ USB charging cable identity resolution & merging.
//! Derived from Battery Hub `cable.js` (MIT) and extended for Barlets' slot architecture:
//! - Tier 1: Hardware identity match (`logi:<unitId>` or `mac:<btAddr>`)
//! - Tier 2: Explicit / Table / Razer / Glorious / Beken / Rainy 75 / RAWM / ZOWIE / Turtle Beach pairs
//! - Tier 3: Unambiguous same-driver vendor family merge (e.g., `kysona:373b` pairing `373B:11FE` dongle
//!   with `373B:11F2` `ATK A9 ULTRA MAX 2.0` cable without ever confusing two independent wireless mice)
use crate::devices::{
    Battery, Connection, DeviceKind, ModelName, Product, Sample,
    catalog::LogicalDevice,
    drivers::{DriverId, DriverOutcome, headsets, mice, razer_devices, tabled},
};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FamilyInfo {
    pub key: String,
    /// `Some(true)` = known cable PID, `Some(false)` = known wireless receiver PID, `None` = same-driver family.
    pub cable: Option<bool>,
    /// Shared wired+wireless cable PID used by wired-only models too: only counts if it yields a battery reading.
    pub many_models: bool,
    /// Receiver companion endpoint that is never read as its own battery device.
    pub companion: bool,
}

impl FamilyInfo {
    fn new(key: impl Into<String>, cable: Option<bool>) -> Self {
        Self {
            key: key.into(),
            cable,
            many_models: false,
            companion: false,
        }
    }
}

pub fn explicit_family(vid: u16, pid: u16) -> Option<FamilyInfo> {
    if vid == mice::BEKEN_VID {
        if matches!(pid, 0xfa60 | 0xfa65) {
            return Some(FamilyInfo::new("beken:1d57", Some(false)));
        }
        if matches!(pid, 0xfa61 | 0x2015 | 0x212c) || mice::BEKEN_CABLES.contains(&pid) {
            return Some(FamilyInfo::new("beken:1d57", Some(true)));
        }
    }
    if vid == 0x373b && mice::ATK_HOLTEK_CABLES.contains(&pid) {
        return Some(FamilyInfo::new("atkHoltek:373b", Some(true)));
    }
    if vid == 0x391d && matches!(pid, 0x1004 | 0x1008 | 0x1015 | 0x1028 | 0x102f | 0x1048) {
        return Some(FamilyInfo::new("gearhub:391d", Some(true)));
    }
    let res = match (vid, pid) {
        // WOBKEY Rainy 75 wireless receiver ↔ wired cable
        (0x320f, 0x5088) => ("family:WOBKEY Rainy 75", Some(false), false, false),
        (0x320f, 0x5055) => ("family:WOBKEY Rainy 75", Some(true), false, false),
        // MCHOSE V9 Turbo+
        (0x3837, 0x600a) => ("family:MCHOSE V9 Turbo+", Some(false), false, false),
        (0x3837, 0x6008) => ("family:MCHOSE V9 Turbo+", Some(false), false, true),
        (0x3837, 0x6009) => ("family:MCHOSE V9 Turbo+", Some(true), false, false),
        // CHERRY MX 3.0S Wireless
        (0x046a, 0x00ea) => ("family:CHERRY MX 3.0S Wireless", Some(false), false, false),
        (0x046a, 0x00e3) => ("family:CHERRY MX 3.0S Wireless", Some(true), false, false),
        // CHERRY XTRFY mice
        (0x046a, 0x0330) => ("family:CHERRY XTRFY mice", Some(false), false, false),
        (0x046a, 0x0332) => ("family:CHERRY XTRFY mice", Some(true), false, false),
        // Pwnage Symm 3
        (0x3662, 0x2012) => ("family:Pwnage Symm 3", Some(false), false, false),
        (0x3662, 0x2011) => ("family:Pwnage Symm 3", Some(true), false, false),
        // ATK N9 PRO / Ultra
        (0x373b, 0x11cb) => ("family:ATK N9 PRO", Some(false), false, false),
        (0x373b, 0x11ca) => ("family:ATK N9 PRO", Some(true), false, false),
        (0x373b, 0x1204) => ("family:ATK N9 Ultra", Some(false), false, false),
        (0x373b, 0x1203) => ("family:ATK N9 Ultra", Some(true), false, false),
        // Attack Shark R5 Ultra, R6, R8, M5 Ultra
        (0x373e, 0x0047) => ("family:Attack Shark R5 Ultra", Some(false), false, false),
        (0x373e, 0x0046) => ("family:Attack Shark R5 Ultra", Some(true), false, false),
        (0x373e, 0x0022) => ("family:Attack Shark R6", Some(false), false, false),
        (0x373e, 0x0021) => ("family:Attack Shark R6", Some(true), false, false),
        (0x373e, 0x003b) => ("family:Attack Shark R8", Some(false), false, false),
        (0x373e, 0x003a) => ("family:Attack Shark R8", Some(true), false, false),
        (0x373e, 0x0050) => ("family:Attack Shark M5 Ultra", Some(false), false, false),
        (0x373e, 0x0051) => ("family:Attack Shark M5 Ultra", Some(true), false, false),
        // Cosmic Byte Aether
        (0x248a, 0x5b4a) => ("family:Cosmic Byte Aether", Some(false), false, false),
        (0x248a, 0x5b49) => ("family:Cosmic Byte Aether", Some(true), false, false),
        // ASUS ROG receivers
        (0x0b05, 0x1ace) => ("family:ASUS ROG OMNI receiver", Some(false), false, false),
        (0x0b05, 0x1ad0) => ("family:ASUS ROG Harpe II Ace", Some(false), false, false),
        (0x0b05, 0x1d54) => (
            "family:ASUS ProArt Keyboard KD300",
            Some(false),
            false,
            false,
        ),
        // Razer headsets
        (0x1532, 0x057d) => (
            "family:Razer BlackShark V3 X HyperSpeed",
            Some(false),
            false,
            false,
        ),
        (0x1532, 0x057c) => (
            "family:Razer BlackShark V3 X HyperSpeed",
            Some(true),
            false,
            false,
        ),
        (0x1532, 0x053a | 0x0583) => ("family:Razer Barracuda Pro", Some(false), false, false),
        (0x1532, 0x0539) => ("family:Razer Barracuda Pro", Some(true), false, false),
        (0x1532, 0x053c | 0x0584) => ("family:Razer Barracuda", Some(false), false, false),
        (0x1532, 0x053b) => ("family:Razer Barracuda", Some(true), false, false),
        // HyperX Pulsefire Haste Wireless
        (0x03f0, 0x028e) => (
            "family:HyperX Pulsefire Haste Wireless",
            Some(false),
            false,
            false,
        ),
        (0x03f0, 0x048e) => (
            "family:HyperX Pulsefire Haste Wireless",
            Some(true),
            false,
            false,
        ),
        // ASUS / MSI / Gigabyte / Alienware / GameSir pairs
        (0x0b05, 0x1c92) => ("family:ASUS ROG Raikiri II", Some(false), false, false),
        (0x0b05, 0x1c91) => ("family:ASUS ROG Raikiri II", Some(true), false, false),
        (0x0b05, 0x1e1b) => ("family:ASUS ROG Pelta v2", Some(false), false, false),
        (0x0b05, 0x1e1d) => ("family:ASUS ROG Pelta v2", Some(true), false, false),
        (0x0b05, 0x1b84) => ("family:ASUS ROG Pelta", Some(false), false, false),
        (0x0b05, 0x1b82) => ("family:ASUS ROG Pelta", Some(true), false, false),
        (0x0db0, 0x0d3c) => ("family:MSI Clutch GM31", Some(false), false, false),
        (0x0db0, 0x0d3b) => ("family:MSI Clutch GM31", Some(true), false, false),
        (0x0414, 0x7a68) => (
            "family:Gigabyte AORUS M10 INFINITY",
            Some(false),
            false,
            false,
        ),
        (0x0414, 0x7a67) => (
            "family:Gigabyte AORUS M10 INFINITY",
            Some(true),
            false,
            false,
        ),
        (0x0414, 0x7a75) => ("family:Gigabyte AORUS M10 ICE", Some(false), false, false),
        (0x0414, 0x7a73) => ("family:Gigabyte AORUS M10 ICE", Some(true), false, false),
        (0x413c, 0x302d) => ("family:Alienware AW620M", Some(false), false, false),
        (0x413c, 0x302e) => ("family:Alienware AW620M", Some(true), false, false),
        (0x0461, 0x4ec0) => ("family:Alienware AW610M", Some(false), false, false),
        (0x0461, 0x4e9d) => ("family:Alienware AW610M", Some(true), false, false),
        (0x3537, 0x10bd) => ("family:GameSir Nova Vision", Some(false), false, false),
        (0x3537, 0x1141) => ("family:GameSir Nova Vision", Some(true), false, false),
        (0x3537, 0x10be) => ("family:GameSir T3XS", Some(false), false, false),
        (0x3537, 0x105a) => ("family:GameSir T3XS", Some(true), false, false),
        // AULA F68 shared cable PID
        (0x258a, 0x019d) => ("compx:3554", Some(true), true, false),
        // MCHOSE A7e cables
        (0x3837, 0x4012 | 0x4013) => ("yjx:3837", Some(true), false, false),
        // Audeze Maxwell
        (0x3329, 0x4b18) => ("family:Audeze Maxwell Xbox", Some(false), false, false),
        (0x3329, 0x4b1e) => ("family:Audeze Maxwell Xbox", Some(true), false, false),
        (0x3329, 0x4b19) => ("family:Audeze Maxwell", Some(false), false, false),
        (0x3329, 0x4b1a) => ("family:Audeze Maxwell", Some(true), false, false),
        // Turtle Beach transmitters & cables
        (0x10f5, 0x2250 | 0x2251 | 0x2262 | 0x2267) => (
            "family:Turtle Beach Stealth 700 Gen 3",
            Some(false),
            false,
            false,
        ),
        (0x10f5, 0x2253) => (
            "family:Turtle Beach Stealth 700 Gen 3",
            Some(true),
            false,
            false,
        ),
        (0x10f5, 0x229b..=0x229d) => (
            "family:Turtle Beach Stealth Pro II (white)",
            Some(false),
            false,
            false,
        ),
        (0x10f5, 0x229e) => (
            "family:Turtle Beach Stealth Pro II (white)",
            Some(true),
            false,
            false,
        ),
        (0x10f5, 0x2283..=0x2285) => (
            "family:Turtle Beach Stealth Pro II (Xbox)",
            Some(false),
            false,
            false,
        ),
        (0x10f5, 0x2286) => (
            "family:Turtle Beach Stealth Pro II (Xbox)",
            Some(true),
            false,
            false,
        ),
        (0x10f5, 0x2287 | 0x2288) => (
            "family:Turtle Beach Stealth Pro II (PC)",
            Some(false),
            false,
            false,
        ),
        (0x10f5, 0x2289) => (
            "family:Turtle Beach Stealth Pro II (PC)",
            Some(true),
            false,
            false,
        ),
        (0x10f5, 0x225e) => ("family:Turtle Beach Atlas Air", Some(false), false, false),
        (0x10f5, 0x2260) => ("family:Turtle Beach Atlas Air", Some(true), false, false),
        _ => return None,
    };
    Some(FamilyInfo {
        key: res.0.to_owned(),
        cable: res.1,
        many_models: res.2,
        companion: res.3,
    })
}

fn razer_family(pid: u16) -> Option<FamilyInfo> {
    let entry = razer_devices::find(pid)?;
    let key = if pid == 0x00e8 {
        "razer:naga v3 pro"
    } else {
        entry.family
    };
    Some(FamilyInfo::new(key, Some(entry.wired)))
}

pub fn family_of(dev: &LogicalDevice, driver: DriverId) -> Option<FamilyInfo> {
    if let Some(exp) = explicit_family(dev.vid, dev.pid) {
        return Some(exp);
    }
    if dev.vid == 0x093a && matches!(dev.pid, 0x522c | 0x622c) {
        let low = dev.display_product().trim().to_ascii_lowercase();
        if low == "sc900pro" || low == "sc900 pro" {
            return Some(FamilyInfo::new(
                "family:AULA SC900 Pro",
                Some(dev.pid == 0x622c),
            ));
        }
        return None;
    }
    if driver == DriverId::Tabled {
        let entry = tabled::find_entry(dev)?;
        let base = entry
            .family
            .unwrap_or_else(|| entry.name.strip_suffix(" (cable)").unwrap_or(entry.name));
        return Some(FamilyInfo {
            key: format!("family:{base}"),
            cable: entry.wired.then_some(true),
            many_models: entry.many_models,
            companion: false,
        });
    }
    match driver {
        DriverId::Darmoshark => return Some(FamilyInfo::new("family:Darmoshark", Some(false))),
        DriverId::TurtleBeach => {
            let name = headsets::tb_mouse_name(dev.pid).unwrap_or("Turtle Beach");
            return Some(FamilyInfo::new(
                format!("family:{name}"),
                Some(headsets::TB_MOUSE_CABLES.contains(&dev.pid)),
            ));
        }
        DriverId::Rawm => {
            return Some(FamilyInfo::new(
                "family:RAWM",
                Some(mice::RAWM_CABLES.contains(&dev.pid)),
            ));
        }
        DriverId::Zowie => {
            return Some(FamilyInfo::new("family:ZOWIE DW", Some(dev.pid == 0x800d)));
        }
        DriverId::Razer => return razer_family(dev.pid),
        DriverId::Sinowealth if dev.vid == mice::GLORIOUS => {
            if let Some((idx, &(wired, _))) = mice::GLORIOUS_MODELS
                .iter()
                .enumerate()
                .find(|&(_, &(w, r))| w == dev.pid || r == dev.pid)
            {
                return Some(FamilyInfo::new(
                    format!("glorious:{idx}"),
                    Some(wired == dev.pid),
                ));
            }
        }
        DriverId::Gearhub if dev.vid == 0x391d && (dev.pid >> 8) == 0x2a => {
            return Some(FamilyInfo::new("gearhub:391d keyboards", None));
        }
        _ => {}
    }
    if driver.same_driver_on_cable() {
        return Some(FamilyInfo::new(
            format!("{}:{:04x}", driver.family_prefix(), dev.vid),
            None,
        ));
    }
    None
}

#[derive(Clone, Debug)]
pub struct ProbedEndpoint {
    pub id: String,
    pub vid: u16,
    pub pid: u16,
    pub product: String,
    pub driver: DriverId,
    pub kind: DeviceKind,
    pub is_bluetooth: bool,
    pub container_key: Option<u64>,
    pub hw_id: Option<String>,
    pub family: Option<FamilyInfo>,
    pub outcome: DriverOutcome,
    pub identify_only: bool,
    pub cable_powered: bool,
}

impl ProbedEndpoint {
    fn is_dongle_named(&self) -> bool {
        let low = self.product.to_ascii_lowercase();
        low.contains("dongle")
            || low.contains("receiver")
            || low.contains("nano")
            || low.contains("2.4g")
            || low.contains("2.4ghz")
            || low.contains("wireless gaming keyboard")
            || self.family.as_ref().is_some_and(|f| f.cable == Some(false))
    }

    fn is_known_cable(&self) -> bool {
        self.family.as_ref().is_some_and(|f| f.cable == Some(true))
    }

    fn live_battery(&self) -> Option<(Battery, Option<u16>)> {
        match &self.outcome {
            DriverOutcome::Live {
                percent,
                charging,
                mv,
                ..
            } => Some((
                Battery {
                    percent: *percent,
                    charging: *charging,
                },
                *mv,
            )),
            _ => None,
        }
    }

    fn is_charging(&self) -> bool {
        matches!(self.outcome, DriverOutcome::Live { charging: true, .. })
    }

    fn is_live_discharging(&self) -> bool {
        matches!(
            self.outcome,
            DriverOutcome::Live {
                charging: false,
                ..
            }
        )
    }

    fn model_name(&self) -> ModelName {
        if let DriverOutcome::Live { model: Some(m), .. }
        | DriverOutcome::UsbNoBattery { model: Some(m) } = &self.outcome
        {
            let mn = ModelName::from_product(m);
            if mn.as_str().is_some() {
                return mn;
            }
        }
        if self.driver == DriverId::Razer
            && let Some(clean) = razer_devices::fallback_name(self.pid)
        {
            let mn = ModelName::from_product(&clean);
            if mn.as_str().is_some() {
                return mn;
            }
        }
        ModelName::from_product(&self.product)
    }

    fn known_product(&self) -> Option<Product> {
        match self.driver {
            DriverId::Rainy75 if self.product == "Rainy 75" => Some(Product::Rainy75),
            DriverId::HyperxCloudCore => Some(Product::CloudCoreWireless),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct MergedDevice {
    pub stable_key: u64,
    pub kind: DeviceKind,
    pub sample: Sample,
    pub container_keys: Vec<u64>,
    pub is_xinput_vendor: bool,
}

pub fn stable_hash(text: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h.max(1)
}

fn is_xinput_capable_vendor(vid: u16) -> bool {
    matches!(vid, 0x045e | 0x3537 | 0x2dc8 | 0x37d7 | 0x20bc)
}

fn combine_group(mut members: Vec<ProbedEndpoint>) -> MergedDevice {
    // Identify cable vs wireless member(s) inside this merged physical device.
    let mut cable_idx = members.iter().position(|m| m.is_known_cable());
    if cable_idx.is_none() && members.len() > 1 {
        cable_idx = members
            .iter()
            .position(|m| {
                !m.is_bluetooth
                    && !m.is_dongle_named()
                    && (m.is_charging()
                        || matches!(m.outcome, DriverOutcome::UsbNoBattery { .. })
                        || m.live_battery().is_some())
            })
            .or_else(|| {
                members
                    .iter()
                    .position(|m| !m.is_bluetooth && !m.is_dongle_named())
            });
    }
    let cable = cable_idx.map(|i| members.remove(i));
    let wireless = members.into_iter().next();

    let mut container_keys = Vec::new();
    let mut kind = DeviceKind::Mouse;
    let mut product = None;
    let mut model = ModelName::default();
    let mut is_xinput_vendor = false;

    for ep in cable.iter().chain(wireless.iter()) {
        if let Some(ck) = ep.container_key
            && !container_keys.contains(&ck)
        {
            container_keys.push(ck);
        }
        kind = ep.kind;
        if product.is_none() {
            product = ep.known_product();
        }
        if model.as_str().is_none() {
            let m = ep.model_name();
            if m.as_str().is_some() {
                model = m;
            }
        }
        is_xinput_vendor |= is_xinput_capable_vendor(ep.vid);
    }
    // Prefer the wireless/primary endpoint's kind if both exist (e.g. dongle knows it's a headset).
    if let Some(w) = &wireless {
        kind = w.kind;
    }

    let stable_id = wireless
        .as_ref()
        .and_then(|w| w.hw_id.as_deref())
        .or_else(|| cable.as_ref().and_then(|c| c.hw_id.as_deref()))
        .or_else(|| {
            wireless
                .as_ref()
                .and_then(|w| w.family.as_ref().map(|f| f.key.as_str()))
        })
        .or_else(|| {
            cable
                .as_ref()
                .and_then(|c| c.family.as_ref().map(|f| f.key.as_str()))
        })
        .or_else(|| wireless.as_ref().map(|w| w.id.as_str()))
        .or_else(|| cable.as_ref().map(|c| c.id.as_str()))
        .unwrap_or("device");
    let stable_key = stable_hash(stable_id);

    let sample = match (wireless, cable) {
        (Some(w), Some(c)) => {
            if let Some((b, mv)) = c.live_battery() {
                Sample {
                    connection: Connection::Usb,
                    product,
                    model,
                    battery: Some(b),
                    mv,
                }
            } else if matches!(c.outcome, DriverOutcome::UsbNoBattery { .. }) || c.identify_only {
                let (battery, mv) = match w.live_battery() {
                    Some((b, mv)) => (Some(b), mv),
                    None => (None, None),
                };
                Sample {
                    connection: Connection::Usb,
                    product,
                    model,
                    battery,
                    mv,
                }
            } else if let Some((b, mv)) = w.live_battery() {
                // Failed cable read must not mask a live wireless reading.
                Sample {
                    connection: Connection::Wireless,
                    product,
                    model,
                    battery: Some(b),
                    mv,
                }
            } else {
                Sample {
                    connection: Connection::Usb,
                    product,
                    model,
                    battery: None,
                    mv: None,
                }
            }
        }
        (None, Some(c)) => single_sample(&c, true, product, model),
        (Some(w), None) => {
            // Standalone cable plugged in without its dongle present:
            // treat as Usb if it's a known cable PID, reports UsbNoBattery, or is a non-BT
            // non-dongle device charging over USB.
            let standalone_usb = c_like_standalone(&w);
            single_sample(&w, standalone_usb, product, model)
        }
        (None, None) => Sample::default(),
    };

    MergedDevice {
        stable_key,
        kind,
        sample: sample.validated(),
        container_keys,
        is_xinput_vendor,
    }
}

fn c_like_standalone(ep: &ProbedEndpoint) -> bool {
    if ep.is_bluetooth {
        return false;
    }
    if ep.is_known_cable() || matches!(ep.outcome, DriverOutcome::UsbNoBattery { .. }) {
        return true;
    }
    // Non-dongle USB peripheral on its cable (charging or 100% full on USB power, e.g. 373B:11F2 when dongle is unplugged)
    !ep.is_dongle_named()
        && ep.driver.same_driver_on_cable()
        && (ep.cable_powered || matches!(ep.outcome, DriverOutcome::Live { charging: true, .. }))
}

fn single_sample(
    ep: &ProbedEndpoint,
    is_usb: bool,
    product: Option<Product>,
    model: ModelName,
) -> Sample {
    if ep.identify_only {
        return Sample {
            connection: if is_usb {
                Connection::Usb
            } else {
                Connection::Detected
            },
            product,
            model,
            battery: None,
            mv: None,
        };
    }
    match &ep.outcome {
        DriverOutcome::Live {
            percent,
            charging,
            mv,
            ..
        } => Sample {
            connection: if is_usb {
                Connection::Usb
            } else {
                Connection::Wireless
            },
            product,
            model,
            battery: Some(Battery {
                percent: *percent,
                charging: *charging,
            }),
            mv: *mv,
        },
        DriverOutcome::UsbNoBattery { .. } => Sample {
            connection: Connection::Usb,
            product,
            model,
            battery: None,
            mv: None,
        },
        DriverOutcome::Offline | DriverOutcome::Asleep => Sample {
            connection: if is_usb {
                Connection::Usb
            } else {
                Connection::NoLink
            },
            product,
            model,
            battery: None,
            mv: None,
        },
        DriverOutcome::Waiting | DriverOutcome::Error => Sample {
            connection: if is_usb {
                Connection::Usb
            } else {
                Connection::Detected
            },
            product,
            model,
            battery: None,
            mv: None,
        },
        DriverOutcome::Unsupported => Sample::default(),
    }
}

/// Runs all 3 merge tiers across the probed HID endpoints and produces deduplicated physical devices.
pub fn merge_endpoints(raw: Vec<ProbedEndpoint>) -> Vec<MergedDevice> {
    // Drop unsupported endpoints (e.g. purely wired Logitech HID++ mice without battery features)
    // and receiver companions (e.g. MCHOSE 3837:6008).
    let mut active: Vec<ProbedEndpoint> = raw
        .into_iter()
        .filter(|ep| {
            if matches!(ep.outcome, DriverOutcome::Unsupported) {
                return false;
            }
            if ep.family.as_ref().is_some_and(|f| f.companion) {
                return false;
            }
            true
        })
        .collect();

    let mut groups: Vec<Vec<ProbedEndpoint>> = Vec::new();

    // ---- Tier 1: Hardware Identity Merge (`logi:<unitId>` / `mac:<btAddr>`) ----
    let mut hw_buckets: HashMap<String, Vec<ProbedEndpoint>> = HashMap::new();
    let mut rest = Vec::new();
    for ep in active.drain(..) {
        if let Some(hw) = ep.hw_id.clone() {
            hw_buckets.entry(hw).or_default().push(ep);
        } else {
            rest.push(ep);
        }
    }
    for (_, bucket) in hw_buckets {
        if bucket.len() > 1 {
            groups.push(bucket);
        } else {
            rest.extend(bucket);
        }
    }

    // ---- Tier 2 & Tier 3: Family-Key Merging ----
    let mut fam_buckets: HashMap<String, Vec<ProbedEndpoint>> = HashMap::new();
    let mut no_fam = Vec::new();
    for ep in rest {
        if let Some(fam) = &ep.family {
            fam_buckets.entry(fam.key.clone()).or_default().push(ep);
        } else {
            no_fam.push(ep);
        }
    }

    for (_, mut bucket) in fam_buckets {
        // Drop standalone `many_models` cables that have no live battery reading (prevents wired-only
        // keyboards sharing a cable PID from showing up or hijacking a wireless keyboard).
        let has_wireless = bucket
            .iter()
            .any(|ep| !ep.is_known_cable() && ep.family.as_ref().is_none_or(|f| !f.many_models));
        bucket.retain(|ep| {
            if ep.family.as_ref().is_some_and(|f| f.many_models) && ep.live_battery().is_none() {
                return false;
            }
            let _ = has_wireless;
            true
        });
        if bucket.is_empty() {
            continue;
        }
        if bucket.len() == 1 {
            groups.push(bucket);
            continue;
        }

        // Tier 2: explicit cable (`cable == Some(true)`) ↔ wireless (`cable != Some(true)`)
        let has_explicit_cable = bucket.iter().any(|ep| ep.is_known_cable());
        if has_explicit_cable {
            let (mut cables, mut wireless): (Vec<_>, Vec<_>) =
                bucket.into_iter().partition(|ep| ep.is_known_cable());
            if wireless.len() == 1 && cables.len() == 1 {
                groups.push(vec![wireless.remove(0), cables.remove(0)]);
            } else {
                let (mut off_w, live_w): (Vec<_>, Vec<_>) =
                    wireless.into_iter().partition(|w| !w.is_live_discharging());
                for w in live_w {
                    groups.push(vec![w]);
                }
                if !off_w.is_empty() && off_w.len() == cables.len() {
                    while let (Some(w), Some(c)) = (off_w.pop(), cables.pop()) {
                        groups.push(vec![w, c]);
                    }
                } else {
                    for w in off_w {
                        groups.push(vec![w]);
                    }
                    for c in cables {
                        groups.push(vec![c]);
                    }
                }
            }
            continue;
        }

        // Tier 3: same-driver family (`cable == None`, e.g. `kysona:373b` for 373B:11FE ↔ 373B:11F2)
        // Separate active-on-battery endpoints (untouched!) from offline/dongle & cable/charging candidates.
        let mut live_on_battery = Vec::new();
        let mut dongle_cands = Vec::new();
        let mut cable_cands = Vec::new();
        let mut others = Vec::new();

        for ep in bucket {
            let dongle_named = ep.is_dongle_named();
            if ep.is_live_discharging() && dongle_named {
                // Wireless mouse actively running on battery via its dongle — never merge!
                live_on_battery.push(ep);
            } else if !dongle_named
                && !ep.is_bluetooth
                && (ep.cable_powered
                    || ep.is_charging()
                    || matches!(ep.outcome, DriverOutcome::UsbNoBattery { .. })
                    || ep.live_battery().is_some()
                    || ep.identify_only)
            {
                cable_cands.push(ep);
            } else if dongle_named
                || matches!(
                    ep.outcome,
                    DriverOutcome::Offline
                        | DriverOutcome::Asleep
                        | DriverOutcome::Waiting
                        | DriverOutcome::Error
                )
            {
                dongle_cands.push(ep);
            } else {
                others.push(ep);
            }
        }

        for ep in live_on_battery {
            groups.push(vec![ep]);
        }
        if !dongle_cands.is_empty()
            && !cable_cands.is_empty()
            && dongle_cands.len() == cable_cands.len()
        {
            while let (Some(d), Some(c)) = (dongle_cands.pop(), cable_cands.pop()) {
                groups.push(vec![d, c]);
            }
        } else {
            for ep in dongle_cands {
                groups.push(vec![ep]);
            }
            for ep in cable_cands {
                groups.push(vec![ep]);
            }
        }
        for ep in others {
            groups.push(vec![ep]);
        }
    }

    for ep in no_fam {
        groups.push(vec![ep]);
    }

    let mut merged: Vec<MergedDevice> = groups
        .into_iter()
        .map(combine_group)
        .filter(|m| m.sample.connection != Connection::Absent)
        .collect();
    merged.sort_by_key(|m| m.stable_key);
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(
        id: &str,
        vid: u16,
        pid: u16,
        product: &str,
        driver: DriverId,
        kind: DeviceKind,
        outcome: DriverOutcome,
    ) -> ProbedEndpoint {
        let dev = LogicalDevice {
            id: id.into(),
            vid,
            pid,
            product: product.into(),
            manufacturer: String::new(),
            serial: String::new(),
            bus_desc: String::new(),
            container: None,
            container_key: None,
            is_bluetooth: false,
            channels: Vec::new(),
            receiver_slot: None,
            expanded_parent: false,
        };
        let family = family_of(&dev, driver);
        ProbedEndpoint {
            id: id.into(),
            vid,
            pid,
            product: product.into(),
            driver,
            kind,
            is_bluetooth: false,
            container_key: None,
            hw_id: None,
            family,
            outcome,
            identify_only: false,
            cable_powered: false,
        }
    }

    #[test]
    fn atk_standalone_cable_reports_usb_both_while_charging_and_at_100_percent() {
        for (pct, chg) in [(84, true), (100, false)] {
            let mut cable = ep(
                "373b:11f2:c",
                0x373b,
                0x11f2,
                "ATK A9 ULTRA MAX 2.0",
                DriverId::CompxMouse,
                DeviceKind::Mouse,
                DriverOutcome::Live {
                    percent: pct,
                    charging: chg,
                    mv: None,
                    model: None,
                },
            );
            cable.cable_powered = true;
            let out = merge_endpoints(vec![cable]);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].sample.connection, Connection::Usb);
            assert_eq!(out[0].sample.model.as_str(), Some("ATK A9 ULTRA MAX 2.0"));
            assert_eq!(
                out[0].sample.battery,
                Some(Battery {
                    percent: pct,
                    charging: chg
                })
            );
        }
    }

    #[test]
    fn atk_dongle_and_cable_merge_while_charging_and_when_full() {
        for (pct, chg) in [(84, true), (100, false)] {
            let dongle = ep(
                "373b:11fe:d",
                0x373b,
                0x11fe,
                "Wireless mouse 8k NANO dongle-L",
                DriverId::CompxMouse,
                DeviceKind::Mouse,
                DriverOutcome::Offline,
            );
            let cable = ep(
                "373b:11f2:c",
                0x373b,
                0x11f2,
                "ATK A9 ULTRA MAX 2.0",
                DriverId::CompxMouse,
                DeviceKind::Mouse,
                DriverOutcome::Live {
                    percent: pct,
                    charging: chg,
                    mv: None,
                    model: None,
                },
            );
            let out = merge_endpoints(vec![dongle, cable]);
            assert_eq!(out.len(), 1);
            assert_eq!(out[0].sample.connection, Connection::Usb);
            assert_eq!(
                out[0].sample.battery,
                Some(Battery {
                    percent: pct,
                    charging: chg
                })
            );
            assert_eq!(out[0].sample.model.as_str(), Some("ATK A9 ULTRA MAX 2.0"));
        }
    }

    #[test]
    fn two_independent_atk_mice_never_collide_and_one_can_charge_while_other_stays_wireless() {
        let m1_dongle = ep(
            "373b:11fe:1",
            0x373b,
            0x11fe,
            "Wireless mouse 8k NANO dongle-L",
            DriverId::CompxMouse,
            DeviceKind::Mouse,
            DriverOutcome::Live {
                percent: 70,
                charging: false,
                mv: None,
                model: None,
            },
        );
        let m2_dongle = ep(
            "373b:11fe:2",
            0x373b,
            0x11fe,
            "Wireless mouse 8k NANO dongle-L",
            DriverId::CompxMouse,
            DeviceKind::Mouse,
            DriverOutcome::Offline,
        );
        let m2_cable = ep(
            "373b:11f2:2",
            0x373b,
            0x11f2,
            "ATK A9 ULTRA MAX 2.0",
            DriverId::CompxMouse,
            DeviceKind::Mouse,
            DriverOutcome::Live {
                percent: 42,
                charging: true,
                mv: None,
                model: None,
            },
        );
        let out = merge_endpoints(vec![m1_dongle, m2_dongle, m2_cable]);
        assert_eq!(out.len(), 2);
        assert!(
            out.iter()
                .any(|d| d.sample.connection == Connection::Wireless
                    && d.sample.battery
                        == Some(Battery {
                            percent: 70,
                            charging: false
                        }))
        );
        assert!(out.iter().any(|d| d.sample.connection == Connection::Usb
            && d.sample.battery
                == Some(Battery {
                    percent: 42,
                    charging: true
                })));
    }

    #[test]
    fn tier1_hardware_id_merges_logitech_and_dualsense_across_transports() {
        let mut wireless = ep(
            "046d:c547:1",
            0x046d,
            0xc547,
            "PRO X SUPERLIGHT",
            DriverId::Hidpp,
            DeviceKind::Mouse,
            DriverOutcome::Offline,
        );
        wireless.hw_id = Some("logi:4093:deadbeef".into());
        let mut cable = ep(
            "046d:c094:0",
            0x046d,
            0xc094,
            "PRO X SUPERLIGHT",
            DriverId::Hidpp,
            DeviceKind::Mouse,
            DriverOutcome::Live {
                percent: 61,
                charging: true,
                mv: None,
                model: None,
            },
        );
        cable.hw_id = Some("logi:4093:deadbeef".into());
        let out = merge_endpoints(vec![wireless, cable]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].sample.connection, Connection::Usb);
        assert_eq!(
            out[0].sample.battery,
            Some(Battery {
                percent: 61,
                charging: true
            })
        );
    }

    #[test]
    fn tier2_razer_and_rainy75_cable_pairs_merge_and_wired_only_hidpp_is_dropped() {
        let rainy_rx = ep(
            "320f:5088:0",
            0x320f,
            0x5088,
            "Wireless Gaming Keyboard",
            DriverId::Rainy75,
            DeviceKind::Keyboard,
            DriverOutcome::Offline,
        );
        let rainy_usb = ep(
            "320f:5055:0",
            0x320f,
            0x5055,
            "Rainy 75",
            DriverId::Rainy75,
            DeviceKind::Keyboard,
            DriverOutcome::Live {
                percent: 92,
                charging: true,
                mv: None,
                model: None,
            },
        );
        let razer_rx = ep(
            "1532:00a6:0",
            0x1532,
            0x00a6,
            "Razer Viper V2 Pro",
            DriverId::Razer,
            DeviceKind::Mouse,
            DriverOutcome::Offline,
        );
        let razer_usb = ep(
            "1532:00a5:0",
            0x1532,
            0x00a5,
            "Razer Viper V2 Pro",
            DriverId::Razer,
            DeviceKind::Mouse,
            DriverOutcome::Live {
                percent: 55,
                charging: true,
                mv: None,
                model: None,
            },
        );
        let wired_only = ep(
            "046d:c08b:0",
            0x046d,
            0xc08b,
            "G502 HERO Gaming Mouse",
            DriverId::Hidpp,
            DeviceKind::Mouse,
            DriverOutcome::Unsupported,
        );
        let out = merge_endpoints(vec![rainy_rx, rainy_usb, razer_rx, razer_usb, wired_only]);
        assert_eq!(out.len(), 2);
        let kb = out.iter().find(|d| d.kind == DeviceKind::Keyboard).unwrap();
        assert_eq!(kb.sample.connection, Connection::Usb);
        assert_eq!(kb.sample.product, Some(Product::Rainy75));
        assert_eq!(kb.sample.battery.unwrap().percent, 92);
        let mouse = out.iter().find(|d| d.kind == DeviceKind::Mouse).unwrap();
        assert_eq!(mouse.sample.connection, Connection::Usb);
        assert_eq!(mouse.sample.battery.unwrap().percent, 55);
    }

    #[test]
    fn failed_cable_never_masks_live_wireless_reading() {
        let rainy_rx = ep(
            "320f:5088:0",
            0x320f,
            0x5088,
            "Rainy 75",
            DriverId::Rainy75,
            DeviceKind::Keyboard,
            DriverOutcome::Live {
                percent: 78,
                charging: false,
                mv: None,
                model: None,
            },
        );
        let rainy_usb = ep(
            "320f:5055:0",
            0x320f,
            0x5055,
            "Rainy 75",
            DriverId::Rainy75,
            DeviceKind::Keyboard,
            DriverOutcome::Error,
        );
        let out = merge_endpoints(vec![rainy_rx, rainy_usb]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].sample.connection, Connection::Wireless);
        assert_eq!(out[0].sample.battery.unwrap().percent, 78);
    }

    #[test]
    fn merged_endpoints_collect_bluetooth_container_keys_for_dedup() {
        let mut ds_bt = ep(
            "054c:0ce6:bt",
            0x054c,
            0x0ce6,
            "DualSense Wireless Controller",
            DriverId::Playstation,
            DeviceKind::Controller,
            DriverOutcome::Offline,
        );
        ds_bt.is_bluetooth = true;
        ds_bt.hw_id = Some("mac:aabbccddeeff".into());
        ds_bt.container_key = Some(0x1111_2222_3333_4444);

        let mut ds_usb = ep(
            "054c:0ce6:usb",
            0x054c,
            0x0ce6,
            "DualSense Wireless Controller",
            DriverId::Playstation,
            DeviceKind::Controller,
            DriverOutcome::Live {
                percent: 65,
                charging: true,
                mv: None,
                model: None,
            },
        );
        ds_usb.hw_id = Some("mac:aabbccddeeff".into());
        ds_usb.container_key = Some(0x5555_6666_7777_8888);

        let out = merge_endpoints(vec![ds_bt, ds_usb]);
        assert_eq!(out.len(), 1);
        assert!(out[0].container_keys.contains(&0x1111_2222_3333_4444));
        assert!(out[0].container_keys.contains(&0x5555_6666_7777_8888));
        assert_eq!(out[0].sample.connection, Connection::Usb);
        assert_eq!(out[0].sample.battery.unwrap().percent, 65);
    }
}
