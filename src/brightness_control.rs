//! The UI arms one wall-clock deadline. A replaceable mailbox on a single
//! background thread owns native displays, transition steps and readbacks.
mod daylight;
pub(super) const T_DAYLIGHT: usize = 50;
use super::*;
use barlets::brightness::{
    self, Command, Event, Failure, Target, native::Level, schedule::Transition,
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const COALESCE: Duration = Duration::from_millis(45);
static NEXT_EPOCH: AtomicU64 = AtomicU64::new(1);
fn next_epoch() -> u64 {
    NEXT_EPOCH.fetch_add(1, Ordering::Relaxed).max(1)
}

// The absolute write deadline is fixed for a burst. Readbacks can wait for
// the panel to settle without blocking a newer gesture or another display.
const READ_DELAYS_MS: [u64; 3] = [60, 110, 230];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Write,
    Fade(Transition, Instant),
    Read(usize),
}
#[derive(Clone, Copy, Debug)]
struct Edit {
    serial: u64,
    value: u8,
    due: Instant,
    op: Operation,
}
enum Next {
    Verify(Edit),
    Finish(Result<u8, Failure>),
}

impl Edit {
    fn fade(ramp: Transition, serial: u64, started: Instant) -> Option<Self> {
        let delay = ramp.next_ms(0, ramp.from)?;
        Some(Self {
            serial,
            value: ramp.from,
            due: started + Duration::from_millis(delay),
            op: Operation::Fade(ramp, started),
        })
    }
    fn sample(mut self, now: Instant) -> Self {
        if let Operation::Fade(ramp, start) = self.op {
            self.value = ramp.value(now.saturating_duration_since(start).as_millis() as u64);
        }
        self
    }
    fn resolve(self, result: Result<Level, Failure>) -> Next {
        self.resolve_at(result, Instant::now())
    }
    fn resolve_at(self, result: Result<Level, Failure>, now: Instant) -> Next {
        // Do not wait for a DDC read after each intermediate write. The
        // final step goes through exactly the same verification as a slider.
        if let Operation::Fade(ramp, start) = self.op
            && result.is_ok()
            && let Some(ms) = ramp.next_ms(
                now.saturating_duration_since(start).as_millis() as u64,
                self.value,
            )
        {
            return Next::Verify(Edit {
                due: start + Duration::from_millis(ms),
                ..self
            });
        }
        // A monitor may first report its old level, or miss a read entirely.
        // Accept its actual step at the deadline, even when it differs.
        let (attempt, expected) = match (self.op, result) {
            (Operation::Write | Operation::Fade(..), Ok(Level::AwaitingRead(expected))) => {
                (0, expected)
            }
            (Operation::Read(i), Err(Failure::Read)) if i + 1 < READ_DELAYS_MS.len() => {
                (i + 1, self.value)
            }
            (Operation::Read(i), Ok(Level::Confirmed(actual)))
                if actual != self.value && i + 1 < READ_DELAYS_MS.len() =>
            {
                (i + 1, self.value)
            }
            (_, Ok(Level::Confirmed(actual))) => return Next::Finish(Ok(actual)),
            (_, Err(error)) => return Next::Finish(Err(error)),
            (Operation::Read(_), Ok(Level::AwaitingRead(_))) => {
                return Next::Finish(Err(Failure::Read));
            }
        };
        Next::Verify(Edit {
            serial: self.serial,
            value: expected,
            due: now + Duration::from_millis(READ_DELAYS_MS[attempt]),
            op: Operation::Read(attempt),
        })
    }
}

#[derive(Default)]
struct Mailbox {
    refresh: Option<u64>,
    edits: BTreeMap<Target, Edit>,
    closed: bool,
}
#[derive(Default)]
struct Shared {
    epoch: AtomicU64,
    queue: Mutex<Mailbox>,
    wake: Condvar,
}
struct Worker {
    shared: Arc<Shared>,
}
enum Work {
    Refresh(u64),
    Edit(Target, Edit),
    Close,
}

impl Shared {
    fn take(&self) -> Work {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if queue.closed {
                return Work::Close;
            }
            if let Some(epoch) = queue.refresh.take() {
                return Work::Refresh(epoch);
            }
            let Some((&target, edit)) = queue.edits.iter().min_by_key(|(_, edit)| edit.due) else {
                queue = self.wake.wait(queue).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            let wait = edit.due.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                return Work::Edit(target, queue.edits.remove(&target).unwrap());
            }
            (queue, _) = self
                .wake
                .wait_timeout(queue, wait)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    fn verify(&self, target: Target, edit: Edit) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        // Called by the worker itself after a driver call, so no wake is needed.
        // A concurrently queued write must win over the old confirmation.
        if !queue.closed && self.epoch.load(Ordering::Acquire) == target.epoch {
            queue.edits.entry(target).or_insert(edit);
        }
    }
}
impl Worker {
    fn start(out: Relay) -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let pending = shared.clone();
        thread::Builder::new()
            .name("brightness".into())
            .spawn(move || {
                let mut monitors = None;
                loop {
                    match pending.take() {
                        Work::Close => break,
                        Work::Refresh(epoch) => {
                            // Old handles and COM services release before rebuilding.
                            drop(monitors.take());
                            if pending.epoch.load(Ordering::Acquire) != epoch {
                                continue;
                            }
                            let (native, displays, ok) =
                                brightness::native::Monitors::discover(epoch, &pending.epoch);
                            if pending.epoch.load(Ordering::Acquire) != epoch {
                                continue;
                            }
                            monitors = Some(native);
                            if !out.post(Update::Brightness(Event::Discovered {
                                epoch,
                                displays,
                                ok,
                            })) {
                                break;
                            }
                        }
                        Work::Edit(target, edit) => {
                            if pending.epoch.load(Ordering::Acquire) != target.epoch {
                                continue;
                            }
                            let Some(native) = &monitors else { continue };
                            let previous = edit.value;
                            let edit = edit.sample(Instant::now());
                            if let Operation::Fade(ramp, _) = edit.op
                                && edit.value != ramp.to
                                && native.same_step(target, previous, edit.value)
                            {
                                if let Next::Verify(next) =
                                    edit.resolve(Ok(Level::Confirmed(previous)))
                                {
                                    pending.verify(target, next);
                                }
                                continue;
                            }
                            let result = match edit.op {
                                Operation::Fade(..) | Operation::Write => {
                                    native.apply(target, edit.value, &pending.epoch)
                                }

                                Operation::Read(_) => native.read_back(target, &pending.epoch),
                            };
                            if pending.epoch.load(Ordering::Acquire) != target.epoch {
                                continue;
                            }
                            let event = match edit.resolve(result) {
                                Next::Verify(check) => {
                                    pending.verify(target, check);
                                    if matches!(edit.op, Operation::Fade(..))
                                        && let Ok(
                                            Level::AwaitingRead(value) | Level::Confirmed(value),
                                        ) = result
                                        && !out.post(Update::Brightness(Event::Moving {
                                            target,
                                            serial: edit.serial,
                                            value,
                                        }))
                                    {
                                        break;
                                    }
                                    continue;
                                }
                                Next::Finish(Err(Failure::Topology)) => {
                                    drop(monitors.take());
                                    Event::Invalidated {
                                        epoch: target.epoch,
                                    }
                                }
                                Next::Finish(result) => Event::Applied {
                                    target,
                                    serial: edit.serial,
                                    value: result.as_ref().ok().copied(),
                                    failure: result.err(),
                                },
                            };
                            if !out.post(Update::Brightness(event)) {
                                break;
                            }
                        }
                    }
                }
                // Native resources drop here, on their creating worker apartment.
            })
            .ok()?;
        Some(Self { shared })
    }
    fn refresh(&self, epoch: u64) -> bool {
        let mut queue = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        if queue.closed {
            return false;
        }
        self.shared.epoch.store(epoch, Ordering::Release);
        queue.edits.clear();
        queue.refresh = Some(epoch);
        self.shared.wake.notify_one();
        true
    }
    fn fade(&self, epoch: u64, serial: u64, steps: &[Transition]) -> bool {
        let mut queue = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        if queue.closed
            || self.shared.epoch.load(Ordering::Acquire) != epoch
            || queue.edits.len() + steps.len() > brightness::MAX_DISPLAYS
            || steps.iter().any(|r| {
                r.target.epoch != epoch || r.from == r.to || queue.edits.contains_key(&r.target)
            })
        {
            return false;
        }
        let start = Instant::now();
        for &ramp in steps {
            if let Some(edit) = Edit::fade(ramp, serial, start) {
                queue.edits.insert(ramp.target, edit);
            }
        }
        self.shared.wake.notify_one();
        true
    }
    fn apply(&self, epoch: u64, serial: u64, edits: &[(Target, u8)]) -> bool {
        let mut queue = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        if queue.closed || self.shared.epoch.load(Ordering::Acquire) != epoch {
            return false;
        }
        let due = Instant::now() + COALESCE;
        for &(target, value) in edits.iter().take(brightness::MAX_DISPLAYS) {
            if target.epoch == epoch
                && (queue.edits.contains_key(&target)
                    || queue.edits.len() < brightness::MAX_DISPLAYS)
            {
                let due = queue
                    .edits
                    .get(&target)
                    .filter(|old| old.op == Operation::Write)
                    .map_or(due, |old| old.due);
                queue.edits.insert(
                    target,
                    Edit {
                        serial,
                        value: value.min(100),
                        due,
                        op: Operation::Write,
                    },
                );
            }
        }
        self.shared.wake.notify_one();
        true
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        // Cancel future calls immediately. An already executing synchronous
        // vendor driver call cannot be killed safely; never join it on the UI.
        self.shared.epoch.store(next_epoch(), Ordering::Release);
        let mut queue = self.shared.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.closed = true;
        queue.edits.clear();
        queue.refresh = None;
        self.shared.wake.notify_one();
    }
}

#[derive(Clone, Copy)]
struct Deferred {
    epoch: u64,
    screen: u64,
    x: i32,
    y: i32,
    adjustment: brightness::Adjustment,
}
#[derive(Default)]
pub(super) struct Control {
    worker: Option<Worker>,
    serial: u64,
    wheel: brightness::Wheel,
    deferred: Vec<Deferred>,
    card: bool,
    day: daylight::Daylight,
}
impl Control {
    fn serial(&mut self) -> u64 {
        self.serial = self.serial.wrapping_add(1).max(1);
        self.serial
    }
    fn defer(&mut self, input: Deferred) {
        if let Some(old) = self
            .deferred
            .last_mut()
            .filter(|old| old.epoch == input.epoch && old.screen == input.screen)
        {
            // Compose the incoming transform at all possible input levels.
            // New input is one wheel delta; preserving endpoint clamps also
            // preserves reversals while a slow driver is reading capabilities.
            old.adjustment = old.adjustment.then(input.adjustment);
        } else if self.deferred.len() < brightness::MAX_DISPLAYS {
            self.deferred.push(input);
        }
    }
}

impl Host {
    fn paint_brightness(&self) {
        self.repaint_widget(Widget::Brightness);
        if self.page == Some(Page::Brightness) || self.daylight_open() {
            self.fly.repaint();
        }
    }

    fn read_brightness(&mut self) {
        self.light_control.day.engine.interrupt(&self.ui.brightness);
        let epoch = next_epoch();
        self.light_control.deferred.clear();
        self.light_control.wheel = brightness::Wheel::default();
        self.ui.brightness.begin(epoch);
        let queued = self
            .light_control
            .worker
            .as_ref()
            .is_some_and(|worker| worker.refresh(epoch));
        if !queued {
            self.ui
                .refreshes
                .finish(Action::Brightness(Command::Refresh), false);
            self.ui.brightness.receive(Event::Discovered {
                epoch,
                displays: Vec::new(),
                ok: false,
            });
        }
        self.paint_brightness();
    }

    /// Call after settings/page transitions. An explicitly opened card works
    /// even while its taskbar strip is disabled.
    pub(super) fn sync_brightness(&mut self) {
        let editing = self.daylight_open();
        if editing && self.ui.daylight.is_none() {
            self.ui.daylight = Some(Box::new(brightness::schedule::Editor::new(
                &self.ui.cfg.daylight,
            )));
        }
        let card = self.page == Some(Page::Brightness) || editing;
        let opened = card && !self.light_control.card;
        self.light_control.card = card;
        if self.light_control.day.suspended || (self.mode.isolated() && !self.mode.sample_meters())
        {
            return;
        }
        self.arm_daylight(false);
        if !self.ui.cfg.brightness && !card && !self.daylight_enabled() {
            if self.light_control.worker.take().is_some() {
                self.light_control.deferred.clear();
                self.light_control.wheel = brightness::Wheel::default();
                self.ui.brightness.clear(next_epoch());
                self.ui
                    .refreshes
                    .finish(Action::Brightness(Command::Refresh), false);
                self.paint_brightness();
            }
            return;
        }
        if self.light_control.worker.is_none() {
            self.light_control.worker = Worker::start(self.tx.clone());
            self.read_brightness();
        } else if opened && !self.ui.brightness.loading && !self.ui.brightness.busy() {
            // Opening the card during a wheel gesture must not cancel the
            // queued write or replace its in-flight readback with discovery.
            self.read_brightness();
        }
    }

    /// Page must already be Page::Brightness. Calling this twice does not
    /// duplicate an in-flight discovery.
    pub(super) fn brightness_open(&mut self) {
        self.sync_brightness();
    }

    /// Call on WM_DISPLAYCHANGE, relevant device changes and resume. When this
    /// tool has no demand there is no worker, discovery, or monitor traffic.
    pub(super) fn brightness_topology_changed(&mut self) {
        if self.mode.demo || self.mode.sample.is_some() {
            return;
        }
        self.light_control.deferred.clear();
        if self.light_control.worker.is_some() {
            self.read_brightness();
        }
    }

    pub(super) fn brightness_event(&mut self, event: Event) {
        let progress = matches!(event, Event::Moving { .. });
        let discovery = matches!(event, Event::Discovered { .. });
        if matches!(event, Event::Invalidated { epoch } if epoch == self.ui.brightness.epoch) {
            self.light_control.day.engine.interrupt(&self.ui.brightness);
        }
        if !self.ui.brightness.receive(event) {
            return;
        }
        if discovery {
            self.ui.refreshes.finish(
                Action::Brightness(Command::Refresh),
                !self.ui.brightness.failed,
            );
            let waiting = std::mem::take(&mut self.light_control.deferred);
            for input in waiting {
                // The logical screen id and generation were captured when the
                // wheel was delivered, before the delayed capability read.
                if input.epoch != self.ui.brightness.epoch {
                    continue;
                }
                if let Some(target) = self.ui.brightness.target_at(input.screen, input.x, input.y)
                    && let Some(value) = self.ui.brightness.get(target).and_then(|d| d.shown())
                {
                    self.brightness_set(target, input.adjustment.apply(value));
                }
            }
            self.arrange();
        }
        if !progress {
            self.automatic_levels(discovery);
        }
        self.paint_brightness();
    }

    pub(super) fn brightness_set(&mut self, target: Target, percent: u8) {
        if !self.ui.cfg.brightness && self.page != Some(Page::Brightness) {
            return;
        }
        let edits = self
            .ui
            .brightness
            .plan(target, percent, self.ui.cfg.brightness_linked);
        if edits.is_empty() {
            return;
        }
        self.hold_manual_levels(&edits);
        let serial = self.light_control.serial();
        self.ui.brightness.pending(serial, &edits);
        if self.mode.demo {
            for (target, value) in edits {
                self.ui.brightness.receive(Event::Applied {
                    target,
                    serial,
                    value: Some(value),
                    failure: None,
                });
            }
        } else if self.mode.sample.is_some()
            || !self
                .light_control
                .worker
                .as_ref()
                .is_some_and(|w| w.apply(self.ui.brightness.epoch, serial, &edits))
        {
            for (target, _) in edits {
                self.ui.brightness.receive(Event::Applied {
                    target,
                    serial,
                    value: None,
                    failure: Some(Failure::Worker),
                });
            }
        }
        self.paint_brightness();
    }

    pub(super) fn brightness_command(&mut self, command: Command) {
        match command {
            Command::Refresh => {
                if self.ui.brightness.loading
                    || self.ui.brightness.busy()
                    || !self
                        .ui
                        .refreshes
                        .start(Action::Brightness(Command::Refresh))
                {
                    return;
                }
                if self.mode.demo || self.mode.sample.is_some() {
                    self.ui
                        .refreshes
                        .finish(Action::Brightness(Command::Refresh), true);
                    self.paint_brightness();
                    return;
                }
                self.sync_brightness();
                if !self.ui.brightness.loading {
                    self.read_brightness();
                }
            }
            Command::ToggleLinked => {
                self.ui.cfg.brightness_linked = !self.ui.cfg.brightness_linked;
                // Enabling linking is only a preference. It never writes or
                // synchronizes hardware until the next deliberate gesture.
                self.light_control.deferred.clear();
                self.save();
                if self.page == Some(Page::Brightness) {
                    self.place_card(false);
                } else if self.page == Some(Page::Settings) {
                    self.fly.repaint();
                }
                self.paint_brightness();
            }
            Command::Set(target, value) => self.brightness_set(target, value),
            Command::Step(target, amount) => {
                if let Some(value) = self
                    .ui
                    .brightness
                    .get(target)
                    .filter(|d| d.compatible())
                    .and_then(|d| d.shown())
                {
                    self.brightness_set(target, brightness::stepped(value, i32::from(amount)));
                }
            }
            Command::Slider(_) => {}
            Command::Page(page) => {
                self.ui.brightness.page = page.min(self.ui.brightness_pages().saturating_sub(1));
                self.paint_brightness();
            }
        }
    }

    /// Route wheel only when the actual brightness strip on `screen` was hit.
    /// Positive Win32 wheel deltas increase by five percentage points/detent.
    pub(super) fn brightness_wheel(&mut self, screen: usize, delta: i16) -> bool {
        if !self.ui.cfg.brightness {
            return false;
        }
        let Some(display) = self
            .ui
            .displays
            .get(screen)
            .copied()
            .filter(|d| d.connected() && d.id != 0)
        else {
            return true;
        };
        self.sync_brightness();
        let at = Instant::now();
        // A new gesture reads actual hardware first, so changing brightness in
        // Windows or a monitor's own menu never causes a jump from an old cache.
        if self.light_control.wheel.new_gesture(display.id, at)
            && !self.ui.brightness.loading
            && !self.ui.brightness.busy()
            && !self.mode.demo
            && self.mode.sample.is_none()
        {
            self.read_brightness();
        }
        let steps = self.light_control.wheel.steps(display.id, delta, at);
        if steps == 0 {
            return true;
        }
        let amount = steps.saturating_mul(brightness::WHEEL_STEP);
        let (x, y) = display.midpoint();
        if let Some(target) = self.ui.brightness.target_at(display.id, x, y)
            && let Some(value) = self.ui.brightness.get(target).and_then(|d| d.shown())
        {
            self.brightness_set(target, brightness::stepped(value, amount));
        } else if self.ui.brightness.loading {
            self.light_control.defer(Deferred {
                epoch: self.ui.brightness.epoch,
                screen: display.id,
                x,
                y,
                adjustment: brightness::Adjustment::new(amount),
            });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queued_slider_samples_replace_per_display_and_refresh_cancels_them() {
        let worker = Worker {
            shared: Arc::new(Shared::default()),
        };
        let a = Target { epoch: 10, id: 1 };
        let b = Target { epoch: 10, id: 2 };
        assert!(worker.refresh(10));
        for serial in 1..=1000 {
            assert!(worker.apply(10, serial, &[(a, (serial % 100) as u8), (b, 20)]));
        }
        {
            let q = worker.shared.queue.lock().unwrap();
            assert_eq!(q.edits.len(), 2);
            assert_eq!((q.edits[&a].serial, q.edits[&a].value), (1000, 0));
            assert_eq!((q.edits[&b].serial, q.edits[&b].value), (1000, 20));
        }
        assert!(worker.refresh(11));
        assert!(worker.shared.queue.lock().unwrap().edits.is_empty());
        assert!(!worker.apply(10, 1001, &[(a, 80)]));
        assert!(matches!(worker.shared.take(), Work::Refresh(11)));
    }
    #[test]
    fn slow_displays_skip_old_frames_and_verify_the_endpoint_exactly_once() {
        let start = Instant::now();
        let target = Target { epoch: 2, id: 1 };
        let ramp = Transition {
            target,
            from: 92,
            to: 12,
        };
        for cost in [0, 40, 89, 306, 3300] {
            let mut work = Edit::fade(ramp, 7, start).unwrap();
            let mut ready = start;
            let mut last = ramp.from;
            let mut writes = 0;
            loop {
                let sent = work.due.max(ready);
                work = work.sample(sent);
                assert!(work.value < last);
                last = work.value;
                writes += 1;
                ready = sent + Duration::from_millis(cost);
                let Next::Verify(next) = work.resolve_at(Ok(Level::AwaitingRead(last)), ready)
                else {
                    panic!()
                };
                if last == ramp.to {
                    assert_eq!(work.due, start + Duration::from_secs(2));
                    assert_eq!(next.op, Operation::Read(0));
                    assert!(matches!(
                        next.resolve(Ok(Level::Confirmed(ramp.to))),
                        Next::Finish(Ok(12))
                    ));
                    break;
                }
                assert!(matches!(next.op, Operation::Fade(..)));
                work = next;
            }
            assert!(writes <= 50);
            if cost >= 300 {
                assert!(writes < 10);
            }
        }
    }

    #[test]
    fn a_manual_gesture_replaces_only_its_fade_and_reconnect_cancels_both() {
        let worker = Worker {
            shared: Arc::default(),
        };
        worker.refresh(5);
        assert!(matches!(worker.shared.take(), Work::Refresh(5)));
        let steps = [1, 2].map(|id| Transition {
            target: Target { epoch: 5, id },
            from: 75,
            to: 25,
        });
        let [a, b] = steps.map(|s| s.target);
        assert!(worker.fade(5, 1, &steps));
        let inflight = worker
            .shared
            .queue
            .lock()
            .unwrap()
            .edits
            .remove(&a)
            .unwrap();
        assert!(worker.apply(5, 2, &[(a, 49)]));
        worker.shared.verify(a, inflight);
        {
            let q = worker.shared.queue.lock().unwrap();
            assert_eq!(q.edits[&a].serial, 2);
            assert!(matches!(q.edits[&b].op, Operation::Fade(..)));
        }
        assert!(!worker.fade(5, 3, &steps));
        assert!(worker.refresh(6));
        assert!(!worker.fade(6, 4, &steps));
        worker.shared.verify(a, inflight);
        assert!(worker.shared.queue.lock().unwrap().edits.is_empty());
    }

    fn write() -> Edit {
        Edit {
            serial: 1,
            value: 29,
            op: Operation::Write,
            due: Instant::now(),
        }
    }

    fn check(edit: Edit, value: Result<Level, Failure>) -> Edit {
        let Next::Verify(next) = edit.resolve(value) else {
            panic!("missing verification")
        };
        assert_eq!(next.serial, edit.serial);
        assert!(matches!(next.op, Operation::Read(_)));
        next
    }

    #[test]
    fn only_reads_are_retried_after_a_write_and_the_last_actual_level_wins() {
        let first = check(write(), Ok(Level::AwaitingRead(29)));
        assert_eq!(first.op, Operation::Read(0));
        assert!(matches!(
            first.resolve(Ok(Level::Confirmed(29))),
            Next::Finish(Ok(29))
        ));
        let second = check(first, Err(Failure::Read));
        let third = check(second, Ok(Level::Confirmed(50)));
        assert!(matches!(
            third.resolve(Ok(Level::Confirmed(29))),
            Next::Finish(Ok(29))
        ));
        assert!(matches!(
            third.resolve(Ok(Level::Confirmed(30))),
            Next::Finish(Ok(30))
        ));
        assert!(matches!(
            third.resolve(Err(Failure::Read)),
            Next::Finish(Err(Failure::Read))
        ));
        assert!(matches!(
            second.resolve(Err(Failure::Topology)),
            Next::Finish(Err(Failure::Topology))
        ));
        assert!(matches!(
            write().resolve(Err(Failure::Write)),
            Next::Finish(Err(Failure::Write))
        ));
        // Internal panels already return the supported step.
        assert!(matches!(
            write().resolve(Ok(Level::Confirmed(30))),
            Next::Finish(Ok(30))
        ));
    }

    #[test]
    fn pending_readbacks_yield_to_new_gestures_and_never_cross_a_reconnect() {
        let worker = Worker {
            shared: Arc::new(Shared::default()),
        };
        let a = Target { epoch: 20, id: 1 };
        let b = Target { epoch: 20, id: 2 };
        assert!(worker.refresh(20));
        assert!(matches!(worker.shared.take(), Work::Refresh(20)));
        let mut read = check(write(), Ok(Level::AwaitingRead(29)));
        read.due = Instant::now() + Duration::from_secs(10);
        worker.shared.verify(a, read);
        worker.shared.verify(b, read);
        assert!(worker.apply(20, 2, &[(a, 25)]));
        worker.shared.verify(a, read);
        {
            let q = worker.shared.queue.lock().unwrap();
            assert!(q.edits[&a].due < q.edits[&b].due);
            assert_eq!(q.edits[&a].op, Operation::Write);
            assert_eq!(q.edits[&b].op, Operation::Read(0));
        }
        let Work::Edit(first, edit) = worker.shared.take() else {
            panic!()
        };
        assert_eq!((first, edit.serial, edit.value), (a, 2, 25));
        assert!(worker.refresh(21));
        worker.shared.verify(b, read);
        assert!(matches!(worker.shared.take(), Work::Refresh(21)));
        assert!(worker.shared.queue.lock().unwrap().edits.is_empty());
    }

    #[test]
    fn deferred_first_wheel_is_scoped_to_discovery_and_screen() {
        let mut control = Control::default();
        control.defer(Deferred {
            epoch: 1,
            screen: 8,
            x: 0,
            y: 0,
            adjustment: brightness::Adjustment::new(5),
        });
        control.defer(Deferred {
            epoch: 1,
            screen: 8,
            x: 0,
            y: 0,
            adjustment: brightness::Adjustment::new(10),
        });
        control.defer(Deferred {
            epoch: 1,
            screen: 9,
            x: 100,
            y: 0,
            adjustment: brightness::Adjustment::new(-5),
        });
        control.defer(Deferred {
            epoch: 2,
            screen: 8,
            x: 0,
            y: 0,
            adjustment: brightness::Adjustment::new(5),
        });
        assert_eq!(control.deferred.len(), 3);
        assert_eq!(control.deferred[0].adjustment.apply(50), 65);
        assert_eq!(control.deferred[1].adjustment.apply(50), 45);
        assert_eq!(control.deferred[2].adjustment.apply(50), 55);
    }
}
