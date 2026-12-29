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
        .map(|t| t.with_timezone(&Local).format("%d.%m   %H:%M").to_string())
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
fn compact(v: f64) -> String {
    if v >= 999_500. {
        "1T".into()
    } else if v >= 9999.5 {
        if v >= 99_950. {
            format!("{:.0}G", v / 1000.)
        } else {
            format!("{:.1}G", v / 1000.)
        }
    } else if v < 0.005 {
        "<0.01".into()
    } else {
        rate(v)
    }
}

fn tones(light: bool) -> [Color; 2] {
    if light {
        [0x117760, 0x6451b3]
    } else {
        [0x69e1bd, 0xb5a2ff]
    }
}
fn arrow(p: &mut Paint, x: i32, cy: i32, up: bool, color: Color) {
    let cx = x as f32 + 7.;
    let y = cy as f32;
    let d = if up { -1. } else { 1. };
    p.s.line(&[(cx, y - 6. * d), (cx, y + 5.5 * d)], 1.65, color);
    p.s.line(
        &[
            (cx - 4.5, y + 1.5 * d),
            (cx, y + 6. * d),
            (cx + 4.5, y + 1.5 * d),
        ],
        1.65,
        color,
    );
}
fn series(p: &mut Paint, r: R, samples: &[f64], peak: f64, ink: Color, extent: usize) {
    let n = samples.len();
    if n == 0 {
        return;
    }
    let dx = r.2 as f32 / (extent.max(2) - 1) as f32;
    let y = |v: f64| r.1 as f32 + (1. - (v / peak).clamp(0., 1.)) as f32 * r.3 as f32;
    let mut pts = Vec::with_capacity(n * 12);
    pts.push((r.0 as f32, y(samples[0])));
    for (i, pair) in samples.windows(2).enumerate() {
        let a = y(pair[0]);
        let b = y(pair[1]);
        for step in 1..=12 {
            let u = step as f32 / 12.;
            pts.push((
                r.0 as f32 + (i as f32 + u) * dx,
                a + (b - a) * u * u * (3. - 2. * u),
            ));
        }
    }
    if n > 1 {
        p.s.trace(&pts, r.1 + r.3 + 4, ink);
        p.s.line(&pts, 1.8, ink);
    }
    let (x, y) = *pts.last().unwrap();
    let x = x.round() as i32;
    let y = y.round() as i32;
    p.s.fill(R(x - 5, y - 5, 10, 10), 5, blend(p.t.surface, ink, 0.28));
    p.s.fill(R(x - 3, y - 3, 6, 6), 3, ink);
}

// The same two tones as the main graph. No interpolated history for old
// snapshots that contain only the final download and upload numbers.
fn mini_trace(p: &mut Paint, r: R, item: &Reading, colors: [Color; 2]) {
    let peak = item.report.down_mbps.max(item.report.up_mbps);
    for (i, values) in item.trace.0.iter().enumerate() {
        let count = values.iter().take_while(|&&v| v > 0).count();
        if count < 2 {
            let speed = [item.report.down_mbps, item.report.up_mbps][i];
            let y = r.1 + 3 + 7 * i as i32;
            p.s.fill(R(r.0, y, r.2, 3), 2, p.t.raised);
            p.s.fill(
                R(
                    r.0,
                    y,
                    ((speed / peak) * r.2 as f64).round().max(2.) as i32,
                    3,
                ),
                2,
                colors[i],
            );
            continue;
        }
        let mut line = [(0., 0.); 8];
        for (j, v) in values[..count].iter().enumerate() {
            let x = r.0 as f32 + r.2 as f32 * j as f32 / (count - 1) as f32;
            let y = r.1 as f32 + r.3 as f32 * (1. - f32::from(*v) / 255.);
            line[j] = (x, y);
        }
        p.s.line(&line[..count], 1.55, colors[i]);
    }
}
fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Latency => "Подключение",
        Phase::Download => "Загрузка",
        Phase::Upload => "Отдача",
    }
}
impl Ui {
    fn speed_pair(&self) -> Option<[(String, i32); 2]> {
        let r = self.speed.history.first()?.report;
        self.cfg.show_rates.then(|| {
            [r.down_mbps, r.up_mbps].map(|v| {
                let label = compact(v);
                let width = (crate::canvas::label_width(&label, 13, 600) + 4).clamp(22, 51);
                (label, width)
            })
        })
    }
    pub(super) fn speed_width(&self) -> i32 {
        if self.speed.running.is_some() {
            80
        } else if let Some([(_, a), (_, b)]) = self.speed_pair() {
            a + b + 42
        } else {
            36
        }
    }
    pub(super) fn speed_strip(&self, p: &mut Paint) {
        let t = p.t;
        let width = self.speed_width();
        p.bare(R(0, 0, width, 40), Action::Open(Page::Speed));
        if let Some((_, pct)) = self.speed.running {
            meter(p, R(7, 9, 22, 22), t.accent);
            p.s.center(R(33, 8, 47, 24), &format!("{pct}%"), 13, 600, t.accent);
        } else if let Some(pair) = self.speed_pair() {
            let mut x = 3;
            for (i, (value, w)) in pair.into_iter().enumerate() {
                arrow(p, x, 20, i == 1, tones(self.light_bar)[i]);
                p.s.left(R(x + 15, 8, w, 24), &value, 13, 600, t.ink);
                x += 21 + w;
            }
        } else {
            meter(p, R(7, 9, 22, 22), t.ink)
        }
    }
    pub(super) fn speed_height(&self) -> i32 {
        let (skip, step) = self.history_limits(Page::Speed);
        let n = self.speed.history.len().saturating_sub(skip).min(step);
        if n > 0 { 404 + n as i32 * 32 } else { 344 }
    }
    fn history_limits(&self, page: Page) -> (usize, usize) {
        if page == Page::Settings {
            return (0, 5);
        }
        let skip = usize::from(self.speed.running.is_none() && self.speed.error.is_none());
        let count = if self.max_height > 0 {
            ((self.max_height - 404) / 32).clamp(0, 4) as usize
        } else {
            4
        };
        (skip, count)
    }
    pub fn history_pages(&self, page: Page) -> usize {
        let (skip, step) = self.history_limits(page);
        if step == 0 {
            return 0;
        }
        self.speed.history.len().saturating_sub(skip).div_ceil(step)
    }
    pub(super) fn history_range(&self, page: Page) -> std::ops::Range<usize> {
        let (skip, step) = self.history_limits(page);
        let len = self.speed.history.len();
        let start = (skip
            + self
                .speed_page
                .min(self.history_pages(page).saturating_sub(1))
                * step)
            .min(len);
        start..(start + step).min(len)
    }
    pub(super) fn history_table(&self, p: &mut Paint, page: Page, r: R) {
        let t = p.t;
        let prefs = page == Page::Settings;
        let range = self.history_range(page);
        let total = self.speed.history.len();
        let pages = self.history_pages(page);
        let current = self.speed_page.min(pages.saturating_sub(1));
        let R(x, y, width, _) = r;
        let end = x + width;
        p.s.left(
            R(x, y, 124, 32),
            "История",
            if prefs { 17 } else { 14 },
            650,
            t.ink,
        );
        if range.is_empty() {
            p.s.center(
                R(x, y + 64, width, 36),
                "Здесь появятся завершённые замеры",
                13,
                500,
                t.muted,
            );
            return;
        }
        let base = self.history_limits(page).0;
        if pages > 1 {
            let count = format!(
                "{}–{} из {}",
                range.start + 1 - base,
                range.end - base,
                total - base
            );
            p.s.right(R(end - 180, y, 108, 32), &count, 12, 550, t.dim);
            for (i, (target, icon)) in [
                (current.checked_sub(1), Mark::Back),
                ((current + 1 < pages).then_some(current + 1), Mark::Right),
            ]
            .into_iter()
            .enumerate()
            {
                let b = R(end - 62 + 32 * i as i32, y + 1, 30, 30);
                if let Some(n) = target {
                    p.head_icon(b, Action::SpeedPage(n), icon, 16);
                } else {
                    p.s.mark(b.inset(7), icon, blend(t.bg, t.muted, 0.34));
                }
            }
        }
        let [down, up] = tones(self.cfg.light);
        let wide = width >= 380;
        let stamp = if wide { 99 } else { 76 };
        let chart = if wide { (width / 5).min(92) } else { 51 };
        let col = (width - stamp - chart) / 3;
        let headers = y + 32;
        let numeric = |i: i32, y: i32, h: i32| R(x + stamp + i * col, y, col - 3, h);
        let head = if wide { 12 } else { 11 };
        p.s.left(R(x, headers, stamp, 23), "Время", head, 540, t.dim);
        for (i, (label, ink)) in [("↓ Мбит/с", down), ("↑ Мбит/с", up), ("Джиттер", t.dim)]
            .into_iter()
            .enumerate()
        {
            p.s.right(numeric(i as i32, headers, 23), label, head, 580, ink);
        }
        let height = if prefs { 37 } else { 32 };
        for (i, reading) in self.speed.history[range].iter().enumerate() {
            let row = y + 55 + i as i32 * height;
            let stamp_text = DateTime::from_timestamp(reading.finished, 0)
                .map(|v| {
                    v.with_timezone(&Local)
                        .format(if wide {
                            "%d.%m   %H:%M"
                        } else {
                            "%d.%m  %H:%M"
                        })
                        .to_string()
                })
                .unwrap_or_default();
            p.s.fill(R(x, row, width, 1), 0, blend(t.bg, t.ink, 0.065));
            p.s.left(
                R(x, row, stamp, height),
                &stamp_text,
                if wide { 13 } else { 11 },
                520,
                t.muted,
            );
            let report = reading.report;
            for (j, val) in [report.down_mbps, report.up_mbps].into_iter().enumerate() {
                p.s.right(
                    numeric(j as i32, row, height),
                    &compact(val),
                    if wide { 14 } else { 13 },
                    650,
                    t.ink,
                );
            }
            let jitter = if report.jitter_ms >= 1000. {
                format!("{:.1} с", report.jitter_ms / 1000.)
            } else if report.jitter_ms >= 100. {
                format!("{:.0} мс", report.jitter_ms)
            } else {
                format!("{:.1} мс", report.jitter_ms)
            };
            p.s.right(
                numeric(2, row, height),
                &jitter,
                if wide { 13 } else { 11 },
                550,
                t.muted,
            );
            mini_trace(
                p,
                R(end - chart + 8, row + (height - 16) / 2, chart - 10, 16),
                reading,
                [down, up],
            );
        }
    }
    pub(super) fn speed_card(&self, p: &mut Paint) {
        let t = p.t;
        let s = &self.speed;
        let busy = s.running.is_some();
        let fresh = busy || s.error.is_some();
        let current = s.history.first().copied();
        let rates = s.visible_rates();
        let [down, up] = tones(self.cfg.light);
        p.header("Скорость сети");
        if s.error.is_some() && (s.live.latency.is_some() || rates.iter().any(Option::is_some)) {
            p.s.right(R(186, 9, 87, 32), "Частично", 12, 600, t.warning);
        }
        p.rule(18, 50, W - 36);
        let panel = R(14, 60, 328, 145);
        p.s.fill(panel, 18, t.surface);
        for (i, (caption, ink)) in [("Загрузка", down), ("Отдача", up)].into_iter().enumerate()
        {
            let x = 28 + 161 * i as i32;
            arrow(p, x, 82, i == 1, ink);
            p.s.left(R(x + 20, 70, 120, 23), caption, 13, 600, t.muted);
            let label = rates[i].map(rate).unwrap_or_else(|| "—".into());
            let sz = if label.len() > 5 {
                21
            } else if label.len() > 4 {
                25
            } else {
                29
            };
            let dx = (p.s.text_width(&label, sz, 700) + 6).min(98);
            p.s.left(R(x, 91, 100, 34), &label, sz, 700, t.ink);
            if rates[i].is_some() {
                p.s.left(R(x + dx, 99, 51, 25), "Мбит/с", 11, 550, t.dim)
            }
        }
        let chart = R(31, 134, 294, 31);
        for i in 0..=2 {
            p.s.fill(
                R(chart.0, chart.1 + i * chart.3 / 2, chart.2, 1),
                0,
                blend(t.surface, t.ink, 0.07),
            );
        }
        let archive;
        let trace = if fresh || s.live.rates.iter().any(|a| !a.is_empty()) {
            s.live.rates.each_ref().map(Vec::as_slice)
        } else if let Some(reading) = current {
            archive = reading.trace.0.map(|row| row.map(f64::from));
            archive
                .each_ref()
                .map(|row| &row[..row.iter().take_while(|&&v| v > 0.).count()])
        } else {
            [&[][..], &[][..]]
        };
        let peak = trace
            .iter()
            .flat_map(|samples| samples.iter())
            .copied()
            .fold(0., f64::max);
        if peak > 0. {
            let extent = trace.iter().map(|r| r.len()).max().unwrap_or(1);
            for (values, tone) in trace.into_iter().zip([down, up]) {
                series(p, chart, values, peak, tone, extent);
            }
        } else if !fresh && current.is_some() {
            // Old releases kept final rates only. Show bars for those reports.
            let peak = rates.into_iter().flatten().fold(0., f64::max);
            for (i, ink) in [down, up].into_iter().enumerate() {
                let v = rates[i].unwrap_or_default();
                let x = chart.0;
                let y = chart.1 + 5 + 16 * i as i32;
                p.s.fill(R(x, y, chart.2, 5), 3, blend(t.surface, t.ink, 0.05));
                p.s.fill(
                    R(
                        x,
                        y,
                        ((v / peak) * chart.2 as f64).round().max(3.) as i32,
                        5,
                    ),
                    3,
                    ink,
                );
            }
        } else {
            let label = if s.live.retrying {
                "Новое соединение…"
            } else if busy {
                "Ожидание данных…"
            } else if s.error.is_some() {
                "Нет новых данных"
            } else {
                "Нет замеров"
            };
            p.s.fill(R(92, chart.1 - 1, 172, chart.3 + 3), 5, t.surface);
            p.s.center(R(92, chart.1, 172, chart.3), label, 12, 500, t.dim)
        }
        let latency = if fresh {
            s.live.latency
        } else {
            current.map(|r| (r.report.latency_ms, r.report.jitter_ms))
        };
        for (i, (label, value)) in [
            ("Пинг", latency.map(|p| p.0)),
            ("Джиттер", latency.map(|p| p.1)),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 28 + i as i32 * 161;
            let number = value
                .map(|ms| format!("{ms:.1} мс"))
                .unwrap_or_else(|| "—".into());
            p.s.left(R(x, 174, 67, 24), label, 12, 500, t.dim);
            p.s.right(R(x + 62, 174, 76, 24), &number, 12, 600, t.ink);
        }
        let phase = s.live.phase;
        let action = R(15, 255, 326, 38);
        if let Some((stage, pct)) = s.running {
            let seconds = s.live.started.map_or(0, |t| t.elapsed().as_secs());
            let name = if s.live.retrying {
                "Повтор подключения"
            } else if pct > 0 && stage == Phase::Latency {
                "Пинг"
            } else {
                phase_name(stage)
            };
            let step = if s.live.transferred > 0 && s.live.payload > 0 {
                format!("  {:.1} МБ", s.live.transferred as f64 / 1e6)
            } else {
                String::new()
            };
            p.s.left(
                R(19, 209, 215, 27),
                &format!("{name}{step}"),
                13,
                600,
                t.ink,
            );
            p.s.right(
                R(236, 209, 101, 27),
                &format!("{seconds} с   {pct}%"),
                13,
                600,
                t.muted,
            );
            p.s.fill(R(19, 238, 318, 4), 2, t.raised);
            if pct > 0 {
                p.s.fill(
                    R(19, 238, 318 * i32::from(pct) / 100, 4),
                    2,
                    if stage == Phase::Upload { up } else { down },
                );
            }
            p.button(action, Action::StopSpeed, t.raised, 19);
            p.s.center(action, "Отменить замер", 14, 600, t.ink);
        } else {
            if let Some(error) = s.error {
                let label = match error {
                    Failure::TimedOut => match phase {
                        Phase::Latency => "Нет ответа при подключении",
                        Phase::Download => "Время загрузки истекло",
                        Phase::Upload => "Время отдачи истекло",
                    }
                    .to_owned(),
                    Failure::Connection => format!(
                        "{} прервалась",
                        if phase == Phase::Latency {
                            "Связь"
                        } else {
                            phase_name(phase)
                        }
                    ),
                    Failure::Cancelled => "Замер отменён".into(),
                    Failure::Limit => "Сервис ограничил запросы".into(),
                    Failure::Unavailable => "Не удалось начать замер".into(),
                    Failure::Invalid => "Получен неполный ответ".into(),
                };
                let warning = if error == Failure::Cancelled {
                    t.muted
                } else {
                    t.warning
                };
                p.s.left(R(19, 212, 318, 31), &label, 13, 550, warning);
            } else {
                let label = if current.is_none() {
                    "Новый замер"
                } else if s.live.retries > 0 {
                    "Готово после повтора"
                } else {
                    "Последний замер"
                };
                let stamp = current.map(time).unwrap_or_default();
                p.s.left(R(19, 212, 172, 31), label, 13, 550, t.muted);
                p.s.right(R(191, 212, 146, 31), &stamp, 12, 550, t.dim);
            }
            p.button(action, Action::RunSpeed, t.accent, 19);
            p.s.center(
                action,
                if s.error.is_some() {
                    "Повторить замер"
                } else {
                    "Начать замер"
                },
                14,
                650,
                t.contrast,
            );
        }
        let link = R(17, 301, 110, 30);
        p.bare(link, Action::SpeedSite);
        p.s.left(R(23, 301, 77, 30), "Cloudflare", 12, 600, t.muted);
        p.s.mark(R(95, 308, 15, 15), Mark::Open, t.dim);
        p.s.right(
            R(128, 301, 207, 30),
            if self.cfg.extended {
                "Расширенный до 40 МБ"
            } else {
                "Быстрый до 12 МБ"
            },
            12,
            500,
            t.muted,
        );
        if !self.history_range(Page::Speed).is_empty() {
            p.rule(18, 336, W - 36);
            self.history_table(p, Page::Speed, R(18, 340, W - 36, 0));
        }
    }
}
