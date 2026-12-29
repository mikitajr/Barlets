//! All styles share the same input model, freshness checks, pagination and commands.
use super::*;
use crate::canvas::Mark;
use QuotaStyle::*;

#[derive(Clone, Copy)]
struct Palette {
    theme: Theme,
    head: Color,
    title: Color,
    inks: [Color; 3],
    light: bool,
    radius: i32,
}
impl Palette {
    fn new(style: QuotaStyle, light: bool) -> Self {
        let light = light || style == Paper;
        let mut t = theme(light);
        if light {
            t.bg = 0xf9f8f5;
            t.ink = 0x1a1b1e;
            t.surface = 0xefeeeb;
            t.raised = 0xe6e5e2;
            t.edge = 0xdad9d6;
            t.dim = 0x686b72;
            t.muted = 0x454950;
            t.accent = 0x11684f;
            t.warning = 0xb53f18;
        } else {
            t.bg = 0x121316;
            t.ink = 0xf8f8f7;
            t.surface = 0x1d1e22;
            t.raised = 0x33343a;
            t.edge = 0x323339;
            t.muted = 0xd5d5da;
            t.dim = 0xa9abb3;
            t.accent = 0xb9f364;
            t.warning = 0xff876b;
        }
        let mut p = Self {
            theme: t,
            head: t.bg,
            title: t.ink,
            inks: [t.accent, t.warning, if light { 0x534098 } else { 0xb3a7f9 }],
            light,
            radius: 16,
        };
        match style {
            Ink | Paper => {
                p.head = if light { 0x17181b } else { 0xf6f0e7 };
                p.title = if light { 0xf8f8f4 } else { 0x15151a };
                if !light {
                    p.theme.bg = 0x101013;
                    p.theme.surface = 0x1a1a1f;
                    p.theme.raised = 0x343338;
                    p.inks = [0xc0fa68, 0xff8167, 0xbbacff];
                } else {
                    p.inks = [0x147957, 0xca4e29, 0x6453a0];
                }
            }
            Slate => {
                p.radius = 13;
                if !light {
                    p.theme.bg = 0x17181a;
                    p.head = 0x17181a;
                    p.inks = [0xe7ebf5, 0xabbbfa, 0xb6e5e6];
                }
            }
            Grid => {
                p.radius = 9;
                if !light {
                    p.theme.bg = 0x101113;
                    p.head = 0x101113;
                    p.inks = [0xffb565; 3];
                } else {
                    p.inks = [0xad550a; 3];
                }
            }
            Pairs => {
                p.radius = 17;
                if !light {
                    p.theme.surface = 0x222429;
                    p.theme.raised = 0x3f424b;
                    p.inks = [0xc1f67f, 0xbab0ff, 0x7be6d1];
                }
            }
            Standard => {}
        }
        p
    }
}
fn header_button(
    p: &mut Paint,
    r: R,
    action: Action,
    mark: Mark,
    color: Color,
    bg: Color,
    size: i32,
) {
    p.target(r, action);
    if p.hover == Some(action) {
        p.s.fill(r.inset(1), 7, blend(bg, color, 0.12));
    }
    p.s.mark(
        R(r.0 + (r.2 - size) / 2, r.1 + (r.3 - size) / 2, size, size),
        mark,
        color,
    );
}
struct Row<'a> {
    label: &'a str,
    end: String,
    value: String,
    pct: Option<f64>,
    color: Color,
    active: bool,
}
fn short_label(label: &str) -> &str {
    match label {
        "gemini-5h" => "Gemini · 5 ч",
        "gemini-weekly" => "Gemini · 7 д",
        "3p-weekly" => "Claude/GPT · 7 д",
        _ => caption(label),
    }
}
impl Ui {
    pub(super) fn styled_limits(
        &self,
        p: &mut Paint,
        groups: &[Group],
        index: usize,
        pages: usize,
    ) {
        let style = self.cfg.quota_style;
        let card = Palette::new(style, self.cfg.light);
        let t = card.theme;
        let w = style.width();
        let h = self.limit_height();
        let head = style.header();
        let rad = card.radius;
        p.t = t;
        p.s.clear(0);
        let bg = if card.head != t.bg { card.head } else { t.edge };
        let backing_height = if card.head != t.bg { head + 2 * rad } else { h };
        p.s.fill(R(0, 0, w, backing_height.min(h)), rad, bg);
        if card.head != t.bg {
            p.s.fill(R(0, head, w, h - head), rad, t.bg);
        } else {
            p.s.fill(R(1, 1, w - 2, h - 2), rad - 1, t.bg);
        }
        let cy = head / 2;
        p.s.left(
            R(18, cy - 16, 143, 32),
            "Лимиты AI",
            if style == Grid { 17 } else { 19 },
            700,
            card.title,
        );
        let clock = R(w - 218, cy - 15, 108, 30);
        p.target(clock, Action::Clock);
        let subtle = blend(card.head, card.title, 0.76);
        if p.hover == Some(Action::Clock) {
            p.s.fill(clock, 7, blend(card.head, card.title, 0.085));
        }
        p.s.mark(
            R(clock.0 + 7, cy - 8, 16, 16),
            if self.cfg.clock {
                Mark::Calendar
            } else {
                Mark::Clock
            },
            subtle,
        );
        p.s.left(
            R(clock.0 + 28, cy - 12, 80, 24),
            if self.cfg.clock {
                "Сброс"
            } else {
                "До сброса"
            },
            12,
            550,
            subtle,
        );
        if self.refreshing {
            p.s.mark(R(w - 97, cy - 9, 18, 18), Mark::Pending, subtle);
        } else {
            header_button(
                p,
                R(w - 104, cy - 16, 32, 32),
                Action::Refresh(usize::MAX),
                Mark::Refresh,
                card.title,
                card.head,
                18,
            );
        }
        header_button(
            p,
            R(w - 72, cy - 16, 32, 32),
            Action::Open(Page::Settings),
            Mark::Settings,
            card.title,
            card.head,
            19,
        );
        header_button(
            p,
            R(w - 40, cy - 16, 32, 32),
            Action::Close,
            Mark::Close,
            card.title,
            card.head,
            17,
        );
        if groups.is_empty() {
            p.s.left(
                R(18, head + 6, w - 36, 24),
                "Клиенты AI не найдены",
                14,
                650,
                t.ink,
            );
            p.s.left(
                R(18, head + 30, w - 36, 24),
                "Откройте настройки и обновите список",
                13,
                500,
                t.muted,
            );
            return;
        }
        let mut y = head;
        for g in groups {
            let provider = g.provider;
            let (id, name) = CLIENTS[provider];
            let snapshot = self.snapshot(provider);
            let fresh = snapshot.is_some_and(|s| s.fresh(p.now));
            let age = snapshot.map(|s| p.now.saturating_sub(s.captured).max(0) / 60);
            let can = self.commands.get(provider) == Some(&true);
            let note = match age {
                Some(_) if !fresh => "Устарело".into(),
                Some(0) => "Сейчас".into(),
                Some(n) => format!("{n} мин назад"),
                None if can => "Запросить".into(),
                None if id == "claude" => "Ждём statusLine".into(),
                None => "Нет данных".into(),
            };
            let brand = card.inks[provider % 3];
            if (y != head && style != Pairs) || style == Grid {
                let x = if style == Grid { 1 } else { 17 };
                p.s.fill(R(x, y, w - 2 * x, 1), 0, t.edge);
            }
            let center = y + if style == Grid { 20 } else { 23 };
            let icon = if style == Grid { 16 } else { 20 };
            p.s.brand(R(18, center - icon / 2, icon, icon), id, card.light);
            p.s.left(
                R(18 + icon + 9, center - 13, 160, 26),
                name,
                if style == Grid { 14 } else { 15 },
                650,
                t.ink,
            );
            p.s.right(
                R(w - 179, center - 12, if can { 130 } else { 160 }, 24),
                &note,
                12,
                500,
                if age.is_some() && !fresh {
                    t.warning
                } else {
                    t.dim
                },
            );
            if can && !self.refreshing {
                header_button(
                    p,
                    R(w - 43, center - 15, 30, 30),
                    Action::Refresh(provider),
                    Mark::Refresh,
                    t.dim,
                    t.bg,
                    15,
                );
            }
            let rows = self.ordered(provider);
            for (j, &q) in rows.iter().skip(g.start).take(g.count).enumerate() {
                let active = fresh && q.reset.is_none_or(|v| v > p.now);
                let end = match q.reset {
                    Some(t) if t <= p.now => "Сброс прошёл".into(),
                    Some(t) if self.cfg.clock => local(t),
                    Some(t) => countdown(t - p.now),
                    None => "—".into(),
                };
                let color = if !active {
                    t.dim
                } else if q.percent.is_some_and(|n| n <= 10.) {
                    t.warning
                } else {
                    brand
                };
                let item = Row {
                    label: short_label(&q.label),
                    end,
                    value: q.value(p.now),
                    pct: q.percent,
                    color,
                    active,
                };
                match style {
                    Slate => item.long(p, w, y + 40 + j as i32 * 41),
                    Pairs => item.tile(p, w, y + 42 + (j as i32 / 2) * 77, j, g.count),
                    Grid => item.inline(p, w, y + 36 + j as i32 * 25, style),
                    _ => item.inline(
                        p,
                        w,
                        y + 43 + j as i32 * if style == Paper { 28 } else { 27 },
                        style,
                    ),
                }
            }
            y += style.height(g.count);
        }
        if self.demo || !self.status.is_empty() {
            let status = if self.status.is_empty() {
                "Пример данных"
            } else {
                &self.status
            };
            p.s.left(
                R(18, y, w - if pages > 1 { 130 } else { 36 }, 30),
                status,
                12,
                500,
                t.dim,
            );
        }
        if pages > 1 {
            let r = R(w - 98, y, 81, 28);
            p.button(r, Action::More, t.surface, 7);
            p.s.center(r, &format!("{} / {}  ›", index + 1, pages), 12, 600, t.ink);
        }
    }
}
impl Row<'_> {
    fn meter(&self, p: &mut Paint, r: R, segments: bool) {
        let Some(pct) = self.pct else { return };
        let R(x, y, width, height) = r;
        let fill = if pct == 0. {
            0
        } else {
            (pct * width as f64 / 100.).round().clamp(2., width as f64) as i32
        };
        let count = if segments { 20 } else { 1 };
        let rad = if segments { 1 } else { height };
        for i in 0..count {
            let l = i * (width + 2) / count;
            let w = (i + 1) * (width + 2) / count - 2 - l;
            p.s.fill(R(x + l, y, w, height), rad, p.t.raised);
            if fill > l {
                p.s.fill(R(x + l, y, (fill - l).min(w), height), rad, self.color);
            }
        }
    }
    fn inline(&self, p: &mut Paint, w: i32, y: i32, style: QuotaStyle) {
        let t = p.t;
        let grid = style == Grid;
        let h = if grid { 24 } else { 26 };
        let ink = if self.active { t.ink } else { t.dim };
        let size = if grid { 12 } else { 13 };
        p.s.left(R(18, y, 113, h), self.label, size, 550, t.muted);
        let x = 135;
        let width = w - x - if style == Paper { 182 } else { 165 };
        if self.pct.is_some() {
            let thick = if grid { 10 } else { 8 };
            self.meter(p, R(x, y + (h - thick) / 2, width, thick), grid);
        }
        let number = if self.pct.is_some() { 55 } else { width + 55 };
        let right = w - 110;
        let value = R(right - number, y, number, h);
        let time = R(w - 108, y, 90, h);
        if style == Paper && self.pct.is_some() {
            p.s.right(R(w - 172, y, 94, h), &self.end, 12, 500, t.dim);
            p.s.right(R(w - 74, y, 56, h), &self.value, 14, 700, ink);
        } else {
            p.s.right(value, &self.value, if grid { 13 } else { 14 }, 700, ink);
            p.s.right(time, &self.end, 12, 500, t.dim);
        }
    }
    fn long(&self, p: &mut Paint, w: i32, y: i32) {
        let t = p.t;
        let margin = 18;
        let label = self.label;
        let n = (p.s.text_width(label, 13, 550) + 5).min(140);
        let right = if self.pct.is_some() { 55 } else { 114 };
        p.s.left(R(margin, y, n, 21), label, 13, 550, t.muted);
        p.s.left(
            R(margin + n, y, w - n - margin * 2 - right, 21),
            &format!("·  {}", self.end),
            12,
            500,
            t.dim,
        );
        p.s.right(
            R(w - margin - right, y, right, 21),
            &self.value,
            14,
            700,
            if self.active { t.ink } else { t.dim },
        );
        self.meter(p, R(margin, y + 26, w - margin * 2, 5), false);
    }
    fn tile(&self, p: &mut Paint, w: i32, y: i32, i: usize, total: usize) {
        let t = p.t;
        let full = i % 2 == 0 && i + 1 == total;
        let unit = (w - 2 * 14 - 8) / 2;
        let left = 14 + (i as i32 % 2) * (unit + 8);
        let span = if full { w - 28 } else { unit };
        let x = left + 12;
        p.s.fill(R(left, y, span, 70), 10, t.surface);
        let ink = if self.active { t.ink } else { t.dim };
        p.s.left(R(x, y + 5, span - 24, 20), self.label, 12, 550, t.muted);
        p.s.left(
            R(
                x,
                y + 23,
                if self.pct.is_some() { 64 } else { span - 24 },
                27,
            ),
            &self.value,
            if self.pct.is_some() { 19 } else { 14 },
            700,
            ink,
        );
        if self.pct.is_some() {
            p.s.right(
                R(left + span - 104, y + 25, 92, 25),
                &self.end,
                12,
                500,
                t.dim,
            );
        }
        self.meter(p, R(x, y + 55, span - 24, 5), false);
    }
}
