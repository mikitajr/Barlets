//! Visual presentation only. No device identities, readings, or permissions
//! to write to other displays are part of a portable appearance profile.
use super::{DeviceGlyph, TaskbarIcons, soft_setting};
use crate::layout::Widget;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrightnessIcon {
    #[default]
    Sun,
    Sunrise,
    Contrast,
    Display,
    Bulb,
    Iris,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimerIcon {
    #[default]
    Stopwatch,
    Clock,
    Hourglass,
    Alarm,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemIcon {
    #[default]
    Monitor,
    Processor,
    Pulse,
    Bars,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerIcon {
    #[default]
    Cover,
    Source,
    Record,
    Notes,
    Wave,
    Headphones,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gauge {
    #[default]
    Off,
    Line,
    Ring,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Reading {
    #[serde(deserialize_with = "soft_setting")]
    pub percent: bool,
    #[serde(deserialize_with = "soft_setting")]
    pub gauge: Gauge,
}

impl Reading {
    pub fn needs_level(self) -> bool {
        self.percent || self.gauge != Gauge::Off
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetStyle {
    #[serde(deserialize_with = "soft_setting")]
    pub brightness: BrightnessIcon,
    #[serde(deserialize_with = "soft_setting")]
    pub timers: TimerIcon,
    #[serde(deserialize_with = "soft_setting")]
    pub system: SystemIcon,
    #[serde(deserialize_with = "soft_setting")]
    pub player: PlayerIcon,
    // Empty choices follow the main device gallery until explicitly overridden.
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    pub speaker: Option<DeviceGlyph>,
    #[serde(
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    pub microphone: Option<DeviceGlyph>,
    #[serde(deserialize_with = "soft_setting")]
    pub light_level: Reading,
    #[serde(deserialize_with = "soft_setting")]
    pub mixer_level: Reading,
    #[serde(deserialize_with = "soft_setting")]
    pub speaker_level: Reading,
    #[serde(deserialize_with = "soft_setting")]
    pub mic_level: Reading,
    #[serde(deserialize_with = "soft_setting")]
    pub download_progress: Reading,
    #[serde(deserialize_with = "super::read_progress")]
    pub timer_time: bool,
    #[serde(deserialize_with = "super::read_progress")]
    pub timer_progress: bool,
    #[serde(deserialize_with = "soft_setting")]
    pub network_icon: bool,
    #[serde(deserialize_with = "soft_setting")]
    pub metrics: [bool; 3],
    #[serde(deserialize_with = "super::read_progress")]
    pub system_numbers: bool,
}

impl Default for WidgetStyle {
    fn default() -> Self {
        Self {
            brightness: BrightnessIcon::default(),
            timers: TimerIcon::default(),
            system: SystemIcon::default(),
            player: PlayerIcon::default(),
            speaker: None,
            microphone: None,
            light_level: Reading {
                percent: true,
                gauge: Gauge::Off,
            },
            mixer_level: Reading::default(),
            speaker_level: Reading::default(),
            mic_level: Reading::default(),
            download_progress: Reading {
                percent: false,
                gauge: Gauge::Ring,
            },
            timer_time: true,
            timer_progress: true,
            network_icon: false,
            metrics: [true; 3],
            system_numbers: true,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WidgetChange {
    Brightness(BrightnessIcon),
    Timers(TimerIcon),
    System(SystemIcon),
    Player(PlayerIcon),
    Speaker(DeviceGlyph),
    Microphone(DeviceGlyph),
    Gauge(Widget, Gauge),
    Percent(Widget),
    TimerTime,
    TimerProgress,
    NetworkIcon,
    SystemMetric(usize),
    SystemNumbers,
    Reset(Widget),
}

impl WidgetStyle {
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn reading(&self, widget: Widget) -> Reading {
        match widget {
            Widget::Brightness => self.light_level,
            Widget::Mixer => self.mixer_level,
            Widget::Speaker => self.speaker_level,
            Widget::Microphone => self.mic_level,
            Widget::Downloads => self.download_progress,
            _ => Reading::default(),
        }
    }

    fn set_reading(&mut self, widget: Widget, reading: Reading) {
        match widget {
            Widget::Brightness => self.light_level = reading,
            Widget::Mixer => self.mixer_level = reading,
            Widget::Speaker => self.speaker_level = reading,
            Widget::Microphone => self.mic_level = reading,
            Widget::Downloads => self.download_progress = reading,
            _ => {}
        }
    }
}

impl super::Settings {
    pub fn mixer_readout(&self) -> bool {
        self.mixer && self.icons.widgets.mixer_level.needs_level()
    }
}

impl TaskbarIcons {
    /// Apply to a transient copy for hover previews or the live configuration
    /// on click. Reset never changes another widget or its visibility.
    pub fn change(&mut self, change: WidgetChange) {
        use WidgetChange::*;
        let s = &mut self.widgets;
        match change {
            Brightness(v) => s.brightness = v,
            Timers(v) => s.timers = v,
            System(v) => s.system = v,
            Player(v) => s.player = v,
            Speaker(v) => s.speaker = Some(v),
            Microphone(v) => s.microphone = Some(v),
            Gauge(w, gauge) => {
                let mut reading = s.reading(w);
                reading.gauge = gauge;
                s.set_reading(w, reading);
            }
            Percent(w) => {
                let mut reading = s.reading(w);
                reading.percent = !reading.percent;
                s.set_reading(w, reading);
            }
            TimerTime => s.timer_time = !s.timer_time,
            TimerProgress => s.timer_progress = !s.timer_progress,
            NetworkIcon => s.network_icon = !s.network_icon,
            SystemNumbers => s.system_numbers = !s.system_numbers,
            SystemMetric(i) => {
                if let Some(v) = s.metrics.get_mut(i) {
                    *v = !*v;
                }
            }
            Reset(w) => {
                let defaults = WidgetStyle::default();
                s.set_reading(w, defaults.reading(w));
                match w {
                    Widget::Brightness => s.brightness = defaults.brightness,
                    Widget::Timers => {
                        s.timers = defaults.timers;
                        s.timer_time = defaults.timer_time;
                        s.timer_progress = defaults.timer_progress;
                    }
                    Widget::System => {
                        s.system = defaults.system;
                        s.metrics = defaults.metrics;
                        s.system_numbers = defaults.system_numbers;
                    }
                    Widget::Player => s.player = defaults.player,
                    Widget::Speaker => s.speaker = None,
                    Widget::Microphone => s.microphone = None,
                    Widget::Downloads => self.downloads = Default::default(),
                    Widget::Mixer => self.mixer = Default::default(),
                    Widget::Speed => {
                        self.speed = Default::default();
                        s.network_icon = defaults.network_icon;
                    }
                    Widget::Battery | Widget::Limits => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{storage::Settings, workspaces::Profile};

    #[test]
    fn old_icons_and_damaged_fields_do_not_discard_the_rest() {
        let cfg: Settings = serde_json::from_str(r#"{"icons":{"speed":"globe","widgets":{"brightness":"future","timers":"alarm","light_level":{"percent":false,"gauge":"line"},"unknown":4}}}"#).unwrap();
        assert_eq!(cfg.icons.speed, crate::storage::SpeedIcon::Globe);
        let style = cfg.icons.widgets;
        assert_eq!(style.brightness, BrightnessIcon::Sun);
        assert_eq!(style.timers, TimerIcon::Alarm);
        assert!(!style.light_level.percent);
        assert_eq!(style.light_level.gauge, Gauge::Line);
        assert!(style.timer_time && style.timer_progress && style.system_numbers);
        assert_eq!(style.metrics, [true; 3]);
    }

    #[test]
    fn looks_are_per_profile_and_reset_is_local() {
        let mut cfg = Settings::first_run();
        let initial = cfg.icons;
        cfg.brightness_linked = true;
        for change in [
            WidgetChange::Brightness(BrightnessIcon::Bulb),
            WidgetChange::Percent(Widget::Brightness),
            WidgetChange::Gauge(Widget::Brightness, Gauge::Ring),
            WidgetChange::TimerTime,
            WidgetChange::SystemMetric(0),
            WidgetChange::Microphone(DeviceGlyph::Ninth),
            WidgetChange::Player(PlayerIcon::Record),
            WidgetChange::Percent(Widget::Downloads),
        ] {
            cfg.icons.change(change);
        }
        let saved = cfg.icons;
        let mut cfg: Settings = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        assert_eq!(saved, cfg.icons);
        cfg.switch_profile(Profile::Work);
        cfg.icons.change(WidgetChange::Reset(Widget::Brightness));
        assert_eq!(cfg.icons.widgets.light_level, initial.widgets.light_level);
        assert_eq!(cfg.icons.widgets.brightness, initial.widgets.brightness);
        assert_eq!(cfg.icons.widgets.microphone, Some(DeviceGlyph::Ninth));
        assert!(cfg.brightness_linked);
        cfg.switch_profile(Profile::Everyday);
        assert_eq!(cfg.icons, saved);
        assert!(cfg.brightness_linked);
    }
}
