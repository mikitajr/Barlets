//! Microphone feedback and one-shot toggling without a permanent audio worker.
use super::*;
use barlets::notice::Notice;

impl Host {
    pub(crate) fn toggle_mic_key(&mut self) {
        if self.ui.mic_busy() || !self.ui.mic_pending.begin(MicPending::Shortcut) {
            return;
        }
        self.used(barlets::usage::Module::Microphone);
        // Reuse a live binding. Keep its exact endpoint ID and toggle from
        // the worker's fresh GetMute reading, even if a callback is pending.
        if let Some(mic) = &self.ui.audio.mic
            && let Some(worker) = &mut self.controls.worker
        {
            if worker.microphone(mic.id, None) {
                self.refresh_mic();
            } else {
                self.mic_result(None);
            }
            return;
        }
        let tx = self.tx.clone();
        let task = std::thread::Builder::new()
            .name("mic-key".into())
            .spawn(move || {
                let result = mixer::Audio::toggle_microphone_once();
                tx.post(Update::MicResult(result));
            });
        if task.is_err() {
            self.mic_result(None);
        } else {
            self.refresh_mic();
        }
    }
    fn refresh_mic(&self) {
        if self.ui.cfg.microphone {
            self.repaint_widget(Widget::Microphone);
        }
        if self.page == Some(Page::Mixer)
            || self.page == Some(Page::Settings) && self.ui.section == Section::Sound
        {
            self.fly.repaint();
        }
    }
    pub(crate) fn mic_result(&mut self, muted: Option<bool>) {
        if !matches!(
            self.ui.mic_pending,
            MicPending::Button | MicPending::Shortcut
        ) {
            return;
        }
        // The issuing worker may have retired. Refresh the current epoch
        // with a new serial so queued, pre-write replies cannot unlock it.
        let waiting = self
            .controls
            .worker
            .as_mut()
            .is_some_and(worker::Mixer::refresh_capture);
        if !waiting && self.controls.worker.is_some() {
            self.ui.audio.mic = None;
        }
        let origin = self.ui.mic_pending.completed(waiting);
        self.refresh_mic();
        if origin == Some(MicPending::Button)
            && muted.is_none()
            && (self.page == Some(Page::Mixer)
                || self.page == Some(Page::Settings) && self.ui.section == Section::Sound)
        {
            self.message(barlets::tr!(audio_mic_failed));
        } else if (origin == Some(MicPending::Shortcut) || muted.is_none())
            && (self.ui.notice.is_none()
                || matches!(self.ui.notice, Some(Notice::Microphone { .. })))
        {
            self.show_notice(Notice::Microphone { muted });
        }
    }
}
