//! Shared vector icons. SVG is decoded at build time, then scaled with the UI.
use super::*;
use crate::{devices::Peripheral, music::Player};

#[derive(Clone, Copy)]
enum PlayerInk {
    Theme,
    Solid(Color),
    Vertical(Color, Color),
}
type PlayerLayer = (PlayerInk, f32, &'static [i16]);

include!(concat!(env!("OUT_DIR"), "/controls.rs"));

impl crate::storage::DeviceGlyph {
    pub(crate) fn design_name(self, family: crate::storage::DeviceFamily) -> &'static str {
        device_symbol(family, self).0
    }
}

impl Surface {
    pub fn peripheral(&mut self, r: R, device: Peripheral, ink: Color) {
        let mark = match device {
            Peripheral::Mouse => Mark::Mouse,
            Peripheral::Keyboard => Mark::Keyboard,
            Peripheral::Headset => Mark::Headphones,
        };
        self.mark(r, mark, ink)
    }

    pub(crate) fn theme_glyph(&mut self, r: R, theme: crate::model::Appearance, ink: Color) {
        use crate::model::Appearance::{Dark, Light, System};
        let cx = r.0 + r.2 / 2;
        let cy = r.1 + r.3 / 2;
        match theme {
            Dark => self.mark(R(cx - 10, cy - 10, 20, 20), Mark::Moon, ink),
            Light => self.mark(R(cx - 10, cy - 10, 20, 20), Mark::Sun, ink),
            System => {
                let (x, y) = (cx as f32, cy as f32);
                let mut p = PathBuilder::new();
                p.move_to(x - 6., y - 7.);
                p.line_to(x + 6., y - 7.);
                p.quad_to(x + 8.5, y - 7., x + 8.5, y - 4.5);
                p.line_to(x + 8.5, y + 2.);
                p.quad_to(x + 8.5, y + 4.5, x + 6., y + 4.5);
                p.line_to(x - 6., y + 4.5);
                p.quad_to(x - 8.5, y + 4.5, x - 8.5, y + 2.);
                p.line_to(x - 8.5, y - 4.5);
                p.quad_to(x - 8.5, y - 7., x - 6., y - 7.);
                p.close();
                p.move_to(x, y + 4.5);
                p.line_to(x, y + 8.);
                p.move_to(x - 4., y + 8.);
                p.line_to(x + 4., y + 8.);
                self.path(p, ink, 1.6 * self.icon_weight());
            }
        }
    }

    pub fn mark(&mut self, r: R, mark: Mark, ink: Color) {
        self.styled_mark(r, mark, ink, self.icon_weight(), None)
    }

    pub(crate) fn turn_refresh(&mut self, r: R, ink: Color, turns: f32) {
        let Some(tr) = icon_transform(r) else {
            return;
        };
        let (sin, cos) = (turns * std::f32::consts::TAU).sin_cos();
        // Transform the original vector path about its 24-unit view-box
        // centre. Rasterising once avoids rotating a pre-rendered bitmap.
        let a = tr.sx * cos;
        let b = tr.sx * sin;
        let x = r.0 as f32 + r.2 as f32 * 0.5;
        let y = r.1 as f32 + r.3 as f32 * 0.5;
        let rot = Transform::from_row(a, b, -b, a, x - 12. * (a - b), y - 12. * (a + b));
        if let Some(path) = icon_path(Mark::Refresh.data(), rot) {
            self.paint_path(&path, ink, icon_stroke(tr.sx, self.icon_weight()), None);
        }
    }

    pub(crate) fn styled_mark(
        &mut self,
        r: R,
        mark: Mark,
        ink: Color,
        weight: f32,
        lower: Option<(f32, Color)>,
    ) {
        let Some(tr) = icon_transform(r) else { return };
        // Hardware has more internal detail than navigation symbols. Scale
        // its optical floor separately so a 12 DIP ring can still breathe.
        let width = match mark {
            Mark::Device(family, _) => {
                use crate::storage::DeviceFamily::*;
                let pen = match family {
                    Controller | Keyboard | Microphone => 1.68,
                    Headset | Speaker => 1.78,
                    Mouse | Bluetooth => 1.86,
                };
                (tr.sx * pen).max(1.02) * weight
            }
            _ => icon_stroke(tr.sx, weight),
        };
        if lower.is_none() {
            self.cached_mark(r, mark, ink, width, || icon_path(mark.data(), tr));
        } else if let Some(path) = icon_path(mark.data(), tr) {
            self.paint_path(&path, ink, width, lower);
        }
    }

    /// Knock out a narrow gap around the slash. Retain the selected device
    /// silhouette and the transparency of the underlying Windows taskbar.
    pub(crate) fn muted_device(&mut self, r: R, mark: Mark, ink: Color, bg: Option<Color>) {
        self.mark(r, mark, ink);
        let Some(tr) = icon_transform(r) else { return };
        let mut line = PathBuilder::new();
        line.move_to(3., 3.);
        line.line_to(21., 21.);
        let Some(path) = line.finish().and_then(|p| p.transform(tr)) else {
            return;
        };
        let width = icon_stroke(tr.sx, self.icon_weight());
        let gap = width + (2.9 * tr.sx).max(1.7);
        if let Some(color) = bg {
            self.draw_path(&path, color, gap);
        } else {
            let erase = Paint {
                anti_alias: true,
                blend_mode: tiny_skia::BlendMode::Clear,
                ..Default::default()
            };
            self.raster_path(&path, gap, &erase);
        }
        self.draw_path(&path, ink, width);
    }

    /// Keep a service recognizable in both themes. Only monochrome artwork
    /// uses foreground ink. The remaining layers keep the colors in the SVG.
    pub(crate) fn player_brand(&mut self, r: R, player: Player, light: bool) {
        let Some(tr) = icon_transform(r) else { return };
        for &(ink, stroke, data) in player_layers(player) {
            let Some(path) = icon_path(data, tr) else {
                continue;
            };
            let (top, gradient) = match ink {
                PlayerInk::Theme => (if light { 0x1b1b1b } else { 0xf5f5f5 }, None),
                PlayerInk::Solid(c) => (c, None),
                PlayerInk::Vertical(a, b) => (a, Some((tr.ty, tr.ty + 24. * tr.sy, b))),
            };
            self.vertical_path(&path, top, tr.sx * stroke, gradient);
        }
    }
}

// Apply weight after the minimum so even a 12 DIP checkmark has two weights.
fn icon_stroke(scale: f32, weight: f32) -> f32 {
    (scale * 1.95).max(1.3) * weight
}

fn icon_transform(r: R) -> Option<Transform> {
    let side = r.2.min(r.3) as f32;
    if side <= 0. {
        return None;
    }
    let scale = side / 24.;
    let left = r.0 as f32 + (r.2 as f32 - side) * 0.5;
    let top = r.1 as f32 + (r.3 as f32 - side) * 0.5;
    Some(Transform::from_row(scale, 0., 0., scale, left, top))
}

fn icon_path(commands: &[i16], tr: Transform) -> Option<Path> {
    let mut p = PathBuilder::new();
    let mut data = commands.iter().copied();
    while let Some(op) = data.next() {
        // The command stream is generated from vetted assets in build.rs.
        let mut next = || f32::from(data.next().unwrap()) / 256.;
        match op {
            0 => p.move_to(next(), next()),
            1 => p.line_to(next(), next()),
            2 => p.quad_to(next(), next(), next(), next()),
            3 => p.cubic_to(next(), next(), next(), next(), next(), next()),
            4 => p.close(),
            _ => unreachable!(),
        }
    }
    p.finish()?.transform(tr)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coverage(s: &Surface) -> u32 {
        s.pixels().iter().map(|p| p >> 24).sum()
    }

    #[test]
    fn both_icon_weights_have_distinct_coverage_inside_the_same_slot() {
        for dpi in [96, 120, 144, 192] {
            let mut s = Surface::new(40, 40, dpi).unwrap();
            for (mark, side) in [
                (Mark::Check, 12),
                (Mark::Speaker, 16),
                (Mark::Settings, 18),
                (Mark::MicOff, 20),
                (Mark::Refresh, 24),
            ] {
                let slot = R(8, 8, side, side);
                s.clear(0);
                s.mark(slot, mark, 0xffffff);
                let regular = coverage(&s);
                s.clear_region(slot, 0);
                assert_eq!(coverage(&s), 0, "{dpi} {mark:?}");
                s.set_thin_icons(true);
                s.clear(0);
                s.mark(slot, mark, 0xffffff);
                let thin = coverage(&s);
                assert!(
                    regular > thin * 124 / 100 && regular < thin * 200 / 100,
                    "{dpi} {mark:?} {regular} {thin}"
                );
                let pixels = s.pixels().to_vec();
                s.set_thin_icons(false);
                s.clear(0);
                s.set_thin_icons(true);
                s.mark(slot, mark, 0xffffff);
                assert!(s.pixels() == pixels, "{dpi} {mark:?}");
                s.set_thin_icons(false);
            }
        }
    }

    #[test]
    fn animated_refresh_matches_static_and_system_theme_uses_the_same_preference() {
        let mut s = Surface::new(32, 32, 144).unwrap();
        let slot = R(6, 6, 20, 20);
        let mut system = |thin| {
            s.set_thin_icons(thin);
            s.clear(0);
            s.mark(slot, Mark::Refresh, 0xffffff);
            let stationary = s.pixels().to_vec();
            s.clear(0);
            s.turn_refresh(slot, 0xffffff, 0.);
            assert!(s.pixels() == stationary);
            s.clear(0);
            s.theme_glyph(slot, crate::model::Appearance::System, 0xffffff);
            coverage(&s)
        };
        assert!(system(false) > system(true));
    }

    #[test]
    fn icon_preference_preserves_player_art_and_explicit_indicator_weights() {
        let mut s = Surface::new(96, 32, 120).unwrap();
        let mut render = |thin| {
            s.set_thin_icons(thin);
            s.clear(0);
            s.player_brand(R(4, 4, 24, 24), Player::Spotify, false);
            s.styled_mark(
                R(36, 4, 24, 24),
                Mark::Mouse,
                0xffffff,
                0.9,
                Some((14., 0xff00)),
            );
            s.styled_mark(R(68, 4, 24, 24), Mark::Limits, 0xffffff, 1.2, None);
            s.pixels().to_vec()
        };
        assert!(render(false) == render(true));
    }

    #[test]
    fn mixer_roll_rebuilds_its_icon_when_weight_changes() {
        let mut s = Surface::new(40, 40, 96).unwrap();
        let mut render = |thin| {
            s.set_thin_icons(thin);
            s.clear(0);
            s.roll_glyph(0xffffff, Some(40), 64, |layer, level| {
                if level.is_none() {
                    layer.mark(R(10, 10, 20, 20), Mark::Speaker, 0xffffff);
                }
            });
            coverage(&s)
        };
        assert!(render(false) > render(true));
    }
}
