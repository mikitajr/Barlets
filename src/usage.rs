//! Daily usage summaries follow the choice made in the interactive installer.
mod ledger;
mod transport;

use crate::storage;
use ledger::Distribution;
use ledger::{Event, Ledger, MAX_BYTES, Report};
use std::{
    fs,
    io::{self, Read},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// These are the only feature categories on the wire. No other action data,
/// names, command arguments, provider IDs or user-entered values cross here.
#[repr(u8)]
#[derive(Clone, Copy)]
pub enum Module {
    Player = 1,
    Devices = 2,
    Limits = 4,
    Mixer = 8,
    Microphone = 16,
    Speed = 32,
    Downloads = 64,
    Settings = 128,
}

fn recipient() -> Option<&'static str> {
    let host = option_env!("BARLETS_USAGE_HOST").unwrap_or("events.barlets.workers.dev");
    transport::valid_host(host).then_some(host)
}

pub fn available() -> bool {
    recipient().is_some()
}

/// The local journal belongs to one installation slot. No setting or
/// journal is imported from a portable copy or the shared preferences.
pub const JOURNAL: &str = "usage-v1.json";
pub const JOURNAL_LIMIT: u64 = MAX_BYTES as u64;

/// Only a confirmed interactive install can create fresh state. Updates can
/// carry forward a valid journal for the exact same reporting service.
pub fn provision(current: Option<&[u8]>, choice: Option<bool>, now: i64) -> Option<Vec<u8>> {
    provision_for(recipient()?, current, choice, now)
}

fn provision_for(
    host: &str,
    current: Option<&[u8]>,
    choice: Option<bool>,
    now: i64,
) -> Option<Vec<u8>> {
    if choice == Some(false) {
        return None;
    }
    match current.and_then(|b| Ledger::decode(b, now)) {
        Some(ledger) if ledger.destination() == host => ledger.encode(),
        _ if choice == Some(true) => Ledger::for_recipient(host).encode(),
        _ => None,
    }
}

fn permitted(installed: bool, isolated: bool, host: Option<&str>) -> bool {
    installed && !isolated && host.is_some()
}

/// Called on the sending thread, before network I/O. A new process starts
/// before setup has committed its slot. A failed trial must never report.
fn committed(exe: &Path) -> bool {
    #[derive(serde::Deserialize)]
    struct Active {
        version: crate::updates::Version,
        id: u64,
    }
    #[derive(serde::Deserialize)]
    struct Current {
        schema: u8,
        active: Active,
    }
    let Some(slot) = exe.parent() else {
        return false;
    };
    let Some(versions) = slot.parent().filter(|v| v.ends_with("versions")) else {
        return false;
    };
    let Some(root) = versions.parent() else {
        return false;
    };
    let Some(current) = read_limited(&root.join("current.json"), 8192)
        .and_then(|b| serde_json::from_slice::<Current>(&b).ok())
    else {
        return false;
    };
    current.schema == 1
        && current.active.version == crate::updates::Version::current()
        && slot.ends_with(format!(
            "{}-{:016x}",
            current.active.version, current.active.id
        ))
}

fn read_limited(path: &Path, limit: u64) -> Option<Vec<u8>> {
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    let mut bytes = Vec::new();
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

pub struct Session {
    path: PathBuf,
    host: &'static str,
    ledger: Ledger,
    active: Arc<AtomicBool>,
    dirty: bool,
    not_before: i64,
}

/// An immutable report, reserved on disk before dispatch. The caller uses
/// a short-lived network thread only when a report is due.
pub struct Submission {
    report: Report,
    active: Arc<AtomicBool>,
    host: &'static str,
}

impl Submission {
    pub fn send(self) -> Option<Self> {
        if !self.active.load(Ordering::Acquire) || !committed(&std::env::current_exe().ok()?) {
            return None;
        }
        let body = serde_json::to_vec(&self.report).ok()?;
        transport::post(self.host, &body, &self.active).then_some(self)
    }
}

impl Session {
    pub fn resume(installed: bool, isolated: bool, now: i64) -> Option<Self> {
        let host = recipient();
        if !permitted(installed, isolated, host) {
            return None;
        }
        let file = std::env::current_exe().ok()?.with_file_name(JOURNAL);
        Self::load(&file, host?, now)
    }

    fn load(path: &Path, host: &'static str, now: i64) -> Option<Self> {
        let bytes = read_limited(path, JOURNAL_LIMIT)?;
        let mut ledger = Ledger::decode(&bytes, now)?;
        // Moving a journal to another build is not permission to send to a
        // new host. A missing, corrupt or mismatched journal fails closed.
        if ledger.destination() != host {
            return None;
        }
        ledger.record(now, Distribution::Installed, Event::Start);
        Some(Self {
            path: path.to_owned(),
            host,
            ledger,
            active: Arc::new(AtomicBool::new(true)),
            dirty: true,
            not_before: 0,
        })
    }

    /// The caller sets one one-shot timer and touches no disk from pointer events.
    pub fn used(&mut self, now: i64, module: Module) -> bool {
        let change = self
            .ledger
            .record(now, Distribution::Installed, Event::Modules(module as u8));
        self.dirty |= change;
        change
    }

    fn checkpoint(&mut self) -> io::Result<()> {
        if self.dirty {
            let bytes = self
                .ledger
                .encode()
                .ok_or_else(|| io::Error::other("Summary too large"))?;
            storage::write_atomic(&self.path, &bytes)?;
            self.dirty = false;
        }
        Ok(())
    }

    // Even after a long offline period run at most one network job per
    // 30 seconds. A bad disk gets a longer pause. Do not let a clock
    // correction strand the queue behind a far-future deadline.
    fn cooldown(&self, now: i64) -> i64 {
        match self.not_before.saturating_sub(now) {
            left @ 1..=300 => left,
            _ => 0,
        }
    }

    pub fn delay_ms(&self, now: i64) -> u32 {
        let seconds = self.ledger.next_delay(now);
        let seconds = if self.dirty { seconds.min(5) } else { seconds };
        (seconds.max(self.cooldown(now)) * 1000) as u32
    }

    pub fn tick(&mut self, now: i64) -> Option<Submission> {
        self.dirty |= self
            .ledger
            .record(now, Distribution::Installed, Event::Tick);
        if self.cooldown(now) > 0 {
            return None;
        }
        let report = self.ledger.take_due(now);
        self.dirty |= report.is_some();
        if self.checkpoint().is_err() {
            self.not_before = now.saturating_add(300);
            return None;
        }
        let report = report?;
        self.not_before = now.saturating_add(30);
        Some(Submission {
            report,
            active: self.active.clone(),
            host: self.host,
        })
    }

    pub fn acknowledge(&mut self, sent: Submission) {
        if Arc::ptr_eq(&self.active, &sent.active) && self.ledger.acknowledge(&sent.report) {
            self.dirty = true;
            let _ = self.checkpoint();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.active.swap(false, Ordering::AcqRel) {
            let _ = self.checkpoint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, sync::atomic::AtomicU32};
    const NOW: i64 = 20_000 * 86_400;
    const ENDPOINT: &str = "events.example.invalid";

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "barlets-usage-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir.join("usage.json"))
        }
        fn install(&self, now: i64) -> Session {
            let grant = provision_for(ENDPOINT, None, Some(true), now).unwrap();
            fs::write(self.path(), grant).unwrap();
            Session::load(self.path(), ENDPOINT, now).unwrap()
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.path());
            let _ = fs::remove_dir(self.path().parent().unwrap());
        }
    }

    #[test]
    fn only_a_confirmed_installer_can_create_a_reporting_journal() {
        let provision =
            |current: Option<&[u8]>, choice| provision_for(ENDPOINT, current, choice, NOW);
        assert!(provision(None, None).is_none());
        assert!(provision(None, Some(false)).is_none());
        assert!(provision(Some(b"{}"), None).is_none());
        let approved = provision(None, Some(true)).unwrap();
        let data = serde_json::from_slice::<serde_json::Value>(&approved).unwrap();
        assert_eq!(data["days"], serde_json::json!([]));
        assert_eq!(data["participated"], false);
        assert_eq!(provision(Some(&approved), None).unwrap(), approved);
        assert!(provision(Some(&approved), Some(false)).is_none());
        assert!(provision_for("other.example.invalid", Some(&approved), None, NOW).is_none());
        let p = Temp::new();
        fs::write(p.path(), &approved).unwrap();
        let mut s = Session::load(p.path(), ENDPOINT, NOW).unwrap();
        assert!(s.tick(NOW + 1).is_none());
        let first = s.tick(NOW + 60).unwrap();
        assert_eq!((first.report.starts, first.report.first_run), (1, 1));
        assert_eq!(first.report.distribution, Distribution::Installed);
        drop(s);
        let persisted = fs::read(p.path()).unwrap();
        let next = provision(Some(&persisted), None).unwrap();
        assert_eq!(next, persisted);
        fs::write(p.path(), next).unwrap();
        let mut s = Session::load(p.path(), ENDPOINT, NOW + 81).unwrap();
        assert_eq!(s.tick(NOW + 360).unwrap().report, first.report);
    }

    #[test]
    fn a_staged_or_retired_copy_cannot_publish() {
        let dir = Temp::new();
        let root = dir.path().parent().unwrap();
        let v = crate::updates::Version::current();
        let exe = root
            .join("versions")
            .join(format!("{v}-0000000000000007"))
            .join("barlets.exe");
        let current = root.join("current.json");
        assert!(!committed(&exe));
        for (schema, id, ok) in [(1, 4, false), (2, 7, false), (1, 7, true)] {
            fs::write(
                &current,
                format!(r#"{{"schema":{schema},"active":{{"version":"{v}","id":{id}}}}}"#),
            )
            .unwrap();
            assert_eq!(committed(&exe), ok);
        }
        fs::write(&current, b"bad").unwrap();
        assert!(!committed(&exe));
        fs::remove_file(current).unwrap();
    }

    #[test]
    fn disabled_isolated_and_different_destinations_never_resume_consent() {
        let p = Temp::new();
        assert!(!permitted(false, false, Some(ENDPOINT)));
        assert!(!permitted(true, true, Some(ENDPOINT)));
        assert!(!permitted(true, false, None));
        assert!(permitted(true, false, Some(ENDPOINT)));
        assert!(Session::load(p.path(), ENDPOINT, NOW).is_none());
        assert!(!p.path().exists());
        let session = p.install(NOW);
        drop(session);
        assert!(Session::load(p.path(), "other.example.invalid", NOW).is_none());
        fs::write(p.path(), b"{}").unwrap();
        assert!(Session::load(p.path(), ENDPOINT, NOW).is_none());
        fs::write(p.path(), [0; MAX_BYTES + 1]).unwrap();
        assert!(Session::load(p.path(), ENDPOINT, NOW).is_none());
    }

    #[test]
    fn a_restart_preserves_reservation_and_stopping_revokes_the_pending_send() {
        let p = Temp::new();
        let mut s = p.install(NOW);
        assert_eq!(s.delay_ms(NOW), 5_000);
        assert!(s.used(NOW + 1, Module::Player));
        assert!(!s.used(NOW + 2, Module::Player));
        assert!(s.used(NOW + 3, Module::Microphone));
        assert!(s.tick(NOW + 5).is_none());
        assert_eq!(s.delay_ms(NOW + 5), 55_000);
        let first = s.tick(NOW + 60).unwrap();
        let id = first.report.id.clone();
        assert_eq!(first.report.starts, 1);
        assert_eq!(first.report.modules, 17);
        drop(s);
        let mut resumed = Session::load(p.path(), ENDPOINT, NOW + 61).unwrap();
        assert!(resumed.tick(NOW + 62).is_none());
        let retry = resumed.tick(NOW + 360).unwrap();
        assert_eq!(retry.report.id, id);
        assert_eq!(retry.report, first.report);
        drop(resumed);
        fs::remove_file(p.path()).unwrap();
        assert!(Session::load(p.path(), ENDPOINT, NOW + 361).is_none());
        assert!(!retry.active.load(Ordering::Acquire));
        let mut fresh = p.install(NOW + 365);
        let next = fresh.tick(NOW + 425).unwrap();
        assert_ne!(next.report.id, id);
        assert_eq!((next.report.modules, next.report.first_run), (0, 1));
    }

    #[test]
    fn an_acknowledged_day_sleeps_until_midnight_and_only_finalizes_if_changed() {
        let p = Temp::new();
        let mut s = p.install(NOW);
        let first = s.tick(NOW + 60).unwrap();
        s.acknowledge(first);
        assert_eq!(s.delay_ms(NOW + 60), 86_340_000);
        assert!(s.used(NOW + 120, Module::Mixer));
        assert!(s.tick(NOW + 125).is_none());
        drop(s);
        let mut s = Session::load(p.path(), ENDPOINT, NOW + 500).unwrap();
        let last = s.tick(NOW + 86_400).unwrap();
        assert_eq!(
            (
                last.report.revision,
                last.report.starts,
                last.report.modules
            ),
            (2, 2, 8)
        );
        s.acknowledge(last);
        let today = s.tick(NOW + 86_460).unwrap();
        assert_eq!(
            (
                today.report.first_run,
                today.report.starts,
                today.report.modules
            ),
            (0, 0, 0)
        );
    }

    #[test]
    fn offline_backlog_cannot_fan_out_network_threads() {
        let p = Temp::new();
        let mut s = p.install(NOW);
        for day in 1..=4 {
            s.used(NOW + day * 86_400, Module::Speed);
        }
        let later = NOW + 5 * 86_400 + 70;
        assert!(s.tick(later).is_some());
        assert!(s.delay_ms(later) >= 30_000);
        // A system time notification or deliberate click must not skip the cooldown.
        assert!(s.tick(later + 5).is_none());
        assert!(s.tick(later + 30).is_some());
    }

    #[test]
    fn failed_checkpoint_prevents_network_dispatch() {
        let p = Temp::new();
        let mut s = p.install(NOW);
        fs::remove_file(p.path()).unwrap();
        fs::create_dir(p.path()).unwrap();
        assert!(s.tick(NOW + 60).is_none());
        assert!(s.delay_ms(NOW + 60) >= 300_000);
        fs::remove_dir(p.path()).unwrap();
        drop(s);
    }
}
