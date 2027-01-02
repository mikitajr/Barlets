//! Keep the track still while switching between interaction and presentation.
//! There is only one hit map: controls on the other tab cannot take focus.
use super::*;
use crate::storage::MediaButton;

impl Ui {
    pub fn has_control_gap(&self) -> bool {
        let c = &self.cfg;
        let buttons = c.player_buttons();
        c.media
            && c.fit_title
            && (c.player_artist() || c.player_title())
            && (buttons.previous || buttons.play || buttons.next)
    }

    pub(super) fn media_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        if !c.media {
            self.music_picker(p, b.row(88));
            p.s.center(b.row(169), crate::tr!(music_player_off), 14, 550, p.t.dim);
            self.display_link(p, b, 214);
            return;
        }
        self.player_sample(p, R(b.x, b.y + 84, b.w, 64), None);
        p.tabs(
            R(b.x, b.y + 158, b.w, 40),
            &[
                (crate::tr!(player_controls), Action::Detail(Detail::Main)),
                (
                    crate::tr!(player_design),
                    Action::Detail(Detail::PlayerLook),
                ),
            ],
            Action::Detail(self.detail),
        );

        if self.detail == Detail::PlayerLook {
            self.player_design(p, b);
            return;
        }
        self.music_picker(p, R(b.x, b.y + 207, b.w, 42));
        p.check(
            b,
            255,
            crate::tr!(cfg_multiple_players),
            Action::MultiplePlayers,
            c.multiple_players,
        );
        p.check(
            b,
            297,
            crate::tr!(cfg_media_progress),
            Action::MediaProgress,
            c.media_progress,
        );
        p.rule(b.x, b.y + 346, b.w);
        p.label(b, 357, crate::tr!(player_text));
        self.player_line_choices(p, b.end(357, b.width()));
        self.button_options(p, b, 404);
        let buttons = c.player_buttons();
        if buttons.play || buttons.previous || buttons.next {
            let label = crate::tr!(player_side);
            let width = p.s.text_width(label, b.text(), 500).clamp(116, 164);
            let r = b.end(451, b.width().min(b.w - width - 10));
            let label_area = R(b.x, r.1, r.0 - b.x - 8, 36);
            let font = indicators::caption_size(p.s, label, label_area.2, b.text(), 500);
            p.s.left(label_area, label, font, 500, p.t.ink);
            p.choices(
                r,
                &[
                    (crate::tr!(player_side_left), Action::ControlsLeft(true)),
                    (crate::tr!(player_side_right), Action::ControlsLeft(false)),
                ],
                Some(Action::ControlsLeft(c.controls_left)),
            );
        }
    }

    fn button_options(&self, p: &mut Paint, b: Body, y: i32) {
        let options = self.cfg.player_buttons();
        p.label(b, y, crate::tr!(cfg_media_buttons));
        let t = p.t;
        for (i, (key, transport)) in [
            (MediaButton::Previous, Transport::Previous),
            (MediaButton::Play, Transport::Toggle),
            (MediaButton::Next, Transport::Next),
        ]
        .into_iter()
        .enumerate()
        {
            let on = options.enabled(key);
            let r = R(b.x + b.w - 150 + i as i32 * 52, b.y + y, 46, 36);
            let action = Action::MediaButton(key);
            p.target(r, action);
            let hover = p.hover == Some(action);
            let fill = blend(
                t.bg,
                t.ink,
                if hover {
                    0.21
                } else if on {
                    0.13
                } else {
                    0.045
                },
            );
            p.s.fill(R(r.0, r.1 + 3, r.2, 30), 11, fill);
            p.transport_glyph(
                R(r.0 + 7, r.1, 32, 36),
                transport,
                false,
                if on { t.ink } else { blend(t.bg, t.ink, 0.42) },
            );
            if on {
                p.s.fill(R(r.0 + 18, r.1 + 28, 10, 2), 1, t.ink);
            }
        }
    }

    fn player_design(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        p.group(b, 211, crate::tr!(cfg_backdrop));
        let active = c.motion.then_some(c.effect);
        for (i, (name, effect)) in [
            (crate::tr!(cfg_off), None),
            (crate::tr!(cfg_silk), Some(Effect::Silk)),
            (crate::tr!(cfg_prism), Some(Effect::Prism)),
            (crate::tr!(cfg_rhythm), Some(Effect::Rhythm)),
        ]
        .into_iter()
        .enumerate()
        {
            let x = b.x + i as i32 * (b.w + 8) / 4;
            let right = b.x + (i as i32 + 1) * (b.w + 8) / 4 - 8;
            let slot = R(x, b.y + 242, right - x, 54);
            let action = Action::Motion(effect);
            p.target(slot, action);
            let on = active == effect;
            let ink = if on || p.hover == Some(action) {
                t.ink
            } else {
                t.muted
            };
            let bg = if p.hover == Some(action) {
                t.raised
            } else {
                t.surface
            };
            p.s.fill(slot, 13, if on { blend(t.ink, t.bg, 0.3) } else { bg });
            if on {
                p.s.fill(slot.inset(1), 12, blend(t.bg, t.ink, 0.115));
            }
            glyph(p, slot, effect, ink);
            let font = indicators::caption_size(p.s, name, slot.2 - 8, 12, 600);
            p.s.center(R(slot.0, slot.1 + 27, slot.2, 22), name, font, 600, ink);
        }
        // Cover colors also tint the full player when animation is disabled.
        p.check(
            b,
            305,
            crate::tr!(cfg_cover),
            Action::Artwork,
            c.artwork_colors,
        );
        let base = 351;
        if !c.player_artist() && !c.player_title() {
            return;
        }
        p.rule(b.x, b.y + base, b.w);
        let b = b.shifted(base);
        p.group(b, 8, crate::tr!(player_width_group));
        p.check(
            b,
            32,
            crate::tr!(cfg_dynamic),
            Action::FitTitle,
            c.fit_title,
        );
        p.row(
            b,
            74,
            if c.fit_title {
                crate::tr!(cfg_max_width)
            } else {
                crate::tr!(cfg_width)
            },
            &[
                ("96 px", Action::TitleLimit(96)),
                ("144 px", Action::TitleLimit(144)),
                ("200 px", Action::TitleLimit(200)),
            ],
            Action::TitleLimit(c.title_limit),
        );
        if self.has_control_gap() {
            self.settings_slider(p, b, 116, Action::ControlGap(c.control_gap));
        }
    }
}

/// Small still signatures make the effect choices legible even with no track playing.
fn glyph(p: &mut Paint, slot: R, effect: Option<Effect>, ink: Color) {
    let cx = slot.0 + slot.2 / 2;
    let cy = slot.1 + 18;
    match effect {
        None => p.s.fill(R(cx - 10, cy - 1, 20, 2), 1, ink),
        Some(Effect::Rhythm) => {
            for (i, h) in [5, 10, 15, 8, 18, 12, 6, 9, 4].into_iter().enumerate() {
                p.s.fill(R(cx - 17 + i as i32 * 4, cy - h / 2, 2, h), 1, ink);
            }
        }
        Some(Effect::Silk) => {
            for (offset, opacity) in [(-2., 0.58), (2., 1.)] {
                let wave: [(f32, f32); 29] = std::array::from_fn(|i| {
                    let x = i as f32 - 14.;
                    (
                        cx as f32 + 1.4 * x,
                        cy as f32 + offset + ((x + offset) * 0.25).sin() * 3.8,
                    )
                });
                p.s.line(&wave, 1.6, blend(p.t.bg, ink, opacity));
            }
        }
        Some(Effect::Prism) => {
            for i in 0..7 {
                let x = (cx - 15 + i * 5) as f32;
                let half = (8 - (i - 3_i32).abs() * 2) as f32;
                p.s.line(
                    &[(x - 2., cy as f32 + half), (x + 2., cy as f32 - half)],
                    2.,
                    ink,
                );
            }
        }
    }
}
