//! Watch only the capture endpoint for microphone controls. Bind render sessions only for an open mixer.
use super::{Relay, Update};
use barlets::mixer::{Audio, Edit, OutputRequest, Value};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Sender},
    },
    thread,
};

enum Request {
    Changed,
    Apply(u64, Edit),
    Browse(Option<u64>),
    Select(u64, OutputRequest),
    Close,
}
pub struct Mixer {
    tx: Sender<Request>,
    serial: u64,
    browse: u64,
}
impl Mixer {
    pub fn start(out: Relay, epoch: usize, capture_only: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let wake = tx.clone();
        thread::spawn(move || {
            // 2 = rebuild bindings, 1 = read volume and state, 0 = queue empty.
            let flags = Arc::new(AtomicU8::new(0));
            let queue = flags.clone();
            let Ok(mut audio) = Audio::open_scoped(
                capture_only,
                Arc::new(move |topology| {
                    let level = if topology { 2 } else { 1 };
                    if queue.fetch_max(level, Ordering::AcqRel) == 0 {
                        let _ = wake.send(Request::Changed);
                    }
                }),
            ) else {
                out.post(Update::Mixer(epoch, 0, Default::default(), false));
                return;
            };
            let mut last = audio.snapshot();
            if !out.post(Update::Mixer(epoch, 0, last.clone(), true)) {
                return;
            }
            let mut serial = 0;
            let mut browsing = None;
            while let Ok(first) = rx.recv() {
                let mut rebind = false;
                let mut refresh = false;
                let mut selection = None;
                let mut close = false;
                let mut edits = Vec::new();
                for msg in std::iter::once(first).chain(rx.try_iter().take(63)) {
                    match msg {
                        Request::Changed => rebind |= flags.swap(0, Ordering::AcqRel) == 2,
                        Request::Browse(ticket) => {
                            browsing = ticket;
                            refresh = true;
                            selection = None;
                        }
                        Request::Select(ticket, req) if Some(ticket) == browsing => {
                            selection = Some(req)
                        }
                        Request::Select(_, _) => {}
                        Request::Apply(i, op) => {
                            serial = i;
                            combine(&mut edits, op);
                        }
                        Request::Close => {
                            close = true;
                            break;
                        }
                    }
                }
                if rebind {
                    audio.rebind();
                }
                let mut ok = true;
                for change in &edits {
                    ok &= audio.apply(*change);
                }
                if close {
                    break;
                }
                // Enumerating every active render device is needed only during selection.
                // Coalesce hotplug requests and re-check the endpoint identity before writing.
                let result = selection.map(|req| audio.switch_output(req));
                if result.is_some() {
                    audio.rebind()
                }
                let snapshot = audio.snapshot();
                if result.is_some() || !edits.is_empty() || snapshot != last {
                    last = snapshot.clone();
                    if !out.post(Update::Mixer(epoch, serial, snapshot, ok)) {
                        break;
                    }
                }
                if let Some(ticket) = browsing
                    && (result.is_some() || refresh || rebind)
                    && !out.post(Update::Outputs(epoch, ticket, audio.outputs(), result))
                {
                    break;
                }
            }
        });
        Self {
            tx,
            serial: 0,
            browse: 0,
        }
    }
    pub fn browse(&mut self, open: bool) -> bool {
        self.browse = self.browse.wrapping_add(1).max(1);
        self.tx
            .send(Request::Browse(open.then_some(self.browse)))
            .is_ok()
    }
    pub fn browsing(&self, ticket: u64) -> bool {
        self.browse == ticket && ticket != 0
    }
    pub fn select(&self, req: OutputRequest) -> bool {
        self.tx.send(Request::Select(self.browse, req)).is_ok()
    }
    pub fn change(&mut self, edit: Edit) -> bool {
        self.serial = self.serial.wrapping_add(1);
        self.tx.send(Request::Apply(self.serial, edit)).is_ok()
    }
    pub fn accepts(&self, serial: u64) -> bool {
        self.serial == serial
    }
}
impl Drop for Mixer {
    fn drop(&mut self) {
        // No COM calls or blocking joins while the window has focus.
        let _ = self.tx.send(Request::Close);
    }
}
fn combine(queue: &mut Vec<Edit>, op: Edit) {
    if matches!(op.value, Value::Level(_))
        && let Some(last) = queue.last_mut()
        && last.target == op.target
        && matches!(last.value, Value::Level(_))
    {
        *last = op;
    } else {
        queue.push(op);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_samples_keep_the_last_level_and_never_erase_mutes_or_other_apps() {
        let state = barlets::mixer::Snapshot::example();
        let [a, b] = [state.sessions[0].id, state.sessions[1].id];
        let mut v = vec![];
        for (target, value) in [
            (a, Value::Level(10)),
            (a, Value::Level(11)),
            (a, Value::Mute(true)),
            (b, Value::Level(23)),
            (a, Value::Level(44)),
        ] {
            combine(&mut v, Edit { target, value });
        }
        assert_eq!(v.len(), 4);
        assert_eq!(
            v[0],
            Edit {
                target: a,
                value: Value::Level(11)
            }
        );
        assert_eq!(v[1].value, Value::Mute(true));
        assert_eq!(v[2].target, b);
        assert_eq!(v[3].value, Value::Level(44));
    }
}
