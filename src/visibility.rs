//! A visibility rule affects only the taskbar, never services or hotkeys.
use crate::{layout::Widget, storage::Settings, view::Ui};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Visibility {
    player: bool,
    battery: bool,
    microphone: bool,
    timers: bool,
    pub threshold: Threshold,
}
impl Default for Visibility {
    fn default() -> Self {
        // Only the microphone opts into recent-activity visibility by default.
        // Its independent master switch still decides whether to observe at all.
        Self {
            player: false,
            battery: false,
            microphone: true,
            timers: false,
            threshold: Threshold::default(),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Threshold {
    #[default]
    Low = 20,
    Third = 30,
    TwoFifths = 40,
    Half = 50,
}
impl Threshold {
    pub const ALL: [Self; 4] = [Self::Low, Self::Third, Self::TwoFifths, Self::Half];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Hidden,
    Always,
    Auto,
}

impl Settings {
    pub fn display_mode(&self, w: Widget) -> Mode {
        if !self.enabled(w) {
            Mode::Hidden
        } else if self.visibility.conditional(w) {
            Mode::Auto
        } else {
            Mode::Always
        }
    }
    pub fn set_display_mode(&mut self, w: Widget, mode: Mode) {
        let enabled = mode != Mode::Hidden;
        match w {
            Widget::Player => self.media = enabled,
            Widget::Battery => self.battery = enabled,
            Widget::Microphone => self.microphone = enabled,
            Widget::Timers => self.timers = enabled,
            _ => return,
        }
        if enabled {
            self.set_smart(w, mode == Mode::Auto);
        }
    }

    pub fn enabled(&self, widget: Widget) -> bool {
        match widget {
            Widget::Player => self.media,
            Widget::Limits => self.ai,
            Widget::Battery => self.battery,
            Widget::Speed => self.speed,
            Widget::Mixer => self.mixer,
            Widget::Microphone => self.microphone,
            Widget::Downloads => self.downloads,
            Widget::Speaker => self.speaker,
            Widget::Brightness => self.brightness,
            Widget::Timers => self.timers,
            Widget::System => self.system,
        }
    }

    pub fn smart(&self, widget: Widget) -> bool {
        self.enabled(widget) && self.visibility.conditional(widget)
    }

    pub fn set_smart(&mut self, w: Widget, automatic: bool) {
        let v = &mut self.visibility;
        match w {
            Widget::Player => v.player = automatic,
            Widget::Battery => v.battery = automatic,
            Widget::Microphone => v.microphone = automatic,
            Widget::Timers => v.timers = automatic,
            _ => {}
        }
    }

    pub fn show_battery(&self, percent: Option<u8>) -> bool {
        self.battery
            && (!self.visibility.battery
                || percent.is_some_and(|x| x <= self.visibility.threshold as u8))
    }
}
impl Visibility {
    pub fn conditional(self, w: Widget) -> bool {
        match w {
            Widget::Player => self.player,
            Widget::Battery => self.battery,
            Widget::Microphone => self.microphone,
            Widget::Timers => self.timers,
            _ => false,
        }
    }
}

impl Ui {
    pub fn timers_active(&self) -> bool {
        self.timers.countdown.running()
            || self.timers.alarm.enabled
            || self.timers.stopwatch.running()
    }

    pub fn should_show(&self, item: Widget) -> bool {
        self.cfg.enabled(item)
            && (!self.cfg.visibility.conditional(item)
                || match item {
                    Widget::Player => self.player_tracks().any(|t| t.playing),
                    Widget::Microphone => self.mic_recent,
                    Widget::Timers => self.timers_active(),
                    // Apply the battery rule to each live reading in devices_visible.
                    _ => true,
                })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_existing_enabled_microphone_gets_five_minute_mode_unless_the_user_chose_always() {
        let mut cfg = crate::storage::decode_settings(
            serde_json::json!({"microphone":true,"downloads":true}),
        );
        assert_eq!(cfg.display_mode(Widget::Microphone), Mode::Auto);
        assert_eq!(cfg.display_mode(Widget::Downloads), Mode::Always);
        cfg.set_display_mode(Widget::Microphone, Mode::Always);
        let wire = serde_json::to_value(&cfg).unwrap();
        let reread = crate::storage::decode_settings(wire);
        assert_eq!(reread.display_mode(Widget::Microphone), Mode::Always);
        assert_eq!(
            Settings::first_run().display_mode(Widget::Microphone),
            Mode::Hidden
        );
    }
    #[test]
    fn strip_visibility_preserves_the_access_point() {
        let mut ui = Ui::default();
        for w in [
            Widget::Microphone,
            Widget::Player,
            Widget::Downloads,
            Widget::Timers,
            Widget::Battery,
        ] {
            ui.cfg.set_smart(w, true);
        }
        assert!(!ui.should_show(Widget::Player));
        ui.track.source = Some(crate::model::Kind::Browser);
        ui.track.playing = true;
        assert!(ui.should_show(Widget::Player));
        ui.cfg.media = false;
        assert!(!ui.should_show(Widget::Player));
        assert!(ui.should_show(Widget::Downloads));
        ui.mic_recent = true;
        assert!(!ui.should_show(Widget::Microphone));
        ui.cfg.microphone = true;
        assert!(ui.should_show(Widget::Microphone));
        ui.mic_recent = false;
        assert!(!ui.should_show(Widget::Microphone));
        ui.cfg.timers = true;
        assert!(!ui.should_show(Widget::Timers));
        ui.timers.alarm.enabled = true;
        assert!(ui.should_show(Widget::Timers));
        assert!(ui.cfg.show_battery(Some(0)));
        assert!(ui.cfg.show_battery(Some(20)));
        assert!(!ui.cfg.show_battery(Some(21)));
        assert!(!ui.cfg.show_battery(None));
    }
}
