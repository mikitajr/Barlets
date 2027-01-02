//! Only an installed copy with a confirmed setup choice can send statistics.
//! No resident thread, polling or filesystem writes on pointer movement.
use super::{Action, Host, Page, Update, now};
use barlets::usage::{Module, Session, Submission};
use windows_sys::Win32::UI::WindowsAndMessaging::SetTimer;

pub(super) const T_REPORT: usize = 25;

fn category(page: Page) -> Option<Module> {
    Some(match page {
        Page::Media => Module::Player,
        Page::Limits => Module::Limits,
        Page::Battery => Module::Devices,
        Page::Speed => Module::Speed,
        Page::Downloads => Module::Downloads,
        Page::Mixer => Module::Mixer,
        Page::Settings => Module::Settings,
        Page::Notice | Page::Strip(_) | Page::Timers | Page::Brightness | Page::System => {
            return None;
        }
    })
}

impl Host {
    pub(super) fn restore_usage(&mut self) {
        self.usage = Session::resume(
            self.ui.program.installed,
            barlets::storage::PREVIEW || self.mode.isolated(),
            now(),
        )
        .map(Box::new);
        self.arm_usage();
    }

    fn arm_usage(&self) {
        if let Some(session) = &self.usage {
            // The controller kills this timer on delivery. While opted out no
            // timer exists, even when the network is down or the app resumes.
            unsafe {
                SetTimer(self.control.raw, T_REPORT, session.delay_ms(now()), None);
            }
        }
    }

    pub(super) fn usage_action(&mut self, action: Action) {
        if self.usage.is_none() {
            return;
        }
        let module = match action {
            Action::CopyTrack(_) | Action::Control(_) | Action::Seek(_) => Module::Player,
            Action::Refresh(_) => Module::Limits,
            Action::RunSpeed | Action::StopSpeed | Action::SpeedPage(_) => Module::Speed,
            Action::Download(_) => Module::Downloads,
            Action::Tab(_)
            | Action::GoTo(_)
            | Action::Detail(_)
            | Action::Back
            | Action::StyleFor(_)
            | Action::WidgetSettings(_) => Module::Settings,
            Action::ReadDevices | Action::NextDevices => Module::Devices,
            Action::UseOutput(_) | Action::Outputs(_) => Module::Mixer,
            _ => return,
        };
        self.used(module);
    }

    pub(super) fn opened(&mut self, page: Page) {
        if let Some(module) = category(page) {
            self.used(module);
        }
    }
    pub(super) fn used(&mut self, module: Module) {
        if let Some(s) = self.usage.as_mut()
            && s.used(now(), module)
        {
            self.arm_usage();
        }
    }

    pub(super) fn usage_tick(&mut self) {
        if let Some(packet) = self.usage.as_mut().and_then(|s| s.tick(now())) {
            let relay = self.tx.clone();
            // The reserved report stays on disk if thread creation fails or
            // the app exits before receiving the acknowledgement.
            let _ = std::thread::Builder::new()
                .name("daily-report".into())
                .spawn(move || {
                    if let Some(sent) = packet.send() {
                        relay.post(Update::Reported(sent));
                    }
                });
        }
        self.arm_usage();
    }

    pub(super) fn usage_confirmed(&mut self, sent: Submission) {
        if let Some(s) = self.usage.as_mut() {
            s.acknowledge(sent);
            self.arm_usage();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn background_views_never_count_as_an_interaction() {
        assert!(category(Page::Notice).is_none());
        for w in barlets::layout::ALL {
            assert!(category(Page::Strip(w)).is_none());
        }
        let mut mask = Module::Microphone as u8;
        for page in [
            Page::Media,
            Page::Limits,
            Page::Battery,
            Page::Speed,
            Page::Downloads,
            Page::Mixer,
            Page::Settings,
        ] {
            let bit = category(page).unwrap() as u8;
            assert_eq!(mask & bit, 0);
            mask |= bit;
        }
        assert_eq!(mask, 255);
    }
}
