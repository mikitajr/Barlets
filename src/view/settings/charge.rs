//! An inline gallery inside Devices. Hovering and keyboard focus change only
//! the sample. The strip changes on explicit selection and never reads samples.
use super::*;
use crate::{
    charge::{Border, Change, Icon, Label, Look, Scope, Space, Weight},
    devices::DeviceState,
};

const SCOPES: [(Scope, &str, Option<Mark>); 5] = [
    (Scope::Common, "Общий", None),
    (Scope::Device(Peripheral::Mouse), "Мышь", Some(Mark::Mouse)),
    (
        Scope::Device(Peripheral::Keyboard),
        "Клавиатура",
        Some(Mark::Keyboard),
    ),
    (
        Scope::Device(Peripheral::Headset),
        "Наушники",
        Some(Mark::Headphones),
    ),
    (Scope::Bluetooth, "Bluetooth", Some(Mark::Bluetooth)),
];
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
            && change != Change::Reset
            && !matches!(change, Change::Shine(_))
            && change != Change::Style(look.style)
        {
            preview.apply(change);
        }
        let row = b.row(72);
        p.s.fill(row, 18, t.surface);
        for (i, (target, caption, mark)) in SCOPES.into_iter().enumerate() {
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
        row(
            294,
            "Проценты",
            &[
                ("Нет", Change::Label(Label::Off)),
                ("Справа", Change::Label(Label::Right)),
                ("Снизу", Change::Label(Label::Below)),
            ],
            Change::Label(look.label()),
            p,
        );
        row(
            328,
            "Обводка",
            &[
                ("Нет", Change::Border(Border::Off)),
                ("Круг", Change::Border(Border::Circle)),
                ("Рамка", Change::Border(Border::Frame)),
                ("Дуга", Change::Border(Border::Arc)),
            ],
            Change::Border(look.border()),
            p,
        );
        p.device = example_device(scope, 0);
        row(
            362,
            "Иконка",
            &[Icon::Classic, Icon::Second, Icon::Third, Icon::Fourth]
                .map(|v| ("", Change::Icon(v))),
            Change::Icon(look.icon),
            p,
        );
        row(
            396,
            "Размер",
            &[
                ("Полный", Change::Size(Density::Full)),
                ("Плотный", Change::Size(Density::Compact)),
                ("Мини", Change::Size(Density::Mini)),
            ],
            Change::Size(look.size),
            p,
        );
        row(
            430,
            "Толщина",
            &[
                ("Тонкая", Change::Weight(Weight::Fine)),
                ("Средняя", Change::Weight(Weight::Regular)),
                ("Жирная", Change::Weight(Weight::Bold)),
            ],
            Change::Weight(look.weight),
            p,
        );
        row(
            464,
            "Интервал",
            &[
                ("Узкий", Change::Space(Space::Tight)),
                ("Норма", Change::Space(Space::Normal)),
                ("Шире", Change::Space(Space::Airy)),
            ],
            Change::Space(look.space),
            p,
        );
        p.check(
            b,
            497,
            if self.cfg.eco || self.reduced {
                "Блик (на паузе)"
            } else {
                "Блик на индикаторе"
            },
            Action::Tune(Change::Shine(!look.shine)),
            look.shine,
        );
    }

    fn charge_preview(&self, p: &mut Paint, b: Body, scope: Scope, look: Look) {
        let t = p.t;
        let r = R(b.x, b.y + 112, b.w, 45);
        let light = self.cfg.light;
        p.s.fill(r, 15, t.surface);
        let w = equipment::unit(look);
        let count = if 3 * w + 146 > b.w { 2 } else { 3 };
        let start = b.x + b.w - count * w - 10;
        let label = R(b.x + 14, r.1 + 1, start - b.x - 18, 23);
        p.s.left(label, equipment::style_title(look.style), 15, 650, t.ink);
        let caption = SCOPES
            .iter()
            .find(|item| item.0 == scope)
            .map_or("", |item| item.1);
        let note = if scope == Scope::Common || label.2 < 130 {
            "Пример".to_string()
        } else {
            format!("{caption} (пример)")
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
        for (i, (style, _)) in equipment::STYLES.into_iter().enumerate() {
            let col = i as i32 % 4;
            let row = i as i32 / 4;
            let left = col * (b.w + 6) / 4;
            let right = (col + 1) * (b.w + 6) / 4 - 6;
            let rect = R(b.x + left, b.y + 161 + row * 43, right - left, 40);
            let action = Action::Tune(Change::Style(style));
            p.target(rect, action);
            let selected = look.style == style;
            let fill = if selected {
                t.accent
            } else if p.hover == Some(action) {
                t.raised
            } else {
                t.surface
            };
            p.s.fill(rect, 20, fill);
            let ink = if selected { t.contrast } else { t.ink };
            p.t.bg = fill;
            p.t.ink = ink;
            p.t.accent = ink;
            let sample = Look {
                style,
                size: Density::Compact,
                space: if rect.2 < 75 {
                    Space::Tight
                } else {
                    Space::Normal
                },
                border: Border::Preset,
                label: Label::Preset,
                ..look
            };
            let w = equipment::unit(sample);
            let r = R(rect.0 + (rect.2 - w) / 2, rect.1, w, 40);
            p.device_tile(r, example_device(scope, 0), example(68), sample, ink);
        }
        p.t = t;
    }
}
