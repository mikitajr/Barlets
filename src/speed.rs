//! Pure, standalone network speed-measurement state machine (decimal MB / Mbps).
//! Performs 1 uncounted warm-up + 5 empty GET latency probes, then sequential
//! adaptive-size download and upload ladders with slow-link short-circuiting.

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Phase {
    Latency,
    Download,
    Upload,
}

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Sample {
    pub elapsed_us: u64,
    pub bytes: u32,
}

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub struct Report {
    pub down_mbps: f64,
    pub up_mbps: f64,
    pub latency_ms: f64,
    pub jitter_ms: f64,
    pub bytes: u64,
}

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize)]
pub enum Failure {
    Cancelled,
    TimedOut,
    Unavailable,
    Limit,
    Invalid,
}

const MAX_REQUESTS: u32 = 20;
const LATENCY_SAMPLES: usize = 5;
const MAX_BYTES_NORMAL: u64 = 12_000_000;
const MAX_BYTES_LARGE: u64 = 40_000_000;
const MAX_DOWN_TRANSFER: u32 = 8_000_000;
const MAX_UP_TRANSFER: u32 = 4_000_000;
const SLOW_SAMPLE_US: u64 = 1_500_000;
const SLOW_MBPS: f64 = 2.0;
const MAX_DIR_TIME_NORMAL_US: u64 = 3_000_000;
const MAX_DIR_TIME_LARGE_US: u64 = 8_000_000;

// Payload totals: normal 7.85+3.85 = 11.70 MB (17 reqs), large 23.75+15.75 = 39.50 MB (20 reqs).
const DOWN_NORMAL: [u32; 6] = [100_000, 250_000, 500_000, 1_000_000, 2_000_000, 4_000_000];
const UP_NORMAL: [u32; 5] = [100_000, 250_000, 500_000, 1_000_000, 2_000_000];
const DOWN_LARGE: [u32; 7] = [
    250_000, 500_000, 1_000_000, 2_000_000, 4_000_000, 8_000_000, 8_000_000,
];
const UP_LARGE: [u32; 7] = [
    250_000, 500_000, 1_000_000, 2_000_000, 4_000_000, 4_000_000, 4_000_000,
];

struct Budget {
    requests: u32,
    total_bytes: u64,
    max_bytes: u64,
    last_pct: u8,
}

struct DirSpec<'a> {
    phase: Phase,
    plan: &'a [u32],
    max_transfer: u32,
    max_dir_us: u64,
    base_pct: u8,
    span_pct: u8,
}

pub fn measure(
    large: bool,
    mut transfer: impl FnMut(Phase, u32) -> Result<Sample, Failure>,
    mut progress: impl FnMut(Phase, u8),
) -> Result<Report, Failure> {
    let mut state = Budget {
        requests: 0,
        total_bytes: 0,
        max_bytes: if large {
            MAX_BYTES_LARGE
        } else {
            MAX_BYTES_NORMAL
        },
        last_pct: 0,
    };

    // One uncounted warm-up GET to prime the connection before timing latency.
    run_request(&mut state, Phase::Latency, 0, &mut transfer)?;
    emit_progress(&mut progress, &mut state.last_pct, Phase::Latency, 2);

    let mut lat_us = [0u64; LATENCY_SAMPLES];
    for (i, slot) in lat_us.iter_mut().enumerate() {
        *slot = run_request(&mut state, Phase::Latency, 0, &mut transfer)?.elapsed_us;
        emit_progress(
            &mut progress,
            &mut state.last_pct,
            Phase::Latency,
            (4 + i * 2) as u8,
        );
    }
    let (latency_ms, jitter_ms, baseline_us) = latency_stats_ms(&lat_us)?;

    let max_dir_us = if large {
        MAX_DIR_TIME_LARGE_US
    } else {
        MAX_DIR_TIME_NORMAL_US
    };
    let down_spec = DirSpec {
        phase: Phase::Download,
        plan: if large { &DOWN_LARGE } else { &DOWN_NORMAL },
        max_transfer: MAX_DOWN_TRANSFER,
        max_dir_us,
        base_pct: 12,
        span_pct: 43,
    };
    let up_spec = DirSpec {
        phase: Phase::Upload,
        plan: if large { &UP_LARGE } else { &UP_NORMAL },
        max_transfer: MAX_UP_TRANSFER,
        max_dir_us,
        base_pct: 55,
        span_pct: 44,
    };

    let down_mbps = run_direction(
        &mut state,
        &down_spec,
        baseline_us,
        &mut transfer,
        &mut progress,
    )?;
    let up_mbps = run_direction(
        &mut state,
        &up_spec,
        baseline_us,
        &mut transfer,
        &mut progress,
    )?;
    let report = Report {
        down_mbps,
        up_mbps,
        latency_ms,
        jitter_ms,
        bytes: state.total_bytes,
    };
    if !(report.down_mbps.is_finite()
        && report.up_mbps.is_finite()
        && report.latency_ms.is_finite()
        && report.jitter_ms.is_finite())
    {
        return Err(Failure::Invalid);
    }
    progress(Phase::Upload, 100);
    Ok(report)
}

fn emit_progress(progress: &mut impl FnMut(Phase, u8), last: &mut u8, phase: Phase, pct: u8) {
    if pct > *last && pct < 100 {
        *last = pct;
        progress(phase, pct);
    }
}

fn run_request(
    state: &mut Budget,
    phase: Phase,
    bytes: u32,
    transfer: &mut impl FnMut(Phase, u32) -> Result<Sample, Failure>,
) -> Result<Sample, Failure> {
    if state.requests >= MAX_REQUESTS {
        return Err(Failure::Limit);
    }
    state.requests += 1;
    let sample = transfer(phase, bytes)?;
    if sample.elapsed_us == 0 || sample.bytes != bytes {
        return Err(Failure::Invalid);
    }
    if bytes > 0 {
        let next = state
            .total_bytes
            .checked_add(u64::from(sample.bytes))
            .ok_or(Failure::Limit)?;
        if next > state.max_bytes {
            return Err(Failure::Limit);
        }
        state.total_bytes = next;
    }
    Ok(sample)
}

fn latency_stats_ms(samples: &[u64; LATENCY_SAMPLES]) -> Result<(f64, f64, f64), Failure> {
    let mut sorted = *samples;
    sorted.sort_unstable();
    let median_us = sorted[LATENCY_SAMPLES / 2] as f64;
    let adj_sum: f64 = samples.windows(2).map(|w| w[0].abs_diff(w[1]) as f64).sum();
    let latency_ms = median_us / 1000.0;
    let jitter_ms = adj_sum / ((LATENCY_SAMPLES - 1) as f64 * 1000.0);
    // Conservative half-RTT baseline anchored to the minimum measured RTT.
    let baseline_us = sorted[0] as f64;
    if !(latency_ms.is_finite() && latency_ms > 0.0 && jitter_ms.is_finite() && jitter_ms >= 0.0) {
        return Err(Failure::Invalid);
    }
    Ok((latency_ms, jitter_ms, baseline_us))
}

fn sample_mbps(sample: Sample, baseline_us: f64) -> Result<f64, Failure> {
    let raw_us = sample.elapsed_us as f64;
    // Subtract baseline only when duration exceeds 2x baseline so net time never collapses.
    // The transfers reuse the warm HTTPS connection. Subtract at most one
    // minimum measured RTT. A noisy clock can never make a transfer instantaneous.
    let eff_us = (raw_us - baseline_us).max(raw_us * 0.1);
    let mbps = (f64::from(sample.bytes) * 8.0) / eff_us;
    if !(eff_us.is_finite() && eff_us > 0.0 && mbps.is_finite() && mbps > 0.0) {
        return Err(Failure::Invalid);
    }
    Ok(mbps)
}

fn robust_high_mbps(samples: &[(u32, f64)]) -> Result<f64, Failure> {
    let max_bytes = samples
        .iter()
        .map(|&(b, _)| b)
        .max()
        .ok_or(Failure::Invalid)?;
    let threshold = max_bytes / 4;
    let mut speeds: Vec<f64> = samples
        .iter()
        .filter(|&&(b, _)| b >= threshold)
        .map(|&(_, s)| s)
        .collect();
    if speeds.is_empty() {
        return Err(Failure::Invalid);
    }
    speeds.sort_by(f64::total_cmp);
    // Nearest-rank 75th percentile over larger transfers ignores peak spikes and RTT-bound probes.
    let val = speeds[((speeds.len() - 1) * 9) / 10];
    if !(val.is_finite() && val > 0.0) {
        return Err(Failure::Invalid);
    }
    Ok(val)
}

fn run_direction(
    state: &mut Budget,
    spec: &DirSpec<'_>,
    baseline_us: f64,
    transfer: &mut impl FnMut(Phase, u32) -> Result<Sample, Failure>,
    progress: &mut impl FnMut(Phase, u8),
) -> Result<f64, Failure> {
    let mut results = Vec::with_capacity(spec.plan.len());
    let mut dir_elapsed_us = 0u64;
    for (i, &size) in spec.plan.iter().enumerate() {
        if size == 0 || size > spec.max_transfer {
            return Err(Failure::Invalid);
        }
        if state
            .total_bytes
            .checked_add(u64::from(size))
            .is_none_or(|n| n > state.max_bytes)
        {
            return Err(Failure::Limit);
        }
        let sample = run_request(state, spec.phase, size, transfer)?;
        let mbps = sample_mbps(sample, baseline_us)?;
        results.push((sample.bytes, mbps));
        dir_elapsed_us = dir_elapsed_us.saturating_add(sample.elapsed_us);
        let pct = spec.base_pct + (((i + 1) * usize::from(spec.span_pct)) / spec.plan.len()) as u8;
        emit_progress(progress, &mut state.last_pct, spec.phase, pct);
        if sample.elapsed_us >= SLOW_SAMPLE_US
            || dir_elapsed_us >= spec.max_dir_us
            || (results.len() >= 2 && mbps < SLOW_MBPS)
        {
            break;
        }
    }
    robust_high_mbps(&results)
}

/// Only derived rates, traffic count and a local timestamp can cross the helper
/// boundary or be persisted. No payload, host name, IP, routes or identifiers.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Reading {
    pub report: Report,
    pub finished: i64,
}
impl Report {
    pub fn plausible(self) -> bool {
        [self.down_mbps, self.up_mbps, self.latency_ms]
            .into_iter()
            .all(|n| n.is_finite() && n > 0. && n < 1_000_000.)
            && self.jitter_ms.is_finite()
            && (0.0..1_000_000.).contains(&self.jitter_ms)
            && (1..=MAX_BYTES_LARGE).contains(&self.bytes)
    }
}
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub enum Event {
    Progress(Phase, u8),
    Finished(Result<Report, Failure>),
}
#[derive(Default, Debug)]
pub struct State {
    pub history: Vec<Reading>,
    pub running: Option<(Phase, u8)>,
    pub error: Option<Failure>,
}
impl State {
    pub fn from_history(entries: Vec<Reading>, now: i64) -> Self {
        let history = entries
            .into_iter()
            .filter(|v| v.report.plausible() && v.finished > 0 && v.finished <= now)
            .take(5)
            .collect();
        Self {
            history,
            ..Self::default()
        }
    }
    pub fn begin(&mut self) -> bool {
        if self.running.is_some() {
            return false;
        }
        self.running = Some((Phase::Latency, 0));
        self.error = None;
        true
    }
    /// Return true only if a completed, validated result must be persisted.
    pub fn apply(&mut self, event: Event, now: i64) -> bool {
        let Some((_, last)) = self.running else {
            return false;
        };
        match event {
            Event::Progress(stage, pct) if pct >= last && pct <= 100 => {
                self.running = Some((stage, pct))
            }
            Event::Progress(_, _) => {}
            Event::Finished(result) => {
                self.running = None;
                match result {
                    Ok(report) if report.plausible() => {
                        self.history.insert(
                            0,
                            Reading {
                                report,
                                finished: now,
                            },
                        );
                        self.history.truncate(5);
                        self.error = None;
                        return true;
                    }
                    Ok(_) => self.error = Some(Failure::Invalid),
                    Err(v) => self.error = Some(v),
                }
            }
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn sim_us(bytes: u32, rtt_us: u64, mbps: f64) -> u64 {
        rtt_us + ((f64::from(bytes) * 8.0) / mbps).ceil() as u64
    }

    fn assert_strict_progress(pcts: &[u8], expect_done: bool) {
        assert!(!pcts.is_empty() && pcts.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(pcts.last().copied() == Some(100), expect_done);
        assert!(pcts.iter().all(|&p| p <= 100));
    }

    #[test]
    fn only_a_user_initiated_run_may_change_speed_history() {
        let mut state = State::default();
        let v = Report {
            down_mbps: 101.,
            up_mbps: 55.,
            latency_ms: 23.,
            jitter_ms: 5.,
            bytes: 300_000,
        };
        assert!(!state.apply(Event::Finished(Ok(v)), 100));
        assert!(state.running.is_none() && state.history.is_empty());
        for stamp in 101..=110 {
            assert!(state.begin());
            assert!(!state.begin());
            assert!(state.apply(Event::Finished(Ok(v)), stamp));
        }
        assert_eq!(state.history.len(), 5);
        assert!(state.begin());
        assert!(!state.apply(Event::Finished(Err(Failure::Cancelled)), 111));
        assert_eq!(state.history[0].finished, 110);
        assert_eq!(state.error, Some(Failure::Cancelled));
        assert!(!state.apply(Event::Finished(Ok(v)), 112));
        assert_eq!(State::from_history(state.history, 108).history.len(), 3);
    }
    #[test]
    fn high_latency_gigabit_link_is_not_limited_by_round_trip() {
        let v = measure(
            true,
            |_, bytes| {
                Ok(Sample {
                    elapsed_us: sim_us(bytes, 37_000, 1000.),
                    bytes,
                })
            },
            |_, _| {},
        )
        .unwrap();
        assert!((940.0..=1030.).contains(&v.down_mbps), "{v:?}");
        assert!((940.0..=1030.).contains(&v.up_mbps), "{v:?}");
        assert!(v.bytes < 40_000_000);
    }
    #[test]
    fn stable_normal_and_large_links() {
        let rtts = [15_000, 18_000, 22_000, 20_000, 24_000, 18_000];
        for (large, max_bytes, max_reqs) in
            [(false, MAX_BYTES_NORMAL, 17), (true, MAX_BYTES_LARGE, 20)]
        {
            let (mut lat_i, mut reqs, mut pcts) = (0usize, 0u32, Vec::new());
            let rep = measure(
                large,
                |phase, bytes| {
                    reqs += 1;
                    let elapsed_us = match phase {
                        Phase::Latency => {
                            let d = rtts[lat_i];
                            lat_i += 1;
                            assert_eq!(bytes, 0);
                            d
                        }
                        Phase::Download => {
                            assert!(bytes <= MAX_DOWN_TRANSFER);
                            sim_us(bytes, 20_000, 100.0)
                        }
                        Phase::Upload => {
                            assert!(bytes <= MAX_UP_TRANSFER);
                            sim_us(bytes, 20_000, 40.0)
                        }
                    };
                    Ok(Sample { elapsed_us, bytes })
                },
                |_, p| pcts.push(p),
            )
            .unwrap();
            assert_eq!(reqs, max_reqs);
            assert!(rep.bytes <= max_bytes && rep.latency_ms == 20.0 && rep.jitter_ms == 4.0);
            assert!(
                (85.0..=100.0).contains(&rep.down_mbps) && (34.0..=40.0).contains(&rep.up_mbps)
            );
            assert_strict_progress(&pcts, true);
        }
    }

    #[test]
    fn slow_link_short_circuits_and_ignores_peak_outlier() {
        let (mut reqs, mut pcts) = (0u32, Vec::new());
        let slow = measure(
            false,
            |phase, bytes| {
                reqs += 1;
                let elapsed_us = if phase == Phase::Latency {
                    80_000
                } else {
                    sim_us(bytes, 80_000, 0.5)
                };
                Ok(Sample { elapsed_us, bytes })
            },
            |_, p| pcts.push(p),
        )
        .unwrap();
        assert!(reqs < 10 && slow.bytes < 1_000_000 && slow.jitter_ms == 0.0);
        assert!((0.4..=0.6).contains(&slow.down_mbps) && (0.4..=0.6).contains(&slow.up_mbps));
        assert_strict_progress(&pcts, true);

        let peak = measure(
            false,
            |phase, bytes| {
                let speed = if phase == Phase::Download && bytes == 4_000_000 {
                    250.0
                } else {
                    50.0
                };
                let elapsed_us = if phase == Phase::Latency {
                    20_000
                } else {
                    sim_us(bytes, 20_000, speed)
                };
                Ok(Sample { elapsed_us, bytes })
            },
            |_, _| {},
        )
        .unwrap();
        assert!((45.0..55.0).contains(&peak.down_mbps) && (45.0..=50.0).contains(&peak.up_mbps));
    }

    #[test]
    fn invalid_and_cancelled_never_emit_100() {
        type InvalidCase = (Box<dyn Fn(Phase, u32) -> Result<Sample, Failure>>, Failure);
        let cases: Vec<InvalidCase> = vec![
            (
                Box::new(|_, _| {
                    Ok(Sample {
                        elapsed_us: 0,
                        bytes: 0,
                    })
                }),
                Failure::Invalid,
            ),
            (
                Box::new(|_, _| {
                    Ok(Sample {
                        elapsed_us: 1000,
                        bytes: 1,
                    })
                }),
                Failure::Invalid,
            ),
            (
                Box::new(|p, b| {
                    Ok(Sample {
                        elapsed_us: 10_000,
                        bytes: if p == Phase::Download { b - 1 } else { b },
                    })
                }),
                Failure::Invalid,
            ),
            (
                Box::new(|p, b| {
                    if p == Phase::Upload {
                        Err(Failure::Cancelled)
                    } else {
                        Ok(Sample {
                            elapsed_us: 10_000,
                            bytes: b,
                        })
                    }
                }),
                Failure::Cancelled,
            ),
        ];
        for (f, expected) in cases {
            let mut pcts = Vec::new();
            assert_eq!(measure(false, f, |_, p| pcts.push(p)), Err(expected));
            if !pcts.is_empty() {
                assert_strict_progress(&pcts, false);
            }
        }
        fn check_traits<T: Clone + Copy + PartialEq + core::fmt::Debug>() {}
        check_traits::<Phase>();
        check_traits::<Sample>();
        check_traits::<Report>();
        check_traits::<Failure>();
    }
}
