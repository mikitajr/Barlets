//! A single glyph gallery for every strip without its own indicator designer.
//! Samples use the real strip painters with bounded, local example values.
use super::*;
use crate::{
    brightness::Command,
    storage::{
        BrightnessIcon, DownloadIcon, Gauge, MixerIcon, PlayerIcon, SpeedIcon, SystemIcon,
        TaskbarIcons, TimerIcon, WidgetChange as Change,
    },
};

pub(in crate::view) const EDITORS: [Widget; 9] = [
    Widget::Brightness,
    Widget::Timers,
    Widget::System,
    Widget::Player,
    Widget::Downloads,
    Widget::Speed,
    Widget::Mixer,
    Widget::Speaker,
    Widget::Microphone,
];

fn change(v: Change) -> Action {
    Action::WidgetStyle(v)
}

fn preview(mut icons: TaskbarIcons, action: Option<Action>) -> TaskbarIcons {
    match action {
        Some(Action::WidgetStyle(change)) => icons.change(change),
        Some(Action::DownloadIcon(icon)) => icons.downloads = icon,
        Some(Action::MixerIcon(icon)) => icons.mixer = icon,
        Some(Action::SpeedIcon(icon)) => icons.speed = icon,
        _ => {}
    }
    icons
}

fn card_for(widget: Widget) -> Page {
    match widget {
        Widget::Brightness => Page::Brightness,
        Widget::Timers => Page::Timers,
        Widget::System => Page::System,
        Widget::Speed => Page::Speed,
        Widget::Mixer | Widget::Speaker | Widget::Microphone => Page::Mixer,
        Widget::Downloads => Page::Downloads,
        Widget::Player => Page::Media,
        Widget::Battery => Page::Battery,
        Widget::Limits => Page::Limits,
    }
}

impl Paint<'_> {
    fn widget_symbol(&mut self, w: Widget, icons: TaskbarIcons, r: R, color: Color) {
        if w == Widget::Speed {
            self.speed_mark(r, icons.speed, color);
        } else {
            self.s.mark(r, icons.symbol(w, self.cfg), color);
        }
    }

    fn widget_check(&mut self, b: Body, dy: i32, label: &str, action: Action, checked: bool) {
        let font = indicators::caption_size(self.s, label, b.w - 52, b.text(), 500);
        self.check_in(b.row(dy), font, label, action, checked);
    }
}

impl Ui {
    pub(super) fn widget_gallery(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let info = self.widget_rows();
        let gap = if b.w < 360 { 5 } else { 8 };
        let span = b.w + gap;
        for (i, w) in EDITORS.into_iter().enumerate() {
            let label = info.iter().find(|row| row.0 == w).unwrap().1;
            let col = i as i32 % 3;
            let y = b.y + 371 + i as i32 / 3 * 45;
            let left = span * col / 3;
            let width = span * (col + 1) / 3 - left - gap;
            let x = b.x + left;
            let r = R(x, y, width, 38);
            let action = Action::Detail(Detail::Widget(w));
            p.button(r, action, t.surface, 11);
            let compact = width < 132;
            let icon = if compact {
                R(x + (width - 16) / 2, y + 3, 16, 16)
            } else {
                R(x + 10, y + 10, 18, 18)
            };
            let ink = if p.hover == Some(action) {
                t.ink
            } else {
                t.muted
            };
            p.widget_symbol(w, self.cfg.icons, icon, ink);
            if compact {
                let font = indicators::caption_size(p.s, label, width - 6, 11, 580);
                p.s.center(R(x + 3, y + 19, width - 6, 16), label, font, 580, t.ink);
            } else {
                let room = width - 40;
                let font = indicators::caption_size(p.s, label, room, 13, 580);
                p.s.left(R(x + 35, y, room, 38), label, font, 580, t.ink);
            }
        }
    }

    fn widget_icons(&self, p: &mut Paint, b: Body, widget: Widget, top: i32) {
        let t = p.t;
        let cfg = &self.cfg;
        let icons = cfg.icons;
        let view = icons.widgets;
        p.group(b, top, crate::tr!(cfg_icon));
        let selected = match widget {
            Widget::Brightness => change(Change::Brightness(view.brightness)),
            Widget::Timers => change(Change::Timers(view.timers)),
            Widget::System => change(Change::System(view.system)),
            Widget::Player => change(Change::Player(view.player)),
            Widget::Speaker => change(Change::Speaker(
                view.speaker
                    .unwrap_or_else(|| cfg.device_glyph(DeviceFamily::Speaker)),
            )),
            Widget::Microphone => change(Change::Microphone(
                view.microphone
                    .unwrap_or_else(|| cfg.device_glyph(DeviceFamily::Microphone)),
            )),
            Widget::Downloads => Action::DownloadIcon(icons.downloads),
            Widget::Mixer => Action::MixerIcon(icons.mixer),
            Widget::Speed => Action::SpeedIcon(icons.speed),
            _ => return,
        };
        let mut gallery = |entries: &[Action]| {
            let rows = entries.len().div_ceil(6) as i32;
            let columns = entries.len() as i32 / rows;
            let step = b.w + 7;
            for (i, &action) in entries.iter().enumerate() {
                let col = i as i32 % columns;
                let x = b.x + step * col / columns;
                let y = b.y + top + 30 + i as i32 / columns * 51;
                let width = b.x + step * (col + 1) / columns - x - 7;
                let h = if rows > 1 { 44 } else { 56 };
                let r = R(x, y, width, h);
                let on = selected == action;
                let (bg, ink) = if on {
                    (t.accent, t.contrast)
                } else {
                    (t.surface, t.ink)
                };
                p.button(r, action, bg, 12);
                let size = if rows > 1 || width < 50 { 23 } else { 26 };
                let icon = R(x + (width - size) / 2, y + (h - size) / 2, size, size);
                let option = preview(icons, Some(action));
                let symbol = match action {
                    Action::WidgetStyle(Change::Player(choice)) => Some(choice.mark()),
                    _ => None,
                };
                if let Some(mark) = symbol {
                    p.s.mark(icon, mark, ink);
                } else {
                    p.widget_symbol(widget, option, icon, ink);
                }
            }
        };
        match widget {
            Widget::Brightness => {
                gallery(&BrightnessIcon::CHOICES.map(|v| change(Change::Brightness(v))))
            }
            Widget::Timers => gallery(&TimerIcon::CHOICES.map(|v| change(Change::Timers(v)))),
            Widget::System => gallery(&SystemIcon::CHOICES.map(|v| change(Change::System(v)))),
            Widget::Player => gallery(&PlayerIcon::CHOICES.map(|v| change(Change::Player(v)))),
            Widget::Speaker => gallery(&DeviceGlyph::ALL.map(|v| change(Change::Speaker(v)))),
            Widget::Microphone => gallery(&DeviceGlyph::ALL.map(|v| change(Change::Microphone(v)))),
            Widget::Downloads => gallery(&DownloadIcon::CHOICES.map(Action::DownloadIcon)),
            Widget::Mixer => gallery(&MixerIcon::CHOICES.map(Action::MixerIcon)),
            Widget::Speed => gallery(&SpeedIcon::CHOICES.map(Action::SpeedIcon)),
            Widget::Battery | Widget::Limits => {}
        }
    }

    pub(super) fn widget_options(&self, p: &mut Paint, b: Body, widget: Widget) {
        let t = p.t;
        let cfg = &self.cfg;
        let icons = cfg.icons;
        let view = icons.widgets;
        let tabs = EDITORS.map(|w| ("", Action::Detail(Detail::Widget(w))));
        p.choices(
            R(b.x, b.y + 80, b.w, 42),
            &tabs,
            Some(Action::Detail(self.detail)),
        );
        let example = match p.hover {
            Some(Action::Detail(Detail::Widget(w))) => w,
            _ => widget,
        };
        let sample = match p.hover {
            Some(Action::WidgetStyle(
                Change::Percent(_)
                | Change::TimerTime
                | Change::TimerProgress
                | Change::SystemNumbers
                | Change::NetworkIcon
                | Change::SystemMetric(_),
            )) => icons,
            _ => preview(icons, p.hover),
        };
        self.widget_sample(p, R(b.x, b.y + 135, b.w, 76), example, sample);

        if widget != Widget::System {
            self.widget_icons(p, b, widget, 224);
        }
        let audio = matches!(widget, Widget::Speaker | Widget::Microphone);
        let top = if audio { 362 } else { 322 };
        if widget == Widget::Player {
            let description = match sample.widgets.player {
                PlayerIcon::Cover => crate::tr!(widget_cover),
                PlayerIcon::Source => crate::tr!(widget_source),
                _ => crate::tr!(cfg_icon),
            };
            p.s.right(
                R(b.x + b.w / 3, b.y + 224, b.w * 2 / 3, 24),
                description,
                12,
                550,
                t.dim,
            );
        }
        match widget {
            Widget::Timers => {
                p.widget_check(
                    b,
                    top,
                    crate::tr!(widget_timer_time),
                    change(Change::TimerTime),
                    view.timer_time,
                );
                p.widget_check(
                    b,
                    top + 42,
                    crate::tr!(widget_timer_bar),
                    change(Change::TimerProgress),
                    view.timer_progress,
                );
            }
            Widget::System => {
                p.group(b, 224, crate::tr!(cfg_indicators));
                let labels = [
                    crate::tr!(monitor_cpu),
                    crate::tr!(monitor_ram),
                    crate::tr!(monitor_gpu),
                ];
                for (i, name) in labels.into_iter().enumerate() {
                    let x = b.x + (b.w + 8) * i as i32 / 3;
                    let width = b.x + (b.w + 8) * (i as i32 + 1) / 3 - x - 8;
                    let r = R(x, b.y + 254, width, 36);
                    let on = view.metrics[i];
                    let ink = if on { t.ink } else { t.dim };
                    p.button(
                        r,
                        change(Change::SystemMetric(i)),
                        if on { t.raised } else { t.surface },
                        11,
                    );
                    let text_w = p.s.text_width(name, 13, 600) + 3;
                    let check = if on { 18 } else { 0 };
                    let start = x + (width - text_w - check) / 2;
                    if on {
                        p.s.mark(R(start, r.1 + 10, 16, 16), Mark::Check, ink);
                    }
                    p.s.left(R(start + check, r.1, text_w, r.3), name, 13, 600, ink);
                }
                if view.metrics.contains(&true) {
                    p.widget_check(
                        b,
                        302,
                        crate::tr!(widget_percent),
                        change(Change::SystemNumbers),
                        view.system_numbers,
                    );
                } else {
                    self.widget_icons(p, b, widget, 303);
                }
            }
            Widget::Speed => p.widget_check(
                b,
                top,
                crate::tr!(widget_network_icon),
                change(Change::NetworkIcon),
                view.network_icon,
            ),
            Widget::Player => {}
            _ => {
                let reading = view.reading(widget);
                let width = b.width().max(b.w - 128).min(266);
                let label = crate::tr!(cfg_indicator);
                let size = indicators::caption_size(p.s, label, b.w - width - 7, b.text(), 500);
                p.s.left(
                    R(b.x, b.y + top, b.w - width - 7, 36),
                    label,
                    size,
                    500,
                    t.ink,
                );
                let choice = |look| change(Change::Gauge(widget, look));
                let choices = [
                    (crate::tr!(cfg_off), choice(Gauge::Off)),
                    (crate::tr!(charge_under), choice(Gauge::Line)),
                    (crate::tr!(charge_ring), choice(Gauge::Ring)),
                ];
                let choices = if widget == Widget::Downloads {
                    &choices[1..]
                } else {
                    &choices[..]
                };
                p.choices(b.end(top, width), choices, Some(choice(reading.gauge)));
                p.widget_check(
                    b,
                    top + 40,
                    crate::tr!(widget_percent),
                    change(Change::Percent(widget)),
                    reading.percent,
                );
                if widget == Widget::Brightness {
                    p.widget_check(
                        b,
                        top + 80,
                        crate::tr!(brightness_link),
                        Action::Brightness(Command::ToggleLinked),
                        cfg.brightness_linked,
                    );
                }
            }
        }
        let y = if audio || widget == Widget::Brightness {
            455
        } else {
            411
        };
        p.rule(b.x, b.y + y - 5, b.w);
        let page = card_for(widget);
        let to = Section::from_widget(widget);
        if widget == Widget::Brightness {
            let open = (b.w / 3).clamp(94, 145);
            p.link(
                R(b.x, b.y + y + 6, b.w - open - 10, 36),
                Action::Detail(Detail::Daylight),
                crate::tr!(brightness_schedule),
                Mark::Clock,
            );
            p.link(
                R(b.x + b.w - open, b.y + y + 6, open, 36),
                Action::Open(page),
                crate::tr!(cfg_open),
                Mark::Open,
            );
            return;
        }
        let (action, label) = if to == Section::Panel {
            (Action::ShowTools, crate::tr!(cfg_taskbar))
        } else {
            (Action::GoTo(to), to.info().0)
        };
        let w = (b.w - 10) / 2;
        p.link(R(b.x, b.y + y + 6, w, 36), action, label, Mark::Right);
        p.link(
            R(b.x + b.w - w, b.y + y + 6, w, 36),
            Action::Open(page),
            crate::tr!(cfg_open),
            Mark::Open,
        );
    }

    fn widget_sample(&self, p: &mut Paint, card: R, widget: Widget, icons: TaskbarIcons) {
        let t = p.t;
        p.s.fill(card, 15, t.surface);
        let title = self.widget_rows().iter().find(|r| r.0 == widget).unwrap().1;
        let view = icons.widgets;
        let size = self.cfg.widget_size(widget);
        let measure = view.reading(widget);
        let width = match widget {
            Widget::System => self.system_span(view),
            Widget::Timers => self.timer_span(view.timer_time),
            Widget::Player => 44,
            Widget::Speed if view.network_icon => 110,
            Widget::Downloads => self.icon_strip_width(widget) * 2 + 18,
            _ => self.level_width(widget, measure),
        };
        let inset = if card.2 < 360 { 10 } else { 16 };
        let r = R(card.0 + card.2 - width - inset, card.1 + 18, width, 40);
        let tw = (r.0 - card.0 - inset - 8).max(46);
        let font = indicators::caption_size(p.s, title, tw, 16, 650);
        p.s.left(
            R(card.0 + inset, card.1 + 12, tw, 26),
            title,
            font,
            650,
            t.ink,
        );
        p.s.left(
            R(card.0 + inset, card.1 + 38, tw, 23),
            crate::tr!(cfg_preview),
            12,
            500,
            t.dim,
        );
        match widget {
            Widget::System => self.system_readout(
                p,
                r,
                view,
                [Some(216), Some(488), Some(765)],
                self.cfg.light,
            ),
            Widget::Timers => self.timer_sample(p, r, view, "14:28", Some(0.58), t.ink),
            Widget::Downloads => {
                let side = self.icon_strip_width(widget);
                p.widget_symbol(
                    widget,
                    icons,
                    Self::icon_rect(R(r.0, r.1, side, 40), size, 20),
                    t.ink,
                );
                p.s.fill(R(r.0 + side + 8, r.1 + 10, 1, 20), 0, t.edge);
                Self::download_meter(p, R(r.0 + side + 18, r.1, side, 40), icons, 0.65, false);
            }
            Widget::Speed => {
                let slot = if view.network_icon {
                    R(r.0, r.1, 28, 40)
                } else {
                    r
                };
                p.widget_symbol(widget, icons, Self::icon_rect(slot, size, 22), t.ink);
                if view.network_icon {
                    p.s.center(R(r.0 + 29, r.1, 81, 40), "↓ 415   ↑ 96", 13, 600, t.ink);
                }
            }
            Widget::Player => {
                let art = Self::icon_rect(r, size, 34);
                self.player_symbol(&self.track, p, art, self.cfg.light, view.player);
            }
            _ => {
                let value = if widget == Widget::Brightness { 72 } else { 46 };
                let glyph = p.level_slot(r, size, measure, Some(value), false, t.ink);
                p.widget_symbol(widget, icons, glyph, t.ink);
            }
        }
    }
}
