//! Taskbar appearance, language list and accessory selection.
use super::*;
use crate::i18n::Language;

const LANGUAGE_COLUMNS: usize = 2;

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
        let weight = b.end(193, r.2);
        let label = R(b.x, weight.1, b.w - weight.2 - 6, 36);
        let caption = crate::tr!(cfg_icon_weight);
        p.s.left(
            label,
            caption,
            indicators::caption_size(p.s, caption, label.2, b.text(), 550),
            550,
            t.ink,
        );
        p.choices(
            weight,
            &[
                (crate::tr!(icons_regular), Action::ThinIcons(false)),
                (crate::tr!(icons_thin), Action::ThinIcons(true)),
            ],
            Some(Action::ThinIcons(c.thin_icons)),
        );
        self.settings_slider(p, b, 243, Action::HoverDelay(c.hover_delay_ms));
        p.rule(b.x, b.y + 300, b.w);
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
            (320, Section::Alerts, corner, duration),
            (
                406,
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
            let area = R(b.x, b.y + dy, b.w, 76);
            p.button(area, action, t.surface, 17);
            let (name, mark, _) = section.info();
            let tile = R(b.x + 14, area.1 + 18, 40, 40);
            p.s.fill(tile, 13, blend(t.surface, t.ink, 0.06));
            p.s.mark(tile.inset(9), mark, t.ink);
            let right = area.0 + area.2 - 40;
            let info = (p.s.text_width(detail, 13, 550) + 12).min(b.w / 3);
            let w = right - b.x - 66 - info;
            let font = indicators::caption_size(p.s, name, w, 16, 650);
            p.s.left(R(b.x + 66, area.1 + 14, w, 26), name, font, 650, t.ink);
            p.s.left(
                R(b.x + 66, area.1 + 40, w, 22),
                desc,
                indicators::caption_size(p.s, desc, w, 13, 500),
                500,
                t.dim,
            );
            p.s.right(
                R(right - info, area.1, info, 76),
                detail,
                indicators::caption_size(p.s, detail, info, 13, 550),
                550,
                t.dim,
            );
            p.s.mark(R(right + 10, area.1 + 29, 18, 18), Mark::Right, t.muted);
        }
    }

    // Both pages share widget order, names, icons and settings.
    pub(super) fn widget_rows(&self) -> [(Widget, &'static str, Mark, bool); 7] {
        let c = &self.cfg;
        [
            (
                Widget::Player,
                crate::tr!(screen_player),
                Mark::Music,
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
            (Widget::Speed, crate::tr!(screen_speed), Mark::Dial, c.speed),
            (Widget::Mixer, crate::tr!(screen_mixer), Mark::Mix, c.mixer),
            (
                Widget::Microphone,
                crate::tr!(screen_microphone),
                Mark::Mic,
                c.microphone,
            ),
            (
                Widget::Downloads,
                crate::tr!(dl_title),
                Mark::Download,
                c.downloads,
            ),
        ]
    }
    pub(super) fn display_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        let selected = match p.hover {
            Some(Action::Accent(color)) if !c.level_colors => color,
            _ => c.accent,
        };
        let control_width = (b.w - 100).min(236);
        let area = b.end(74, control_width);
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

        for (i, (widget, label, mark, enabled)) in self.widget_rows().into_iter().enumerate() {
            let switch = match widget {
                Widget::Player => Action::Media,
                Widget::Limits => Action::Ai,
                Widget::Battery => Action::Battery,
                Widget::Speed => Action::Speed,
                Widget::Mixer => Action::Mixer,
                Widget::Microphone => Action::Microphone,
                Widget::Downloads => Action::Downloads,
            };
            let y = b.y + 114 + i as i32 * 40;
            let row = R(b.x, y, b.w - 52, 40);
            let action = match widget {
                Widget::Battery => Action::Detail(Detail::Battery(crate::charge::Scope::Common)),
                Widget::Limits => Action::Detail(Detail::LimitStyle(None)),
                _ => Action::WidgetSettings(widget),
            };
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
            let slot = R(row.0, y, 26, 40);
            let glyph = Self::icon_rect(slot, density, 20);
            let cover_slot = (widget == Widget::Player
                && enabled
                && row.2 < 303
                && (c.player_title() || c.player_artist()))
            .then(|| Self::icon_rect(slot, density, 26));
            match widget {
                Widget::Player if cover_slot.is_some() => {}
                Widget::Microphone
                    if enabled && self.audio.mic.as_ref().is_some_and(|m| m.muted) =>
                {
                    p.s.mark(glyph, Mark::MicOff, t.warning)
                }
                Widget::Speed => {
                    super::super::speed::meter(p, Self::icon_rect(slot, density, 22), color)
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
            p.s.left(R(row.0 + 32, y, width, 40), label, font, 550, color);
            let right = row.0 + row.2;
            p.s.mark(
                R(right - 19, y + 12, 16, 16),
                Mark::Right,
                if hover { t.ink } else { t.muted },
            );
            let x = row.0 + 32 + width + 10;
            let sample = R(x, y, right - x - 26, 40);
            if enabled && sample.2 >= 48 {
                match widget {
                    Widget::Player => self.player_sample(p, sample, cover_slot),
                    Widget::Limits | Widget::Battery => {
                        self.level_sample(p, sample, widget, selected)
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
            p.switch(R(b.x + b.w - 42, y, 42, 40), switch, enabled);
        }
        p.rule(b.x, b.y + 397, b.w);
        let modes = b.end(409, control_width);
        let label = R(b.x, modes.1, b.w - modes.2 - 8, modes.3);
        let name = crate::tr!(cfg_indicator_colors);
        p.s.left(
            label,
            if p.s.text_width(name, b.text(), 550) <= label.2 {
                name
            } else {
                crate::tr!(cfg_color)
            },
            b.text(),
            550,
            t.ink,
        );
        p.choices(
            modes,
            &[
                (crate::tr!(cfg_dynamic_color), Action::LevelColors(true)),
                (crate::tr!(cfg_single_color), Action::LevelColors(false)),
            ],
            Some(Action::LevelColors(c.level_colors)),
        );

        if let Some(scale) = t.levels {
            let start = b.x + 19;
            let span = b.w - 38;
            for (n, label) in levels::TICKS {
                let x = start + (span * i32::from(n) + 50) / 100;
                p.s.center(R(x - 21, b.y + 450, 42, 23), label, 13, 600, scale.ink(n));
            }
            p.s.color_ramp(R(start - 4, b.y + 478, span + 8, 8), scale.stops());
        } else {
            let selected = if let Some(Action::Accent(color)) = p.hover {
                color
            } else {
                c.accent
            };
            let y = b.y + 471;
            let colors = Accent::ALL;
            let n = colors.len() as i32;
            for (i, color) in colors.into_iter().enumerate() {
                let left = b.x + i as i32 * b.w / n;
                let right = b.x + (i as i32 + 1) * b.w / n;
                let x = (left + right) / 2;
                let ink = color.rgb(c.light);
                p.target(R(left, y - 20, right - left, 40), Action::Accent(color));
                if color == c.accent {
                    p.s.fill(R(x - 16, y - 16, 32, 32), 16, ink);
                    p.s.fill(R(x - 14, y - 14, 28, 28), 14, t.bg);
                }
                let a = if color == selected { 12 } else { 11 };
                p.s.fill(R(x - a, y - a, 2 * a, 2 * a), a, ink);
                if color == c.accent {
                    p.s.mark(R(x - 7, y - 7, 14, 14), Mark::Check, t.contrast);
                }
            }
        }

        if p.hover == Some(Action::Lock) && self.status.is_empty() {
            p.s.right(
                R(b.x, b.y + 498, b.w, 24),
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
        p.s.mark(R(b.x + 3, r.1 + 8, 20, 20), Mark::Bluetooth, t.ink);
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
                Mark::Bluetooth,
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
            p.s.mark(R(b.x + 4, r.1 + 9, 18, 18), Mark::Bluetooth, ink);
            p.s.left(R(b.x + 30, r.1, b.w - 145, 36), &d.name, b.text(), 550, ink);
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
