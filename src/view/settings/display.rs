//! Taskbar appearance, language list and accessory selection.
use super::*;
use crate::i18n::Language;

const LANGUAGE_COLUMNS: usize = 2;
pub(super) const WIDGET_Y: i32 = 225;
pub(super) const ROW_STEP: i32 = 38;
const TOOLS_Y: i32 = WIDGET_Y + 8 * ROW_STEP + 44;
// Eight ordinary rows fit at the standard height. On the final scroll
// step the first hidden row ends immediately below the title bar.
pub(super) const PANEL_HEIGHT: i32 = TOOLS_Y + 3 * ROW_STEP + 41;

impl Hits {
    /// System spans both columns. Up and Down stay in one column, while
    /// Tab, Left and Right follow the reading order.
    pub fn adjacent_language(&self, index: usize, down: bool) -> Option<usize> {
        let (_, Action::Language(_)) = self.0.get(index)? else {
            return None;
        };
        let count = self.0.len();
        Some(match (index, down) {
            (0, false) => count - 1,
            (0, true) => 1,
            (_, false) => index.saturating_sub(LANGUAGE_COLUMNS),
            (_, true) if index + LANGUAGE_COLUMNS < count => index + LANGUAGE_COLUMNS,
            _ => 0,
        })
    }
}

impl Ui {
    pub(super) fn general_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        let choice = c.language;
        let r = b.end(87, (b.w - 100).min(246));
        p.s.left(
            R(b.x, r.1, b.w - r.2 - 6, r.3),
            crate::tr!(system_choose),
            b.text(),
            550,
            t.ink,
        );
        p.button(r, Action::LanguageMenu, t.surface, 18);
        flags::flag(p.s, R(r.0 + 13, r.1 + 10, 24, 16), choice);
        p.s.left(
            R(r.0 + 47, r.1, r.2 - 84, 36),
            choice.native_name(),
            13,
            600,
            t.ink,
        );
        p.s.mark(
            R(r.0 + r.2 - 28, r.1 + 10, 16, 16),
            if self.language_menu {
                Mark::Up
            } else {
                Mark::Down
            },
            t.muted,
        );
        // The picker owns this part of the page. Avoid fragments of labels
        // or switches showing around its rounded corners on narrow screens.
        if self.language_menu {
            return;
        }
        let theme = c.appearance();
        let area = b.end(143, r.2);
        let mode = match p.hover {
            Some(Action::Theme(choice)) => choice,
            _ => theme,
        };
        use crate::model::Appearance::{Dark, Light, System};
        let theme_name = match mode {
            Dark => crate::tr!(cfg_dark),
            Light => crate::tr!(cfg_light),
            System => crate::tr!(cfg_system),
        };
        let name = if matches!(p.hover, Some(Action::Theme(_))) {
            theme_name
        } else {
            crate::tr!(panel_theme)
        };
        let title = R(b.x, area.1, b.w - area.2 - 6, 36);
        p.s.left(
            title,
            name,
            indicators::caption_size(p.s, name, title.2, b.text(), 550),
            550,
            t.ink,
        );
        p.choices(
            area,
            &[
                ("", Action::Theme(Dark)),
                ("", Action::Theme(Light)),
                ("", Action::Theme(System)),
            ],
            Some(Action::Theme(theme)),
        );
        self.settings_slider(p, b, 201, Action::HoverDelay(c.hover_delay_ms));
        p.rule(b.x, b.y + 263, b.w);
        let corner = match c.corner {
            crate::notice::Corner::TopLeft => crate::tr!(cfg_top_left),
            crate::notice::Corner::TopRight => crate::tr!(cfg_top_right),
            crate::notice::Corner::BottomLeft => crate::tr!(cfg_bottom_left),
            crate::notice::Corner::BottomRight => crate::tr!(cfg_bottom_right),
        };
        let duration = match c.notice_secs {
            5 => crate::tr!(cfg_seconds_5),
            15 => crate::tr!(cfg_seconds_15),
            _ => crate::tr!(cfg_seconds_8),
        };
        let release = if crate::storage::PREVIEW {
            concat!("Barlets ", env!("CARGO_PKG_VERSION"), " Preview")
        } else {
            concat!("Barlets ", env!("CARGO_PKG_VERSION"))
        };
        for (dy, section, desc, detail) in [
            (283, Section::Alerts, corner, duration),
            (
                361,
                Section::App,
                release,
                if c.check_updates && self.program.configurable() {
                    crate::tr!(panel_check)
                } else {
                    ""
                },
            ),
        ] {
            let action = Action::GoTo(section);
            let area = R(b.x, b.y + dy, b.w, 68);
            p.target(area, action);
            let (name, mark, _) = section.info();
            if p.hover == Some(action) {
                p.s.fill(area, 14, t.surface);
            }
            let tile = R(b.x + 8, area.1 + 16, 36, 36);
            p.s.fill(tile, 12, blend(t.bg, t.ink, 0.07));
            p.s.mark(tile.inset(8), mark, t.ink);
            let right = area.0 + area.2 - 30;
            let info = (p.s.text_width(detail, 12, 550) + 12).min(b.w / 3);
            let w = right - b.x - 56 - info;
            let font = indicators::caption_size(p.s, name, w, 15, 620);
            p.s.left(R(b.x + 56, area.1 + 11, w, 24), name, font, 620, t.ink);
            p.s.left(
                R(b.x + 56, area.1 + 35, w, 21),
                desc,
                indicators::caption_size(p.s, desc, w, 13, 500),
                500,
                t.dim,
            );
            p.s.right(
                R(right - info, area.1, info, area.3),
                detail,
                indicators::caption_size(p.s, detail, info, 12, 550),
                550,
                t.dim,
            );
            p.s.mark(R(right + 7, area.1 + 26, 16, 16), Mark::Right, t.muted);
        }
    }
    pub(in crate::view) fn widget_rows(
        &self,
    ) -> [(Widget, &'static str, Mark, bool); crate::layout::N] {
        let c = &self.cfg;
        [
            (
                Widget::Player,
                crate::tr!(screen_player),
                c.icons.symbol(Widget::Player, c),
                c.media,
            ),
            (
                Widget::Limits,
                crate::tr!(screen_limits),
                Mark::Limits,
                c.ai,
            ),
            (
                Widget::Battery,
                crate::tr!(screen_battery),
                Mark::Power,
                c.battery,
            ),
            (
                Widget::Speed,
                crate::tr!(screen_speed),
                c.icons.speed.mark(),
                c.speed,
            ),
            (
                Widget::Mixer,
                crate::tr!(screen_mixer),
                c.icons.mixer.mark(),
                c.mixer,
            ),
            (
                Widget::Speaker,
                crate::tr!(screen_speaker),
                c.icons.audio_mark(c, DeviceFamily::Speaker),
                c.speaker,
            ),
            (
                Widget::Microphone,
                crate::tr!(screen_microphone),
                c.icons.audio_mark(c, DeviceFamily::Microphone),
                c.microphone,
            ),
            (
                Widget::Downloads,
                crate::tr!(dl_title),
                c.icons.downloads.mark(),
                c.downloads,
            ),
            (
                Widget::Brightness,
                crate::tr!(brightness_title),
                c.icons.widgets.brightness.mark(),
                c.brightness,
            ),
            (
                Widget::Timers,
                crate::tr!(timers_title),
                c.icons.widgets.timers.mark(),
                c.timers,
            ),
            (
                Widget::System,
                crate::tr!(monitor_title),
                c.icons.widgets.system.mark(),
                c.system,
            ),
        ]
    }
    pub(super) fn display_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        self.profile_links(p, b);
        let b = b.shifted(WIDGET_Y - 170);
        let control_width = (b.w - 118).min(236);
        let area = b.end(82, control_width);
        let active = c.panel_scale();
        let name = if active.is_some() {
            crate::tr!(panel_scale)
        } else {
            crate::tr!(panel_mixed)
        };
        let label = R(b.x, area.1, b.w - area.2 - 8, area.3);
        let font = indicators::caption_size(p.s, name, label.2, b.text(), 550);
        p.s.left(label, name, font, 550, t.ink);
        p.choices(
            area,
            &[
                (crate::tr!(panel_regular), Action::PanelScale(Density::Full)),
                (crate::tr!(cfg_mini), Action::PanelScale(Density::Mini)),
            ],
            active.map(Action::PanelScale),
        );

        p.rule(b.x, b.y + 132, b.w);
        let rows = self.widget_rows();
        let count = rows.iter().filter(|row| row.3).count();
        let heading = crate::tr!(panel_widgets);
        let title_width = p.s.text_width(heading, 13, 630);
        let top = b.y + 142;
        p.s.left(R(b.x, top, title_width, 24), heading, 13, 630, t.muted);
        p.s.left(
            R(b.x + title_width + 10, top, 52, 24),
            &format!("{count} / {}", rows.len()),
            12,
            580,
            t.dim,
        );
        let label = crate::tr!(tools_heading);
        let width = p.s.text_width(label, 12, 580) + 42;
        let r = R(b.x + b.w - width, top - 3, width, 30);
        let hover = p.hover == Some(Action::ShowTools);
        p.target(r, Action::ShowTools);
        p.s.fill(r.inset(2), 12, if hover { t.raised } else { t.surface });
        p.s.left(R(r.0 + 12, r.1, width - 38, r.3), label, 12, 580, t.muted);
        p.s.mark(R(r.0 + width - 24, r.1 + 8, 14, 14), Mark::Down, t.muted);
        let b = b.shifted(170 - WIDGET_Y);
        p.rule(b.x, b.y + TOOLS_Y - 39, b.w);
        p.group(b, TOOLS_Y - 30, crate::tr!(tools_heading));
        for (i, (widget, label, mark, enabled)) in rows.into_iter().enumerate() {
            let switch = match widget {
                Widget::Player => Action::Media,
                Widget::Limits => Action::Ai,
                Widget::Battery => Action::Battery,
                Widget::Speed => Action::Speed,
                Widget::Mixer => Action::Mixer,
                Widget::Speaker => Action::Speaker,
                Widget::Microphone => Action::Microphone,
                Widget::Downloads => Action::Downloads,
                Widget::Brightness | Widget::Timers | Widget::System => Action::Tool(widget),
            };
            let y = b.y + WIDGET_Y + i as i32 * ROW_STEP + if i >= 8 { 44 } else { 0 };
            let row = R(b.x, y, b.w - 52, 36);
            let action = Action::WidgetSettings(widget);
            p.target(row, action);
            let hover = p.hover == Some(action);
            if hover {
                p.s.fill(row, 12, blend(t.bg, t.ink, 0.06));
            }
            let color = if enabled || hover { t.ink } else { t.muted };
            let density = match p.hover {
                Some(Action::PanelScale(size)) => size,
                _ if widget == Widget::Player => {
                    if c.mini_player() {
                        Density::Mini
                    } else {
                        Density::Full
                    }
                }
                _ => c.widget_size(widget),
            };
            let slot = R(row.0, y, 26, 36);
            let glyph = Self::icon_rect(slot, density, 20);
            let cover_slot = (widget == Widget::Player
                && enabled
                && row.2 < 303
                && (c.player_title() || c.player_artist()))
            .then(|| Self::icon_rect(slot, density, 26));
            match widget {
                Widget::Player if cover_slot.is_some() => {}
                Widget::Speaker
                    if enabled && self.audio.output.as_ref().is_some_and(|o| o.muted) =>
                {
                    p.s.muted_device(
                        glyph,
                        mark,
                        t.warning,
                        Some(if hover {
                            blend(t.bg, t.ink, 0.06)
                        } else {
                            t.bg
                        }),
                    )
                }
                Widget::Microphone
                    if enabled && self.audio.mic.as_ref().is_some_and(|m| m.muted) =>
                {
                    p.s.muted_device(
                        glyph,
                        mark,
                        t.warning,
                        Some(if hover {
                            blend(t.bg, t.ink, 0.06)
                        } else {
                            t.bg
                        }),
                    )
                }
                Widget::Speed => {
                    p.speed_mark(Self::icon_rect(slot, density, 22), c.icons.speed, color)
                }
                Widget::Downloads if enabled && self.download.stage.active() => {
                    let ring = Self::icon_rect(slot, density, 26);
                    p.s.ring(
                        ring,
                        2,
                        self.download.progress.fraction.unwrap_or(0.),
                        t.edge,
                        color,
                    );
                    p.s.mark(ring.inset(6), mark, color);
                }
                _ => p.s.mark(glyph, mark, color),
            }
            let max = (row.2 / 2).min(165);
            let font = indicators::caption_size(p.s, label, max, 14, 550);
            let width = p.s.text_width(label, font, 550).min(max);
            p.s.left(R(row.0 + 32, y, width, 36), label, font, 550, color);
            let right = row.0 + row.2;
            p.s.mark(
                R(right - 19, y + 10, 16, 16),
                Mark::Right,
                if hover { t.ink } else { t.muted },
            );
            let x = row.0 + 32 + width + 10;
            let smart = c.smart(widget);
            if smart {
                p.s.mark(R(right - 44, y + 10, 16, 16), Mark::Eye, t.dim);
            }
            let sample = R(x, y, right - x - if smart { 50 } else { 26 }, 36);
            if enabled && sample.2 >= 48 {
                match widget {
                    Widget::Player => self.player_sample(p, sample, cover_slot),
                    Widget::Limits | Widget::Battery => {
                        self.level_sample(p, sample, widget, c.accent)
                    }
                    Widget::Speed => self.speed_sample(p, sample, density),
                    Widget::Mixer => {
                        if let Some(out) = &self.audio.output {
                            p.s.right(
                                sample,
                                &format!("{}%", out.volume),
                                13,
                                600,
                                if out.muted { t.muted } else { t.dim },
                            );
                        }
                    }
                    Widget::Speaker => {
                        if let Some(out) = &self.audio.output {
                            let name = if out.muted {
                                crate::tr!(cfg_muted)
                            } else {
                                crate::tr!(cfg_unmuted)
                            };
                            let font = indicators::caption_size(p.s, name, sample.2, 13, 550);
                            p.s.right(sample, name, font, 550, t.dim);
                        }
                    }
                    Widget::Microphone => {
                        if let Some(mic) = &self.audio.mic {
                            let name = if mic.muted {
                                crate::tr!(cfg_muted)
                            } else {
                                crate::tr!(cfg_unmuted)
                            };
                            let font = indicators::caption_size(p.s, name, sample.2, 13, 550);
                            p.s.right(sample, name, font, 550, t.dim);
                        }
                    }
                    Widget::Brightness | Widget::Timers | Widget::System => {
                        let label = crate::tr!(cfg_open);
                        p.s.right(sample, label, 13, 550, t.dim);
                    }
                    Widget::Downloads => {
                        if self.download.stage.active()
                            && let Some(f) = self.download.progress.fraction
                        {
                            p.s.right(
                                sample,
                                &format!("{:.0}%", f.clamp(0., 1.) * 100.),
                                13,
                                600,
                                t.dim,
                            );
                        }
                    }
                }
            }
            p.switch(R(b.x + b.w - 42, y, 42, 36), switch, enabled);
        }
        if p.hover == Some(Action::Lock) && self.status.is_empty() {
            p.s.right(
                R(b.x, b.y + PANEL_HEIGHT - 35, b.w, 24),
                if c.locked {
                    crate::tr!(cfg_unlock)
                } else {
                    crate::tr!(cfg_lock)
                },
                12,
                500,
                t.dim,
            );
        }
    }

    pub(super) fn languages(&self, p: &mut Paint, b: Body, w: i32, h: i32) {
        let t = p.t;
        // A popup owns the hit map. No underlying toggle can fire through it.
        p.hits = Hits::default();
        p.s.finish();
        let rows = 1 + (Language::ALL.len() - 1).div_ceil(LANGUAGE_COLUMNS) as i32;
        let gap = if h < 232 { 4 } else { 10 };
        let step = ((h - 24 - gap) / rows).min(36);
        let width = b.w.max(368).min(w - 20);
        let height = rows * step + gap + 12;
        let x = (b.x + b.w - width).max(10).min(w - width - 10);
        let y = (b.y + 129).min(h - height - 6).max(6);
        let menu = R(x, y, width, height);
        p.s.fill(menu, 17, blend(t.bg, t.ink, 0.25));
        p.s.fill(menu.inset(1), 16, t.bg);
        let cols = LANGUAGE_COLUMNS as i32;
        let cell = (width - 12 - (cols - 1) * 6) / cols;
        p.rule(x + 14, y + 6 + step + gap / 2, width - 28);
        for (i, option) in Language::ALL.into_iter().enumerate() {
            let r = if option == Language::System {
                R(x + 6, y + 6, width - 12, step)
            } else {
                let slot = i as i32 - 1;
                R(
                    x + 6 + slot % cols * (cell + 6),
                    y + 6 + gap + (1 + slot / cols) * step,
                    cell,
                    step,
                )
            };
            let name = option.native_name();
            let action = Action::Language(option);
            let active = self.cfg.language == option;
            p.target(r, action);
            if active || p.hover == Some(action) {
                p.s.fill(
                    r,
                    12,
                    if p.hover == Some(action) {
                        t.raised
                    } else {
                        t.surface
                    },
                );
            }
            flags::flag(p.s, R(r.0 + 10, r.1 + (step - 16) / 2, 24, 16), option);
            p.s.left(
                R(r.0 + 43, r.1, r.2 - 71, r.3),
                name,
                13,
                if active { 650 } else { 500 },
                t.ink,
            );
            if active {
                p.s.mark(
                    R(r.0 + r.2 - 23, r.1 + (step - 15) / 2, 15, 15),
                    Mark::Check,
                    t.ink,
                );
            }
        }
    }
    pub(super) fn bluetooth_link(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let r = b.row(243);
        let target = R(r.0 - 6, r.1, b.w - 43, r.3);
        let t = p.t;
        let action = Action::Detail(Detail::Bluetooth);
        if c.bluetooth {
            p.target(target, action);
            if p.hover == Some(action) {
                p.s.fill(target, 18, t.surface);
            }
            p.s.mark(R(b.x + b.w - 77, r.1 + 10, 16, 16), Mark::Right, t.dim);
        }
        p.s.mark(
            R(b.x + 3, r.1 + 8, 20, 20),
            DeviceFamily::Bluetooth.mark(c),
            t.ink,
        );
        if c.bluetooth && !self.accessories.is_empty() {
            let count = self.accessories.iter().filter(|a| a.percent <= 100).count();
            p.s.right(
                R(b.x + b.w - 128, r.1, 43, 36),
                &count.to_string(),
                13,
                600,
                t.muted,
            );
        }
        p.s.left(
            R(b.x + 33, r.1, b.w - 128, 36),
            crate::tr!(cfg_bluetooth),
            b.text(),
            500,
            t.ink,
        );
        p.switch(b.end(243, 42), Action::Bluetooth, c.bluetooth);
    }

    pub(super) fn display_link(&self, p: &mut Paint, b: Body, y: i32) {
        p.link(
            R(b.x + (b.w - 176) / 2, b.y + y, 176, 36),
            Action::GoTo(Section::Panel),
            crate::tr!(nav_panel),
            Mark::Right,
        );
    }

    pub(super) fn bluetooth_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        if !self.cfg.battery {
            p.s.center(b.row(82), crate::tr!(cfg_show_battery), 14, 550, t.muted);
            self.display_link(p, b, 126);
            return;
        }
        if !self.cfg.bluetooth || self.accessories.is_empty() {
            let text = if !self.cfg.bluetooth {
                crate::tr!(cfg_bt_off)
            } else if self.probing {
                crate::tr!(cfg_reading)
            } else {
                crate::tr!(cfg_empty)
            };
            p.s.mark(
                R(b.x + b.w / 2 - 16, b.y + 225, 32, 32),
                DeviceFamily::Bluetooth.mark(&self.cfg),
                t.dim,
            );
            let font = indicators::caption_size(p.s, text, b.w, 14, 550);
            p.s.center(b.row(264), text, font, 550, t.muted);
            return;
        }
        for (i, d) in self
            .accessories
            .iter()
            .filter(|d| d.percent <= 100)
            .take(8)
            .enumerate()
        {
            let on = self.cfg.bluetooth_visible(d.key);
            let ink = if on { t.ink } else { t.dim };
            let y = 84 + 45 * i as i32;
            let r = b.row(y);
            p.s.mark(
                R(b.x + 4, r.1 + 9, 18, 18),
                DeviceFamily::accessory(&d.name).mark(&self.cfg),
                ink,
            );
            let label = if self.cfg.private_view() {
                DeviceFamily::accessory(&d.name).title()
            } else {
                &d.name
            };
            p.s.left(R(b.x + 30, r.1, b.w - 145, 36), label, b.text(), 550, ink);
            p.s.right(
                R(b.x + b.w - 110, r.1, 50, 36),
                &format!("{}%", d.percent),
                13,
                600,
                if on {
                    t.levels.map_or(ink, |scale| scale.ink(d.percent))
                } else {
                    ink
                },
            );
            p.switch(b.end(y, 42), Action::BluetoothDevice(d.key), on);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{language, set_language};

    #[test]
    fn language_popup_fits_every_choice_and_owns_all_hits() {
        let previous = language();
        let mut ui = Ui::demo(1_798_538_400);
        ui.section = Section::General;
        ui.language_menu = true;
        for (w, h, dpi) in [
            (404, 174, 96),
            (404, 300, 144),
            (624, 432, 120),
            (706, 536, 192),
        ] {
            ui.max_width = w;
            ui.max_height = h;
            let mut s = Surface::new(w, h, dpi).unwrap();
            for choice in [Language::System, Language::Uk, Language::Be, Language::Pl] {
                ui.cfg.language = choice;
                set_language(choice);
                let hits = ui.draw(&mut s, Some(Page::Settings), 1_798_538_400, None);
                assert_eq!(hits.0.len(), Language::ALL.len());
                for (i, &lang) in Language::ALL.iter().enumerate() {
                    let (R(x, y, width, height), action) = hits.0[i];
                    assert_eq!(action, Action::Language(lang));
                    assert!(x >= 0 && y >= 0 && x + width <= w && y + height <= h);
                    assert!(height >= 18, "{w}x{h} {lang:?}");
                    assert!(s.text_width(lang.native_name(), 13, 650) <= width - 71);
                    for (dx, dy) in [(1, 1), (width / 2, height / 2), (width - 1, height - 1)] {
                        assert_eq!(hits.hit(x + dx, y + dy), Some(action));
                    }
                    for down in [true, false] {
                        let j = hits.adjacent_language(i, down).unwrap();
                        let next = hits.0[j].0;
                        if i != 0 && j != 0 {
                            assert_eq!(next.0, x);
                            assert_eq!(next.1 > y, down);
                        }
                    }
                }
                assert_eq!(hits.adjacent_language(0, true), Some(1));
                assert_eq!(hits.adjacent_language(1, false), Some(0));
                assert_eq!(hits.adjacent_language(2, false), Some(0));
                assert_eq!(hits.adjacent_language(hits.0.len() - 1, true), Some(0));
            }
        }
        set_language(previous);
    }
}
