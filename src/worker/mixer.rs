//! Watch only the requested endpoints at idle. Bind render sessions only for an open mixer.
use super::{Relay, Update};
use barlets::mixer::{Audio, AudioScope, Edit, Id, OutputRequest, SwitchResult, Value};
use std::{
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Sender},
    },
    thread,
};

// The channel owns the latest sample until the worker takes it. The window
// holds only a weak reference, so a stopped worker cannot accept new edits.
type Pending = Mutex<Option<(u64, Edit)>>;
enum Request {
    Changed,
    Apply(Arc<Pending>),
    Microphone(Id, Option<bool>),
    Speaker(Id, Option<bool>),
    Readback(u64),
    ReadbackRender(u64),
    Reconcile(u64),
    Browse(Option<u64>),
    Select(u64, OutputRequest),
    Close,
}
pub struct Mixer {
    tx: Sender<Request>,
    serial: u64,
    browse: u64,
    pending: Weak<Pending>,
}
impl Mixer {
    pub fn start(out: Relay, epoch: usize, scope: AudioScope) -> Self {
        let (tx, rx) = mpsc::channel();
        let wake = tx.clone();
        thread::spawn(move || {
            // 2 = rebuild bindings, 1 = read volume and state, 0 = queue empty.
            let flags = Arc::new(AtomicU8::new(0));
            let queue = flags.clone();
            let Ok(mut audio) = Audio::open_scoped(
                scope,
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
                let mut readback = false;
                let mut readback_capture = false;
                let mut readback_render = false;
                let mut reconcile = false;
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
                        Request::Microphone(target, requested) => {
                            // Deliver completion even if Close is next. The pending
                            // gate belongs to the UI, not this binding's lifetime.
                            let muted = audio.microphone(target, requested);
                            if !out.post(Update::MicResult(muted)) {
                                return;
                            }
                        }
                        Request::Speaker(target, requested) => {
                            let muted = audio.speaker(target, requested);
                            if !out.post(Update::SpeakerResult(muted)) {
                                return;
                            }
                        }
                        Request::Readback(i) => {
                            serial = i;
                            readback = true;
                            readback_capture = true;
                        }
                        Request::ReadbackRender(i) => {
                            serial = i;
                            readback = true;
                            readback_render = true;
                        }
                        Request::Reconcile(i) => {
                            serial = i;
                            reconcile = true;
                        }
                        Request::Apply(pending) => {
                            let sample = pending.lock().unwrap().take();
                            if let Some((i, op)) = sample {
                                serial = i;
                                combine(&mut edits, op);
                            }
                        }
                        Request::Close => {
                            close = true;
                            break;
                        }
                    }
                }
                if close && edits.is_empty() {
                    break;
                }
                if rebind {
                    audio.rebind();
                } else {
                    if readback_capture {
                        audio.refresh_capture();
                    }
                    if readback_render {
                        audio.refresh_render();
                    }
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
                if needs_rebind(ok, result) {
                    audio.rebind();
                    refresh = true;
                }
                let mut snapshot = audio.snapshot();
                // AudioSes.dll updates its cached session volume asynchronously via RPC
                // callbacks. Keep the just-applied edit targets in the immediate reply;
                // a quiet Reconcile request later reads back the settled OS state.
                if ok && !edits.is_empty() {
                    for change in &edits {
                        let _ = snapshot.change(change.target, change.value);
                    }
                }
                if reply_required(readback || reconcile, result.is_some() || !edits.is_empty())
                    || snapshot != last
                {
                    last = snapshot.clone();
                    if !out.post(Update::Mixer(epoch, serial, snapshot, ok)) {
                        break;
                    }
                }
                if let Some(ticket) = browsing
                    && (refresh || rebind)
                    && !out.post(Update::Outputs(epoch, ticket, audio.outputs(), result))
                {
                    break;
                }
            }
        });
        Self::new(tx)
    }
    fn new(tx: Sender<Request>) -> Self {
        Self {
            tx,
            serial: 0,
            browse: 0,
            pending: Weak::new(),
        }
    }
    pub fn browse(&mut self, open: bool) -> bool {
        self.pending = Weak::new();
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
    pub fn microphone(&mut self, target: Id, requested: Option<bool>) -> bool {
        self.pending = Weak::new();
        self.tx.send(Request::Microphone(target, requested)).is_ok()
    }
    pub fn speaker(&mut self, target: Id, requested: Option<bool>) -> bool {
        self.pending = Weak::new();
        self.tx.send(Request::Speaker(target, requested)).is_ok()
    }
    pub fn refresh_capture(&mut self) -> bool {
        let next = self.serial.wrapping_add(1);
        self.pending = Weak::new();
        if self.tx.send(Request::Readback(next)).is_err() {
            return false;
        }
        self.serial = next;
        true
    }
    pub fn refresh_render(&mut self) -> bool {
        let next = self.serial.wrapping_add(1);
        self.pending = Weak::new();
        if self.tx.send(Request::ReadbackRender(next)).is_err() {
            return false;
        }
        self.serial = next;
        true
    }
    pub fn reconcile(&mut self) -> bool {
        let next = self.serial.wrapping_add(1);
        self.pending = Weak::new();
        if self.tx.send(Request::Reconcile(next)).is_err() {
            return false;
        }
        self.serial = next;
        true
    }
    pub fn change(&mut self, edit: Edit) -> bool {
        let next = self.serial.wrapping_add(1);
        // Never block a window callback. If the worker already took this
        // sample (or is taking it), send a new one in channel order.
        if let Some(pending) = self.pending.upgrade()
            && let Ok(mut slot) = pending.try_lock()
            && slot.is_some_and(|(_, old)| replaces(old, edit))
        {
            *slot = Some((next, edit));
        } else {
            let pending = Arc::new(Mutex::new(Some((next, edit))));
            self.pending = Arc::downgrade(&pending);
            if self.tx.send(Request::Apply(pending)).is_err() {
                return false;
            }
        }
        self.serial = next;
        true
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
fn replaces(old: Edit, new: Edit) -> bool {
    old.target == new.target && matches!((old.value, new.value), (Value::Level(_), Value::Level(_)))
}
fn reply_required(readback: bool, edited: bool) -> bool {
    // Both actions advance a UI serial, even if Windows reports no delta.
    readback || edited
}
fn needs_rebind(edits_ok: bool, selection: Option<SwitchResult>) -> bool {
    // An unplug, default change or expired session may reject an edit before
    // its notification arrives. Read back fresh bindings, never retry the write.
    !edits_ok || selection.is_some()
}
fn combine(queue: &mut Vec<Edit>, op: Edit) {
    if let Some(last) = queue.last_mut()
        && replaces(*last, op)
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
    fn forced_readback_has_a_distinct_serial_and_replies_even_without_a_delta() {
        let (tx, rx) = mpsc::channel();
        let mut mixer = Mixer::new(tx);
        assert!(mixer.refresh_capture());
        assert!(!mixer.accepts(0));
        assert!(matches!(rx.try_recv(), Ok(Request::Readback(1))));
        assert!(mixer.accepts(1));
        assert!(reply_required(true, false));
        assert!(!reply_required(false, false));
        drop(rx);
        assert!(!mixer.refresh_capture());
        assert!(mixer.accepts(1));
    }

    #[test]
    fn microphone_request_keeps_the_captured_target_before_worker_close() {
        let target = barlets::mixer::Snapshot::example().mic.unwrap().id;
        let (tx, rx) = mpsc::channel();
        let mut mixer = Mixer::new(tx);
        assert!(mixer.microphone(target, Some(true)));
        drop(mixer);
        assert!(matches!(rx.try_recv(), Ok(Request::Microphone(id, Some(true))) if id == target));
        assert!(matches!(rx.try_recv(), Ok(Request::Close)));
    }

    #[test]
    fn speaker_request_and_render_readback_preserve_target_and_serial() {
        let target = barlets::mixer::Snapshot::example().output.unwrap().id;
        let (tx, rx) = mpsc::channel();
        let mut mixer = Mixer::new(tx);
        assert!(mixer.speaker(target, Some(true)));
        assert!(mixer.refresh_render());
        assert!(mixer.accepts(1));
        drop(mixer);
        assert!(matches!(rx.try_recv(), Ok(Request::Speaker(id, Some(true))) if id == target));
        assert!(matches!(rx.try_recv(), Ok(Request::ReadbackRender(1))));
        assert!(matches!(rx.try_recv(), Ok(Request::Close)));
    }

    #[test]
    fn rejected_edits_and_output_changes_refresh_the_windows_binding() {
        assert!(
            needs_rebind(false, None),
            "rejected edit can race device removal"
        );
        assert!(needs_rebind(true, Some(SwitchResult::Changed)));
        assert!(needs_rebind(true, Some(SwitchResult::Applied)));
        assert!(
            !needs_rebind(true, None),
            "a normal drag keeps the session alive"
        );
    }

    #[test]
    fn a_drag_while_the_worker_is_busy_queues_one_level() {
        let target = barlets::mixer::Snapshot::example().sessions[0].id;
        let level = |n| Edit {
            target,
            value: Value::Level(n),
        };
        let (tx, rx) = mpsc::channel();
        let mut mixer = Mixer::new(tx);
        for i in 0..4096 {
            assert!(mixer.change(level((i % 101) as u8)));
        }
        let Request::Apply(sample) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert!(rx.try_recv().is_err());
        assert_eq!(sample.lock().unwrap().take(), Some((4096, level(55))));
        assert!(mixer.accepts(4096));
        // The worker has taken the sample but still holds the slot.
        assert!(mixer.change(level(11)));
        assert!(matches!(rx.try_recv(), Ok(Request::Apply(_))));
    }

    #[test]
    fn mute_other_channels_and_menu_navigation_end_a_drag() {
        let state = barlets::mixer::Snapshot::example();
        let [a, b] = [state.sessions[0].id, state.sessions[1].id];
        let (tx, rx) = mpsc::channel();
        let mut mixer = Mixer::new(tx);
        for (target, value) in [
            (a, Value::Level(10)),
            (a, Value::Mute(true)),
            (a, Value::Level(30)),
            (b, Value::Level(40)),
        ] {
            assert!(mixer.change(Edit { target, value }));
        }
        assert!(mixer.browse(true));
        assert!(mixer.browse(false));
        assert!(mixer.change(Edit {
            target: b,
            value: Value::Level(50)
        }));

        let edits: Vec<_> = rx
            .try_iter()
            .filter_map(|msg| {
                if let Request::Apply(p) = msg {
                    p.lock()
                        .unwrap()
                        .take()
                        .map(|(i, e)| (i, e.target, e.value))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            edits,
            [
                (1, a, Value::Level(10)),
                (2, a, Value::Mute(true)),
                (3, a, Value::Level(30)),
                (4, b, Value::Level(40)),
                (5, b, Value::Level(50)),
            ]
        );
    }

    #[test]
    fn failed_enqueue_does_not_invalidate_the_last_reply() {
        let target = barlets::mixer::Snapshot::example().sessions[0].id;
        let (tx, rx) = mpsc::channel();
        let mut mixer = Mixer::new(tx);
        let edit = Edit {
            target,
            value: Value::Level(17),
        };
        assert!(mixer.change(edit));
        drop(rx);
        assert!(!mixer.change(Edit {
            target,
            value: Value::Level(22)
        }));
        assert!(mixer.accepts(1));
    }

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

    #[test]
    fn reconcile_advances_serial_clears_pending_and_forces_reply() {
        let target = barlets::mixer::Snapshot::example().sessions[0].id;
        let (tx, rx) = mpsc::channel();
        let mut mixer = Mixer::new(tx);
        assert!(mixer.change(Edit {
            target,
            value: Value::Level(65),
        }));
        assert!(mixer.reconcile());
        assert!(!mixer.accepts(1));
        assert!(mixer.accepts(2));
        assert!(matches!(rx.try_recv(), Ok(Request::Apply(_))));
        assert!(matches!(rx.try_recv(), Ok(Request::Reconcile(2))));
        // Next change must not coalesce into the pre-reconcile pending slot.
        assert!(mixer.change(Edit {
            target,
            value: Value::Level(70),
        }));
        assert!(matches!(rx.try_recv(), Ok(Request::Apply(_))));
    }
}
