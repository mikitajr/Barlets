use super::*;
use crate::quota::countdown;
use chrono::{DateTime, Local};

fn local(t: i64, with_date: bool) -> String {
    DateTime::from_timestamp(t, 0)
        .map(|d| {
            d.with_timezone(&Local)
                .format(if with_date { "%d.%m в %H:%M" } else { "%H:%M" })
                .to_string()
        })
        .unwrap_or_default()
}
fn deadline(q: &Quota, now: i64) -> String {
    match q.reset {
        Some(t) if t > now => format!("Через {}  ·  {}", countdown(t - now), local(t, true)),
        Some(_) => "Сброс прошёл · обновите данные".into(),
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
            R(18, 66, if next { 311 } else { 356 }, 42),
            &visible,
            Action::Provider(*providers.get(pos).unwrap_or(&0)),
        );
        if next {
            p.glyph(
                R(334, 67, 40, 40),
                Action::Provider(providers[(offset + 3) % providers.len()]),
                '\u{e712}',
                18,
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
            if let Some(q) = s.rows.get(start) {
                primary(p, q, s.fresh(p.now));
            }
            if let Some(q) = s.rows.get(start + 1) {
                secondary(p, q, s.fresh(p.now));
            } else {
                p.s.fill(R(18, 276, 356, 80), 15, t.surface);
                p.s.icon(R(32, 295, 36, 38), '\u{e946}', 21, t.lilac);
                p.s.left(
                    R(77, 290, 285, 23),
                    "Показан весь доступный лимит",
                    14,
                    600,
                    t.ink,
                );
                p.s.left(
                    R(77, 314, 285, 23),
                    "Других периодов в ответе нет",
                    13,
                    400,
                    t.muted,
                );
            }
        } else {
            p.s.fill(R(18, 122, 356, 235), 18, t.surface);
            p.s.fill(R(164, 142, 64, 64), 32, blend(t.surface, t.lilac, 0.2));
            p.s.sparkle(193, 175, 21, t.lilac);
            p.s.sparkle(209, 161, 9, t.lime);
            p.s.center(
                R(24, 216, 344, 30),
                &format!("Лимиты {}", title(&self.cfg.preferred)),
                20,
                650,
                t.ink,
            );
            let lines = if has_cli {
                [
                    "Запросите данные у локального клиента.",
                    "Он может обратиться к сервису.",
                    "В фоне клиент не останется.",
                ]
            } else {
                [
                    "Данные ещё не поступали.",
                    "Для этого источника нужен импорт",
                    "через barlets-feed.",
                ]
            };
            for (i, s) in lines.iter().enumerate() {
                p.s.center(R(22, 256 + i as i32 * 22, 348, 22), s, 14, 400, t.muted);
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
        let width = if pages > 1 {
            140
        } else if has_cli {
            210
        } else {
            356
        };
        p.s.left(R(22, 374, width, 32), &hint, 13, 500, t.muted);
        if pages > 1 {
            let r = R(167, 371, 66, 36);
            p.button(r, Action::More, t.raised, 12);
            p.s.center(
                r,
                &format!("{} / {}  ›", self.group % pages + 1, pages),
                13,
                600,
                t.ink,
            );
        }
        if has_cli {
            let r = R(244, 370, 130, 38);
            if !self.refreshing {
                p.button(r, Action::Refresh, t.lime, 13)
            } else {
                p.s.fill(r, 13, t.raised)
            }
            let fg = if self.refreshing { t.ink } else { t.contrast };
            p.s.icon(R(254, 370, 26, 38), '\u{e72c}', 15, fg);
            p.s.left(
                R(283, 370, 90, 38),
                if self.refreshing {
                    "Запрос…"
                } else {
                    "Обновить"
                },
                14,
                650,
                fg,
            );
        }
    }
}
fn primary(p: &mut Paint, q: &Quota, fresh: bool) {
    let t = p.t;
    let valid = fresh && q.reset.is_none_or(|t| t > p.now);
    let tone = if !valid {
        t.surface
    } else if q.percent.is_some_and(|x| x <= 15.) {
        PEACH
    } else {
        LILAC
    };
    let fg = if valid { TEXT } else { t.muted };
    let accent = if valid { 0x5d359f } else { t.dim };
    p.s.fill(R(18, 121, 356, 143), 18, tone);
    let caption = if fresh {
        q.label.clone()
    } else {
        format!("{} · старый снимок", q.label)
    };
    p.s.left(R(37, 133, 202, 25), &caption, 16, 650, fg);
    let value = q.value(p.now);
    let large = value.chars().count() <= 6;
    let size = if large { 42 } else { 26 };
    p.s.left(
        R(35, 158, if large { 198 } else { 210 }, 53),
        &value,
        size,
        700,
        fg,
    );
    if value.contains('%') && value.len() <= 4 {
        let x = match value.len() {
            2 => 103,
            3 => 128,
            _ => 152,
        };
        p.s.left(R(x, 177, 94, 25), "осталось", 14, 550, fg);
    }
    if q.percent.is_some() {
        p.s.ring(
            R(259, 138, 98, 98),
            10,
            if valid {
                q.percent.unwrap_or_default() as f32 / 100.
            } else {
                0.
            },
            blend(tone, fg, 0.14),
            fg,
        );
        p.s.sparkle(305, 189, 25, fg);
        p.s.sparkle(323, 172, 10, accent);
    } else {
        p.s.sparkle(308, 183, 42, fg);
        p.s.sparkle(333, 157, 14, accent);
    }
    p.s.icon(R(36, 222, 17, 26), '\u{e917}', 14, fg);
    p.s.left(R(61, 222, 298, 26), &deadline(q, p.now), 13, 500, fg);
}
fn secondary(p: &mut Paint, q: &Quota, fresh: bool) {
    let t = p.t;
    let valid = fresh && q.reset.is_none_or(|t| t > p.now);
    let c = if !valid {
        t.muted
    } else if q.percent.is_some_and(|v| v <= 15.) {
        t.peach
    } else {
        t.lime
    };
    p.s.fill(R(18, 276, 356, 84), 16, t.surface);
    p.s.left(R(36, 284, 190, 25), &q.label, 16, 600, t.ink);
    p.s.right(R(220, 283, 136, 26), &q.value(p.now), 18, 700, c);
    if let Some(v) = q.percent {
        for j in 0..32 {
            let rect = R(37 + j * 10, 316, 7, 9);
            p.s.fill(rect, 3, t.raised);
            if valid {
                let width = ((v * 32. / 100. - j as f64).clamp(0., 1.) * 7.).round() as i32;
                if width > 0 {
                    p.s.fill(R(rect.0, rect.1, width, rect.3), 3, c);
                }
            }
        }
    }
    p.s.left(R(37, 328, 320, 24), &deadline(q, p.now), 13, 400, t.muted);
}
