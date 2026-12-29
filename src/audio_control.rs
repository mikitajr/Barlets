//! Mixer interactions are scoped to one popup generation. A delayed worker reply
//! cannot replace newer edits or attach an old app's controls to a fresh popup.
use super::*;
use barlets::{
    canvas::{R, dip},
    mixer::{self, Id, Value},
};

#[derive(Default)]
pub(super) struct Controls {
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
    pub(super) fn start_audio(&mut self) {
        if !self.mode.demo {
            self.ui.loading_audio = true;
            self.controls.worker = Some(worker::Mixer::start(self.tx.clone(), self.popup_epoch));
        }
    }
    pub(super) fn audio_update(
        &mut self,
        epoch: usize,
        serial: u64,
        snapshot: mixer::Snapshot,
        ok: bool,
    ) {
        if self.page != Some(Page::Mixer)
            || self.popup_epoch != epoch
            || !self
                .controls
                .worker
                .as_ref()
                .is_some_and(|w| w.accepts(serial))
        {
            return;
        }
        let size = self.ui.size(self.page);
        if self
            .controls
            .drag
            .is_some_and(|(id, _)| snapshot.get(id).is_none())
        {
            self.release_slider();
        }
        let was_loading = self.ui.loading_audio;
        self.ui.loading_audio = false;
        self.ui.audio = snapshot;
        self.ui.audio_page = self.ui.audio_page.min(self.ui.audio_pages() - 1);
        if self.ui.size(self.page) != size {
            self.place_card(false)
        }
        if !ok {
            self.message(if was_loading {
                "Микшер недоступен"
            } else {
                "Не удалось изменить громкость"
            });
        }
        self.fly.repaint();
    }
    fn edit_channel(&mut self, id: Id, value: Value) {
        if self.page != Some(Page::Mixer) || self.mode.isolated() && !self.mode.demo {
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
            self.message("Микшер недоступен");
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
