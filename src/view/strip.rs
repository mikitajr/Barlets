use super::*;

pub(super) struct PlayerGeometry {
    pub width: i32,
    pub text_x: i32,
    pub text_w: i32,
    pub controls: i32,
    art: R,
    size: i32,
    cell: i32,
    count: i32,
    star: bool,
    compact: bool,
}
impl Ui {
    fn title(&self) -> &str {
        if self.track.title.trim().is_empty() {
            crate::tr!(system_media)
        } else {
            &self.track.title
        }
    }
    fn subtitle(&self) -> &str {
        if self.track.source.is_none() {
            crate::tr!(system_missing)
        } else if self.track.artist.trim().is_empty() {
            self.player_caption()
        } else {
            &self.track.artist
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
        let mode = self.cfg.density[Widget::Player as usize];
        if mode == Density::Mini {
            return PlayerGeometry {
                width: 66,
                text_x: 0,
                text_w: 0,
                controls: 39,
                art: Self::cover_rect(mode),
                size: 0,
                cell: 25,
                count: 1,
                star: false,
                compact: true,
            };
        }
        let compact = mode == Density::Compact;
        let size = if compact { 13 } else { 14 };
        let text_x = if compact { 40 } else { 46 };
        let limit = i32::from(self.cfg.title_limit.clamp(72, 256));
        let max = if compact {
            (limit * 3 / 4).max(64)
        } else {
            limit
        };
        let fit = self.cfg.fit_title;
        let text_w = if fit {
            let visible = if compact {
                crate::canvas::label_width(self.title(), size, 600)
            } else {
                let [title, artist] = crate::canvas::label_widths([
                    (self.title(), size, 600),
                    (self.subtitle(), 12, 500),
                ]);
                title.max(artist)
            };
            // Leave room for fractional glyph advances at mixed DPI.
            (visible + 2).clamp(12, max)
        } else {
            max
        };
        // The extra space is outside the text box, so it never consumes the artist's width.
        let breathing = if fit { (text_w + 9) / 10 } else { 0 };
        let gap = if fit {
            i32::from(self.cfg.control_gap.min(32))
        } else {
            4
        };
        let controls = text_x + text_w + breathing + gap;
        let cell = if compact || fit { 22 } else { 28 };
        let count = if self.cfg.simple_controls { 1 } else { 3 };
        let star = self.spotify_track() && !self.cfg.simple_controls;
        let width = controls + cell * (count + i32::from(star)) + 2;
        PlayerGeometry {
            width,
            art: Self::cover_rect(mode),
            text_x,
            text_w,
            size,
            controls,
            cell,
            count,
            star,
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
        let t = p.t;
        let track = &self.track;
        let g = self.player_geometry();
        p.bare(R(0, 0, g.controls, 40), Action::Open(Page::Media));
        self.art(p, g.art, self.light_bar);
        if g.text_w > 0 {
            let title = if g.compact {
                R(g.text_x, 10, g.text_w, 19)
            } else {
                // Center the visible two-line block against the 34-DIP cover.
                // The font's line boxes include space for ascenders and descenders.
                R(g.text_x, 3, g.text_w, 19)
            };
            p.s.left(title, self.title(), g.size, 600, t.ink);
            if !g.compact {
                p.s.left(
                    R(g.text_x, 21, g.text_w, 17),
                    self.subtitle(),
                    12,
                    500,
                    t.muted,
                );
            }
        }
        let controls = if g.count == 1 {
            &[Transport::Toggle][..]
        } else {
            &[Transport::Previous, Transport::Toggle, Transport::Next][..]
        };
        for (i, &action) in controls.iter().enumerate() {
            p.transport(
                track,
                R(g.controls + g.cell * i as i32, 4, g.cell, 32),
                action,
            );
        }
        if g.star {
            self.star(p, R(g.controls + g.cell * g.count, 4, g.cell, 32));
        }
    }
    pub(super) fn badge_width(&self, i: usize) -> i32 {
        let money = CLIENTS[i].0 == "deepseek";
        match self.cfg.density[Widget::Limits as usize] {
            Density::Full => {
                if money {
                    116
                } else {
                    70
                }
            }
            Density::Compact => {
                if money {
                    100
                } else {
                    56
                }
            }
            Density::Mini => 32,
        }
    }
    pub(super) fn badges(&self, p: &mut Paint) {
        let t = p.t;
        let x = self.ai_width();
        if x == 0 {
            return;
        }
        p.bare(R(0, 0, x, 40), Action::Open(Page::Limits));
        let mut left = 0;
        let mut providers = self.visible_providers();
        for i in providers.by_ref().take(MAX_BADGES) {
            let id = CLIENTS[i].0;
            let width = self.badge_width(i);
            let fresh = self.snapshot(i).is_some_and(|s| s.fresh(p.now));
            let row = self.badge(i, p.now).filter(|_| fresh);
            let pct = row.and_then(|q| q.percent);
            let color = if row.is_none() {
                t.dim
            } else if pct.is_some_and(|n| n <= 10.) {
                t.warning
            } else {
                t.accent
            };
            match self.cfg.density[1] {
                Density::Mini => {
                    p.s.brand(R(left + 8, 12, 16, 16), id, self.light_bar);
                    if let Some(percent) = pct {
                        p.s.ring(
                            R(left + 2, 6, 28, 28),
                            2,
                            percent as f32 / 100.,
                            t.raised,
                            if percent < 20. { t.warning } else { t.accent },
                        );
                    }
                }
                mode => {
                    let value = row
                        .map(|v| v.display_value(p.now))
                        .unwrap_or_else(|| "—".into());
                    let small = mode == Density::Compact;
                    let dx = if small { 21 } else { 27 };
                    p.s.brand(
                        R(left + if small { 2 } else { 5 }, 12, 16, 16),
                        id,
                        self.light_bar,
                    );
                    p.s.left(
                        R(left + dx, 8, width - dx, 24),
                        &value,
                        if small { 12 } else { 13 },
                        600,
                        color,
                    );
                }
            }
            left += width;
        }
        let extra = providers.count();
        if extra > 0 {
            let r = R(left + 1, 9, OVERFLOW - 2, 22);
            p.s.fill(r, 7, blend(t.bg, t.ink, 0.12));
            p.s.center(r, &format!("+{extra}"), 12, 600, t.ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::px;

    const PLAYER: Option<Page> = Some(Page::Strip(Widget::Player));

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
        for mode in [Density::Full, Density::Compact] {
            ui.cfg.density[0] = mode;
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
                    "{mode:?} at {dpi} dpi, center {center}"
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
