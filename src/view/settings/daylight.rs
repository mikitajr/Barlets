//! A 24-hour preview, three independent local times and an explicit display
//! selection. All actions edit the draft until Apply is pressed.
use super::*;
use crate::{
    brightness::{
        Command,
        schedule::{Edit, Editor, PAGE_SIZE, Schedule, identifiable},
    },
    timers::Field,
};

fn act(edit: Edit) -> Action {
    Action::Daylight(edit)
}

impl Paint<'_> {
    fn day_chart(&mut self, r: R, s: &Schedule, palette: [Color; 3]) {
        let t = self.t;
        self.s.fill(r, 15, t.surface);
        if !s.valid_times() {
            let error = crate::tr!(daylight_order);
            let font = indicators::caption_size(self.s, error, r.2 - 20, 14, 600);
            self.s.center(r, error, font, 600, t.warning);
            return;
        }
        let x = |minute: u16| r.0 + 20 + (i32::from(minute) * (r.2 - 40) + 720) / 1440;
        let y = |level: u8| r.1 + 54 - (i32::from(level) * 40 + 50) / 100;
        for i in 0..=4 {
            let pos = x(i * 360);
            self.s
                .fill(R(pos, r.1 + 11, 1, 44), 0, blend(t.surface, t.ink, 0.12));
            self.s.center(
                R(pos - 20, r.1 + 57, 40, 21),
                &format!("{:02}:00", 6 * i),
                10,
                500,
                t.dim,
            );
        }
        for (i, p) in s.points.into_iter().enumerate() {
            let ink = palette[i];
            let pos = x(p.minute);
            let level = y(p.level);
            let prev = y(s.points[(i + 2) % 3].level);
            let next = s.points[(i + 1) % 3].minute;
            self.s.fill(
                R(pos - 1, prev.min(level), 2, level.abs_diff(prev) as i32 + 1),
                1,
                blend(t.surface, ink, 0.48),
            );
            let mut segment = |left: i32, right: i32| {
                if right <= left {
                    return;
                }
                self.s.fill(
                    R(left, level, right - left, (r.1 + 55 - level).max(0)),
                    1,
                    blend(t.surface, ink, 0.08),
                );
                self.s.fill(R(left, level - 1, right - left + 1, 3), 1, ink);
            };
            if next < p.minute {
                segment(pos, x(1440));
                segment(x(0), x(next));
            } else {
                segment(pos, x(next));
            }
        }
        for (i, p) in s.points.iter().enumerate() {
            let at = R(x(p.minute) - 4, y(p.level) - 4, 9, 9);
            self.s.fill(at, 4, palette[i]);
            self.s.fill(at.inset(3), 1, t.surface);
        }
    }

    fn day_clock(&mut self, r: R, index: usize, time: u16, focus: Option<Field>) {
        let t = self.t;
        self.s.fill(r, 11, t.surface);
        let center = r.0 + r.2 / 2;
        let room = (r.2 - 54) / 2;
        for (x, delta, label) in [(r.0, -15, "−"), (r.0 + r.2 - room, 15, "+")] {
            let hit = R(x, r.1, room, r.3);
            self.bare(hit, act(Edit::Nudge(index, delta)));
            self.s.center(hit, label, 16, 500, t.muted);
        }
        self.s
            .center(R(center - 3, r.1, 6, r.3), ":", 13, 650, t.muted);
        for (x, field, n) in [
            (center - 27, Field::Hours, time / 60),
            (center + 3, Field::Minutes, time % 60),
        ] {
            let hit = R(x, r.1, 24, r.3);
            let action = act(Edit::Clock(index, field));
            self.target(hit, action);
            let focused = focus == Some(field);
            if focused || self.hover == Some(action) {
                self.s.fill(
                    R(x, r.1 + 5, 24, r.3 - 10),
                    6,
                    if focused { t.ink } else { t.raised },
                );
            }
            self.s.center(
                hit,
                &format!("{n:02}"),
                13,
                620,
                if focused { t.contrast } else { t.ink },
            );
        }
    }
}

impl Ui {
    pub(super) fn daylight_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let editor;
        let ed = if let Some(ed) = self.daylight.as_deref() {
            ed
        } else {
            editor = Editor::new(&self.cfg.daylight);
            &editor
        };
        let s = ed.shown();
        let colors = if self.cfg.light {
            [0x0b7198, 0x714ac2, 0x45478e]
        } else {
            [0x80dcff, 0xd1a6ff, 0x919ded]
        };
        p.day_chart(R(b.x, b.y + 80, b.w, 84), &s, colors);
        let slim = b.w < 381;
        let cw = if slim { 102 } else { 118 };
        let label_width = if slim { 77 } else { 110 };
        let labels = [
            crate::tr!(daylight_day),
            crate::tr!(daylight_evening),
            crate::tr!(daylight_night),
        ];
        let marks = [Mark::Sun, Mark::Dawn, Mark::Moon];
        for (i, point) in s.points.into_iter().enumerate() {
            let y = b.y + 178 + 46 * i as i32;
            let tx = b.x + if slim { 22 } else { 29 };
            let label = labels[i];
            let width = b.x + label_width - tx - 4;
            let font = indicators::caption_size(p.s, label, width, b.text(), 560);
            p.s.mark(R(b.x, y + 9, 18, 18), marks[i], colors[i]);
            p.s.left(R(tx, y, width, 36), label, font, 560, t.ink);
            let time = R(b.x + label_width, y, cw, 36);
            let focus = ed
                .clock
                .filter(|(slot, _)| *slot == i)
                .map(|(_, entry)| entry.active());
            p.day_clock(time, i, point.minute, focus);

            let start = time.0 + time.2 + if slim { 7 } else { 17 };
            let track = R(start, y, b.x + b.w - start - 46, 36);
            let width = track.2 - 16;
            let pos = (width * i32::from(point.level) + 50) / 100;
            let a = act(Edit::Level(i, ed.draft.points[i].level));
            p.target(track, a);
            p.s.fill(R(start + 8, y + 16, width, 4), 2, t.edge);
            if pos > 0 {
                p.s.fill(R(start + 8, y + 16, pos, 4), 2, colors[i]);
            }
            p.s.fill(R(start + pos, y + 10, 16, 16), 8, t.ink);
            if p.hover == Some(a) || ed.preview.is_some_and(|(row, _)| row == i) {
                p.s.fill(R(start + pos + 5, y + 15, 6, 6), 3, t.contrast);
            }
            p.s.right(
                R(b.x + b.w - 45, y, 45, 36),
                &format!("{}%", point.level),
                13,
                620,
                t.ink,
            );
        }

        p.rule(b.x, b.y + 316, b.w);
        self.daylight_displays(p, b, ed, &s);

        let left = (b.w / 3).clamp(104, 145);
        let y = b.y + 458;
        let reset = R(b.x, y, left, 38);
        p.button(reset, act(Edit::Reset), t.surface, 14);
        let label = crate::tr!(cfg_reset);
        let font = indicators::caption_size(p.s, label, left - 10, 13, 560);
        p.s.center(reset, label, font, 560, t.ink);
        let apply = R(b.x + left + 10, y, b.w - left - 10, 38);
        let valid = s.valid();
        if valid {
            p.button(apply, act(Edit::Apply), t.accent, 14);
        } else {
            p.s.fill(apply, 14, t.surface);
        }
        p.s.center(
            apply,
            crate::tr!(space_apply),
            14,
            630,
            if valid { t.contrast } else { t.dim },
        );
    }

    fn daylight_displays(&self, p: &mut Paint, b: Body, ed: &Editor, s: &Schedule) {
        let t = p.t;
        let ids = ed.screens(&self.brightness);
        let pages = ids.len().div_ceil(PAGE_SIZE).max(1);
        let page = ed.page.min(pages - 1);
        let y = b.y + 322;
        let needed = s.enabled && s.screens.is_empty() && !ids.is_empty();
        let label = if needed {
            crate::tr!(daylight_choose)
        } else {
            crate::tr!(cfg_displays)
        };
        let font = indicators::caption_size(p.s, label, b.w - 144, 13, 600);
        p.s.left(
            R(b.x, y, b.w - 144, 30),
            label,
            font,
            600,
            if needed { t.warning } else { t.muted },
        );
        if pages > 1 {
            let x = b.x + b.w - 140;
            for (prev, pos, symbol) in [(true, x, "‹"), (false, x + 68, "›")] {
                if prev && page == 0 || !prev && page + 1 == pages {
                    continue;
                }
                let r = R(pos, y, 28, 30);
                p.bare(r, act(Edit::Page(if prev { page - 1 } else { page + 1 })));
                p.s.center(r, symbol, 20, 500, t.ink);
            }
            p.s.center(
                R(x + 28, y, 40, 30),
                &format!("{}/{}", page + 1, pages),
                11,
                600,
                t.dim,
            );
        }
        self.refresh_button(
            p,
            R(b.x + b.w - 32, y, 32, 30),
            Action::Brightness(Command::Refresh),
            None,
            self.brightness.loading,
        );
        if ids.is_empty() {
            let label = if self.brightness.loading {
                crate::tr!(brightness_reading)
            } else {
                crate::tr!(daylight_none)
            };
            let font = indicators::caption_size(p.s, label, b.w - 14, 13, 520);
            p.s.center(R(b.x, b.y + 356, b.w, 78), label, font, 520, t.dim);
            return;
        }
        for (k, &id) in ids
            .iter()
            .skip(page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .enumerate()
        {
            let i = (k % 2) as i32;
            let span = b.w + 8;
            let x = b.x + i * span / 2;
            let w = b.x + (i + 1) * span / 2 - x - 8;
            let r = R(x, b.y + 357 + 43 * (k / 2) as i32, w, 36);
            let row = self
                .brightness
                .displays
                .iter()
                .enumerate()
                .find(|(_, d)| d.screen_id == id && identifiable(d, &self.brightness));
            let on = s.screens.contains(&id);
            let ink = if on { t.ink } else { t.muted };
            let base = if on { t.raised } else { t.surface };
            if self.brightness.loading {
                p.s.fill(r, 11, base);
            } else {
                p.button(r, act(Edit::Screen(id)), base, 11);
            }
            let (index, label) = match row {
                Some((j, d)) if d.compatible() => {
                    let name = if self.cfg.private_view() || d.name.is_empty() {
                        crate::tr!(brightness_display)
                    } else {
                        &d.name
                    };
                    ((j + 1).to_string(), name)
                }
                _ if self.brightness.loading => ("…".into(), crate::tr!(brightness_reading)),
                _ => ("–".into(), crate::tr!(screen_disconnected)),
            };
            let number = R(x + 9, r.1 + 8, 20, 20);
            p.s.fill(number, 10, blend(base, ink, 0.10));
            p.s.center(number, &index, 11, 650, ink);
            let text = R(x + 36, r.1, w - 65, 36);
            let font = indicators::caption_size(p.s, label, text.2, 13, 560);
            p.s.left(text, label, font, 560, ink);
            if on {
                p.s.mark(R(x + w - 24, r.1 + 10, 16, 16), Mark::Check, ink);
            }
        }
    }
}
