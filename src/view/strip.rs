use super::*;
use crate::storage::PlayerButtons;

fn transports(buttons: PlayerButtons) -> impl Iterator<Item = Transport> {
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
    art: R,
    size: i32,
    cell: i32,
    buttons: PlayerButtons,
    compact: bool,
}
impl Ui {
    fn primary_label(&self) -> &str {
        if !self.cfg.player_title() {
            self.artist_label()
        } else if self.track.title.trim().is_empty() {
            crate::tr!(system_media)
        } else {
            &self.track.title
        }
    }
    fn artist_label(&self) -> &str {
        if self.track.source.is_none() {
            crate::tr!(system_missing)
        } else if !self.track.artist.trim().is_empty() {
            &self.track.artist
        } else if self.track.name.trim().is_empty() {
            crate::tr!(system_media)
        } else {
            self.player_caption()
        }
    }
    fn cover_rect(mode: Density) -> R {
        match mode {
            Density::Full => R(3, 3, 34, 34),
            Density::Compact => R(5, 6, 28, 28),
            Density::Mini => R(5, 5, 30, 30),
        }
    }
    pub(super) fn player_geometry(&self) -> PlayerGeometry {
        self.player_geometry_on(None)
    }
    fn player_geometry_on(&self, canvas: Option<&Surface>) -> PlayerGeometry {
        let mode = self.cfg.density[Widget::Player as usize];
        let mut buttons = self.cfg.player_buttons();
        buttons.favorite = buttons.favorite && self.spotify_track();
        let count = transports(buttons).count() as i32 + i32::from(buttons.favorite);
        let fit = self.cfg.fit_title;
        let compact = mode == Density::Compact;
        let (text_x, size, cell) = match mode {
            Density::Full => (46, 14, if fit { 22 } else { 28 }),
            Density::Compact => (40, 13, 22),
            Density::Mini => (0, 0, 25),
        };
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
                    first.max(s.text_width(self.artist_label(), 12, 500))
                }
            } else if compact {
                crate::canvas::label_width(self.primary_label(), size, 600)
            } else {
                let [title, artist] = crate::canvas::label_widths([
                    (self.primary_label(), size, 600),
                    (self.artist_label(), 12, 500),
                ]);
                title.max(artist)
            };
            // Leave room for fractional glyph advances at mixed DPI.
            (visible + 2).clamp(12, max)
        } else {
            max
        };
        let text_end = text_x + text_w;
        let controls = if count == 0 {
            // Keep the entire strip clickable, including the cover-only square.
            (text_end + 2).max(40)
        } else if mode == Density::Mini {
            39
        } else if fit {
            let gap = canvas.and(self.gap_preview).unwrap_or(self.cfg.control_gap);
            text_end + (text_w + 9) / 10 + i32::from(gap.min(32))
        } else {
            text_end + 4
        };
        let width = if count == 0 {
            controls
        } else {
            controls + cell * count + 2
        };
        PlayerGeometry {
            width,
            art: Self::cover_rect(mode),
            text_x,
            text_w,
            size,
            controls,
            cell,
            buttons,
            compact,
        }
    }
    pub(super) fn player_effect(&self, s: &mut Surface, t: Theme) {
        if !self.track.playing || !self.cfg.motion || self.reduced {
            return;
        }
        let art = Self::cover_rect(self.cfg.density[Widget::Player as usize]);
        let cover = if self.cfg.artwork_colors {
            self.track.cover.as_deref().map(Vec::as_slice)
        } else {
            None
        };
        s.prepare_effect(
            crate::canvas::EffectSpec {
                art,
                style: self.cfg.effect,
                accent: t.accent,
                light: self.light_bar,
            },
            cover,
        );
        self.draw_motion(s, None);
    }
    pub fn draw_motion(&self, s: &mut Surface, _hover: Option<Action>) {
        if self.track.playing && self.cfg.motion && !self.reduced {
            s.play_effect(self.frame);
        }
    }
    pub(super) fn now_playing(&self, p: &mut Paint) {
        let g = self.player_geometry();
        p.bare(R(0, 0, g.controls, 40), Action::Open(Page::Media));
        self.paint_player(p, &g, (0, 0), self.light_bar);
    }

    /// Reuse the strip renderer on the settings canvas. No additional window,
    /// media polling, animation clock or active transport controls are needed.
    pub(super) fn player_sample(&self, p: &mut Paint, area: R) {
        let mut g = self.player_geometry_on(Some(p.s));
        let inline = area.3 == 40;
        if inline && g.width - g.text_w + if g.text_w > 0 { 74 } else { 0 } > area.2 {
            // A narrow taskbar settings row can fit the artwork and the label.
            // Keep the full set of buttons in the dedicated player preview.
            g.buttons = PlayerButtons {
                previous: false,
                play: false,
                next: false,
                favorite: false,
            };
            g.width = (g.text_x + g.text_w).max(40);
        }
        let overflow = (g.width - area.2 + if inline { 0 } else { 16 })
            .max(0)
            .min(g.text_w.saturating_sub(12).max(0));
        g.width -= overflow;
        g.controls -= overflow;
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
        }
        let before = p.hits.0.len();
        self.paint_player(p, &g, (x, y), self.cfg.light);
        p.hits.0.truncate(before);
    }

    fn paint_player(&self, p: &mut Paint, g: &PlayerGeometry, (ox, oy): (i32, i32), light: bool) {
        let t = p.t;
        let track = &self.track;
        let R(x, y, w, h) = g.art;
        self.art(p, R(ox + x, oy + y, w, h), light);
        if g.text_w > 0 {
            let primary = if g.compact {
                R(ox + g.text_x, oy + 10, g.text_w, 19)
            } else {
                // Center the visible two-line block against the 34-DIP cover.
                // The font's line boxes include space for ascenders and descenders.
                R(ox + g.text_x, oy + 3, g.text_w, 19)
            };
            p.s.left(primary, self.primary_label(), g.size, 600, t.ink);
            if !g.compact {
                p.s.left(
                    R(ox + g.text_x, oy + 21, g.text_w, 17),
                    self.artist_label(),
                    12,
                    500,
                    t.muted,
                );
            }
        }
        let mut x = ox + g.controls;
        for action in transports(g.buttons) {
            p.transport(track, R(x, oy + 4, g.cell, 32), action);
            x += g.cell;
        }
        if g.buttons.favorite {
            self.star(p, R(x, oy + 4, g.cell, 32));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::px;

    const PLAYER: Option<Page> = Some(Page::Strip(Widget::Player));

    #[test]
    fn player_sizes_respect_the_selected_text_width() {
        let mut ui = Ui::demo(0);
        for (mode, width) in [
            (Density::Full, 308),
            (Density::Compact, 278),
            (Density::Mini, 66),
        ] {
            ui.cfg.density[Widget::Player as usize] = mode;
            assert_eq!(ui.size(PLAYER), (width, 40));
        }
    }

    #[test]
    fn every_player_button_set_packs_visible_actions_after_the_media_target() {
        let mut ui = Ui::demo(0);
        ui.cfg.motion = false;
        ui.cfg.control_gap = 13;
        ui.track.title = "Long title ".repeat(6);
        // The title fills its 144 DIP slot in both layouts. No active buttons means
        // no gap or breathing room, and a square cover-only Mini.
        for (mode, fit, start, cell, alone) in [
            (Density::Full, false, 194, 28, 192),
            (Density::Full, true, 218, 22, 192),
            (Density::Compact, false, 188, 22, 186),
            (Density::Compact, true, 212, 22, 186),
            (Density::Mini, true, 39, 25, 40),
        ] {
            ui.cfg.density[Widget::Player as usize] = mode;
            ui.cfg.fit_title = fit;
            for source in [Kind::Spotify, Kind::Browser] {
                ui.track.source = Some(source);
                for mask in 0..16 {
                    let [previous, play, next, favorite] = [1, 2, 4, 8].map(|bit| mask & bit != 0);
                    *ui.cfg.player_buttons_mut() = PlayerButtons {
                        previous,
                        play,
                        next,
                        favorite,
                    };
                    let expected = [
                        previous.then_some(Action::Control(Transport::Previous)),
                        play.then_some(Action::Control(Transport::Toggle)),
                        next.then_some(Action::Control(Transport::Next)),
                        (favorite && source == Kind::Spotify).then_some(Action::Star),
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
        for (artist, title) in [(true, true), (false, true), (true, false)] {
            ui.cfg.set_player_artist(artist);
            ui.cfg.set_player_title(title);
            let g = ui.player_geometry();
            for dpi in [96, 120, 144, 192] {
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
                    "artist={artist} title={title} at {dpi} dpi, center {center}"
                );
            }
        }
    }

    #[test]
    fn visualizer_moves_across_the_background_and_preserves_the_foreground() {
        let mut ui = Ui::demo(0);
        for mode in [Density::Full, Density::Compact, Density::Mini] {
            ui.cfg.density[0] = mode;
            let g = ui.player_geometry();
            for (dpi, light) in [(96, false), (120, true), (144, false), (192, true)] {
                ui.light_bar = light;
                let mut s = Surface::new(g.width, 40, dpi).unwrap();
                let (w, h) = s.size();
                let left = g.art.scaled(dpi).right as usize;
                ui.cfg.motion = false;
                ui.draw(&mut s, PLAYER, 0, None);
                let still = s.pixels().to_vec();
                ui.cfg.motion = true;
                for style in [Effect::Light, Effect::Rhythm, Effect::Sweep] {
                    ui.cfg.effect = style;
                    ui.frame = 0;
                    ui.draw(&mut s, PLAYER, 0, None);
                    let start = s.pixels().to_vec();
                    ui.frame = 45;
                    ui.draw_motion(&mut s, None);
                    let mut moving = [false; 3];
                    for (i, &p) in s.pixels().iter().enumerate() {
                        let x = i % w;
                        if x < left || still[i] >> 24 == 255 || i / w == 0 || i / w == h - 1 {
                            assert_eq!(p, still[i]);
                        } else {
                            if p != start[i] {
                                moving[3 * (x - left) / (w - left)] = true;
                            }
                            assert!((p >> 24).abs_diff(still[i] >> 24) <= 51);
                            assert!([0, 8, 16].iter().all(|shift| (p >> shift) & 255 <= p >> 24));
                        }
                    }
                    assert!(
                        moving.iter().all(|&v| v),
                        "{mode:?} {dpi} {style:?} {moving:?}"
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
