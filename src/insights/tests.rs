use super::*;
use crate::quota::Profile;
const NOW: i64 = 1_798_538_400;

fn sample(captured: i64, percent: f64, reset: i64) -> Snapshot {
    Snapshot {
        provider: "codex".into(),
        profile: Profile::new("synthetic-test", "Synthetic"),
        captured,
        rows: vec![Quota {
            label: "5 часов".into(),
            percent: Some(percent),
            amount: None,
            reset: Some(reset),
        }],
    }
}
fn feed(state: &mut State, s: Snapshot, global: bool) -> Vec<Reset> {
    let now = s.captured;
    state.observe(&[s], now, global)
}

#[test]
fn only_a_new_authoritative_period_after_the_deadline_confirms_reset() {
    let mut state = State::default();
    let first = sample(NOW, 3.0, NOW + 600);
    assert!(feed(&mut state, first.clone(), true).is_empty());
    assert!(
        state
            .observe(std::slice::from_ref(&first), NOW + 601, true)
            .is_empty()
    );
    assert!(feed(&mut state, sample(NOW + 602, 3.0, NOW + 600), true).is_empty());
    // Same expired deadline has no evidence. First later authoritative period confirms once.
    assert_eq!(
        feed(&mut state, sample(NOW + 603, 95.0, NOW + 18_600), true).len(),
        1
    );
    // An expired intermediary never replaces a valid pre-deadline baseline.
    let mut state = State::default();
    feed(&mut state, first, true);
    let next = sample(NOW + 601, 95.0, NOW + 18_600);
    assert_eq!(
        feed(&mut state, next.clone(), true),
        vec![Reset { provider: "codex" }]
    );
    assert!(feed(&mut state, next, true).is_empty());
}

#[test]
fn stale_reordered_future_missing_and_manual_duplicate_never_notify() {
    let mut state = State::default();
    let before = sample(NOW, 10.0, NOW + 600);
    feed(&mut state, before.clone(), true);
    assert!(state.observe(&[], NOW + 601, true).is_empty());
    assert!(
        state
            .observe(std::slice::from_ref(&before), NOW + 601, true)
            .is_empty()
    );
    let stale = sample(NOW + 601, 100.0, NOW + 18_600);
    assert!(state.observe(&[stale], NOW + 1800, true).is_empty());
    let future = sample(NOW + 2000, 100.0, NOW + 18_600);
    assert!(state.observe(&[future], NOW + 1800, true).is_empty());
    let mut reordered = sample(NOW - 1, 100.0, NOW + 18_600);
    assert!(
        state
            .observe(std::slice::from_ref(&reordered), NOW, true)
            .is_empty()
    );
    reordered.captured = NOW + 601;
    reordered.rows[0].percent = None;
    assert!(state.observe(&[reordered], NOW + 601, true).is_empty());
}

#[test]
fn one_shot_is_per_profile_period_and_deadline_and_dedups_global_alert() {
    let mut state = State::default();
    let first = sample(NOW, 2.0, NOW + 600);
    feed(&mut state, first.clone(), false);
    let token = State::token(&first, &first.rows[0], NOW).unwrap();
    assert!(state.command(Command::Bell(token), std::slice::from_ref(&first), NOW));
    assert!(state.armed(&first, &first.rows[0]));
    let mut other = sample(NOW + 601, 100.0, NOW + 18_600);
    other.profile = Profile::new("other", "Other");
    assert!(feed(&mut state, other, false).is_empty());
    let next = sample(NOW + 601, 100.0, NOW + 18_600);
    assert_eq!(feed(&mut state, next.clone(), true).len(), 1);
    assert!(!state.armed(&next, &next.rows[0]));
    assert!(!state.command(Command::Bell(token), std::slice::from_ref(&next), NOW + 601));
    assert!(feed(&mut state, next, true).is_empty());
    assert!(feed(&mut state, sample(NOW + 18_601, 100.0, NOW + 36_600), false).is_empty());
}

#[test]
fn one_shot_without_global_alerts_tracks_only_its_window_and_cannot_replay() {
    let mut state = State::default();
    let mut first = sample(NOW, 2.0, NOW + 600);
    first.rows.push(Quota {
        label: "Неделя".into(),
        percent: Some(5.0),
        amount: None,
        reset: Some(NOW + 900),
    });
    feed(&mut state, first.clone(), false);
    let token = State::token(&first, &first.rows[0], NOW).unwrap();
    state.command(Command::Bell(token), std::slice::from_ref(&first), NOW);
    let mut later = first.clone();
    later.captured += 1000;
    later.rows[0].reset = Some(NOW + 18_600);
    later.rows[0].percent = Some(99.0);
    later.rows[1].reset = Some(NOW + 605_700);
    later.rows[1].percent = Some(100.0);
    assert_eq!(feed(&mut state, later.clone(), false).len(), 1);
    assert!(feed(&mut state, later, false).is_empty());
    assert!(!state.command(Command::Bell(token), &[first], NOW + 1000));
}

#[test]
fn corrections_switches_absence_and_clock_changes_do_not_invent_resets() {
    for mode in 0..5 {
        let mut state = State::default();
        feed(&mut state, sample(NOW, 5.0, NOW + 600), true);
        let mut next = sample(NOW + 601, 95.0, NOW + 18_600);
        match mode {
            0 => next.captured = NOW + 100, // corrected deadline before the old reset
            1 => next.profile.as_mut().unwrap().hint = Some("changed-context".into()),
            2 => next.captured = NOW + MAX_GAP + 1,
            3 => next.rows[0].reset = Some(NOW + 599),
            _ => {
                state.observe(&[], NOW - 120, true);
            }
        }
        assert!(feed(&mut state, next, true).is_empty(), "mode {mode}");
    }
}

#[test]
fn forecasts_need_spaced_declines_and_never_extrapolate_without_a_bound() {
    let mut state = State::default();
    let mut last = sample(NOW, 90.0, NOW + 18_000);
    for (delta, remaining) in [(0, 90.0), (900, 88.0), (1800, 86.0)] {
        last = sample(NOW + delta, remaining, NOW + 18_000);
        feed(&mut state, last.clone(), false);
    }
    assert!(
        matches!(state.forecast(&last, &last.rows[0], last.captured), Some(Forecast::Pace { per_hour, .. }) if per_hour == 8.0)
    );
    assert!(
        state
            .forecast(&last, &last.rows[0], last.captured + FRESH + 1)
            .is_none()
    );
    let trend = state.trend(&last, &last.rows[0], last.captured).unwrap();
    assert_eq!((trend.previous, trend.spent), (90., 4.));
    assert_eq!(number(8.), "8");
    // A real increase starts a new evidence sequence, even with the same reported deadline.
    last = sample(NOW + 2700, 87.0, NOW + 18_000);
    feed(&mut state, last.clone(), false);
    assert!(
        state
            .forecast(&last, &last.rows[0], last.captured)
            .is_none()
    );
    for (end, expected) in [(NOW + 4000, false), (NOW + 18_000, true)] {
        let mut state = State::default();
        for (delta, remaining) in [(0, 10.0), (900, 8.0), (1800, 6.0)] {
            last = sample(NOW + delta, remaining, end);
            feed(&mut state, last.clone(), false);
        }
        assert_eq!(
            matches!(
                state.forecast(&last, &last.rows[0], last.captured),
                Some(Forecast::Exhaustion { .. })
            ),
            expected
        );
    }
}

#[test]
fn exhaustion_counts_down_between_snapshots_and_expires_without_a_fake_zero() {
    fn outlook(left: f64, age: i64, close: i64) -> Option<Forecast> {
        let mut state = State::default();
        for (dt, usage) in [(0, 20.), (900, 10.)] {
            feed(
                &mut state,
                sample(NOW + dt, left + usage, NOW + 1800 + close),
                false,
            );
        }
        let latest = sample(NOW + 1800, left, NOW + 1800 + close);
        feed(&mut state, latest.clone(), false);
        state.forecast(&latest, &latest.rows[0], latest.captured + age)
    }
    // Twenty points in 30 minutes. Twenty left means 30 minutes at capture.
    for (age, expected) in [(0, 1_800), (300, 1_500), (600, 1_200)] {
        assert_eq!(
            outlook(20., age, 7_200),
            Some(Forecast::Exhaustion {
                seconds: expected,
                observed: 1_800
            })
        );
    }
    // The projected deadline cannot cross the reset just because of rounding.
    assert!(matches!(
        outlook(3., 240, 280),
        Some(Forecast::Exhaustion {
            seconds: 1..=40,
            ..
        })
    ));
    assert!(matches!(
        outlook(3., 300, 7_200),
        Some(Forecast::Pace { .. })
    ));
    assert_eq!(outlook(20., FRESH + 1, 7_200), None);
}

#[test]
fn zero_amounts_short_intervals_single_bursts_and_duplicate_labels_are_not_forecasts() {
    for mode in 0..5 {
        let mut state = State::default();
        let mut last = sample(NOW, 90.0, NOW + 18_000);
        for n in 0..3 {
            last = sample(
                NOW + n * if mode == 0 { 10 } else { 900 },
                90.0 - n as f64 * 2.0,
                NOW + 18_000,
            );
            match mode {
                1 => last.rows[0].percent = Some(0.0),
                2 => last.rows[0].amount = Some("10".into()),
                3 => last.rows[0].percent = Some(if n == 0 { 90.0 } else { 80.0 }),
                4 => last.rows.push(last.rows[0].clone()),
                _ => {}
            }
            feed(&mut state, last.clone(), false);
        }
        assert!(
            state
                .forecast(&last, &last.rows[0], last.captured)
                .is_none(),
            "mode {mode}"
        );
    }
}

#[test]
fn runtime_memory_and_samples_have_fixed_bounds() {
    let mut state = State::default();
    for n in 0..300 {
        let mut s = sample(NOW, 90.0, NOW + 18_000);
        s.profile = Profile::new(&format!("synthetic-{n}"), "Synthetic");
        feed(&mut state, s, false);
    }
    assert_eq!(state.windows.len(), MAX_WINDOWS);
    for n in 0..40 {
        feed(
            &mut state,
            sample(NOW + n * 300, 90.0 - n as f64, NOW + 18_000),
            false,
        );
    }
    assert!(state.windows.iter().all(|w| w.samples.len() <= MAX_SAMPLES));
    assert!(Reset { provider: "codex" }.message().contains("Codex"));
}
