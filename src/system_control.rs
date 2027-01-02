//! One lazy shared sampler for every monitor strip, preview and card.
use super::*;
use barlets::system_monitor::{Command, Event, INTERVAL, Meter};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Sender},
    },
    thread,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Demand {
    details: bool,
    processes: bool,
}
struct Worker {
    generation: usize,
    demand: Demand,
    configure: Sender<Demand>,
}
#[derive(Default)]
pub(super) struct Control {
    worker: Option<Worker>,
    failed: bool,
}
impl Control {
    pub(super) fn stop(&mut self) {
        // Disconnect wakes recv_timeout immediately. OS queries finish on the worker.
        self.worker = None;
        self.failed = false;
    }
    fn sync(&mut self, on: bool, demand: Demand, relay: Relay) {
        if !on {
            self.stop();
            return;
        }
        if let Some(worker) = &mut self.worker {
            if worker.demand != demand {
                if worker.configure.send(demand).is_ok() {
                    worker.demand = demand;
                } else {
                    self.worker = None;
                    self.failed = true;
                }
            }
            return;
        }
        if self.failed {
            return;
        }
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let generation = NEXT.fetch_add(1, Ordering::Relaxed);
        let (configure, rx) = mpsc::channel();
        let result = thread::Builder::new()
            .name("system-monitor".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                let mut meter = Meter::default();
                let mut wanted = demand;
                loop {
                    // Coalesce card/privacy changes before reading any process metadata.
                    loop {
                        match rx.try_recv() {
                            Ok(d) => wanted = d,
                            Err(mpsc::TryRecvError::Empty) => break,
                            Err(mpsc::TryRecvError::Disconnected) => return,
                        }
                    }
                    let reading = meter.sample(wanted.details, wanted.processes);
                    if !relay.post(Update::System(Event {
                        generation,
                        reading,
                    })) {
                        return;
                    }
                    match rx.recv_timeout(INTERVAL) {
                        Ok(d) => wanted = d,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    }
                }
            });
        if result.is_ok() {
            self.worker = Some(Worker {
                generation,
                demand,
                configure,
            });
        } else {
            self.failed = true;
        }
    }
}
impl Host {
    pub(super) fn sync_system(&mut self) {
        let details = self.page == Some(Page::System) && self.fly.visible();
        let need_readings =
            self.ui.cfg.icons.widgets.metrics.contains(&true) || self.glance.system_readings();
        let strips = need_readings && self.ui.cfg.system && self.any_visible(Widget::System) && {
            let fallback;
            let exposed = if let Some(exposure) = &self.exposure {
                exposure.exposed.as_slice()
            } else {
                fallback = self.desktop.exposed();
                &fallback
            };
            self.slots
                .iter()
                .zip(exposed)
                .any(|(row, &shown)| shown && row[Widget::System as usize].visible())
        };
        let on = (details || strips) && (!self.mode.isolated() || self.mode.sample_meters());
        let demand = Demand {
            details,
            processes: details && !self.ui.cfg.private_view(),
        };
        self.system_control.sync(on, demand, self.tx.clone());
        if !on {
            self.ui.system.pause();
        } else {
            self.ui.system.active = self.system_control.worker.is_some();
        }
        if !demand.processes {
            self.ui.system.clear_processes();
        }
    }
    pub(super) fn system_event(&mut self, mut event: Event) {
        if self
            .system_control
            .worker
            .as_ref()
            .is_none_or(|w| w.generation != event.generation)
        {
            return;
        }
        if self.page != Some(Page::System) || self.ui.cfg.private_view() {
            event.reading.top_cpu.clear();
            event.reading.top_memory.clear();
            event.reading.processes_read = false;
        }
        self.ui.system.apply(event.reading);
        self.repaint_widget(Widget::System);
        if self.page == Some(Page::System) {
            self.fly.repaint();
        }
        if self.glance.active_key() == Some(&barlets::view::Glance::System)
            && let Some(window) = &self.glance.window
        {
            window.repaint();
        }
    }
    pub(super) fn system_command(&mut self, command: Command) {
        match command {
            Command::Sort(sort) => self.ui.system.sort = sort,
        }
        self.fly.repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn off_control_has_no_worker_or_channel() {
        let mut control = Control::default();
        assert!(control.worker.is_none());
        control.stop();
        assert!(!control.failed);
    }
}
