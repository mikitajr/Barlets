//! Battery telemetry only, on a small allowlist. Models which share USB IDs are checked
//! against product names, vendor collections and report sizes before any command.
use super::*;
use std::time::{Duration, Instant};
const KEY_WIRE: Id = Id(0x320f, 0x5055);
const KEY_RADIO: Id = Id(0x320f, 0x5088);
const HYPERX: Id = Id(0x0951, 0x173f);
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum Peripheral {
    Mouse,
    Keyboard,
    Headset,
}
impl Peripheral {
    pub const ALL: [Self; 3] = [Self::Mouse, Self::Keyboard, Self::Headset];
    pub fn label(self) -> &'static str {
        match self {
            Self::Mouse => "Беспроводная мышь",
            Self::Keyboard => "WOBKEY Rainy 75",
            Self::Headset => "HyperX Cloud Core Wireless",
        }
    }
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    #[default]
    Absent,
    Usb,
    Wireless,
    NoLink,
    Unavailable,
}
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub connection: Connection,
    pub battery: Option<Battery>,
    /// Available for the HyperX voltage estimate only.
    pub mv: Option<u16>,
}
impl Sample {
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
    } else {
        radio
    }
}
pub fn poll_devices(enabled: [bool; 3]) -> [Sample; 3] {
    if !enabled.iter().any(|&v| v) {
        return [Sample::default(); 3];
    }
    let Ok(list) = collections() else {
        return [Sample::status(Connection::Unavailable); 3];
    };
    let mut samples = [Sample::default(); 3];
    if enabled[0]
        && let Some(c) = one(&list, MOUSE, 0xff02, 2)
    {
        samples[0] = match Receiver(c.clone()).read() {
            Ok(Reading::Live(b)) => Sample::reading(b, Connection::Wireless),
            Ok(Reading::NoLink) => Sample::status(Connection::NoLink),
            Err(_) => Sample::status(Connection::Unavailable),
        };
    }
    if enabled[1] {
        let usb = one(&list, KEY_WIRE, 0xff1c, 0x0092);
        let radio = one(&list, KEY_RADIO, 0xff1c, 0x0092);
        // Both endpoints can be present at once. A failed cable read cannot mask a valid
        // radio response, and two transports never turn into duplicate keyboard widgets.
        if let Some(c) = usb
            && let Ok(value) = keyboard(c)
        {
            samples[1] = value;
        }
        if samples[1].battery.is_none()
            && let Some(c) = radio
            && let Ok(value) = keyboard(c)
        {
            samples[1] = choose_keyboard(samples[1], value);
        }
    }
    if enabled[2]
        && let Some(c) = one(&list, HYPERX, 0xff00, 1)
    {
        samples[2] = headset(c).unwrap_or_else(|_| Sample::status(Connection::Unavailable));
    }
    samples
}
pub(super) fn parse_keyboard(reply: &[u8], sequence: u16) -> Option<Battery> {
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
        || reply[4..].iter().all(|&b| b == 0)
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
fn keyboard(c: &Collection) -> io::Result<Sample> {
    static SEQUENCE: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(1);
    let (file, caps, product) = c.open(GENERIC_READ | GENERIC_WRITE)?;
    let wire = c.id == KEY_WIRE;
    let is_rainy = if wire {
        product == "Rainy 75"
    } else {
        c.id == KEY_RADIO && matches!(product.as_str(), "Wireless Gaming Keyboard" | "Rainy 75")
    };
    if !is_rainy
        || !matches!(caps.InputReportByteLength, 8 | 32 | 64)
        || caps.OutputReportByteLength != 64
    {
        return Err(io::Error::other("Unknown keyboard report layout"));
    }
    let link = if wire {
        Connection::Usb
    } else {
        Connection::Wireless
    };
    let missing = Sample::status(if wire { link } else { Connection::NoLink });
    // The short wired collection cannot return the ten required bytes. Skip
    // both the request and its timeout, retaining USB status for the device list.
    if !can_query(caps.InputReportByteLength) {
        return Ok(missing);
    }
    if !wire && caps.InputReportByteLength == 64 {
        return Ok(match radio_status(&file)? {
            Some(b) => Sample::reading(b, link),
            None => missing,
        });
    }
    // Evision request 1A only. No configuration session, key map or lighting changes.
    let seq = SEQUENCE
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        .max(1);
    let mut query = [0; 64];
    query[0] = 4;
    query[1..3].copy_from_slice(&seq.to_le_bytes());
    query[3] = 0x1a;
    if let Err(_err) = exchange(&file, &mut query, true, 200) {
        #[cfg(test)]
        eprintln!("keyboard {link:?} send: {_err}");
        return Ok(missing);
    }
    let start = Instant::now();
    for _ in 0..5 {
        let mut reply = [0; 64];
        let remaining = (if wire { 450u32 } else { 1700u32 })
            .saturating_sub(start.elapsed().as_millis() as u32);
        if remaining == 0 {
            break;
        }
        match transfer(&file, &mut reply, Operation::Read, remaining) {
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
pub(super) fn voltage_level(mv: u16, charging: bool) -> u8 {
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
pub(super) fn parse_headset(data: &[u8]) -> Option<Sample> {
    if data.len() < 13 || data[..3] != [0xff, 0x12, 5] {
        return None;
    }
    let mv = u16::from_le_bytes([data[11], data[12]]);
    if !(3000..=4450).contains(&mv) || !matches!(data[9], 3 | 5 | 6) {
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
fn headset(c: &Collection) -> io::Result<Sample> {
    let (file, caps, product) = c.open(GENERIC_READ | GENERIC_WRITE)?;
    if product != "HyperX Cloud Core Wireless HID" || caps.FeatureReportByteLength != 64 {
        return Err(io::Error::other("Unknown audio receiver"));
    }
    let query_link = [
        0xff, 7, 0, 0xfd, 4, 0, 0, 2, 0x82, 3, 5, 0x29, 0x0f, 0, 0, 3, 0x68, 0x10,
    ];
    let query_cell = [0xff, 7, 0, 0xfd, 4, 0x0c, 0xf1, 2, 1, 4, 0xf0, 0x0c];
    match feature(&file, &query_link, [0xff, 0x0c, 5])? {
        Some(data) if data[11] == 3 => return Ok(Sample::status(Connection::NoLink)),
        Some(data) if data[11] != 1 => return Ok(Sample::status(Connection::Unavailable)),
        _ => {}
    }
    Ok(feature(&file, &query_cell, [0xff, 0x12, 5])?
        .as_ref()
        .and_then(|b| parse_headset(b))
        .unwrap_or_else(|| Sample::status(Connection::Unavailable)))
}

#[cfg(test)]
mod tests {
    use super::*;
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
            let s = keyboard(receiver).unwrap();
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
