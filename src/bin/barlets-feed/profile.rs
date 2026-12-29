//! Separate, explicit diagnostic mode. Sample only this bridge and the one child
//! it started. No environment, quota values, filenames or other processes in reports.
use std::{mem::size_of, os::windows::io::AsRawHandle, process::Child, time::Instant};
use windows_sys::Win32::{
    Foundation::{FILETIME, HANDLE},
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        Threading::{GetCurrentProcess, GetProcessTimes},
    },
};
#[derive(Default)]
struct Stats {
    cpu_us: u64,
    private: usize,
    total: usize,
    commit: usize,
    count: usize,
}
impl Stats {
    fn push(&mut self, cpu: u64, private: usize, total: usize, commit: usize) {
        self.cpu_us = self.cpu_us.max(cpu / 10);
        if total == 0 {
            return;
        }
        self.private = self.private.max(private);
        self.total = self.total.max(total);
        self.commit = self.commit.max(commit);
        self.count += 1;
    }
    fn sample(&mut self, process: HANDLE) {
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size,
            ..Default::default()
        };
        let mut created = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
        // Caller holds a valid Child or the pseudo handle for the current process.
        unsafe {
            if GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user) == 0 {
                return;
            }
            let used = ticks(kernel) + ticks(user);
            if K32GetProcessMemoryInfo(process, (&raw mut m).cast(), size) != 0 {
                self.push(
                    used,
                    m.PrivateWorkingSetSize,
                    m.WorkingSetSize,
                    m.PrivateUsage,
                );
            } else {
                self.push(used, 0, 0, 0);
            }
        }
    }
    fn print(&self, label: &str) {
        let mb = |v: usize| v as f64 / 1048576.;
        eprintln!(
            "{label} samples={} cpu_ms={:.3} max_privateWS_MiB={:.3} max_WS_MiB={:.3} max_commit_MiB={:.3}",
            self.count,
            self.cpu_us as f64 / 1000.,
            mb(self.private),
            mb(self.total),
            mb(self.commit)
        );
    }
}
pub(super) struct Profile {
    start: Instant,
    cli: Stats,
    bridge: Stats,
}
impl Profile {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            cli: Stats::default(),
            bridge: Stats::default(),
        }
    }
    pub fn sample(&mut self, child: &Child) {
        self.cli.sample(child.as_raw_handle());
        self.bridge.sample(unsafe { GetCurrentProcess() });
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        eprintln!("wall_ms={}", self.start.elapsed().as_millis());
        self.cli.print("cli");
        self.bridge.print("feed");
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_lived_commands_keep_peak_and_total_cpu_separate() {
        let mut sample = Stats::default();
        for row in [
            (1_000_000, 20, 40, 30),
            (1_500_000, 25, 30, 31),
            (1_500_000, 0, 0, 0),
        ] {
            sample.push(row.0, row.1, row.2, row.3);
        }
        assert_eq!(sample.private, 25);
        assert_eq!(sample.total, 40);
        assert_eq!(sample.commit, 31);
        assert_eq!(sample.cpu_us, 150000);
        assert_eq!(sample.count, 2);
    }
}
