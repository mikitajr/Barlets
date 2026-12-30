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
                self.path(p, ink, 1.6);
            }
        }
    }

    pub fn mark(&mut self, r: R, mark: Mark, ink: Color) {
        self.styled_mark(r, mark, ink, 1., None)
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
            self.paint_path(&path, ink, (tr.sx * 1.95).max(1.3), None);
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
        if let Some(path) = icon_path(mark.data(), tr) {
            self.paint_path(&path, ink, (tr.sx * 1.95).max(1.3) * weight, lower);
        }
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
