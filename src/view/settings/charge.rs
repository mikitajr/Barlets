//! An inline gallery inside Devices. Hovering and keyboard focus change only
//! the sample. The strip changes on explicit selection and never reads samples.
use super::*;
use crate::{
    charge::{Change, Icon, Look, Scope, Space, Weight},
    devices::DeviceState,
};

fn scopes() -> [(Scope, &'static str, Option<Mark>); 5] {
    [
        (Scope::Common, crate::tr!(charge_common), None),
        (
            Scope::Device(Peripheral::Mouse),
            crate::tr!(charge_mouse),
            Some(Mark::Mouse),
        ),
        (
            Scope::Device(Peripheral::Keyboard),
            crate::tr!(charge_keyboard),
            Some(Mark::Keyboard),
        ),
        (
            Scope::Device(Peripheral::Headset),
            crate::tr!(charge_headset),
            Some(Mark::Headphones),
        ),
        (
            Scope::Bluetooth,
            crate::tr!(charge_bluetooth),
            Some(Mark::Bluetooth),
        ),
    ]
}
fn example(percent: u8) -> DeviceState {
    let mut sample = Sample::status(Connection::Wireless);
    sample.battery = Some(Battery {
        percent,
        charging: false,
    });
    DeviceState { sample, last: None }
}
fn example_device(scope: Scope, index: usize) -> Option<Peripheral> {
    match scope {
        Scope::Common => Some(Peripheral::ALL[index]),
        Scope::Device(d) => Some(d),
        Scope::Bluetooth => None,
    }
}

impl Ui {
    pub(super) fn charge_options(&self, p: &mut Paint, b: Body, scope: Scope) {
        let t = p.t;
        let look = self.cfg.look(scope);
        let mut preview = look;
        if let Some(Action::Tune(change)) = p.hover
            && !matches!(change, Change::Reset | Change::Shine(_))
        {
            preview.apply(change);
        }
        let row = b.row(62);
        p.s.fill(row, 18, t.surface);
        for (i, (target, caption, mark)) in scopes().into_iter().enumerate() {
            let l = 3 + (b.w - 6) * i as i32 / 5;
            let right = 3 + (b.w - 6) * (i as i32 + 1) / 5;
            let r = R(b.x + l, row.1 + 3, right - l, 30);
            let action = Action::Detail(Detail::Battery(target));
            p.target(r, action);
            let selected = target == scope;
            if selected || p.hover == Some(action) {
                p.s.fill(r, 15, if selected { t.accent } else { t.raised });
            }
            let ink = if selected { t.contrast } else { t.muted };
            let short = b.w < 415;
            if let Some(mark) = mark.filter(|_| short) {
                p.s.mark(R(r.0 + r.2 / 2 - 9, r.1 + 6, 18, 18), mark, ink);
            } else {
                p.s.center(r, caption, 12, if selected { 650 } else { 500 }, ink);
            }
            if self.cfg.charge.custom(target) {
                p.s.fill(R(r.0 + r.2 / 2 - 5, r.1 + 25, 10, 2), 1, ink);
            }
        }
        self.charge_preview(p, b, scope, preview);
        self.charge_gallery(p, b, scope, look);
        let row =
            |y: i32, label: &str, entries: &[(&str, Change)], selected: Change, p: &mut Paint| {
                let width = (b.w - 96).min(282);
                let area = R(b.x + b.w - width, b.y + y, width, 32);
                p.s.left(
                    R(b.x, b.y + y, b.w - width - 5, 32),
                    label,
                    b.text(),
                    500,
                    t.ink,
                );
                let mut list = [("", Action::Close); 4];
                for (slot, (caption, change)) in list.iter_mut().zip(entries) {
                    *slot = (*caption, Action::Tune(*change));
                }
                p.choices(area, &list[..entries.len()], Some(Action::Tune(selected)));
            };
        p.device = example_device(scope, 0);
        row(
            345,
            crate::tr!(charge_icon),
            &[Icon::Classic, Icon::Second, Icon::Third, Icon::Fourth]
                .map(|v| ("", Change::Icon(v))),
            Change::Icon(look.icon),
            p,
        );
        row(
            381,
            crate::tr!(charge_size),
            &[
                (crate::tr!(charge_full), Change::Size(Density::Full)),
                (crate::tr!(charge_compact), Change::Size(Density::Compact)),
                (crate::tr!(charge_mini), Change::Size(Density::Mini)),
            ],
            Change::Size(look.size),
            p,
        );
        row(
            417,
            crate::tr!(charge_weight),
            &[
                (crate::tr!(charge_fine), Change::Weight(Weight::Fine)),
                (crate::tr!(charge_regular), Change::Weight(Weight::Regular)),
                (crate::tr!(charge_bold), Change::Weight(Weight::Bold)),
            ],
            Change::Weight(look.weight),
            p,
        );
        row(
            453,
            crate::tr!(charge_spacing),
            &[
                (crate::tr!(charge_tight), Change::Space(Space::Tight)),
                (crate::tr!(charge_normal), Change::Space(Space::Normal)),
                (crate::tr!(charge_airy), Change::Space(Space::Airy)),
            ],
            Change::Space(look.space),
            p,
        );
        p.check(
            b,
            490,
            if self.reduced {
                crate::tr!(charge_paused)
            } else {
                crate::tr!(charge_shine)
            },
            Action::Tune(Change::Shine(!look.shine)),
            look.shine,
        );
    }

    fn charge_preview(&self, p: &mut Paint, b: Body, scope: Scope, look: Look) {
        let t = p.t;
        let r = R(b.x, b.y + 104, b.w, 45);
        let light = self.cfg.light;
        p.s.fill(r, 15, t.surface);
        let w = equipment::unit(look);
        let count = if 3 * w + 146 > b.w { 2 } else { 3 };
        let start = b.x + b.w - count * w - 10;
        let label = R(b.x + 14, r.1 + 1, start - b.x - 18, 23);
        p.s.left(label, equipment::style_title(look.style), 15, 650, t.ink);
        let caption = scopes()
            .iter()
            .find(|item| item.0 == scope)
            .map_or("", |item| item.1);
        let note = if scope == Scope::Common || label.2 < 130 {
            crate::tr!(charge_example).to_string()
        } else {
            crate::tr!(charge_device_example, device = caption)
        };
        p.s.left(R(label.0, r.1 + 21, label.2, 20), &note, 12, 500, t.dim);
        p.t = theme(light);
        p.t.bg = t.surface;
        p.t.accent = self.cfg.accent.rgb(light);
        for i in 0..count {
            let index = if count == 2 && i == 1 { 2 } else { i as usize };
            let state = example([92, 53, 9][index]);
            let device = example_device(scope, index);
            let threshold = if scope == Scope::Common {
                self.cfg.low_level
            } else {
                self.cfg.profiles.threshold(device, self.cfg.low_level)
            };
            let color = equipment::charge_color(p.t, state, threshold, light);
            p.device_tile(R(start + i * w, r.1 + 2, w, 40), device, state, look, color);
        }
        p.t = t;
    }

    fn charge_gallery(&self, p: &mut Paint, b: Body, scope: Scope, look: Look) {
        let t = p.t;
        for (i, style) in equipment::STYLES.into_iter().enumerate() {
            let title = equipment::style_title(style);
            let col = i as i32 % 4;
            let row = i as i32 / 4;
            let left = col * (b.w + 6) / 4;
            let right = (col + 1) * (b.w + 6) / 4 - 6;
            let rect = R(b.x + left, b.y + 155 + row * 62, right - left, 58);
            let action = Action::Tune(Change::Style(style));
            p.target(rect, action);
            let selected = look.style == style;
            let hover = p.hover == Some(action);
            let fill = if selected {
                t.accent
            } else if hover {
                t.raised
            } else {
                t.surface
            };
            p.s.fill(rect, 13, fill);
            let ink = if selected {
                t.contrast
            } else if hover {
                t.ink
            } else {
                t.muted
            };
            p.s.center(
                R(rect.0 + 2, rect.1 + 38, rect.2 - 4, 17),
                title,
                12,
                if selected { 700 } else { 500 },
                ink,
            );
            // Keep the same density, weight and glyph as the live strip. The
            // selected card inverts its surface, so it needs the opposite palette.
            let light = self.cfg.light != selected;
            p.t = theme(light);
            p.t.bg = fill;
            let accent = self.cfg.accent.rgb(light);
            p.t.accent = accent;
            let mut sample = Look { style, ..look };
            if equipment::unit(sample) > rect.2 - 4 {
                sample.space = Space::Tight;
            }
            let w = equipment::unit(sample);
            let mut r = R(rect.0 + (rect.2 - w) / 2, rect.1, w, 40);
            let state = example(68);
            // Center the visible example. Only the live strip needs the
            // trailing space reserved for a longer reading on the next poll.
            if matches!(style, BatteryStyle::Number | BatteryStyle::Ring)
                && let Some((slot, size)) = equipment::Tile::new(r, sample).value
            {
                let width = p.s.text_width(&equipment::level(state).0, size, 600);
                r.0 += (slot.2 - width).max(0) / 2;
            }
            p.device_tile(r, example_device(scope, 0), state, sample, accent);
        }
        p.t = t;
    }
}

#[test]
fn selected_accent_reaches_the_preview_and_all_gallery_cards() {
    let mut ui = Ui::demo(0);
    let scope = Scope::Device(Peripheral::Keyboard);
    ui.cfg.adjust(scope, Change::Style(BatteryStyle::Ring));
    ui.cfg.adjust(scope, Change::Weight(Weight::Bold));
    ui.cfg.adjust(scope, Change::Space(Space::Airy));
    for (width, light) in [(310, true), (460, false)] {
        let mut render = |accent| {
            ui.cfg.light = light;
            ui.cfg.accent = accent;
            let mut surface = Surface::new(width, 536, 96).unwrap();
            let mut paint = Paint {
                s: &mut surface,
                t: window_theme(light),
                hits: Hits::default(),
                slide: None,
                hover: None,
                device: None,
                now: 0,
            };
            ui.charge_options(
                &mut paint,
                Body {
                    x: 0,
                    y: 0,
                    w: width,
                },
                scope,
            );
            paint.s.finish();
            let hits = paint.hits;
            (surface, hits)
        };
        let (blue, hits) = render(Accent::Blue);
        let (rose, _) = render(Accent::Rose);
        let changed = |R(x, y, w, h)| {
            (y..y + h).any(|row| {
                let start = (row * width + x) as usize;
                let range = start..start + w as usize;
                blue.pixels()[range.clone()] != rose.pixels()[range]
            })
        };
        assert!(changed(R(0, 104, width, 45)));
        for style in equipment::STYLES {
            let action = Action::Tune(Change::Style(style));
            let card = hits.0.iter().find(|item| item.1 == action).unwrap().0;
            assert!(changed(card), "{style:?}, width {width}");
        }
    }
}
