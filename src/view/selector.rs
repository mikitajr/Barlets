//! Segmented controls keep labels still. A single physical clip travels over
//! idle and selected text, using a short deceleration and a wider leading edge.
use super::*;

const DURATION: u32 = 178;
#[derive(Clone, Copy, Debug)]
pub(super) enum Rail {
    Segment(R, R),
    Toggle(R, bool),
}
fn knob(r: R, value: bool) -> R {
    let x = r.0 + r.2 - 36;
    R(
        x + if value { 19 } else { 3 },
        r.1 + (r.3 - 20) / 2 + 3,
        14,
        14,
    )
}
#[derive(Clone, Copy, Debug)]
pub struct Slide {
    frame: R,
    from: (f32, f32),
    to: (f32, f32),
    action: Action,
    elapsed: u32,
}
impl Slide {
    pub fn running(self) -> bool {
        self.elapsed < DURATION
    }
    pub fn advance(&mut self, ms: u32) -> bool {
        self.elapsed = ms.min(DURATION);
        self.running()
    }
    pub fn thumb(self) -> (f32, f32) {
        let t = self.elapsed as f32 / DURATION as f32;
        let settle = 1. - (1. - t).powi(3) * (1. + 1.9 * t);
        let easing = |a: f32, b: f32| a + (b - a) * settle;
        let delta = self.to.0 - self.from.0;
        let stretch = delta.abs().min(110.) * 0.055 * 4. * settle * (1. - settle);
        (
            easing(self.from.0, self.to.0) - stretch,
            easing(self.from.1, self.to.1) + stretch,
        )
    }
}
fn ends(r: R) -> (f32, f32) {
    (r.0 as f32, (r.0 + r.2) as f32)
}
impl Hits {
    pub fn slide(&self, action: Action, previous: Option<Slide>) -> Option<Slide> {
        let target = self.0.iter().find(|(_, a)| *a == action)?.0;
        let (frame, current, target) = self.1.iter().find_map(|&rail| match rail {
            Rail::Segment(r, cell) if r.hit(target.0, target.1) => Some((r, cell, target)),
            Rail::Toggle(r, on) if r == target => Some((r, knob(r, on), knob(r, !on))),
            _ => None,
        })?;
        let from = previous
            .filter(|s| s.frame == frame)
            .map_or(ends(current), Slide::thumb);
        let to = ends(target);
        (from != to).then_some(Slide {
            frame,
            from,
            to,
            action,
            elapsed: 0,
        })
    }
}

// Most rows use equal widths. On compact rows take space only from labels
// with room left, e.g. «Все» can give a few pixels to «Приложения».
fn segments(s: &Surface, r: R, choices: &[(&str, Action)]) -> ([R; 8], i32) {
    let n = choices.len();
    let mut slots = [R::default(); 8];
    let span = r.2 - 6;
    let base = span / n as i32;
    let mut font = if base < 74 { 12 } else { 13 };
    let mut widths = [0; 8];
    if base < 104 {
        loop {
            for (i, (caption, _)) in choices.iter().enumerate() {
                widths[i] = if caption.is_empty() {
                    30
                } else {
                    s.text_width(caption, font, 600) + 8
                };
            }
            if widths.iter().sum::<i32>() <= span || font <= 11 {
                break;
            }
            font -= 1;
        }
    }
    let mut remaining = span;
    let mut count = n as i32;
    while count > 0 {
        let mut removed = false;
        for i in 0..n {
            if slots[i].2 == 0
                && widths[i] * count > remaining
                && widths.iter().sum::<i32>() <= span
            {
                slots[i].2 = widths[i];
                remaining -= widths[i];
                count -= 1;
                removed = true;
            }
        }
        if !removed {
            break;
        }
    }
    let mut x = r.0 + 3;
    for cell in &mut slots[..n] {
        let w = if cell.2 > 0 {
            cell.2
        } else {
            let width = remaining / count;
            remaining -= width;
            count -= 1;
            width
        };
        *cell = R(x, r.1 + 3, w, r.3 - 6);
        x += w;
    }
    (slots, font)
}
impl Paint<'_> {
    pub(super) fn switch(&mut self, r: R, a: Action, value: bool) {
        self.target(r, a);
        self.hits.1.push(Rail::Toggle(r, value));
        let t = self.t;
        let rail = R(r.0 + r.2 - 36, r.1 + (r.3 - 20) / 2, 36, 20);
        if self.hover == Some(a) {
            self.s.fill(rail.inset(-3), 13, blend(t.bg, t.ink, 0.17));
        }
        let resting = ends(knob(r, value));
        // A toggle can change its action payload after the click. Match geometry
        // and the new state so rejected actions never show a false confirmation.
        let slide = self
            .slide
            .filter(|s| s.frame == r && s.to == resting && self.s.selector_fits(rail));
        let colors = [
            (blend(t.raised, t.ink, 0.085), t.bg),
            (t.accent, t.contrast),
        ];
        self.s.toggle(
            rail,
            colors,
            slide.map_or(resting, Slide::thumb),
            slide.is_some(),
        );
    }
    fn choice_glyph(&mut self, slot: R, (text, action): (&str, Action), font: i32, ink: Color) {
        match action {
            Action::Theme(choice) => self.s.theme_glyph(slot, choice, ink),
            Action::QuotaLayout(style) => {
                use crate::model::QuotaStyle::*;
                let (x, y) = (slot.0 + slot.2 / 2 - 10, slot.1 + slot.3 / 2 - 8);
                let mut bar =
                    |dx, dy, width, height| self.s.fill(R(x + dx, y + dy, width, height), 1, ink);
                match style {
                    Ink => {
                        for n in [0, 6, 12] {
                            bar(0, n + 1, 3, 3);
                            bar(5, n + 1, 15, 2);
                        }
                    }
                    Slate => {
                        for n in [0, 9] {
                            bar(0, n, 8, 2);
                            bar(0, n + 4, 20, 3);
                        }
                    }
                    Grid => {
                        for row in [1, 9] {
                            for col in [0, 6, 12, 18] {
                                bar(col, row, 3, 6);
                            }
                        }
                    }
                    Pairs => {
                        for row in [1, 9] {
                            for col in [0, 11] {
                                bar(col, row, 9, 6);
                            }
                        }
                    }
                    Paper => self.s.center(slot, "12", 13, 700, ink),
                }
            }
            Action::Tune(crate::charge::Change::Icon(icon)) => {
                let area = R(slot.0 + slot.2 / 2 - 10, slot.1 + slot.3 / 2 - 10, 20, 20);
                self.s
                    .mark(area, equipment::icon_mark(self.device, icon), ink);
            }
            _ => self.s.center(slot, text, font, 600, ink),
        }
    }
    pub(super) fn choices(&mut self, r: R, choices: &[(&str, Action)], active: Option<Action>) {
        assert!((1..=8).contains(&choices.len()));
        let t = self.t;
        let (cells, font) = segments(self.s, r, choices);
        let selected = choices.iter().position(|&(_, a)| Some(a) == active);
        if let Some(i) = selected {
            self.hits.1.push(Rail::Segment(r, cells[i]));
        }
        let layer = r.inset(3);
        let slide = self.slide.filter(|glide| {
            glide.frame == r && Some(glide.action) == active && self.s.selector_fits(layer)
        });
        // Prepare the selected glyphs once. All subsequent frames are byte copies
        // inside this control, with fractional edge coverage on the capsule ends.
        let on = slide.map(|_| {
            self.s.finish();
            self.s.clear_region(layer, t.accent | 0xff000000);
            for (i, &choice) in choices.iter().enumerate() {
                self.choice_glyph(cells[i], choice, font, t.contrast);
            }
            let pixels = self.s.selector_pixels(layer);
            let background = if matches!(active, Some(Action::Theme(_))) {
                blend(t.bg, t.surface, 0.64)
            } else {
                t.bg
            };
            self.s.clear_region(layer, background | 0xff000000);
            pixels
        });
        let rail = blend(t.bg, t.ink, 0.055);
        self.s.fill(r, r.3 / 2, blend(rail, t.ink, 0.072));
        self.s.fill(r.inset(1), r.3 / 2, rail);
        for (i, &(caption, a)) in choices.iter().enumerate() {
            let slot = cells[i];
            self.target(slot, a);
            let chosen = selected == Some(i) && slide.is_none();
            let hovered = self.hover == Some(a);
            let ink = if chosen {
                self.s.fill(slot, slot.3 / 2, t.accent);
                t.contrast
            } else if hovered && selected != Some(i) {
                self.s.fill(slot, slot.3 / 2, blend(rail, t.ink, 0.084));
                t.ink
            } else {
                t.muted
            };
            self.choice_glyph(slot, (caption, a), font, ink);
        }
        if let (Some(selected), Some(slide)) = (on, slide) {
            self.s.cache_selector(layer, selected);
            self.s.step_selector(slide.thumb());
        }
    }
}
