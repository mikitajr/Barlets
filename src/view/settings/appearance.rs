//! One home for all taskbar glyphs. The previews share the active theme and
//! render only readings already held by the application.
use super::*;
use crate::charge::Scope;

pub(super) const BATTERY_TOP: i32 = 244;
pub(super) const LIMITS_TOP: i32 = 288;
pub(super) const STYLE_ROW: i32 = 42;

impl Ui {
    pub(super) fn appearance_options(&self, p: &mut Paint, b: Body) {
        let c = &self.cfg;
        let t = p.t;
        let selected = match p.hover {
            Some(Action::Accent(color)) if !c.level_colors => color,
            _ => c.accent,
        };
        let width = (b.w - 118).min(236);
        self.icon_weight_row(p, b, 75, crate::tr!(cfg_icon_weight));
        self.device_gallery_link(p, b, 115, None);
        p.rule(b.x, b.y + 158, b.w);
        let modes = b.end(166, width);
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
                p.s.center(R(x - 21, b.y + 204, 42, 23), label, 12, 600, scale.ink(n));
            }
            p.s.color_ramp(R(start - 4, b.y + 230, span + 8, 6), scale.stops());
        } else {
            let y = b.y + 222;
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

        for (dy, widget, text, next) in [
            (
                BATTERY_TOP,
                Widget::Battery,
                crate::tr!(charge_gallery),
                Detail::Battery(Scope::Common),
            ),
            (
                LIMITS_TOP,
                Widget::Limits,
                crate::tr!(limit_gallery),
                Detail::LimitStyle(None),
            ),
        ] {
            let r = R(b.x, b.y + dy, b.w, STYLE_ROW);
            let action = Action::Detail(next);
            p.target(r, action);
            if p.hover == Some(action) {
                p.s.fill(r, 11, blend(t.bg, t.ink, 0.06));
            }
            let w = (b.w / 2).min(196);
            let font = indicators::caption_size(p.s, text, w, b.text(), 550);
            let label_w = p.s.text_width(text, font, 550).min(w) + 2;
            p.s.left(R(b.x + 6, r.1, label_w, r.3), text, font, 550, t.ink);
            let sample = R(b.x + label_w + 18, r.1, b.w - label_w - 48, r.3);
            self.level_sample(p, sample, widget, selected);
            p.s.mark(R(b.x + b.w - 19, r.1 + 14, 16, 16), Mark::Right, t.muted);
        }
        p.rule(b.x, b.y + 335, b.w);
        p.group(b, 342, crate::tr!(panel_widgets));
        self.widget_gallery(p, b);
    }
}
