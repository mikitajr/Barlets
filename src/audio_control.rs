//! Audio interactions are scoped to a binding generation. Only a pinned mic or
//! the Sound page keeps a capture-volume callback after closing the mixer.
mod binding;
mod hotkey;
mod outputs;
use super::*;
use barlets::{
    canvas::{R, dip},
    mixer::{self, Id, Value},
    view::MicPending,
};
use binding::{Binding, Scope};
use std::time::{Duration, Instant};

pub(super) const T_MIXER_SETTLE: usize = 29;
const HOLD_WINDOW: Duration = Duration::from_millis(360);
const WHEEL_IDLE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug)]
struct ChannelHold {
    id: Id,
    level: Option<u8>,
    muted: Option<bool>,
    until: Instant,
}

#[derive(Default)]
pub(super) struct Controls {
    binding: Binding,
    worker: Option<worker::Mixer>,
    drag: Option<(Id, R)>,
    wheel: Option<(Id, i32, Instant)>,
    holds: Vec<ChannelHold>,
}
impl Controls {
    fn hold(&mut self, id: Id, value: Value, now: Instant) {
        let until = now + HOLD_WINDOW;
        if let Some(entry) = self.holds.iter_mut().find(|h| h.id == id) {
            match value {
                Value::Level(v) => entry.level = Some(v),
                Value::Mute(m) => entry.muted = Some(m),
            }
            entry.until = until;
        } else {
            self.holds.push(ChannelHold {
                id,
                level: match value {
                    Value::Level(v) => Some(v),
                    Value::Mute(_) => None,
                },
                muted: match value {
                    Value::Mute(m) => Some(m),
                    Value::Level(_) => None,
                },
                until,
            });
        }
    }

    fn extend_hold(&mut self, id: Id, now: Instant) {
        if let Some(entry) = self.holds.iter_mut().find(|h| h.id == id) {
            entry.until = now + HOLD_WINDOW;
        }
    }

    fn apply_holds(&mut self, snapshot: &mut mixer::Snapshot, now: Instant) {
        let dragging = self.drag.map(|(id, _)| id);
        self.holds
            .retain(|h| (now < h.until || dragging == Some(h.id)) && snapshot.get(h.id).is_some());
        for hold in &self.holds {
            if let Some(level) = hold.level {
                let _ = snapshot.change(hold.id, Value::Level(level));
            }
            if let Some(muted) = hold.muted {
                let _ = snapshot.change(hold.id, Value::Mute(muted));
            }
        }
    }

    fn next_settle_ms(&mut self, now: Instant) -> Option<u32> {
        let dragging = self.drag.map(|(id, _)| id);
        self.holds
            .retain(|h| now < h.until || dragging == Some(h.id));
        if dragging.is_some() {
            return Some(120);
        }
        self.holds
            .iter()
            .map(|h| h.until.saturating_duration_since(now).as_millis().max(1) as u32)
            .min()
    }

    fn wheel_steps(&mut self, id: Id, raw_delta: i16, now: Instant) -> i32 {
        let prev = self
            .wheel
            .filter(|(old, _, at)| *old == id && now.saturating_duration_since(*at) < WHEEL_IDLE)
            .map_or(0, |(_, n, _)| n);
        let total = prev + i32::from(raw_delta);
        self.wheel = Some((id, total % 120, now));
        total / 120
    }
}
impl Host {
    pub(super) fn stop_audio(&mut self) {
        self.release_slider();
        unsafe {
            KillTimer(self.control.raw, T_MIXER_SETTLE);
        }
        self.controls = Controls::default();
        self.ui.audio_page = 0;
        self.ui.loading_audio = false;
        if !self.mode.demo {
            self.ui.audio = Default::default();
        }
    }
    pub(super) fn sync_audio(&mut self) {
        if self.page != Some(Page::Mixer) {
            self.ui.outputs = None;
        }
        let sound = self.page == Some(Page::Settings) && self.ui.section == Section::Sound;
        let Some((epoch, scope)) = self.controls.binding.reconcile(
            self.page == Some(Page::Mixer),
            sound,
            self.ui.cfg.speaker || self.ui.cfg.mixer_readout(),
            self.ui.cfg.microphone,
            self.mode.demo,
        ) else {
            return;
        };
        self.release_slider();
        unsafe {
            KillTimer(self.control.raw, T_MIXER_SETTLE);
        }
        self.controls.wheel = None;
        self.controls.holds.clear();
        self.controls.worker = None;
        self.ui.audio_page = 0;
        self.ui.audio = Default::default();
        self.ui.loading_audio = scope != Scope::Off;
        if scope != Scope::Off {
            self.controls.worker = Some(worker::Mixer::start(
                self.tx.clone(),
                epoch,
                scope.audio_scope(),
            ));
        } else {
            // A completed operation needs no refresh without a visible binding.
            // An outstanding write still owns the gate until MicResult / SpeakerResult arrives.
            self.ui.mic_pending.snapshot_ready();
            self.ui.speaker_pending.snapshot_ready();
        }
        if self.ui.cfg.microphone {
            self.repaint_widget(Widget::Microphone);
        }
        if self.ui.cfg.speaker {
            self.repaint_widget(Widget::Speaker);
        }
        if self.ui.cfg.mixer_readout() {
            self.repaint_widget(Widget::Mixer);
        }
    }
    pub(super) fn audio_update(
        &mut self,
        epoch: usize,
        serial: u64,
        mut snapshot: mixer::Snapshot,
        ok: bool,
    ) {
        let failed_open = !ok && serial == 0 && self.ui.loading_audio;
        if !self.controls.binding.accepts(epoch)
            || !(failed_open
                || self
                    .controls
                    .worker
                    .as_ref()
                    .is_some_and(|w| w.accepts(serial)))
        {
            return;
        }
        let mixer = self.page == Some(Page::Mixer);
        let size = mixer.then(|| self.ui.size(self.page));
        let dragged = self
            .controls
            .drag
            .map(|(id, _)| (id, self.ui.slider_row(id)));
        if failed_open {
            // A refresh may have queued during startup. The failed worker
            // cannot answer it, so this initial error is terminal for its epoch.
            self.controls.worker = None;
        }
        // The session callback may still carry a pre-scroll master value.
        // Leave app sliders and a newly selected output completely independent.
        if self.controls.drag.is_none()
            && let Some(level) = self.master.pending_level()
            && let (Some(old), Some(incoming)) = (&self.ui.audio.output, &mut snapshot.output)
            && old.id == incoming.id
        {
            incoming.volume = level;
        }
        if !ok {
            self.controls.holds.clear();
            unsafe {
                KillTimer(self.control.raw, T_MIXER_SETTLE);
            }
        } else {
            self.controls.apply_holds(&mut snapshot, Instant::now());
        }
        self.ui.receive_audio(snapshot, ok);
        if dragged
            .is_some_and(|(id, previous)| previous.is_none() || self.ui.slider_row(id) != previous)
        {
            self.release_slider();
        }
        if self
            .controls
            .wheel
            .is_some_and(|(id, _, _)| !self.ui.slider_present(id))
        {
            self.controls.wheel = None;
        }
        if matches!(self.fly.focus, Some(Action::Level(id) | Action::Mute(id))
            if !self.ui.slider_present(id)
                && self.ui.audio.mic.as_ref().is_none_or(|mic| mic.id != id)
                && self.ui.audio.output.as_ref().is_none_or(|out| out.id != id))
        {
            self.fly.focus = None;
        }
        if size.is_some_and(|s| self.ui.size(self.page) != s) {
            self.place_card(false)
        }
        if self.ui.cfg.microphone {
            self.repaint_widget(Widget::Microphone);
        }
        if self.ui.cfg.speaker {
            self.repaint_widget(Widget::Speaker);
        }
        if self.ui.cfg.mixer_readout() {
            self.repaint_widget(Widget::Mixer);
        }
        if !(mixer || self.page == Some(Page::Settings) && self.ui.section == Section::Sound) {
            return;
        }
        if !ok {
            self.message(if failed_open {
                barlets::tr!(audio_mixer_offline)
            } else {
                barlets::tr!(audio_volume_failed)
            });
        }
        self.fly.repaint();
    }
    fn edit_channel(&mut self, id: Id, value: Value) {
        let mic = self.ui.audio.mic.as_ref().is_some_and(|c| c.id == id);
        let speaker_mute = !mic
            && matches!(value, Value::Mute(_))
            && self.ui.audio.output.as_ref().is_some_and(|c| c.id == id);
        let sound_page = self.page == Some(Page::Settings) && self.ui.section == Section::Sound;
        let direct =
            (mic && matches!(value, Value::Mute(_)) && (self.ui.cfg.microphone || sound_page))
                || (speaker_mute && (self.ui.cfg.speaker || sound_page));
        if (self.page != Some(Page::Mixer) && !direct) || (self.mode.isolated() && !self.mode.demo)
        {
            return;
        }
        self.used(if mic {
            barlets::usage::Module::Microphone
        } else {
            barlets::usage::Module::Mixer
        });
        // Never paint a muted microphone until Core Audio has confirmed the change.
        if mic && !self.mode.demo {
            let Value::Mute(mute) = value else { return };
            if !self.ui.mic_pending.begin(MicPending::Button) {
                return;
            }
            if !self
                .controls
                .worker
                .as_mut()
                .is_some_and(|w| w.microphone(id, Some(mute)))
            {
                self.mic_result(None);
                return;
            }
            self.repaint_widget(Widget::Microphone);
            self.fly.repaint();
            return;
        }
        // Mirror microphone confirmation for global output mute, preserving master
        // volume and every per-app session volume untouched.
        if speaker_mute && !self.mode.demo {
            let Value::Mute(mute) = value else { return };
            if !self.ui.speaker_pending.begin(MicPending::Button) {
                return;
            }
            if !self
                .controls
                .worker
                .as_mut()
                .is_some_and(|w| w.speaker(id, Some(mute)))
            {
                self.speaker_result(None);
                return;
            }
            if self.ui.cfg.speaker {
                self.repaint_widget(Widget::Speaker);
            }
            self.fly.repaint();
            return;
        }
        if !mic && !speaker_mute && !self.ui.slider_present(id) {
            return;
        }
        let before = self.ui.audio.get(id).map(|c| (c.volume, c.muted));
        let Some(edit) = self.ui.audio.change(id, value) else {
            return;
        };
        if !self.mode.demo
            && !self
                .controls
                .worker
                .as_mut()
                .is_some_and(|w| w.change(edit))
        {
            if let Some((vol, mute)) = before {
                self.ui.audio.change(id, Value::Level(vol));
                self.ui.audio.change(id, Value::Mute(mute));
            }
            self.message(barlets::tr!(audio_mixer_offline));
        } else if !mic && !speaker_mute {
            let now = Instant::now();
            self.controls.hold(id, edit.value, now);
            self.arm_mixer_settle(now);
        }
        if mic {
            self.repaint_widget(Widget::Microphone);
        }
        if speaker_mute && self.ui.cfg.speaker {
            self.repaint_widget(Widget::Speaker);
        }
        self.fly.repaint();
    }
    fn refresh_speaker(&self) {
        if self.ui.cfg.speaker {
            self.repaint_widget(Widget::Speaker);
        }
        if self.page == Some(Page::Mixer)
            || self.page == Some(Page::Settings) && self.ui.section == Section::Sound
        {
            self.fly.repaint();
        }
    }
    pub(crate) fn speaker_result(&mut self, muted: Option<bool>) {
        if !matches!(
            self.ui.speaker_pending,
            MicPending::Button | MicPending::Shortcut
        ) {
            return;
        }
        let waiting = self
            .controls
            .worker
            .as_mut()
            .is_some_and(worker::Mixer::refresh_render);
        if !waiting && self.controls.worker.is_some() {
            self.ui.audio.output = None;
        }
        let origin = self.ui.speaker_pending.completed(waiting);
        self.refresh_speaker();
        if origin == Some(MicPending::Button)
            && muted.is_none()
            && (self.page == Some(Page::Mixer)
                || self.page == Some(Page::Settings) && self.ui.section == Section::Sound)
        {
            self.message(barlets::tr!(audio_speaker_failed));
        } else if muted.is_none()
            && (self.ui.notice.is_none()
                || matches!(
                    self.ui.notice,
                    Some(barlets::notice::Notice::Speaker { .. })
                ))
        {
            self.show_notice(barlets::notice::Notice::Speaker { muted });
        }
    }
    fn arm_mixer_settle(&mut self, now: Instant) {
        if let Some(ms) = self.controls.next_settle_ms(now) {
            unsafe {
                SetTimer(self.control.raw, T_MIXER_SETTLE, ms, None);
            }
        }
    }
    pub(super) fn settle_mixer(&mut self) {
        let now = Instant::now();
        if let Some(ms) = self.controls.next_settle_ms(now) {
            unsafe {
                SetTimer(self.control.raw, T_MIXER_SETTLE, ms, None);
            }
            return;
        }
        if !self.mode.demo
            && let Some(worker) = self.controls.worker.as_mut()
        {
            let _ = worker.reconcile();
        }
    }
    pub(super) fn mute(&mut self, id: Id) {
        if let Some(c) = self.ui.audio.get(id) {
            self.edit_channel(id, Value::Mute(!c.muted))
        }
    }
    pub(super) fn nudge(&mut self, id: Id, steps: i32) {
        if let Some(c) = self.ui.audio.get(id) {
            let next = i32::from(c.volume) + steps * i32::from(self.ui.cfg.audio_step);
            self.edit_channel(id, Value::Level(next.clamp(0, 100) as u8))
        }
    }
    pub(super) fn audio_page(&mut self, index: usize) {
        self.release_slider();
        self.controls.wheel = None;
        self.ui.audio_page = index.min(self.ui.audio_pages() - 1);
        self.fly.focus = None;
        self.fly.repaint();
    }
    pub(super) fn mixer_wheel(&mut self, w: WPARAM, l: LPARAM) {
        // WM_MOUSEWHEEL is reported in screen coordinates. Do not send a volume
        // change to a keyboard-focused channel if the pointer is over empty space.
        let mut pt = POINT {
            x: l as i16 as i32,
            y: (l >> 16) as i16 as i32,
        };
        if unsafe { windows_sys::Win32::Graphics::Gdi::ScreenToClient(self.fly.raw, &mut pt) } == 0
        {
            return;
        }
        let dx = dip(pt.x, self.fly.dpi);
        let dy = dip(pt.y, self.fly.dpi);
        let raw_delta = (w >> 16) as i16;
        if let Some(menu) = &self.ui.outputs {
            if menu.pages(self.ui.max_height) > 1 {
                let step = -(raw_delta as isize).signum();
                let next = menu.page.saturating_add_signed(step);
                self.action(Action::OutputPage(next));
            }
            return;
        }
        let id = match self.fly.hits.hit(dx, dy) {
            Some(Action::Level(id)) => Some(id),
            _ => self.ui.mixer_wheel_channel(dx, dy),
        };
        if let Some(id) = id {
            let steps = self.controls.wheel_steps(id, raw_delta, Instant::now());
            if steps != 0 {
                self.nudge(id, steps);
            }
            return;
        }
        if self.ui.mixer_apps_header_hit(dx, dy) {
            let step = -(raw_delta as isize).signum();
            self.audio_page(self.ui.audio_page.saturating_add_signed(step));
        }
    }
    fn release_slider(&mut self) {
        if let Some((id, _)) = self.controls.drag.take() {
            if unsafe { GetCapture() } == self.fly.raw {
                unsafe {
                    ReleaseCapture();
                }
            }
            let now = Instant::now();
            self.controls.extend_hold(id, now);
            self.arm_mixer_settle(now);
        }
    }
    pub(super) fn slider_event(&mut self, msg: u32, l: LPARAM) -> bool {
        if msg == WM_LBUTTONDOWN
            && let Some(Action::Level(id)) = self.fly.hit(l)
            && let Some((rect, _)) = self
                .fly
                .hits
                .0
                .iter()
                .find(|(_, a)| *a == Action::Level(id))
        {
            self.down = None;
            self.fly.focus = Some(Action::Level(id));
            self.controls.drag = Some((id, *rect));
            unsafe {
                SetCapture(self.fly.raw);
            }
        }
        let Some((id, r)) = self.controls.drag else {
            return false;
        };
        match msg {
            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
                let x = dip(l as i16 as i32, self.fly.dpi);
                let value = mixer::slider(x, r.0, r.2);
                self.edit_channel(id, Value::Level(value));
                if msg == WM_LBUTTONUP {
                    self.release_slider();
                }
            }
            WM_CANCELMODE | WM_CAPTURECHANGED => self.release_slider(),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rapid_wheel_burst_holds_target_across_lagging_wasapi_echoes_and_settles() {
        let mut controls = Controls::default();
        let mut ui_audio = mixer::Snapshot::example();
        let app = ui_audio.sessions[0].id;
        ui_audio.change(app, Value::Level(50));
        let start = Instant::now();

        // Five rapid upward ticks (+5 each): 50 -> 55 -> 60 -> 65 -> 70 -> 75.
        for i in 1..=5 {
            let t = start + Duration::from_millis(i * 6);
            let steps = controls.wheel_steps(app, 120, t);
            assert_eq!(steps, 1);
            let next = (i32::from(ui_audio.get(app).unwrap().volume) + steps * 5) as u8;
            let edit = ui_audio.change(app, Value::Level(next)).unwrap();
            controls.hold(app, edit.value, t);
        }
        assert_eq!(ui_audio.get(app).unwrap().volume, 75);

        // Delayed OnSimpleVolumeChanged echoes from earlier ticks arrive with 55% and 60%.
        for (ms, stale) in [(45, 55), (85, 60), (140, 65)] {
            let mut incoming = mixer::Snapshot::example();
            incoming.change(app, Value::Level(stale));
            controls.apply_holds(&mut incoming, start + Duration::from_millis(ms));
            ui_audio = incoming;
            assert_eq!(
                ui_audio.get(app).unwrap().volume,
                75,
                "stale echo {stale}% at {ms}ms must not snap slider back"
            );
        }

        // Next wheel tick builds on 75% -> 80%, never on 55% or 60%.
        let t_next = start + Duration::from_millis(160);
        let steps = controls.wheel_steps(app, 120, t_next);
        assert_eq!(steps, 1);
        let next = (i32::from(ui_audio.get(app).unwrap().volume) + steps * 5) as u8;
        assert_eq!(next, 80);
        let edit = ui_audio.change(app, Value::Level(next)).unwrap();
        controls.hold(app, edit.value, t_next);
        assert!(
            controls
                .next_settle_ms(t_next + Duration::from_millis(100))
                .is_some()
        );

        // Once the quiet settle window expires, hardware truth (e.g. external 78%) is accepted.
        let settled_at = t_next + HOLD_WINDOW + Duration::from_millis(10);
        assert_eq!(controls.next_settle_ms(settled_at), None);
        let mut settled = mixer::Snapshot::example();
        settled.change(app, Value::Level(78));
        controls.apply_holds(&mut settled, settled_at);
        assert_eq!(settled.get(app).unwrap().volume, 78);
    }

    #[test]
    fn active_drag_holds_slider_until_release_and_wheel_idle_clears_remainder() {
        let mut controls = Controls::default();
        let mut snap = mixer::Snapshot::example();
        let app = snap.sessions[0].id;
        let t0 = Instant::now();
        controls.drag = Some((app, R(69, 225, 256, 24)));
        controls.hold(app, Value::Level(82), t0);

        // Even well past HOLD_WINDOW, an active mouse drag keeps the dragged value pinned.
        let late = t0 + Duration::from_secs(2);
        assert_eq!(controls.next_settle_ms(late), Some(120));
        snap.change(app, Value::Level(40));
        controls.apply_holds(&mut snap, late);
        assert_eq!(snap.get(app).unwrap().volume, 82);

        // Partial touchpad delta expires after WHEEL_IDLE so a later reverse scroll is crisp.
        assert_eq!(controls.wheel_steps(app, 60, t0), 0);
        assert_eq!(controls.wheel_steps(app, -120, t0 + WHEEL_IDLE), -1);
    }
}
