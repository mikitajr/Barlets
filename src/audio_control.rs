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

#[derive(Default)]
pub(super) struct Controls {
    binding: Binding,
    key: Option<hotkey::Registration>,
    worker: Option<worker::Mixer>,
    drag: Option<(Id, R)>,
    wheel: Option<(Id, i32)>,
}
impl Host {
    pub(super) fn stop_audio(&mut self) {
        self.release_slider();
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
            self.ui.cfg.microphone,
            self.mode.demo,
        ) else {
            return;
        };
        self.release_slider();
        self.controls.wheel = None;
        self.controls.worker = None;
        self.ui.audio_page = 0;
        self.ui.audio = Default::default();
        self.ui.loading_audio = scope != Scope::Off;
        if scope != Scope::Off {
            self.controls.worker = Some(worker::Mixer::start(
                self.tx.clone(),
                epoch,
                scope == Scope::Mic,
            ));
        } else {
            // A completed operation needs no refresh without a visible binding.
            // An outstanding write still owns the gate until MicResult arrives.
            self.ui.mic_pending.snapshot_ready();
        }
        if self.ui.cfg.microphone {
            self.repaint_widget(Widget::Microphone);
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
        self.ui.receive_audio(snapshot, ok);
        if dragged
            .is_some_and(|(id, previous)| previous.is_none() || self.ui.slider_row(id) != previous)
        {
            self.release_slider();
        }
        if self
            .controls
            .wheel
            .is_some_and(|(id, _)| !self.ui.slider_present(id))
        {
            self.controls.wheel = None;
        }
        if matches!(self.fly.focus, Some(Action::Level(id) | Action::Mute(id))
            if !self.ui.slider_present(id) && self.ui.audio.mic.as_ref().is_none_or(|mic| mic.id != id))
        {
            self.fly.focus = None;
        }
        if size.is_some_and(|s| self.ui.size(self.page) != s) {
            self.place_card(false)
        }
        if self.ui.cfg.microphone {
            self.repaint_widget(Widget::Microphone);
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
        let direct = mic
            && matches!(value, Value::Mute(_))
            && (self.ui.cfg.microphone
                || (self.page == Some(Page::Settings) && self.ui.section == Section::Sound));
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
        if !mic && !self.ui.slider_present(id) {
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
        }
        if mic {
            self.repaint_widget(Widget::Microphone);
        }
        self.fly.repaint();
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
        let Some(Action::Level(id)) = self
            .fly
            .hits
            .hit(dip(pt.x, self.fly.dpi), dip(pt.y, self.fly.dpi))
        else {
            return;
        };
        let delta = (w >> 16) as i16 as i32
            + self
                .controls
                .wheel
                .filter(|(old, _)| *old == id)
                .map_or(0, |(_, n)| n);
        self.controls.wheel = Some((id, delta % 120));
        if delta / 120 != 0 {
            self.nudge(id, delta / 120)
        }
    }
    fn release_slider(&mut self) {
        if self.controls.drag.take().is_some() && unsafe { GetCapture() } == self.fly.raw {
            unsafe {
                ReleaseCapture();
            }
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
