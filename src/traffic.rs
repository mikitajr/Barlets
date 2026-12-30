//! Passive, system-wide traffic on physical links, including local network traffic.
//! Only the previous counters and their local interface keys survive each call.

use std::time::{Duration, Instant};
use windows_sys::Win32::NetworkManagement::{
    IpHelper::{
        FreeMibTable, GetIfEntry2, GetIfTable2Ex, IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211,
        IF_TYPE_WWANPP, IF_TYPE_WWANPP2, MIB_IF_ROW2, MibIfTableNormalWithoutStatistics,
    },
    Ndis::{IfOperStatusUp, MediaConnectStateDisconnected},
};

/// Bytes per second since the preceding sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rates {
    pub down: u64,
    pub up: u64,
}

#[derive(Clone, Copy, Default)]
struct Counters {
    luid: u64,
    received: u64,
    sent: u64,
}

#[derive(Default)]
struct Snapshot {
    links: [Counters; 16],
    len: usize,
}

#[derive(Default)]
pub struct Meter {
    previous: Option<(Instant, Snapshot)>,
}

impl Meter {
    /// One cadence for every visible traffic indicator, busy or idle.
    pub const INTERVAL: Duration = Duration::from_secs(1);

    /// A missing or discontinuous interval yields None. Only two valid
    /// readings can establish idle.
    pub fn sample(&mut self) -> Option<Rates> {
        let current = read_counters();
        self.observe(Instant::now(), current)
    }

    fn observe(&mut self, now: Instant, current: Option<Snapshot>) -> Option<Rates> {
        // Replace even on failure so a later reading never spans a lost sample.
        let previous = self.previous.take();
        let current = &self.previous.insert((now, current?)).1;
        let (then, previous) = previous?;
        let elapsed = now.checked_duration_since(then)?;
        // Keep delayed samples accurate but never average across sleep or a long stall.
        if elapsed.is_zero() || elapsed > Duration::from_secs(6) || current.len != previous.len {
            return None;
        }

        let mut received = 0u64;
        let mut sent = 0u64;
        for link in &current.links[..current.len] {
            let old = previous.links[..previous.len]
                .iter()
                .find(|old| old.luid == link.luid)?;
            received = received.checked_add(link.received.checked_sub(old.received)?)?;
            sent = sent.checked_add(link.sent.checked_sub(old.sent)?)?;
        }
        let per_second = |bytes: u64| (bytes as f64 / elapsed.as_secs_f64()).round() as u64;
        Some(Rates {
            down: per_second(received),
            up: per_second(sent),
        })
    }
}

fn active(row: &MIB_IF_ROW2) -> bool {
    // MIB_IF_ROW2 bitfield order in netioapi.h. A Wi-Fi adapter need not
    // advertise a connector. Exclude software adapters and stacked filters.
    const HARDWARE: u8 = 1;
    const FILTER: u8 = 1 << 1;
    const DISCONNECTED: u8 = 1 << 4;
    const ENDPOINT: u8 = 1 << 7;
    let flags = row.InterfaceAndOperStatusFlags._bitfield;
    flags & (HARDWARE | FILTER | DISCONNECTED | ENDPOINT) == HARDWARE
        && row.OperStatus == IfOperStatusUp
        && row.MediaConnectState != MediaConnectStateDisconnected
        && matches!(
            row.Type,
            IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211 | IF_TYPE_WWANPP | IF_TYPE_WWANPP2
        )
}

fn collect_links(
    rows: &[MIB_IF_ROW2],
    mut octets: impl FnMut(&MIB_IF_ROW2) -> Option<(u64, u64)>,
) -> Option<Snapshot> {
    let mut result = Snapshot::default();
    for row in rows.iter().filter(|row| active(row)) {
        // SAFETY: Value is the u64 representation of the initialized NET_LUID union.
        let luid = unsafe { row.InterfaceLuid.Value };
        if luid == 0
            || result.links[..result.len]
                .iter()
                .any(|link| link.luid == luid)
        {
            return None;
        }
        // Do not publish a partial total if there are more links than fit.
        let link = result.links.get_mut(result.len)?;
        let (received, sent) = octets(row)?;
        *link = Counters {
            luid,
            received,
            sent,
        };
        result.len += 1;
    }
    (result.len > 0).then_some(result)
}

fn read_octets(link: &MIB_IF_ROW2) -> Option<(u64, u64)> {
    let mut row = MIB_IF_ROW2 {
        InterfaceLuid: link.InterfaceLuid,
        ..Default::default()
    };
    // SAFETY: writable row initialized with the LUID from the current table.
    // The link may have gone down since we enumerated it.
    if unsafe { GetIfEntry2(&mut row) } != 0 || !active(&row) {
        return None;
    }
    Some((row.InOctets, row.OutOctets))
}

fn read_counters() -> Option<Snapshot> {
    let mut table = std::ptr::null_mut();
    // Enumerate without asking every virtual adapter and filter for statistics.
    // SAFETY: the out pointer is writable and receives the allocated table.
    if unsafe { GetIfTable2Ex(MibIfTableNormalWithoutStatistics, &mut table) } != 0
        || table.is_null()
    {
        return None;
    }
    // SAFETY: on success the C table owns NumEntries aligned, contiguous rows.
    // Use the field address to respect header padding. No references escape
    // collect_links(), which returns owned counters before we release the table.
    unsafe {
        let rows = std::slice::from_raw_parts(
            (&raw const (*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        let current = collect_links(rows, read_octets);
        FreeMibTable(table.cast());
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::NetworkManagement::{
        IpHelper::{IF_TYPE_PPP, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL},
        Ndis::{IfOperStatusDown, NET_LUID_LH},
    };

    fn link(id: u64, down: u64, up: u64) -> MIB_IF_ROW2 {
        let mut row = MIB_IF_ROW2 {
            Type: IF_TYPE_IEEE80211,
            InterfaceLuid: NET_LUID_LH { Value: id },
            OperStatus: IfOperStatusUp,
            InOctets: down,
            OutOctets: up,
            ..Default::default()
        };
        row.InterfaceAndOperStatusFlags._bitfield = 1;
        row
    }

    fn snapshot(rows: &[MIB_IF_ROW2]) -> Option<Snapshot> {
        collect_links(rows, |row| Some((row.InOctets, row.OutOctets)))
    }

    #[test]
    fn only_active_hardware_counts() {
        let mut row = link(1, 0, 0);
        for kind in [
            IF_TYPE_IEEE80211,
            IF_TYPE_ETHERNET_CSMACD,
            IF_TYPE_WWANPP,
            IF_TYPE_WWANPP2,
        ] {
            row.Type = kind;
            assert!(snapshot(&[row]).is_some());
        }
        for kind in [IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_PPP, IF_TYPE_TUNNEL] {
            row.Type = kind;
            assert!(snapshot(&[row]).is_none());
        }
        row.Type = IF_TYPE_ETHERNET_CSMACD;
        for flags in [0, 0b100, 0b111, 0x81, 0x11] {
            row.InterfaceAndOperStatusFlags._bitfield = flags;
            assert!(snapshot(&[row]).is_none());
        }
        row.InterfaceAndOperStatusFlags._bitfield = 5;
        row.OperStatus = IfOperStatusDown;
        assert!(snapshot(&[row]).is_none());
    }

    #[test]
    fn uses_actual_interval_and_per_link_deltas_in_any_order() {
        let mut meter = Meter::default();
        let t = Instant::now();
        let a = 1 << 40;
        let first = [link(1, a, 300), link(2, 200, a)];
        let next = [link(2, 500, a + 30), link(1, a + 150, 330)];
        assert_eq!(meter.observe(t, snapshot(&first)), None);
        assert_eq!(
            meter.observe(t + Duration::from_millis(1500), snapshot(&next)),
            Some(Rates { down: 300, up: 40 })
        );
        assert_eq!(
            meter.observe(t + Duration::from_secs(3), snapshot(&next)),
            Some(Rates::default())
        );
    }

    #[test]
    fn one_second_samples_use_elapsed_time_and_reprime_after_a_long_pause() {
        assert_eq!(Meter::INTERVAL, Duration::from_secs(1));
        let mut meter = Meter::default();
        let t = Instant::now();
        let mut read = |ms, down, up| {
            meter.observe(
                t + Duration::from_millis(ms),
                snapshot(&[link(1, down, up)]),
            )
        };
        assert_eq!(read(0, 100, 50), None);
        assert_eq!(read(1_000, 300, 100), Some(Rates { down: 200, up: 50 }));
        // A delayed wake is still one reading. Divide by the actual 1.25 s.
        assert_eq!(read(2_250, 400, 125), Some(Rates { down: 80, up: 20 }));
        assert_eq!(read(12_250, 8_000, 800), None);
        assert_eq!(read(13_250, 8_000, 800), Some(Rates::default()));
    }

    #[test]
    fn queries_only_live_hardware_and_never_uses_partial_statistics() {
        let mut filter = link(1, 900, 0);
        filter.InterfaceAndOperStatusFlags._bitfield = 3;
        let rows = [filter, link(2, 1, 0), link(3, 2, 0)];
        let mut calls = 0;
        let result = collect_links(&rows, |row| {
            calls += 1;
            (row.InOctets == 1).then_some((5, 6))
        });
        assert_eq!(calls, 2);
        assert!(result.is_none());
        assert!(snapshot(&[rows[1], rows[1]]).is_none());
    }

    #[test]
    fn missing_link_changed_link_reset_and_long_pause_reprime() {
        let mut meter = Meter::default();
        let t = Instant::now();
        let mut read =
            |s, rows: &[MIB_IF_ROW2]| meter.observe(t + Duration::from_secs(s), snapshot(rows));
        let before = link(1, 500, 300);
        let after = link(2, 8_000_000, 800);
        assert_eq!(read(0, &[before]), None);
        assert_eq!(read(1, &[after]), None);
        assert_eq!(read(2, &[link(2, 9_000_000, 5)]), None);
        assert_eq!(
            read(3, &[link(2, 9_000_005, 9)]),
            Some(Rates { down: 5, up: 4 })
        );
        assert_eq!(read(4, &[]), None);
        assert_eq!(read(5, &[before]), None);
        assert_eq!(read(5, &[before]), None);
        assert_eq!(read(40, &[before]), None);
        assert_eq!(read(43, &[before]), Some(Rates::default()));
    }

    #[test]
    #[ignore = "read-only probe of local Windows interface counters"]
    fn local_sampling_cost() {
        let mut meter = Meter::default();
        assert_eq!(meter.sample(), None);
        let start = Instant::now();
        let mut valid = 0;
        for _ in 0..100 {
            valid += usize::from(meter.sample().is_some());
        }
        eprintln!(
            "100 local samples, {valid} valid, mean {:?}, meter {} bytes",
            start.elapsed() / 100,
            size_of::<Meter>()
        );
    }
}
