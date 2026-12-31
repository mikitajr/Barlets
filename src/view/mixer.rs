use super::*;
use crate::mixer::{Channel, Id, Outputs};
mod outputs;
pub use outputs::OutputMenu;

/// A pending capture write outlives the panel that requested it. Only a
/// snapshot taken after confirmation can re-enable a still-visible button.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum MicPending {
    #[default]
    Idle,
    Button,
    Shortcut,
    Refreshing,
}
impl MicPending {
    pub fn begin(&mut self, origin: Self) -> bool {
        if *self != Self::Idle || !matches!(origin, Self::Button | Self::Shortcut) {
            return false;
        }
        *self = origin;
        true
    }
    pub fn completed(&mut self, wait_for_snapshot: bool) -> Option<Self> {
        if !matches!(self, Self::Button | Self::Shortcut) {
            return None;
        }
        Some(std::mem::replace(
            self,
            if wait_for_snapshot {
                Self::Refreshing
            } else {
                Self::Idle
            },
        ))
    }
    pub fn snapshot_ready(&mut self) {
        if *self == Self::Refreshing {
            *self = Self::Idle;
        }
    }
}

fn placeholder(name: &str) -> Mark {
    let app = name.split(" (").next().unwrap_or(name);
    match app {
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
    pub fn receive_audio(&mut self, snapshot: crate::mixer::Snapshot, ok: bool) {
        if self.loading_audio
            && !ok
            && let Some(menu) = &mut self.outputs
        {
            // Opening the picker can race a failed initial COM binding. No
            // device list will follow once that worker has exited.
            menu.loading = false;
        }
        self.loading_audio = false;
        self.mic_pending.snapshot_ready();
        self.audio = snapshot;
        self.audio_page = self.audio_page.min(self.audio_pages() - 1);
    }
    pub fn mic_busy(&self) -> bool {
        self.mic_pending != MicPending::Idle
    }
    pub(super) fn microphone_strip(&self, p: &mut Paint) {
        let r = R(0, 0, self.icon_strip_width(Widget::Microphone), 40);
        let (mark, ink) = if self.mic_busy() || self.loading_audio {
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
        p.s.mark(
            Self::icon_rect(r, self.cfg.widget_size(Widget::Microphone), 20),
            mark,
            ink,
        );
    }
    pub(super) fn mixer_strip(&self, p: &mut Paint) {
        let r = R(0, 0, self.icon_strip_width(Widget::Mixer), 40);
        p.bare(r, Action::Open(Page::Mixer));
        let phase = if self.reduced {
            255
        } else {
            self.master_phase.unwrap_or(255)
        };
        let ink = p.t.ink;
        let glyph = |surface: &mut Surface, level: Option<u8>| {
            if let Some(level) = level {
                let digits = level.min(100).to_string();
                let size = if level >= 100 && r.2 <= 28 { 13 } else { 15 };
                surface.center(r, &digits, size, 700, ink);
            } else {
                surface.mark(
                    Self::icon_rect(r, self.cfg.widget_size(Widget::Mixer), 20),
                    Mark::Mix,
                    ink,
                );
            }
        };
        p.s.roll_glyph(ink, self.master_level, phase, glyph);
    }

    pub const METER_SIZE: (i32, i32) = (18, 108);
    /// The frame is two DIPs on each side. Preserve the previous 104-DIP scale.
    pub fn draw_master_meter(&self, surface: &mut Surface, level: u8) {
        let t = window_theme(self.light_bar);
        let (w, h) = Self::METER_SIZE;
        surface.clear(0);
        let frame = R(0, 0, w, h);
        let track = frame.inset(2);
        let split = (track.1 + track.3) as f32 - track.3 as f32 * f32::from(level.min(100)) / 100.;
        surface.fill(frame, w / 2, t.bg);
        let ink = self.cfg.accent.rgb(self.light_bar);
        surface.tank(
            track,
            track.2 / 2,
            blend(t.bg, t.ink, 0.18),
            Some((split, ink)),
        );
        surface.finish();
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
    /// Hit regions can briefly outlive the session list during a refresh.
    pub fn slider_row(&self, id: Id) -> Option<usize> {
        if self.outputs.is_some() {
            return None;
        }
        if self.audio.output.as_ref().is_some_and(|c| c.id == id) {
            return Some(0);
        }
        let cap = self.capacity();
        let page = self.audio_page.min(self.audio_pages() - 1);
        self.channels()
            .skip(page * cap)
            .take(cap)
            .position(|c| c.id == id)
            .map(|i| i + 1)
    }
    pub fn slider_present(&self, id: Id) -> bool {
        self.slider_row(id).is_some()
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
        } else if entry.label == crate::mixer::Label::SystemSounds {
            p.s.mark(speaker.inset(8), Mark::Bell, action_color);
        } else if let Some(player) =
            crate::music::Player::from_label(entry.name.split(" (").next().unwrap_or(&entry.name))
        {
            p.s.player_brand(speaker.inset(6), player, self.cfg.light);
        } else {
            p.s.mark(speaker.inset(8), placeholder(&entry.name), action_color);
        }
        p.s.left(R(69, y + 3, 210, 23), &entry.display_name(), 14, 600, text);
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
        p.header(crate::tr!(audio_mixer));
        p.link(
            R(182, 9, 94, 32),
            Action::Outputs(true),
            crate::tr!(audio_output),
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
                    crate::tr!(audio_searching)
                } else {
                    crate::tr!(audio_no_output)
                },
                14,
                500,
                t.muted,
            );
        }
        p.rule(69, 112, 256);
        if let Some(mic) = &self.audio.mic {
            let muted = mic.muted;
            let busy = self.mic_busy();
            let col = if busy {
                t.dim
            } else if muted {
                t.warning
            } else {
                t.muted
            };
            let r = R(20, 117, 316, 36);
            if !busy {
                p.bare(r, Action::Mute(mic.id));
            }
            p.s.mark(
                R(30, 125, 20, 20),
                if busy {
                    Mark::Clock
                } else if muted {
                    Mark::MicOff
                } else {
                    Mark::Mic
                },
                col,
            );
            p.s.left(
                R(69, 117, if busy { 159 } else { 190 }, 36),
                &mic.display_name(),
                13,
                500,
                t.muted,
            );
            p.s.right(
                R(232, 117, 96, 36),
                if busy {
                    crate::tr!(audio_checking)
                } else if muted {
                    crate::tr!(audio_off)
                } else {
                    crate::tr!(audio_on)
                },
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
                    crate::tr!(audio_mic_unavailable)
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
                crate::tr!(audio_active_apps)
            } else {
                crate::tr!(audio_apps)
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
                    crate::tr!(audio_finding_apps)
                } else if self.cfg.active_only {
                    crate::tr!(audio_no_active_apps)
                } else {
                    crate::tr!(audio_no_sessions)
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
            Some(Action::Outputs(true)) => crate::tr!(audio_change_output).to_string(),
            Some(Action::Mute(id)) if self.audio.mic.as_ref().is_some_and(|m| m.id == id) => {
                if self.audio.get(id).is_some_and(|m| m.muted) {
                    crate::tr!(audio_unmute_mic)
                } else {
                    crate::tr!(audio_mute_mic)
                }
                .to_owned()
            }
            Some(Action::Mute(id)) => if self.audio.get(id).is_some_and(|c| c.muted) {
                crate::tr!(audio_unmute)
            } else {
                crate::tr!(audio_mute)
            }
            .to_owned(),
            _ => crate::tr!(audio_wheel, step = self.cfg.audio_step),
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slim_volume_outline_keeps_a_fourteen_dip_column() {
        let ui = Ui::demo(0);
        let (w, h) = Ui::METER_SIZE;
        assert_eq!(w, 18);
        for dpi in [96, 120, 144, 192, 240] {
            let mut s = Surface::new(w, h, dpi).unwrap();
            ui.draw_master_meter(&mut s, 100);
            let ink = ui.cfg.accent.rgb(ui.light_bar);
            let (width, height) = s.size();
            let lane = &s.pixels()[height / 2 * width..(height / 2 + 1) * width];
            let colored = lane.iter().filter(|&&c| c == ink | 0xff000000).count();
            assert!(colored.abs_diff(crate::canvas::px(14, dpi) as usize) <= 1);
            assert!(lane.first().is_some_and(|c| c >> 24 != 0));
            assert_eq!(s.pixels()[0], 0);
        }
    }

    #[test]
    fn vertical_master_meter_fills_from_the_bottom_in_both_themes() {
        for light in [false, true] {
            let ui = Ui {
                light_bar: light,
                ..Ui::default()
            };
            for dpi in [96, 144, 192] {
                let (w, h) = Ui::METER_SIZE;
                let mut s = Surface::new(w, h, dpi).unwrap();
                let mut lane = |level| {
                    ui.draw_master_meter(&mut s, level);
                    let width = s.size().0;
                    s.pixels()
                        .chunks_exact(width)
                        .map(|p| p[width / 2])
                        .collect::<Vec<_>>()
                };
                let empty = lane(0);
                let full = lane(100);
                assert_ne!(full, empty);
                for level in [1, 25, 50, 75, 99] {
                    let actual = lane(level);
                    let top = (106. - 104. * level as f32 / 100.) * dpi as f32 / 96.;
                    for (y, &pixel) in actual.iter().enumerate() {
                        if (y as f32 - top).abs() > 2. {
                            let expected = if (y as f32) < top { &empty } else { &full };
                            assert_eq!(pixel, expected[y], "level {level}, y {y}, dpi {dpi}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn mini_audio_icons_stay_centered_and_clickable_to_the_edge() {
        let mut ui = Ui::demo(0);
        let mute = Action::Mute(ui.audio.mic.as_ref().unwrap().id);
        for (widget, action) in [
            (Widget::Mixer, Action::Open(Page::Mixer)),
            (Widget::Microphone, mute),
        ] {
            let page = Some(Page::Strip(widget));
            let full = ui.size(page).0;
            ui.cfg.set_widget_size(widget, Density::Mini);
            let (w, h) = ui.size(page);
            assert!((26..full).contains(&w));
            for dpi in [96, 144, 192] {
                let mut s = Surface::new(w, h, dpi).unwrap();
                let hits = ui.draw(&mut s, page, 0, None);
                assert_eq!(hits.0, [(R(0, 0, w, h), action)]);
                let width = s.size().0;
                let columns = s
                    .pixels()
                    .iter()
                    .enumerate()
                    .filter(|&(_, px)| px >> 24 > 30)
                    .map(|(i, _)| i % width);
                let left = columns.clone().min().unwrap();
                let right = width - 1 - columns.max().unwrap();
                assert!(
                    left > 0 && right > 0 && left.abs_diff(right) <= 3,
                    "{widget:?} at {dpi} dpi: left={left}, right={right}"
                );
            }
        }
    }

    #[test]
    fn failed_initial_binding_ends_output_loading_and_forced_readback() {
        let mut ui = Ui::demo(0);
        ui.loading_audio = true;
        ui.mic_pending = MicPending::Refreshing;
        ui.outputs = Some(OutputMenu {
            loading: true,
            ..Default::default()
        });
        ui.receive_audio(Default::default(), false);
        assert!(!ui.mic_busy());
        assert!(!ui.loading_audio);
        assert!(!ui.outputs.unwrap().loading);
    }
    #[test]
    fn slider_validation_tracks_the_same_page_as_rendering_after_dpi_changes() {
        let mut ui = Ui::demo(0);
        ui.cfg.active_only = false;
        ui.max_height = 300;
        ui.audio_page = 3;
        let target = ui.audio.sessions[3].id;
        assert_eq!(ui.slider_row(target), Some(1));
        ui.max_height = 960;
        assert_eq!(ui.slider_row(target), Some(4));
        ui.cfg.active_only = true;
        assert_eq!(ui.slider_row(target), None);
        ui.audio.sessions.remove(3);
        ui.cfg.active_only = false;
        assert_eq!(ui.slider_row(target), None);
    }

    #[test]
    fn pending_write_survives_scope_changes_and_unrelated_snapshots() {
        for origin in [MicPending::Button, MicPending::Shortcut] {
            let mut gate = MicPending::default();
            assert!(gate.begin(origin));
            gate.snapshot_ready();
            assert!(!gate.begin(MicPending::Button));
            assert!(!gate.begin(MicPending::Shortcut));
            assert_eq!(gate.completed(true), Some(origin));
            assert_eq!(gate.completed(true), None);
            assert!(!gate.begin(MicPending::Shortcut));
            gate.snapshot_ready();
            assert!(gate.begin(MicPending::Shortcut));
            assert_eq!(gate.completed(false), Some(MicPending::Shortcut));
            assert_eq!(gate, MicPending::Idle);
        }
    }
}
