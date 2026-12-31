//! A wheel burst has a single writer. Apply immediately, then read the output
//! after a quiet interval. Nothing polls or remains resident at idle.
use super::{Relay, Update};
use barlets::mixer::{App, MasterVolume, PlayerVolume, WheelSteps};
use std::{
    sync::{Arc, Condvar, Mutex},
    thread,
    time::{Duration, Instant},
};

const QUIET: Duration = Duration::from_millis(115);
const IDLE: Duration = Duration::from_millis(500);
type Turn = (u64, WheelSteps);

#[derive(Default)]
struct State {
    running: bool,
    pending: Option<Turn>,
}

#[derive(Default)]
struct Queue {
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Turn(u64, WheelSteps),
    Check,
    Stop,
}
impl Queue {
    fn next(&self, idle: Duration, checking: bool) -> Event {
        let (mut slot, _) = self
            .wake
            .wait_timeout_while(self.state.lock().unwrap(), idle, |slot| {
                slot.running && slot.pending.is_none()
            })
            .unwrap();
        if let Some((serial, turn)) = slot.pending.take() {
            return Event::Turn(serial, turn);
        }
        if checking && slot.running {
            return Event::Check;
        }
        // Retire under the enqueue lock. New input either reaches this worker
        // or starts a successor, including during the quiet readback.
        slot.running = false;
        Event::Stop
    }
}

#[derive(Clone, Copy)]
struct Check {
    serial: u64,
    target: u8,
    misses: u8,
}
impl Check {
    fn settle(&mut self, actual: Option<u8>) -> bool {
        // Some endpoints report an older scalar immediately after a setter.
        // Confirm a mismatch with at most two extra read-only checks. A new
        // wheel message interrupts every wait and supersedes this check.
        if actual == Some(self.target) || actual.is_none() || self.misses >= 2 {
            return true;
        }
        self.misses += 1;
        false
    }
}
// A queue's destination is immutable for its entire life. In particular,
// an unresolved player must never inherit the endpoint path.
#[derive(Clone, Copy)]
enum Target {
    Master,
    Player(u64, App),
}

trait Backend {
    fn apply(&mut self, steps: WheelSteps) -> Option<u8>;
    fn observe(&mut self) -> Option<u8>;
    fn finish(&mut self);
}

impl Backend for MasterVolume {
    fn apply(&mut self, steps: WheelSteps) -> Option<u8> {
        Self::apply(self, steps)
    }
    fn observe(&mut self) -> Option<u8> {
        Self::observe(self)
    }
    fn finish(&mut self) {
        Self::finish(self);
    }
}

struct AppVolume(App, PlayerVolume);
impl Backend for AppVolume {
    fn apply(&mut self, steps: WheelSteps) -> Option<u8> {
        self.1.apply(self.0, steps)
    }
    fn observe(&mut self) -> Option<u8> {
        self.1.observe(self.0)
    }
    fn finish(&mut self) {
        self.1.finish();
    }
}

#[derive(Clone, Copy)]
enum Quiet {
    Confirm(Check),
    Reset,
}

fn drive(
    queue: &Queue,
    quiet_wait: Duration,
    idle_wait: Duration,
    backend: &mut impl Backend,
    mut report: impl FnMut(u64, Option<u8>, bool),
) {
    let mut quiet: Option<Quiet> = None;
    loop {
        let checking = quiet.is_some();
        match queue.next(if checking { quiet_wait } else { idle_wait }, checking) {
            Event::Turn(serial, steps) => {
                let level = backend.apply(steps);
                quiet = Some(match level {
                    Some(target) => Quiet::Confirm(Check {
                        serial,
                        target,
                        misses: 0,
                    }),
                    None => Quiet::Reset,
                });
                report(serial, level, level.is_none());
            }
            Event::Check => match quiet.take() {
                Some(Quiet::Confirm(mut pending)) => {
                    let actual = backend.observe();
                    if pending.settle(actual) {
                        backend.finish();
                        report(pending.serial, actual, true);
                    } else {
                        quiet = Some(Quiet::Confirm(pending));
                    }
                }
                // Clear per-burst failure state after the quiet window so a new
                // scroll gesture on the warm worker re-queries audio sessions.
                Some(Quiet::Reset) => backend.finish(),
                None => {}
            },
            Event::Stop => break,
        }
    }
}

fn run(queue: Arc<Queue>, relay: Relay, target: Target) {
    match target {
        Target::Master => drive(
            &queue,
            QUIET,
            IDLE,
            &mut MasterVolume::default(),
            |serial, level, settled| {
                relay.post(Update::Master(serial, level, settled));
            },
        ),
        Target::Player(id, app) => drive(
            &queue,
            QUIET,
            IDLE,
            &mut AppVolume(app, PlayerVolume::default()),
            |serial, level, settled| {
                relay.post(Update::PlayerLevel(id, serial, level, settled));
            },
        ),
    }
}

#[derive(Default)]
pub(crate) struct Wheel {
    remainder: i32,
    last: Option<Instant>,
    serial: u64,
    queue: Arc<Queue>,
}
pub(crate) fn preview(current: u8, amount: i32) -> u8 {
    let mut steps = WheelSteps::default();
    steps.push(amount);
    steps.preview(current)
}
impl Wheel {
    pub(crate) fn points(&mut self, delta: i16, step: u8) -> Option<i32> {
        let now = Instant::now();
        if self
            .last
            .replace(now)
            .is_some_and(|at| now.saturating_duration_since(at) >= IDLE)
        {
            self.remainder = 0;
        }
        let total = self.remainder + i32::from(delta);
        self.remainder = total % 120;
        let amount = total / 120 * i32::from(step);
        (amount != 0).then_some(amount)
    }
    #[cfg(test)]
    fn simulate(&mut self, delta: i16, step: u8, current: u8) -> Option<u8> {
        Some(preview(current, self.points(delta, step)?))
    }
    pub(crate) fn change(&mut self, relay: &Relay, amount: i32) -> Option<u64> {
        self.start(relay, amount, Target::Master)
    }

    pub(crate) fn change_player(
        &mut self,
        relay: &Relay,
        amount: i32,
        id: u64,
        app: App,
    ) -> Option<u64> {
        self.start(relay, amount, Target::Player(id, app))
    }

    fn start(&mut self, relay: &Relay, amount: i32, target: Target) -> Option<u64> {
        self.enqueue(amount, |queue| {
            let relay = relay.clone();
            thread::Builder::new()
                .name(
                    match target {
                        Target::Master => "master-volume",
                        Target::Player(..) => "player-volume",
                    }
                    .into(),
                )
                .spawn(move || run(queue, relay, target))
                .ok()?;
            Some(())
        })
    }

    fn enqueue(
        &mut self,
        amount: i32,
        start: impl FnOnce(Arc<Queue>) -> Option<()>,
    ) -> Option<u64> {
        let mut slot = self.queue.state.lock().unwrap();
        if !slot.running {
            start(self.queue.clone())?;
            slot.running = true;
        }
        self.serial = self.serial.wrapping_add(1).max(1);
        let (serial, steps) = slot.pending.get_or_insert_with(Default::default);
        *serial = self.serial;
        steps.push(amount);
        drop(slot);
        self.queue.wake.notify_one();
        Some(self.serial)
    }
}
impl Drop for Wheel {
    fn drop(&mut self) {
        *self.queue.state.lock().unwrap() = State::default();
        self.queue.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_accumulates_signed_fractions_and_clamps_multiple_steps() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.simulate(90, 5, 50), None);
        assert_eq!(wheel.simulate(-30, 5, 50), None);
        assert_eq!(wheel.simulate(180, 5, 50), Some(60));
        assert_eq!(wheel.simulate(-119, 5, 1), None);
        assert_eq!(wheel.simulate(-1, 5, 1), Some(0));
        assert_eq!(wheel.simulate(i16::MAX, 10, 90), Some(100));
        assert_eq!(wheel.simulate(i16::MIN, 10, 90), Some(0));
        assert!(!wheel.queue.state.lock().unwrap().running);
    }

    #[test]
    fn rapid_reversals_keep_both_saturation_points_in_one_pending_update() {
        let mut wheel = Wheel::default();
        let first = wheel.enqueue(5, |_| Some(())).unwrap();
        let mut last = first;
        for delta in [5, -75, -75, 5] {
            last = wheel
                .enqueue(delta, |_| panic!("duplicate worker"))
                .unwrap();
        }
        let Event::Turn(serial, steps) = wheel.queue.next(Duration::ZERO, false) else {
            panic!()
        };
        assert_eq!(serial, last);
        assert!(first < last);
        for start in 0..=100 {
            assert_eq!(steps.preview(start), 5);
        }
        assert_eq!(wheel.queue.next(Duration::ZERO, true), Event::Check);
        assert_eq!(wheel.queue.next(Duration::ZERO, false), Event::Stop);
    }
    #[test]
    fn timeout_and_failed_restart_leave_no_stranded_work() {
        let mut wheel = Wheel::default();
        let first = wheel.enqueue(-2, |_| Some(())).unwrap();
        assert!(
            matches!(wheel.queue.next(Duration::ZERO,false), Event::Turn(n,steps) if n==first && steps.preview(50)==48)
        );
        assert_eq!(wheel.queue.next(Duration::ZERO, false), Event::Stop);
        assert_eq!(wheel.enqueue(3, |_| None), None);
        assert_eq!(wheel.serial, first);
        let next = wheel.enqueue(2, |_| Some(())).unwrap();
        assert!(
            matches!(wheel.queue.next(Duration::ZERO,false),Event::Turn(n,steps) if n==next && steps.preview(50)==52)
        );
    }
    #[test]
    fn input_during_readback_and_delayed_driver_echo_never_require_an_extra_write() {
        let mut wheel = Wheel::default();
        wheel.enqueue(2, |_| Some(())).unwrap();
        let Event::Turn(serial, steps) = wheel.queue.next(Duration::ZERO, false) else {
            panic!()
        };
        let mut settling = Check {
            serial,
            target: steps.preview(40),
            misses: 0,
        };
        assert_eq!(wheel.queue.next(Duration::ZERO, true), Event::Check);
        assert!(!settling.settle(Some(40)));
        assert!(settling.settle(Some(42)));
        for _ in 0..24 {
            wheel
                .enqueue(2, |_| panic!("worker retired during confirmation"))
                .unwrap();
        }
        let Event::Turn(_, steps) = wheel.queue.next(Duration::ZERO, true) else {
            panic!()
        };
        assert_eq!(steps.preview(42), 90);
        let mut external = Check {
            serial: 49,
            target: 90,
            misses: 0,
        };
        assert!(!external.settle(Some(39)));
        assert!(!external.settle(Some(39)));
        assert!(external.settle(Some(39)));
    }
    #[test]
    fn old_fraction_cannot_swallow_the_next_full_notch() {
        let mut wheel = Wheel::default();
        assert_eq!(wheel.points(-115, 2), None);
        wheel.last = Some(Instant::now() - IDLE);
        assert_eq!(wheel.points(120, 2), Some(2));
    }

    #[test]
    fn fast_and_irregular_input_batches_do_not_drop_a_single_step() {
        let mut wheel = Wheel::default();
        let mut value = 50u8;
        let mut direct = value;
        let mut count = 0;
        let mut seed = 0x75b54d29u32;
        for i in 1..=100_000u64 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let d = match (seed >> 28) % 8 {
                0 => -10,
                1 => 5,
                2 => -5,
                3 => -2,
                4 => -1,
                5 => 1,
                6 => 2,
                _ => 10,
            };
            direct = (i32::from(direct) + d).clamp(0, 100) as u8;
            assert_eq!(wheel.enqueue(d, |_| Some(())), Some(i));
            if seed % 37 == 0 || i == 100_000 {
                let Event::Turn(serial, batch) = wheel.queue.next(Duration::ZERO, true) else {
                    panic!()
                };
                assert_eq!(serial, i);
                value = batch.preview(value);
                assert_eq!(value, direct);
                count += 1;
            }
        }
        assert!(count > 2000);
        assert!(wheel.queue.state.lock().unwrap().pending.is_none());
    }

    #[test]
    fn failed_burst_resets_after_quiet_interval_so_warm_worker_retries_cleanly() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        };

        struct Fake {
            level: u8,
            available: Arc<AtomicBool>,
            failed_latch: bool,
            finished: mpsc::Sender<()>,
        }
        impl Backend for Fake {
            fn apply(&mut self, steps: WheelSteps) -> Option<u8> {
                if self.failed_latch {
                    return None;
                }
                if !self.available.load(Ordering::Acquire) {
                    self.failed_latch = true;
                    return None;
                }
                self.level = steps.preview(self.level);
                Some(self.level)
            }
            fn observe(&mut self) -> Option<u8> {
                self.available.load(Ordering::Acquire).then_some(self.level)
            }
            fn finish(&mut self) {
                self.failed_latch = false;
                let _ = self.finished.send(());
            }
        }

        let available = Arc::new(AtomicBool::new(false));
        let (fin_tx, fin_rx) = mpsc::channel();
        let (rep_tx, rep_rx) = mpsc::channel();

        let mut wheel = Wheel::default();
        let first = wheel.enqueue(-4, |_| Some(())).unwrap();
        let q = wheel.queue.clone();
        let flag = available.clone();

        thread::scope(|s| {
            s.spawn(move || {
                let mut backend = Fake {
                    level: 50,
                    available: flag,
                    failed_latch: false,
                    finished: fin_tx,
                };
                drive(
                    &q,
                    Duration::from_millis(10),
                    Duration::from_secs(5),
                    &mut backend,
                    |serial, level, settled| {
                        let _ = rep_tx.send((serial, level, settled));
                    },
                );
            });

            assert_eq!(
                rep_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
                (first, None, true)
            );
            fin_rx.recv_timeout(Duration::from_secs(1)).unwrap();

            available.store(true, Ordering::Release);
            let retry = wheel
                .enqueue(6, |_| panic!("warm worker retired early"))
                .unwrap();
            assert_eq!(
                rep_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
                (retry, Some(56), false)
            );
            assert_eq!(
                rep_rx.recv_timeout(Duration::from_secs(1)).unwrap(),
                (retry, Some(56), true)
            );
            fin_rx.recv_timeout(Duration::from_secs(1)).unwrap();
            assert!(rep_rx.try_recv().is_err());

            drop(wheel);
        });
    }
}
