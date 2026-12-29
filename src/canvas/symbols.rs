//! Shared vector icons. SVG is decoded at build time, then scaled with the UI.
use super::*;
use crate::devices::Peripheral;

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

    pub fn mark(&mut self, r: R, mark: Mark, ink: Color) {
        let side = r.2.min(r.3) as f32;
        if side <= 0. {
            return;
        }
        let scale = side / 24.;
        let left = r.0 as f32 + (r.2 as f32 - side) * 0.5;
        let top = r.1 as f32 + (r.3 as f32 - side) * 0.5;
        let mut p = PathBuilder::new();
        let mut data = mark.data().iter().copied();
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
        if let Some(path) = p
            .finish()
            .and_then(|path| path.transform(Transform::from_row(scale, 0., 0., scale, left, top)))
        {
            self.draw_path(&path, ink, (scale * 1.95).max(1.3));
        }
    }
}
