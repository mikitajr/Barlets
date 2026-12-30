//! The local meter has no socket or timer while the visible strip doesn't need it.
use super::{Relay, Update};
use barlets::traffic::{Meter, Rates};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Sender},
    },
    thread,
    time::Duration,
};

pub struct Traffic {
    pub id: usize,
    _stop: Sender<()>,
}
impl Traffic {
    pub fn start(out: Relay) -> Option<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let (stop, pause) = mpsc::channel();
        thread::Builder::new()
            .name("traffic".into())
            .spawn(move || {
                let mut meter = Meter::default();
                let mut previous = None;
                let mut quiet = 0u8;
                loop {
                    let next = meter.sample();
                    if previous != next && !out.post(Update::Traffic(id, next)) {
                        return;
                    }
                    previous = next;
                    let seconds = cadence(&mut quiet, next);
                    if !matches!(
                        pause.recv_timeout(Duration::from_secs(seconds)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Self { id, _stop: stop })
    }
}

/// Keep active readings responsive and spend fewer wakeups on a silent link.
fn cadence(quiet: &mut u8, rates: Option<Rates>) -> u64 {
    if rates.is_some_and(|r| r.up > 512 || r.down > 512) {
        *quiet = 0;
    } else {
        *quiet = quiet.saturating_add(1);
    }
    if *quiet >= 4 { 2 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quiet_links_slow_down_and_activity_restores_resolution() {
        let mut quiet = 0;
        let active = Some(Rates { up: 8201, down: 30 });
        assert_eq!(cadence(&mut quiet, None), 1);
        for _ in 0..512 {
            cadence(&mut quiet, Some(Rates::default()));
        }
        assert_eq!(cadence(&mut quiet, None), 2);
        assert_eq!(cadence(&mut quiet, active), 1);
    }
}
