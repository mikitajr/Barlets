use super::{
    Connection, DeviceKind, DeviceSlot, Display, Sample, ScanReport, peripherals::CELL_MV,
};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastReading {
    pub percent: u8,
    pub mv: Option<u16>,
    pub seen: i64,
}
impl LastReading {
    fn valid(self, now: i64) -> bool {
        self.percent <= 100
            && self.mv.is_none_or(|v| CELL_MV.contains(&v))
            && (0..=7 * 86400).contains(&now.saturating_sub(self.seen))
    }
}
pub type History = [Option<LastReading>; 3];
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DeviceState {
    pub sample: Sample,
    pub last: Option<LastReading>,
}
impl DeviceState {
    pub fn display(&self) -> Display {
        if let Some(b) = self.sample.battery {
            Display::Live(b)
        } else if let Some(last) = self.last {
            Display::LastKnown(last.percent)
        } else {
            Display::Unknown
        }
    }
    pub fn present(&self) -> bool {
        matches!(
            self.sample.connection,
            Connection::Usb | Connection::Wireless | Connection::NoLink | Connection::Detected
        )
    }
    fn observe_sample(&mut self, sample: Sample, now: i64) -> bool {
        let sample = sample.validated();
        let mut changed = self.sample != sample;
        self.sample = sample;
        if let Some(b) = sample.battery {
            self.last = Some(LastReading {
                percent: b.percent,
                mv: sample.mv,
                seen: now,
            });
        } else if self.last.is_some_and(|last| !last.valid(now)) {
            self.last = None;
            changed = true;
        }
        changed
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtraDevice {
    pub key: u64,
    pub kind: DeviceKind,
    pub state: DeviceState,
}

#[derive(Clone, Debug, Default)]
pub struct DeviceBook(pub [DeviceState; 3], pub Vec<ExtraDevice>);
impl DeviceBook {
    pub fn from_history(entries: History, now: i64) -> Self {
        Self(
            entries.map(|entry| DeviceState {
                last: entry.filter(|s| s.valid(now)),
                ..Default::default()
            }),
            Vec::new(),
        )
    }
    pub fn observe(&mut self, values: [Sample; 3], now: i64) -> bool {
        let mut changed = false;
        for (state, sample) in self.0.iter_mut().zip(values) {
            changed |= state.observe_sample(sample, now);
        }
        changed
    }
    pub fn observe_report(&mut self, report: ScanReport, now: i64) -> bool {
        let mut changed = self.observe(report.primary, now);
        let mut next_extras = Vec::with_capacity(report.extras.len());
        for mut item in report.extras {
            if let Some(prev) = self.1.iter().find(|e| e.key == item.key) {
                item.state.last = prev.state.last;
            }
            item.state.observe_sample(item.state.sample, now);
            if item.state.present() {
                next_extras.push(item);
            }
        }
        if self.1 != next_extras {
            self.1 = next_extras;
            changed = true;
        }
        changed
    }
    pub fn history(&self) -> History {
        self.0.map(|state| state.last)
    }
    pub fn extra(&self, key: u64) -> Option<&ExtraDevice> {
        self.1.iter().find(|e| e.key == key)
    }
    pub fn slot_state(&self, slot: DeviceSlot) -> Option<(DeviceKind, DeviceState)> {
        match slot {
            DeviceSlot::Primary(p) => Some((DeviceKind::from_peripheral(p), self.0[p as usize])),
            DeviceSlot::Extra(k) => self.extra(k).map(|e| (e.kind, e.state)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neither_cached_levels_nor_driver_failures_establish_presence() {
        let last = LastReading {
            percent: 35,
            mv: None,
            seen: 100,
        };
        let mut book = DeviceBook::from_history([Some(last); 3], 101);
        assert!(book.0.iter().all(|d| !d.present()));
        for connection in [
            Connection::Usb,
            Connection::Wireless,
            Connection::NoLink,
            Connection::Detected,
        ] {
            book.observe([Sample::status(connection); 3], 102);
            assert!(book.0.iter().all(DeviceState::present));
        }
        for connection in [Connection::Unavailable, Connection::Absent] {
            book.observe([Sample::status(connection); 3], 103);
            assert!(book.0.iter().all(|d| !d.present()), "{connection:?}");
            assert_eq!(book.history(), [Some(last); 3]);
        }
    }
}
