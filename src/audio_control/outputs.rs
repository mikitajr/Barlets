//! The secondary view and its replies live only for this open mixer.
use super::*;
use barlets::{
    mixer::{Outputs, SwitchResult},
    view::OutputMenu,
};

impl Host {
    pub(crate) fn browse_outputs(&mut self, open: bool) {
        if open && self.page == Some(Page::Settings) && self.ui.section == Section::Sound {
            self.record_nav(nav::NavTarget::Card {
                page: Page::Mixer,
                outputs: true,
            });
            self.open(Page::Mixer);
            self.set_outputs(true);
            return;
        }
        if self.page != Some(Page::Mixer) {
            return;
        }
        if !open && self.ui.outputs.is_some() && self.outputs_from_settings() {
            self.navigate_step(true);
            return;
        }
        if self.ui.outputs.is_some() != open {
            let _ = self.record_nav(nav::NavTarget::Card {
                page: Page::Mixer,
                outputs: open,
            });
        }
        self.set_outputs(open);
    }
    pub(crate) fn set_outputs(&mut self, open: bool) {
        if self.page != Some(Page::Mixer) {
            return;
        }
        self.release_slider();
        self.controls.wheel = None;
        self.ui.status.clear();
        self.down = None;
        self.fly.focus = None;
        if !open {
            self.ui.outputs = None;
            if let Some(worker) = &mut self.controls.worker {
                worker.browse(false);
            }
            self.fly.focus = Some(Action::Outputs(true));
        } else if self.mode.demo {
            let mut menu = OutputMenu::example();
            menu.data.current = self.ui.audio.output.as_ref().map(|d| d.id);
            menu.reveal_current(self.ui.max_height);
            self.ui.outputs = Some(menu);
        } else {
            let loading = self
                .controls
                .worker
                .as_mut()
                .is_some_and(|w| w.browse(true));
            self.ui.outputs = Some(OutputMenu {
                loading,
                ..Default::default()
            });
            if !loading {
                self.message(barlets::tr!(audio_outputs_failed))
            }
        }
        self.place_card(false)
    }
    pub(crate) fn switch_output(&mut self, id: Id) {
        if self.page != Some(Page::Mixer) {
            return;
        }
        let Some(menu) = &mut self.ui.outputs else {
            return;
        };
        let Some(req) = menu.request(id, self.ui.max_height) else {
            return;
        };
        if self.mode.demo {
            // The test/demo mixer cannot obtain an operating-system endpoint key.
            if let Some(output) = &mut self.ui.audio.output
                && let Some(entry) = menu.data.entries.iter().find(|e| e.id == id)
            {
                output.id = entry.id;
                output.name = entry.name.clone();
            }
            self.browse_outputs(false);
        } else if !self.mode.isolated()
            && self.controls.worker.as_ref().is_some_and(|w| w.select(req))
        {
            menu.pending = Some(id);
            self.ui.status.clear();
            self.fly.repaint();
        } else {
            self.message(barlets::tr!(audio_switch_unavailable));
        }
    }
    pub(crate) fn output_update(
        &mut self,
        epoch: usize,
        ticket: u64,
        data: Outputs,
        result: Option<SwitchResult>,
    ) {
        if self.page != Some(Page::Mixer)
            || !self.controls.binding.accepts(epoch)
            || !self
                .controls
                .worker
                .as_ref()
                .is_some_and(|w| w.browsing(ticket))
        {
            return;
        }
        let Some(menu) = &mut self.ui.outputs else {
            return;
        };
        if menu.data != data {
            // A reordered device list invalidates any key focus or press
            // originating on a row before the change.
            if matches!(self.fly.focus, Some(Action::UseOutput(_))) {
                self.fly.focus = None;
            }
            if matches!(self.down, Some((_, Action::UseOutput(_)))) {
                self.down = None;
            }
        }
        menu.data = data;
        if menu.loading {
            menu.loading = false;
            menu.reveal_current(self.ui.max_height);
        }
        menu.page = menu.page.min(menu.pages(self.ui.max_height) - 1);
        if let Some(result) = result {
            let target = menu.pending.take();
            match result {
                SwitchResult::Applied if target.is_some() && menu.data.current == target => {
                    self.ui.audio_page = 0;
                    self.browse_outputs(false);
                    return;
                }
                SwitchResult::Applied | SwitchResult::Changed => {
                    self.message(barlets::tr!(audio_outputs_changed))
                }
                SwitchResult::Failed => self.message(barlets::tr!(audio_switch_failed)),
                SwitchResult::Unsupported => self.message(barlets::tr!(audio_switch_in_settings)),
            }
        }
        self.place_card(false)
    }
    pub(crate) fn sound_settings(&mut self) {
        if self.page != Some(Page::Mixer) || self.ui.outputs.is_none() || self.mode.isolated() {
            return;
        }
        // No endpoint names or other user data can be inserted into the URI.
        let result = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                self.fly.raw,
                null(),
                wide("ms-settings:sound").as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        if (result as isize) <= 32 {
            self.message(barlets::tr!(audio_settings_failed))
        }
    }
}
