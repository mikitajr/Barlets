//! One aggregate per participating UTC day. The owner creates a ledger only
//! after opt-in and discards it (including its saved copy) on withdrawal.
use crate::updates::Version;
use serde::{Deserialize, Serialize};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};

pub(super) const MAX_BYTES: usize = 4096;
const UTC_DAY: i64 = 86_400;
const KEEP_DAYS: usize = 7;
const MAX_BACKOFF_STEP: u8 = 8;

fn daily_id() -> Option<String> {
    let mut bytes = [0; 16];
    // SAFETY: the system provider takes a null handle and writes exactly
    // the supplied byte count into our live buffer. Skip the day on failure
    // until we can obtain fresh random bytes. There is no fallback identity.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    (status == 0).then(|| format!("{:032x}", u128::from_be_bytes(bytes)))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Distribution {
    Installed,
    Portable,
    Standalone,
}

pub(super) enum Event {
    Start,
    Modules(u8),
    Tick,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Report {
    pub(super) v: u8,
    pub(super) day: i64,
    pub(super) id: String,
    pub(super) revision: i32,
    pub(super) app_version: Version,
    pub(super) distribution: Distribution,
    pub(super) first_run: u8,
    pub(super) starts: u8,
    pub(super) modules: u8,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Day {
    // Freeze each report once issued, even if its response gets lost. Only
    // these two counters can change while a provisional report is in flight.
    report: Report,
    starts: u8,
    modules: u8,
    attempts: u8,
    due: i64,
    acknowledged: bool,
}

impl Day {
    fn changed(&self) -> bool {
        self.starts != self.report.starts || self.modules != self.report.modules
    }

    fn retry_delay(&self) -> i64 {
        (300_i64 << (self.attempts - 1)).min(6 * 3600)
    }

    fn valid(&self, now: i64) -> bool {
        let report = &self.report;
        let today = now.div_euclid(UTC_DAY);
        // Check the UTC day of the attempt, not its exact time relative to
        // now. A clock correction during backoff must not reset the queue.
        let timing_valid = match self.attempts {
            0 => {
                !self.acknowledged
                    && report.starts == 0
                    && report.modules == 0
                    && self.due.div_euclid(UTC_DAY) >= report.day
                    && self.due <= report.day.saturating_add(1).saturating_mul(UTC_DAY)
            }
            1..=MAX_BACKOFF_STEP => {
                let sent = self
                    .due
                    .saturating_sub(self.retry_delay())
                    .div_euclid(UTC_DAY);
                (report.day..=today).contains(&sent)
            }
            _ => false,
        };
        report.v == 1
            && report.day <= today
            && report.id.len() == 32
            && report
                .id
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
            && report.first_run <= 1
            && report.starts <= self.starts
            && report.modules & !self.modules == 0
            && (report.revision == 1
                || (report.revision == 2 && !self.changed() && self.attempts > 0))
            && timing_valid
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Ledger {
    destination: String,
    participated: bool,
    days: Vec<Day>,
}

impl Ledger {
    pub(super) fn for_recipient(host: &str) -> Self {
        Self {
            destination: host.to_owned(),
            ..Default::default()
        }
    }

    pub(super) fn destination(&self) -> &str {
        &self.destination
    }

    /// Once today's report is acknowledged there is nothing to poll. A
    /// previous day's amended totals can be finalized at the next UTC boundary.
    pub(super) fn next_delay(&self, now: i64) -> i64 {
        let today = now.div_euclid(UTC_DAY);
        let midnight = UTC_DAY - now.rem_euclid(UTC_DAY);
        self.days
            .iter()
            .filter_map(|d| {
                if !d.acknowledged {
                    Some(d.due.saturating_sub(now).max(1))
                } else if d.report.day < today && d.changed() {
                    Some(1)
                } else {
                    None
                }
            })
            .fold(midnight, i64::min)
    }

    fn prune(&mut self, today: i64) -> bool {
        let count = self.days.len();
        self.days.retain(|d| {
            d.report.day > today - KEEP_DAYS as i64
                && (d.report.day >= today || !d.acknowledged || d.changed())
        });
        self.days.len() != count
    }

    /// A tick after sleep opens only the current day. It does not imply a
    /// launch or any interaction. Return whether the ledger needs saving.
    pub(super) fn record(&mut self, now: i64, distribution: Distribution, event: Event) -> bool {
        let today = now.div_euclid(UTC_DAY);
        let mut changed = self.prune(today);
        if self.days.last().is_none_or(|d| d.report.day < today) {
            let Some(id) = daily_id() else { return changed };
            self.days.push(Day {
                report: Report {
                    v: 1,
                    day: today,
                    id,
                    revision: 1,
                    app_version: Version::current(),
                    distribution,
                    first_run: u8::from(!self.participated),
                    starts: 0,
                    modules: 0,
                },
                starts: 0,
                modules: 0,
                attempts: 0,
                due: now.saturating_add(60.min(UTC_DAY - now.rem_euclid(UTC_DAY))),
                acknowledged: false,
            });
            changed = true;
            self.participated = true;
        }
        let day = self.days.last_mut().unwrap();
        if day.report.day != today || day.report.revision == 2 {
            // Clock rollback: never reopen a closed day.
            return changed;
        }
        let before = (day.starts, day.modules);
        match event {
            Event::Start => day.starts = day.starts.saturating_add(1),
            Event::Modules(bits) => day.modules |= bits,
            Event::Tick => {}
        }
        changed || before != (day.starts, day.modules)
    }

    /// Reserve the oldest due snapshot. Save before dispatch so failure or
    /// process exit leaves the same retry deadline and exact payload intact.
    pub(super) fn take_due(&mut self, now: i64) -> Option<Report> {
        let today = now.div_euclid(UTC_DAY);
        self.prune(today);
        for day in &mut self.days {
            let finalize = day.report.day < today && day.changed();
            if day.report.day > today
                || (day.acknowledged && !finalize)
                || (!day.acknowledged && now < day.due)
            {
                continue;
            }
            if finalize && day.attempts > 0 {
                day.report.revision = 2;
                day.acknowledged = false;
                day.attempts = 0;
            }
            if day.attempts == 0 {
                day.report.starts = day.starts;
                day.report.modules = day.modules;
            }
            day.attempts = (day.attempts + 1).min(MAX_BACKOFF_STEP);
            day.due = now.saturating_add(day.retry_delay());
            return Some(day.report.clone());
        }
        None
    }

    pub(super) fn acknowledge(&mut self, report: &Report) -> bool {
        if let Some(day) = self
            .days
            .iter_mut()
            .find(|d| d.report == *report && d.attempts > 0 && !d.acknowledged)
        {
            day.acknowledged = true;
            return true;
        }
        false
    }

    pub(super) fn encode(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(self)
            .ok()
            .filter(|bytes| bytes.len() <= MAX_BYTES)
    }

    pub(super) fn decode(bytes: &[u8], now: i64) -> Option<Self> {
        if bytes.len() > MAX_BYTES {
            return None;
        }
        let mut ledger: Self = serde_json::from_slice(bytes).ok()?;
        if ledger.days.len() > KEEP_DAYS || (!ledger.participated && !ledger.days.is_empty()) {
            return None;
        }
        for (i, day) in ledger.days.iter().enumerate() {
            if !day.valid(now)
                || (i != 0 && day.report.first_run != 0)
                || ledger.days[..i]
                    .iter()
                    .any(|d| d.report.day >= day.report.day || d.report.id == day.report.id)
            {
                return None;
            }
        }
        ledger.prune(now.div_euclid(UTC_DAY));
        Some(ledger)
    }
}

#[cfg(test)]
mod tests {
    use super::{Distribution::*, Event::*, *};
    use serde_json::json;

    const DAY: i64 = 86_400;
    const NOW: i64 = 20_000 * DAY;

    #[test]
    fn first_snapshot_batches_actions_and_only_contains_daily_fields() {
        let mut ledger = Ledger::default();
        assert!(ledger.record(NOW, Portable, Start));
        assert!(ledger.record(NOW + 1, Portable, Modules(1)));
        assert!(!ledger.record(NOW + 2, Portable, Modules(1)));
        assert!(ledger.record(NOW + 3, Portable, Modules(4)));
        assert!(ledger.take_due(NOW + 59).is_none());
        let report = ledger.take_due(NOW + 60).unwrap();
        assert_eq!(report.id.len(), 32);
        assert!(
            report
                .id
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
        );
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            json!({
                "v": 1, "day": 20_000, "id": report.id, "revision": 1,
                "app_version": env!("CARGO_PKG_VERSION"), "distribution": "portable",
                "first_run": 1, "starts": 1, "modules": 5
            })
        );
    }

    #[test]
    fn early_success_survives_restart_and_changed_totals_wait_for_rollover() {
        let mut ledger = Ledger::default();
        ledger.record(NOW, Installed, Start);
        let early = ledger.take_due(NOW + 60).unwrap();
        assert!(ledger.acknowledge(&early));
        let mut ledger = Ledger::decode(&ledger.encode().unwrap(), NOW + 100).unwrap();
        ledger.record(NOW + 100, Installed, Start);
        ledger.record(NOW + 101, Installed, Modules(128));
        assert!(ledger.take_due(NOW + DAY - 1).is_none());
        assert!(ledger.record(NOW + DAY, Installed, Tick));
        let final_report = ledger.take_due(NOW + DAY).unwrap();
        assert_eq!(final_report.id, early.id);
        assert_eq!(
            (
                final_report.revision,
                final_report.starts,
                final_report.modules
            ),
            (2, 2, 128)
        );
        assert!(!ledger.acknowledge(&early));
        assert!(ledger.acknowledge(&final_report));
        let today = ledger.take_due(NOW + DAY + 60).unwrap();
        assert_ne!(today.id, early.id);
        assert_eq!(
            (today.day, today.first_run, today.starts, today.modules),
            (20_001, 0, 0, 0)
        );
        assert!(ledger.acknowledge(&today));
        assert!(ledger.take_due(NOW + 2 * DAY).is_none());
    }

    #[test]
    fn retries_are_byte_stable_with_backoff_even_across_restarts() {
        let mut ledger = Ledger::default();
        ledger.record(NOW, Standalone, Start);
        let mut now = NOW + 60;
        let first = ledger.take_due(now).unwrap();
        ledger.record(now + 1, Standalone, Modules(8));
        for delay in [300, 600, 1200, 2400, 4800, 9600, 19200, 21600, 21600] {
            let mut restored = Ledger::decode(&ledger.encode().unwrap(), now + 1).unwrap();
            now += delay;
            assert!(restored.take_due(now - 1).is_none());
            assert_eq!(restored.take_due(now).unwrap(), first);
            ledger = restored;
        }
        let final_report = ledger.take_due(now + 21600).unwrap();
        assert_eq!((final_report.revision, final_report.modules), (2, 8));
        assert!(!ledger.acknowledge(&first));
        assert_eq!(ledger.take_due(now + 21900).unwrap(), final_report);
    }

    #[test]
    fn a_clock_correction_during_a_long_cooldown_does_not_reset_the_id() {
        let mut ledger = Ledger::default();
        ledger.record(NOW, Installed, Start);
        let mut now = NOW + 60;
        let report = ledger.take_due(now).unwrap();
        for delay in [300, 600, 1200, 2400, 4800, 9600, 19200] {
            now += delay;
            assert_eq!(ledger.take_due(now).unwrap(), report);
        }
        let mut restored = Ledger::decode(&ledger.encode().unwrap(), now - 5).unwrap();
        assert!(restored.take_due(now + 21599).is_none());
        assert_eq!(restored.take_due(now + 21600).unwrap(), report);
    }

    #[test]
    fn long_gap_only_keeps_last_seven_days_and_never_repeats_first_run() {
        let mut ledger = Ledger::default();
        for days in 0..10 {
            ledger.record(NOW + days * DAY, Standalone, Tick);
        }
        let bytes = ledger.encode().unwrap();
        assert!(bytes.len() <= MAX_BYTES);
        let mut restored = Ledger::decode(&bytes, NOW + 9 * DAY + 60).unwrap();
        for days in 3..10 {
            let report = restored.take_due(NOW + 9 * DAY + 60).unwrap();
            assert_eq!((report.day, report.first_run), (20_000 + days, 0));
            restored.acknowledge(&report);
        }
        assert!(restored.take_due(NOW + 9 * DAY + 60).is_none());
        let mut restored = Ledger::decode(&bytes, NOW + 30 * DAY).unwrap();
        assert!(restored.take_due(NOW + 30 * DAY).is_none());
        restored.record(NOW + 30 * DAY, Installed, Start);
        let report = restored.take_due(NOW + 30 * DAY + 60).unwrap();
        assert_eq!((report.day, report.first_run), (20_030, 0));
    }

    #[test]
    fn counts_saturate_and_a_short_first_day_is_ready_at_midnight() {
        let mut ledger = Ledger::default();
        for _ in 0..300 {
            ledger.record(NOW - 1, Installed, Start);
        }
        assert!(!ledger.record(NOW - 1, Installed, Start));
        let report = ledger.take_due(NOW).unwrap();
        assert_eq!((report.day, report.starts), (19_999, 255));
    }

    #[test]
    fn corrupted_storage_cannot_add_fields_or_smuggle_arbitrary_strings() {
        let mut ledger = Ledger::default();
        ledger.record(NOW, Portable, Start);
        let bytes = ledger.encode().unwrap();
        let valid: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        for (field, invalid) in [
            ("v", json!(2)),
            ("id", json!("ABCDEF0123456789ABCDEF0123456789")),
            ("id", json!("123")),
            ("revision", json!(0)),
            ("revision", json!(65536)),
            ("day", json!(20_001)),
            ("first_run", json!(2)),
            ("starts", json!(256)),
            ("modules", json!(-1)),
            ("app_version", json!("1.2.3-beta")),
            ("distribution", json!("other")),
            ("username", json!("private")),
        ] {
            let mut damaged = valid.clone();
            damaged["days"][0]["report"][field] = invalid;
            assert!(
                Ledger::decode(&serde_json::to_vec(&damaged).unwrap(), NOW).is_none(),
                "{field}"
            );
        }
        for (field, invalid) in [
            ("attempts", json!(255)),
            ("acknowledged", json!(true)),
            ("due", json!(NOW - 60)),
            ("due", json!(NOW + DAY + 1)),
            ("extra", json!(1)),
        ] {
            let mut damaged = valid.clone();
            damaged["days"][0][field] = invalid;
            assert!(
                Ledger::decode(&serde_json::to_vec(&damaged).unwrap(), NOW).is_none(),
                "{field}"
            );
        }
        let mut duplicate = valid.clone();
        duplicate["days"]
            .as_array_mut()
            .unwrap()
            .push(valid["days"][0].clone());
        assert!(Ledger::decode(&serde_json::to_vec(&duplicate).unwrap(), NOW).is_none());
        let mut oversized = bytes;
        oversized.resize(MAX_BYTES + 1, b' ');
        assert!(Ledger::decode(&oversized, NOW).is_none());
    }
}
