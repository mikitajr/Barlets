//! Optical 24-unit drawings shared by the taskbar, style samples and device card.
use super::*;
use crate::devices::Peripheral;

impl Surface {
    pub fn peripheral(&mut self, r: R, device: Peripheral, color: Color) {
        let scale = r.2.min(r.3) as f32 / 24.;
        let a = (r.0 as f32 + r.2 as f32 / 2.) - 12. * scale;
        let b = (r.1 as f32 + r.3 as f32 / 2.) - 12. * scale;
        let mut p = PathBuilder::new();
        match device {
            Peripheral::Mouse => {
                p.move_to(4.75, 10.);
                p.cubic_to(4.75, -0.5, 19.25, -0.5, 19.25, 10.);
                p.line_to(19.25, 14.);
                p.cubic_to(19.25, 24.5, 4.75, 24.5, 4.75, 14.);
                p.close();
                p.move_to(12., 6.4);
                p.line_to(12., 10.);
            }
            Peripheral::Keyboard => {
                p.move_to(4., 4.7);
                p.line_to(20., 4.7);
                p.quad_to(22.5, 4.7, 22.5, 7.2);
                p.line_to(22.5, 16.8);
                p.quad_to(22.5, 19.3, 20., 19.3);
                p.line_to(4., 19.3);
                p.quad_to(1.5, 19.3, 1.5, 16.8);
                p.line_to(1.5, 7.2);
                p.quad_to(1.5, 4.7, 4., 4.7);
                p.close();
                for y in [8.6, 12.] {
                    for x in [5.5, 9.75, 14., 18.25] {
                        p.move_to(x, y);
                        p.line_to(x + 0.38, y);
                    }
                }
                p.move_to(8., 15.4);
                p.line_to(16., 15.4);
            }
            Peripheral::Headset => {
                p.move_to(2.5, 16.5);
                p.line_to(2.5, 12.);
                p.cubic_to(2.5, -0.65, 21.5, -0.65, 21.5, 12.);
                p.line_to(21.5, 16.5);
                for (o, s) in [(2.5, 1.), (21.5, -1.)] {
                    p.move_to(o, 16.4);
                    p.quad_to(o, 12.5, o + 3.6 * s, 12.5);
                    p.quad_to(o + 5.25 * s, 12.5, o + 5.25 * s, 14.2);
                    p.line_to(o + 5.25 * s, 19.5);
                    p.quad_to(o + 5.25 * s, 21.2, o + 3.6 * s, 21.2);
                    p.quad_to(o, 21.2, o, 17.4);
                    p.close();
                }
            }
        }
        if let Some(path) = p
            .finish()
            .and_then(|path| path.transform(Transform::from_row(scale, 0., 0., scale, a, b)))
        {
            self.draw_path(&path, color, (scale * 1.95).max(1.2));
        }
    }
}
