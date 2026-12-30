//! The local meter has no socket or timer while the visible strip doesn't need it.
use super::{Relay, Update};
use barlets::traffic::Meter;
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Sender},
    },
    thread,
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
                loop {
                    let next = meter.sample();
                    if previous != next && !out.post(Update::Traffic(id, next)) {
                        return;
                    }
                    previous = next;
                    if !matches!(
                        pause.recv_timeout(Meter::INTERVAL),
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
