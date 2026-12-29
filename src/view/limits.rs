use super::*;
use crate::quota::countdown;
use chrono::{DateTime, Local};

fn local(t: i64, date: bool) -> String {
    DateTime::from_timestamp(t, 0)
        .map(|d| {
            d.with_timezone(&Local)
                .format(if date { "%d.%m, %H:%M" } else { "%H:%M" })
                .to_string()
        })
        .unwrap_or_default()
}
fn deadline(q: &Quota, now: i64) -> String {
    match q.reset {
        Some(t) if t > now => format!(
            "Сброс через {}   ·   {}",
            countdown(t - now),
            local(t, true)
        ),
        Some(_) => "Период завершён, обновите данные".into(),
        None if q.amount.is_some() => "По данным сервиса".into(),
        None => "Время сброса неизвестно".into(),
    }
}
impl Ui {
    fn tabs(&self, p: &mut Paint) {
        let providers = self.providers();
        let pos = providers
            .iter()
            .position(|&i| CLIENTS[i].0 == self.cfg.preferred)
            .unwrap_or_default();
        let offset = if providers.len() > 3 { pos / 3 * 3 } else { 0 };
        let visible: Vec<_> = providers
            .iter()
            .skip(offset)
            .take(3)
            .map(|&i| (CLIENTS[i].1, Action::Provider(i)))
            .collect();
        let next = providers.len() > 3;
        p.segment(
            R(16, 54, if next { 284 } else { 324 }, 36),
            &visible,
            Action::Provider(*providers.get(pos).unwrap_or(&0)),
        );
        if next {
            p.glyph(
                R(304, 54, 36, 36),
                Action::Provider(providers[(offset + 3) % providers.len()]),
                '\u{e712}',
                16,
            );
        }
    }
    pub(super) fn limits(&self, p: &mut Paint) {
        let t = p.t;
        p.header(Page::Limits, "Лимиты AI");
        self.tabs(p);
        let snap = self.selected();
        let has_cli = matches!(self.cfg.preferred.as_str(), "codex" | "antigravity");
        let mut pages = 0;
        if let Some(s) = snap {
            pages = s.rows.len().div_ceil(2);
            let start = (self.group % pages.max(1)) * 2;
            for (i, q) in s.rows.iter().skip(start).take(2).enumerate() {
                let y = 103 + i as i32 * 92;
                let active = s.fresh(p.now) && q.reset.is_none_or(|t| t > p.now);
                let c = if !active {
                    t.dim
                } else if q.percent.is_some_and(|v| v <= 10.) {
                    t.warning
                } else {
                    t.accent
                };
                let value = q.value(p.now);
                let width = if value.len() > 6 { 146 } else { 93 };
                p.s.left(R(20, y, 310 - width, 27), &q.label, 14, 600, t.ink);
                p.s.right(
                    R(336 - width, y, width, 27),
                    &value,
                    if width > 100 { 15 } else { 19 },
                    600,
                    if active { t.ink } else { t.dim },
                );
                if let Some(v) = q.percent {
                    p.s.fill(R(20, y + 35, 316, 5), 3, t.raised);
                    p.s.fill(R(20, y + 35, (v * 3.16).round() as i32, 5), 3, c);
                }
                p.s.left(
                    R(20, y + 48, 317, 21),
                    &deadline(q, p.now),
                    12,
                    400,
                    t.muted,
                );
            }
        } else {
            p.s.left(
                R(20, 103, 309, 27),
                &format!("Лимиты {}", title(&self.cfg.preferred)),
                16,
                600,
                t.ink,
            );
            let lines = if has_cli {
                [
                    "Запросите данные у локального клиента.",
                    "Он может обратиться к сервису.",
                ]
            } else {
                [
                    "Ожидаем данные от клиента.",
                    "Подключите импорт через barlets-feed.",
                ]
            };
            for (i, s) in lines.iter().enumerate() {
                p.s.left(R(20, 135 + i as i32 * 20, 317, 22), s, 13, 400, t.muted);
            }
        }
        let hint = if !self.status.is_empty() {
            self.status.clone()
        } else if self.demo {
            "Пример данных".to_string()
        } else if let Some(s) = snap {
            if s.fresh(p.now) {
                format!("Обновлено в {}", local(s.captured, false))
            } else {
                format!("Снимок от {}", local(s.captured, true))
            }
        } else {
            "Нет снимка".into()
        };
        let top = self.size(Some(Page::Limits)).1 - 65;
        p.s.fill(R(1, top, W - 2, 1), 0, t.edge);
        p.s.left(
            R(20, top + 15, if pages > 1 { 146 } else { 193 }, 32),
            &hint,
            12,
            400,
            t.dim,
        );
        if pages > 1 {
            let r = R(167, top + 15, 56, 32);
            p.button(r, Action::More, t.surface, 6);
            p.s.center(
                r,
                &format!("{} / {}  ›", self.group % pages + 1, pages),
                13,
                500,
                t.ink,
            );
        }
        if has_cli {
            let r = R(230, top + 15, 108, 32);
            if !self.refreshing {
                p.button(r, Action::Refresh, t.raised, 6)
            } else {
                p.s.fill(r, 6, t.surface)
            }
            p.s.icon(R(236, r.1, 24, 32), '\u{e72c}', 13, t.ink);
            p.s.left(
                R(264, r.1, 71, 32),
                if self.refreshing {
                    "Запрос…"
                } else {
                    "Обновить"
                },
                13,
                500,
                t.ink,
            );
        }
    }
}
