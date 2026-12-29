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
    line: R,
    compact: bool,
}
impl Ui {
    fn title(&self) -> &str {
        if self.track.title.is_empty() {
            "Медиа"
        } else {
            &self.track.title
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
                art: R(5, 3, 30, 30),
                size: 0,
                cell: 25,
                count: 1,
                star: false,
                line: R(5, 35, 30, 4),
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
        let fit = self.cfg.fit_title && !self.track.title.trim().is_empty();
        let text_w = if fit {
            (crate::canvas::label_width(self.title(), size, 600) + 2).clamp(12, max)
        } else {
            max
        };
        let controls = text_x + text_w + i32::from(self.cfg.control_gap.min(32));
        let cell = if compact || fit { 22 } else { 28 };
        let count = if self.cfg.simple_controls { 1 } else { 3 };
        let star = self.spotify_track() && !self.cfg.simple_controls;
        let width = controls + cell * (count + i32::from(star)) + 2;
        let line = R(text_x, if compact { 25 } else { 33 }, text_w, 6);
        PlayerGeometry {
            width,
            art: if compact {
                R(5, 6, 28, 28)
            } else {
                R(3, 3, 34, 34)
            },
            text_x,
            text_w,
            size,
            controls,
            cell,
            count,
            star,
            line,
            compact,
        }
    }
    pub(super) fn player_effect(&self, s: &mut Surface, t: Theme) {
        if !self.track.playing || !self.cfg.motion || self.cfg.eco || self.reduced {
            return;
        }
        let g = self.player_geometry();
        let cover = if self.cfg.artwork_colors {
            self.track.cover.as_deref().map(Vec::as_slice)
        } else {
            None
        };
        s.prepare_effect(
            crate::canvas::EffectSpec {
                line: g.line,
                style: self.cfg.effect,
                accent: t.accent,
                light: self.light_bar,
            },
            cover,
        );
        self.draw_motion(s, None);
    }
    pub fn draw_motion(&self, s: &mut Surface, _hover: Option<Action>) {
        if self.track.playing && self.cfg.motion && !self.cfg.eco && !self.reduced {
            s.play_effect(
                self.frame,
                self.timeline
                    .map(|v| v.fraction(self.clock_ms, self.track.playing)),
            );
        }
    }
    pub(super) fn now_playing(&self, p: &mut Paint) {
        let t = p.t;
        let track = &self.track;
        let g = self.player_geometry();
        p.bare(R(0, 0, g.controls, 40), Action::Open(Page::Media));
        let line = track.playing && self.cfg.motion && !self.cfg.eco && !self.reduced;
        if line
            && self.cfg.artwork_colors
            && let Some(data) = track.cover.as_ref()
        {
            p.s.glow(g.art, data, t.accent, self.light_bar);
        }
        self.art(p, g.art);
        if g.text_w > 0 {
            let title = if g.compact {
                R(g.text_x, if line { 5 } else { 10 }, g.text_w, 19)
            } else {
                R(g.text_x, if line { 0 } else { 1 }, g.text_w, 19)
            };
            p.s.left(title, self.title(), g.size, 600, t.ink);
            if !g.compact && g.text_w >= 19 {
                let subtitle = if track.source.is_none() {
                    "Нет воспроизведения"
                } else if track.artist.is_empty() {
                    track.name
                } else {
                    &track.artist
                };
                p.s.left(
                    R(g.text_x, if line { 16 } else { 19 }, g.text_w, 17),
                    subtitle,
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
                t.ink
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
                    let value = row.map(|v| v.value(p.now)).unwrap_or_else(|| "—".into());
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
