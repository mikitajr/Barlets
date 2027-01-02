//! Read-only, bounded local system observations. No data is persisted.
//! The caller owns scheduling: constructing State never starts a worker.
mod native;
pub use native::Meter;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

pub const INTERVAL: Duration = Duration::from_secs(2);
pub const HISTORY: usize = 30;
pub const TOP: usize = 5;
pub const STALE: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Cpu,
    Memory,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Sort(Sort),
}
/// Fixed-point percentage, in tenths. None is never represented by zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    pub cpu: Option<u16>,
    pub memory: Option<u16>,
    pub gpu: Option<u16>,
}
#[derive(Clone, Debug)]
pub struct Process {
    pub pid: u32,
    /// Only the executable basename. Never a path, title, arguments or contents.
    pub name: String,
    pub cpu: Option<u16>,
    pub memory: Option<u64>,
}
#[derive(Clone, Debug)]
pub struct Reading {
    pub at: Instant,
    pub sample: Sample,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    /// Hottest GPU reported by the display driver, in Celsius.
    pub gpu_temperature: Option<u16>,
    pub top_cpu: Vec<Process>,
    pub top_memory: Vec<Process>,
    pub processes_read: bool,
    pub partial: bool,
    /// Wall cost of this collection, for local measurement; never sent remotely.
    pub collection_us: u64,
}
#[derive(Clone, Debug)]
pub struct Event {
    pub generation: usize,
    pub reading: Reading,
}

#[derive(Default)]
pub struct State {
    pub active: bool,
    pub sort: Sort,
    pub reading: Option<Reading>,
    pub history: VecDeque<(Instant, Sample)>,
}
impl State {
    pub fn apply(&mut self, reading: Reading) {
        if self.history.back().is_some_and(|(at, _)| reading.at <= *at) {
            return;
        }
        if self
            .history
            .back()
            .is_some_and(|(at, _)| reading.at.duration_since(*at) > STALE)
        {
            self.history.clear();
        }
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back((reading.at, reading.sample));
        self.reading = Some(reading);
        self.active = true;
    }
    pub fn pause(&mut self) {
        self.active = false;
        self.reading = None;
        self.history.clear();
    }
    pub fn fresh(&self) -> bool {
        self.active
            && self
                .reading
                .as_ref()
                .is_some_and(|r| r.at.elapsed() <= STALE)
    }
    pub fn sample(&self) -> Sample {
        if self.fresh() {
            self.reading
                .as_ref()
                .map_or(Sample::default(), |r| r.sample)
        } else {
            Sample::default()
        }
    }
    pub fn processes(&self) -> &[Process] {
        let Some(r) = self.reading.as_ref().filter(|_| self.fresh()) else {
            return &[];
        };
        match self.sort {
            Sort::Cpu => &r.top_cpu,
            Sort::Memory => &r.top_memory,
        }
    }
    pub fn clear_processes(&mut self) {
        if let Some(r) = &mut self.reading {
            r.top_cpu.clear();
            r.top_memory.clear();
            r.processes_read = false;
        }
    }
}

fn percent(numerator: u64, denominator: u64) -> Option<u16> {
    if denominator == 0 || numerator > denominator {
        return None;
    }
    Some(((numerator as f64 / denominator as f64) * 1000.).round() as u16)
}
#[derive(Clone, Copy, Debug, Default)]
struct Cpu {
    idle: u64,
    kernel: u64,
    user: u64,
}
fn cpu_delta(previous: Cpu, next: Cpu) -> Option<(u16, u64)> {
    // Kernel includes idle. Never subtract idle twice or accept a reset.
    let total = next
        .kernel
        .checked_sub(previous.kernel)?
        .checked_add(next.user.checked_sub(previous.user)?)?;
    let idle = next.idle.checked_sub(previous.idle)?;
    Some((percent(total.checked_sub(idle)?, total)?, total))
}
fn process_cpu(previous: (u64, u64), next: (u64, u64), total: u64) -> Option<u16> {
    // Creation time protects against PID reuse between samples.
    if previous.0 != next.0 {
        return None;
    }
    percent(next.1.checked_sub(previous.1)?, total)
}
fn rank(rows: &[Process], sort: Sort) -> Vec<Process> {
    let mut ranked: Vec<_> = rows
        .iter()
        .filter(|r| match sort {
            Sort::Cpu => r.cpu.is_some(),
            Sort::Memory => r.memory.is_some(),
        })
        .cloned()
        .collect();
    ranked.sort_unstable_by(|a, b| {
        let order = match sort {
            Sort::Cpu => b.cpu.cmp(&a.cpu),
            Sort::Memory => b.memory.cmp(&a.memory),
        };
        order.then_with(|| a.pid.cmp(&b.pid))
    });
    ranked.truncate(TOP);
    ranked
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_idle_is_in_kernel_and_reset_is_unknown() {
        let a = Cpu {
            idle: 100,
            kernel: 200,
            user: 100,
        };
        let b = Cpu {
            idle: 160,
            kernel: 280,
            user: 120,
        };
        assert_eq!(cpu_delta(a, b), Some((400, 100)));
        assert_eq!(cpu_delta(a, a), None);
        assert_eq!(cpu_delta(b, a), None);
        assert_eq!(cpu_delta(a, Cpu { idle: 500, ..b }), None);
        assert_eq!(percent(0, 100), Some(0));
        assert_eq!(percent(101, 100), None);
    }
    #[test]
    fn pid_reuse_and_disappearing_processes_never_inherit_cpu() {
        assert_eq!(process_cpu((7, 100), (7, 125), 100), Some(250));
        assert_eq!(process_cpu((7, 100), (8, 125), 100), None);
        assert_eq!(process_cpu((7, 100), (7, 99), 100), None);
        assert_eq!(process_cpu((7, 100), (7, 100), 100), Some(0));
    }
    fn reading(at: Instant) -> Reading {
        Reading {
            at,
            sample: Sample {
                cpu: Some(0),
                ..Default::default()
            },
            memory_used: None,
            memory_total: None,
            gpu_temperature: None,
            top_cpu: Vec::new(),
            top_memory: Vec::new(),
            processes_read: false,
            partial: false,
            collection_us: 0,
        }
    }
    #[test]
    fn history_is_bounded_and_sleep_starts_a_new_segment() {
        let mut state = State::default();
        let t = Instant::now();
        for i in 0..100 {
            state.apply(reading(t + INTERVAL * i));
        }
        assert_eq!(state.history.len(), HISTORY);
        state.apply(reading(t));
        assert_eq!(state.history.len(), HISTORY);
        state.apply(reading(t + Duration::from_secs(300)));
        assert_eq!(state.history.len(), 1);
        state.pause();
        assert!(!state.active);
        assert!(state.history.is_empty());
        assert!(state.reading.is_none());
    }
    #[test]
    fn ranking_has_stable_ties_and_skips_missing_metrics() {
        let rows: Vec<_> = (0..12)
            .map(|pid| Process {
                pid,
                name: "app.exe".into(),
                cpu: (pid != 0).then_some(10),
                memory: Some(pid.into()),
            })
            .collect();
        assert_eq!(
            rank(&rows, Sort::Cpu)
                .iter()
                .map(|r| r.pid)
                .collect::<Vec<_>>(),
            [1, 2, 3, 4, 5]
        );
        assert_eq!(
            rank(&rows, Sort::Memory)
                .iter()
                .map(|r| r.pid)
                .collect::<Vec<_>>(),
            [11, 10, 9, 8, 7]
        );
    }
}
