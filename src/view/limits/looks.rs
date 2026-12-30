//! All styles share the same input model, freshness checks, pagination and commands.
use super::*;
use QuotaStyle::*;
use std::borrow::Cow;

fn inks(t: Theme, style: QuotaStyle, light: bool) -> [Color; 3] {
    match (style, light) {
        (Slate, false) => [0xe7ebf5, 0xabbbfa, 0xb6e5e6],
        (Grid, false) => [0xf6f6f7; 3],
        (Grid, true) => [0xad550a; 3],
        (Pairs, false) => [0xf6f6f7, 0xbab0ff, 0x7be6d1],
        (_, true) => [0x147957, 0xca4e29, 0x6453a0],
        _ => [t.accent, t.warning, 0xbbacff],
    }
}

struct Row<'a> {
    label: &'a str,
    end: String,
    value: String,
    pct: Option<f64>,
    color: Color,
    active: bool,
}
fn short_label(label: &str) -> Cow<'_, str> {
    if label.starts_with("gemini-") {
        if let Some(model) = label.strip_suffix(" (вход)") {
            return crate::tr!(quota_model_input, model = model).into();
        }
        if let Some(model) = label.strip_suffix(" (выход)") {
            return crate::tr!(quota_model_output, model = model).into();
        }
    }
    // The bridge appends the measured window to named Codex pools. Only
    // translate the generated suffix, never the text inside a pool name.
    let (name, window) = label.rsplit_once("  ").unwrap_or(("", label));
    let duration = match window.rsplit_once(' ') {
        Some((hours, "ч")) if hours.parse::<u64>().is_ok() => {
            crate::tr!(quota_hours, hours = hours).into()
        }
        Some((minutes, "мин")) if minutes.parse::<u64>().is_ok() => {
            crate::tr!(quota_minutes, minutes = minutes).into()
        }
        _ if !name.is_empty() && matches!(window, "5 часов" | "Неделя" | "Сутки") => {
            caption(window).into()
        }
        _ => {
            return Cow::Borrowed(match label {
                "gemini-weekly" => crate::tr!(quota_gemini_seven),
                "3p-weekly" => crate::tr!(quota_other_seven),
                _ => caption(label),
            });
        }
    };
    if name.is_empty() {
        duration
    } else {
        format!("{name}  {duration}").into()
    }
}

// Keep translated text inside its column. Long external names may still
// need ellipsis, so never shrink a label below a readable size.
fn fitted_size(s: &Surface, label: &str, width: i32, size: i32, weight: i32) -> i32 {
    if label.len() <= 8 {
        return size;
    }
    let needed = s.text_width(label, size, weight);
    if needed < width {
        size
    } else {
        (size * (width - 1) / needed).max(size - 2)
    }
}

#[test]
fn labels_fit_the_narrowest_quota_columns_at_standard_and_high_dpi() {
    use crate::i18n::{Language, set_language};
    for dpi in [96, 144, 192] {
        let surface = Surface::new(390, 50, dpi).unwrap();
        for language in [Language::En, Language::Ru] {
            set_language(language);
            for (text, width, size, weight) in [
                (crate::tr!(quota_title), 118, 19, 700),
                (crate::tr!(quota_week_spend), 113, 13, 550),
                (crate::tr!(quota_month_spend), 113, 13, 550),
                (crate::tr!(quota_other_seven), 113, 13, 550),
            ] {
                let font = fitted_size(&surface, text, width, size, weight);
                assert!(
                    surface.text_width(text, font, weight) < width,
                    "{dpi} dpi {text}"
                );
            }
        }
    }
    set_language(Language::Ru);
}

#[test]
fn localized_windows_preserve_the_model_name_and_unknown_labels() {
    use crate::i18n::{Language, set_language};
    set_language(Language::En);
    for (saved, expected) in [
        ("5 часов", "5 hours"),
        ("codex_other  15 мин", "codex_other  15 min"),
        ("codex_other  Неделя", "codex_other  Weekly"),
        ("12 ч", "12 h"),
        ("gemini-2.5-pro (вход)", "gemini-2.5-pro (input)"),
        ("gemini-weekly", "Gemini  7 d"),
        ("custom  app.1", "custom  app.1"),
    ] {
        assert_eq!(short_label(saved), expected);
    }
    set_language(Language::Ru);
    assert_eq!(short_label("codex_other  15 мин"), "codex_other  15 мин");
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
        let t = p.t;
        let w = style.width();
        let head = style.header();
        let inks = inks(t, style, self.cfg.light);
        let cy = head / 2;
        let title = crate::tr!(quota_title);
        let title_width = (w - 240).min(143);
        let title_size = fitted_size(
            p.s,
            title,
            title_width,
            if style == Grid { 17 } else { 19 },
            700,
        );
        p.s.left(
            R(18, cy - 16, title_width, 32),
            title,
            title_size,
            700,
            t.ink,
        );
        let master = Action::Refresh(usize::MAX);
        let expanded = self.refreshes.showing(master);
        let clock = R(w - 218, cy - 15, if expanded { 30 } else { 108 }, 30);
        p.target(clock, Action::Clock);
        let subtle = blend(t.bg, t.ink, 0.76);
        if p.hover == Some(Action::Clock) {
            p.s.fill(clock, 7, blend(t.bg, t.ink, 0.085));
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
        if !expanded {
            p.s.left(
                R(clock.0 + 28, cy - 12, 80, 24),
                if self.cfg.clock {
                    crate::tr!(quota_reset_at)
                } else {
                    crate::tr!(quota_reset_in)
                },
                12,
                550,
                subtle,
            );
        }
        let width = if expanded { 110 } else { 32 };
        self.refresh_button(
            p,
            R(w - 74 - width, cy - 16, width, 32),
            master,
            expanded.then_some(crate::tr!(cfg_refresh)),
            self.refreshing,
        );
        header_button(
            p,
            R(w - 72, cy - 16, 32, 32),
            Action::Open(Page::Settings),
            Mark::Settings,
            t.ink,
            t.bg,
            19,
        );
        header_button(
            p,
            R(w - 40, cy - 16, 32, 32),
            Action::Close,
            Mark::Close,
            t.ink,
            t.bg,
            17,
        );
        if groups.is_empty() {
            p.s.left(
                R(18, head + 6, w - 36, 24),
                crate::tr!(quota_no_clients),
                14,
                650,
                t.ink,
            );
            p.s.left(
                R(18, head + 30, w - 36, 24),
                crate::tr!(quota_refresh_hint),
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
                Some(_) if !fresh => crate::tr!(quota_stale).into(),
                Some(0) => crate::tr!(quota_now).into(),
                Some(n) => crate::tr!(quota_age, minutes = n),
                None if can => crate::tr!(quota_request).into(),
                None if id == "claude" => crate::tr!(quota_waiting).into(),
                None => crate::tr!(quota_no_data).into(),
            };
            let brand = inks[provider % 3];
            if (y != head && style != Pairs) || style == Grid {
                let x = if style == Grid { 1 } else { 17 };
                p.s.fill(R(x, y, w - 2 * x, 1), 0, t.edge);
            }
            let center = y + if style == Grid { 20 } else { 23 };
            let icon = if style == Grid { 16 } else { 20 };
            p.s.brand(R(18, center - icon / 2, icon, icon), id, self.cfg.light);
            p.s.left(
                R(18 + icon + 9, center - 13, 160, 26),
                name,
                if style == Grid { 14 } else { 15 },
                650,
                t.ink,
            );
            let refresh = Action::Refresh(provider);
            let expanded = self.refreshes.showing(refresh);
            if !expanded {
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
            }
            if can || expanded {
                let width = if expanded { 112 } else { 30 };
                self.refresh_button(
                    p,
                    R(w - 13 - width, center - 15, width, 30),
                    refresh,
                    expanded.then_some(crate::tr!(cfg_refresh)),
                    self.refreshing,
                );
            }
            let rows = self.ordered(provider);
            for (j, &q) in rows.iter().skip(g.start).take(g.count).enumerate() {
                let active = fresh && q.reset.is_none_or(|v| v > p.now);
                let end = match q.reset {
                    Some(t) if t <= p.now => crate::tr!(quota_reset_passed).into(),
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
                let label = short_label(&q.label);
                let item = Row {
                    label: &label,
                    end,
                    value: q.display_value(p.now),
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
                crate::tr!(quota_sample)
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
        let size = fitted_size(p.s, self.label, 113, if grid { 12 } else { 13 }, 550);
        p.s.left(R(18, y, 113, h), self.label, size, 550, t.muted);
        let x = if style == Paper { 196 } else { 135 };
        let width = if style == Paper { 78 } else { w - x - 165 };
        if self.pct.is_some() {
            let thick = if grid { 10 } else { 8 };
            self.meter(p, R(x, y + (h - thick) / 2, width, thick), grid);
        }
        let number = if self.pct.is_some() { 55 } else { width + 55 };
        let right = w - 110;
        let value = R(right - number, y, number, h);
        let time = R(w - 108, y, 90, h);
        if style == Paper && self.pct.is_some() {
            p.s.right(R(w - 107, y, 89, h), &self.end, 12, 500, t.dim);
            p.s.right(R(130, y, 54, h), &self.value, 14, 700, ink);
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
            R(margin + n + 4, y, w - n - margin * 2 - right - 4, 21),
            &self.end,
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
