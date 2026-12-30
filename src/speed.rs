//! Pure, standalone network speed-measurement state machine (decimal MB / Mbps).
//! Performs 1 uncounted warm-up + 5 empty GET latency probes, then sequential
//! adaptive-size download and upload ladders with slow-link short-circuiting.

#[derive(Clone, Copy, PartialEq, Debug, serde::Serialize, serde::Deserialize, Default)]
pub enum Phase {
    #[default]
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
    Connection,
    Unavailable,
    Limit,
    Invalid,
}

const MAX_REQUESTS: u32 = 20 + 2; // at most two recovery attempts per explicit run
const LATENCY_SAMPLES: usize = 5;
const MAX_BYTES_NORMAL: u64 = 12_000_000;
const MAX_BYTES_LARGE: u64 = 40_000_000;
const MAX_DOWN_TRANSFER: u32 = 8_000_000;
const MAX_UP_TRANSFER: u32 = 4_000_000;
const MIN_RECOVERY_BYTES: u32 = 32_000;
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

impl Phase {
    pub(crate) fn plan(self, large: bool) -> &'static [u32] {
        match (self, large) {
            (Self::Download, false) => &DOWN_NORMAL,
            (Self::Upload, false) => &UP_NORMAL,
            (Self::Download, true) => &DOWN_LARGE,
            (Self::Upload, true) => &UP_LARGE,
            (Self::Latency, _) => &[],
        }
    }
}

struct Budget {
    requests: u32,
    total_bytes: u64,
    max_bytes: u64,
    reserved: u64,
    retried: [bool; 3],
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
    transfer: impl FnMut(Phase, u32) -> Result<Sample, Failure>,
    mut progress: impl FnMut(Phase, u8),
) -> Result<Report, Failure> {
    measure_live(large, transfer, |event| {
        if let Event::Progress(stage, pct) = event {
            progress(stage, pct)
        }
    })
}
/// Execute one explicit user request, with at most one reconnect per phase.
/// Charge the full requested amount before each attempt so even a failed POST
/// cannot exceed the selected payload ceiling. Discard its incomplete sample.
pub fn measure_live(
    large: bool,
    mut transfer: impl FnMut(Phase, u32) -> Result<Sample, Failure>,
    notify: impl FnMut(Event),
) -> Result<Report, Failure> {
    measure_streamed(large, |phase, bytes, _| transfer(phase, bytes), notify)
}

type Transfer<'a> = dyn FnMut(Phase, u32, &mut dyn FnMut(u32)) -> Result<Sample, Failure> + 'a;

/// The transfer reports cumulative bytes for this attempt only. Rates are
/// computed from a validated, complete response, never from a partial send.
pub fn measure_streamed(
    large: bool,
    mut transfer: impl FnMut(Phase, u32, &mut dyn FnMut(u32)) -> Result<Sample, Failure>,
    mut notify: impl FnMut(Event),
) -> Result<Report, Failure> {
    let mut state = Budget {
        requests: 0,
        retried: [false; 3],
        reserved: 0,
        total_bytes: 0,
        max_bytes: if large {
            MAX_BYTES_LARGE
        } else {
            MAX_BYTES_NORMAL
        },
        last_pct: 0,
    };

    // One uncounted warm-up GET to prime the connection before timing latency.
    run_request(&mut state, Phase::Latency, 0, 2, &mut transfer, &mut notify)?;

    let mut lat_us = [0u64; LATENCY_SAMPLES];
    for (i, slot) in lat_us.iter_mut().enumerate() {
        let pct = (4 + i * 2) as u8;
        *slot = run_request(
            &mut state,
            Phase::Latency,
            0,
            pct,
            &mut transfer,
            &mut notify,
        )?
        .elapsed_us;
    }
    let (latency_ms, jitter_ms, baseline_us) = latency_stats_ms(&lat_us)?;

    notify(Event::Latency(latency_ms, jitter_ms));
    let max_dir_us = if large {
        MAX_DIR_TIME_LARGE_US
    } else {
        MAX_DIR_TIME_NORMAL_US
    };
    let down_spec = DirSpec {
        phase: Phase::Download,
        plan: Phase::Download.plan(large),
        max_transfer: MAX_DOWN_TRANSFER,
        max_dir_us,
        base_pct: 12,
        span_pct: 43,
    };
    let up_spec = DirSpec {
        phase: Phase::Upload,
        plan: Phase::Upload.plan(large),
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
        &mut notify,
    )?;
    let up_mbps = run_direction(
        &mut state,
        &up_spec,
        baseline_us,
        &mut transfer,
        &mut notify,
    )?;
    let report = Report {
        down_mbps,
        up_mbps,
        latency_ms,
        jitter_ms,
        bytes: state.total_bytes,
    };
    if !report.plausible() {
        return Err(Failure::Invalid);
    }
    notify(Event::Progress(Phase::Upload, 100));
    Ok(report)
}

impl Budget {
    fn available(&self, phase: Phase) -> u64 {
        // Preserve room for measuring the upload even after a late download stall.
        let reserve = if phase == Phase::Download {
            1_000_000
        } else {
            0
        };
        self.max_bytes
            .saturating_sub(self.reserved)
            .saturating_sub(reserve)
    }
}
fn emit_progress(progress: &mut impl FnMut(Event), last: &mut u8, phase: Phase, pct: u8) {
    if pct > *last && pct < 100 {
        *last = pct;
        progress(Event::Progress(phase, pct));
    }
}
fn run_request(
    state: &mut Budget,
    phase: Phase,
    requested: u32,
    step_end: u8,
    transfer: &mut Transfer<'_>,
    notify: &mut impl FnMut(Event),
) -> Result<Sample, Failure> {
    let mut target = requested;
    let start = state.last_pct;
    loop {
        let bytes = target.min(state.available(phase) as u32);
        if state.requests >= MAX_REQUESTS || (requested > 0 && bytes < MIN_RECOVERY_BYTES) {
            return Err(Failure::Limit);
        }
        state.requests += 1;
        state.reserved += u64::from(bytes);
        notify(Event::Started(phase, bytes));
        let mut transferred = 0;
        let sample = match transfer(phase, bytes, &mut |count| {
            if count <= transferred || count > bytes {
                return;
            }
            transferred = count;
            notify(Event::Bytes(phase, count));
            // Hold the final point for response validation. Reuse the same
            // interval on retry, ignoring progress below the high-water mark.
            let span = step_end - start;
            let fraction = (u64::from(count) * u64::from(span) / u64::from(bytes)) as u8;
            emit_progress(
                notify,
                &mut state.last_pct,
                phase,
                start + fraction.min(span - 1),
            );
        }) {
            Err(error @ (Failure::TimedOut | Failure::Connection))
                if !state.retried[phase as usize]
                    && state.retried.iter().filter(|v| **v).count() < 2
                    && (requested == 0
                        || state.available(phase) >= u64::from(MIN_RECOVERY_BYTES))
                    && state.requests < MAX_REQUESTS =>
            {
                // A slow uplink can fill the local buffer and time out while
                // waiting for the server to acknowledge it. Probe a smaller
                // payload on the new connection, charging both attempts.
                if error == Failure::TimedOut && bytes > 0 {
                    target = (bytes / 4).max(MIN_RECOVERY_BYTES);
                }
                state.retried[phase as usize] = true;
                notify(Event::Retry(phase));
                continue;
            }
            result => result?,
        };
        if sample.elapsed_us == 0 || sample.bytes != bytes {
            return Err(Failure::Invalid);
        }
        state.total_bytes += u64::from(bytes);
        emit_progress(notify, &mut state.last_pct, phase, step_end);
        return Ok(sample);
    }
}
fn latency_stats_ms(samples: &[u64; LATENCY_SAMPLES]) -> Result<(f64, f64, f64), Failure> {
    let mut sorted = *samples;
    sorted.sort_unstable();
    let median_us = sorted[LATENCY_SAMPLES / 2] as f64;
    let adj_sum: f64 = samples.windows(2).map(|w| w[0].abs_diff(w[1]) as f64).sum();
    let latency_ms = median_us / 1000.0;
    let jitter_ms = adj_sum / ((LATENCY_SAMPLES - 1) as f64 * 1000.0);
    // Use the shortest warm round trip to reduce the effect of queueing.
    let baseline_us = sorted[0] as f64;
    if !(latency_ms.is_finite() && latency_ms > 0.0 && jitter_ms.is_finite() && jitter_ms >= 0.0) {
        return Err(Failure::Invalid);
    }
    Ok((latency_ms, jitter_ms, baseline_us))
}

fn sample_mbps(sample: Sample, baseline_us: f64) -> Result<f64, Failure> {
    let raw_us = sample.elapsed_us as f64;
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
    // Lower order statistic at p90 over the larger transfers rejects a single peak.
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
    transfer: &mut Transfer<'_>,
    progress: &mut impl FnMut(Event),
) -> Result<f64, Failure> {
    let mut results = Vec::with_capacity(spec.plan.len());
    let mut dir_elapsed_us = 0u64;
    for (i, &size) in spec.plan.iter().enumerate() {
        if size == 0 || size > spec.max_transfer {
            return Err(Failure::Invalid);
        }
        if state.available(spec.phase) < 100_000 && !results.is_empty() {
            break;
        }
        let pct = spec.base_pct + (((i + 1) * usize::from(spec.span_pct)) / spec.plan.len()) as u8;
        let sample = run_request(state, spec.phase, size, pct, transfer, progress)?;
        let mbps = sample_mbps(sample, baseline_us)?;
        results.push((sample.bytes, mbps));
        progress(Event::Rate(spec.phase, mbps));
        dir_elapsed_us = dir_elapsed_us.saturating_add(sample.elapsed_us);
        // Estimate the next request from this measured rate. A small sample on
        // a slow link can fit while the next step alone exceeds the time left.
        let exceeds_budget = spec.plan.get(i + 1).is_some_and(|&next| {
            let next_bytes = u64::from(next).min(state.available(spec.phase));
            baseline_us + next_bytes as f64 * 8. / mbps
                > spec.max_dir_us.saturating_sub(dir_elapsed_us) as f64
        });
        if sample.elapsed_us >= SLOW_SAMPLE_US
            || dir_elapsed_us >= spec.max_dir_us
            || exceeds_budget
            || (results.len() >= 2 && mbps < SLOW_MBPS)
        {
            break;
        }
    }
    let rate = robust_high_mbps(&results)?;
    emit_progress(
        progress,
        &mut state.last_pct,
        spec.phase,
        spec.base_pct + spec.span_pct,
    );
    Ok(rate)
}

/// Only derived rates, traffic count and a local timestamp can cross the helper
/// boundary or be persisted. No payload, host name, IP, routes or identifiers.
/// Up to 32 KiB of in-memory records, including miniature per-transfer graphs.
/// Keep the existing atomic local JSON snapshot format for upgrades.
pub const HISTORY_LIMIT: usize = 512;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct Trace(pub [[u8; 8]; 2]);
impl Trace {
    /// Shared scale for both directions. Zero is reserved for an absent sample.
    pub fn from_samples(series: [&[f64]; 2]) -> Self {
        let scale = series
            .iter()
            .flat_map(|s| s.iter().take(8))
            .copied()
            .filter(|v| v.is_finite())
            .fold(0., f64::max);
        if scale <= 0. {
            return Self::default();
        }
        let mut out = Self::default();
        for (row, values) in out.0.iter_mut().zip(series) {
            for (dst, &v) in row.iter_mut().zip(values) {
                if v <= 0. || !v.is_finite() {
                    break;
                }
                *dst = ((v / scale * 255.).round() as u8).max(1);
            }
        }
        out
    }
    fn empty(&self) -> bool {
        *self == Self::default()
    }
}
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Reading {
    #[serde(default, skip_serializing_if = "Trace::empty")]
    pub trace: Trace,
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
    Retry(Phase),
    Started(Phase, u32),
    Bytes(Phase, u32),
    Latency(f64, f64),
    Rate(Phase, f64),
    Finished(Result<Report, Failure>),
}
#[derive(Default, Debug)]
pub struct Live {
    pub phase: Phase,
    pub latency: Option<(f64, f64)>,
    pub rates: [Vec<f64>; 2],
    pub retrying: bool,
    pub retries: u8,
    pub payload: u32,
    pub transferred: u32,
    pub started: Option<std::time::Instant>,
}
#[derive(Default, Debug)]
pub struct State {
    pub live: Live,
    pub history: Vec<Reading>,
    pub running: Option<(Phase, u8)>,
    pub error: Option<Failure>,
}
impl State {
    pub fn from_history(entries: Vec<Reading>, now: i64) -> Self {
        let mut history = entries;
        history.retain(|v| v.report.plausible() && v.finished > 0 && v.finished <= now);
        history.sort_by_key(|r| std::cmp::Reverse(r.finished));
        history.truncate(HISTORY_LIMIT);
        history.shrink_to_fit();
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
        self.live = Live {
            started: Some(std::time::Instant::now()),
            ..Default::default()
        };
        self.error = None;
        true
    }
    pub fn visible_rates(&self) -> [Option<f64>; 2] {
        if self.running.is_some() || self.error.is_some() {
            return self
                .live
                .rates
                .each_ref()
                .map(|series| series.last().copied());
        }
        self.history.first().map_or([None; 2], |r| {
            [Some(r.report.down_mbps), Some(r.report.up_mbps)]
        })
    }
    /// Return true only if a completed, validated result must be persisted.
    pub fn apply(&mut self, event: Event, now: i64) -> bool {
        let Some((_, last)) = self.running else {
            return false;
        };
        match event {
            Event::Retry(phase) => {
                self.live.phase = phase;
                self.live.retries = self.live.retries.saturating_add(1);
                self.live.retrying = true;
                self.live.transferred = 0;
                self.running = Some((phase, last))
            }
            Event::Started(phase, bytes) => {
                self.live.phase = phase;
                self.live.payload = bytes;
                self.live.transferred = 0;
                self.running = Some((phase, last))
            }
            Event::Bytes(phase, bytes) => {
                if self.live.phase == phase
                    && bytes <= self.live.payload
                    && bytes >= self.live.transferred
                {
                    self.live.transferred = bytes;
                }
            }
            Event::Latency(ms, jitter) => {
                if ms > 0. && ms < 1_000_000. && (0.0..1_000_000.0).contains(&jitter) {
                    self.live.latency = Some((ms, jitter))
                }
            }
            Event::Rate(phase, mbps) => {
                if phase != Phase::Latency && mbps > 0. && mbps < 1_000_000. {
                    let samples = &mut self.live.rates[usize::from(phase == Phase::Upload)];
                    if samples.len() < 8 {
                        samples.push(mbps);
                    }
                }
            }
            Event::Progress(stage, pct) if pct >= last && pct <= 100 => {
                self.live.phase = stage;
                self.live.retrying = false;
                self.running = Some((stage, pct))
            }
            Event::Progress(_, _) => {}
            Event::Finished(result) => {
                self.running = None;
                self.live.started = None;
                self.live.retrying = false;
                match result {
                    Ok(report) if report.plausible() => {
                        self.history.truncate(HISTORY_LIMIT - 1);
                        self.history.insert(
                            0,
                            Reading {
                                trace: Trace::from_samples(
                                    self.live.rates.each_ref().map(Vec::as_slice),
                                ),
                                report,
                                finished: now,
                            },
                        );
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
    fn speed_archive_loads_legacy_readings_and_limits_storage_without_mixing_traces() {
        let old = r#"[{"report":{"down_mbps":101.0,"up_mbps":45.3,"jitter_ms":0.0,"latency_ms":27.0,"bytes":600000},"finished":101}]"#;
        let mut state = State::from_history(serde_json::from_str(old).unwrap(), 102);
        assert!(state.history[0].trace.empty());
        let report = state.history[0].report;
        for i in 0..HISTORY_LIMIT + 3 {
            assert!(state.begin());
            for v in [1., 50., 100.] {
                state.apply(Event::Rate(Phase::Download, v), 0);
            }
            state.apply(Event::Rate(Phase::Upload, 0.001), 0);
            assert!(state.apply(Event::Finished(Ok(report)), 102 + i as i64));
        }
        assert_eq!(state.history.len(), HISTORY_LIMIT);
        assert_eq!(state.history.last().unwrap().finished, 105);
        assert_eq!(state.history[0].trace.0[0], [3, 128, 255, 0, 0, 0, 0, 0]);
        assert_eq!(state.history[0].trace.0[1], [1, 0, 0, 0, 0, 0, 0, 0]);
        let encoded = serde_json::to_vec(&state.history).unwrap();
        assert!(encoded.len() < crate::storage::LIMIT as usize);
        let mut restored: Vec<Reading> = serde_json::from_slice(&encoded).unwrap();
        restored.reverse();
        assert_eq!(State::from_history(restored, 10_000).history, state.history);
        assert!(state.begin());
        assert!(state.apply(Event::Finished(Ok(report)), 9999));
        assert!(state.history[0].trace.empty());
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
        assert_eq!(state.history.len(), 10);
        assert!(state.begin());
        assert!(!state.apply(Event::Finished(Err(Failure::Cancelled)), 111));
        assert_eq!(state.history[0].finished, 110);
        assert_eq!(state.error, Some(Failure::Cancelled));
        assert!(!state.apply(Event::Finished(Ok(v)), 112));
        assert_eq!(State::from_history(state.history, 108).history.len(), 8);
    }
    #[test]
    fn byte_progress_survives_retry_and_waits_for_a_valid_response() {
        let last = std::cell::Cell::new(0);
        let mut pcts = Vec::new();
        let mut observed = Vec::new();
        let mut failed = false;
        let result = measure_streamed(
            false,
            |phase, bytes, report| {
                if phase == Phase::Download {
                    if !failed {
                        report(75_000);
                        observed.push(last.get());
                        failed = true;
                        return Err(Failure::TimedOut);
                    }
                    if bytes == 32_000 {
                        report(1_000);
                        observed.push(last.get());
                        report(bytes);
                        observed.push(last.get());
                        return Err(Failure::Cancelled);
                    }
                }
                Ok(Sample {
                    bytes,
                    elapsed_us: 25_000,
                })
            },
            |event| {
                if let Event::Progress(_, pct) = event {
                    pcts.push(pct);
                    last.set(pct);
                }
                assert!(!matches!(event, Event::Rate(..)));
            },
        );
        assert_eq!(result, Err(Failure::Cancelled));
        assert_eq!(observed, [17, 17, 18]);
        assert_strict_progress(&pcts, false);
    }

    #[test]
    fn a_retried_transfer_exposes_its_actual_size_before_measuring() {
        let mut state = State::default();
        assert!(state.begin());
        let mut first = true;
        let mut attempts = Vec::new();
        let report = measure_live(
            false,
            |phase, bytes| {
                if phase == Phase::Download && first {
                    first = false;
                    return Err(Failure::TimedOut);
                }
                Ok(Sample {
                    bytes,
                    elapsed_us: sim_us(bytes, 33_000, 100.),
                })
            },
            |event| {
                state.apply(event, 1);
                if let Event::Started(Phase::Download, _) = event {
                    attempts.push((state.live.payload, state.live.retrying));
                }
            },
        )
        .unwrap();
        assert_eq!(attempts.first(), Some(&(100_000, false)));
        assert_eq!(attempts.get(1), Some(&(32_000, true)));
        assert_eq!(state.live.rates[0].len(), 6);
        assert_eq!(report.bytes, 11_632_000);
    }

    #[test]
    fn a_stalled_first_sample_retries_with_a_smaller_probe_on_slow_links() {
        for large in [false, true] {
            let mut traffic = 0u64;
            let mut retries = Vec::new();
            let report = measure_live(
                large,
                |_, bytes| {
                    traffic += u64::from(bytes);
                    let elapsed_us = sim_us(bytes, 40_000, 0.1);
                    if elapsed_us >= 7_000_000 {
                        return Err(Failure::TimedOut);
                    }
                    Ok(Sample { bytes, elapsed_us })
                },
                |event| {
                    if let Event::Retry(phase) = event {
                        retries.push(phase);
                    }
                },
            )
            .expect("a smaller probe fits in the request timeout");
            assert_eq!(retries, [Phase::Download, Phase::Upload]);
            assert!((report.down_mbps - 0.1).abs() < 0.001);
            assert!((report.up_mbps - 0.1).abs() < 0.001);
            assert!(report.bytes < traffic && traffic < 1_000_000);
        }
    }

    #[test]
    fn slow_download_reaches_the_phase_boundary_before_upload() {
        let last = std::cell::Cell::new(0);
        let mut requests = Vec::new();
        let report = measure_live(
            false,
            |phase, bytes| {
                if phase == Phase::Upload && requests.is_empty() {
                    assert_eq!(last.get(), 55);
                }
                if phase == Phase::Upload {
                    requests.push(bytes);
                }
                Ok(Sample {
                    bytes,
                    elapsed_us: sim_us(bytes, 40_000, 0.35),
                })
            },
            |event| {
                if let Event::Progress(_, pct) = event {
                    last.set(pct);
                }
            },
        )
        .unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(report.bytes, 200_000);
    }

    #[test]
    fn slow_sample_prevents_a_predictably_overlong_next_transfer() {
        let mut requests = Vec::new();
        let report = measure(
            false,
            |phase, bytes| {
                if phase == Phase::Download {
                    requests.push(bytes);
                }
                Ok(Sample {
                    bytes,
                    elapsed_us: sim_us(bytes, 50_000, 0.65),
                })
            },
            |_, _| {},
        )
        .unwrap();
        assert_eq!(requests, [100_000]);
        assert!((report.down_mbps - 0.65).abs() < 0.001);
    }

    #[test]
    fn transient_timeouts_recover_at_start_and_during_each_transfer_without_overspending() {
        for large in [false, true] {
            let steps = if large { 20 } else { 17 };
            for fail_at in 1..=steps {
                let mut requests = 0;
                let mut bytes = 0u64;
                let mut updates = vec![];
                let report = measure_live(
                    large,
                    |_, size| {
                        requests += 1;
                        bytes += u64::from(size);
                        if requests == fail_at {
                            return Err(Failure::TimedOut);
                        }
                        Ok(Sample {
                            bytes: size,
                            elapsed_us: sim_us(size, 33_000, 510.),
                        })
                    },
                    |e| updates.push(e),
                )
                .unwrap_or_else(|e| panic!("attempt {fail_at}: {e:?}"));
                assert!(requests <= MAX_REQUESTS);
                assert!(
                    bytes
                        <= if large {
                            MAX_BYTES_LARGE
                        } else {
                            MAX_BYTES_NORMAL
                        }
                );
                assert!(report.bytes <= bytes && report.plausible());
                assert_eq!(
                    updates
                        .iter()
                        .filter(|e| matches!(e, Event::Retry(_)))
                        .count(),
                    1
                );
                let progress = updates
                    .iter()
                    .filter_map(|e| {
                        if let Event::Progress(_, pct) = e {
                            Some(*pct)
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>();
                assert_strict_progress(&progress, true);
                assert!(
                    (report.up_mbps - 510.).abs() < 1.0 && (report.down_mbps - 510.).abs() < 1.0
                );
            }
        }
    }
    #[test]
    fn lost_upload_keeps_current_samples_distinct_from_the_last_success() {
        let mut state = State::default();
        assert!(state.begin());
        assert!(state.apply(
            Event::Finished(Ok(Report {
                down_mbps: 473.,
                up_mbps: 585.,
                latency_ms: 34.8,
                jitter_ms: 14.4,
                bytes: 39_500_000
            })),
            1
        ));
        assert!(state.begin());
        let mut failed = 0;
        let result = measure_live(
            true,
            |phase, bytes| {
                if phase == Phase::Upload && bytes >= 2_000_000 {
                    failed += 1;
                    return Err(Failure::TimedOut);
                }
                Ok(Sample {
                    elapsed_us: sim_us(bytes, 21_000, 140.),
                    bytes,
                })
            },
            |event| {
                state.apply(event, 2);
            },
        );
        assert_eq!(result, Err(Failure::TimedOut));
        assert_eq!(failed, 2);
        assert!(!state.apply(Event::Finished(result), 3));
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.live.phase, Phase::Upload);
        assert_eq!(state.live.latency, Some((21., 0.)));
        assert!(state.live.rates.iter().all(|series| !series.is_empty()));
        assert_ne!(state.visible_rates()[0], Some(473.));
        assert!(state.begin());
        assert_eq!(state.visible_rates(), [None; 2]);
        assert!(state.live.latency.is_none());
        assert!(state.live.rates.iter().all(Vec::is_empty));
    }
    #[test]
    fn repeats_are_bounded_and_forbidden_after_explicit_rejections() {
        for cause in [
            Failure::TimedOut,
            Failure::Cancelled,
            Failure::Invalid,
            Failure::Unavailable,
            Failure::Limit,
        ] {
            let mut attempts = 0;
            let error = measure_live(
                false,
                |_, _| {
                    attempts += 1;
                    Err(cause)
                },
                |_| {},
            );
            assert_eq!(error, Err(cause));
            assert_eq!(attempts, if cause == Failure::TimedOut { 2 } else { 1 });
        }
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
                Box::new(|_, bytes| {
                    Ok(Sample {
                        elapsed_us: 1,
                        bytes,
                    })
                }),
                Failure::Invalid,
            ),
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
