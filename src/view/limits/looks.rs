//! All styles share the same input model, freshness checks, pagination and commands.
use super::*;
use crate::insights::{Command, State, Token, Trend};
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
    soon: bool,
    bell: bool,
    previous: Option<f64>,
}

// The interaction area follows the actual row in all five layouts. A profile
// can acquire its first forecast while the pointer is over the open card.
impl QuotaStyle {
    fn row_area(self, y: i32, index: usize, total: usize) -> R {
        let w = self.width();
        let j = index as i32;
        match self {
            Pairs => {
                let half = (w - 36) / 2;
                let full = index % 2 == 0 && index + 1 == total;
                R(
                    14 + j % 2 * (half + 8),
                    y + 42 + (j / 2) * 77,
                    if full { w - 28 } else { half },
                    70,
                )
            }
            Slate => R(11, y + 40 + j * 41, w - 22, 36),
            Grid => R(11, y + 36 + j * 25, w - 22, 24),
            Paper => R(11, y + 43 + j * 28, w - 22, 26),
            Ink => R(11, y + 43 + j * 27, w - 22, 26),
        }
    }
}

enum RowHint {
    Projection(Trend, Color),
    Reminder(&'static str),
}

impl RowHint {
    // Reuse the provider's age slot. The title, percentage and reset deadline
    // stay visible while the user moves the pointer through the rows.
    fn draw(self, p: &mut Paint, right: i32, cy: i32, room: i32) -> i32 {
        let (label, evidence, ink) = match self {
            Self::Projection(trend, color) => (
                Cow::Owned(trend.forecast.text()),
                Some(trend.evidence()),
                color,
            ),
            Self::Reminder(label) => (Cow::Borrowed(label), None, p.t.muted),
        };
        let width =
            (p.s.text_width(&label, 12, 620)
                .max(evidence.as_ref().map_or(0, |v| p.s.text_width(v, 11, 500)))
                + 3)
            .min(room);
        let x = right - width;
        let size = indicators::caption_size(p.s, &label, width, 12, 620);
        if let Some(text) = evidence {
            p.s.right(R(x, cy - 16, width, 16), &label, size, 620, ink);
            let font = indicators::caption_size(p.s, &text, width, 11, 500);
            p.s.right(R(x, cy, width, 15), &text, font, 500, p.t.dim);
        } else {
            p.s.right(R(x, cy - 12, width, 24), &label, size, 620, ink);
        }
        x
    }
}
pub(in crate::view) fn short_label(label: &str) -> Cow<'_, str> {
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
                (crate::tr!(quota_other_five), 113, 13, 550),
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
        ("3p-5h", "Claude/GPT  5 h"),
        ("custom  app.1", "custom  app.1"),
    ] {
        assert_eq!(short_label(saved), expected);
    }
    set_language(Language::Ru);
    assert_eq!(short_label("3p-5h"), "Claude/GPT  5 ч");
    assert_eq!(short_label("codex_other  15 мин"), "codex_other  15 мин");
}
impl Ui {
    pub(in crate::view) fn profile_heading(
        &self,
        p: &mut Paint,
        area: R,
        name: &str,
        snapshot: Option<&Snapshot>,
    ) {
        let R(mut x, y, mut width, h) = area;
        let center = y + h / 2;
        let profile = snapshot.and_then(|s| s.profile.as_ref());
        if let Some(number) = snapshot.and_then(|s| self.profile_number(s)) {
            let text = number.to_string();
            let badge = R(
                x,
                center - 9,
                (p.s.text_width(&text, 11, 700) + 10).max(18),
                18,
            );
            let (bg, ink) = if profile.is_some_and(|profile| profile.active) {
                (p.t.ink, p.t.bg)
            } else {
                (blend(p.t.bg, p.t.ink, 0.12), p.t.ink)
            };
            p.s.fill(badge, 9, bg);
            p.s.center(badge, &text, 11, 700, ink);
            x += badge.2 + 7;
            width -= badge.2 + 7;
        }
        if let Some(label) = snapshot
            .and_then(|s| self.profile_label(s))
            .filter(|_| !self.cfg.private_view())
        {
            p.s.left(R(x, center - 17, width, 17), name, 13, 650, p.t.ink);
            p.s.left(R(x, center, width, 16), label, 12, 500, p.t.muted);
        } else {
            let font = if self.cfg.quota_style == Grid { 14 } else { 15 };
            p.s.left(R(x, y, width, h), name, font, 650, p.t.ink);
        }
    }

    pub(super) fn styled_limits(
        &self,
        p: &mut Paint,
        groups: &[Group<'_>],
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
        let title_width = (w - 242).min(175);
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
        let clock = R(w - 220, cy - 15, if expanded { 30 } else { 108 }, 30);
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
            R(w - 76 - width, cy - 16, width, 32),
            master,
            expanded.then_some(crate::tr!(cfg_refresh)),
            self.refreshing,
        );
        header_button(
            p,
            R(w - 40, cy - 16, 32, 32),
            Action::Open(Page::Settings),
            Mark::Settings,
            t.ink,
            t.bg,
            19,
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
            let snapshot = g.snapshot;
            let fresh = snapshot.is_some_and(|s| s.fresh(p.now));
            let can = g.can_refresh;
            let mut hint = None;
            let brand = inks[provider % 3];
            if (y != head && style != Pairs) || style == Grid {
                let x = if style == Grid { 1 } else { 17 };
                p.s.fill(R(x, y, w - 2 * x, 1), 0, t.edge);
            }
            let center = y + if style == Grid { 20 } else { 23 };
            let icon = if style == Grid { 16 } else { 20 };
            p.s.brand(R(18, center - icon / 2, icon, icon), id, self.cfg.light);
            let refresh = Action::Refresh(provider);
            let expanded = can && self.refreshes.showing(refresh);
            if can {
                let width = if expanded { 112 } else { 30 };
                self.refresh_button(
                    p,
                    R(w - 13 - width, center - 15, width, 30),
                    refresh,
                    expanded.then_some(crate::tr!(cfg_refresh)),
                    self.refreshing,
                );
            }
            let rows = snapshot.map(Ui::ordered).unwrap_or_default();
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
                } else {
                    t.quota_ink(q.percent, brand)
                };
                let label = if self.cfg.private_view() {
                    std::borrow::Cow::Borrowed(crate::tr!(insight_private_window))
                } else {
                    short_label(&q.label)
                };
                let area = style.row_area(y, j, g.count);
                let mut hit = area;
                let bell = !self.cfg.reset_alerts;
                let button = if style == Pairs {
                    R(area.0 + area.2 - 32, area.1 + 3, 24, 24)
                } else {
                    R(w - 37, area.1, 24, 24)
                };
                if bell {
                    hit.2 = button.0 - hit.0;
                }
                let trend = snapshot
                    .filter(|_| active && self.cfg.quota_forecast)
                    .and_then(|s| self.insights.trend(s, q, p.now));
                let mut focused = false;
                if let Some(trend) = trend {
                    let action = Action::Insight(Command::Evidence(trend.token));
                    p.target(hit, action);
                    focused = p.hover == Some(action);
                    if focused {
                        hint = Some(RowHint::Projection(trend, color));
                    }
                }
                let base = if style == Pairs { t.surface } else { t.bg };
                if focused || style == Pairs {
                    let background = if focused {
                        blend(base, color, if self.cfg.light { 0.075 } else { 0.10 })
                    } else {
                        base
                    };
                    p.s.fill(area, if style == Pairs { 10 } else { 7 }, background);
                }
                let item = Row {
                    bell,
                    previous: trend.map(|v| v.previous),
                    label: &label,
                    end,
                    value: if active {
                        t.quota_text(q, p.now)
                    } else {
                        q.display_value(p.now)
                    },
                    pct: q.percent,
                    color,
                    active,
                    soon: active && q.reset_soon(p.now),
                };
                let row_w = w - if bell { 25 } else { 0 };
                match style {
                    Pairs => item.tile(p, area),
                    Slate => item.long(p, row_w, area.1),
                    _ => item.inline(p, row_w, area.1, style),
                }
                if bell
                    && let Some(s) = snapshot
                    && let Some(token) =
                        trend.map(|v| v.token).or_else(|| State::token(s, q, p.now))
                {
                    let armed = self.insights.armed(s, q);
                    if Self::reset_bell(p, token, armed, button) {
                        hint = Some(RowHint::Reminder(if armed {
                            crate::tr!(insight_armed)
                        } else {
                            crate::tr!(insight_notify_once)
                        }));
                    }
                }
            }

            let x = 18 + icon + 9;
            let right = if expanded {
                // Leave the short-lived refresh result and its click area intact.
                w - 13 - 112
            } else if let Some(hint) = hint {
                let end = w - if can { 49 } else { 19 };
                hint.draw(p, end, center, end - x - 105)
            } else {
                let note = match snapshot {
                    Some(s) if !fresh && s.profile.is_none() => crate::tr!(quota_stale).into(),
                    Some(s) => Self::reading_age(s, p.now),
                    None if can => crate::tr!(quota_request).into(),
                    None if id == "claude" => crate::tr!(quota_waiting).into(),
                    None => crate::tr!(quota_no_data).into(),
                };
                let note_end = w - if can { 49 } else { 19 };
                let width = (p.s.text_width(&note, 12, 500) + 2).min(if can { 130 } else { 160 });
                p.s.right(
                    R(note_end - width, center - 12, width, 24),
                    &note,
                    12,
                    500,
                    if snapshot.is_some() && !fresh {
                        t.warning
                    } else {
                        t.dim
                    },
                );
                note_end - width
            };
            self.profile_heading(p, R(x, center - 13, right - x - 8, 26), name, snapshot);
            y += g.height(style);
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

    fn reset_bell(p: &mut Paint, token: Token, armed: bool, button: R) -> bool {
        let action = Action::Insight(Command::Bell(token));
        p.target(button, action);
        if armed || p.hover == Some(action) {
            p.s.fill(button.inset(1), 7, if armed { p.t.ink } else { p.t.raised });
        }
        p.s.mark(
            button.inset(5),
            Mark::Bell,
            if armed { p.t.bg } else { p.t.dim },
        );
        p.hover == Some(action)
    }
}
impl Row<'_> {
    fn reset_time(&self, p: &mut Paint, mut area: R, right: bool) {
        let mut size = 12;
        if self.soon {
            // Keep the clock next to the reset even for a short countdown.
            area.2 -= 16;
            size = fitted_size(p.s, &self.end, area.2, size, 500);
            let offset = if right {
                (area.2 - p.s.text_width(&self.end, size, 500) - 2).max(0)
            } else {
                0
            };
            p.s.mark(
                R(area.0 + offset, area.1 + (area.3 - 13) / 2, 13, 13),
                Mark::Clock,
                p.t.accent,
            );
            area.0 += 16;
        }
        if right {
            p.s.right(area, &self.end, size, 500, p.t.dim);
        } else {
            p.s.left(area, &self.end, size, 500, p.t.dim);
        }
    }

    fn value_ink(&self, t: Theme) -> Color {
        if !self.active {
            t.dim
        } else if t.levels.is_some() {
            self.color
        } else {
            t.ink
        }
    }

    fn meter(&self, p: &mut Paint, r: R, segments: bool) {
        let Some(pct) = self.pct else { return };
        let R(x, y, width, height) = r;
        let fill = if pct == 0. {
            0
        } else {
            (pct * width as f64 / 100.).round().clamp(2., width as f64) as i32
        };
        // Keep the solid fill at the actual balance. A thinner, muted trace
        // marks the part spent since the first sample, never a future value.
        let previous = self
            .previous
            .map_or(fill, |v| (v * width as f64 / 100.).round() as i32)
            .clamp(fill, width);
        let count = if segments { 20 } else { 1 };
        let rad = if segments { 1 } else { height };
        let empty = p.t.track_ink(p.t.raised, self.color);
        let gap = if width >= count * 4 { 2 } else { 1 };
        let trace = blend(empty, self.color, 0.57);
        for i in 0..count {
            let l = i * (width + gap) / count;
            let w = (i + 1) * (width + gap) / count - gap - l;
            p.s.fill(R(x + l, y, w, height), rad, empty);
            if fill > l {
                p.s.fill(R(x + l, y, (fill - l).min(w), height), rad, self.color);
            }
            let start = l.max(fill);
            let end = previous.min(l + w);
            if start < end {
                let h = (height / 2).max(2);
                p.s.fill(R(x + start, y + (height - h) / 2, end - start, h), 1, trace);
            }
        }
        if previous > fill {
            p.s.fill(R(x + previous - 1, y, 1, height), 0, self.color);
        }
    }
    fn inline(&self, p: &mut Paint, w: i32, y: i32, style: QuotaStyle) {
        let t = p.t;
        let grid = style == Grid;
        let h = if grid { 24 } else { 26 };
        let ink = self.value_ink(t);
        let size = fitted_size(p.s, self.label, 113, if grid { 12 } else { 13 }, 550);
        p.s.left(R(18, y, 113, h), self.label, size, 550, t.muted);
        let x = if style == Paper { 196 } else { 135 };
        let width = if style == Paper {
            w - x - 116
        } else {
            w - x - 165
        };
        if self.pct.is_some() {
            let thick = if grid { 10 } else { 8 };
            self.meter(p, R(x, y + (h - thick) / 2, width, thick), grid);
        }
        let number = if self.pct.is_some() { 55 } else { width + 55 };
        let right = w - 110;
        let value = R(right - number, y, number, h);
        let time = R(w - 108, y, 90, h);
        if style == Paper && self.pct.is_some() {
            self.reset_time(p, R(w - 107, y, 89, h), true);
            p.s.right(R(130, y, 54, h), &self.value, 14, 700, ink);
        } else {
            p.s.right(value, &self.value, if grid { 13 } else { 14 }, 700, ink);
            self.reset_time(p, time, true);
        }
    }
    fn long(&self, p: &mut Paint, w: i32, y: i32) {
        let t = p.t;
        let margin = 18;
        let label = self.label;
        let n = (p.s.text_width(label, 13, 550) + 5).min(140);
        let right = if self.pct.is_some() { 55 } else { 114 };
        p.s.left(R(margin, y, n, 21), label, 13, 550, t.muted);
        self.reset_time(
            p,
            R(margin + n + 4, y, w - n - margin * 2 - right - 4, 21),
            false,
        );
        p.s.right(
            R(w - margin - right, y, right, 21),
            &self.value,
            14,
            700,
            self.value_ink(t),
        );
        self.meter(p, R(margin, y + 26, w - margin * 2, 5), false);
    }
    fn tile(&self, p: &mut Paint, R(left, y, span, _): R) {
        let t = p.t;
        let x = left + 12;
        let ink = self.value_ink(t);
        p.s.left(
            R(x, y + 5, span - if self.bell { 48 } else { 24 }, 20),
            self.label,
            12,
            550,
            t.muted,
        );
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
            self.reset_time(p, R(left + span - 104, y + 25, 92, 25), true);
        }
        self.meter(p, R(x, y + 55, span - 24, 5), false);
    }
}
