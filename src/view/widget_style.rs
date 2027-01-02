//! Small taskbar indicators and their settings samples share the same paths
//! and dimensions. No preview starts an audio, media, or display worker.
use super::*;
use crate::storage::{
    BrightnessIcon, Gauge, PlayerIcon, Reading, SystemIcon, TaskbarIcons, TimerIcon,
};

impl BrightnessIcon {
    pub(super) const CHOICES: [Self; 6] = [
        Self::Sun,
        Self::Sunrise,
        Self::Contrast,
        Self::Display,
        Self::Bulb,
        Self::Iris,
    ];
    pub(super) fn mark(self) -> Mark {
        match self {
            Self::Sun => Mark::Sun,
            Self::Sunrise => Mark::Dawn,
            Self::Contrast => Mark::Contrast,
            Self::Display => Mark::LightPanel,
            Self::Bulb => Mark::Bulb,
            Self::Iris => Mark::Iris,
        }
    }
}

impl TimerIcon {
    pub(super) const CHOICES: [Self; 4] =
        [Self::Stopwatch, Self::Clock, Self::Hourglass, Self::Alarm];
    pub(super) fn mark(self) -> Mark {
        match self {
            Self::Stopwatch => Mark::Timer,
            Self::Clock => Mark::Clock,
            Self::Hourglass => Mark::Hourglass,
            Self::Alarm => Mark::Alarm,
        }
    }
}

impl SystemIcon {
    pub(super) const CHOICES: [Self; 4] = [Self::Monitor, Self::Processor, Self::Pulse, Self::Bars];
    pub(super) fn mark(self) -> Mark {
        match self {
            Self::Monitor => Mark::Monitor,
            Self::Processor => Mark::Processor,
            Self::Pulse => Mark::Pulse,
            Self::Bars => Mark::Histogram,
        }
    }
}

impl PlayerIcon {
    pub(super) const CHOICES: [Self; 6] = [
        Self::Cover,
        Self::Source,
        Self::Record,
        Self::Notes,
        Self::Wave,
        Self::Headphones,
    ];
    pub(super) fn mark(self) -> Mark {
        match self {
            Self::Cover => Mark::Picture,
            Self::Source => Mark::App,
            Self::Record => Mark::Record,
            Self::Notes => Mark::Music,
            Self::Wave => Mark::Wave,
            Self::Headphones => Mark::Headphones,
        }
    }
}

impl TaskbarIcons {
    pub(super) fn symbol(self, widget: Widget, cfg: &Settings) -> Mark {
        match widget {
            Widget::Brightness => self.widgets.brightness.mark(),
            Widget::Timers => self.widgets.timers.mark(),
            Widget::System => self.widgets.system.mark(),
            Widget::Player => match self.widgets.player {
                PlayerIcon::Cover | PlayerIcon::Source => Mark::Music,
                choice => choice.mark(),
            },
            Widget::Downloads => self.downloads.mark(),
            Widget::Mixer => self.mixer.mark(),
            Widget::Speed => self.speed.mark(),
            Widget::Speaker => self.audio_mark(cfg, DeviceFamily::Speaker),
            Widget::Microphone => self.audio_mark(cfg, DeviceFamily::Microphone),
            Widget::Battery => Mark::Power,
            Widget::Limits => Mark::Limits,
        }
    }

    pub(super) fn audio_mark(self, cfg: &Settings, family: DeviceFamily) -> Mark {
        let custom = match family {
            DeviceFamily::Speaker => self.widgets.speaker,
            DeviceFamily::Microphone => self.widgets.microphone,
            _ => None,
        };
        Mark::Device(family, custom.unwrap_or_else(|| cfg.device_glyph(family)))
    }
}

impl Ui {
    pub(super) fn level_width(&self, widget: Widget, mode: Reading) -> i32 {
        if !mode.percent {
            return self.icon_strip_width(widget);
        }
        match self.cfg.widget_size(widget) {
            Density::Full => 78,
            Density::Compact => 70,
            Density::Mini => 64,
        }
    }

    pub(super) fn strip_art<'a>(&self, track: &'a Track) -> Option<&'a std::sync::Arc<Vec<u8>>> {
        self.track_art(track)
            .filter(|_| self.cfg.icons.widgets.player == PlayerIcon::Cover)
    }

    pub(super) fn player_symbol(
        &self,
        track: &Track,
        p: &mut Paint,
        r: R,
        light: bool,
        choice: PlayerIcon,
    ) {
        if choice == PlayerIcon::Cover {
            self.art_for(track, p, r, light);
            return;
        }
        let icon = r.inset((r.2 / 8).max(2));
        if choice == PlayerIcon::Source {
            if let Some(player) = Self::brand_for(track).filter(|_| !self.cfg.private_view()) {
                self.paint_player_brand(p.s, icon, player, Some(track.name), light);
            } else {
                p.s.mark(icon, Mark::Music, p.t.ink);
            }
        } else {
            p.s.mark(icon, choice.mark(), p.t.ink);
        }
    }
}

impl Paint<'_> {
    /// Returns the icon slot after reserving the optional label and gauge.
    /// No label is allocated in the icon-only case.
    pub(super) fn level_slot(
        &mut self,
        area: R,
        size: Density,
        view: Reading,
        value: Option<u8>,
        approximate: bool,
        ink: Color,
    ) -> R {
        let mini = size == Density::Mini;
        let width = if view.percent {
            if mini { 27 } else { 34 }
        } else {
            area.2
        };
        let cy = area.1 + area.3 / 2;
        let cx = area.0 + width / 2;
        if view.percent {
            let text = match value {
                Some(n) if approximate => format!("≈{n}%"),
                Some(n) => format!("{n}%"),
                None => "—".into(),
            };
            let room = area.2 - width - 1;
            let font =
                indicators::caption_size(self.s, &text, room, if mini { 12 } else { 14 }, 650);
            self.s.center(
                R(area.0 + width - 1, cy - 13, room, 26),
                &text,
                font,
                650,
                ink,
            );
        }
        let slot = R(area.0, area.1, width, area.3);
        let Some(value) = value.filter(|_| view.gauge != Gauge::Off) else {
            return Ui::icon_rect(slot, size, 20);
        };
        let track = blend(self.t.bg, ink, 0.26);
        match view.gauge {
            Gauge::Ring => {
                let half = if mini { 12 } else { 15 };
                self.s.ring(
                    R(cx - half, cy - half, half * 2, half * 2),
                    2,
                    f32::from(value) / 100.,
                    track,
                    ink,
                );
                Ui::icon_rect(slot, size, 18)
            }
            Gauge::Line => {
                let w = if mini { 18 } else { 24 };
                let x = cx - w / 2;
                let y = cy + if mini { 9 } else { 11 };
                self.s.fill(R(x, y, w, 3), 2, track);
                if value > 0 {
                    self.s.fill(
                        R(x, y, ((i32::from(value) * w + 50) / 100).max(2), 3),
                        2,
                        ink,
                    );
                }
                let mut glyph = Ui::icon_rect(slot, size, 20);
                glyph.1 -= 2;
                glyph
            }
            Gauge::Off => unreachable!(),
        }
    }
}
