use super::*;
use crate::i18n::{decimal, number};
use crate::speed::{Failure, Phase, Reading};
use chrono::{DateTime, Local};

pub(super) fn rate(v: f64) -> String {
    if v > 0. && v < 0.005 {
        return decimal("<0.01");
    }
    let precision = if v >= 100. {
        0
    } else if v >= 1. {
        1
    } else {
        2
    };
    number(v, precision)
}
fn duration(ms: f64) -> String {
    if ms >= 1000. {
        crate::tr!(speed_seconds, value = number(ms / 1000., 1))
    } else {
        crate::tr!(
            speed_milliseconds,
            value = number(ms, usize::from(ms < 100.))
        )
    }
}
fn time(finished: i64, wide: bool) -> String {
    DateTime::from_timestamp(finished, 0)
        .map(|t| {
            let local = t.with_timezone(&Local);
            let date = local.format(crate::tr!(speed_date));
            let gap = if wide { "   " } else { "  " };
            format!("{date}{gap}{}", local.format("%H:%M"))
        })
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
    let weight = p.s.icon_weight();
    p.s.line(&arc, 1.7 * weight, ink);
    p.s.line(&[(cx, cy), coords(0.7, 0.68)], 1.9 * weight, ink);
    p.s.fill(R(cx as i32 - 2, cy as i32 - 2, 4, 4), 2, ink);
}
fn compact(v: f64) -> String {
    if v >= 999_500. {
        crate::tr!(speed_compact_t).into()
    } else if v >= 9999.5 {
        crate::tr!(
            speed_compact_g,
            value = number(v / 1000., usize::from(v < 99_950.))
        )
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
    let weight = 1.65 * p.s.icon_weight();
    p.s.line(&[(cx, y - 6. * d), (cx, y + 5.5 * d)], weight, color);
    p.s.line(
        &[
            (cx - 4.5, y + 1.5 * d),
            (cx, y + 6. * d),
            (cx + 4.5, y + 1.5 * d),
        ],
        weight,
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
        Phase::Latency => crate::tr!(speed_connecting),
        Phase::Download => crate::tr!(speed_download),
        Phase::Upload => crate::tr!(speed_upload),
    }
}
// Decimal bytes are intentionally labelled: the button test uses megabits.
fn per_second(bytes: u64) -> (String, &'static str) {
    let mut value = bytes as f64;
    let mut n = 0;
    while value >= 999.5 && n < 4 {
        n += 1;
        value /= 1000.;
    }
    let label = if value >= 999.5 {
        ">999".into()
    } else if n > 0 && value < 9.95 {
        number(value, 1)
    } else {
        format!("{value:.0}")
    };
    let unit = match n {
        0 => crate::tr!(speed_bps),
        1 => crate::tr!(speed_kbps),
        2 => crate::tr!(speed_mbps),
        3 => crate::tr!(speed_gbps),
        _ => crate::tr!(speed_tbps),
    };
    (label, unit)
}
struct SpeedLayout {
    width: i32,
    font: i32,
    inset: i32,
    result: Option<[(String, i32); 2]>,
}
impl SpeedLayout {
    fn live_labels(&self, x: i32, number_width: i32) -> (R, R) {
        let start = x + self.inset + 15;
        let value = R(start, 8, number_width.clamp(8, 33) + 3, 24);
        let unit_x = start + value.2;
        let unit = R(unit_x, 9, x + self.width / 2 - unit_x - 1, 23);
        (value, unit)
    }
}

impl Ui {
    fn speed_layout(&self) -> SpeedLayout {
        let mini = self.cfg.widget_size(Widget::Speed) == Density::Mini;
        let font = if mini { 12 } else { 13 };
        let inset = if mini { 0 } else { 3 };
        let mut result = None;
        let width = if self.speed.running.is_some() {
            if mini { 62 } else { 80 }
        } else if self.cfg.live_traffic {
            // Reserve both directions and their units even if the data is missing.
            if mini { 150 } else { 164 }
        } else if self.cfg.show_rates
            && let Some(item) = self.speed.history.first()
        {
            let r = item.report;
            let [down, up] = [r.down_mbps, r.up_mbps].map(compact);
            let [a, b] =
                crate::canvas::label_widths([(&down, font, 600), (&up, font, 600)]).map(|w| {
                    if mini {
                        (w + 3).clamp(16, 51)
                    } else {
                        (w + 4).clamp(22, 51)
                    }
                });
            result = Some([(down, a), (up, b)]);
            a + b + 2 * (15 + 2 * inset)
        } else {
            self.icon_strip_width(Widget::Speed)
        };
        SpeedLayout {
            width,
            font,
            inset,
            result,
        }
    }
    fn speed_prefix(&self, layout: &SpeedLayout) -> i32 {
        if self.cfg.icons.widgets.network_icon
            && self.speed.running.is_none()
            && (self.cfg.live_traffic || layout.result.is_some())
        {
            self.icon_strip_width(Widget::Speed) - 4
        } else {
            0
        }
    }
    pub(super) fn speed_width(&self) -> i32 {
        let layout = self.speed_layout();
        layout.width + self.speed_prefix(&layout)
    }
    /// Use the already observed sample. The settings page never starts a test
    /// or turns on the traffic sampler by itself.
    pub(super) fn speed_sample(&self, p: &mut Paint, r: R, size: Density) {
        let font = if size == Density::Mini { 12 } else { 13 };
        if let Some((_, pct)) = self.speed.running {
            p.s.right(r, &format!("{pct}%"), font, 600, p.t.ink);
            return;
        }
        let labels = if self.cfg.live_traffic {
            let Some(rates) = self.traffic else {
                return;
            };
            [rates.down, rates.up].map(|v| {
                let (n, unit) = per_second(v);
                format!("{n} {unit}")
            })
        } else if self.cfg.show_rates
            && let Some(last) = self.speed.history.first()
        {
            [last.report.down_mbps, last.report.up_mbps].map(compact)
        } else {
            return;
        };
        let [a, b] = labels.each_ref().map(|s| p.s.text_width(s, font, 600) + 2);
        let width = a + b + 36;
        if width > r.2 {
            return;
        }
        let x = r.0 + r.2 - width;
        for (i, (left, w)) in [(x, a), (x + a + 21, b)].into_iter().enumerate() {
            arrow(p, left, r.1 + r.3 / 2, i == 1, tones(self.cfg.light)[i]);
            p.s.left(R(left + 15, r.1, w, r.3), &labels[i], font, 600, p.t.dim);
        }
    }

    pub(super) fn speed_strip(&self, p: &mut Paint) {
        let t = p.t;
        let layout = self.speed_layout();
        let SpeedLayout {
            width, font, inset, ..
        } = layout;
        let icon_only =
            self.speed.running.is_none() && !self.cfg.live_traffic && layout.result.is_none();
        let prefix = self.speed_prefix(&layout);
        let area = R(0, 0, width + prefix, 40);
        if prefix > 0 {
            p.speed_mark(
                Self::icon_rect(R(0, 0, prefix, 40), self.cfg.widget_size(Widget::Speed), 22),
                self.cfg.icons.speed,
                t.ink,
            );
        }
        if icon_only {
            p.bare(area, Action::Open(Page::Speed));
        } else {
            p.target(area, Action::Open(Page::Speed));
        }
        if let Some((_, pct)) = self.speed.running {
            let x = 26 + inset * 2;
            p.speed_mark(R(4 + inset, 9, 22, 22), self.cfg.icons.speed, t.accent);
            p.s.center(
                R(x, 8, width - x, 24),
                &format!("{pct}%"),
                font,
                600,
                t.accent,
            );
        } else if self.cfg.live_traffic {
            let traffic = self.traffic.map(|r| [r.down, r.up]);
            let cell = width / 2;
            for i in 0..2 {
                let x = prefix + cell * i as i32;
                arrow(p, x + inset, 20, i == 1, tones(self.light_bar)[i]);
                if let Some(values) = traffic {
                    let (text, unit) = per_second(values[i]);
                    let (number, suffix) = layout.live_labels(x, p.s.text_width(&text, font, 650));
                    p.s.left(number, &text, font, 650, t.ink);
                    p.s.left(suffix, unit, 11, 550, t.muted);
                } else {
                    p.s.left(R(x + inset + 20, 8, 48, 24), "—", font, 600, t.dim);
                }
            }
        } else if let Some(pair) = layout.result {
            let mut x = prefix + inset;
            for (i, (value, w)) in pair.into_iter().enumerate() {
                arrow(p, x, 20, i == 1, tones(self.light_bar)[i]);
                p.s.left(R(x + 15, 8, w, 24), &value, font, 600, t.ink);
                x += 15 + w + 2 * inset;
            }
        } else {
            p.speed_mark(
                Self::icon_rect(R(0, 0, width, 40), self.cfg.widget_size(Widget::Speed), 22),
                self.cfg.icons.speed,
                t.ink,
            )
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
            crate::tr!(history_title),
            if prefs { 17 } else { 14 },
            650,
            t.ink,
        );
        if range.is_empty() {
            p.s.center(
                R(x, y + 64, width, 36),
                crate::tr!(speed_empty_history),
                13,
                500,
                t.muted,
            );
            return;
        }
        let base = self.history_limits(page).0;
        if pages > 1 {
            let count = crate::tr!(
                speed_range,
                first = range.start + 1 - base,
                last = range.end - base,
                total = total - base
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
        let show_ping = width >= 440;
        let jitter_col = if show_ping { 3 } else { 2 };
        let col = (width - stamp - chart) / (jitter_col + 1);
        let headers = y + 32;
        let numeric = |i: i32, y: i32, h: i32| R(x + stamp + i * col, y, col - 3, h);
        let head = if wide { 12 } else { 11 };
        p.s.left(
            R(x, headers, stamp, 23),
            crate::tr!(speed_time),
            head,
            540,
            t.dim,
        );
        p.s.right(
            numeric(0, headers, 23),
            crate::tr!(speed_down_header),
            head,
            580,
            down,
        );
        p.s.right(
            numeric(1, headers, 23),
            crate::tr!(speed_up_header),
            head,
            580,
            up,
        );
        if show_ping {
            p.s.right(
                numeric(2, headers, 23),
                crate::tr!(speed_ping),
                head,
                580,
                t.dim,
            );
        }
        p.s.right(
            numeric(jitter_col, headers, 23),
            crate::tr!(speed_jitter),
            head,
            580,
            t.dim,
        );
        let height = if prefs { 37 } else { 32 };
        for (i, reading) in self.speed.history[range].iter().enumerate() {
            let row = y + 55 + i as i32 * height;
            let stamp_text = time(reading.finished, wide);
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
                // The header specifies Mbps. Keep this unit even for fast links.
                let label = rate(val);
                p.s.right(
                    numeric(j as i32, row, height),
                    &label,
                    if label.len() > 6 {
                        12
                    } else if wide {
                        14
                    } else {
                        13
                    },
                    650,
                    t.ink,
                );
            }
            if show_ping {
                p.s.right(
                    numeric(2, row, height),
                    &duration(report.latency_ms),
                    13,
                    550,
                    t.muted,
                );
            }
            p.s.right(
                numeric(jitter_col, row, height),
                &duration(report.jitter_ms),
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
        p.header(crate::tr!(speed_title));
        if s.error.is_some() && (s.live.latency.is_some() || rates.iter().any(Option::is_some)) {
            p.s.right(
                R(218, 9, 87, 32),
                crate::tr!(speed_partial),
                12,
                600,
                t.warning,
            );
        }
        p.rule(18, 50, W - 36);
        let panel = R(14, 60, 328, 145);
        p.s.fill(panel, 18, t.surface);
        let previous = s
            .history
            .get(1)
            .map(|r| [r.report.down_mbps, r.report.up_mbps]);
        for (i, (caption, ink)) in [
            (crate::tr!(speed_download), down),
            (crate::tr!(speed_upload), up),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 28 + 161 * i as i32;
            arrow(p, x, 82, i == 1, ink);
            p.s.left(R(x + 20, 70, 76, 23), caption, 13, 600, t.muted);
            if !fresh && let (Some(value), Some(prior)) = (rates[i], previous) {
                let change = ((value / prior[i] - 1.) * 100.).round();
                if change != 0. {
                    let label = if change > 999. {
                        ">999%".to_owned()
                    } else if change <= -100. {
                        "<−99%".to_owned()
                    } else {
                        format!("{change:+.0}%")
                    };
                    p.s.right(R(x + 93, 70, 45, 23), &label, 11, 600, ink);
                }
            }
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
                p.s.left(
                    R(x + dx, 99, 51, 25),
                    crate::tr!(speed_megabits),
                    11,
                    550,
                    t.dim,
                )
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
            for (i, (values, tone)) in trace.into_iter().zip([down, up]).enumerate() {
                // During a test the active curve grows into the remaining space.
                // Completed curves occupy the whole width, just like history.
                let active = busy && s.live.phase == [Phase::Download, Phase::Upload][i];
                let extent = if active {
                    s.live.phase.plan(self.cfg.extended).len()
                } else {
                    values.len()
                };
                series(p, chart, values, peak, tone, extent.max(values.len()));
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
                crate::tr!(speed_reconnecting)
            } else if busy {
                crate::tr!(speed_waiting)
            } else if s.error.is_some() {
                crate::tr!(speed_no_data)
            } else {
                crate::tr!(speed_no_tests)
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
            (crate::tr!(speed_ping), latency.map(|p| p.0)),
            (crate::tr!(speed_jitter), latency.map(|p| p.1)),
        ]
        .into_iter()
        .enumerate()
        {
            let x = 28 + i as i32 * 161;
            let number = value.map(duration).unwrap_or_else(|| "—".into());
            p.s.left(R(x, 174, 67, 24), label, 12, 500, t.dim);
            p.s.right(R(x + 62, 174, 76, 24), &number, 12, 600, t.ink);
        }
        let phase = s.live.phase;
        let action = R(15, 255, 326, 38);
        if let Some((stage, pct)) = s.running {
            let seconds = s.live.started.map_or(0, |t| t.elapsed().as_secs());
            let name = if s.live.retrying && s.live.transferred == 0 {
                crate::tr!(speed_retry_connection)
            } else if pct > 0 && stage == Phase::Latency {
                crate::tr!(speed_ping)
            } else {
                phase_name(stage)
            };
            let n = s.live.transferred;
            let step = if n == 0 {
                name.to_owned()
            } else {
                let amount = match n {
                    ..1_000 => crate::tr!(speed_bytes, value = n),
                    1_000..1_000_000 => crate::tr!(speed_kilobytes, value = n / 1_000),
                    _ => crate::tr!(speed_megabytes, value = number(f64::from(n) / 1e6, 1)),
                };
                format!("{name}  {amount}")
            };
            p.s.left(R(19, 209, 215, 27), &step, 13, 600, t.ink);
            p.s.right(
                R(236, 209, 101, 27),
                &crate::tr!(speed_progress, seconds = seconds, pct = pct),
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
            p.s.center(action, crate::tr!(speed_cancel), 14, 600, t.ink);
        } else {
            if let Some(error) = s.error {
                let label = match error {
                    Failure::TimedOut => match phase {
                        Phase::Latency => crate::tr!(speed_connect_timeout),
                        Phase::Download => crate::tr!(speed_download_timeout),
                        Phase::Upload => crate::tr!(speed_upload_timeout),
                    },
                    Failure::Connection => match phase {
                        Phase::Latency => crate::tr!(speed_lost_connection),
                        Phase::Download => crate::tr!(speed_lost_download),
                        Phase::Upload => crate::tr!(speed_lost_upload),
                    },
                    Failure::Cancelled => crate::tr!(speed_cancelled),
                    Failure::Limit => crate::tr!(speed_limited),
                    Failure::Unavailable => crate::tr!(speed_unavailable),
                    Failure::Invalid => crate::tr!(speed_invalid),
                };
                let warning = if error == Failure::Cancelled {
                    t.muted
                } else {
                    t.warning
                };
                p.s.left(R(19, 212, 318, 31), label, 13, 550, warning);
            } else {
                let label = if current.is_none() {
                    crate::tr!(speed_new_test)
                } else if s.live.retries > 0 {
                    crate::tr!(speed_after_retry)
                } else {
                    crate::tr!(speed_last_test)
                };
                let stamp = current
                    .map(|reading| time(reading.finished, true))
                    .unwrap_or_default();
                p.s.left(R(19, 212, 172, 31), label, 13, 550, t.muted);
                p.s.right(R(191, 212, 146, 31), &stamp, 12, 550, t.dim);
            }
            p.button(action, Action::RunSpeed, t.accent, 19);
            p.s.center(
                action,
                if s.error.is_some() {
                    crate::tr!(speed_retry)
                } else {
                    crate::tr!(speed_run)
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
                crate::tr!(speed_extended)
            } else {
                crate::tr!(speed_quick)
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

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: i64 = 1798538400;

    fn card(ui: &Ui) -> Surface {
        let mut s = Surface::new(W, ui.speed_height(), 96).unwrap();
        ui.draw(&mut s, Some(Page::Speed), NOW, None);
        s
    }

    #[test]
    fn mini_speed_keeps_the_meter_progress_and_both_rates_on_one_line() {
        use crate::storage::SpeedView;
        let mut ui = Ui::demo(NOW);
        let page = Some(Page::Strip(Widget::Speed));
        for mode in [SpeedView::Icon, SpeedView::Result, SpeedView::Live] {
            ui.cfg.set_speed_view(mode);
            ui.cfg.set_widget_size(Widget::Speed, Density::Full);
            let full = ui.size(page).0;
            ui.cfg.set_widget_size(Widget::Speed, Density::Mini);
            let (w, h) = ui.size(page);
            assert!((26..full).contains(&w), "{mode:?} width {w} vs {full}");
            for dpi in [96, 120, 144, 192] {
                let mut s = Surface::new(w, h, dpi).unwrap();
                for rate in [None, Some(0), Some(999_499_999), Some(u64::MAX)] {
                    ui.traffic = rate.map(|n| crate::traffic::Rates { down: n, up: n });
                    assert_eq!(ui.size(page), (w, h));
                    let hits = ui.draw(&mut s, page, NOW, None);
                    assert_eq!(hits.0, [(R(0, 0, w, h), Action::Open(Page::Speed))]);
                    let (width, height) = s.size();
                    let mut visible = [0; 2];
                    for (i, &px) in s.pixels().iter().enumerate() {
                        if px >> 24 > 20 {
                            assert!((height / 5..height - height / 5).contains(&(i / width)));
                            visible[usize::from(i % width >= width / 2)] += 1;
                        }
                    }
                    assert!(visible.into_iter().all(|count| count > 25));
                }
            }
        }
        ui.speed.begin();
        let mini = ui.size(page).0;
        ui.cfg.set_widget_size(Widget::Speed, Density::Full);
        assert!(mini < ui.size(page).0);
    }

    #[test]
    fn mini_live_speed_leaves_room_for_localized_units_at_each_scale() {
        use crate::i18n::{Language, language, set_language};
        let previous = language();
        let mut ui = Ui::demo(NOW);
        ui.cfg.set_speed_view(crate::storage::SpeedView::Live);
        ui.cfg.set_widget_size(Widget::Speed, Density::Mini);
        let layout = ui.speed_layout();
        for dpi in [96, 120, 144, 192] {
            let s = Surface::new(layout.width, 40, dpi).unwrap();
            for locale in Language::ALL {
                set_language(locale);
                for rate in [999, 999_499, 999_499_999, 999_499_999_999, u64::MAX] {
                    let (value, unit) = per_second(rate);
                    let text = s.text_width(&value, layout.font, 650);
                    let (number, suffix) = layout.live_labels(0, text);
                    assert!(
                        number.2 >= text && suffix.2 >= s.text_width(unit, 11, 550),
                        "{locale:?} {dpi}: {value} {unit}"
                    );
                }
            }
        }
        set_language(previous);
    }

    #[test]
    fn throughput_units_roll_over_without_jumps_or_false_zeros() {
        for (n, s, u) in [
            (0, "0", "Б/с"),
            (999, "999", "Б/с"),
            (1000, "1,0", "КБ/с"),
            (9970, "10", "КБ/с"),
            (999_499, "999", "КБ/с"),
            (999_500, "1,0", "МБ/с"),
            (1_500_000, "1,5", "МБ/с"),
            (u64::MAX, ">999", "ТБ/с"),
        ] {
            assert_eq!(per_second(n), (s.to_owned(), u));
        }
    }
    #[test]
    fn short_transfers_show_byte_progress_before_the_first_tenth_of_a_megabyte() {
        use crate::speed::Event;
        let mut ui = Ui::demo(NOW);
        ui.speed.begin();
        ui.speed
            .apply(Event::Started(Phase::Download, 100_000), NOW);
        ui.speed.apply(Event::Bytes(Phase::Download, 8_000), NOW);
        let a = card(&ui);
        ui.speed.apply(Event::Bytes(Phase::Download, 32_000), NOW);
        let b = card(&ui);
        let status = W as usize * 209..W as usize * 236;
        assert!(a.pixels()[status.clone()] != b.pixels()[status]);
    }

    #[test]
    fn full_settings_history_shows_latency_for_previous_runs() {
        let mut ui = Ui::demo(NOW);
        ui.section = Section::Network;
        let render = |ui: &Ui| {
            let (w, h) = ui.size(Some(Page::Settings));
            let mut s = Surface::new(w, h, 96).unwrap();
            ui.draw(&mut s, Some(Page::Settings), NOW, None);
            s
        };
        let before = render(&ui);
        ui.speed.history[1].report.latency_ms = 87.6;
        let after = render(&ui);
        assert!(before.pixels() != after.pixels());
    }

    #[test]
    fn a_positive_low_rate_does_not_read_as_zero() {
        assert_eq!(rate(0.001), "<0,01");
    }

    #[test]
    fn rates_and_latency_use_the_same_decimal_separator_as_live_traffic() {
        assert_eq!(rate(12.5), "12,5");
        assert_eq!(rate(0.25), "0,25");
        assert_eq!(compact(12_500.), "12,5Г");
        assert_eq!(duration(12.5), "12,5 мс");
        assert_eq!(duration(1_500.), "1,5 с");
    }

    #[test]
    fn existing_history_and_live_rates_follow_the_selected_language() {
        use crate::i18n::{Language, set_language};
        use chrono::TimeZone;

        let finished = Local
            .with_ymd_and_hms(2026, 11, 24, 13, 35, 0)
            .unwrap()
            .timestamp();
        assert_eq!(time(finished, false), "24.11  13:35");
        set_language(Language::En);
        assert_eq!(time(finished, false), "11/24  13:35");
        assert_eq!(time(finished, true), "11/24   13:35");
        assert_eq!(rate(0.001), "<0.01");
        assert_eq!(compact(12_500.), "12.5G");
        assert_eq!(duration(12.5), "12.5 ms");
        assert_eq!(per_second(1_500_000), ("1.5".into(), "MB/s"));
        assert_eq!(crate::tr!(speed_megabits), "Mbps");
        set_language(Language::Ru);
        assert_eq!(time(finished, true), "24.11   13:35");
    }

    #[test]
    fn only_a_completed_run_compares_with_the_previous_success() {
        let mut ui = Ui::demo(NOW);
        for running in [false, true] {
            if running {
                ui.speed.begin();
            }
            let before = card(&ui);
            ui.speed.history[1].report.down_mbps *= 0.75;
            let after = card(&ui);
            let top = W as usize * 205;
            assert_eq!(before.pixels()[..top] != after.pixels()[..top], !running);
        }
    }

    #[test]
    fn both_completed_traces_reach_the_end_even_with_unequal_sample_counts() {
        let mut ui = Ui::demo(NOW);
        ui.speed.history[0].trace =
            crate::speed::Trace::from_samples([&[35., 54., 90., 100.], &[5., 25.]]);
        let s = card(&ui);
        for ink in tones(ui.cfg.light) {
            assert!((129..=169).any(|y| {
                let i = y * W as usize + 325;
                s.pixels()[i] & 0x00ff_ffff == ink
            }));
        }
    }
}
