//! Discovery, quota imports and device refresh have different owners. Each
//! control waits for the corresponding reply, including one already in flight.
use super::*;

pub(super) const T_REFRESH: usize = 24;
#[derive(Default)]
pub(super) struct Scans {
    pub ai: bool,
    pub music: bool,
    pub quota: Option<usize>,
}
impl Host {
    pub(super) fn refresh_clock(&self) {
        unsafe {
            KillTimer(self.control.raw, T_REFRESH);
            if let Some(ms) = self.page.and_then(|_| self.fly.hits.refresh_delay()) {
                SetTimer(self.control.raw, T_REFRESH, ms, None);
            }
        }
    }
    pub(super) fn discover_ai(&mut self) {
        if !self.scans.ai {
            self.scans.ai = self.tx.discover();
        }
    }
    pub(super) fn discover_music(&mut self) {
        if !self.scans.music {
            self.scans.music = self.tx.discover_players();
        }
    }
    pub(super) fn refresh_list(&mut self, action: Action) {
        if !self.ui.refreshes.start(action) {
            return;
        }
        self.ui.status.clear();
        let demo = self.mode.demo;
        let running = match action {
            Action::Rescan if !demo => {
                self.discover_ai();
                self.scans.ai
            }
            Action::RefreshMusic if !demo => {
                self.discover_music();
                self.scans.music
            }
            Action::ReadDevices if !demo => {
                self.ui.probing |= self.hardware.as_mut().is_some_and(Hardware::refresh);
                self.ui.probing
            }
            _ => false,
        };
        if !running {
            self.ui.refreshes.finish(action, demo);
        }
        self.fly.repaint();
    }
    pub(super) fn refresh(&mut self, manual: Option<usize>) {
        if self.ui.refreshing {
            return;
        }
        if let Some(i) = manual {
            if !self.ui.refreshes.start(Action::Refresh(i)) {
                return;
            }
            self.fly.repaint();
        }
        if self.mode.isolated() {
            if let Some(i) = manual {
                self.ui.refreshes.finish(Action::Refresh(i), self.mode.demo);
            }
            return;
        }
        let epoch = now();
        let due = self.ui.refresh_delays(epoch, self.attempts);
        let mut list = Vec::new();
        for (i, &(id, name)) in CLIENTS.iter().take(2).enumerate() {
            let run = if let Some(provider) = manual {
                self.ui.commands[i]
                    && self.ui.clients.contains(&name)
                    && (i == provider
                        || (provider == usize::MAX && self.ui.cfg.provider_visible(id)))
            } else {
                due[i] == Some(0)
            };
            if run {
                self.attempts[i] = epoch;
                list.push(id);
            }
        }
        self.ui.refreshing = !list.is_empty() && self.tx.refresh(list);
        if self.ui.refreshing {
            self.scans.quota = manual;
        } else if let Some(i) = manual {
            self.ui.refreshes.finish(Action::Refresh(i), false);
        }
    }
}
