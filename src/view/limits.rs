use super::*;
use crate::model::QuotaStyle;
mod looks;
use crate::quota::countdown;
use chrono::{DateTime, Local};

fn local(t: i64) -> String {
    DateTime::from_timestamp(t, 0)
        .map(|d| d.with_timezone(&Local).format("%d.%m, %H:%M").to_string())
        .unwrap_or_default()
}
fn deadline(q: &Quota, now: i64, clock: bool) -> String {
    match q.reset {
        Some(t) if t > now && clock => local(t),
        Some(t) if t > now => format!("через {}", countdown(t - now)),
        Some(_) => "сброс прошёл".into(),
        None if q.amount.is_some() => String::new(),
        None => "срок неизвестен".into(),
    }
}
const HEAD: i32 = 44;
const PROVIDER: i32 = 39;
const ROW: i32 = 39;
const FOOT: i32 = 8;
#[derive(Clone, Copy)]
struct Group {
    provider: usize,
    start: usize,
    count: usize,
}
impl QuotaStyle {
    fn header(self) -> i32 {
        match self {
            Self::Standard => HEAD,
            Self::Grid => 46,
            _ => 50,
        }
    }
    fn height(self, n: usize) -> i32 {
        match self {
            Self::Standard => PROVIDER + ROW * n as i32,
            Self::Ink => 53 + 27 * n as i32,
            Self::Slate => 46 + 41 * n as i32,
            Self::Grid => 42 + 25 * n as i32,
            Self::Pairs => 45 + 77 * n.div_ceil(2) as i32,
            Self::Paper => 53 + 28 * n as i32,
        }
    }
    pub(super) fn width(self) -> i32 {
        match self {
            Self::Standard => W,
            Self::Slate => 358,
            Self::Grid => 380,
            _ => 390,
        }
    }
}
impl Ui {
    // One page normally fits every installed provider. Only paginate on small displays
    // or when a provider reports many independent model pools.
    fn pages(&self) -> Vec<Vec<Group>> {
        let mut pages = vec![Vec::new()];
        let limit = if self.max_height < 220 {
            670
        } else {
            self.max_height.min(1200)
        };
        let style = self.cfg.quota_style;
        let body = limit - style.header() - FOOT - 32;
        let mut used = 0;
        for i in self.providers() {
            let n = self.snapshot(i).map_or(0, |s| s.rows.len());
            let mut start = 0;
            loop {
                let remain = n - start;
                let need = style.height(remain);
                if used > 0 && need + used > body {
                    pages.push(Vec::new());
                    used = 0;
                }
                let mut count = remain;
                while count > 1 && style.height(count) > body {
                    count -= 1;
                }
                let g = Group {
                    provider: i,
                    start,
                    count,
                };
                pages.last_mut().unwrap().push(g);
                used += style.height(g.count);
                start += count;
                if start == n {
                    break;
                }
            }
        }
        pages
    }
    pub(super) fn limit_height(&self) -> i32 {
        let pages = self.pages();
        if pages[0].is_empty() {
            return 118;
        }
        self.cfg.quota_style.header()
            + FOOT
            + pages[self.group % pages.len()]
                .iter()
                .map(|g| self.cfg.quota_style.height(g.count))
                .sum::<i32>()
            + if pages.len() > 1 || !self.status.is_empty() || self.demo {
                32
            } else {
                0
            }
    }
    pub(super) fn limits(&self, p: &mut Paint) {
        let t = p.t;
        let pages = self.pages();
        let index = self.group % pages.len();
        if self.cfg.quota_style != QuotaStyle::Standard {
            self.styled_limits(p, &pages[index], index, pages.len());
            return;
        }
        p.s.left(R(16, 6, 129, 32), "Лимиты AI", 16, 650, t.ink);
        p.bare(R(140, 7, 111, 30), Action::Clock);
        p.s.icon(R(142, 7, 21, 30), '\u{e917}', 12, t.muted);
        p.s.left(
            R(166, 7, 84, 30),
            if self.cfg.clock {
                "Время сброса"
            } else {
                "До сброса"
            },
            12,
            500,
            t.muted,
        );
        // Keep the glyph visible but disable it while an on-demand update is in progress.
        let buttons = R(252, 7, 30, 30);
        if self.refreshing {
            p.s.icon(buttons, '\u{e823}', 14, t.dim)
        } else {
            p.glyph(buttons, Action::Refresh(usize::MAX), '\u{e72c}', 14);
        }
        p.glyph(
            R(284, 7, 30, 30),
            Action::Open(Page::Settings),
            '\u{e713}',
            15,
        );
        p.glyph(R(316, 7, 30, 30), Action::Close, '\u{e8bb}', 12);
        if pages[0].is_empty() {
            p.s.left(R(16, 49, 324, 24), "Клиенты AI не найдены", 14, 600, t.ink);
            p.s.left(
                R(16, 74, 324, 26),
                "Установите клиент или подключите barlets-feed",
                12,
                500,
                t.muted,
            );
            return;
        }
        let mut y = HEAD;
        for &g in &pages[index] {
            let i = g.provider;
            let (id, provider) = CLIENTS[i];
            let snap = self.snapshot(i);
            let fresh = snap.is_some_and(|s| s.fresh(p.now));
            let age = snap.map(|s| p.now.saturating_sub(s.captured).max(0) / 60);
            let refreshable = self.commands.get(i) == Some(&true);
            let note = match age {
                Some(_) if !fresh => "Устарело".into(),
                Some(0) => "Сейчас".into(),
                Some(m) => format!("{m} мин назад"),
                None if refreshable => "Запросить".into(),
                None if id == "claude" => "Ждём statusLine".into(),
                None => "Нет данных".into(),
            };
            p.s.fill(R(14, y, 328, 1), 0, t.edge);
            p.s.brand(R(16, y + 10, 16, 16), id, self.cfg.light);
            p.s.left(R(41, y + 3, 151, 30), provider, 14, 650, t.ink);
            let w = if refreshable { 117 } else { 148 };
            p.s.right(
                R(190, y + 4, w, 28),
                &note,
                12,
                500,
                if age.is_some() && !fresh {
                    t.warning
                } else {
                    t.dim
                },
            );
            if refreshable && !self.refreshing {
                p.glyph(R(309, y + 3, 31, 29), Action::Refresh(i), '\u{e72c}', 12);
            }
            let rows = self.ordered(i);
            for (j, &q) in rows.iter().skip(g.start).take(g.count).enumerate() {
                let top = y + 32 + ROW * j as i32;
                let active = fresh && q.reset.is_none_or(|t| t > p.now);
                let value = q.value(p.now);
                let width = if value.len() > 6 { 112 } else { 50 };
                let label = caption(&q.label);
                let end = deadline(q, p.now, self.cfg.clock);
                let name = (p.s.text_width(label, 12, 600) + 6)
                    .min(151)
                    .min(310 - width);
                p.s.left(R(17, top, name, 19), label, 12, 600, t.muted);
                if !end.is_empty() {
                    let r = R(17 + name, top, 318 - name - width, 19);
                    p.s.left(r, &format!("·  {end}"), 12, 450, t.dim);
                }
                p.s.right(
                    R(338 - width, top - 1, width, 20),
                    &value,
                    13,
                    650,
                    if active { t.ink } else { t.dim },
                );
                if let Some(percent) = q.percent {
                    let ink = if !active {
                        t.dim
                    } else if percent < 10. {
                        t.warning
                    } else if percent < 25. {
                        if self.cfg.light { 0xbd7900 } else { 0xf6b936 }
                    } else if self.cfg.light {
                        0x008563
                    } else {
                        0x29c38c
                    };
                    p.s.fill(R(17, top + 24, 321, 4), 2, t.raised);
                    if percent > 0. {
                        p.s.fill(
                            R(17, top + 24, (percent * 3.21).round().max(1.) as i32, 4),
                            2,
                            ink,
                        );
                    }
                }
            }
            y += self.cfg.quota_style.height(g.count);
        }
        if self.demo || !self.status.is_empty() {
            p.s.left(
                R(17, y, 231, 28),
                if self.status.is_empty() {
                    "Пример данных"
                } else {
                    &self.status
                },
                12,
                500,
                t.dim,
            );
        }
        if pages.len() > 1 {
            let r = R(255, y, 84, 28);
            p.button(r, Action::More, t.raised, 5);
            p.s.center(
                r,
                &format!("{} / {}  ›", index + 1, pages.len()),
                12,
                600,
                t.ink,
            );
        }
    }
}
