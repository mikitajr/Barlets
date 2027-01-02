use super::*;
use crate::storage::PlayerButtons;
mod group;

fn surface_height(s: &Surface) -> i32 {
    ((s.size().1 as f64 * 96. / s.dpi as f64).round() as i32).max(40)
}

pub(super) fn transports(buttons: PlayerButtons) -> impl Iterator<Item = Transport> {
    [
        buttons.previous.then_some(Transport::Previous),
        buttons.play.then_some(Transport::Toggle),
        buttons.next.then_some(Transport::Next),
    ]
    .into_iter()
    .flatten()
}

pub(super) struct PlayerGeometry {
    pub width: i32,
    pub text_x: i32,
    pub text_w: i32,
    pub controls: i32,
    pub(super) art: R,
    size: i32,
    artist_size: i32,
    mini: bool,
    cell: i32,
    buttons: PlayerButtons,
    compact: bool,
}
impl Ui {
    fn primary_label(&self) -> &str {
        self.primary_label_for(&self.track)
    }
    fn primary_label_for<'a>(&self, track: &'a Track) -> &'a str {
        if !self.cfg.player_title() {
            self.artist_label_for(track)
        } else if self.cfg.private_view() {
            Self::caption_for(track)
        } else if track.title.trim().is_empty() {
            crate::tr!(system_media)
        } else {
            &track.title
        }
    }
    fn artist_label(&self) -> &str {
        self.artist_label_for(&self.track)
    }
    fn artist_label_for<'a>(&self, track: &'a Track) -> &'a str {
        if track.source.is_none() {
            crate::tr!(system_missing)
        } else if self.cfg.private_view() {
            if track.playing {
                crate::tr!(music_playing)
            } else {
                crate::tr!(music_paused)
            }
        } else if !track.artist.trim().is_empty() {
            &track.artist
        } else if track.name.trim().is_empty() {
            crate::tr!(system_media)
        } else {
            Self::caption_for(track)
        }
    }
    fn cover_rect(mode: Density, mini: bool) -> R {
        if mini {
            return match mode {
                Density::Full => R(3, 6, 28, 28),
                Density::Compact => R(4, 8, 24, 24),
                Density::Mini => R(4, 7, 26, 26),
            };
        }
        match mode {
            Density::Full => R(3, 3, 34, 34),
            Density::Compact => R(5, 6, 28, 28),
            Density::Mini => R(5, 5, 30, 30),
        }
    }
    pub(super) fn player_geometry(&self) -> PlayerGeometry {
        self.player_geometry_on(None, self.cfg.mini_player())
    }
    // The effect shares exactly the same cover anchor without measuring text each frame.
    fn player_leading(
        &self,
        mode: Density,
        mini: bool,
        count: i32,
        gap: i32,
    ) -> (R, i32, i32, i32) {
        let fit = self.cfg.fit_title;
        let (mut text_x, size, cell) = match (mode, mini) {
            (Density::Full, false) => (46, 14, if fit { 22 } else { 28 }),
            (Density::Compact, false) => (40, 13, 22),
            (Density::Mini, false) => (0, 0, 25),
            (Density::Full, true) => (38, 13, 20),
            (Density::Compact, true) => (34, 12, 20),
            (Density::Mini, true) => (0, 0, 20),
        };
        let mut art = Self::cover_rect(mode, mini);
        if self.cfg.controls_left && count > 0 {
            let offset = cell * count + if fit && text_x > 0 { gap } else { 0 };
            art.0 += offset;
            if text_x > 0 {
                text_x += offset;
            }
        }
        (art, text_x, size, cell)
    }
    fn player_geometry_on(&self, canvas: Option<&Surface>, mini: bool) -> PlayerGeometry {
        let mode = self.cfg.density[Widget::Player as usize];
        let buttons = self.cfg.player_buttons();
        let count = transports(buttons).count() as i32;
        let fit = self.cfg.fit_title;
        let compact = mode == Density::Compact;
        let gap = self.control_spacing(canvas.is_some());
        let (art, text_x, size, cell) = self.player_leading(mode, mini, count, gap);
        let artist_size = if mini { 11 } else { 12 };
        // The width picker is a DIP limit for the visible text, independent of line count.
        let max = i32::from(self.cfg.title_limit.clamp(72, 256));
        let text_w = if mode == Density::Mini {
            0
        } else if fit {
            let visible = if let Some(s) = canvas {
                let first = s.text_width(self.primary_label(), size, 600);
                if compact {
                    first
                } else {
                    first.max(s.text_width(self.artist_label(), artist_size, 500))
                }
            } else if compact {
                crate::canvas::label_width(self.primary_label(), size, 600)
            } else {
                let [title, artist] = crate::canvas::label_widths([
                    (self.primary_label(), size, 600),
                    (self.artist_label(), artist_size, 500),
                ]);
                title.max(artist)
            };
            // Leave room for fractional glyph advances at mixed DPI.
            (visible + 2).clamp(12, max)
        } else {
            max
        };
        let text_end = text_x + text_w;
        let body = (text_end + 2).max(if mini { 34 } else { 40 });
        let (controls, width) = if count == 0 {
            (body, body)
        } else if self.cfg.controls_left {
            // Keep the entire transport group and cover stationary as titles change.
            (
                0,
                if text_w > 0 {
                    body
                } else {
                    body + cell * count
                },
            )
        } else {
            let start = if mode == Density::Mini {
                if mini { 34 } else { 39 }
            } else if fit {
                text_end + (text_w + 9) / 10 + gap
            } else {
                text_end + 4
            };
            (start, start + cell * count + 2)
        };
        PlayerGeometry {
            width,
            art,
            text_x,
            text_w,
            size,
            artist_size,
            mini,
            controls,
            cell,
            buttons,
            compact,
        }
    }
    fn leading_controls(&self) -> bool {
        self.cfg.controls_left && transports(self.cfg.player_buttons()).next().is_some()
    }
    pub(super) fn player_effect(&self, s: &mut Surface, t: Theme) {
        if !self.cfg.motion || self.reduced {
            return;
        }
        if !self.players.is_empty() {
            self.group_effect(s, t);
            self.draw_motion(s, None);
            return;
        }
        if self.player_opacity(0, &self.track) == 0 {
            return;
        }
        let oy = (surface_height(s) - 40) / 2;
        let (raw_art, ..) = self.player_leading(
            self.cfg.density[Widget::Player as usize],
            self.cfg.mini_player(),
            transports(self.cfg.player_buttons()).count() as i32,
            self.control_spacing(false),
        );
        let art = R(raw_art.0, raw_art.1 + oy, raw_art.2, raw_art.3);
        let cover = if self.cfg.artwork_colors {
            self.track_art(&self.track).map(|data| data.as_slice())
        } else {
            None
        };
        let art_image = self.strip_art(&self.track);
        let freeze_cover_interior = self.track_fading()
            || self
                .player_level
                .is_some_and(|l| l.session == self.track.session_id && l.phase > 0);
        let progress = (self.cfg.media_progress
            && self.track.source.is_some()
            && self.timeline.is_some_and(|v| v.total_ms > 0))
        .then_some(R(art.0 + 2, oy + 37, art.2 - 4, 2));
        s.prepare_effect(
            crate::canvas::EffectSpec {
                art,
                leading_controls: self.leading_controls(),
                style: self.cfg.effect,
                accent: t.accent,
                light: self.light_bar,
                art_image,
                freeze_cover_interior,
                protect: [progress, None],
            },
            cover,
        );
        self.draw_motion(s, None);
    }
    pub fn draw_motion(&self, s: &mut Surface, _hover: Option<Action>) {
        if self.cfg.motion && !self.reduced {
            let mut opacity = [0; crate::music::MAX_SESSIONS];
            for (i, (out, track)) in opacity.iter_mut().zip(self.player_tracks()).enumerate() {
                *out = self.player_opacity(i, track);
            }
            s.mix_player_effects(self.frame, &self.player_peaks, &opacity);
        }
    }
    pub(super) fn now_playing(&self, p: &mut Paint) {
        if !self.players.is_empty() {
            self.paint_group(p, None);
            return;
        }
        let g = self.player_geometry();
        let sh = surface_height(p.s);
        let oy = (sh - 40) / 2;
        p.hits.4 = self.track.source.map(|_| self.track.session_id);
        let open = if self.cfg.controls_left {
            let start = g.cell * transports(g.buttons).count() as i32;
            R(start, 0, g.width - start, sh)
        } else {
            R(0, 0, g.controls, sh)
        };
        p.target(open, Action::Open(Page::Media));
        self.paint_player(p, &g, (0, oy), self.light_bar);
        self.paint_player_level(p, &self.track, R(g.art.0, g.art.1 + oy, g.art.2, g.art.3));
        self.track_progress(p, g.art, oy, &self.track, self.timeline);
    }

    fn preview_background(&self, p: &mut Paint, area: R, art: R, track: &Track) {
        let selected = match p.hover {
            Some(Action::Motion(effect)) => effect,
            _ => self.cfg.motion.then_some(self.cfg.effect),
        };
        let Some(style) = selected else { return };
        let mut spec = crate::canvas::EffectSpec::new(art, style, p.t.accent, self.cfg.light);
        spec.leading_controls = self.leading_controls();
        let colors = self.cfg.artwork_colors;
        let cover = if colors {
            self.track_art(track).map(|data| data.as_slice())
        } else {
            None
        };
        p.s.effect_sample(area, spec, cover, p.t.surface);
    }

    /// Reuse the strip renderer on the settings canvas. No additional window,
    /// media polling, animation clock or active transport controls are needed.
    pub(super) fn player_sample(&self, p: &mut Paint, area: R, cover_slot: Option<R>) {
        if area.3 > 40 && !self.players.is_empty() {
            self.paint_group(p, Some(area));
            return;
        }
        let mini = match p.hover {
            Some(Action::PanelScale(scale)) => scale == Density::Mini,
            _ => self.cfg.mini_player(),
        };
        let mut g = self.player_geometry_on(Some(p.s), mini);
        let inline = area.3 <= 40;
        let detached = cover_slot.is_some();
        let narrow = g.width - g.text_w - if detached { g.text_x } else { 0 }
            + if g.text_w > 0 { 88 } else { 0 }
            > area.2;
        if inline && (narrow || (detached && self.cfg.controls_left)) {
            // A detached cover is already the first glyph of this narrow row.
            // Never place leading controls after it. The player tab shows the full strip.
            g.buttons = PlayerButtons {
                previous: false,
                play: false,
                next: false,
            };
            let art = Self::cover_rect(self.cfg.density[Widget::Player as usize], mini);
            if g.text_w > 0 {
                g.text_x -= g.art.0 - art.0;
            }
            g.art = art;
            g.width = (g.text_x + g.text_w).max(if mini { 34 } else { 40 });
        }
        if detached {
            g.width -= g.text_x;
            g.controls -= g.text_x;
            g.text_x = 0;
        }
        let overflow = (g.width - area.2 + if inline { 0 } else { 16 })
            .max(0)
            .min(g.text_w.saturating_sub(12).max(0));
        g.width -= overflow;
        if !self.cfg.controls_left {
            g.controls -= overflow;
        }
        g.text_w -= overflow;
        let x = area.0
            + if inline {
                area.2 - g.width
            } else {
                (area.2 - g.width) / 2
            };
        let y = area.1 + (area.3 - 40) / 2;
        if !inline {
            p.s.fill(area, 16, p.t.surface);
            let art = R(g.art.0 + x, g.art.1 + y, g.art.2, g.art.3);
            self.preview_background(p, R(x, y, g.width, 40), art, &self.track);
        }
        if let Some(R(left, top, w, h)) = cover_slot {
            g.art = R(left - x, top - y, w, h);
        }
        let before = p.hits.0.len();
        self.paint_player(p, &g, (x, y), self.cfg.light);
        if !inline {
            let art = R(g.art.0 + x, g.art.1 + y, g.art.2, g.art.3);
            self.track_progress(p, art, y, &self.track, self.timeline);
        }
        p.hits.0.truncate(before);
    }

    fn paint_player(&self, p: &mut Paint, g: &PlayerGeometry, (ox, oy): (i32, i32), light: bool) {
        let t = p.t;
        let track = &self.track;
        let R(x, y, w, h) = g.art;
        let art = R(ox + x, oy + y, w, h);
        self.paint_track_content(
            p,
            track,
            [art, R(ox + g.text_x, oy, g.text_w, 40)],
            light,
            |p, track| {
                if g.text_w > 0 {
                    let primary = if g.compact {
                        R(ox + g.text_x, oy + 10, g.text_w, 19 + i32::from(g.mini))
                    } else {
                        R(ox + g.text_x, oy + 3 + i32::from(g.mini), g.text_w, 19)
                    };
                    p.s.left(primary, self.primary_label_for(track), g.size, 600, t.ink);
                    if !g.compact {
                        p.s.left(
                            R(ox + g.text_x, oy + 21 - i32::from(g.mini), g.text_w, 17),
                            self.artist_label_for(track),
                            g.artist_size,
                            500,
                            t.muted,
                        );
                    }
                }
            },
        );
        let mut x = ox + g.controls;
        for action in transports(g.buttons) {
            p.transport(self, track, R(x, oy + 4, g.cell, 32), action);
            x += g.cell;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::px;

    const PLAYER: Option<Page> = Some(Page::Strip(Widget::Player));

    #[test]
    fn both_control_sides_keep_art_and_button_widths_fixed_and_route_each_target() {
        for controls_left in [true, false] {
            for mode in [Density::Full, Density::Compact, Density::Mini] {
                for scale in [Density::Full, Density::Mini] {
                    for fit in [false, true] {
                        for mask in 0..8 {
                            let mut ui = Ui::demo(0);
                            ui.cfg.controls_left = controls_left;
                            ui.cfg.motion = false;
                            ui.cfg.fit_title = fit;
                            ui.cfg.set_panel_scale(scale);
                            ui.cfg.density[Widget::Player as usize] = mode;
                            *ui.cfg.player_buttons_mut() = PlayerButtons {
                                previous: mask & 1 != 0,
                                play: mask & 2 != 0,
                                next: mask & 4 != 0,
                            };
                            ui.track.title = "Sol".into();
                            ui.track.artist = "A".into();
                            let short = ui.player_geometry();
                            ui.track.title = "A considerably longer title ".repeat(12);
                            let long = ui.player_geometry();
                            assert_eq!(short.art, long.art);
                            assert_eq!(short.cell, long.cell);
                            if controls_left && mask > 0 {
                                assert_eq!(short.controls, long.controls);
                                let end = long.controls
                                    + long.cell * transports(long.buttons).count() as i32;
                                assert!(
                                    end <= long.art.0,
                                    "controls end at {end}, cover begins at {}",
                                    long.art.0
                                );
                            } else if mask > 0 {
                                assert!(long.art.0 + long.art.2 <= long.controls);
                            }
                            if long.text_w > 0 {
                                assert!(long.art.0 + long.art.2 <= long.text_x);
                                assert!(long.text_x + long.text_w <= long.width);
                            }
                            for dpi in [96, 144, 192] {
                                let mut surface = Surface::new(long.width, 40, dpi).unwrap();
                                let hits = ui.draw(&mut surface, PLAYER, 0, None);
                                assert_eq!(
                                    hits.hit(long.art.0 + long.art.2 / 2, 20),
                                    Some(Action::Open(Page::Media))
                                );
                                for (i, action) in transports(long.buttons).enumerate() {
                                    let x = long.controls + i as i32 * long.cell + long.cell / 2;
                                    assert_eq!(hits.hit(x, 20), Some(Action::Control(action)));
                                }
                                if long.text_w > 0 {
                                    assert_eq!(
                                        hits.hit(long.text_x, 20),
                                        Some(Action::Open(Page::Media))
                                    );
                                }
                                for x in 0..long.width - 2 {
                                    assert_eq!(
                                        hits.0.iter().filter(|(r, _)| r.hit(x, 20)).count(),
                                        1
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn hover_previews_the_real_effect_without_a_timer_or_a_change_to_settings() {
        let mut ui = Ui::demo(10);
        ui.section = Section::Player;
        ui.detail = Detail::PlayerLook;
        ui.cfg.motion = false;
        let page = Some(Page::Settings);
        let (w, h) = ui.size(page);
        for count in [1, 3] {
            crate::view::sample::players(&mut ui, count);
            for (dpi, light) in [(96, false), (144, true)] {
                ui.cfg.light = light;
                let mut s = Surface::new(w, h, dpi).unwrap();
                let hits = ui.draw(&mut s, page, 10, None);
                let width = s.size().0;
                let band = (px(85, dpi) as usize * width)..(px(147, dpi) as usize * width);
                let before = s.pixels()[band.clone()].to_vec();
                let mut samples = vec![before.clone()];
                for effect in [Effect::Silk, Effect::Prism, Effect::Rhythm] {
                    let hover = Some(Action::Motion(Some(effect)));
                    let current = ui.draw(&mut s, page, 10, hover);
                    assert_eq!(hits.0, current.0);
                    assert_eq!(hits.2, current.2);
                    let still = s.pixels()[band.clone()].to_vec();
                    assert!(!samples.contains(&still), "{count} {light} {effect:?}");
                    s.play_effect(132);
                    assert_eq!(s.pixels()[band.clone()], still);
                    samples.push(still);
                }
                ui.draw(&mut s, page, 10, None);
                assert_eq!(s.pixels()[band], before);
                assert!(!ui.cfg.motion);
            }
        }
    }

    #[test]
    fn player_sizes_respect_the_selected_text_width() {
        let mut ui = Ui::demo(0);
        for (mode, left, right) in [
            (Density::Full, 276, 280),
            (Density::Compact, 252, 256),
            (Density::Mini, 65, 66),
        ] {
            ui.cfg.density[Widget::Player as usize] = mode;
            for (leading, width) in [(true, left), (false, right)] {
                ui.cfg.controls_left = leading;
                assert_eq!(ui.size(PLAYER), (width, 40));
            }
        }
    }

    #[test]
    fn every_player_button_set_packs_visible_actions_after_the_media_target() {
        let mut ui = Ui::demo(0);
        ui.cfg.controls_left = false;
        ui.cfg.motion = false;
        ui.cfg.control_gap = 13;
        ui.track.title = "Long title ".repeat(6);
        // The title fills its 144 DIP slot in both layouts. No active buttons means
        // no gap or breathing room, and a square cover-only Mini.
        for (scale, mode, fit, start, cell, alone) in [
            (Density::Full, Density::Full, false, 194, 28, 192),
            (Density::Full, Density::Full, true, 218, 22, 192),
            (Density::Full, Density::Compact, false, 188, 22, 186),
            (Density::Full, Density::Compact, true, 212, 22, 186),
            (Density::Full, Density::Mini, true, 39, 25, 40),
            (Density::Mini, Density::Full, false, 186, 20, 184),
            (Density::Mini, Density::Full, true, 210, 20, 184),
            (Density::Mini, Density::Compact, false, 182, 20, 180),
            (Density::Mini, Density::Compact, true, 206, 20, 180),
            (Density::Mini, Density::Mini, true, 34, 20, 34),
        ] {
            ui.cfg.set_panel_scale(scale);
            ui.cfg.density[Widget::Player as usize] = mode;
            ui.cfg.fit_title = fit;
            for source in [Kind::Spotify, Kind::Browser] {
                ui.track.source = Some(source);
                for mask in 0..8 {
                    let [previous, play, next] = [1, 2, 4].map(|bit| mask & bit != 0);
                    *ui.cfg.player_buttons_mut() = PlayerButtons {
                        previous,
                        play,
                        next,
                    };
                    let expected = [
                        previous.then_some(Action::Control(Transport::Previous)),
                        play.then_some(Action::Control(Transport::Toggle)),
                        next.then_some(Action::Control(Transport::Next)),
                    ];
                    let actions = expected.into_iter().flatten();
                    let count = actions.clone().count() as i32;
                    let open = if count == 0 { alone } else { start };
                    let width = if count == 0 {
                        alone
                    } else {
                        start + count * cell + 2
                    };
                    assert_eq!(
                        ui.size(PLAYER),
                        (width, 40),
                        "{mode:?} {fit} {source:?} {mask}"
                    );
                    for dpi in [96, 120, 144, 192] {
                        let mut surface = Surface::new(width, 40, dpi).unwrap();
                        let hits = ui.draw(&mut surface, PLAYER, 0, None);
                        assert_eq!(
                            surface.size(),
                            (px(width, dpi) as usize, px(40, dpi) as usize)
                        );
                        assert_eq!(hits.0.len(), count as usize + 1);
                        assert_eq!(hits.0[0], (R(0, 0, open, 40), Action::Open(Page::Media)));
                        for (i, action) in actions.clone().enumerate() {
                            let rect = R(start + i as i32 * cell, 4, cell, 32);
                            assert_eq!(hits.0[i + 1], (rect, action));
                            assert!(rect.scaled(dpi).right <= px(width, dpi));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn artist_only_uses_the_visible_label_for_width_and_paint() {
        let mut ui = Ui::demo(0);
        ui.cfg.controls_left = false;
        ui.cfg.motion = false;
        ui.cfg.fit_title = true;
        ui.cfg.control_gap = 11;
        ui.cfg.set_player_title(false);
        for (source, name, artist, label) in [
            (Some(Kind::Spotify), "Spotify", "Луна", "Луна"),
            (Some(Kind::Spotify), "Spotify", "   ", "Spotify"),
            (Some(Kind::Browser), "", "", crate::tr!(system_media)),
            (None, "", "", crate::tr!(system_missing)),
        ] {
            ui.track.source = source;
            ui.track.name = name;
            ui.track.title = "Hidden title ".repeat(20);
            ui.track.artist = artist.into();
            assert_eq!(ui.primary_label(), label);
            let g = ui.player_geometry();
            let width = (crate::canvas::label_width(label, 13, 600) + 2).clamp(12, 144);
            assert_eq!(g.text_w, width);
            assert_eq!(g.controls - g.text_x - width, (width + 9) / 10 + 11);
            let mut s = Surface::new(g.width, 40, 144).unwrap();
            ui.draw(&mut s, PLAYER, 0, None);
            let pixels = s.pixels().to_vec();
            ui.track.title = "X".into();
            ui.draw(&mut s, PLAYER, 0, None);
            assert_eq!(ui.player_geometry().width, g.width);
            assert!(pixels == s.pixels());
        }
    }

    #[test]
    fn player_type_is_centered_by_visible_ink() {
        let mut ui = Ui::demo(0);
        ui.cfg.motion = false;
        ui.cfg.fit_title = false;
        let samples = [
            ("Peach Skies", "Luna Arcade"),
            ("Город в огнях", "Алиса"),
            ("Северный ветер", "Линия"),
            ("Море", "Дайте танк (!)"),
        ];
        for scale in [Density::Full, Density::Mini] {
            ui.cfg.set_panel_scale(scale);
            for (artist, title) in [(true, true), (false, true), (true, false)] {
                ui.cfg.set_player_artist(artist);
                ui.cfg.set_player_title(title);
                let g = ui.player_geometry();
                for dpi in [96, 120, 144, 168, 192, 240] {
                    let mut s = Surface::new(g.width, 40, dpi).unwrap();
                    let mut centers = 0.;
                    for (title, artist) in samples {
                        ui.track.title = title.into();
                        ui.track.artist = artist.into();
                        ui.draw(&mut s, PLAYER, 0, None);
                        let left = px(g.text_x, dpi) as usize;
                        let right = px(g.text_x + g.text_w, dpi) as usize;
                        let mut visible = s
                            .pixels()
                            .chunks_exact(s.size().0)
                            .enumerate()
                            .filter(|(_, row)| row[left..right].iter().any(|&p| p >> 24 >= 64))
                            .map(|(i, _)| i);
                        let first = visible.next().expect("title");
                        let last = visible.next_back().expect("visible glyphs");
                        centers += (first + last + 1) as f32 * 48. / dpi as f32;
                    }
                    let center = centers / samples.len() as f32;
                    assert!(
                        (center - 20.).abs() <= 1.1,
                        "{scale:?} artist={artist} title={title} at {dpi} dpi, center {center}"
                    );
                }
            }
        }
    }

    #[test]
    fn visualizer_moves_across_the_background_and_preserves_the_foreground() {
        let mut ui = Ui::demo(0);
        for leading in [false, true] {
            ui.cfg.controls_left = leading;
            for mode in [Density::Full, Density::Compact, Density::Mini] {
                ui.cfg.density[0] = mode;
                let g = ui.player_geometry();
                for (dpi, light) in [(96, false), (120, true), (144, false), (192, true)] {
                    ui.light_bar = light;
                    let mut s = Surface::new(g.width, 40, dpi).unwrap();
                    let (w, h) = s.size();
                    let art = g.art.scaled(dpi);
                    let before = if leading { art.left as usize } else { 0 };
                    let after = art.right as usize;
                    ui.cfg.motion = false;
                    ui.draw(&mut s, PLAYER, 0, None);
                    let still = s.pixels().to_vec();
                    ui.cfg.motion = true;
                    for style in [Effect::Silk, Effect::Rhythm, Effect::Prism] {
                        ui.cfg.effect = style;
                        ui.frame = 0;
                        ui.draw(&mut s, PLAYER, 0, None);
                        let start = s.pixels().to_vec();
                        ui.frame = 45;
                        ui.draw_motion(&mut s, None);
                        let mut moving = [false; 3];
                        let mut cover_moved = false;
                        let mut highlights = 0usize;
                        let mut bottom_active = false;
                        let halo = crate::canvas::px(5, dpi) as usize;
                        let halo_left = before.saturating_sub(halo);
                        let halo_right = (after + halo).min(w);
                        let span = halo_left + w - halo_right;
                        for (i, &p) in s.pixels().iter().enumerate() {
                            let x = i % w;
                            let y = i / w;
                            assert!(
                                [0, 8, 16].iter().all(|shift| (p >> shift) & 255 <= p >> 24),
                                "invalid premul {p:#010x} in {mode:?} {dpi} {style:?}"
                            );
                            if y == 0 || (style != Effect::Rhythm && y == h - 1) {
                                assert_eq!(p, still[i]);
                            } else if (before..after).contains(&x) {
                                cover_moved |= p != start[i];
                            } else if (halo_left..halo_right).contains(&x) {
                                continue;
                            } else if still[i] >> 24 == 255 {
                                assert_eq!(p, still[i]);
                            } else {
                                if y == h - 1 && (p >> 24) > (still[i] >> 24) + 12 {
                                    bottom_active = true;
                                }
                                if p != start[i] {
                                    let pos = if x < halo_left {
                                        x
                                    } else {
                                        x - halo_right + halo_left
                                    };
                                    moving[3 * pos / span] = true;
                                }
                                let delta = (p >> 24).abs_diff(still[i] >> 24);
                                assert!(delta <= 72);
                                highlights += usize::from(delta > 51);
                            }
                        }
                        if style == Effect::Rhythm {
                            assert!(
                                bottom_active,
                                "Beat should touch bottom pixel for {mode:?} {dpi}"
                            );
                        }
                        assert!(highlights < w * h / 8, "bright crests should stay local");
                        assert!(
                            moving.iter().all(|&v| v),
                            "{mode:?} {dpi} {style:?} leading={leading} {moving:?}"
                        );
                        assert!(
                            cover_moved,
                            "cover should animate for {mode:?} {dpi} {style:?}"
                        );
                        for frame in [87, 119, 120] {
                            ui.frame = frame;
                            ui.draw_motion(&mut s, None);
                        }
                        assert!(s.pixels() == start, "loop seam in {mode:?} {dpi} {style:?}");
                    }
                }
            }
        }
        // Full 48-DIP taskbar height grounds Beat right onto row 47 while centering cover/text.
        ui.cfg.density[0] = Density::Full;
        ui.cfg.motion = true;
        ui.cfg.effect = Effect::Rhythm;
        ui.light_bar = false;
        let g = ui.player_geometry();
        let mut tall = Surface::new(g.width, 48, 96).unwrap();
        ui.frame = 18;
        ui.draw(&mut tall, PLAYER, 0, None);
        let (tw, th) = tall.size();
        assert_eq!(th, 48);
        assert!(
            tall.pixels()[47 * tw + g.art.2 as usize + 12..]
                .iter()
                .any(|&p| p >> 24 >= 20),
            "Beat must reach row 47 on a 48-DIP taskbar"
        );
    }

    #[test]
    fn visualizer_honors_pause_motion_switch_and_system_preference() {
        let mut ui = Ui::demo(0);
        let mut s = Surface::new(ui.size(PLAYER).0, 40, 120).unwrap();
        for (playing, motion, reduced) in [
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            ui.track.playing = playing;
            ui.cfg.motion = motion;
            ui.reduced = reduced;
            ui.frame = 0;
            ui.draw(&mut s, PLAYER, 0, None);
            let before = s.pixels().to_vec();
            ui.frame = 55;
            ui.draw_motion(&mut s, None);
            assert!(s.pixels() == before);
            ui.draw(&mut s, PLAYER, 0, None);
            assert!(s.pixels() == before);
        }
    }
}
