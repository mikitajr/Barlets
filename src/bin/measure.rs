//! Compare a fresh Barlets window and an optional existing process with the same Windows 11 counters.
#[path = "shared/counters.rs"]
mod counters;
use std::{
    env, io,
    mem::size_of,
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        Threading::{
            CREATE_NO_WINDOW, GetActiveProcessorCount, GetProcessTimes, OpenProcess,
            PROCESS_QUERY_LIMITED_INFORMATION,
        },
        WindowsProgramming::QueryProcessCycleTime,
    },
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy)]
struct Sample {
    time: f64,
    cpu_ticks: u64,
    cycles: Option<u64>,
    private_ws: usize,
    ws: usize,
    commit: usize,
}

struct Series {
    name: &'static str,
    process: OwnedHandle,
    samples: Vec<Sample>,
}

fn ticks(time: FILETIME) -> u64 {
    (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
}

impl Series {
    fn new(name: &'static str, pid: u32) -> io::Result<Self> {
        // Only query public counters. No process memory is read.
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            name,
            process: unsafe { OwnedHandle::from_raw_handle(h) },
            samples: Vec::new(),
        })
    }

    fn sample(&mut self, clock: Instant) -> Result<()> {
        let handle = self.process.as_raw_handle();
        let size = size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size,
            ..Default::default()
        };
        let mut created = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let mut cycles = 0;
        // The Win32 calls write into owned, correctly sized structures.
        unsafe {
            if K32GetProcessMemoryInfo(handle, (&raw mut m).cast(), size) == 0
                || GetProcessTimes(handle, &mut created, &mut exit, &mut kernel, &mut user) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
        }
        if ticks(exit) != 0 {
            return Err(format!("{} exited early", self.name).into());
        }
        let sample = Sample {
            time: clock.elapsed().as_secs_f64(),
            cpu_ticks: ticks(kernel) + ticks(user),
            cycles: (unsafe { QueryProcessCycleTime(handle, &mut cycles) } != 0).then_some(cycles),
            private_ws: m.PrivateWorkingSetSize,
            ws: m.WorkingSetSize,
            commit: m.PrivateUsage,
        };
        println!(
            "{:.5},{},{},{},{},{}",
            sample.time, self.name, sample.cpu_ticks, sample.private_ws, sample.ws, sample.commit
        );
        self.samples.push(sample);
        Ok(())
    }

    fn summary(&self, cores: u32) -> Result<()> {
        let t = self.samples.first().ok_or("Missing samples")?;
        let u = self.samples.last().ok_or("Missing samples")?;
        let seconds = u.time - t.time;
        let cpu = (u.cpu_ticks - t.cpu_ticks) as f64 / 10_000_000.0;
        if self.samples.iter().all(|s| s.private_ws == 0) {
            return Err("Private working set unavailable on this build of Windows".into());
        }
        eprintln!(
            "{} n={} elapsed={seconds:.2}s cpu={cpu:.6}s cpu_all_cores={:.5}% logical_processors={cores}",
            self.name,
            self.samples.len(),
            100.0 * cpu / (seconds * cores as f64)
        );
        // Short bursts can fit entirely inside a process-time accounting tick.
        // Compare cycle counts only on this machine, never convert them to seconds.
        if let (Some(first), Some(last)) = (t.cycles, u.cycles)
            && let Some(diff) = last.checked_sub(first)
            && seconds > 0.
        {
            eprintln!(
                "  cycles={diff} cycles_per_second={:.0}",
                diff as f64 / seconds
            );
        }
        for (i, key) in ["privateWS", "workingSet", "privateCommit"]
            .iter()
            .enumerate()
        {
            let values = self
                .samples
                .iter()
                .map(|s| [s.private_ws, s.ws, s.commit][i])
                .collect();
            let [min, median, p95, max] = stats(values);
            eprintln!("  {key} MiB   min={min:.3} median={median:.3} p95={p95:.3} max={max:.3}");
        }
        Ok(())
    }
}

fn stats(mut values: Vec<usize>) -> [f64; 4] {
    values.sort_unstable();
    let n = values.len();
    let med = (values[(n - 1) / 2] as f64 + values[n / 2] as f64) / 2.0;
    [
        values[0] as f64,
        med,
        values[(95 * n).div_ceil(100) - 1] as f64,
        values[n - 1] as f64,
    ]
    .map(|v| v / 1048576.0)
}

fn measure(pid: u32, mut comparison: Option<Series>, seconds: u64) -> Result<()> {
    let mut probe = Series::new("barlets", pid)?;
    let cores = unsafe { GetActiveProcessorCount(u16::MAX) };
    if cores == 0 {
        return Err(io::Error::last_os_error().into());
    }
    thread::sleep(Duration::from_secs(4));
    let clock = Instant::now();
    println!("seconds,process,cpu_100ns,private_ws_bytes,ws_bytes,commit_bytes");
    for t in (0..=seconds).step_by(5) {
        thread::sleep(Duration::from_secs(t).saturating_sub(clock.elapsed()));
        if let Some(other) = &mut comparison {
            other.sample(clock)?;
        }
        probe.sample(clock)?;
    }
    probe.summary(cores)?;
    if let Some(other) = comparison {
        other.summary(cores)?;
    }
    Ok(())
}

fn scenario(mode: &str) -> bool {
    matches!(
        mode,
        "idle"
            | "live"
            | "animation"
            | "limits"
            | "static"
            | "media"
            | "settings"
            | "ambient"
            | "first-run"
            | "contour"
            | "dual"
            | "dual-play"
            | "players"
            | "traffic"
            | "microphone"
            | "mixer"
            | "tools"
            | "monitor"
            | "monitor-card"
    )
}
/// One explicitly requested, read-only update check. This helper is not
/// distributed or invoked by the normal application.
fn updater_cost() -> Result<()> {
    use windows_sys::Win32::{Foundation::WAIT_TIMEOUT, System::Threading::WaitForSingleObject};
    let file = env::current_exe()?.with_file_name("barlets-update.exe");
    let start = Instant::now();
    let mut child = Command::new(file)
        .args(["--check", env!("CARGO_PKG_VERSION")])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut peak = counters::Stats::default();
    while unsafe { WaitForSingleObject(child.as_raw_handle(), 12) } == WAIT_TIMEOUT {
        peak.sample(child.as_raw_handle());
        if start.elapsed() > Duration::from_secs(45) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Update helper timed out".into());
        }
    }
    peak.sample(child.as_raw_handle());
    let result = child.wait_with_output()?;
    let reply = barlets::updates::Reply::read(&result.stdout);
    eprintln!("wall_ms={} response={reply:?}", start.elapsed().as_millis());
    peak.print("updater");
    if result.status.success()
        && matches!(
            reply,
            barlets::updates::Reply::State(
                barlets::updates::Check::Unpublished
                    | barlets::updates::Check::Release(_)
                    | barlets::updates::Check::Ahead(_)
            )
        )
    {
        Ok(())
    } else {
        Err("No usable response from GitHub Releases".into())
    }
}
fn main() -> Result<()> {
    const HELP: &str = "Usage: measure idle|live|first-run|ambient|contour|dual|dual-play|players|animation|static|limits|media|settings|mixer|microphone|traffic|tools|monitor|monitor-card SECONDS [REFERENCE_PID]\n       measure attached SECONDS PID\n       measure update (one anonymous release check)\nStarts an isolated Barlets instance. Samples every five seconds. CSV to stdout, summary to stderr.";
    let mut args = env::args().skip(1).peekable();
    if matches!(
        args.peek().map(String::as_str),
        None | Some("--help" | "-h")
    ) {
        println!("{HELP}");
        return Ok(());
    }
    let mode = args.next().ok_or(HELP)?;
    if mode == "update" && args.peek().is_none() {
        return updater_cost();
    }
    if !scenario(&mode) && mode != "attached" {
        return Err(HELP.into());
    }
    eprintln!("scenario={mode}");
    let secs: u64 = args.next().ok_or(HELP)?.parse()?;
    if !(5..=1800).contains(&secs) || secs % 5 != 0 {
        return Err("Expected 5..1800 seconds, multiple of 5".into());
    }
    if mode == "attached" {
        let pid = args.next().ok_or(HELP)?.parse()?;
        if args.next().is_some() {
            return Err(HELP.into());
        }
        return measure(pid, None, secs);
    }
    let reference = args
        .next()
        .map(|pid| -> Result<_> { Ok(Series::new("reference", pid.parse()?)?) })
        .transpose()?;
    if args.next().is_some() {
        return Err("Too many arguments".into());
    }
    let exe = env::current_exe()?.with_file_name("barlets.exe");
    let mut child = Command::new(exe)
        .args(["--sample", &mode, &(secs + 9).to_string()])
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let result = measure(child.id(), reference, secs);
    // Always reap the probe we launched. Never signal the user's reference process.
    if result.is_err() {
        let _ = child.kill();
    }
    let deadline = Instant::now() + Duration::from_secs(16);
    while child.try_wait()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    let output = child.wait_with_output()?;
    eprint!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    result?;
    if !output.status.success() {
        return Err("Barlets did not exit cleanly".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measured_scenarios_are_explicit() {
        for name in [
            "idle",
            "ambient",
            "first-run",
            "contour",
            "dual",
            "dual-play",
            "players",
            "traffic",
            "tools",
            "monitor",
            "monitor-card",
            "settings",
            "mixer",
            "animation",
            "live",
            "static",
        ] {
            assert!(scenario(name));
        }
        assert!(!scenario("test"));
        assert!(!scenario("speed"));
    }
    #[test]
    fn quantiles_are_in_mib() {
        let mb = 1048576;
        assert_eq!(
            stats(vec![3 * mb, mb, 4 * mb, 2 * mb]),
            [1.0, 2.5, 4.0, 4.0]
        );
        assert_eq!(
            stats((1..=37).map(|k| k * mb).collect()),
            [1.0, 19.0, 36.0, 37.0]
        );
    }
    #[test]
    fn filetime_as_100ns() {
        assert_eq!(
            ticks(FILETIME {
                dwHighDateTime: 1,
                dwLowDateTime: 5
            }),
            4294967301
        );
    }
}
