use super::*;
use crate::mixer::{Channel, Id, Outputs};
mod outputs;
pub use outputs::OutputMenu;

fn placeholder(name: &str) -> Mark {
    let app = name.split(" (").next().unwrap_or(name);
    match app {
        "Системные звуки" => Mark::Bell,
        "Spotify" | "Music" | "Vlc" | "AIMP" => Mark::Music,
        "Discord" | "Teams" | "Telegram" | "Slack" | "Zoom" => Mark::Chat,
        "Steam" | "Steamwebhelper" | "Xbox" => Mark::Game,
        other if crate::model::kind(other) == crate::model::Kind::Browser => Mark::Globe,
        _ => Mark::App,
    }
}

const TOP: i32 = 200;
const ROW: i32 = 54;
const FOOTER: i32 = 42;
impl Ui {
    pub(super) fn microphone_strip(&self, p: &mut Paint) {
        let r = R(0, 0, 34, 40);
        let (mark, ink) = if self.mic_pending || self.loading_audio {
            (Mark::Clock, p.t.dim)
        } else if let Some(mic) = &self.audio.mic {
            p.bare(r, Action::Mute(mic.id));
            if mic.muted {
                (Mark::MicOff, p.t.warning)
            } else {
                (Mark::Mic, p.t.ink)
            }
        } else {
            p.bare(r, Action::Open(Page::Mixer));
            (Mark::Mic, p.t.dim)
        };
        p.s.mark(R(7, 10, 20, 20), mark, ink);
    }
    pub(super) fn mixer_strip(&self, p: &mut Paint) {
        p.bare(R(0, 0, 36, 40), Action::Open(Page::Mixer));
        p.s.mark(R(8, 10, 20, 20), Mark::Mix, p.t.ink);
    }
    fn channels(&self) -> impl Iterator<Item = &Channel> {
        self.audio
            .sessions
            .iter()
            .filter(|c| !self.cfg.active_only || c.active)
    }
    fn capacity(&self) -> usize {
        if self.max_height <= 0 {
            6
        } else {
            ((self.max_height - TOP - FOOTER) / ROW).clamp(1, 6) as usize
        }
    }
    pub fn audio_pages(&self) -> usize {
        self.channels().count().div_ceil(self.capacity()).max(1)
    }
    pub(super) fn mixer_height(&self) -> i32 {
        if let Some(menu) = &self.outputs {
            return menu.height(self.max_height);
        }
        TOP + FOOTER + ROW * self.channels().count().clamp(1, self.capacity()) as i32
    }
    fn channel_row(&self, p: &mut Paint, entry: &Channel, y: i32, output: bool) {
        let t = p.t;
        let mute = Action::Mute(entry.id);
        let muted = entry.muted;
        let color = if muted {
            t.dim
        } else if output || entry.active {
            t.accent
        } else {
            t.muted
        };
        let text = if !entry.active || muted {
            t.muted
        } else {
            t.ink
        };
        let speaker = R(22, y + 9, 36, 36);
        let focus = p.hover == Some(mute);
        let action_color = if muted { t.warning } else { color };
        let face = if muted {
            blend(t.bg, t.warning, 0.10)
        } else {
            t.surface
        };
        p.button(speaker, mute, face, 18);
        if muted || focus || output {
            let code = if muted {
                Mark::Muted
            } else if focus && !output {
                Mark::Speaker
            } else if matches!(
                entry.name.split(' ').next(),
                Some("Наушники" | "Гарнитура" | "Headphones" | "Headset")
            ) {
                Mark::Headphones
            } else if entry.volume == 0 {
                Mark::Silent
            } else if entry.volume < 50 {
                Mark::Quiet
            } else {
                Mark::Speaker
            };
            p.s.mark(speaker.inset(8), code, action_color);
        } else if let Some(icon) = &entry.icon {
            p.s.premultiplied(speaker.inset(6), icon.side, &icon.pixels);
        } else {
            p.s.mark(speaker.inset(8), placeholder(&entry.name), action_color);
        }
        p.s.left(R(69, y + 3, 210, 23), &entry.name, 14, 600, text);
        p.s.right(
            R(281, y + 3, 48, 23),
            &format!("{}%", entry.volume),
            13,
            600,
            text,
        );
        let line = R(69, y + 25, 256, 24);
        let action = Action::Level(entry.id);
        p.target(line, action);
        let focused = p.hover == Some(action);
        let center = line.0 + (i32::from(entry.volume) * (line.2 - 1) + 50) / 100;
        let cy = line.1 + line.3 / 2;
        let surface = blend(t.surface, t.muted, 0.22);
        p.s.fill(R(line.0, cy - 3, line.2, 6), 3, surface);
        if center > line.0 {
            p.s.fill(R(line.0, cy - 3, center - line.0, 6), 3, color);
        }
        let knob = if focused { 7 } else { 5 };
        p.s.fill(
            R(center - knob - 2, cy - knob - 2, knob * 2 + 4, knob * 2 + 4),
            knob + 2,
            t.bg,
        );
        p.s.fill(R(center - knob, cy - knob, knob * 2, knob * 2), knob, color);
    }
    pub(super) fn mixer_card(&self, p: &mut Paint) {
        if let Some(menu) = &self.outputs {
            menu.draw(p, self.max_height, &self.status);
            return;
        }
        let t = p.t;
        let h = self.mixer_height();
        p.header("Микшер");
        p.link(
            R(182, 9, 94, 32),
            Action::Outputs(true),
            "Вывод",
            Mark::Right,
        );
        p.rule(18, 50, W - 36);
        p.rule(18, 157, W - 36);
        if let Some(output) = &self.audio.output {
            self.channel_row(p, output, 54, true);
        } else {
            p.s.center(
                R(22, 56, 312, 51),
                if self.loading_audio {
                    "Ищем устройства…"
                } else {
                    "Нет устройства вывода"
                },
                14,
                500,
                t.muted,
            );
        }
        p.rule(69, 112, 256);
        if let Some(mic) = &self.audio.mic {
            let muted = mic.muted;
            let col = if muted { t.warning } else { t.muted };
            let r = R(20, 117, 316, 36);
            if !self.mic_pending {
                p.bare(r, Action::Mute(mic.id));
            }
            p.s.mark(
                R(30, 125, 20, 20),
                if muted { Mark::MicOff } else { Mark::Mic },
                col,
            );
            p.s.left(R(69, 117, 190, 36), &mic.name, 13, 500, t.muted);
            p.s.right(
                R(256, 117, 72, 36),
                if muted { "Выкл" } else { "Вкл" },
                13,
                600,
                col,
            );
        } else {
            p.s.center(
                R(22, 117, 312, 36),
                if self.loading_audio {
                    "…"
                } else {
                    "Микрофон недоступен"
                },
                13,
                500,
                t.dim,
            );
        }
        let n = self.channels().count();
        let pages = self.audio_pages();
        let index = self.audio_page.min(pages - 1);
        p.s.left(
            R(21, 163, 195, 34),
            if self.cfg.active_only {
                "Активные приложения"
            } else {
                "Приложения"
            },
            14,
            600,
            t.ink,
        );
        if pages > 1 {
            if index > 0 {
                p.glyph(
                    R(226, 164, 29, 30),
                    Action::AudioPage(index - 1),
                    '\u{e76b}',
                    12,
                );
            }
            p.s.center(
                R(256, 164, 47, 30),
                &format!("{} / {}", index + 1, pages),
                13,
                500,
                t.muted,
            );
            if index + 1 < pages {
                p.glyph(
                    R(305, 164, 29, 30),
                    Action::AudioPage(index + 1),
                    '\u{e76c}',
                    12,
                );
            }
        } else {
            p.s.right(R(264, 163, 66, 34), &n.to_string(), 13, 600, t.dim);
        }
        p.rule(18, h - FOOTER + 2, W - 36);
        if n == 0 {
            p.s.center(
                R(19, TOP, 318, ROW),
                if self.loading_audio {
                    "Ищем приложения…"
                } else if self.cfg.active_only {
                    "Сейчас нет активных приложений"
                } else {
                    "Нет аудиосессий"
                },
                13,
                500,
                t.muted,
            );
        }
        for (i, c) in self
            .channels()
            .skip(index * self.capacity())
            .take(self.capacity())
            .enumerate()
        {
            self.channel_row(p, c, TOP + i as i32 * ROW, false);
        }
        let note = match p.hover {
            Some(Action::Outputs(true)) => "Сменить устройство воспроизведения".to_string(),
            Some(Action::Mute(id)) if self.audio.mic.as_ref().is_some_and(|m| m.id == id) => {
                if self.audio.get(id).is_some_and(|m| m.muted) {
                    "Включить микрофон"
                } else {
                    "Выключить микрофон"
                }
                .to_owned()
            }
            Some(Action::Mute(id)) => if self.audio.get(id).is_some_and(|c| c.muted) {
                "Вернуть звук"
            } else {
                "Отключить звук"
            }
            .to_owned(),
            _ => format!("Громкость меняется колесом на {}%", self.cfg.audio_step),
        };
        p.s.center(
            R(12, h - FOOTER, 332, FOOTER - 2),
            if self.status.is_empty() {
                &note
            } else {
                &self.status
            },
            12,
            500,
            if self.status.is_empty() {
                t.dim
            } else {
                t.warning
            },
        );
    }
}
