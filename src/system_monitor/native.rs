//! Win32 boundaries. Every owned OS handle has an unconditional release path.
mod gpu;
mod temperature;
use super::{Cpu, Process, Reading, STALE, Sample, Sort, cpu_delta, percent, process_cpu, rank};
use std::{collections::BTreeMap, mem::size_of, time::Instant};
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE},
    System::{
        ProcessStatus::{K32EnumProcesses, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX2},
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::{
            GetActiveProcessorCount, GetProcessTimes, GetSystemTimes, OpenProcess,
            PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        },
    },
};

const MAX_PROCESSES: usize = 1024;
#[derive(Default)]
pub struct Meter {
    previous: Option<(Instant, Cpu)>,
    processes: BTreeMap<u32, (u64, u64)>,
    gpu: Option<gpu::Gpu>,
    gpu_attempted: bool,
    temperature: Option<temperature::Temperature>,
    temperature_attempted: bool,
}
impl Meter {
    /// `details` enables temperature; `processes` must also respect privacy mode.
    /// Outside a visible card this does not even enumerate process IDs.
    pub fn sample(&mut self, details: bool, processes: bool) -> Reading {
        let start = Instant::now();
        let previous = self.previous.take();
        let current = read_cpu();
        self.previous = current.map(|c| (start, c));
        let delta = previous
            .zip(current)
            .filter(|((at, _), _)| start.duration_since(*at) <= STALE)
            .and_then(|((_, old), new)| cpu_delta(old, new));
        let memory = memory();
        if !self.gpu_attempted {
            self.gpu_attempted = true;
            self.gpu = gpu::Gpu::open();
        }
        let gpu = self.gpu.as_mut().and_then(gpu::Gpu::sample);
        if !details {
            self.temperature = None;
            self.temperature_attempted = false;
        } else if !self.temperature_attempted {
            self.temperature_attempted = true;
            self.temperature = temperature::Temperature::open();
        }
        let gpu_temperature = self
            .temperature
            .as_mut()
            .and_then(temperature::Temperature::sample);
        let mut partial = false;
        let mut top_cpu = Vec::new();
        let mut top_memory = Vec::new();
        if details && processes {
            let (rows, next, incomplete) = read_processes(&self.processes, delta.map(|d| d.1));
            self.processes = next;
            partial = incomplete;
            top_cpu = rank(&rows, Sort::Cpu);
            top_memory = rank(&rows, Sort::Memory);
        } else {
            self.processes.clear();
        }
        Reading {
            at: Instant::now(),
            sample: Sample {
                cpu: delta.map(|d| d.0),
                memory: memory.and_then(|(used, total)| percent(used, total)),
                gpu,
            },
            memory_used: memory.map(|m| m.0),
            memory_total: memory.map(|m| m.1),
            gpu_temperature,
            top_cpu,
            top_memory,
            processes_read: details && processes,
            partial,
            collection_us: start.elapsed().as_micros().min(u128::from(u64::MAX)) as u64,
        }
    }
}
fn ticks(t: FILETIME) -> u64 {
    u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime)
}
fn read_cpu() -> Option<Cpu> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // GetSystemTimes only covers the calling group above 64 logical CPUs.
    // Report unknown instead of presenting a partial-group value as system load.
    // SAFETY: all pointers are writable local FILETIMEs, ALL_PROCESSOR_GROUPS is 0xffff.
    unsafe {
        if GetActiveProcessorCount(0xffff) > 64
            || GetSystemTimes(&mut idle, &mut kernel, &mut user) == 0
        {
            return None;
        }
    }
    Some(Cpu {
        idle: ticks(idle),
        kernel: ticks(kernel),
        user: ticks(user),
    })
}
fn memory() -> Option<(u64, u64)> {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: correctly sized, initialized out structure.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return None;
    }
    Some((m.ullTotalPhys.checked_sub(m.ullAvailPhys)?, m.ullTotalPhys))
}
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
type Previous = BTreeMap<u32, (u64, u64)>;
fn read_processes(previous: &Previous, total: Option<u64>) -> (Vec<Process>, Previous, bool) {
    let mut ids = [0u32; MAX_PROCESSES];
    let mut bytes = 0;
    // SAFETY: fixed writable array with its exact byte capacity.
    if unsafe { K32EnumProcesses(ids.as_mut_ptr(), size_of_val(&ids) as u32, &mut bytes) } == 0 {
        return (Vec::new(), BTreeMap::new(), true);
    }
    let count = (bytes as usize / size_of::<u32>()).min(ids.len());
    let mut partial = count == ids.len();
    let mut rows = Vec::with_capacity(count);
    let mut next = BTreeMap::new();
    for &pid in &ids[..count] {
        if pid == 0 {
            continue;
        }
        // Limited query grants GetProcessTimes, executable name and on Windows 11
        // K32GetProcessMemoryInfo. No VM_READ, debug privilege or fallback elevation.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            partial = true;
            continue;
        }
        let process = Handle(raw);
        let (mut created, mut exit, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let times = if unsafe {
            GetProcessTimes(process.0, &mut created, &mut exit, &mut kernel, &mut user)
        } != 0
        {
            ticks(kernel)
                .checked_add(ticks(user))
                .map(|cpu| (ticks(created), cpu))
        } else {
            None
        };
        let cpu = times.and_then(|now| {
            total.and_then(|t| previous.get(&pid).and_then(|&old| process_cpu(old, now, t)))
        });
        if let Some(times) = times {
            next.insert(pid, times);
        }
        let mut m = PROCESS_MEMORY_COUNTERS_EX2 {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
            ..Default::default()
        };
        // Windows 11 supplies private working set directly. Shared pages are not
        // attributed to every app and private commit is not confused with RAM.
        let memory =
            if unsafe { K32GetProcessMemoryInfo(process.0, (&raw mut m).cast(), m.cb) } != 0 {
                Some(m.PrivateWorkingSetSize as u64)
            } else {
                partial = true;
                None
            };
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        if unsafe { QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut len) } == 0 {
            partial = true;
            continue;
        }
        let name = basename(&path[..(len as usize).min(path.len())]);
        if name.is_empty() {
            partial = true;
            continue;
        }
        rows.push(Process {
            pid,
            name,
            cpu,
            memory,
        });
    }
    (rows, next, partial)
}
fn basename(path: &[u16]) -> String {
    let start = path
        .iter()
        .rposition(|&c| c == u16::from(b'\\') || c == u16::from(b'/'))
        .map_or(0, |i| i + 1);
    String::from_utf16_lossy(&path[start..])
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_bounded_executable_basename_survives() {
        let path: Vec<_> = "C:\\Users\\private\\App.exe".encode_utf16().collect();
        assert_eq!(basename(&path), "App.exe");
        let long: Vec<_> = ("C:\\".to_owned() + &"x".repeat(500))
            .encode_utf16()
            .collect();
        assert_eq!(basename(&long).len(), 64);
    }
    #[test]
    #[ignore = "read-only local Windows measurement; parent runs centrally"]
    fn local_sampling_cost() {
        let mut meter = Meter::default();
        let first = meter.sample(false, false);
        let mut total = 0;
        for _ in 0..10 {
            let item = meter.sample(false, false);
            total += item.collection_us;
            assert!(!item.processes_read && item.top_cpu.is_empty() && item.top_memory.is_empty());
            assert!(item.gpu_temperature.is_none());
        }
        let details = meter.sample(true, true);
        std::thread::sleep(std::time::Duration::from_secs(2));
        let next = meter.sample(true, true);
        let masked = meter.sample(true, false);
        assert!(
            masked.top_cpu.is_empty() && masked.top_memory.is_empty() && !masked.processes_read
        );
        eprintln!(
            "monitor strip cold_us={} mean_us={} details cold_us={} warm_us={} meter_bytes={}",
            first.collection_us,
            total / 10,
            details.collection_us,
            next.collection_us,
            size_of::<Meter>()
        );
        eprintln!(
            "monitor signals cpu={} ram={} gpu={} gpu_temperature={} top_cpu={} top_ram={}",
            next.sample.cpu.is_some(),
            next.sample.memory.is_some(),
            next.sample.gpu.is_some(),
            next.gpu_temperature.is_some(),
            next.top_cpu.len(),
            next.top_memory.len()
        );
        assert!(next.sample.cpu.is_some() && next.sample.memory.is_some());
    }
}
