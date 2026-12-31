//! Both galleries belong to Taskbar. Their hit maps and previews are drawn from
//! the same presets as the strips. Only explicit clicks change preferences.
use super::super::{
    badges::Value,
    indicators::{Gauge, STYLES, style_title},
};
use super::*;
use crate::{
    charge::{Change, Icon, Look, Scope, Space, Weight},
    devices::DeviceState,
};

#[derive(Clone, Copy)]
enum Gallery {
    Battery(Scope),
    Limits(Option<usize>),
}
#[derive(Clone, Copy)]
enum Subject {
    Device(Option<Peripheral>),
    Provider(usize),
    Placeholder,
    Amount(usize, &'static str),
}
#[derive(Clone, Copy)]
struct Example {
    subject: Subject,
    gauge: Gauge,
}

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

impl Subject {
    fn sample(self, look: Look) -> Example {
        let gauge = match self {
            Self::Device(_) => Gauge::device(look),
            Self::Provider(_) | Self::Placeholder => Gauge::limit(look),
            Self::Amount(_, label) => Gauge::amount(look, label.len()),
        };
        Example {
            subject: self,
            gauge,
        }
    }
}

impl Example {
    fn width(self) -> i32 {
        self.gauge.width()
    }

    fn draw(self, p: &mut Paint, x: i32, y: i32, light: bool, level: u8, low: u8) {
        let r = R(x, y, self.width(), 40);
        match self.subject {
            Subject::Device(device) => {
                let state = example(level);
                let ink = equipment::charge_color(p.t, state, low, light);
                p.device_tile(r, device, state, self.gauge.look, ink);
            }
            Subject::Provider(i) => {
                p.limit_tile(r, self.gauge, Some(i), Value::Example(level), light);
            }
            Subject::Placeholder => {
                p.limit_tile(r, self.gauge, None, Value::Example(level), light);
            }
            Subject::Amount(i, text) => {
                p.limit_tile(r, self.gauge, Some(i), Value::ExampleAmount(text), light);
            }
        }
    }
}

fn preview_theme(p: &mut Paint, accent: Accent, light: bool, bg: Color) {
    let levels = p.t.levels.map(|_| levels::Palette::new(light));
    p.t = theme(light);
    p.t.levels = levels;
    p.t.bg = bg;
    p.t.accent = accent.rgb(light);
}

impl Hits {
    /// Move to the closest card in the same column, including on narrow screens.
    pub fn adjacent_style(&self, index: usize, down: bool) -> Option<usize> {
        let &(from, Action::Tune(Change::Style(_))) = self.0.get(index)? else {
            return None;
        };
        self.0
            .iter()
            .enumerate()
            .filter(|(_, (r, a))| {
                matches!(a, Action::Tune(Change::Style(_)))
                    && r.0 == from.0
                    && if down { r.1 > from.1 } else { r.1 < from.1 }
            })
            .min_by_key(|(_, (r, _))| r.1.abs_diff(from.1))
            .map(|(i, _)| i)
    }
}

impl Detail {
    /// Entry point in Taskbar and its vertical extent, for keyboard return.
    pub fn indicator_link(self) -> Option<(Self, std::ops::Range<i32>)> {
        match self {
            Self::LimitStyle(_) => Some((Self::LimitStyle(None), 262..335)),
            Self::Battery(_) => Some((Self::Battery(Scope::Common), 343..416)),
            _ => None,
        }
    }
}

impl Ui {
    fn limit_subject(&self, i: usize) -> Subject {
        if let Some(snapshot) = self.snapshot(i) {
            if snapshot.rows.iter().any(|q| q.percent.is_some()) {
                return Subject::Provider(i);
            }
            if let Some(amount) = snapshot.rows.iter().find_map(|q| q.amount.as_deref()) {
                return Subject::Amount(
                    i,
                    if amount.chars().all(|c| c.is_ascii_digit()) {
                        "128"
                    } else {
                        "12.50 USD"
                    },
                );
            }
        }
        if CLIENTS[i].0 == "deepseek" {
            Subject::Amount(i, "12.50 USD")
        } else {
            Subject::Provider(i)
        }
    }

    pub fn limit_style(&self, provider: Option<usize>) -> BatteryStyle {
        let look = self.cfg.limit_look(provider);
        if let Some(i) = provider.filter(|&i| i < CLIENTS.len()) {
            self.limit_subject(i).sample(look).gauge.look.style
        } else {
            look.style
        }
    }

    pub(super) fn indicator_links(&self, p: &mut Paint, b: Body, accent: Accent) {
        #[derive(Clone, Copy)]
        enum Reading<'a> {
            Device(Option<Peripheral>, DeviceState),
            Limit(usize, Value<'a>, badges::ProfileTag),
        }
        impl Reading<'_> {
            fn gap(&self) -> i32 {
                match self {
                    Self::Limit(_, _, t) => t.width(),
                    Self::Device(..) => 0,
                }
            }
        }
        let mut limits = self.limit_previews(p.now);
        let ai: [_; 3] = std::array::from_fn(|_| {
            limits
                .next()
                .map(|(i, gauge, value, tag)| (gauge, Reading::Limit(i, value, tag)))
        });
        let mut battery = self.devices_visible();
        let devices = std::array::from_fn(|_| {
            battery.next().map(|(d, state, _)| {
                (
                    Gauge::device(self.cfg.look(Scope::from_device(d))),
                    Reading::Device(d, state),
                )
            })
        });
        for (title, action, style, examples) in [
            (
                crate::tr!(cfg_limits),
                Detail::LimitStyle(None),
                self.cfg.limit_look(None).style,
                ai,
            ),
            (
                crate::tr!(screen_battery),
                Detail::Battery(Scope::Common),
                self.cfg.style,
                devices,
            ),
        ] {
            let t = p.t;
            let (_, row) = action.indicator_link().expect("indicator gallery");
            let area = R(b.x, b.y + row.start, b.w, row.end - row.start);
            let button = Action::Detail(action);
            let hover = p.hover == Some(button);
            p.button(area, button, t.surface, 17);
            p.s.mark(
                R(area.0 + area.2 - 30, area.1 + 28, 17, 17),
                Mark::Right,
                if hover { t.ink } else { t.muted },
            );
            let mixed = examples
                .iter()
                .flatten()
                .any(|(gauge, _)| gauge.look.style != style);
            let subtitle = if mixed || examples[0].is_none() {
                crate::tr!(cfg_gallery)
            } else {
                style_title(style)
            };
            let pt = if b.w < 360 { 14 } else { 15 };
            let text_w =
                p.s.text_width(title, pt, 650)
                    .max(p.s.text_width(subtitle, 13, 500))
                    .max(92);
            let right = area.0 + area.2 - 41;
            let room = right - area.0 - text_w - 22;
            let mut used = 0;
            let mut count = 0;
            for (gauge, reading) in examples.into_iter().flatten() {
                if used + gauge.width() + reading.gap() > room {
                    break;
                }
                used += gauge.width() + reading.gap();
                count += 1;
            }
            let mut x = right - used;
            let width = x - area.0 - 20;
            p.s.left(
                R(area.0 + 16, area.1 + 12, width, 25),
                title,
                pt,
                650,
                t.ink,
            );
            p.s.left(
                R(area.0 + 16, area.1 + 37, width, 23),
                subtitle,
                13,
                500,
                t.muted,
            );
            let bg = if hover {
                blend(t.surface, t.ink, 0.12)
            } else {
                t.surface
            };
            preview_theme(p, accent, self.cfg.light, bg);
            for (gauge, reading) in examples.into_iter().flatten().take(count) {
                let r = R(x, area.1 + 16, gauge.width() + reading.gap(), 40);
                match reading {
                    Reading::Device(device, state) => {
                        let color = equipment::charge_color(
                            p.t,
                            state,
                            self.cfg.profiles.threshold(device, self.cfg.low_level),
                            self.cfg.light,
                        );
                        p.device_tile(r, device, state, gauge.look, color);
                    }
                    Reading::Limit(i, value, tag) => {
                        let r = tag.paint(p, r);
                        p.limit_tile(r, gauge, Some(i), value, self.cfg.light);
                    }
                }
                x += r.2;
            }
            p.t = t;
        }
    }

    pub(super) fn charge_options(&self, p: &mut Paint, b: Body, scope: Scope) {
        let t = p.t;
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
        self.indicator_options(p, b, Gallery::Battery(scope));
    }

    pub(super) fn limit_options(&self, p: &mut Paint, b: Body, provider: Option<usize>) {
        let t = p.t;
        let row = b.row(62);
        let mut ids = [0; CLIENTS.len()];
        let mut n = 0;
        for i in self.provider_ids() {
            ids[n] = i;
            n += 1;
        }
        // Keep the focused service visible if a background refresh removes
        // its snapshot while the user is editing its preferences.
        if let Some(i) = provider.filter(|&i| i < CLIENTS.len() && !ids[..n].contains(&i)) {
            ids[n] = i;
            n += 1;
        }
        let ids = &ids[..n];
        let index = provider.and_then(|id| ids.iter().position(|&i| i == id));
        let current = index.map(|i| ids[i]);
        // Four brands plus All always fit on a 404-DIP window. Page by the
        // selected catalogue ID, keeping overrides stable after a disconnect.
        const PER_PAGE: usize = 4;
        let start = index.unwrap_or(0) / PER_PAGE * PER_PAGE;
        let end = (start + PER_PAGE).min(n);
        let paged = n > PER_PAGE;
        let margin = if paged { 35 } else { 3 };
        if n != 0 {
            p.s.fill(row, 18, t.surface);
            if paged {
                for (left, target, mark) in [
                    (b.x + 2, ids.get(start.wrapping_sub(PER_PAGE)), Mark::Left),
                    (b.x + b.w - 34, ids.get(end), Mark::Right),
                ] {
                    let r = R(left, row.1 + 2, 32, 32);
                    if let Some(&id) = target {
                        p.head_icon(r, Action::Detail(Detail::LimitStyle(Some(id))), mark, 16);
                    } else {
                        p.s.mark(r.inset(8), mark, t.dim);
                    }
                }
            }
            let count = (end - start + 1) as i32;
            let col = |i| b.x + margin + (b.w - 2 * margin) * i / count;
            // Use one presentation across the row. A long name never forces
            // just that tab into an unexplained icon-only state.
            let show_names = ids[start..end]
                .iter()
                .all(|&id| p.s.text_width(CLIENTS[id].1, 12, 650) + 30 <= col(1) - col(0));
            let tabs = std::iter::once(None).chain(ids[start..end].iter().copied().map(Some));
            for (i, target) in tabs.enumerate() {
                let left = col(i as i32);
                let r = R(left, row.1 + 3, col(i as i32 + 1) - left, 30);
                let action = Action::Detail(Detail::LimitStyle(target));
                let selected = current == target;
                p.target(r, action);
                if selected || p.hover == Some(action) {
                    p.s.fill(r, 15, if selected { t.accent } else { t.raised });
                }
                let ink = if selected { t.contrast } else { t.muted };
                let weight = if selected { 650 } else { 550 };
                if let Some(j) = target {
                    let (id, name) = CLIENTS[j];
                    let label = if show_names {
                        p.s.text_width(name, 12, weight)
                    } else {
                        0
                    };
                    let x = r.0 + (r.2 - if show_names { label + 21 } else { 16 }) / 2;
                    p.s.brand(R(x, r.1 + 7, 16, 16), id, self.cfg.light != selected);
                    if show_names {
                        p.s.left(R(x + 21, r.1, label + 3, 30), name, 12, weight, ink);
                    }
                    if self.cfg.custom_limit(j) {
                        p.s.fill(R(r.0 + r.2 / 2 - 5, r.1 + 25, 10, 2), 1, ink);
                    }
                } else {
                    p.s.center(r, crate::tr!(charge_common), 12, weight, ink);
                }
            }
        } else {
            p.s.left(row, crate::tr!(quota_no_clients), b.text(), 500, t.dim);
        }
        self.indicator_options(p, b, Gallery::Limits(current));
    }

    fn indicator_options(&self, p: &mut Paint, b: Body, gallery: Gallery) {
        let t = p.t;
        let look = match gallery {
            Gallery::Battery(scope) => self.cfg.look(scope),
            Gallery::Limits(provider) => Look {
                style: self.limit_style(provider),
                ..self.cfg.limit_look(provider)
            },
        };
        let mut preview = look;
        if let Some(Action::Tune(change)) = p.hover
            && !matches!(change, Change::Reset | Change::Shine(_))
        {
            preview.apply(change);
        }
        let subjects = match gallery {
            Gallery::Battery(scope) => {
                std::array::from_fn(|i| Subject::Device(example_device(scope, i)))
            }
            Gallery::Limits(Some(j)) => [self.limit_subject(j); 3],
            Gallery::Limits(None) => {
                let mut ids = self
                    .provider_ids()
                    .filter(|&id| matches!(self.limit_subject(id), Subject::Provider(_)));
                let first = ids.next().map_or(Subject::Placeholder, Subject::Provider);
                [
                    first,
                    ids.next().map_or(first, Subject::Provider),
                    ids.next().map_or(first, Subject::Provider),
                ]
            }
        };
        // Icon-only tabs still identify their source on hover and keyboard
        // focus. Preview a different service without moving any click targets.
        let mut sample_scope = gallery;
        let mut samples = subjects;
        if let (Gallery::Limits(_), Some(Action::Detail(Detail::LimitStyle(Some(i))))) =
            (gallery, p.hover)
            && i < CLIENTS.len()
        {
            sample_scope = Gallery::Limits(Some(i));
            samples = [self.limit_subject(i); 3];
            preview = Look {
                style: self.limit_style(Some(i)),
                ..self.cfg.limit_look(Some(i))
            };
        }
        let numeric = matches!(subjects[0], Subject::Amount(..));
        self.indicator_preview(p, b, sample_scope, samples, preview, numeric);
        self.indicator_gallery(p, b, subjects[0], look);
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
        let rows = match gallery {
            Gallery::Battery(_) => [381, 417, 453, 490],
            Gallery::Limits(None) => [344, 381, 418, 455],
            _ if matches!(subjects[0], Subject::Amount(..)) => [305, 356, 407, 458],
            _ => [354, 396, 438, 481],
        };
        if let Gallery::Battery(scope) = gallery {
            p.device = example_device(scope, 0);
            row(
                345,
                crate::tr!(charge_icon),
                &[Icon::Classic, Icon::Second, Icon::Third, Icon::Fourth]
                    .map(|v| ("", Change::Icon(v))),
                Change::Icon(look.icon),
                p,
            );
        }
        let two = [
            (crate::tr!(cfg_full), Change::Size(Density::Full)),
            (crate::tr!(cfg_mini), Change::Size(Density::Mini)),
        ];
        let three = [
            (crate::tr!(charge_full), Change::Size(Density::Full)),
            (crate::tr!(charge_compact), Change::Size(Density::Compact)),
            (crate::tr!(charge_mini), Change::Size(Density::Mini)),
        ];
        row(
            rows[0],
            crate::tr!(charge_size),
            if matches!(gallery, Gallery::Battery(_)) {
                &three
            } else {
                &two
            },
            Change::Size(look.size),
            p,
        );
        row(
            rows[1],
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
            rows[2],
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
            rows[3],
            if self.reduced {
                crate::tr!(charge_paused)
            } else {
                crate::tr!(charge_shine)
            },
            Action::Tune(Change::Shine(!look.shine)),
            look.shine,
        );
        if let Gallery::Limits(None) = gallery {
            use QuotaStyle::*;
            let styles = [
                (crate::tr!(cfg_rows), Ink),
                (crate::tr!(cfg_lines), Slate),
                (crate::tr!(cfg_cells), Grid),
                (crate::tr!(cfg_pairs), Pairs),
                (crate::tr!(cfg_numbers), Paper),
            ];
            let label = styles
                .iter()
                .find(|(_, style)| p.hover == Some(Action::QuotaLayout(*style)))
                .map_or(crate::tr!(cfg_layout), |(title, _)| *title);
            let area = b.end(492, (b.w - 130).min(282));
            p.s.left(
                R(b.x, area.1, b.w - area.2 - 4, 32),
                label,
                indicators::caption_size(p.s, label, b.w - area.2 - 4, b.text(), 500),
                500,
                t.ink,
            );
            p.choices(
                R(area.0, area.1, area.2, 32),
                &styles.map(|(_, style)| ("", Action::QuotaLayout(style))),
                Some(Action::QuotaLayout(self.cfg.quota_style)),
            );
        }
    }

    fn indicator_preview(
        &self,
        p: &mut Paint,
        b: Body,
        gallery: Gallery,
        subjects: [Subject; 3],
        look: Look,
        tall: bool,
    ) {
        let t = p.t;
        let numeric = matches!(subjects[0], Subject::Amount(..));
        let r = R(b.x, b.y + 104, b.w, if tall { 65 } else { 45 });
        let light = self.cfg.light;
        p.s.fill(r, 15, t.surface);
        if !self.status.is_empty() {
            p.s.left(
                R(r.0 + 14, r.1, r.2 - 28, r.3),
                &self.status,
                12,
                550,
                t.warning,
            );
            return;
        }
        let w = subjects[0].sample(look).width();
        let count = if numeric {
            1
        } else if 3 * w + 146 > b.w {
            2
        } else {
            3
        };
        let start = b.x + b.w - count * w - 10;
        let label = R(b.x + 14, r.1 + (r.3 - 43) / 2, start - b.x - 18, 23);
        p.s.left(label, style_title(look.style), 15, 650, t.ink);
        let note = match gallery {
            Gallery::Battery(scope) if scope != Scope::Common && label.2 >= 130 => {
                let name = scopes()
                    .iter()
                    .find(|item| item.0 == scope)
                    .map_or("", |item| item.1);
                crate::tr!(charge_device_example, device = name)
            }
            Gallery::Limits(Some(i)) => {
                let name = CLIENTS[i].1;
                let caption = crate::tr!(charge_device_example, device = name);
                if p.s.text_width(&caption, 12, 500) <= label.2 {
                    caption
                } else {
                    name.into()
                }
            }
            _ => crate::tr!(charge_example).to_string(),
        };
        p.s.left(R(label.0, label.1 + 20, label.2, 20), &note, 12, 500, t.dim);
        preview_theme(p, self.cfg.accent, light, t.surface);
        for i in 0..count {
            let index = if count == 2 && i == 1 { 2 } else { i as usize };
            let subject = subjects[index];
            let low = match (gallery, subject) {
                (Gallery::Battery(Scope::Common), _) => self.cfg.low_level,
                (_, Subject::Device(device)) => {
                    self.cfg.profiles.threshold(device, self.cfg.low_level)
                }
                _ => 0,
            };
            subject.sample(look).draw(
                p,
                start + i * w,
                r.1 + (r.3 - 40) / 2,
                light,
                [92, 34, 9][index],
                low,
            );
        }
        p.t = t;
    }

    fn indicator_gallery(&self, p: &mut Paint, b: Body, subject: Subject, look: Look) {
        let t = p.t;
        let numeric = matches!(subject, Subject::Amount(..));
        let (cols, y, height, styles): (i32, i32, i32, &[_]) = if numeric {
            (2, 178, 98, &[BatteryStyle::Number, BatteryStyle::Stack])
        } else {
            (4, 155, 58, &STYLES)
        };
        for (i, &style) in styles.iter().enumerate() {
            let title = style_title(style);
            let col = i as i32 % cols;
            let row = i as i32 / cols;
            let left = col * (b.w + 6) / cols;
            let right = (col + 1) * (b.w + 6) / cols - 6;
            let rect = R(
                b.x + left,
                b.y + y + row * (height + 4),
                right - left,
                height,
            );
            let top = rect.1 + (height - 58) / 2;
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
            let weight = if selected { 700 } else { 500 };
            let font = if rect.2 < 84 && title.len() >= 9 {
                indicators::caption_size(p.s, title, rect.2 - 5, 12, weight)
            } else {
                12
            };
            p.s.center(
                R(
                    rect.0 + 2,
                    top + if numeric { 44 } else { 38 },
                    rect.2 - 4,
                    17,
                ),
                title,
                font,
                weight,
                ink,
            );
            // Keep the same density, weight and glyph as the live strip. The
            // selected card inverts its surface, so it needs the opposite palette.
            let light = self.cfg.light != selected;
            preview_theme(p, self.cfg.accent, light, fill);
            let mut sample = subject.sample(Look { style, ..look });
            if sample.width() > rect.2 - 4 {
                sample.gauge.look.space = Space::Tight;
            }
            let w = sample.width();
            let mut x = rect.0 + (rect.2 - w) / 2;
            // Keep the nominal slot width in the strip but centre the actual
            // ink of the short example in the gallery.
            if matches!(style, BatteryStyle::Number | BatteryStyle::Ring)
                && let Some((slot, size)) = sample.gauge.tile(R(x, rect.1, w, 40)).value
            {
                let text = if let Subject::Amount(_, s) = subject {
                    s
                } else {
                    "68%"
                };
                let width = p.s.text_width(text, size, 600);
                x += (slot.2 - width).max(0) / 2;
            }
            sample.draw(p, x, top, light, 68, 0);
        }
        p.t = t;
    }
}

#[test]
fn taskbar_links_use_current_levels_and_never_substitute_a_gallery_example() {
    const NOW: i64 = 1798538400;
    let mut ui = Ui::demo(NOW);
    ui.section = Section::General;
    ui.cfg.level_colors = true;
    ui.cfg.light = false;
    ui.cfg
        .adjust_limit(None, Change::Style(BatteryStyle::Under));
    ui.data.truncate(1);
    ui.data[0].rows.truncate(1);
    let links = |ui: &Ui| {
        let (s, hits) = crate::view::tests::render(ui, Some(Page::Settings), 96);
        let R(x, y, w, h) = hits
            .0
            .into_iter()
            .find(|(_, a)| *a == Action::Detail(Detail::LimitStyle(None)))
            .unwrap()
            .0;
        let width = s.size().0;
        let mut pixels = Vec::new();
        for row in y + 2..y + h - 2 {
            let at = row as usize * width + x as usize;
            pixels.extend_from_slice(&s.pixels()[at + (w / 2) as usize..at + w as usize]);
        }
        pixels
    };
    let palette = levels::Palette::new(false);
    for percent in [19, 20, 40, 70] {
        ui.data[0].rows[0].percent = Some(f64::from(percent));
        let p = links(&ui);
        for n in [19, 20, 40, 70] {
            let ink = palette.ink(n);
            assert_eq!(
                p.contains(&(0xff000000 | ink)),
                ink == palette.ink(percent),
                "level {percent}"
            );
        }
    }
    ui.data[0].captured = NOW - 86400;
    let old = links(&ui);
    ui.data[0].rows[0].percent = Some(12.);
    assert!(old == links(&ui));
    ui.data.clear();
    let missing = links(&ui);
    for n in [0, 12, 19, 20, 40, 70] {
        let ink = 0xff000000 | palette.ink(n);
        assert!(!old.contains(&ink) && !missing.contains(&ink));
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
        for style in STYLES {
            let action = Action::Tune(Change::Style(style));
            let card = hits.0.iter().find(|item| item.1 == action).unwrap().0;
            assert!(changed(card), "{style:?}, width {width}");
        }
    }
}
