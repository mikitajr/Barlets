//! Main-thread commands only. Quota collection continues through the existing refresh path.
use super::*;
use barlets::insights::Command;

impl Host {
    pub(super) fn insight_action(&mut self, command: Command) {
        match command {
            Command::Evidence(_) => {}
            Command::ToggleForecast => {
                self.ui.cfg.quota_forecast = !self.ui.cfg.quota_forecast;
                self.save();
                self.fly.repaint();
            }
            Command::ToggleAlerts => {
                self.ui.cfg.reset_alerts = !self.ui.cfg.reset_alerts;
                self.save();
                self.fly.repaint();
            }
            Command::Bell(_) => {
                if self.ui.insights.command(command, &self.ui.data, now()) {
                    self.fly.repaint();
                }
            }
        }
    }
}
