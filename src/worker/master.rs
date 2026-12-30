//! Short-lived worker for wheel and drag changes on the playback indicator.
use super::{Relay, Update};
use std::{
    collections::VecDeque,
    sync::{Arc, Condvar, Mutex},
    thread,
    time::Duration,
};

type Turn = (u64, i32);

#[derive(Default)]
struct Queue {
    // None means no worker. An empty deque means a worker can still take input.
    pending: Mutex<Option<VecDeque<Turn>>>,
    wake: Condvar,
}

impl Queue {
    fn next(&self, idle: Duration) -> Option<Turn> {
        let (mut slot, _) = self
            .wake
            .wait_timeout_while(self.pending.lock().unwrap(), idle, |q| {
                q.as_ref().is_some_and(VecDeque::is_empty)
            })
            .unwrap();
        let turn = slot.as_mut()?.pop_front();
        if turn.is_none() {
            // Retire under the enqueue lock so input at the deadline either
            // reaches this worker or starts the next one.
            *slot = None;
        }
        turn
    }
}

#[derive(Default)]
pub(crate) struct Wheel {
    remainder: i32,
    serial: u64,
    queue: Arc<Queue>,
}

pub(crate) fn preview(current: u8, amount: i32) -> u8 {
    (i32::from(current) + amount).clamp(0, 100) as u8
}

impl Wheel {
    pub(crate) fn points(&mut self, delta: i16, step: u8) -> Option<i32> {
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
        self.enqueue(amount, |queue| {
            let relay = relay.clone();
            thread::Builder::new()
                .name("master-volume".into())
                .spawn(move || {
                    let mut output = barlets::mixer::MasterVolume::default();
                    while let Some((serial, amount)) = queue.next(Duration::from_millis(500)) {
                        let level = output.change(amount);
                        relay.post(Update::Master(serial, level));
                    }
                })
                .ok()?;
            Some(())
        })
    }

    fn enqueue(
        &mut self,
        amount: i32,
        start: impl FnOnce(Arc<Queue>) -> Option<()>,
    ) -> Option<u64> {
        let mut slot = self.queue.pending.lock().unwrap();
        if slot.is_none() {
            start(self.queue.clone())?;
        }
        let pending = slot.get_or_insert_with(VecDeque::new);
        self.serial = self.serial.wrapping_add(1).max(1);
        // Summing opposite directions would lose steps after hitting 0 or 100.
        if let Some((serial, delta)) = pending.back_mut()
            && delta.signum() == amount.signum()
        {
            *serial = self.serial;
            *delta = (*delta + amount).clamp(-100, 100);
        } else {
            pending.push_back((self.serial, amount.clamp(-100, 100)));
        }
        drop(slot);
        self.queue.wake.notify_one();
        Some(self.serial)
    }
}

impl Drop for Wheel {
    fn drop(&mut self) {
        *self.queue.pending.lock().unwrap() = None;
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
        assert!(wheel.queue.pending.lock().unwrap().is_none());
    }

    #[test]
    fn rapid_reversals_keep_both_saturation_points_and_only_the_latest_reply() {
        let mut wheel = Wheel::default();
        let first = wheel.enqueue(5, |_| Some(())).unwrap();
        let mut last = first;
        for delta in [5, -75, -75, 5] {
            last = wheel
                .enqueue(delta, |_| panic!("duplicate worker"))
                .unwrap();
        }
        assert!(first < last);
        assert_eq!(wheel.serial, last);
        let next = || wheel.queue.next(Duration::ZERO);
        assert_eq!(next(), Some((2, 10)));
        assert_eq!(next(), Some((4, -100)));
        assert_eq!(next(), Some((last, 5)));
        assert_eq!(next(), None);
    }

    #[test]
    fn timeout_and_failed_restart_leave_no_stranded_work() {
        let mut wheel = Wheel::default();
        let first = wheel.enqueue(-2, |_| Some(())).unwrap();
        assert_eq!(wheel.queue.next(Duration::ZERO), Some((first, -2)));
        assert_eq!(wheel.queue.next(Duration::ZERO), None);
        assert_eq!(wheel.enqueue(3, |_| None), None);
        assert_eq!(wheel.serial, first);
        let next = wheel.enqueue(2, |_| Some(())).unwrap();
        assert_eq!(wheel.queue.next(Duration::ZERO), Some((next, 2)));
    }
}
