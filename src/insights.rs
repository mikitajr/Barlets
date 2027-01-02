//! Bounded, runtime-only evidence from quota snapshots. No requests, timers or account reads.
use crate::quota::{CLIENTS, Quota, Snapshot};
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

const MAX_WINDOWS: usize = 128;
const MAX_SAMPLES: usize = 8;
const FRESH: i64 = 900;
const MAX_GAP: i64 = 7200;
const RETAIN: i64 = 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    identity: u64,
    reset: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Bell(Token),
    Evidence(Token),
    ToggleForecast,
    ToggleAlerts,
}
#[derive(Clone, Copy)]
struct Sample {
    captured: i64,
    remaining: f64,
}
struct Window {
    identity: u64,
    captured: i64,
    reset: i64,
    remaining: f64,
    samples: VecDeque<Sample>,
    armed: Option<i64>,
    /// High-water deadline: a correction cannot replay an already seen period.
    highest_reset: i64,
}
#[derive(Default)]
pub struct State {
    windows: Vec<Window>,
    last_now: Option<i64>,
}

/// Notification contents deliberately carry only an allowlisted service name.
#[derive(Debug, PartialEq, Eq)]
pub struct Reset {
    pub provider: &'static str,
}
impl Reset {
    pub fn message(&self) -> String {
        crate::tr!(
            insight_reset_confirmed,
            service = crate::quota::title(self.provider)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Forecast {
    /// Recent measured consumption, in percentage points per hour.
    Pace {
        per_hour: f64,
        seconds: i64,
    },
    /// Short extrapolation only; never beyond four times the observed interval.
    Exhaustion {
        seconds: i64,
        observed: i64,
    },
    AtReset {
        remaining: f64,
        observed: i64,
    },
}
/// The left endpoint of the observation and its associated estimate share
/// the same validated profile, quota window, and sample interval.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Trend {
    pub token: Token,
    pub previous: f64,
    spent: f64,
    pub forecast: Forecast,
}

fn number(value: f64) -> String {
    let mut text = format!("{value:.1}");
    if text.ends_with(".0") {
        text.truncate(text.len() - 2);
    }
    crate::i18n::decimal(text)
}

impl Forecast {
    pub fn text(self) -> String {
        match self {
            Self::Pace { per_hour, .. } => crate::tr!(insight_pace, rate = number(per_hour)),
            Self::Exhaustion { seconds, .. } => crate::tr!(
                insight_exhaustion,
                duration = crate::quota::countdown(seconds)
            ),
            Self::AtReset { remaining, .. } => {
                crate::tr!(insight_at_reset, remaining = format!("{remaining:.0}"))
            }
        }
    }
}

impl Trend {
    pub fn evidence(self) -> String {
        let seconds = match self.forecast {
            Forecast::Pace { seconds, .. } => seconds,
            Forecast::Exhaustion { observed, .. } | Forecast::AtReset { observed, .. } => observed,
        };
        crate::tr!(
            insight_observed,
            spent = number(self.spent),
            duration = crate::quota::countdown(seconds)
        )
    }
}

fn identity(snapshot: &Snapshot, row: &Quota) -> u64 {
    // Hashes are runtime identity only; no labels, emails or profile IDs are retained.
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (
        &snapshot.provider,
        snapshot.profile_id(),
        snapshot.profile.as_ref().and_then(|p| p.hint.as_deref()),
        &row.label,
    )
        .hash(&mut hash);
    hash.finish()
}
fn valid(snapshot: &Snapshot, row: &Quota, now: i64) -> Option<(i64, f64)> {
    if !(0..=FRESH).contains(&now.saturating_sub(snapshot.captured)) || row.amount.is_some() {
        return None;
    }
    let percent = row
        .percent
        .filter(|p| p.is_finite() && (0.0..=100.0).contains(p))?;
    let reset = row.reset.filter(|&t| t > snapshot.captured && t > 0)?;
    Some((reset, percent))
}

impl State {
    pub fn token(snapshot: &Snapshot, row: &Quota, now: i64) -> Option<Token> {
        if snapshot
            .rows
            .iter()
            .filter(|q| q.label == row.label)
            .count()
            != 1
        {
            return None;
        }
        let (reset, _) = valid(snapshot, row, now)?;
        (reset > now).then(|| Token {
            identity: identity(snapshot, row),
            reset,
        })
    }

    pub fn armed(&self, snapshot: &Snapshot, row: &Quota) -> bool {
        let key = identity(snapshot, row);
        self.windows
            .iter()
            .any(|w| w.identity == key && w.armed == row.reset && w.armed.is_some())
    }

    /// Validate the stable row token against the live data, including its exact deadline.
    pub fn command(&mut self, command: Command, snapshots: &[Snapshot], now: i64) -> bool {
        let Command::Bell(token) = command else {
            return false;
        };
        let Some((snapshot, row)) = snapshots.iter().find_map(|s| {
            s.rows
                .iter()
                .find(|q| Self::token(s, q, now) == Some(token))
                .map(|q| (s, q))
        }) else {
            return false;
        };
        // Arming may precede the first background update. Establish a baseline, never a notice.
        if !self.windows.iter().any(|w| w.identity == token.identity) {
            self.insert(snapshot, row, token.reset, row.percent.unwrap());
        }
        let Some(window) = self
            .windows
            .iter_mut()
            .find(|w| w.identity == token.identity)
        else {
            return false;
        };
        window.armed = if window.armed == Some(token.reset) {
            None
        } else {
            Some(token.reset)
        };
        true
    }

    fn insert(&mut self, snapshot: &Snapshot, row: &Quota, reset: i64, remaining: f64) {
        if self.windows.len() == MAX_WINDOWS {
            let oldest = self
                .windows
                .iter()
                .enumerate()
                .min_by_key(|(_, w)| w.captured)
                .unwrap()
                .0;
            self.windows.swap_remove(oldest);
        }
        self.windows.push(Window {
            identity: identity(snapshot, row),
            captured: snapshot.captured,
            reset,
            remaining,
            samples: VecDeque::from([Sample {
                captured: snapshot.captured,
                remaining,
            }]),
            armed: None,
            highest_reset: reset,
        });
    }

    /// Call only from the existing quota update path. Repaints and manual refresh clicks
    /// are not evidence. A repeated cached capture cannot confirm anything.
    pub fn observe(&mut self, snapshots: &[Snapshot], now: i64, global_alerts: bool) -> Vec<Reset> {
        if self
            .last_now
            .is_some_and(|last| now < last.saturating_sub(60))
        {
            // A wall-clock correction invalidates comparisons with prior deadlines.
            self.windows.clear();
        }
        self.last_now = Some(now);
        self.windows
            .retain(|w| now.saturating_sub(w.captured) <= RETAIN);
        let mut notices = Vec::new();
        for snapshot in snapshots {
            let Some(&(provider, _)) = CLIENTS.iter().find(|&&(id, _)| id == snapshot.provider)
            else {
                continue;
            };
            for row in snapshot.rows.iter().take(MAX_WINDOWS) {
                // Ambiguous duplicate windows cannot establish identity.
                if snapshot
                    .rows
                    .iter()
                    .filter(|q| q.label == row.label)
                    .count()
                    != 1
                {
                    continue;
                }
                let Some((reset, remaining)) = valid(snapshot, row, now) else {
                    continue;
                };
                let id = identity(snapshot, row);
                let Some(window) = self.windows.iter_mut().find(|w| w.identity == id) else {
                    if reset > snapshot.captured {
                        self.insert(snapshot, row, reset, remaining);
                    }
                    continue;
                };
                if snapshot.captured <= window.captured {
                    continue;
                }
                let gap = snapshot.captured.saturating_sub(window.captured);
                let changed = reset != window.reset;
                let confirmed = changed
                    && reset > window.highest_reset.saturating_add(60)
                    && reset > snapshot.captured
                    && window.reset > window.captured
                    && snapshot.captured >= window.reset
                    && gap <= MAX_GAP
                    && remaining >= window.remaining + 1.0;
                let requested = global_alerts || window.armed == Some(window.reset);
                if confirmed && requested && notices.len() < MAX_WINDOWS {
                    notices.push(Reset { provider });
                }
                if changed {
                    window.samples.clear();
                    // A correction, replaced period or reset disarms the old exact deadline.
                    window.armed = None;
                } else if gap > MAX_GAP || remaining > window.remaining + 0.1 {
                    window.samples.clear();
                }
                window.highest_reset = window.highest_reset.max(reset);
                window.captured = snapshot.captured;
                window.reset = reset;
                window.remaining = remaining;
                // One sample per five minutes; repeated immediate refreshes cannot inflate evidence.
                if window
                    .samples
                    .back()
                    .is_none_or(|s| snapshot.captured - s.captured >= 300)
                {
                    if window.samples.len() == MAX_SAMPLES {
                        window.samples.pop_front();
                    }
                    window.samples.push_back(Sample {
                        captured: snapshot.captured,
                        remaining,
                    });
                }
            }
        }
        notices
    }

    pub fn forecast(&self, snapshot: &Snapshot, row: &Quota, now: i64) -> Option<Forecast> {
        self.trend(snapshot, row, now).map(|trend| trend.forecast)
    }

    pub(crate) fn trend(&self, snapshot: &Snapshot, row: &Quota, now: i64) -> Option<Trend> {
        let token = Self::token(snapshot, row, now)?;
        let remaining = row.percent.filter(|p| *p > 0.)?;
        let reset = token.reset;
        let window = self.windows.iter().find(|w| w.identity == token.identity)?;
        if window.reset != reset || window.captured != snapshot.captured || window.samples.len() < 3
        {
            return None;
        }
        let first = window.samples.front()?;
        let last = window.samples.back()?;
        let span = last.captured.saturating_sub(first.captured);
        let drop = first.remaining - last.remaining;
        if span < 1800 || drop < 2.0 || snapshot.captured - last.captured > 300 {
            return None;
        }
        // Two separate declines prevent a single burst plus idle samples from looking steady.
        let declines = window
            .samples
            .iter()
            .zip(window.samples.iter().skip(1))
            .filter(|(a, b)| a.remaining - b.remaining >= 0.5)
            .count();
        if declines < 2 {
            return None;
        }
        let measured = |forecast| {
            Some(Trend {
                token,
                previous: first.remaining,
                spent: drop,
                forecast,
            })
        };
        let rate = drop / span as f64;
        let horizon = (span as f64 * 4.0).min(86_400.0);
        let until_reset = reset.saturating_sub(snapshot.captured) as f64;
        let until_empty = remaining / rate;
        if until_empty <= horizon && until_empty < until_reset {
            // The rate is measured at capture, but the card can remain open
            // until the next refresh. Never count from a moving time origin.
            let left = until_empty - now.saturating_sub(snapshot.captured) as f64;
            if left > 0. {
                // Keep coarse estimates for long ranges. Near zero or reset,
                // preserve the order of the two deadlines.
                let rounded = (left / 300.).ceil() as i64 * 300;
                let seconds = if left < 300. || rounded >= reset.saturating_sub(now) {
                    left.ceil() as i64
                } else {
                    rounded
                };
                return measured(Forecast::Exhaustion {
                    seconds,
                    observed: span,
                });
            }
            // A projection alone is never confirmation that the quota ran out.
        } else if until_reset <= horizon {
            return measured(Forecast::AtReset {
                remaining: (remaining - rate * until_reset).clamp(0.0, 100.0),
                observed: span,
            });
        }
        measured(Forecast::Pace {
            per_hour: rate * 3600.0,
            seconds: span,
        })
    }
}

#[cfg(test)]
mod tests;
