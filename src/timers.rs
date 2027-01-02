//! Local time tools. Durations use a suspend-aware monotonic clock while this
//! process lives; UTC deadlines allow a running countdown to survive a restart.
//! Alarms are local calendar appointments, never 24-hour duration timers.
mod entry;
use chrono::{Datelike, Days, Local, LocalResult, NaiveDate, Offset, TimeZone};
pub use entry::{Entry, Field};
use serde::{Deserialize, Serialize};

const SECOND: u64 = 1_000;
pub const MAX_COUNTDOWN_SECS: u32 = 99 * 3_600 + 59 * 60 + 59;
pub const GRACE_MS: i64 = 5 * 60 * 1_000;
pub const MAX_LAPS: usize = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tab {
    #[default]
    Countdown,
    Stopwatch,
    Alarm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Tab(Tab),
    /// Presets select a duration. A stopped countdown stays stopped.
    SetCountdown(u32),
    /// A time field represents the displayed (rounded) remaining seconds.
    EditCountdown(u32),
    AdjustCountdown(i32),
    CountdownToggle,
    CountdownReset,
    StopwatchToggle,
    StopwatchReset,
    Lap,
    SetAlarm(u8, u8),
    AlarmHour(i8),
    AlarmMinute(i8),
    AlarmRepeat,
    AlarmToggle,
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    Countdown,
    Alarm,
    MissedCountdown,
    MissedAlarm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    pub utc_ms: i64,
    pub steady_ms: u64,
}
impl Clock {
    pub fn now() -> Self {
        Self {
            utc_ms: chrono::Utc::now().timestamp_millis(),
            // GetTickCount64 includes time in sleep/hibernation. Its value has
            // no wall-clock meaning and is never persisted as a deadline.
            steady_ms: unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() },
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Countdown {
    pub duration_ms: u64,
    pub remaining_ms: u64,
    pub deadline_utc_ms: Option<i64>,
    pub finished: bool,
    #[serde(skip)]
    deadline_steady_ms: Option<u64>,
}
impl Default for Countdown {
    fn default() -> Self {
        Self {
            duration_ms: 5 * 60 * SECOND,
            remaining_ms: 5 * 60 * SECOND,
            deadline_utc_ms: None,
            deadline_steady_ms: None,
            finished: false,
        }
    }
}
impl Countdown {
    pub fn running(&self) -> bool {
        self.deadline_utc_ms.is_some()
    }
    pub fn remaining(&self, clock: Clock) -> u64 {
        match self.deadline_steady_ms {
            Some(deadline) => deadline.saturating_sub(clock.steady_ms),
            None => self.remaining_ms,
        }
    }
    fn set(&mut self, secs: u32, clock: Clock) {
        let duration = u64::from(secs.clamp(1, MAX_COUNTDOWN_SECS)) * SECOND;
        self.duration_ms = duration;
        self.remaining_ms = duration;
        self.finished = false;
        if self.running() {
            self.start(clock);
        }
    }
    fn start(&mut self, clock: Clock) {
        self.finished = false;
        self.deadline_utc_ms = Some(clock.utc_ms.saturating_add(self.remaining_ms as i64));
        self.deadline_steady_ms = Some(clock.steady_ms.saturating_add(self.remaining_ms));
    }
    fn stop(&mut self, clock: Clock) {
        self.remaining_ms = self.remaining(clock);
        self.deadline_steady_ms = None;
        self.deadline_utc_ms = None;
    }
    fn advance(&mut self, clock: Clock) -> Option<Notice> {
        let deadline = self.deadline_steady_ms?;
        if clock.steady_ms < deadline {
            return None;
        }
        let late = clock.steady_ms.saturating_sub(deadline);
        self.stop(clock);
        self.finished = true;
        Some(if late <= GRACE_MS as u64 {
            Notice::Countdown
        } else {
            Notice::MissedCountdown
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Stopwatch {
    pub elapsed_ms: u64,
    pub started_utc_ms: Option<i64>,
    /// Cumulative times, oldest first; bounded to avoid unbounded UI/storage.
    pub laps: Vec<u64>,
    #[serde(skip)]
    started_steady_ms: Option<u64>,
}
impl Stopwatch {
    pub fn running(&self) -> bool {
        self.started_utc_ms.is_some()
    }
    pub fn elapsed(&self, clock: Clock) -> u64 {
        self.elapsed_ms.saturating_add(
            self.started_steady_ms
                .map_or(0, |start| clock.steady_ms.saturating_sub(start)),
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Alarm {
    pub hour: u8,
    pub minute: u8,
    pub repeat: bool,
    pub enabled: bool,
    pub next_utc_ms: Option<i64>,
    /// A calendar day can ring only once, including a repeated DST hour.
    pub last_local_day: Option<i32>,
    scheduled_local_day: Option<i32>,
    reference_offset: i32,
}
impl Default for Alarm {
    fn default() -> Self {
        Self {
            hour: 8,
            minute: 0,
            repeat: false,
            enabled: false,
            next_utc_ms: None,
            last_local_day: None,
            scheduled_local_day: None,
            reference_offset: 0,
        }
    }
}

/// Pick a single occurrence of a local wall time. During a repeated hour the
/// earliest still-future occurrence wins. A skipped hour rolls to the first
/// valid minute on that same date, rather than silently losing the alarm.
fn local_occurrence<Tz: TimeZone>(
    zone: &Tz,
    date: NaiveDate,
    hour: u8,
    minute: u8,
    after: i64,
) -> Option<i64> {
    let target = date.and_hms_opt(u32::from(hour), u32::from(minute), 0)?;
    for delta in 0..=180 {
        let local = target.checked_add_signed(chrono::Duration::minutes(delta))?;
        if local.date() != date {
            return None;
        }
        let mut candidates = match zone.from_local_datetime(&local) {
            LocalResult::Single(t) => [Some(t.timestamp_millis()), None],
            LocalResult::Ambiguous(a, b) => {
                [Some(a.timestamp_millis()), Some(b.timestamp_millis())]
            }
            LocalResult::None => continue,
        };
        candidates.sort_unstable();
        // A valid but past target must not be shifted to a later minute.
        return candidates.into_iter().flatten().find(|&t| t > after);
    }
    None
}

pub fn next_alarm<Tz: TimeZone>(
    zone: &Tz,
    now_ms: i64,
    hour: u8,
    minute: u8,
    last_day: Option<i32>,
) -> Option<i64> {
    let start = zone.timestamp_millis_opt(now_ms).single()?.date_naive();
    for delta in 0..=370 {
        let date = start.checked_add_days(Days::new(delta))?;
        if last_day.is_some_and(|last| date.num_days_from_ce() <= last) {
            continue;
        }
        if let Some(at) = local_occurrence(zone, date, hour, minute, now_ms) {
            return Some(at);
        }
    }
    None
}

impl Alarm {
    fn schedule(&mut self, clock: Clock) {
        self.schedule_in(&Local, clock);
    }
    fn schedule_in<Tz: TimeZone>(&mut self, zone: &Tz, clock: Clock) {
        self.next_utc_ms = if self.enabled {
            next_alarm(
                zone,
                clock.utc_ms,
                self.hour,
                self.minute,
                self.last_local_day,
            )
        } else {
            None
        };
        self.scheduled_local_day = self
            .next_utc_ms
            .and_then(|at| zone.timestamp_millis_opt(at).single())
            .map(|t| t.date_naive().num_days_from_ce());
        self.reference_offset = zone_offset(zone, clock.utc_ms);
    }
    fn advance(&mut self, clock: Clock) -> Option<Notice> {
        self.advance_in(&Local, clock)
    }
    fn advance_in<Tz: TimeZone>(&mut self, zone: &Tz, clock: Clock) -> Option<Notice> {
        if !self.enabled {
            return None;
        }
        let offset = zone_offset(zone, clock.utc_ms);
        if self.reference_offset != offset {
            // Reinterpret the *same appointment date* in the new local zone
            // before deciding it is due. Otherwise a backward zone change at
            // the old deadline could ring an hour early.
            if let Some(at) = self
                .scheduled_local_day
                .and_then(NaiveDate::from_num_days_from_ce_opt)
                .and_then(|date| local_occurrence(zone, date, self.hour, self.minute, i64::MIN))
            {
                self.next_utc_ms = Some(at);
            }
            self.reference_offset = offset;
        }
        let at = self.next_utc_ms?;
        if at > clock.utc_ms {
            return None;
        }
        self.last_local_day = self.scheduled_local_day.or_else(|| {
            zone.timestamp_millis_opt(at)
                .single()
                .map(|date| date.date_naive().num_days_from_ce())
        });
        self.enabled = self.repeat;
        self.schedule_in(zone, clock);
        Some(if clock.utc_ms.saturating_sub(at) <= GRACE_MS {
            Notice::Alarm
        } else {
            Notice::MissedAlarm
        })
    }
}
fn zone_offset<Tz: TimeZone>(zone: &Tz, utc_ms: i64) -> i32 {
    zone.timestamp_millis_opt(utc_ms)
        .single()
        .map_or(0, |t| t.offset().fix().local_minus_utc())
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct State {
    pub tab: Tab,
    pub countdown: Countdown,
    pub stopwatch: Stopwatch,
    pub alarm: Alarm,
    #[serde(skip)]
    pub notice: Option<Notice>,
    #[serde(skip)]
    pub save_failed: bool,
}
impl State {
    /// Restore once per process. Long-expired operations become a quiet missed
    /// status. They are consumed and saved, never repeatedly announced.
    pub fn restore(mut self, clock: Clock) -> (Self, Vec<Notice>) {
        let max = u64::from(MAX_COUNTDOWN_SECS) * SECOND;
        self.countdown.duration_ms = self.countdown.duration_ms.clamp(SECOND, max);
        self.countdown.remaining_ms = self.countdown.remaining_ms.min(max);
        if let Some(deadline) = self.countdown.deadline_utc_ms {
            let remaining = deadline.saturating_sub(clock.utc_ms).max(0) as u64;
            // Malformed or far-future files cannot create a centuries-long timer.
            let remaining = remaining.min(max);
            self.countdown.remaining_ms = remaining;
            self.countdown.deadline_steady_ms = Some(clock.steady_ms.saturating_add(remaining));
            if deadline < clock.utc_ms {
                self.countdown.deadline_steady_ms = Some(clock.steady_ms);
                self.countdown.stop(clock);
                self.countdown.finished = true;
                self.notice = Some(if clock.utc_ms.saturating_sub(deadline) <= GRACE_MS {
                    Notice::Countdown
                } else {
                    Notice::MissedCountdown
                });
            }
        }
        self.stopwatch.laps.truncate(MAX_LAPS);
        let max_elapsed = self.stopwatch.elapsed_ms.saturating_add(
            self.stopwatch
                .started_utc_ms
                .map_or(0, |start| clock.utc_ms.saturating_sub(start).max(0) as u64),
        );
        self.stopwatch.laps.retain(|&lap| lap <= max_elapsed);
        self.stopwatch.laps.sort_unstable();
        if let Some(start) = self.stopwatch.started_utc_ms {
            self.stopwatch.elapsed_ms = self
                .stopwatch
                .elapsed_ms
                .saturating_add(clock.utc_ms.saturating_sub(start).max(0) as u64);
            self.stopwatch.started_utc_ms = Some(clock.utc_ms);
            self.stopwatch.started_steady_ms = Some(clock.steady_ms);
        }
        self.alarm.hour = self.alarm.hour.min(23);
        self.alarm.minute = self.alarm.minute.min(59);
        if self.alarm.enabled && self.alarm.next_utc_ms.is_none() {
            self.alarm.schedule(clock);
        }
        let mut notices: Vec<_> = self.notice.into_iter().collect();
        notices.extend(self.advance(clock));
        (self, notices)
    }

    pub fn advance(&mut self, clock: Clock) -> Vec<Notice> {
        let mut events = Vec::new();
        if let Some(event) = self.countdown.advance(clock) {
            events.push(event);
        }
        if let Some(event) = self.alarm.advance(clock) {
            events.push(event);
        }
        if let Some(&event) = events.last() {
            self.notice = Some(event);
        }
        events
    }

    pub fn command(&mut self, command: Command, clock: Clock) -> Vec<Notice> {
        let events = self.advance(clock);
        match command {
            Command::Tab(tab) => self.tab = tab,
            Command::SetCountdown(secs) => self.countdown.set(secs, clock),
            Command::EditCountdown(secs) => {
                if !self.countdown.running()
                    && self.countdown.remaining_ms.div_ceil(SECOND) != u64::from(secs)
                {
                    self.countdown.set(secs, clock);
                }
            }
            Command::AdjustCountdown(secs) => {
                let base = if self.countdown.running() {
                    self.countdown.remaining(clock).div_ceil(SECOND)
                } else {
                    self.countdown.remaining_ms.div_ceil(SECOND)
                };
                let seconds =
                    (base as i64 + i64::from(secs)).clamp(1, i64::from(MAX_COUNTDOWN_SECS));
                // Wheel changes the remaining time without changing pause state.
                self.countdown.set(seconds as u32, clock);
            }
            Command::CountdownToggle => {
                if self.countdown.running() {
                    self.countdown.stop(clock);
                } else {
                    if self.countdown.remaining_ms == 0 {
                        self.countdown.remaining_ms = self.countdown.duration_ms;
                    }
                    self.countdown.start(clock);
                    self.notice = None;
                }
            }
            Command::CountdownReset => {
                self.countdown.stop(clock);
                self.countdown.remaining_ms = self.countdown.duration_ms;
                self.countdown.finished = false;
                self.notice = None;
            }
            Command::StopwatchToggle => {
                if self.stopwatch.running() {
                    self.stopwatch.elapsed_ms = self.stopwatch.elapsed(clock);
                    self.stopwatch.started_steady_ms = None;
                    self.stopwatch.started_utc_ms = None;
                } else {
                    self.stopwatch.started_steady_ms = Some(clock.steady_ms);
                    self.stopwatch.started_utc_ms = Some(clock.utc_ms);
                }
            }
            Command::StopwatchReset => self.stopwatch = Stopwatch::default(),
            Command::Lap => {
                if self.stopwatch.running() && self.stopwatch.laps.len() < MAX_LAPS {
                    self.stopwatch.laps.push(self.stopwatch.elapsed(clock));
                }
            }
            Command::SetAlarm(hour, minute) => {
                if hour < 24 && minute < 60 {
                    self.alarm.hour = hour;
                    self.alarm.minute = minute;
                    self.alarm.schedule(clock);
                }
            }
            Command::AlarmHour(delta) => {
                self.alarm.hour =
                    (i16::from(self.alarm.hour) + i16::from(delta)).rem_euclid(24) as u8;
                self.alarm.schedule(clock);
            }
            Command::AlarmMinute(delta) => {
                // Minute adjustment carries into the hour, including midnight.
                let mins = (i16::from(self.alarm.hour) * 60
                    + i16::from(self.alarm.minute)
                    + i16::from(delta))
                .rem_euclid(24 * 60);
                self.alarm.hour = (mins / 60) as u8;
                self.alarm.minute = (mins % 60) as u8;
                self.alarm.schedule(clock);
            }
            Command::AlarmRepeat => self.alarm.repeat = !self.alarm.repeat,
            Command::AlarmToggle => {
                self.alarm.enabled = !self.alarm.enabled;
                // A deliberate re-arm may choose a second occurrence today.
                self.alarm.last_local_day = None;
                self.alarm.schedule(clock);
                self.notice = None;
            }
            Command::Dismiss => self.notice = None,
        }
        events
    }

    /// Nearest meaningful wake. Visual refreshes belong to visible paint only.
    /// The stopwatch needs no wake at all while its card is closed.
    pub fn next_wake_ms(&self, clock: Clock) -> Option<u32> {
        let countdown = self
            .countdown
            .deadline_steady_ms
            .map(|at| at.saturating_sub(clock.steady_ms));
        let alarm = self
            .alarm
            .enabled
            .then_some(self.alarm.next_utc_ms)
            .flatten()
            .map(|at| at.saturating_sub(clock.utc_ms).max(0) as u64);
        countdown
            .into_iter()
            .chain(alarm)
            .min()
            .map(|ms| ms.clamp(1, u64::from(u32::MAX - 1)) as u32)
    }

    /// Snapshot at a command/deadline/clock-change boundary, never each frame.
    pub fn snapshot(&self, clock: Clock) -> Self {
        let mut snapshot = self.clone();
        if self.countdown.running() {
            snapshot.countdown.remaining_ms = self.countdown.remaining(clock);
            snapshot.countdown.deadline_utc_ms = Some(
                clock
                    .utc_ms
                    .saturating_add(snapshot.countdown.remaining_ms as i64),
            );
        }
        if self.stopwatch.running() {
            snapshot.stopwatch.elapsed_ms = self.stopwatch.elapsed(clock);
            snapshot.stopwatch.started_utc_ms = Some(clock.utc_ms);
        }
        snapshot
    }
}

/// Count up in completed seconds. A countdown uses ceiling instead so it
/// reaches zero precisely when its notification fires.
pub fn elapsed_label(ms: u64) -> String {
    duration(ms - ms % SECOND, false)
}

pub fn duration(ms: u64, hundredths: bool) -> String {
    let secs = if hundredths {
        ms / SECOND
    } else {
        ms.div_ceil(SECOND)
    };
    let base = if secs >= 3_600 {
        format!("{}:{:02}:{:02}", secs / 3_600, secs / 60 % 60, secs % 60)
    } else {
        format!("{:02}:{:02}", secs / 60, secs % 60)
    };
    if hundredths {
        format!("{base}.{:02}", ms / 10 % 100)
    } else {
        base
    }
}

pub fn load() -> State {
    let read = || -> Option<State> {
        let path = crate::storage::folder().ok()?.join("timers.json");
        let bytes = crate::storage::bounded(std::fs::File::open(path).ok()?).ok()?;
        serde_json::from_slice(&bytes).ok()
    };
    read().unwrap_or_default()
}
pub fn save(state: &State, clock: Clock) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(&state.snapshot(clock))?;
    crate::storage::write_atomic(&crate::storage::folder()?.join("timers.json"), &bytes)
}

#[cfg(test)]
mod tests;
