//! Discovery, quota imports and device refresh have different owners. Each
//! control waits for the corresponding reply, including one already in flight.
use super::*;

pub(super) const T_REFRESH: usize = 24;

fn switch_targets(ui: &Ui, epoch: i64, attempts: [i64; 2]) -> Vec<&'static str> {
    let due = ui.refresh_delays(epoch, attempts);
    CLIENTS
        .iter()
        .take(2)
        .enumerate()
        .filter_map(|(i, &(id, _))| {
            // A scheduled full read covers the next few seconds. Accept an
            // anonymous cache from a previous build, but not a named import.
            (due[i]? > 5
                && ui.data.iter().any(|s| {
                    s.provider == id
                        && s.profile
                            .as_ref()
                            .is_none_or(|p| p.active && barlets::quota::Profile::local_id(&p.id))
                }))
            .then_some(id)
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Scans {
    pub ai: bool,
    pub loading: bool,
    pub reload_queued: bool,
    pub music: bool,
    pub quota: Option<usize>,
    pub checking_accounts: bool,
    pub last_check: Option<std::time::Instant>,
    pub check_on_load: bool,
    pub user_scan: bool,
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
    pub(super) fn check_accounts(&mut self) {
        if self.mode.isolated()
            || self.scans.checking_accounts
            || self.ui.refreshing
            || self
                .scans
                .last_check
                .is_some_and(|last| last.elapsed().as_secs() < 20)
        {
            return;
        }
        let targets = switch_targets(&self.ui, now(), self.attempts);
        if !targets.is_empty() && self.tx.refresh(targets, true) {
            self.scans.checking_accounts = true;
            self.scans.last_check = Some(std::time::Instant::now());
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
                self.scans.user_scan = self.scans.ai;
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
        self.ui.refreshing = !list.is_empty() && self.tx.refresh(list, false);
        if self.ui.refreshing {
            self.scans.quota = manual;
            self.scans.last_check = Some(std::time::Instant::now());
        } else if let Some(i) = manual {
            self.ui.refreshes.finish(Action::Refresh(i), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use barlets::quota::Profile;

    #[test]
    fn card_checks_allow_upgrades_but_skip_named_imports_and_disabled_sources() {
        let t = 1_798_538_400;
        let mut ui = Ui::demo(t);
        ui.demo = false;
        ui.cfg.ai = true;
        ui.commands = [true, true];
        ui.cfg.refresh_mins = 10;
        ui.data.truncate(1);
        assert_eq!(
            switch_targets(&ui, t, [0; 2]),
            ["codex"],
            "v0.1.3 anonymous report"
        );
        ui.data[0].profile = Profile::new("imported", "External");
        ui.data[0].profile.as_mut().unwrap().active = true;
        assert!(switch_targets(&ui, t, [0; 2]).is_empty());
        ui.data[0].profile = Profile::new("local-00000000000000000000000000000001", "#1");
        ui.data[0].captured = t - 90;
        assert!(switch_targets(&ui, t, [0; 2]).is_empty());
        ui.data[0].profile.as_mut().unwrap().active = true;
        assert_eq!(switch_targets(&ui, t, [0; 2]), ["codex"]);
        assert!(
            switch_targets(&ui, t + 511, [0; 2]).is_empty(),
            "full update already due"
        );
        ui.refreshing = true;
        assert!(switch_targets(&ui, t, [0; 2]).is_empty());
        ui.refreshing = false;
        ui.cfg.refresh_mins = 0;
        assert!(switch_targets(&ui, t, [0; 2]).is_empty());
        ui.cfg.refresh_mins = 10;
        ui.commands[0] = false;
        assert!(switch_targets(&ui, t, [0; 2]).is_empty());
        ui.commands[0] = true;
        ui.cfg.ai = false;
        assert!(switch_targets(&ui, t, [0; 2]).is_empty());
    }
}
