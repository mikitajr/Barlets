use super::*;
use crate::{mixer::Channel, model::Accent};

const TOP: i32 = 200;
const ROW: i32 = 54;
const FOOTER: i32 = 42;
pub(super) fn sliders(p: &mut Paint, r: R, color: Color) {
    let R(x, y, w, h) = r;
    let yy = y + h / 2;
    let d = h / 3;
    let b = w / 4;
    for (i, k) in [0, -1, 1].into_iter().enumerate() {
        let y = yy + (i as i32 - 1) * d;
        let x1 = x + w / 2 + k * b;
        p.s.line(
            &[(x as f32 + 1., y as f32), ((x1 - 3) as f32, y as f32)],
            1.6,
            color,
        );
        p.s.line(
            &[((x1 + 3) as f32, y as f32), ((x + w - 1) as f32, y as f32)],
            1.6,
            color,
        );
        p.s.fill(R(x1 - 2, y - 2, 4, 4), 2, color);
    }
}
impl Ui {
    pub(super) fn mixer_strip(&self, p: &mut Paint) {
        p.bare(R(0, 0, 36, 40), Action::Open(Page::Mixer));
        sliders(p, R(8, 10, 20, 20), p.t.ink);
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
        TOP + FOOTER + ROW * self.channels().count().clamp(1, self.capacity()) as i32
    }
    fn channel_row(&self, p: &mut Paint, entry: &Channel, y: i32, output: bool) {
        let t = p.t;
        let mute = Action::Mute(entry.id);
        let muted = entry.muted;
        let color = if muted {
            t.dim
        } else if output || entry.name == "Spotify" {
            t.accent
        } else if entry.name == "Discord" {
            Accent::Lilac.rgb(self.cfg.light)
        } else if entry.active {
            Accent::Mint.rgb(self.cfg.light)
        } else {
            t.muted
        };
        let text = if !entry.active || muted {
            t.muted
        } else {
            t.ink
        };
        let speaker = R(22, y + 9, 36, 36);
        let action_color = if muted { t.warning } else { color };
        p.button(speaker, mute, blend(t.bg, action_color, 0.10), 11);
        p.s.mark(
            speaker.inset(8),
            if muted { Mark::Muted } else { Mark::Speaker },
            action_color,
        );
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
        let t = p.t;
        let h = self.mixer_height();
        p.header("Микшер");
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
            p.bare(r, Action::Mute(mic.id));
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
        let note = format!(
            "Колесо ±{}%   ·   Нажмите динамик для тишины",
            self.cfg.audio_step
        );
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
