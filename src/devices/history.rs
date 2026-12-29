use super::{Connection, Display, Sample};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastReading {
    pub percent: u8,
    pub mv: Option<u16>,
    pub seen: i64,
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
        self.sample.connection != Connection::Absent
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct DeviceBook(pub [DeviceState; 3]);
impl DeviceBook {
    pub fn from_history(entries: History, now: i64) -> Self {
        Self(entries.map(|entry| DeviceState {
            last: entry.filter(|s| {
                s.percent <= 100
                    && s.mv.is_none_or(|v| (3000..=4450).contains(&v))
                    && (0..=7 * 86400).contains(&now.saturating_sub(s.seen))
            }),
            ..Default::default()
        }))
    }
    pub fn observe(&mut self, values: [Sample; 3], now: i64) -> bool {
        let mut changed = false;
        for (state, sample) in self.0.iter_mut().zip(values) {
            changed |= state.sample != sample;
            state.sample = sample;
            if let Some(b) = sample.battery {
                state.last = Some(LastReading {
                    percent: b.percent,
                    mv: sample.mv,
                    seen: now,
                });
            }
            if state
                .last
                .is_some_and(|last| now.saturating_sub(last.seen) > 7 * 86400)
            {
                state.last = None;
                changed = true;
            }
        }
        changed
    }
    pub fn history(&self) -> History {
        self.0.map(|state| state.last)
    }
}
