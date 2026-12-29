//! Separate, explicit diagnostic mode. Sample only this bridge and the one child
//! it started. No environment, quota values, filenames or other processes in reports.
#[path = "../shared/counters.rs"]
mod counters;
use counters::Stats;
use std::{os::windows::io::AsRawHandle, process::Child, time::Instant};
use windows_sys::Win32::System::Threading::GetCurrentProcess;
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
