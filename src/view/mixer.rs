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
const BOTTOM: i32 = 12;
const STATUS_FOOTER: i32 = 30;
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
        self.speaker_pending.snapshot_ready();
        self.audio = snapshot;
        self.audio_page = self.audio_page.min(self.audio_pages() - 1);
    }
    pub fn mic_busy(&self) -> bool {
        self.mic_pending != MicPending::Idle
    }
    pub fn speaker_busy(&self) -> bool {
        self.speaker_pending != MicPending::Idle
    }
    pub(super) fn speaker_strip(&self, p: &mut Paint) {
        self.audio_strip(p, Widget::Speaker);
    }
    pub(super) fn microphone_strip(&self, p: &mut Paint) {
        self.audio_strip(p, Widget::Microphone);
    }

    fn audio_strip(&self, p: &mut Paint, widget: Widget) {
        let view = self.cfg.icons.widgets.reading(widget);
        let r = R(0, 0, self.level_width(widget, view), 40);
        let (family, busy, device) = if widget == Widget::Microphone {
            (
                DeviceFamily::Microphone,
                self.mic_busy(),
                self.audio.mic.as_ref(),
            )
        } else {
            (
                DeviceFamily::Speaker,
                self.speaker_busy(),
                self.audio.output.as_ref(),
            )
        };
        let mark = self.cfg.icons.audio_mark(&self.cfg, family);
        let ink = match device {
            Some(d) if d.muted => p.t.warning,
            Some(_) => p.t.ink,
            None => p.t.dim,
        };
        let glyph = p.level_slot(
            r,
            self.cfg.widget_size(widget),
            view,
            device.map(|d| d.volume),
            false,
            ink,
        );
        if busy || self.loading_audio {
            p.s.mark(glyph, Mark::Clock, p.t.dim);
        } else if let Some(device) = device {
            p.bare(r, Action::Mute(device.id));
            if device.muted {
                p.s.muted_device(glyph, mark, p.t.warning, None);
            } else {
                p.s.mark(glyph, mark, p.t.ink);
            }
        } else {
            p.bare(r, Action::Open(Page::Mixer));
            p.s.mark(glyph, mark, p.t.dim);
        }
    }

    pub(super) fn mixer_strip(&self, p: &mut Paint) {
        let view = self.cfg.icons.widgets.mixer_level;
        let r = R(0, 0, self.level_width(Widget::Mixer, view), 40);
        p.bare(r, Action::Open(Page::Mixer));
        let level = self
            .master_level
            .or_else(|| self.audio.output.as_ref().map(|d| d.volume));
        let glyph_rect = p.level_slot(
            r,
            self.cfg.widget_size(Widget::Mixer),
            view,
            level,
            false,
            p.t.ink,
        );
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
                surface.mark(glyph_rect, self.cfg.icons.mixer.mark(), ink);
            }
        };
        // Keep the numeric label in one place when it is permanently visible.
        let rolling = if view.percent {
            None
        } else {
            self.master_level
        };
        p.s.roll_glyph(ink, rolling, phase, glyph);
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
            ((self.max_height - TOP - BOTTOM - STATUS_FOOTER) / ROW).clamp(1, 6) as usize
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
    pub fn mixer_wheel_channel(&self, x: i32, y: i32) -> Option<Id> {
        if self.outputs.is_some() || !(18..W - 18).contains(&x) {
            return None;
        }
        if (54..54 + ROW).contains(&y) {
            return self.audio.output.as_ref().map(|c| c.id);
        }
        if y < TOP {
            return None;
        }
        let row = ((y - TOP) / ROW) as usize;
        let cap = self.capacity();
        if row >= cap {
            return None;
        }
        let page = self.audio_page.min(self.audio_pages() - 1);
        self.channels().nth(page * cap + row).map(|c| c.id)
    }
    pub fn mixer_apps_header_hit(&self, x: i32, y: i32) -> bool {
        self.outputs.is_none()
            && self.audio_pages() > 1
            && (18..W - 18).contains(&x)
            && (158..TOP).contains(&y)
    }
    pub(super) fn mixer_height(&self) -> i32 {
        if let Some(menu) = &self.outputs {
            return menu.height(self.max_height);
        }
        let status = if self.status.is_empty() {
            0
        } else {
            STATUS_FOOTER
        };
        TOP + BOTTOM + status + ROW * self.channels().count().clamp(1, self.capacity()) as i32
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
        let busy = output && self.speaker_busy();
        let focus = !busy && p.hover == Some(mute);
        let action_color = if busy {
            t.dim
        } else if muted {
            t.warning
        } else {
            color
        };
        let face = if busy {
            t.surface
        } else if muted {
            blend(t.bg, t.warning, 0.10)
        } else {
            t.surface
        };
        if busy {
            p.s.fill(speaker, 18, face);
            p.s.mark(speaker.inset(8), Mark::Clock, t.dim);
        } else {
            p.button(speaker, mute, face, 18);
            if output {
                let family = if !self.cfg.private_view()
                    && matches!(
                        entry.name.split(' ').next(),
                        Some("Наушники" | "Гарнитура" | "Headphones" | "Headset")
                    ) {
                    DeviceFamily::Headset
                } else {
                    DeviceFamily::Speaker
                };
                let mark = if !muted
                    && family == DeviceFamily::Speaker
                    && self.cfg.device_glyph(family) == DeviceGlyph::Classic
                {
                    match entry.volume {
                        0 => Mark::Silent,
                        1..=49 => Mark::Quiet,
                        _ => family.mark(&self.cfg),
                    }
                } else {
                    family.mark(&self.cfg)
                };
                if muted {
                    p.s.muted_device(speaker.inset(8), mark, action_color, Some(face));
                } else {
                    p.s.mark(speaker.inset(8), mark, action_color);
                }
            } else if muted || focus || self.cfg.private_view() {
                p.s.mark(
                    speaker.inset(8),
                    if muted { Mark::Muted } else { Mark::Speaker },
                    action_color,
                );
            } else if let Some(icon) = &entry.icon {
                p.s.premultiplied(speaker.inset(6), icon.side, &icon.pixels);
            } else if entry.label == crate::mixer::Label::SystemSounds {
                p.s.mark(speaker.inset(8), Mark::Bell, action_color);
            } else if let Some(player) = crate::music::Player::from_label(
                entry.name.split(" (").next().unwrap_or(&entry.name),
            ) {
                p.s.player_brand(speaker.inset(6), player, self.cfg.light);
            } else {
                p.s.mark(speaker.inset(8), placeholder(&entry.name), action_color);
            }
        }
        let name = if !self.cfg.private_view() {
            entry.display_name()
        } else if output {
            std::borrow::Cow::Borrowed(crate::tr!(audio_output))
        } else {
            let number = self.audio_page.min(self.audio_pages() - 1) * self.capacity()
                + ((y - TOP) / ROW) as usize
                + 1;
            std::borrow::Cow::Owned(format!("{} {number}", crate::tr!(audio_app)))
        };
        p.s.left(R(69, y + 3, 210, 23), &name, 14, 600, text);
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
            menu.draw(p, self.max_height, &self.status, self.cfg.private_view());
            return;
        }
        let t = p.t;
        let h = self.mixer_height();
        p.header("");
        let title = crate::tr!(audio_mixer);
        p.s.left(
            R(18, 9, 156, 32),
            title,
            indicators::caption_size(p.s, title, 156, 19, 700),
            700,
            t.ink,
        );
        p.link(
            R(180, 9, 94, 32),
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
            let icon = R(30, 125, 20, 20);
            let mark = DeviceFamily::Microphone.mark(&self.cfg);
            if busy {
                p.s.mark(icon, Mark::Clock, col);
            } else if muted {
                p.s.muted_device(icon, mark, col, Some(t.bg));
            } else {
                p.s.mark(icon, mark, col);
            }
            p.s.left(
                R(69, 117, if busy { 159 } else { 190 }, 36),
                &if self.cfg.private_view() {
                    std::borrow::Cow::Borrowed(crate::tr!(audio_microphone))
                } else {
                    mic.display_name()
                },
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
        if !self.status.is_empty() {
            let top = h - BOTTOM - STATUS_FOOTER + 4;
            p.rule(18, top, W - 36);
            p.s.center(
                R(12, top + 2, 332, STATUS_FOOTER - 2),
                &self.status,
                12,
                500,
                t.warning,
            );
        }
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
        let speaker_mute = Action::Mute(ui.audio.output.as_ref().unwrap().id);
        for (widget, action) in [
            (Widget::Mixer, Action::Open(Page::Mixer)),
            (Widget::Speaker, speaker_mute),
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

    #[test]
    fn mixer_wheel_channel_covers_full_channel_rows_and_skips_mic_header_footer() {
        let mut ui = Ui::demo(0);
        ui.cfg.active_only = false;
        let out_id = ui.audio.output.as_ref().unwrap().id;
        let first_app = ui.audio.sessions[0].id;
        let second_app = ui.audio.sessions[1].id;
        // Output row spans y = 54..108, including title/percentage above the slider track.
        assert_eq!(ui.mixer_wheel_channel(120, 60), Some(out_id));
        assert_eq!(ui.mixer_wheel_channel(40, 80), Some(out_id));
        assert_eq!(ui.mixer_wheel_channel(300, 100), Some(out_id));
        // Header, microphone row, apps subheader and footer must not resolve to any slider.
        assert_eq!(ui.mixer_wheel_channel(120, 25), None);
        assert_eq!(ui.mixer_wheel_channel(120, 130), None);
        assert_eq!(ui.mixer_wheel_channel(120, 175), None);
        assert_eq!(ui.mixer_wheel_channel(12, 220), None);
        // App rows span TOP + i * ROW .. TOP + (i + 1) * ROW across title, icon and track.
        assert_eq!(ui.mixer_wheel_channel(100, TOP + 6), Some(first_app));
        assert_eq!(ui.mixer_wheel_channel(300, TOP + 40), Some(first_app));
        assert_eq!(ui.mixer_wheel_channel(40, TOP + ROW + 12), Some(second_app));
        assert_eq!(ui.mixer_wheel_channel(120, TOP + 4 * ROW + 10), None);
        // Output picker never resolves wheel to volume channels.
        ui.outputs = Some(OutputMenu::example());
        assert_eq!(ui.mixer_wheel_channel(120, 70), None);
        assert_eq!(ui.mixer_wheel_channel(120, TOP + 10), None);
    }
}
