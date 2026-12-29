use super::*;
use crate::speed::{Failure, Phase, Reading};
use chrono::{DateTime, Local};

pub(super) fn rate(v: f64) -> String {
    if v >= 100. {
        format!("{v:.0}")
    } else if v >= 1. {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}
fn time(reading: Reading) -> String {
    DateTime::from_timestamp(reading.finished, 0)
        .map(|t| t.with_timezone(&Local).format("%d.%m · %H:%M").to_string())
        .unwrap_or_default()
}
pub(super) fn meter(p: &mut Paint, r: R, ink: Color) {
    let cx = (r.0 + r.2 / 2) as f32;
    let cy = (r.1 + r.3 / 2 + 2) as f32;
    let radius = r.2 as f32 * 0.41;
    let coords = |i: f32, n: f32| {
        let a = std::f32::consts::PI * (0.78 + 1.44 * i);
        (cx + radius * n * a.cos(), cy + radius * n * a.sin())
    };
    let arc: [(f32, f32); 31] = std::array::from_fn(|i| coords(i as f32 / 30., 1.));
    p.s.line(&arc, 1.7, ink);
    p.s.line(&[(cx, cy), coords(0.7, 0.68)], 1.9, ink);
    p.s.fill(R(cx as i32 - 2, cy as i32 - 2, 4, 4), 2, ink);
}
impl Ui {
    pub(super) fn speed_width(&self) -> i32 {
        if self.speed.running.is_some() || self.cfg.show_rates && !self.speed.history.is_empty() {
            80
        } else {
            36
        }
    }
    pub(super) fn speed_strip(&self, p: &mut Paint) {
        let t = p.t;
        let width = self.speed_width();
        p.bare(R(0, 0, width, 40), Action::Open(Page::Speed));
        meter(
            p,
            R(7, 9, 22, 22),
            if self.speed.running.is_some() {
                t.accent
            } else {
                t.ink
            },
        );
        if let Some((_, pct)) = self.speed.running {
            p.s.center(R(33, 8, 47, 24), &format!("{pct}%"), 13, 600, t.accent);
        } else if self.cfg.show_rates
            && let Some(last) = self.speed.history.first()
        {
            for (i, val) in [last.report.down_mbps, last.report.up_mbps]
                .into_iter()
                .enumerate()
            {
                let y = 3 + 16 * i as i32;
                let ink = if i == 0 { t.ink } else { t.muted };
                let value = if val >= 10000. {
                    format!("{:.1}G", val / 1000.)
                } else {
                    rate(val)
                };
                p.s.icon(
                    R(31, y, 12, 17),
                    if i == 0 { '\u{e74b}' } else { '\u{e74a}' },
                    10,
                    ink,
                );
                p.s.left(R(45, y, 35, 17), &value, 11, 600, ink);
            }
        }
    }
    pub(super) fn speed_card(&self, p: &mut Paint) {
        let t = p.t;
        let state = &self.speed;
        let current = state.history.first().copied();
        let data = current.map(|r| r.report);
        let date = current.map(time);
        let busy = state.running.is_some();
        p.header("Скорость сети");
        p.rule(18, 50, W - 36);
        p.s.fill(R(175, 88, 1, 86), 0, t.edge);
        p.rule(18, 189, W - 36);
        p.s.left(R(18, 60, 158, 20), "Последний замер", 12, 500, t.muted);
        p.s.right(
            R(190, 60, 148, 20),
            date.as_deref().unwrap_or("Нет данных"),
            12,
            500,
            t.dim,
        );
        for (i, (label, reading, color)) in [
            ("Загрузка", data.map(|d| d.down_mbps), t.accent),
            ("Отдача", data.map(|d| d.up_mbps), t.warning),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 18 + 174 * i as i32;
            p.s.icon(
                R(x, 86, 16, 20),
                if i == 0 { '\u{e74b}' } else { '\u{e74a}' },
                13,
                color,
            );
            p.s.left(R(x + 21, 86, 118, 20), label, 13, 600, t.ink);
            let value = reading.map(rate).unwrap_or_else(|| "—".into());
            let sz = if value.len() > 5 { 20 } else { 28 };
            p.s.left(R(x, 106, 100, 34), &value, sz, 650, color);
            let dx = (p.s.text_width(&value, sz, 650) + 7).min(98);
            p.s.left(R(x + dx, 112, 54, 30), "Мбит/с", 11, 500, t.dim);
        }
        let latency = |n: Option<f64>| {
            n.map(|v| format!("{v:.1} мс"))
                .unwrap_or_else(|| "—".into())
        };
        p.s.left(
            R(18, 149, 150, 22),
            &format!("Пинг  {}", latency(data.map(|v| v.latency_ms))),
            12,
            500,
            t.muted,
        );
        p.s.left(
            R(192, 149, 146, 22),
            &format!("Джиттер  {}", latency(data.map(|v| v.jitter_ms))),
            12,
            500,
            t.muted,
        );
        p.s.left(R(18, 200, 112, 21), "Cloudflare", 13, 600, t.ink);
        p.s.right(
            R(138, 200, 199, 21),
            if self.cfg.extended {
                "Расширенный · до 40 МБ"
            } else {
                "Быстрый · до 12 МБ"
            },
            12,
            500,
            t.muted,
        );
        let caption = if let Some((step, pct)) = state.running {
            let part = match step {
                Phase::Latency => "Задержка",
                Phase::Download => "Загрузка",
                Phase::Upload => "Отдача",
            };
            format!("{part} · {pct}%")
        } else if let Some(problem) = state.error {
            match problem {
                Failure::Cancelled => "Замер отменён",
                Failure::Unavailable => "Нет ответа от Cloudflare",
                Failure::TimedOut => "Истекло время ожидания",
                Failure::Limit => "Сервис ограничил запросы",
                Failure::Invalid => "Получен неполный ответ",
            }
            .to_owned()
        } else if self.demo {
            "Пример · без сетевых запросов".to_owned()
        } else {
            "При запуске Cloudflare увидит ваш IP".to_owned()
        };
        p.s.left(
            R(18, 222, 320, 23),
            &caption,
            12,
            500,
            if state.error.is_some() {
                t.warning
            } else {
                t.muted
            },
        );
        let r = R(15, 255, 326, 38);
        if busy {
            p.button(r, Action::StopSpeed, t.raised, 19);
            p.s.center(r, "Отменить замер", 14, 600, t.ink);
            p.s.fill(
                R(20, 290, 316 * state.running.unwrap().1 as i32 / 100, 3),
                2,
                t.accent,
            );
        } else {
            p.button(r, Action::RunSpeed, t.accent, 19);
            p.s.center(r, "Начать замер", 14, 600, t.contrast);
        }
        let link = R(15, 301, 326, 30);
        p.bare(link, Action::SpeedSite);
        p.s.center(link, "Открыть speed.cloudflare.com  ↗", 12, 600, t.muted);
        if state.history.len() > 1 {
            p.rule(18, 336, W - 36);
            p.s.left(R(18, 342, 216, 22), "Предыдущие замеры", 13, 600, t.ink);
            p.s.right(R(196, 342, 141, 22), "↓ / ↑  Мбит/с", 12, 500, t.muted);
            let max = state
                .history
                .iter()
                .take(5)
                .map(|r| r.report.down_mbps.max(r.report.up_mbps))
                .fold(1_f64, f64::max);
            for (i, item) in state.history.iter().skip(1).take(4).enumerate() {
                let y = 368 + 24 * i as i32;
                p.s.left(R(18, y, 125, 21), &time(*item), 12, 500, t.muted);
                for (j, (value, ink)) in [
                    (item.report.down_mbps, t.accent),
                    (item.report.up_mbps, t.warning),
                ]
                .into_iter()
                .enumerate()
                {
                    let top = y + 5 + j as i32 * 7;
                    p.s.fill(R(140, top, 82, 4), 2, t.raised);
                    if value > 0. {
                        p.s.fill(
                            R(
                                140,
                                top,
                                ((value / max * 82.).round() as i32).clamp(2, 82),
                                4,
                            ),
                            2,
                            ink,
                        );
                    }
                    p.s.right(
                        R(225 + j as i32 * 58, y, 54, 21),
                        &rate(value),
                        13,
                        650,
                        t.ink,
                    );
                }
            }
        }
    }
}
