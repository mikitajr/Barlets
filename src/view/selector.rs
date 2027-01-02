//! Segmented controls keep labels still. A single physical clip travels over
//! idle and selected text, using a short deceleration and a wider leading edge.
use super::*;

const DURATION: u32 = 178;
#[derive(Clone, Copy, Debug)]
pub(super) enum Rail {
    Segment(R, R),
    Tab(R, R),
    Toggle(R, bool),
}
fn underline(r: R) -> R {
    let edge = (r.2 * 21 + 50) / 100;
    R(r.0 + edge, r.1, r.2 - 2 * edge, 2)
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
    pub(super) frame: R,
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
            Rail::Tab(r, cell) if r.hit(target.0, target.1) => {
                Some((r, underline(cell), underline(target)))
            }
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
const MAX_CHOICES: usize = 9;
fn segments(s: &Surface, r: R, choices: &[(&str, Action)]) -> ([R; MAX_CHOICES], i32) {
    let n = choices.len();
    let mut slots = [R::default(); MAX_CHOICES];
    let span = r.2 - 6;
    let base = span / n as i32;
    let mut font = if base < 74 { 12 } else { 13 };
    let mut widths = [0; MAX_CHOICES];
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
            Action::Detail(Detail::Widget(w)) => {
                let area = R(slot.0 + slot.2 / 2 - 9, slot.1 + slot.3 / 2 - 9, 18, 18);
                if w == Widget::Speed {
                    self.speed_mark(area, self.cfg.icons.speed, ink);
                } else {
                    self.s.mark(area, self.cfg.icons.symbol(w, self.cfg), ink);
                }
            }
            Action::Detail(Detail::DeviceIcons(family, _)) => {
                let area = R(slot.0 + slot.2 / 2 - 11, slot.1 + slot.3 / 2 - 11, 22, 22);
                // Stable tabs stay distinguishable if e.g. a user picks an
                // earbud for generic Bluetooth devices and for headphones.
                self.s
                    .mark(area, Mark::Device(family, DeviceGlyph::default()), ink);
            }
            Action::ThinIcons(thin) if self.s.text_width(text, font, 600) + 32 <= slot.2 => {
                let width = self.s.text_width(text, font, 600);
                let x = slot.0 + (slot.2 - width - 23) / 2;
                let glyph = R(x, slot.1 + slot.3 / 2 - 9, 18, 18);
                self.s.styled_mark(
                    glyph,
                    self.weight_sample.mark(self.cfg),
                    ink,
                    Surface::weight_for(thin),
                    None,
                );
                self.s
                    .center(R(x + 21, slot.1, width + 4, slot.3), text, font, 600, ink);
            }
            Action::DownloadIcon(_) | Action::MixerIcon(_) | Action::SpeedIcon(_) => {
                let area = R(slot.0 + slot.2 / 2 - 9, slot.1 + slot.3 / 2 - 9, 18, 18);
                match action {
                    Action::DownloadIcon(v) => self.s.mark(area, v.mark(), ink),
                    Action::MixerIcon(v) => self.s.mark(area, v.mark(), ink),
                    Action::SpeedIcon(v) => self.speed_mark(area, v, ink),
                    _ => unreachable!(),
                }
            }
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
            _ => self.s.center(slot, text, font, 600, ink),
        }
    }
    /// Pages use an underline instead of the filled thumb of an input.
    /// Both reuse the same interruptible, timer-driven motion.
    pub(super) fn tabs(&mut self, r: R, choices: &[(&str, Action)], active: Action) {
        let (cells, font) = segments(self.s, r, choices);
        let Some(index) = choices.iter().position(|&(_, a)| a == active) else {
            return;
        };
        self.hits.1.push(Rail::Tab(r, cells[index]));
        self.rule(r.0, r.1 + r.3 - 1, r.2);
        for (i, &(label, action)) in choices.iter().enumerate() {
            let slot = cells[i];
            let hit = R(slot.0, r.1, slot.2, r.3);
            self.target(hit, action);
            let hover = self.hover == Some(action);
            if hover && i != index {
                self.s.fill(slot.inset(1), 10, self.t.surface);
            }
            let ink = if i == index || hover {
                self.t.ink
            } else {
                self.t.dim
            };
            let size = indicators::caption_size(self.s, label, slot.2 - 10, font + 1, 640);
            self.s
                .center(slot, label, size, if i == index { 640 } else { 520 }, ink);
        }
        let line = R(r.0, r.1 + r.3 - 2, r.2, 2);
        if let Some(s) = self
            .slide
            .filter(|v| v.frame == r && v.action == active && self.s.selector_fits(line))
        {
            let pixels = line.scaled(self.s.dpi);
            let len = (pixels.right - pixels.left) * (pixels.bottom - pixels.top);
            self.s
                .cache_selector(line, vec![self.t.ink | 0xff000000; len as usize]);
            self.s.step_selector(s.thumb());
        } else {
            let mark = underline(cells[index]);
            self.s.fill(R(mark.0, line.1, mark.2, 2), 1, self.t.ink);
        }
    }

    pub(super) fn choices(&mut self, r: R, choices: &[(&str, Action)], active: Option<Action>) {
        assert!((1..=MAX_CHOICES).contains(&choices.len()));
        let t = self.t;
        // A slim visual track inside a full-height interactive row. The slider
        // tracks this outer frame, so clicks above the thumb animate as well.
        let hit = r;
        let routing = matches!(
            choices.first().map(|(_, a)| a),
            Some(Action::Route(..) | Action::NoticeScreen(_) | Action::NoticeDisplay(_))
        );
        let h = r.3.min(
            if matches!(
                active,
                Some(Action::Detail(Detail::DeviceIcons(..) | Detail::Widget(_)))
            ) {
                42
            } else if routing {
                28
            } else {
                30
            },
        );
        let r = R(r.0, r.1 + (r.3 - h) / 2, r.2, h);
        let (cells, font) = segments(self.s, r, choices);
        let selected = choices.iter().position(|&(_, a)| Some(a) == active);
        if let Some(i) = selected {
            self.hits.1.push(Rail::Segment(hit, cells[i]));
        }
        let quiet = routing
            || matches!(
                active,
                Some(
                    Action::Detail(Detail::Widget(_))
                        | Action::DownloadIcon(_)
                        | Action::SpeedIcon(_)
                        | Action::MixerIcon(_)
                        | Action::Tune(_)
                        | Action::QuotaLayout(_)
                )
            );
        let (thumb, selected_ink) = if quiet {
            (blend(t.bg, t.ink, 0.18), t.ink)
        } else {
            (t.accent, t.contrast)
        };
        let layer = r.inset(3);
        let slide = self.slide.filter(|glide| {
            glide.frame == hit && Some(glide.action) == active && self.s.selector_fits(layer)
        });
        // Prepare the selected glyphs once. All subsequent frames are byte copies
        // inside this control, with fractional edge coverage on the capsule ends.
        let on = slide.map(|_| {
            self.s.finish();
            self.s.clear_region(layer, thumb | 0xff000000);
            for (i, &choice) in choices.iter().enumerate() {
                self.choice_glyph(cells[i], choice, font, selected_ink);
            }
            let pixels = self.s.save_region(layer);
            let background = if matches!(active, Some(Action::Theme(_))) {
                blend(t.bg, t.surface, 0.64)
            } else {
                t.bg
            };
            self.s.clear_region(layer, background | 0xff000000);
            pixels
        });
        let rail = blend(t.bg, t.ink, 0.061);
        self.s.fill(r, r.3 / 2, rail);
        for (i, &(caption, a)) in choices.iter().enumerate() {
            let slot = cells[i];
            self.target(R(slot.0, hit.1, slot.2, hit.3), a);
            let chosen = selected == Some(i) && slide.is_none();
            let hovered = self.hover == Some(a);
            let ink = if chosen {
                self.s.fill(slot, slot.3 / 2, thumb);
                selected_ink
            } else if hovered && selected != Some(i) {
                self.s.fill(slot, slot.3 / 2, blend(rail, t.ink, 0.084));
                t.ink
            } else if quiet {
                t.dim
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
