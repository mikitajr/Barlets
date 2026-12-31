//! The mixer and its number are monochrome. Keep just two coverage masks for
//! the duration of a switch. Pixel-aligned motion avoids resampling small type.
use super::{Color, Surface, over, px};

#[derive(Default)]
pub(super) struct Layers {
    icon: Vec<u8>,
    number: Vec<u8>,
    level: Option<u8>,
}

const HIT: Color = 0x01000000;
fn coverage(surface: &mut Surface, dst: &mut Vec<u8>) {
    surface.finish();
    dst.clear();
    dst.extend(surface.pixels().iter().map(|&p| {
        let a = (p >> 24) as u8;
        if a == 1 { 0 } else { a }
    }));
}

impl Surface {
    pub(crate) fn roll_glyph(
        &mut self,
        ink: Color,
        level: Option<u8>,
        phase: u8,
        draw: impl Fn(&mut Self, Option<u8>),
    ) {
        if level.is_none() || phase == 0 || phase == 255 {
            self.roll = None;
            draw(self, if phase == 0 { None } else { level });
            return;
        }
        let mut layers = self.roll.take().unwrap_or_default();
        if layers.icon.is_empty() {
            draw(self, None);
            coverage(self, &mut layers.icon);
            self.clear(HIT);
        }
        if layers.level != level {
            draw(self, level);
            coverage(self, &mut layers.number);
            layers.level = level;
        }
        let distance = px(16, self.dpi) as usize;
        let up = (distance * usize::from(phase) + 127) / 255;
        let down = distance - up;
        let w = self.w;
        let t = u32::from(phase);
        for (y, row) in self.buf().chunks_exact_mut(w).enumerate() {
            let from = layers.icon.get((y + up) * w..(y + up + 1) * w);
            let to = y
                .checked_sub(down)
                .map(|i| &layers.number[i * w..(i + 1) * w]);
            for (x, pixel) in row.iter_mut().enumerate() {
                let a = from.map_or(0, |v| u32::from(v[x]));
                let b = to.map_or(0, |v| u32::from(v[x]));
                let alpha = (a * (255 - t) + b * t + 127) / 255;
                *pixel = if alpha == 0 {
                    HIT
                } else {
                    over(HIT, ink, alpha)
                };
            }
        }
        self.roll = Some(layers);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        layout::Widget,
        model::Density,
        view::{Action, Page, Ui},
    };
    #[test]
    fn mixer_roll_is_reversible_and_releases_masks_on_settle() {
        let mut ui = Ui::demo(0);
        let page = Some(Page::Strip(Widget::Mixer));
        for mode in [Density::Full, Density::Mini] {
            ui.cfg.set_widget_size(Widget::Mixer, mode);
            for (dpi, light) in [(96, false), (120, true), (144, false), (192, true)] {
                ui.light_bar = light;
                let (w, h) = ui.size(page);
                let mut s = Surface::new(w, h, dpi).unwrap();
                let mut frame = |phase, level, reduced| {
                    ui.reduced = reduced;
                    ui.master_phase = phase;
                    ui.master_level = level;
                    let hits = ui.draw(&mut s, page, 0, None);
                    assert_eq!(hits.hit(0, 0), Some(Action::Open(Page::Mixer)));
                    assert_eq!(hits.hit(w - 1, h - 1), Some(Action::Open(Page::Mixer)));
                    assert!(s.pixels().iter().all(|p| p >> 24 != 0));
                    let moving = level.is_some() && !reduced && matches!(phase, Some(1..=254));
                    assert_eq!(s.roll.is_some(), moving);
                    s.pixels().to_vec()
                };
                let idle = frame(None, None, false);
                assert!(frame(Some(0), Some(68), false) == idle);
                let first = frame(Some(55), Some(68), false);
                let middle = frame(Some(128), Some(68), false);
                let changed = frame(Some(128), Some(100), false);
                assert!(changed != middle && first != idle && first != middle);
                assert!(frame(Some(55), Some(68), false) == first);
                let settled = frame(Some(255), Some(68), false);
                assert!(settled != idle && settled != middle);
                assert!(frame(None, Some(68), false) == settled);
                assert!(frame(Some(80), Some(68), true) == settled);
                assert!(frame(Some(128), Some(68), false) == middle);
                assert!(frame(None, None, false) == idle);
            }
        }
    }
}
