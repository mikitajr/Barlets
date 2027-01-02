use super::*;
use crate::{brightness::Backend, storage::Settings};

fn on() -> Schedule {
    Schedule {
        enabled: true,
        screens: vec![11, 33],
        ..Schedule::default()
    }
}
fn state() -> State {
    State {
        epoch: 1,
        displays: (1..=4)
            .map(|id| Display {
                target: Target { epoch: 1, id },
                screen_id: id * 11,
                stable: true,
                value: Some(50),
                backend: Backend::Ddc,
                status: Status::Ready,
                ..Display::default()
            })
            .collect(),
        ..State::default()
    }
}

#[test]
fn first_run_and_invalid_schedules_never_turn_hardware_on() {
    assert!(!Settings::first_run().daylight.enabled);
    let s = on();
    let mut invalid = Vec::new();
    for edit in 0..7 {
        let mut bad = s.clone();
        match edit {
            0 => bad.screens.push(0),
            1 => bad.screens.push(11),
            2 => bad.screens.clear(),
            3 => bad.points[0].minute = 1440,
            4 => bad.points[2].minute = 1080,
            5 => bad.points.swap(0, 1),
            _ => bad.points[2].level = 101,
        }
        invalid.push(bad);
    }
    for bad in invalid {
        let cfg: Settings =
            serde_json::from_value(serde_json::json!({"daylight": bad, "timers": true})).unwrap();
        assert_eq!(cfg.daylight, Schedule::default());
        assert!(cfg.timers);
        assert!(Engine::default().plan(&bad, &state(), 0).is_empty());
    }
    let cfg: Settings = serde_json::from_value(serde_json::json!({"daylight":s})).unwrap();
    assert_eq!(cfg.daylight, s);
}

const H: i64 = 3600;

#[test]
fn old_fade_progress_cannot_replace_the_latest_slider_or_claim_confirmation() {
    let mut st = state();
    let t = st.displays[0].target;
    st.pending(1, &[(t, 50)]);
    let progress = |serial, value| crate::brightness::Event::Moving {
        target: t,
        serial,
        value,
    };
    assert!(st.receive(progress(1, 63)));
    assert_eq!(st.displays[0].shown(), Some(63));
    assert_eq!(st.displays[0].value, Some(50));
    st.pending(2, &[(t, 56)]);
    assert!(!st.receive(progress(1, 70)));
    assert_eq!(st.displays[0].shown(), Some(56));
}

#[test]
fn the_next_boundary_is_the_local_time_and_never_a_periodic_poll() {
    let mut s = on();
    for (time, value, next) in [
        (0, 10, 8 * H),
        (8 * H - 1, 10, 8 * H),
        (8 * H, 85, 18 * H),
        (9 * H, 85, 18 * H),
        (18 * H - 1, 85, 18 * H),
        (18 * H, 50, 23 * H),
        (23 * H, 10, 32 * H),
        (-H, 10, 8 * H),
    ] {
        assert_eq!(s.level(time), value, "{time}");
        assert_eq!(s.phase(time).end, next);
    }
    s.points[2].minute = 30;
    assert!(s.valid());
    assert_eq!(s.level(0), 50);
    assert_eq!(s.level(1800), 10);
    assert_eq!(s.phase(0).start, -6 * H);
    assert_eq!(s.phase(-DAY).end, -DAY + 1800);
}

#[test]
fn each_transition_is_monotone_in_either_direction_and_lands_at_two_seconds() {
    for from in 0..=100 {
        for to in 0..=100 {
            let fade = Transition {
                target: Target::default(),
                from,
                to,
            };
            assert_eq!(fade.value(0), from);
            assert_eq!(fade.value(2000), to);
            assert_eq!(fade.value(5000), to);
            if from == to {
                assert!(fade.next_ms(0, from).is_none());
                continue;
            }
            assert_ne!(fade.value(1999), to);
            let mut last = from;
            let mut time = 0;
            let mut count = 0;
            while let Some(t) = fade.next_ms(time, last) {
                let v = fade.value(t);
                assert!(t > time);
                assert!(v.abs_diff(to) < last.abs_diff(to));
                assert!(v.abs_diff(last) <= 3);
                time = t;
                last = v;
                count += 1;
            }
            assert!(count <= 50);
            assert_eq!((time, last), (2000, to));
        }
    }
}

#[test]
fn missed_steps_are_never_replayed_after_driver_stalls() {
    let fade = Transition {
        target: Target::default(),
        from: 80,
        to: 20,
    };
    assert_eq!(fade.value(1000), 50);
    assert!(fade.next_ms(840, 79).unwrap() > 840);
    assert_eq!(fade.next_ms(2070, 72), Some(2000));
    assert_eq!(fade.next_ms(2090, 20), None);
}

#[test]
fn selected_unique_displays_only_once_per_time_even_after_reconnect() {
    let mut engine = Engine::default();
    let mut st = state();
    assert!(engine.plan(&Schedule::default(), &st, 0).is_empty());
    let s = on();
    let a = st.displays[0].target;
    let c = st.displays[2].target;
    st.displays[2].value = Some(97);
    assert_eq!(
        engine.plan(&s, &st, 8 * H),
        [
            Transition {
                target: a,
                from: 50,
                to: 85
            },
            Transition {
                target: c,
                from: 97,
                to: 85
            },
        ]
    );
    assert!(engine.plan(&s, &st, 8 * H + 3).is_empty());
    st.epoch += 1;
    for d in &mut st.displays {
        d.target.epoch = st.epoch;
    }
    assert!(engine.plan(&s, &st, 17 * H).is_empty());
    // On wake, skip missed day/evening events and sample the current period.
    let night = engine.plan(&s, &st, 2 * DAY + 23 * H);
    assert_eq!(night.len(), 2);
    assert!(
        night
            .iter()
            .all(|edit| edit.to == 10 && edit.target.epoch == st.epoch)
    );
    assert!(engine.plan(&s, &st, 3 * DAY + H).is_empty());
}

#[test]
fn manual_gestures_hold_just_those_screens_until_the_next_event() {
    let mut engine = Engine::default();
    let mut st = state();
    let s = on();
    let a = st.displays[0].target;
    let c = st.displays[2].target;
    engine.manual(&s, &st, &[(a, 21)], 10 * H);
    st.displays[0].value = Some(21);
    st.displays[2].value = Some(85);
    assert!(engine.plan(&s, &st, 17 * H).is_empty());
    assert_eq!(
        engine.plan(&s, &st, 18 * H),
        [
            Transition {
                target: a,
                from: 21,
                to: 50
            },
            Transition {
                target: c,
                from: 85,
                to: 50
            },
        ]
    );
    engine.manual(&s, &st, &[(a, 42), (c, 42)], 19 * H);
    assert!(engine.plan(&s, &st, 20 * H).is_empty());
    assert_eq!(engine.plan(&s, &st, 23 * H).len(), 2);
}

#[test]
fn interrupted_fades_resume_from_fresh_levels_but_manual_and_finished_levels_hold() {
    let mut engine = Engine::default();
    let mut st = state();
    let s = on();
    let a = st.displays[0].target;
    let c = st.displays[2].target;
    let steps = engine.plan(&s, &st, 8 * H);
    st.start_fade(17, &steps);
    assert!(st.receive(crate::brightness::Event::Moving {
        target: a,
        serial: 17,
        value: 61
    }));
    // Setting a slider to its current moving level deliberately stops the ramp.
    let manual = st.plan(a, 61, false);
    assert_eq!(manual, [(a, 61)]);
    engine.manual(&s, &st, &manual, 8 * H + 1);
    st.pending(18, &manual);
    assert!(st.plan(a, 61, false).is_empty());
    assert_eq!(st.plan(c, 50, true), [(a, 50), (c, 50)]);

    // Suspend/disconnect interrupts only the second auto-controlled screen.
    engine.interrupt(&st);
    let mut reconnected = state();
    reconnected.epoch = 2;
    for d in &mut reconnected.displays {
        d.target.epoch = 2;
        d.value = Some(63);
    }
    let fresh = reconnected.displays[2].target;
    let retry = engine.plan(&s, &reconnected, 8 * H + 40);
    assert_eq!(
        retry,
        [Transition {
            target: fresh,
            from: 63,
            to: 85
        }]
    );
    reconnected.start_fade(19, &retry);
    assert!(reconnected.receive(crate::brightness::Event::Applied {
        target: fresh,
        serial: 19,
        value: Some(84),
        failure: None,
    }));
    engine.interrupt(&reconnected);
    assert!(engine.plan(&s, &reconnected, 9 * H).is_empty());
    assert_eq!(engine.plan(&s, &reconnected, 18 * H).len(), 2);
}

#[test]
fn daylight_refuses_transient_ambiguous_stale_or_unconfirmed_hardware() {
    let s = on();
    for kind in 0..8 {
        let mut st = state();
        st.displays[2].stable = false;
        match kind {
            0 => st.displays[0].status = Status::Unconfirmed(63),
            1 => st.displays[0].status = Status::Stale,
            2 => st.displays[1].screen_id = 11,
            3 => st.displays[0].target.epoch = 7,
            4 => st.loading = true,
            5 => st.failed = true,
            6 => st.displays[0].pending = Some((13, 32)),
            _ => st.displays[0].stable = false,
        }
        let p = Engine::default().plan(&s, &st, 12 * H);
        assert!(p.is_empty(), "{kind}");
    }
}
