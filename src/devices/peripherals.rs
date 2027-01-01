//! Battery telemetry engine: universal multi-vendor HID/PnP/XInput discovery plus
//! Barlets' verified WOBKEY Rainy 75 and HyperX Cloud Core Wireless probes.
use super::*;
use std::{
    collections::HashSet,
    fmt,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
pub(super) const CELL_MV: std::ops::RangeInclusive<u16> = 3000..=4450;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum Peripheral {
    Mouse,
    Keyboard,
    Headset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Mouse,
    Keyboard,
    Headset,
    Controller,
}

impl DeviceKind {
    pub fn primary(self) -> Option<Peripheral> {
        match self {
            Self::Mouse => Some(Peripheral::Mouse),
            Self::Keyboard => Some(Peripheral::Keyboard),
            Self::Headset => Some(Peripheral::Headset),
            Self::Controller => None,
        }
    }

    pub fn from_peripheral(p: Peripheral) -> Self {
        match p {
            Peripheral::Mouse => Self::Mouse,
            Peripheral::Keyboard => Self::Keyboard,
            Peripheral::Headset => Self::Headset,
        }
    }

    pub fn generic_label(self) -> &'static str {
        match self {
            Self::Mouse => crate::tr!(device_mouse),
            Self::Keyboard => crate::tr!(charge_keyboard),
            Self::Headset => crate::tr!(charge_headset),
            Self::Controller => crate::tr!(device_controller),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceSlot {
    Primary(Peripheral),
    Extra(u64),
}

/// Compact `Copy` inline factory model name (up to 56 UTF-8 bytes) with privacy-safe `Debug`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ModelName {
    buf: [u8; 56],
    len: u8,
}

impl Default for ModelName {
    fn default() -> Self {
        Self {
            buf: [0; 56],
            len: 0,
        }
    }
}

impl fmt::Debug for ModelName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ModelName").field(&self.len).finish()
    }
}

fn is_generic_model_name(s: &str) -> bool {
    let low = s.trim().to_ascii_lowercase();
    if low.len() < 2 {
        return true;
    }
    matches!(
        low.as_str(),
        "wireless gaming keyboard"
            | "wireless keyboard"
            | "gaming keyboard"
            | "wireless mouse"
            | "gaming mouse"
            | "2.4g mouse"
            | "2.4g wireless mouse"
            | "usb gaming mouse"
            | "wireless receiver"
            | "usb receiver"
            | "2.4g receiver"
            | "2.4g wireless receiver"
            | "usb input device"
            | "usb composite device"
            | "hid-compliant device"
            | "hid-compliant mouse"
            | "hid keyboard device"
            | "hid-compliant vendor-defined device"
            | "dongle"
            | "receiver"
            | "wireless mouse 8k nano dongle-l"
            | "wireless mouse 8k nano dongle"
            | "wireless headset"
            | "gaming headset"
            | "wireless controller"
    ) || low.ends_with(" dongle")
        || low.ends_with(" dongle-l")
        || low.ends_with(" receiver")
}

impl ModelName {
    pub fn from_product(raw: &str) -> Self {
        let mut clean = String::with_capacity(raw.len().min(56));
        let mut prev_space = true;
        for ch in raw.chars() {
            if ch.is_control() {
                continue;
            }
            if ch.is_whitespace() {
                if !prev_space {
                    clean.push(' ');
                    prev_space = true;
                }
            } else {
                clean.push(ch);
                prev_space = false;
            }
        }
        let trimmed = clean.trim();
        if is_generic_model_name(trimmed) {
            return Self::default();
        }
        let mut end = trimmed.len().min(56);
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        let slice = trimmed[..end].trim_end();
        let mut buf = [0u8; 56];
        buf[..slice.len()].copy_from_slice(slice.as_bytes());
        Self {
            buf,
            len: slice.len() as u8,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        if self.len == 0 {
            return None;
        }
        std::str::from_utf8(&self.buf[..usize::from(self.len)]).ok()
    }
}

/// Only a specific, validated product string may select a model name.
/// Never infer one from a slot, history, USB IDs or a generic radio descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Product {
    Rainy75,
    CloudCoreWireless,
}
impl Peripheral {
    pub const ALL: [Self; 3] = [Self::Mouse, Self::Keyboard, Self::Headset];
    pub fn label(self) -> &'static str {
        self.product_name(None)
    }
    pub fn product_name(self, product: Option<Product>) -> &'static str {
        match (self, product) {
            (Self::Keyboard, Some(Product::Rainy75)) => "WOBKEY Rainy 75",
            (Self::Headset, Some(Product::CloudCoreWireless)) => "HyperX Cloud Core Wireless",
            (Self::Mouse, _) => crate::tr!(device_mouse),
            (Self::Keyboard, _) => crate::tr!(charge_keyboard),
            (Self::Headset, _) => crate::tr!(charge_headset),
        }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Absent,
    Usb,
    Wireless,
    /// A recognized receiver did not establish a radio link.
    NoLink,
    /// The model is confirmed, but telemetry was disabled or couldn't be read.
    Detected,
    /// Enumeration or identification failed. This is not evidence of presence.
    Unavailable,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub connection: Connection,
    pub product: Option<Product>,
    pub model: ModelName,
    pub battery: Option<Battery>,
    /// Available for voltage-estimated devices.
    pub mv: Option<u16>,
}
impl Sample {
    pub fn label(&self, slot: Peripheral) -> &str {
        if self.product.is_some() {
            slot.product_name(self.product)
        } else if let Some(name) = self.model.as_str() {
            name
        } else {
            slot.label()
        }
    }
    pub fn kind_label(&self, kind: DeviceKind) -> &str {
        if let Some(p) = kind.primary() {
            self.label(p)
        } else if let Some(name) = self.model.as_str() {
            name
        } else {
            kind.generic_label()
        }
    }
    pub fn status(connection: Connection) -> Self {
        Self {
            connection,
            ..Self::default()
        }
    }
    fn reading(battery: Battery, connection: Connection) -> Self {
        Self {
            battery: Some(battery),
            ..Self::status(connection)
        }
    }

    /// A disconnected status cannot carry a live charge, even if an old payload
    /// was copied along with it. Keep the connection when the level is unusable.
    pub(super) fn validated(self) -> Self {
        if matches!(self.connection, Connection::Wireless | Connection::Usb)
            && self.battery.is_some_and(|b| b.percent <= 100)
            && self.mv.is_none_or(|v| CELL_MV.contains(&v))
        {
            self
        } else {
            let keep_name = !matches!(
                self.connection,
                Connection::Absent | Connection::Unavailable
            );
            Self {
                product: keep_name.then_some(self.product).flatten(),
                model: if keep_name {
                    self.model
                } else {
                    ModelName::default()
                },
                ..Self::status(self.connection)
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScanReport {
    pub primary: [Sample; 3],
    pub extras: Vec<ExtraDevice>,
    pub bt_container_keys: Vec<u64>,
}

fn shared_driver_state() -> &'static Mutex<drivers::DriverState> {
    static STATE: OnceLock<Mutex<drivers::DriverState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(drivers::DriverState::default()))
}

fn rank_merged(m: &cable::MergedDevice) -> (u8, u8, u8) {
    let conn_score = match (m.sample.connection, m.sample.battery.is_some()) {
        (Connection::Wireless, true) => 5,
        (Connection::Usb, true) => 4,
        (Connection::Usb, false) => 3,
        (Connection::Detected, _) => 2,
        (Connection::NoLink, _) => 1,
        _ => 0,
    };
    let prod_score = u8::from(m.sample.product.is_some());
    let model_score = u8::from(m.sample.model.as_str().is_some());
    (conn_score, prod_score, model_score)
}

/// Universal multi-vendor HID, PnP & XInput battery discovery + 3-tier dongle↔cable merging.
pub fn discover_all(
    query: [bool; 3],
    identify_only: [bool; 3],
    read_extras: bool,
    skip_extras: &[u64],
) -> ScanReport {
    if !query.contains(&true) && !identify_only.contains(&true) && !read_extras {
        return ScanReport::default();
    }
    let Ok(grouped) = catalog::list_logical_devices(drivers::is_candidate_raw) else {
        return ScanReport {
            primary: std::array::from_fn(|i| {
                if query[i] || identify_only[i] {
                    Sample::status(Connection::Unavailable)
                } else {
                    Sample::default()
                }
            }),
            extras: Vec::new(),
            bt_container_keys: Vec::new(),
        };
    };

    let mut active_paths: HashSet<Vec<u16>> = HashSet::new();
    for dev in &grouped {
        for ch in &dev.channels {
            active_paths.insert(ch.path.clone());
        }
    }

    let logicals = drivers::hidpp::expand_receivers(grouped);

    let mut state = shared_driver_state()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    state.listeners.retain_paths(&active_paths);

    let mut probed = Vec::new();
    for dev in &logicals {
        let Some(driver) = drivers::detect_driver(dev) else {
            continue;
        };
        let kind = drivers::device_kind(driver, dev);
        let family = cable::family_of(dev, driver);
        let approx_key =
            cable::stable_hash(family.as_ref().map(|f| f.key.as_str()).unwrap_or(&dev.id));
        let (want_query, want_identify) = if skip_extras.contains(&approx_key) {
            (false, true)
        } else if let Some(slot) = kind.primary() {
            let idx = slot as usize;
            if identify_only[idx] {
                (false, true)
            } else if query[idx] {
                (true, false)
            } else {
                (false, false)
            }
        } else if read_extras {
            (true, false)
        } else {
            (false, false)
        };
        if !want_query && !want_identify {
            continue;
        }
        let hw_id = if want_query {
            drivers::hardware_identity(driver, dev)
        } else {
            None
        };
        let outcome = if want_identify {
            drivers::DriverOutcome::Waiting
        } else {
            drivers::read_device(driver, dev, &mut state)
        };
        let cable_powered = state.cable_powered.contains(&dev.id);
        probed.push(cable::ProbedEndpoint {
            id: dev.id.clone(),
            vid: dev.vid,
            pid: dev.pid,
            product: dev.display_product().to_owned(),
            driver,
            kind,
            is_bluetooth: dev.is_bluetooth,
            container_key: dev.container_key,
            hw_id,
            family,
            outcome,
            identify_only: want_identify,
            cable_powered,
        });
    }
    drop(state);

    let mut merged = cable::merge_endpoints(probed);

    // XInput wireless controllers (Xbox Wireless Adapter / BT), deduplicated against HID XInput-capable pads.
    if read_extras {
        let has_hid_xinput = merged.iter().any(|m| {
            m.kind == DeviceKind::Controller && m.is_xinput_vendor && m.sample.battery.is_some()
        });
        if !has_hid_xinput {
            for pad in drivers::xinput::poll_wireless() {
                let key = cable::stable_hash(&format!("xinput:{}", pad.slot));
                let skipped = skip_extras.contains(&key);
                merged.push(cable::MergedDevice {
                    stable_key: key,
                    kind: DeviceKind::Controller,
                    sample: if skipped {
                        Sample::status(Connection::Detected)
                    } else {
                        Sample {
                            connection: Connection::Wireless,
                            product: None,
                            model: ModelName::from_product("Xbox Controller"),
                            battery: Some(Battery {
                                percent: pad.percent,
                                charging: false,
                            }),
                            mv: None,
                        }
                    },
                    container_keys: Vec::new(),
                    is_xinput_vendor: true,
                });
            }
        }
    }

    let mut bt_container_keys = Vec::new();
    for m in &merged {
        for &ck in &m.container_keys {
            if !bt_container_keys.contains(&ck) {
                bt_container_keys.push(ck);
            }
        }
    }

    // Assign primary slots `[Mouse, Keyboard, Headset]` and overflow + controllers to `extras` (max 16).
    let mut primary = [Sample::default(); 3];
    let mut taken = vec![false; merged.len()];
    for slot in Peripheral::ALL {
        let want_kind = DeviceKind::from_peripheral(slot);
        let best = merged
            .iter()
            .enumerate()
            .filter(|(i, m)| !taken[*i] && m.kind == want_kind)
            .max_by(|(_, a), (_, b)| {
                rank_merged(a)
                    .cmp(&rank_merged(b))
                    .then_with(|| b.stable_key.cmp(&a.stable_key))
            })
            .map(|(i, _)| i);
        if let Some(idx) = best {
            primary[slot as usize] = merged[idx].sample;
            taken[idx] = true;
        }
    }

    let mut extras = Vec::new();
    for (i, m) in merged.into_iter().enumerate() {
        if taken[i] || extras.len() >= 16 {
            continue;
        }
        extras.push(ExtraDevice {
            key: m.stable_key,
            kind: m.kind,
            state: DeviceState {
                sample: m.sample,
                last: None,
            },
        });
    }

    ScanReport {
        primary,
        extras,
        bt_container_keys,
    }
}
fn one(list: &[Collection], id: Id, page: u16, usage: u16) -> Option<&Collection> {
    let mut iter = list
        .iter()
        .filter(|c| c.id == id && c.page == page && c.usage == usage);
    let current = iter.next()?;
    iter.next().is_none().then_some(current)
}
fn can_query(input: u16) -> bool {
    matches!(input, 32 | 64)
}
fn choose_keyboard(cable: Sample, radio: Sample) -> Sample {
    if cable.connection == Connection::Usb {
        Sample {
            battery: cable.battery.or(radio.battery),
            ..cable
        }
    } else if radio.connection == Connection::Absent
        || (radio.connection == Connection::Unavailable && cable.connection == Connection::Detected)
    {
        cable
    } else {
        radio
    }
}
pub fn poll_devices(enabled: [bool; 3]) -> [Sample; 3] {
    discover_devices(enabled, [false; 3])
}

/// Identify disabled devices on explicit inventory passes. Metadata-only mode
/// takes precedence if the caller accidentally includes a device in both masks.
pub fn discover_devices(query: [bool; 3], identify_only: [bool; 3]) -> [Sample; 3] {
    if !query.contains(&true) && !identify_only.contains(&true) {
        return [Sample::default(); 3];
    }
    let Ok(list) = collections() else {
        return std::array::from_fn(|i| {
            if query[i] || identify_only[i] {
                Sample::status(Connection::Unavailable)
            } else {
                Sample::default()
            }
        });
    };
    scan(&list, query, identify_only, Collection::open, Probe::read)
}

fn scan<H>(
    list: &[Collection],
    query: [bool; 3],
    identify_only: [bool; 3],
    mut open: impl FnMut(&Collection, u32) -> io::Result<(H, HIDP_CAPS, String)>,
    mut read: impl FnMut(Probe, &H) -> io::Result<Sample>,
) -> [Sample; 3] {
    let mut inspect = |slot: usize, id, page, usage| {
        if !query[slot] && !identify_only[slot] {
            return Sample::default();
        }
        let Some(c) = one(list, id, page, usage) else {
            return Sample::default();
        };
        let Ok((_, caps, product)) = open(c, 0) else {
            return Sample::status(Connection::Unavailable);
        };
        let plan = match Probe::identify(id, &caps, &product) {
            Ok(plan) => plan,
            Err(status) => return Sample::status(status),
        };
        // Transport comes from the verified endpoint, independently of
        // whether its battery report can be read on this pass.
        let mut detected = Sample::status(if matches!(plan, Probe::UsbOnly | Probe::Wired) {
            Connection::Usb
        } else {
            Connection::Detected
        });
        detected.product = match (plan, product.as_str()) {
            (Probe::UsbOnly | Probe::Wired | Probe::Radio, "Rainy 75") => Some(Product::Rainy75),
            (Probe::Headset, _) => Some(Product::CloudCoreWireless),
            _ => None,
        };
        if identify_only[slot] || plan == Probe::UsbOnly {
            return detected;
        }
        // A hot-plug can replace a device between the two opens. Recheck the
        // actual command handle, including the report layout, before any I/O.
        let (file, caps, name) = match open(c, GENERIC_READ | GENERIC_WRITE) {
            Ok(v) => v,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::InvalidData | io::ErrorKind::NotFound
                ) =>
            {
                return Sample::default();
            }
            Err(_) => return detected,
        };
        if name != product || Probe::identify(id, &caps, &name) != Ok(plan) {
            return Sample::default();
        }
        Sample {
            product: detected.product,
            ..read(plan, &file).unwrap_or(detected)
        }
    };
    let mouse = inspect(0, MOUSE, 0xff02, 2);
    // Both endpoints can be present at once. A failed cable read cannot mask
    // a valid radio response or turn into a duplicate keyboard widget.
    let cable = inspect(1, KEY_WIRE, 0xff1c, 0x0092);
    let keyboard = if cable.battery.is_some() {
        cable
    } else {
        choose_keyboard(cable, inspect(1, KEY_RADIO, 0xff1c, 0x0092))
    };
    let headset = inspect(2, HYPERX, 0xff00, 1);
    [mouse, keyboard, headset]
}
pub(crate) fn parse_keyboard(reply: &[u8], sequence: u16) -> Option<Battery> {
    let data = reply.get(..10)?;
    // A pure echo of the fixed radio command carries a 06 in byte four.
    // Zero with no distinct status or payload is indistinguishable from that echo.
    if sequence == 0 && (!data.starts_with(&RAINY_RX) || data[8..10] == [0, 0]) {
        return None;
    }
    if data[0] != 4
        || data[1..3] != sequence.to_le_bytes()
        || data[3] != 0x1a
        || data[5..7] != [0, 0]
        || data[8] > 100
        || data[9] > 2
        // Padding after the payload is never evidence of a real zero.
        || data[4..].iter().all(|&b| b == 0)
    {
        return None;
    }
    Some(Battery {
        percent: data[8],
        charging: data[9] != 0,
    })
}
// The Rainy75 320F:5088 receiver has a distinct fixed five-byte query.
// Keep it separate from the sequenced 1A request on a long wired collection.
const RAINY_RX: [u8; 8] = [4, 0, 0, 0x1a, 6, 0, 0, 0];

fn radio_status(file: &OwnedHandle) -> io::Result<Option<Battery>> {
    let mut query = [0; 64];
    query[..RAINY_RX.len()].copy_from_slice(&RAINY_RX);
    // New private handle for this read, no pre-existing input queue. A write echo
    // can arrive before a real answer. Continue waiting within the original deadline.
    exchange(file, &mut query, true, 160)?;
    let start = Instant::now();
    for _ in 0..4 {
        let remain = 210u32.saturating_sub(start.elapsed().as_millis() as u32);
        if remain == 0 {
            break;
        }
        let mut reply = [0; 64];
        match transfer(file, &mut reply, Operation::Read, remain) {
            Ok(n) if n <= reply.len() => {
                if let Some(b) = parse_keyboard(&reply[..n], 0) {
                    return Ok(Some(b));
                }
                #[cfg(test)]
                eprintln!(
                    "Rainy75 RX len={n}, echo={}, header_required={}",
                    reply == query,
                    reply.starts_with(&RAINY_RX)
                );
            }
            Err(e) if e.raw_os_error() == Some(WAIT_TIMEOUT as i32) => break,
            Err(e) => return Err(e),
            _ => break,
        }
    }
    Ok(None)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probe {
    Mouse,
    UsbOnly,
    Radio,
    Wired,
    Headset,
}
impl Probe {
    // The collection usage was filtered by one() and verified by Collection::open.
    fn identify(id: Id, caps: &HIDP_CAPS, product: &str) -> Result<Self, Connection> {
        let input = caps.InputReportByteLength;
        let output = caps.OutputReportByteLength;
        match (id, product) {
            (MOUSE, _) if Receiver::validate(caps, product).is_ok() => Ok(Self::Mouse),
            (HYPERX, "HyperX Cloud Core Wireless HID") if caps.FeatureReportByteLength == 64 => {
                Ok(Self::Headset)
            }
            (KEY_WIRE, "Rainy 75") if output == 64 && can_query(input) => Ok(Self::Wired),
            // The product can confirm a cable even on short, status-only firmware.
            (KEY_WIRE, "Rainy 75") => Ok(Self::UsbOnly),
            (KEY_RADIO, "Wireless Gaming Keyboard" | "Rainy 75") => {
                if (input, output) == (64, 64) {
                    Ok(Self::Radio)
                } else {
                    Err(Connection::Unavailable)
                }
            }
            _ => Err(Connection::Absent),
        }
    }

    fn read(self, file: &OwnedHandle) -> io::Result<Sample> {
        match self {
            Self::Mouse => Ok(match Receiver::read_handle(file)? {
                Reading::Live(b) => Sample::reading(b, Connection::Wireless),
                Reading::NoLink => Sample::status(Connection::NoLink),
            }),
            Self::Headset => headset_status(|command, header| feature(file, command, header)),
            Self::UsbOnly => Ok(Sample::status(Connection::Usb)),
            Self::Wired => wired_status(file),
            Self::Radio => Ok(match radio_status(file)? {
                Some(b) => Sample::reading(b, Connection::Wireless),
                None => Sample::status(Connection::NoLink),
            }),
        }
    }
}

fn wired_status(file: &OwnedHandle) -> io::Result<Sample> {
    static SEQUENCE: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(1);
    let link = Connection::Usb;
    let missing = Sample::status(link);
    // Evision request 1A only. No configuration session, key map or lighting changes.
    let seq = SEQUENCE
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        .max(1);
    let mut query = [0; 64];
    query[0] = 4;
    query[1..3].copy_from_slice(&seq.to_le_bytes());
    query[3] = 0x1a;
    if let Err(_err) = exchange(file, &mut query, true, 200) {
        #[cfg(test)]
        eprintln!("keyboard {link:?} send: {_err}");
        return Ok(missing);
    }
    let start = Instant::now();
    for _ in 0..5 {
        let mut reply = [0; 64];
        let remaining = 450u32.saturating_sub(start.elapsed().as_millis() as u32);
        if remaining == 0 {
            break;
        }
        match transfer(file, &mut reply, Operation::Read, remaining) {
            Ok(n) if n <= reply.len() => {
                #[cfg(test)]
                eprintln!(
                    "keyboard {link:?} n={n} matched={} id={} cmd={}",
                    reply[1..3] == seq.to_le_bytes(),
                    reply[0],
                    reply[3]
                );
                if let Some(b) = parse_keyboard(&reply[..n], seq) {
                    return Ok(Sample::reading(b, link));
                }
                if reply[1..3] == seq.to_le_bytes() && (n == 8 || reply == query) {
                    break;
                }
            }
            Err(_error) => {
                #[cfg(test)]
                eprintln!("keyboard {link:?} read: {_error}");
                break;
            }
            _ => break,
        }
    }
    Ok(missing)
}
// Rounded millivolt calibration knots from HyperBatteryMonitor, see licenses and
// docs/devices.md. Cloud Core exposes a voltage. Its percentage is an estimate.
pub(crate) fn voltage_level(mv: u16, charging: bool) -> u8 {
    let steps: [u16; 11] = if charging {
        [
            3400, 3831, 3871, 3916, 3930, 3946, 3967, 4000, 4050, 4090, 4130,
        ]
    } else {
        [
            3517, 3651, 3700, 3738, 3763, 3785, 3838, 3905, 3954, 4042, 4121,
        ]
    };
    if mv <= steps[0] {
        return 0;
    }
    for (i, pair) in steps.windows(2).enumerate() {
        if mv <= pair[1] {
            let delta = pair[1] - pair[0];
            return (10 * i) as u8 + ((10 * (mv - pair[0]) + delta / 2) / delta) as u8;
        }
    }
    100
}
pub(crate) fn parse_headset(data: &[u8]) -> Option<Sample> {
    if data.len() < 13 || data[..3] != [0xff, 0x12, 5] {
        return None;
    }
    let mv = u16::from_le_bytes([data[11], data[12]]);
    if !CELL_MV.contains(&mv) || !matches!(data[9], 3 | 5 | 6) {
        return None;
    }
    let charging = data[9] == 5;
    let percent = if data[9] == 6 {
        100
    } else {
        voltage_level(mv, charging)
    };
    Some(Sample {
        connection: Connection::Wireless,
        battery: Some(Battery { percent, charging }),
        mv: Some(mv),
        product: None,
        model: ModelName::default(),
    })
}
fn feature(file: &OwnedHandle, command: &[u8], header: [u8; 3]) -> io::Result<Option<[u8; 64]>> {
    let mut report = [0; 64];
    report[..command.len()].copy_from_slice(command);
    transfer(file, &mut report, Operation::SetFeature, 200)?;
    // The first reply can be an idle marker or a previous operation. Match response type.
    let start = Instant::now();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(17));
        let mut output = [0; 64];
        output[0] = 0xff;
        let n = transfer(file, &mut output, Operation::GetFeature, 170)?;
        #[cfg(test)]
        if output[1] != 1 {
            eprintln!(
                "HyperX: n={n}, type={:02x?} state={:02x} data={} {}",
                &output[..3],
                output[9],
                output[11],
                output[12]
            );
        }
        if n >= 12 && output[..3] == header {
            return Ok(Some(output));
        }
        if start.elapsed() >= Duration::from_millis(200) {
            break;
        }
    }
    Ok(None)
}
fn headset_status(
    mut query: impl FnMut(&[u8], [u8; 3]) -> io::Result<Option<[u8; 64]>>,
) -> io::Result<Sample> {
    let query_link = [
        0xff, 7, 0, 0xfd, 4, 0, 0, 2, 0x82, 3, 5, 0x29, 0x0f, 0, 0, 3, 0x68, 0x10,
    ];
    let query_cell = [0xff, 7, 0, 0xfd, 4, 0x0c, 0xf1, 2, 1, 4, 0xf0, 0x0c];
    // Treat any voltage as stale until this poll has confirmed a live link.
    match query(&query_link, [0xff, 0x0c, 5])?.map(|data| data[11]) {
        Some(1) => {}
        Some(3) => return Ok(Sample::status(Connection::NoLink)),
        _ => return Ok(Sample::status(Connection::Detected)),
    }
    Ok(query(&query_cell, [0xff, 0x12, 5])?
        .as_ref()
        .and_then(|b| parse_headset(b))
        .unwrap_or_else(|| Sample::status(Connection::Detected)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidates() -> [Collection; 4] {
        [
            (MOUSE, 0xff02, 2),
            (KEY_WIRE, 0xff1c, 0x92),
            (KEY_RADIO, 0xff1c, 0x92),
            (HYPERX, 0xff00, 1),
        ]
        .map(|(id, page, usage)| Collection {
            id,
            page,
            usage,
            path: Vec::new(),
        })
    }

    fn descriptor(c: &Collection) -> ((), HIDP_CAPS, String) {
        let (name, len) = match c.id {
            MOUSE => ("Wireless mouse 8k NANO dongle-L", 17),
            KEY_WIRE => ("Rainy 75", 64),
            KEY_RADIO => ("Wireless Gaming Keyboard", 64),
            HYPERX => ("HyperX Cloud Core Wireless HID", 0),
            _ => unreachable!(),
        };
        let caps = HIDP_CAPS {
            UsagePage: c.page,
            Usage: c.usage,
            InputReportByteLength: len,
            OutputReportByteLength: len,
            FeatureReportByteLength: if c.id == HYPERX { 64 } else { 0 },
            ..Default::default()
        };
        ((), caps, name.into())
    }

    #[test]
    fn disabled_devices_can_be_rediscovered_without_battery_access() {
        let samples = scan(
            &candidates(),
            [false; 3],
            [true; 3],
            |c, access| {
                assert_eq!(access, 0);
                Ok(descriptor(c))
            },
            |_, _| panic!("metadata only"),
        );
        assert_eq!(samples[0].connection, Connection::Detected);
        assert_eq!(samples[1].connection, Connection::Usb);
        assert_eq!(samples[2].connection, Connection::Detected);
    }

    #[test]
    fn product_names_require_a_live_specific_descriptor_and_do_not_survive_absence() {
        let keyboard = Peripheral::Keyboard;
        let headset = Peripheral::Headset;
        for muted in [false, true] {
            for product in ["Wireless Gaming Keyboard", "Rainy 75"] {
                let samples = scan(
                    &candidates()[2..],
                    [!muted; 3],
                    [muted; 3],
                    |c, _| {
                        let (handle, caps, mut name) = descriptor(c);
                        if c.id == KEY_RADIO {
                            name = product.to_owned();
                        }
                        Ok((handle, caps, name))
                    },
                    |_, _| Ok(Sample::status(Connection::NoLink)),
                );
                let mut book = DeviceBook::default();
                book.observe(samples, 200);
                let name = book.0[1].sample.label(keyboard);
                assert_eq!(
                    name,
                    if product == "Rainy 75" {
                        "WOBKEY Rainy 75"
                    } else {
                        crate::tr!(charge_keyboard)
                    }
                );
                assert_eq!(
                    book.0[2].sample.label(headset),
                    "HyperX Cloud Core Wireless"
                );
                book.observe([Sample::default(); 3], 300);
                assert_eq!(
                    book.0[1].sample.label(keyboard),
                    crate::tr!(charge_keyboard)
                );
                assert_eq!(book.0[2].sample.label(headset), crate::tr!(charge_headset));
            }
        }
    }

    #[test]
    fn matching_ids_without_matching_products_or_usages_are_not_devices() {
        for identify_only in [true, false] {
            let samples = scan(
                &candidates(),
                [!identify_only; 3],
                [identify_only; 3],
                |c, access| {
                    assert_eq!(access, 0);
                    let (_, caps, _) = descriptor(c);
                    Ok(((), caps, "A different product".into()))
                },
                |_, _| panic!("foreign product"),
            );
            assert_eq!(samples, [Sample::default(); 3]);
        }
        let mut list = candidates();
        for c in &mut list {
            c.usage += 1;
        }
        let samples = scan(
            &list,
            [true; 3],
            [false; 3],
            |_, _| -> io::Result<((), _, _)> { panic!("foreign usage") },
            |_, _| panic!("foreign usage"),
        );
        assert_eq!(samples, [Sample::default(); 3]);
    }

    #[test]
    fn only_a_verified_receiver_can_report_a_missing_link() {
        let samples = scan(
            &candidates(),
            [true; 3],
            [false; 3],
            |c, access| {
                assert_eq!(access, 0);
                let (_, mut caps, name) = descriptor(c);
                caps.InputReportByteLength = 8;
                caps.FeatureReportByteLength = 8;
                Ok(((), caps, name))
            },
            |_, _| panic!("unsupported reports"),
        );
        assert_eq!(samples[1].connection, Connection::Usb);
        assert_eq!(samples[1].product, Some(Product::Rainy75));
        assert!(!samples.iter().any(|s| s.connection == Connection::NoLink));
        let samples = scan(
            &candidates(),
            [true; 3],
            [false; 3],
            |c, access| {
                let (_, caps, name) = descriptor(c);
                Ok((
                    (),
                    caps,
                    if access == 0 {
                        name
                    } else {
                        "Replacement".into()
                    },
                ))
            },
            |_, _| panic!("device changed between opens"),
        );
        assert_eq!(samples, [Sample::default(); 3]);
    }

    #[test]
    fn failure_after_identification_preserves_only_the_confirmed_device() {
        let samples = scan(
            &candidates(),
            [true; 3],
            [false; 3],
            |c, access| match (c.id, access) {
                (MOUSE, _) => Err(io::ErrorKind::TimedOut.into()),
                (KEY_WIRE, rights) if rights != 0 => Err(io::ErrorKind::PermissionDenied.into()),
                (KEY_RADIO, _) => Err(io::ErrorKind::PermissionDenied.into()),
                _ => Ok(descriptor(c)),
            },
            |_, _| Err(io::ErrorKind::TimedOut.into()),
        );
        assert_eq!(samples[0].connection, Connection::Unavailable);
        assert_eq!(samples[1].connection, Connection::Usb);
        assert_eq!(samples[2].connection, Connection::Detected);
    }

    fn keyboard_probe(id: Id, product: &str, input: u16, output: u16) -> Result<Probe, Connection> {
        let caps = HIDP_CAPS {
            UsagePage: 0xff1c,
            Usage: 0x92,
            InputReportByteLength: input,
            OutputReportByteLength: output,
            ..Default::default()
        };
        Probe::identify(id, &caps, product)
    }

    #[test]
    fn radio_cannot_enter_the_wired_protocol_or_retry_an_unsupported_layout() {
        let radio = |input| keyboard_probe(KEY_RADIO, "Wireless Gaming Keyboard", input, 64);
        assert_eq!(radio(64), Ok(Probe::Radio));
        for size in [8, 32] {
            assert_eq!(radio(size), Err(Connection::Unavailable));
        }
        assert!(keyboard_probe(KEY_RADIO, "Different keyboard", 64, 64).is_err());
    }

    #[test]
    fn a_recognized_keyboard_stays_wired_without_a_queryable_report() {
        for input in [32, 64] {
            assert_eq!(
                keyboard_probe(KEY_WIRE, "Rainy 75", input, 64).unwrap(),
                Probe::Wired
            );
        }
        for (input, output) in [(8, 64), (8, 0), (16, 64), (64, 16)] {
            assert_eq!(
                keyboard_probe(KEY_WIRE, "Rainy 75", input, output).unwrap(),
                Probe::UsbOnly
            );
        }
        assert!(keyboard_probe(KEY_WIRE, "Different keyboard", 64, 64).is_err());
    }

    #[test]
    fn hyperx_requires_a_positive_link_before_requesting_a_voltage() {
        let mut cell = [0; 64];
        cell[..13].copy_from_slice(&[
            0xff, 0x12, 0x05, 0xfe, 0x0c, 4, 0x1f, 0x0b, 1, 5, 5, 0x6a, 0x0f,
        ]);
        for (link, expected) in [
            (None, Sample::status(Connection::Detected)),
            (Some(3), Sample::status(Connection::NoLink)),
            (Some(0xff), Sample::status(Connection::Detected)),
            (
                Some(1),
                Sample {
                    connection: Connection::Wireless,
                    battery: Some(Battery {
                        percent: 50,
                        charging: true,
                    }),
                    mv: Some(3946),
                    product: None,
                    model: ModelName::default(),
                },
            ),
        ] {
            let mut cell_queries = 0;
            let sample = headset_status(|_, header| match header {
                [0xff, 0x0c, 5] => Ok(link.map(|state| {
                    let mut data = [0; 64];
                    data[..3].copy_from_slice(&header);
                    data[11] = state;
                    data
                })),
                [0xff, 0x12, 5] => {
                    cell_queries += 1;
                    Ok(Some(cell))
                }
                _ => panic!("unexpected status request"),
            })
            .unwrap();
            assert_eq!(sample, expected);
            assert_eq!(cell_queries, u8::from(link == Some(1)));
        }
    }

    #[test]
    #[ignore = "read-only check of the matching Rainy75 radio receiver without reading key input"]
    fn check_rainy_receiver_only() {
        let list = collections().unwrap();
        let receiver = one(&list, KEY_RADIO, 0xff1c, 0x0092).expect("one known receiver");
        let probe = std::env::var("BARLETS_RAINY_CHECK").as_deref() == Ok("once");
        let attempts = if probe { 12 } else { 1 };
        for n in 0..attempts {
            if n == 6 {
                std::thread::sleep(Duration::from_millis(2480));
            }
            let start = Instant::now();
            let s = scan(
                std::slice::from_ref(receiver),
                [false, true, false],
                [false; 3],
                Collection::open,
                Probe::read,
            )[1];
            eprintln!(
                "Radio {} in {}ms {:?}",
                n + 1,
                start.elapsed().as_millis(),
                s
            );
            if let Some(b) = s.battery {
                assert!(b.percent <= 100);
                break;
            }
            if n + 1 < attempts {
                std::thread::sleep(Duration::from_millis(223).saturating_sub(start.elapsed()));
            }
        }
    }
    #[test]
    fn rainy_radio_fixed_command_must_not_turn_its_own_echo_into_zero() {
        let mut frame = [0u8; 64];
        frame[..5].copy_from_slice(&[4, 0, 0, 0x1a, 6]);
        assert_eq!(parse_keyboard(&frame, 0), None, "no payload");
        frame[8] = 86;
        assert_eq!(
            parse_keyboard(&frame, 0),
            Some(Battery {
                percent: 86,
                charging: false
            })
        );
        for (index, value) in [
            (0, 3),
            (1, 1),
            (3, 0),
            (4, 5),
            (5, 1),
            (6, 2),
            (7, 1),
            (8, 101),
            (9, 9),
        ] {
            let mut other = frame;
            other[index] = value;
            assert_eq!(parse_keyboard(&other, 0), None, "bad field {index}");
        }
        frame[8] = 0;
        frame[9] = 1;
        assert_eq!(
            parse_keyboard(&frame, 0),
            Some(Battery {
                percent: 0,
                charging: true
            })
        );
    }
    #[test]
    fn short_wired_layout_is_status_only_and_radio_cannot_add_a_duplicate() {
        assert!(!can_query(8));
        assert!(can_query(32));
        assert!(can_query(64));
        let cable = Sample::status(Connection::Usb);
        let disconnected = Sample::status(Connection::NoLink);
        let radio = Sample::reading(
            Battery {
                percent: 44,
                charging: false,
            },
            Connection::Wireless,
        );
        assert_eq!(choose_keyboard(cable, disconnected), cable);
        let linked = choose_keyboard(cable, radio);
        assert_eq!(linked.connection, Connection::Usb);
        assert_eq!(linked.battery, radio.battery);
        assert_eq!(choose_keyboard(Sample::default(), radio), radio);
    }
}
