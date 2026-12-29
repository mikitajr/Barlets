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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Star,
    Speaker,
    Muted,
    Mic,
    MicOff,
    Back,
    Music,
    Power,
    Layout,
    Limits,
    Dial,
    Mix,
    Close,
    Settings,
    Refresh,
    Clock,
    Pending,
    Calendar,
}
impl Surface {
    pub fn mark(&mut self, r: R, mark: Mark, ink: Color) {
        let size = r.2.min(r.3) as f32;
        let scale = size / 24.;
        let left = r.0 as f32 + (r.2 as f32 - size) * 0.5;
        let top = r.1 as f32 + (r.3 as f32 - size) * 0.5;
        let mut path = PathBuilder::new();
        let mut stroke = 2.;
        match mark {
            Mark::Star => {
                for (i, (x, y)) in [
                    (12., 2.3),
                    (14.95, 8.4),
                    (21.7, 9.3),
                    (16.8, 14.05),
                    (18., 20.8),
                    (12., 17.65),
                    (6., 20.8),
                    (7.2, 14.05),
                    (2.3, 9.3),
                    (9.05, 8.4),
                ]
                .into_iter()
                .enumerate()
                {
                    if i == 0 {
                        path.move_to(x, y);
                    } else {
                        path.line_to(x, y);
                    }
                }
                path.close();
                stroke = 1.85;
            }
            Mark::Speaker | Mark::Muted => {
                path.move_to(2., 9.);
                path.line_to(6., 9.);
                path.line_to(11., 4.5);
                path.line_to(11., 19.5);
                path.line_to(6., 15.);
                path.line_to(2., 15.);
                path.close();
                if mark == Mark::Muted {
                    path.move_to(16., 9.5);
                    path.line_to(21., 14.5);
                    path.move_to(21., 9.5);
                    path.line_to(16., 14.5);
                } else {
                    path.move_to(15.7, 8.5);
                    path.quad_to(19., 12., 15.7, 15.5);
                    path.move_to(18.9, 5.3);
                    path.quad_to(25., 12., 18.9, 18.7);
                }
            }
            Mark::Mic | Mark::MicOff => {
                path.move_to(8.7, 6.);
                path.cubic_to(8.7, 1., 15.3, 1., 15.3, 6.);
                path.line_to(15.3, 11.);
                path.cubic_to(15.3, 16., 8.7, 16., 8.7, 11.);
                path.close();
                path.move_to(5.2, 11.);
                path.cubic_to(5.2, 20., 18.8, 20., 18.8, 11.);
                path.move_to(12., 18.);
                path.line_to(12., 21.5);
                if mark == Mark::MicOff {
                    path.move_to(3., 3.);
                    path.line_to(21., 21.);
                }
            }
            Mark::Back => {
                path.move_to(21., 12.);
                path.line_to(3., 12.);
                path.move_to(11., 4.);
                path.line_to(3., 12.);
                path.line_to(11., 20.);
            }
            Mark::Music => {
                path.move_to(8., 17.9);
                path.line_to(8., 5.8);
                path.line_to(20., 3.2);
                path.line_to(20., 15.4);
                path.move_to(8., 9.2);
                path.line_to(20., 6.6);
                path.push_circle(5.1, 18., 2.9);
                path.push_circle(17.1, 15.4, 2.9);
            }
            Mark::Power => {
                path.move_to(13.6, 2.4);
                path.line_to(4.5, 13.3);
                path.line_to(11.4, 13.3);
                path.line_to(10.2, 21.6);
                path.line_to(19.5, 10.6);
                path.line_to(12.5, 10.6);
                path.close();
            }
            Mark::Layout => {
                path.move_to(5., 4.);
                path.line_to(19., 4.);
                path.quad_to(22., 4., 22., 7.);
                path.line_to(22., 17.);
                path.quad_to(22., 20., 19., 20.);
                path.line_to(5., 20.);
                path.quad_to(2., 20., 2., 17.);
                path.line_to(2., 7.);
                path.quad_to(2., 4., 5., 4.);
                path.close();
                path.move_to(2., 14.);
                path.line_to(22., 14.);
                path.move_to(10., 17.);
                path.line_to(14., 17.);
            }
            Mark::Limits => {
                for (y, len) in [(5., 14.), (12., 9.), (19., 17.)] {
                    path.move_to(3., y);
                    path.line_to(3. + len, y);
                }
                stroke = 3.0;
            }
            Mark::Dial => {
                path.move_to(4., 18.);
                path.cubic_to(-2.2, 7., 12., -1., 19.1, 6.7);
                path.cubic_to(22.1, 9.6, 22.4, 14.4, 20., 18.);
                path.move_to(12., 14.);
                path.line_to(18., 8.);
                path.push_circle(12., 14., 1.4);
            }
            Mark::Mix => {
                for (y, a) in [(5., 8.), (12., 16.), (19., 9.)] {
                    path.move_to(2., y);
                    path.line_to(a - 2.2, y);
                    path.push_circle(a, y, 2.2);
                    path.move_to(a + 2.2, y);
                    path.line_to(22., y);
                }
            }
            Mark::Close => {
                path.move_to(5., 5.);
                path.line_to(19., 19.);
                path.move_to(5., 19.);
                path.line_to(19., 5.);
                stroke = 2.2;
            }
            Mark::Refresh => {
                path.move_to(3., 10.);
                path.cubic_to(4.5, 2., 15.2, 0., 20.2, 8.5);
                path.move_to(20.5, 3.8);
                path.line_to(20.5, 8.8);
                path.line_to(15.5, 8.8);
                path.move_to(21., 14.);
                path.cubic_to(19.5, 22., 8.8, 24., 3.8, 15.5);
                path.move_to(3.5, 20.2);
                path.line_to(3.5, 15.2);
                path.line_to(8.5, 15.2);
            }
            Mark::Clock | Mark::Pending => {
                path.push_circle(12., 12., 9.);
                if mark == Mark::Clock {
                    path.move_to(12., 6.6);
                    path.line_to(12., 12.);
                    path.line_to(16., 14.5);
                } else {
                    for x in [9., 12., 15.] {
                        path.move_to(x, 12.);
                        path.line_to(x + 0.1, 12.);
                    }
                }
            }
            Mark::Settings => {
                for i in 0..8 {
                    for (j, (dr, radius)) in [
                        (0., 8.3),
                        (0.14, 8.3),
                        (0.31, 10.15),
                        (0.69, 10.15),
                        (0.86, 8.3),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let angle = (i as f32 + dr - 0.5) * std::f32::consts::FRAC_PI_4;
                        let (x, y) = (12. + angle.cos() * radius, 12. + angle.sin() * radius);
                        if i == 0 && j == 0 {
                            path.move_to(x, y)
                        } else {
                            path.line_to(x, y)
                        }
                    }
                }
                path.close();
                path.push_circle(12., 12., 3.35);
                stroke = 1.85;
            }
            Mark::Calendar => {
                path.move_to(3., 6.);
                path.line_to(21., 6.);
                path.line_to(21., 20.);
                path.line_to(3., 20.);
                path.close();
                path.move_to(3., 10.);
                path.line_to(21., 10.);
                for x in [8., 16.] {
                    path.move_to(x, 3.);
                    path.line_to(x, 7.);
                }
            }
        }
        if let Some(curve) = path
            .finish()
            .and_then(|path| path.transform(Transform::from_row(scale, 0., 0., scale, left, top)))
        {
            self.draw_path(&curve, ink, (stroke * scale).max(1.3));
        }
    }
}
