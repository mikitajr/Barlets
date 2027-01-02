use super::*;
use chrono::{FixedOffset, NaiveDateTime, Utc};

fn clock(utc_ms: i64, steady_ms: u64) -> Clock {
    Clock { utc_ms, steady_ms }
}
fn utc(text: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(text)
        .unwrap()
        .timestamp_millis()
}
fn persisted(state: &State, at: Clock) -> State {
    serde_json::from_slice(&serde_json::to_vec(&state.snapshot(at)).unwrap()).unwrap()
}

#[test]
fn idle_and_a_running_hidden_stopwatch_have_no_deadline_timer() {
    let mut state = State::default();
    assert_eq!(state.next_wake_ms(clock(1_000, 100)), None);
    state.command(Command::StopwatchToggle, clock(1_000, 100));
    assert_eq!(state.next_wake_ms(clock(2_000, 1_100)), None);
}

#[test]
fn countdown_ignores_both_directions_of_a_wall_clock_jump() {
    let mut state = State::default();
    state.command(Command::SetCountdown(60), clock(50_000, 1_000));
    state.command(Command::CountdownToggle, clock(50_000, 1_000));
    assert_eq!(state.countdown.remaining(clock(5_000_000, 11_000)), 50_000);
    assert_eq!(state.countdown.remaining(clock(-5_000_000, 11_000)), 50_000);
    assert_eq!(state.next_wake_ms(clock(-5_000_000, 11_000)), Some(50_000));
    assert!(state.advance(clock(5_000_000, 60_999)).is_empty());
    assert_eq!(
        state.advance(clock(-5_000_000, 61_000)),
        [Notice::Countdown]
    );
    assert!(!state.countdown.running());
    assert!(state.advance(clock(5_000_000, 100_000)).is_empty());
}

#[test]
fn confirming_unmodified_time_on_pause_does_not_change_reset_or_round_up() {
    let mut state = State::default();
    let start = clock(1_000, 1_000);
    state.command(Command::SetCountdown(900), start);
    state.command(Command::CountdownToggle, start);
    let at = clock(601_042, 601_042);
    state.command(Command::CountdownToggle, at);
    let saved = state.countdown.clone();
    assert_eq!(saved.remaining_ms, 299_958);
    let draft = Entry::from_state(&state, at).unwrap();
    state.command(draft.command().unwrap(), at);
    assert_eq!(state.countdown, saved);
    state.command(Command::CountdownReset, at);
    assert_eq!(state.countdown.remaining_ms, 900_000);
    // Deliberately choosing a preset still replaces the original duration.
    state.command(Command::SetCountdown(300), at);
    assert_eq!(state.countdown.duration_ms, 300_000);
}

#[test]
fn pause_resume_reset_and_precise_adjustment_preserve_intent() {
    let mut state = State::default();
    state.command(Command::SetCountdown(60), clock(0, 0));
    state.command(Command::CountdownToggle, clock(0, 0));
    state.command(Command::CountdownToggle, clock(10_250, 10_250));
    assert_eq!(state.countdown.remaining(clock(900_000, 900_000)), 49_750);
    state.command(Command::AdjustCountdown(1), clock(900_000, 900_000));
    assert!(!state.countdown.running());
    assert_eq!(state.countdown.remaining_ms, 51_000);
    state.command(Command::CountdownToggle, clock(900_000, 900_000));
    assert_eq!(state.countdown.remaining(clock(901_000, 901_000)), 50_000);
    state.command(Command::CountdownReset, clock(901_000, 901_000));
    assert!(!state.countdown.running());
    assert_eq!(state.countdown.remaining_ms, 51_000);
    state.command(Command::AdjustCountdown(i32::MIN), clock(0, 0));
    assert_eq!(state.countdown.remaining_ms, 1_000);
    state.command(Command::AdjustCountdown(i32::MAX), clock(0, 0));
    assert_eq!(
        state.countdown.duration_ms,
        u64::from(MAX_COUNTDOWN_SECS) * 1_000
    );
}

#[test]
fn a_suspend_boundary_announces_once_and_old_expiry_is_quietly_missed() {
    for (late, expected) in [
        (0, Notice::Countdown),
        (GRACE_MS, Notice::Countdown),
        (GRACE_MS + 1, Notice::MissedCountdown),
    ] {
        let mut state = State::default();
        state.command(Command::SetCountdown(1), clock(0, 100));
        state.command(Command::CountdownToggle, clock(0, 100));
        let woke = clock(1_000 + late, (1_100 + late) as u64);
        assert_eq!(state.advance(woke), [expected]);
        assert!(state.advance(woke).is_empty());
        assert_eq!(state.next_wake_ms(woke), None);
    }
}

#[test]
fn restart_restores_remaining_time_and_consumes_late_countdowns() {
    let mut state = State::default();
    state.command(Command::SetCountdown(60), clock(100_000, 5_000));
    state.command(Command::CountdownToggle, clock(100_000, 5_000));
    let disk = persisted(&state, clock(110_000, 15_000));
    let (restored, notices) = disk.clone().restore(clock(130_000, 100));
    assert!(notices.is_empty());
    assert_eq!(restored.countdown.remaining(clock(130_000, 100)), 30_000);
    for (late, expected) in [
        (0, Notice::Countdown),
        (100, Notice::Countdown),
        (GRACE_MS + 1, Notice::MissedCountdown),
    ] {
        let at = clock(160_000 + late, 100);
        let (restored, notices) = disk.clone().restore(at);
        assert_eq!(notices, [expected]);
        assert!(restored.countdown.finished);
        let (again, notices) = persisted(&restored, at).restore(at);
        assert!(notices.is_empty());
        assert!(!again.countdown.running());
    }
}

#[test]
fn stopwatch_laps_are_monotonic_bounded_and_survive_a_restart() {
    let mut state = State::default();
    state.command(Command::StopwatchToggle, clock(10_000, 100));
    state.command(Command::Lap, clock(999_999, 1_100));
    state.command(Command::Lap, clock(-999_999, 2_100));
    assert_eq!(state.stopwatch.laps, [1_000, 2_000]);
    let disk = persisted(&state, clock(13_000, 3_100));
    let (mut restored, events) = disk.restore(clock(18_000, 500));
    assert!(events.is_empty());
    assert_eq!(restored.stopwatch.elapsed(clock(18_000, 500)), 8_000);
    for i in 0..100 {
        restored.command(Command::Lap, clock(18_000, 600 + i));
    }
    assert_eq!(restored.stopwatch.laps.len(), MAX_LAPS);
    restored.command(Command::StopwatchToggle, clock(19_000, 1_500));
    assert_eq!(restored.stopwatch.elapsed(clock(100_000, 999_999)), 9_000);
    restored.command(Command::StopwatchReset, clock(100_000, 999_999));
    assert_eq!(restored.stopwatch, Stopwatch::default());
}

#[test]
fn snapshot_rebases_durations_after_a_clock_change() {
    let mut state = State::default();
    state.command(Command::SetCountdown(60), clock(0, 0));
    state.command(Command::CountdownToggle, clock(0, 0));
    state.command(Command::StopwatchToggle, clock(0, 0));
    let at = clock(3_600_000, 10_000);
    let (restored, _) = persisted(&state, at).restore(clock(3_605_000, 50));
    assert_eq!(restored.countdown.remaining(clock(3_605_000, 50)), 45_000);
    assert_eq!(restored.stopwatch.elapsed(clock(3_605_000, 50)), 15_000);
}

#[test]
fn one_off_and_repeat_alarms_are_consumed_before_repeated_updates() {
    for repeat in [false, true] {
        for late in [0, GRACE_MS, GRACE_MS + 1] {
            let at = utc("2027-01-02T08:00:00Z");
            let mut state = State::default();
            state.alarm.enabled = true;
            state.alarm.repeat = repeat;
            state.alarm.next_utc_ms = Some(at);
            let woke = clock(at + late, 100);
            let (mut restored, events) = persisted(&state, woke).restore(woke);
            assert_eq!(
                events,
                [if late <= GRACE_MS {
                    Notice::Alarm
                } else {
                    Notice::MissedAlarm
                }]
            );
            assert_eq!(restored.alarm.enabled, repeat);
            assert!(restored.advance(woke).is_empty());
            if repeat {
                assert!(restored.alarm.next_utc_ms.unwrap() > woke.utc_ms);
            }
            let (_, events) = persisted(&restored, woke).restore(woke);
            assert!(events.is_empty());
        }
    }
}

#[test]
fn calendar_alarms_carry_minutes_and_use_tomorrow_at_exact_target() {
    let zone = FixedOffset::east_opt(3 * 3_600).unwrap();
    let now = utc("2027-01-02T05:00:00Z");
    assert_eq!(next_alarm(&zone, now, 8, 0, None), Some(now + 86_400_000));
    assert_eq!(next_alarm(&zone, now - 1, 8, 0, None), Some(now));
    let mut state = State::default();
    state.alarm.hour = 23;
    state.alarm.minute = 59;
    state.command(Command::AlarmMinute(1), clock(now, 0));
    assert_eq!((state.alarm.hour, state.alarm.minute), (0, 0));
    state.command(Command::AlarmMinute(-1), clock(now, 0));
    assert_eq!((state.alarm.hour, state.alarm.minute), (23, 59));
    assert!(!state.alarm.enabled);
}

// Synthetic DST keeps these tests independent of the host timezone/database.
#[derive(Clone, Copy)]
struct Seasonal;
fn winter() -> FixedOffset {
    FixedOffset::east_opt(3_600).unwrap()
}
fn summer() -> FixedOffset {
    FixedOffset::east_opt(7_200).unwrap()
}
fn naive(text: &str) -> NaiveDateTime {
    chrono::DateTime::parse_from_rfc3339(text)
        .unwrap()
        .naive_utc()
}
impl TimeZone for Seasonal {
    type Offset = FixedOffset;
    fn from_offset(_: &Self::Offset) -> Self {
        Self
    }
    fn offset_from_local_date(&self, date: &NaiveDate) -> LocalResult<Self::Offset> {
        self.offset_from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
    }
    fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<Self::Offset> {
        if *local >= naive("2027-03-28T02:00:00Z") && *local < naive("2027-03-28T03:00:00Z") {
            LocalResult::None
        } else if *local >= naive("2027-10-31T02:00:00Z") && *local < naive("2027-10-31T03:00:00Z")
        {
            LocalResult::Ambiguous(summer(), winter())
        } else if *local >= naive("2027-03-28T03:00:00Z") && *local < naive("2027-10-31T02:00:00Z")
        {
            LocalResult::Single(summer())
        } else {
            LocalResult::Single(winter())
        }
    }
    fn offset_from_utc_date(&self, date: &NaiveDate) -> Self::Offset {
        self.offset_from_utc_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
    }
    fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> Self::Offset {
        if *utc >= naive("2027-03-28T01:00:00Z") && *utc < naive("2027-10-31T01:00:00Z") {
            summer()
        } else {
            winter()
        }
    }
}

#[test]
fn skipped_dst_hour_rolls_to_first_valid_minute() {
    assert_eq!(
        next_alarm(&Seasonal, utc("2027-03-28T00:00:00Z"), 2, 30, None),
        Some(utc("2027-03-28T01:00:00Z"))
    );
}

#[test]
fn repeated_dst_hour_picks_future_occurrence_and_never_rings_twice_per_day() {
    assert_eq!(
        next_alarm(&Seasonal, utc("2027-10-31T00:00:00Z"), 2, 30, None),
        Some(utc("2027-10-31T00:30:00Z"))
    );
    assert_eq!(
        next_alarm(&Seasonal, utc("2027-10-31T00:45:00Z"), 2, 30, None),
        Some(utc("2027-10-31T01:30:00Z"))
    );
    let day = Utc
        .timestamp_millis_opt(utc("2027-10-31T00:00:00Z"))
        .unwrap()
        .date_naive()
        .num_days_from_ce();
    assert_eq!(
        next_alarm(&Seasonal, utc("2027-10-31T00:45:00Z"), 2, 30, Some(day)),
        Some(utc("2027-11-01T01:30:00Z"))
    );
}

#[test]
fn corrupt_values_are_bounded_and_runtime_anchors_never_enter_json() {
    let mut state = State::default();
    state.countdown.duration_ms = u64::MAX;
    state.countdown.remaining_ms = u64::MAX;
    state.alarm.hour = 255;
    state.alarm.minute = 255;
    let (restored, _) = state.restore(clock(0, 0));
    assert_eq!(
        restored.countdown.duration_ms,
        u64::from(MAX_COUNTDOWN_SECS) * 1_000
    );
    assert_eq!((restored.alarm.hour, restored.alarm.minute), (23, 59));
    let json = serde_json::to_string(&restored).unwrap();
    assert!(!json.contains("steady"));
    assert!(!json.contains("save_failed"));
    assert_eq!(duration(1, false), "00:01");
    assert_eq!(elapsed_label(999), "00:00");
    assert_eq!(elapsed_label(60_999), "01:00");
    assert_eq!(duration(3_661_250, true), "1:01:01.25");
}

#[test]
fn zone_changes_reinterpret_the_same_date_before_testing_the_old_deadline() {
    let east_three = FixedOffset::east_opt(3 * 3_600).unwrap();
    let east_two = FixedOffset::east_opt(2 * 3_600).unwrap();
    let start = utc("2027-01-02T04:00:00Z");
    let mut alarm = Alarm {
        enabled: true,
        ..Alarm::default()
    };
    alarm.schedule_in(&east_three, clock(start, 0));
    assert_eq!(alarm.next_utc_ms, Some(utc("2027-01-02T05:00:00Z")));
    // At the old deadline a westward zone change makes it 07:00 local.
    assert_eq!(
        alarm.advance_in(&east_two, clock(start + 3_600_000, 1)),
        None
    );
    assert_eq!(alarm.next_utc_ms, Some(utc("2027-01-02T06:00:00Z")));
    assert_eq!(
        alarm.advance_in(&east_two, clock(start + 7_200_000, 2)),
        Some(Notice::Alarm)
    );
    assert!(!alarm.enabled);

    let mut alarm = Alarm {
        enabled: true,
        ..Alarm::default()
    };
    alarm.schedule_in(&east_two, clock(start, 0));
    // The eastward transition catches today's appointment without skipping it.
    assert_eq!(
        alarm.advance_in(&east_three, clock(start + 3_600_000, 1)),
        Some(Notice::Alarm)
    );
}

#[test]
fn daily_alarm_state_consumes_the_repeated_dst_hour_once() {
    let start = utc("2027-10-31T00:00:00Z");
    let mut alarm = Alarm {
        hour: 2,
        minute: 30,
        enabled: true,
        repeat: true,
        ..Alarm::default()
    };
    alarm.schedule_in(&Seasonal, clock(start, 0));
    assert_eq!(
        alarm.advance_in(&Seasonal, clock(start + 1_800_000, 1)),
        Some(Notice::Alarm)
    );
    assert_eq!(alarm.next_utc_ms, Some(utc("2027-11-01T01:30:00Z")));
    assert_eq!(
        alarm.advance_in(&Seasonal, clock(start + 5_400_000, 2)),
        None
    );
    assert_eq!(alarm.next_utc_ms, Some(utc("2027-11-01T01:30:00Z")));
}
