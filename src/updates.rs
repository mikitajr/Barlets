//! Stable-channel contract shared with the one-shot installer helper.
//! Only the helper imports the HTTP and cryptographic implementations.
use serde::{Deserialize, Serialize};
use std::{fmt, time::Duration};
mod notes;
pub use notes::Release;
// A distinct reply keeps older installations that return bool out of handoff.
pub const PORTABLE: usize = 2;
pub const HEALTH: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 57;
/// Posted by setup to the new process only after an automatic update commits.
/// WPARAM is the destination PID. The message carries no paths, text or commands.
pub const AUTO_UPDATED: u32 = windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 58;
pub const AUTOMATIC_UPDATE: usize = 1;
pub const PORTABLE_OWNER: &[u8] = b"Barlets / portable / schema 1\r\n";
pub const INSTALLED_OWNER: &[u8] = b"Barlets / per-user / schema 1\r\n";
/// Only the running portable app awaiting an authenticated update may hand
/// its version tree to an installer. Separate from interactive migration.
pub const PORTABLE_UPDATE: usize = 3;
/// The installed app may decline a manual restart if an edit began during transfer.
pub const MANUAL_UPDATE: usize = 4;
pub const REPOSITORY: &str = "mikitajr/Barlets";

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version([u16; 3]);
impl Version {
    pub fn parse(raw: &str) -> Option<Self> {
        if !(5..=17).contains(&raw.len()) {
            return None;
        }
        let mut parts = raw.split('.');
        let mut out = [0; 3];
        for n in &mut out {
            let part = parts.next()?;
            if !part.as_bytes().iter().all(u8::is_ascii_digit)
                || (part.len() > 1 && part.starts_with('0'))
            {
                return None;
            }
            *n = part.parse().ok()?;
        }
        parts.next().is_none().then_some(Self(out))
    }
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).expect("stable version")
    }
}
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c] = self.0;
        write!(f, "{a}.{b}.{c}")
    }
}
impl TryFrom<String> for Version {
    type Error = &'static str;
    fn try_from(v: String) -> Result<Self, Self::Error> {
        Self::parse(&v).ok_or("invalid version")
    }
}
impl From<Version> for String {
    fn from(v: Version) -> String {
        v.to_string()
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    State(Check),
    Cancelled,
    Applied,
}
#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    #[default]
    Waiting,
    Release(Version),
    /// The signed public version is older than this installation.
    Ahead(Version),
    RolledBack(Version),
    Unpublished,
    Offline,
    Invalid,
    Failed,
}
#[derive(Default, Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    pub last: Option<i64>,
    pub status: Check,
    pub highest: Option<Version>,
    pub notified: Option<Version>,
    pub attempted: Option<Version>,
}
impl Record {
    pub fn reconcile(&mut self, blocked: Option<Version>) {
        if let Some(v) = blocked
            && self.offer() == Some(v)
        {
            self.complete(Check::RolledBack(v));
        }
    }
    pub fn floor(&self) -> Version {
        self.highest
            .unwrap_or_else(Version::current)
            .max(Version::current())
    }
    pub fn complete(&mut self, status: Check) {
        self.status = match status {
            Check::Ahead(v) if v >= Version::current() || self.floor() > Version::current() => {
                Check::Invalid
            }
            Check::Release(v) | Check::RolledBack(v) if v < self.floor() => Check::Invalid,
            Check::Release(v) | Check::RolledBack(v) => {
                // The in-progress mark is persisted before handoff. A power loss
                // must not suppress all subsequent attempts. Only a fresh check
                // can re-arm this version. The helper filters rolled-back builds.
                if matches!(status, Check::Release(_)) && self.status == Check::Waiting {
                    self.attempted = None;
                }
                self.highest = Some(v);
                status
            }
            _ => status,
        }
    }
    pub fn offer(&self) -> Option<Version> {
        match self.status {
            Check::Release(v) if v >= self.floor() && v > Version::current() => Some(v),
            _ => None,
        }
    }
    pub fn should_notify(&self) -> bool {
        self.offer().is_some_and(|v| Some(v) != self.notified)
    }
    pub fn may_apply(&self, opted_in: bool, installed: bool, now: i64) -> bool {
        opted_in
            && installed
            && self.offer().is_some_and(|v| Some(v) != self.attempted)
            && self
                .last
                .is_some_and(|last| last > 0 && last <= now && now - last < INTERVAL)
    }
}
#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
pub enum Activity {
    #[default]
    Idle,
    Checking,
    Downloading,
    Started,
}
#[derive(Default, Copy, Clone, Debug)]
pub struct Dashboard {
    pub record: Record,
    pub helper: bool,
    pub installed: bool,
    pub portable: bool,
    pub activity: Activity,
}

pub const INTERVAL: i64 = 1800;
pub const MAX_DOWNLOAD: Duration = Duration::from_secs(15 * 60);
const MANUAL_COOLDOWN: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    Automatic,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scheduler {
    last: Option<i64>,
    interval: i64,
    running: bool,
}

impl Scheduler {
    pub fn new(last: Option<i64>) -> Self {
        Self::with_interval(last, INTERVAL)
    }

    pub fn with_interval(last: Option<i64>, interval: i64) -> Self {
        Self {
            last: last.filter(|&t| t > 0),
            interval: interval.max(MANUAL_COOLDOWN),
            running: false,
        }
    }

    pub fn deadline(&self, enabled: bool, now: i64) -> Option<i64> {
        if !enabled || self.running || now <= 0 {
            return None;
        }
        let Some(last) = self.effective_last(now) else {
            return Some(now);
        };
        // Returning None on overflow avoids a saturated i64::MAX immediate-fire loop.
        let due = last.checked_add(self.interval)?;
        Some(due.max(now))
    }

    pub fn begin(&mut self, trigger: Trigger, enabled: bool, now: i64) -> bool {
        if self.running || now <= 0 || (trigger == Trigger::Automatic && !enabled) {
            return false;
        }
        let min_gap = match trigger {
            Trigger::Automatic => self.interval,
            Trigger::Manual => MANUAL_COOLDOWN,
        };
        let allowed = self
            .effective_last(now)
            .is_none_or(|last| now - last >= min_gap);
        if allowed {
            self.last = Some(now);
            self.running = true;
        }
        allowed
    }

    pub fn finish(&mut self) {
        self.running = false;
    }

    pub fn last(&self) -> Option<i64> {
        self.last
    }

    pub fn running(&self) -> bool {
        self.running
    }

    // Future timestamps (clock rollback or corrupted state) are treated as unset
    // so updates are never disabled; the next begin() overwrites them with `now`.
    fn effective_last(&self, now: i64) -> Option<i64> {
        self.last.filter(|&t| t > 0 && t <= now)
    }
}

impl Reply {
    pub fn read(raw: &[u8]) -> Self {
        if raw.len() <= 256
            && let Ok(reply) = serde_json::from_slice(raw)
        {
            return reply;
        }
        Self::State(Check::Failed)
    }
}
impl Dashboard {
    pub fn finish_apply(&mut self, response: Reply) {
        self.activity = Activity::Idle;
        match response {
            // Setup was deferred after downloading. Keep the manual offer,
            // but only a fresh check may start another automatic download.
            Reply::Cancelled => {}
            Reply::Applied => self.activity = Activity::Started,
            Reply::State(status) => {
                if matches!(status, Check::Offline | Check::Unpublished | Check::Failed) {
                    self.record.attempted = None;
                }
                self.record.complete(status);
            }
        }
    }
    pub fn managed(self) -> bool {
        self.installed || self.portable
    }
    pub fn configurable(self) -> bool {
        self.helper && matches!(self.activity, Activity::Idle | Activity::Checking)
    }
    pub fn automatic_ready(self, enabled: bool, auto: bool, now: i64) -> bool {
        enabled
            && self.helper
            && self.activity == Activity::Idle
            && self.record.may_apply(auto, self.managed(), now)
    }
    pub fn next(
        &self,
        clock: &Scheduler,
        enabled: bool,
        auto: bool,
        now: i64,
        startup: i64,
        retry_at: i64,
    ) -> Option<i64> {
        if !self.helper || self.activity != Activity::Idle {
            return None;
        }
        let due = clock.deadline(enabled, now)?;
        let next = if self.automatic_ready(enabled, auto, now) {
            due.min(retry_at.max(now))
        } else {
            due
        };
        Some(next.max(startup))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_and_first_automatic_check() {
        let mut s = Scheduler::new(None);
        assert_eq!(s.last(), None);
        assert!(!s.running());
        assert_eq!(s.deadline(false, 1_000), None);
        assert!(!s.begin(Trigger::Automatic, false, 1_000));
        assert_eq!(s.last(), None);

        assert_eq!(s.deadline(true, 1_000), Some(1_000));
        assert!(s.begin(Trigger::Automatic, true, 1_000));
        assert!(s.running());
        assert_eq!(s.last(), Some(1_000));
    }

    #[test]
    fn busy_blocks_deadline_and_all_triggers() {
        let mut s = Scheduler::new(None);
        assert!(s.begin(Trigger::Automatic, true, 1_000));

        assert_eq!(s.deadline(true, 10_000), None);
        assert_eq!(s.deadline(false, 10_000), None);
        assert!(!s.begin(Trigger::Automatic, true, 10_000));
        assert!(!s.begin(Trigger::Manual, true, 10_000));
        assert!(!s.begin(Trigger::Manual, false, 10_000));
        assert_eq!(s.last(), Some(1_000));

        s.finish();
        s.finish();
        assert!(!s.running());
        assert_eq!(s.deadline(true, 1_000), Some(1_000 + INTERVAL));
    }

    #[test]
    fn duplicate_on_wake_and_no_backlog() {
        let mut s = Scheduler::new(Some(1_000));
        assert_eq!(s.deadline(true, 1_000), Some(2_800));
        assert!(!s.begin(Trigger::Automatic, true, 1_000));
        assert!(!s.begin(Trigger::Automatic, true, 1_500));
        assert_eq!(s.deadline(true, 1_500), Some(2_800));

        // Long sleep triggers one check clamped to `now`, then schedules from `now`.
        assert_eq!(s.deadline(true, 100_000), Some(100_000));
        assert!(s.begin(Trigger::Automatic, true, 100_000));
        s.finish();
        assert_eq!(s.last(), Some(100_000));
        assert_eq!(s.deadline(true, 100_000), Some(100_000 + INTERVAL));
        assert!(!s.begin(Trigger::Automatic, true, 100_000));
    }

    #[test]
    fn exactly_due() {
        let mut s = Scheduler::new(Some(1_000));
        assert_eq!(s.deadline(true, 2_799), Some(2_800));
        assert!(!s.begin(Trigger::Automatic, true, 2_799));

        assert_eq!(s.deadline(true, 2_800), Some(2_800));
        assert!(s.begin(Trigger::Automatic, true, 2_800));
        assert_eq!(s.last(), Some(2_800));
    }

    #[test]
    fn manual_works_when_disabled_restarts_clock_and_throttles() {
        let mut s = Scheduler::new(Some(1_000));
        assert!(!s.begin(Trigger::Manual, false, 1_000));
        assert!(!s.begin(Trigger::Manual, false, 1_029));

        assert!(s.begin(Trigger::Manual, false, 1_030));
        s.finish();
        assert_eq!(s.last(), Some(1_030));
        assert_eq!(s.deadline(true, 1_030), Some(1_030 + INTERVAL));
    }

    #[test]
    fn future_times_and_clock_rollback() {
        for stored in [9_999_999_999, i64::MAX] {
            let mut s = Scheduler::new(Some(stored));
            assert_eq!(s.deadline(true, 1_000), Some(1_000));
            assert!(s.begin(Trigger::Automatic, true, 1_000));
            s.finish();
            assert_eq!(s.last(), Some(1_000));
            assert_eq!(s.deadline(true, 1_000), Some(1_000 + INTERVAL));
        }

        let mut s = Scheduler::new(Some(1_000));
        assert_eq!(s.deadline(true, 500), Some(500));
        assert!(s.begin(Trigger::Manual, false, 500));
        s.finish();
        assert_eq!(s.last(), Some(500));
        assert_eq!(s.deadline(true, 500), Some(500 + INTERVAL));
    }

    #[test]
    fn non_positive_times_rejected() {
        for bad in [0, -1, i64::MIN] {
            assert_eq!(Scheduler::new(Some(bad)).last(), None);
            let mut s = Scheduler::new(Some(1_000));
            assert_eq!(s.deadline(true, bad), None);
            assert!(!s.begin(Trigger::Automatic, true, bad));
            assert!(!s.begin(Trigger::Manual, false, bad));
            assert_eq!(s.last(), Some(1_000));
            assert!(!s.running());
        }
    }

    #[test]
    fn overflow_at_i64_max() {
        let mut s = Scheduler::new(None);
        assert_eq!(s.deadline(true, i64::MAX), Some(i64::MAX));
        assert!(s.begin(Trigger::Automatic, true, i64::MAX));
        s.finish();
        assert_eq!(s.deadline(true, i64::MAX), None);
        assert!(!s.begin(Trigger::Automatic, true, i64::MAX));

        let mut s = Scheduler::new(Some(i64::MAX - 10));
        assert_eq!(s.deadline(true, i64::MAX), None);
        assert!(!s.begin(Trigger::Automatic, true, i64::MAX));
        assert!(!s.begin(Trigger::Manual, false, i64::MAX));

        let mut s = Scheduler::new(Some(i64::MAX - MANUAL_COOLDOWN));
        assert_eq!(s.deadline(true, i64::MAX), None);
        assert!(!s.begin(Trigger::Automatic, true, i64::MAX));
        assert!(s.begin(Trigger::Manual, false, i64::MAX));

        let mut s = Scheduler::new(Some(i64::MAX - INTERVAL + 1));
        assert_eq!(s.deadline(true, i64::MAX), None);
        assert!(!s.begin(Trigger::Automatic, true, i64::MAX));

        let mut s = Scheduler::new(Some(i64::MAX - INTERVAL));
        assert_eq!(s.deadline(true, i64::MAX), Some(i64::MAX));
        assert!(s.begin(Trigger::Automatic, true, i64::MAX));
    }

    #[test]
    fn daily_interval_scheduler_checks_once_every_24_hours() {
        const DAY: i64 = 86_400;
        let mut s = Scheduler::with_interval(Some(10_000), DAY);
        assert_eq!(s.deadline(true, 10_000), Some(10_000 + DAY));
        assert!(!s.begin(Trigger::Automatic, true, 10_000 + DAY - 1));
        assert!(!s.begin(Trigger::Manual, true, 10_029));
        assert!(s.begin(Trigger::Manual, true, 10_030));
        s.finish();
        assert_eq!(s.deadline(true, 10_030), Some(10_030 + DAY));
        assert!(s.begin(Trigger::Automatic, true, 10_030 + DAY));
        s.finish();
        assert_eq!(s.last(), Some(10_030 + DAY));
    }
}
#[cfg(test)]
mod channel_tests {
    use super::*;
    #[test]
    fn stable_identifiers_are_numeric_canonical_and_safe_as_path_segments() {
        for v in [
            "1",
            "1.1",
            "01.2.3",
            "1.1.+8",
            "1.0.-1",
            "65536.0.0",
            "0.1.0\\..",
            "0.0.3-beta",
            "０.０.１",
            "0.1.0 ",
            "0.1.2.3",
            ".1.1",
        ] {
            assert!(Version::parse(v).is_none(), "{v}");
        }
        let v = Version::parse("1.11.0").unwrap();
        assert_eq!(v.to_string(), "1.11.0");
        assert!(v > Version::parse("1.9.9").unwrap());
        assert_eq!(serde_json::from_str::<Version>("\"1.11.0\"").unwrap(), v);
        assert!(serde_json::from_str::<Version>("\"1.00.0\"").is_err());
    }
    fn future() -> Version {
        Version([u16::MAX, 0, 1])
    }
    #[test]
    fn do_not_offer_stale_data_after_failure_or_retry_a_rollback() {
        let v = future();
        let mut r = Record::default();
        r.complete(Check::Release(v));
        assert_eq!(r.offer(), Some(v));
        assert!(r.should_notify());
        r.notified = Some(v);
        r.complete(Check::Offline);
        assert_eq!(r.offer(), None);
        assert_eq!(r.floor(), v);
        r.complete(Check::Release(Version::current()));
        assert_eq!(r.status, Check::Invalid);
        r.complete(Check::Release(v));
        assert!(!r.should_notify());
        r.complete(Check::RolledBack(v));
        assert_eq!(r.offer(), None);
        assert!(!r.should_notify());
    }
    #[test]
    fn ahead_is_informational_and_never_weakens_a_higher_floor() {
        let older = Version::parse("0.1.3").unwrap();
        let mut r = Record::default();
        r.complete(Check::Ahead(older));
        assert_eq!(r.status, Check::Ahead(older));
        assert_eq!(r.floor(), Version::current());
        assert_eq!(r.offer(), None);
        assert!(!r.should_notify());
        assert!(!r.may_apply(true, true, 1000));
        r.complete(Check::Ahead(Version::current()));
        assert_eq!(r.status, Check::Invalid);
        r.complete(Check::RolledBack(future()));
        r.complete(Check::Ahead(older));
        assert_eq!(r.status, Check::Invalid);
        assert_eq!(r.floor(), future());
    }
    #[test]
    fn automatic_install_requires_an_explicit_opt_in_and_fresh_check() {
        let mut r = Record {
            last: Some(500),
            ..Record::default()
        };
        let available = future();
        r.complete(Check::Release(available));
        assert!(!r.may_apply(false, true, 510));
        assert!(!r.may_apply(true, false, 510));
        assert!(!r.may_apply(true, true, 499));
        assert!(!r.may_apply(true, true, 2300));
        assert!(r.may_apply(true, true, 510));
        r.attempted = Some(available);
        assert!(!r.may_apply(true, true, 510));
        assert_eq!(r.offer(), Some(available));
        let cfg: crate::storage::Settings = serde_json::from_str("{}").unwrap();
        assert!(cfg.check_updates && !cfg.auto_install);
    }

    #[test]
    fn an_available_offer_schedules_immediate_install_or_a_bounded_retry() {
        let mut view = Dashboard::default();
        let clock = Scheduler::new(None);
        assert!(view.next(&clock, true, true, 1000, 1012, 1018).is_none());
        view.helper = true;
        assert_eq!(view.next(&clock, true, true, 1000, 1012, 1018), Some(1012));
        let clock = Scheduler::new(Some(1000));
        view.record.last = Some(1000);
        view.record.complete(Check::Release(future()));
        // An unmarked developer folder can only check for releases.
        assert_eq!(view.next(&clock, true, true, 1013, 1012, 1018), Some(2800));
        view.installed = true;
        assert_eq!(view.next(&clock, true, true, 1013, 1012, 1018), Some(1018));
        assert_eq!(view.next(&clock, true, false, 1013, 1012, 1018), Some(2800));
        assert_eq!(view.next(&clock, false, true, 1013, 1012, 1018), None);
        assert_eq!(view.next(&clock, true, true, 3050, 1012, 1018), Some(3050));
        view.activity = Activity::Downloading;
        assert_eq!(view.next(&clock, true, true, 3050, 1012, 1018), None);
    }

    #[test]
    fn auto_install_starts_on_manual_and_background_checks_in_both_supported_packages() {
        for portable in [true, false] {
            for trigger in [Trigger::Manual, Trigger::Automatic] {
                let mut view = Dashboard {
                    helper: true,
                    installed: !portable,
                    portable,
                    ..Dashboard::default()
                };
                let mut clock = Scheduler::new(None);
                assert!(clock.begin(trigger, true, 3000));
                view.record.last = clock.last();
                view.record.complete(Check::Release(future()));
                clock.finish();
                assert!(view.automatic_ready(true, true, 3000));
                assert_eq!(view.next(&clock, true, true, 3000, 0, 3000), Some(3000));
                assert!(!view.automatic_ready(false, true, 3000));
                assert!(!view.automatic_ready(true, false, 3000));
                assert_eq!(view.next(&clock, true, false, 3000, 0, 3000), Some(4800));
                view.activity = Activity::Downloading;
                assert!(!view.automatic_ready(true, true, 3000));
                view.activity = Activity::Idle;
                view.record.attempted = Some(future());
                assert!(!view.automatic_ready(true, true, 3000));
                view.record.complete(Check::RolledBack(future()));
                assert!(!view.automatic_ready(true, true, 3000));
            }
        }
    }

    #[test]
    fn interrupted_installs_retry_only_after_a_fresh_verified_check() {
        let v = future();
        let mut r = Record {
            status: Check::Release(v),
            highest: Some(v),
            last: Some(50),
            attempted: Some(v),
            ..Record::default()
        };
        assert!(!r.may_apply(true, true, 80));
        r.complete(Check::Failed);
        assert!(r.offer().is_none());
        r.status = Check::Waiting;
        r.last = Some(1900);
        r.complete(Check::Release(v));
        assert!(r.may_apply(true, true, 1901));
        r.attempted = Some(v);
        assert!(!r.may_apply(true, true, 1902));
        r.status = Check::Waiting;
        r.complete(Check::RolledBack(v));
        assert!(!r.may_apply(true, true, 1903));
        assert_eq!(r.attempted, Some(v));
    }

    #[test]
    fn cancelled_setup_does_not_trigger_repeated_automatic_downloads() {
        let version = future();
        let mut view = Dashboard {
            helper: true,
            installed: true,
            activity: Activity::Downloading,
            record: Record {
                last: Some(1000),
                status: Check::Release(version),
                highest: Some(version),
                attempted: Some(version),
                ..Record::default()
            },
            ..Dashboard::default()
        };
        let clock = Scheduler::new(view.record.last);
        view.finish_apply(Reply::Cancelled);
        assert_eq!(view.activity, Activity::Idle);
        assert_eq!(view.record.offer(), Some(version));
        assert_eq!(view.next(&clock, true, true, 1100, 0, 1115), Some(2800));
        view.finish_apply(Reply::State(Check::Offline));
        assert_eq!(view.record.offer(), None);
        assert_eq!(view.record.floor(), version);
    }

    #[test]
    fn restart_after_rollback_hides_failed_offer_without_waiting_for_network() {
        let mut r = Record {
            attempted: Some(future()),
            ..Record::default()
        };
        r.complete(Check::Release(future()));
        r.reconcile(Some(future()));
        assert_eq!(r.status, Check::RolledBack(future()));
        assert!(r.offer().is_none());
        let next = Version([u16::MAX, 0, 2]);
        r.complete(Check::Release(next));
        r.reconcile(Some(future()));
        assert_eq!(r.offer(), Some(next));
    }
    #[test]
    fn no_install_from_a_malformed_reply() {
        for raw in [
            b"".as_slice(),
            b"{}",
            &[0; 400],
            b"\"unknown\"",
            br#"{"state":{"release":"1.0.0-beta"}}"#,
        ] {
            assert_eq!(Reply::read(raw), Reply::State(Check::Failed));
        }
        let good = Reply::State(Check::Release(future()));
        let data = serde_json::to_vec(&good).unwrap();
        assert_eq!(Reply::read(data.as_slice()), good);
    }
}
