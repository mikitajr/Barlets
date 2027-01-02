//! Quiet, fixed-size monitor: observed samples only, no decorative frame timer.
use super::*;
use crate::system_monitor::{Command, HISTORY, Sample, Sort};

fn colors(light: bool) -> [Color; 3] {
    if light {
        [0x087864, 0x6451b3, 0xa34b15]
    } else {
        [0x69e1bd, 0xb5a2ff, 0xffb67d]
    }
}
fn values(sample: Sample) -> [Option<u16>; 3] {
    [sample.cpu, sample.memory, sample.gpu]
}
fn labels() -> [&'static str; 3] {
    [
        crate::tr!(monitor_cpu),
        crate::tr!(monitor_ram),
        crate::tr!(monitor_gpu),
    ]
}
fn percentage(v: Option<u16>) -> String {
    v.map_or_else(|| "—".into(), |v| format!("{}%", (u32::from(v) + 5) / 10))
}
fn gib(bytes: u64) -> String {
    crate::i18n::number(bytes as f64 / 1_073_741_824., 1)
}

impl Ui {
    pub(super) fn system_span(&self, style: crate::storage::WidgetStyle) -> i32 {
        let mini = self.cfg.widget_size(Widget::System) == Density::Mini;
        let count = style.metrics.into_iter().filter(|v| *v).count() as i32;
        let cell = match (style.system_numbers, mini) {
            (true, false) => 50,
            (true, true) => 44,
            (false, false) => 42,
            (false, true) => 36,
        };
        self.icon_strip_width(Widget::System) + cell * count
    }

    pub(super) fn system_width(&self) -> i32 {
        self.system_span(self.cfg.icons.widgets)
    }

    pub(super) fn system_readout(
        &self,
        p: &mut Paint,
        area: R,
        style: crate::storage::WidgetStyle,
        data: [Option<u16>; 3],
        light: bool,
    ) {
        let t = p.t;
        let icon_w = self.icon_strip_width(Widget::System);
        let slot = R(area.0, area.1, icon_w, 40);
        p.s.mark(
            Self::icon_rect(slot, self.cfg.widget_size(Widget::System), 20),
            style.system.mark(),
            t.ink,
        );
        let count = style.metrics.into_iter().filter(|v| *v).count() as i32;
        if count == 0 {
            return;
        }
        let cell = (area.2 - icon_w) / count;
        let shades = colors(light);
        let mut x = area.0 + icon_w;
        let y = area.1;
        for (i, (value, label)) in data.into_iter().zip(labels()).enumerate() {
            if !style.metrics[i] {
                continue;
            }
            let w = cell - 6;
            if style.system_numbers {
                p.s.left(R(x + 2, y + 3, w, 12), label, 9, 650, t.dim);
                let text = percentage(value);
                let size = indicators::caption_size(p.s, &text, w, 13, 650);
                p.s.left(R(x + 2, y + 14, w, 21), &text, size, 650, t.ink);
            } else {
                p.s.center(R(x, y + 5, w, 20), label, 11, 600, t.muted);
            }
            let line = if style.system_numbers { y + 35 } else { y + 27 };
            let width = cell - 10;
            p.s.fill(R(x + 2, line, width, 3), 2, t.raised);
            if let Some(v) = value {
                let fill = (width * i32::from(v.min(1000)) + 500) / 1000;
                if fill > 0 {
                    p.s.fill(R(x + 2, line, fill, 3), 2, shades[i]);
                }
            }
            x += cell;
        }
    }

    pub(super) fn system_strip(&self, p: &mut Paint) {
        let area = R(0, 0, self.system_width(), 40);
        p.bare(area, Action::Open(Page::System));
        p.hits.3.push((area, Glance::System));
        self.system_readout(
            p,
            area,
            self.cfg.icons.widgets,
            values(self.system.sample()),
            self.light_bar,
        );
    }
    pub(super) fn system_height(&self) -> i32 {
        510
    }
    pub(super) fn system_glance_height(&self) -> i32 {
        174
    }

    fn system_graph(&self, p: &mut Paint, r: R) {
        let t = p.t;
        for fraction in [0, 1, 2] {
            let y = r.1 + r.3 * fraction / 2;
            p.s.fill(R(r.0, y, r.2, 1), 0, blend(t.surface, t.ink, 0.07));
        }
        if !self.system.fresh() {
            return;
        }
        let Some((latest, _)) = self.system.history.back() else {
            return;
        };
        let palette = colors(self.cfg.light);
        for (metric, &ink) in palette.iter().enumerate() {
            let mut line = [(0f32, 0f32); HISTORY];
            let mut len = 0;
            let flush = |p: &mut Paint, line: &[(f32, f32)], len: usize| {
                if len >= 2 {
                    p.s.line(&line[..len], 1.7, ink);
                } else if len == 1 {
                    p.s.fill(
                        R(
                            line[0].0.round() as i32 - 1,
                            line[0].1.round() as i32 - 1,
                            3,
                            3,
                        ),
                        1,
                        ink,
                    );
                }
            };
            for (at, sample) in &self.system.history {
                let Some(v) = values(*sample)[metric] else {
                    flush(p, &line, len);
                    len = 0;
                    continue;
                };
                let age = latest.duration_since(*at).as_secs_f32();
                let span = (HISTORY as f32 - 1.) * 2.;
                line[len] = (
                    r.0 as f32 + (1. - age / span).clamp(0., 1.) * r.2 as f32,
                    r.1 as f32 + (1. - f32::from(v) / 1000.) * r.3 as f32,
                );
                len += 1;
            }
            flush(p, &line, len);
        }
    }
    fn system_legend(&self, p: &mut Paint, r: R) {
        let palette = colors(self.cfg.light);
        let cell = r.2 / 3;
        for (i, (label, value)) in labels()
            .into_iter()
            .zip(values(self.system.sample()))
            .enumerate()
        {
            let x = r.0 + i as i32 * cell;
            p.s.fill(R(x, r.1 + 8, 5, 5), 2, palette[i]);
            p.s.left(
                R(x + 10, r.1, cell - 12, r.3),
                &format!("{label} {}", percentage(value)),
                11,
                600,
                p.t.muted,
            );
        }
    }
    pub(super) fn system_glance(&self, p: &mut Paint) {
        let t = p.t;
        p.s.mark(
            R(14, 13, 19, 19),
            self.cfg.icons.widgets.system.mark(),
            t.ink,
        );
        p.s.left(
            R(41, 10, 224, 25),
            crate::tr!(monitor_title),
            14,
            650,
            t.ink,
        );
        self.system_legend(p, R(15, 41, 258, 23));
        self.system_graph(p, R(15, 73, 258, 65));
        p.s.left(
            R(15, 145, 258, 18),
            if self.system.fresh() {
                crate::tr!(monitor_history)
            } else {
                crate::tr!(monitor_waiting)
            },
            10,
            500,
            t.dim,
        );
    }
    pub(super) fn system_card(&self, p: &mut Paint) {
        let t = p.t;
        let palette = colors(self.cfg.light);
        let sample = self.system.sample();
        p.header(crate::tr!(monitor_title));
        p.rule(18, 50, W - 36);
        for (i, (label, value)) in labels().into_iter().zip(values(sample)).enumerate() {
            let x = 14 + i as i32 * 111;
            let r = R(x, 62, 106, 82);
            p.s.fill(r, 14, t.surface);
            p.s.fill(R(x + 12, 77, 5, 5), 2, palette[i]);
            p.s.left(R(x + 23, 69, 75, 21), label, 11, 650, t.dim);
            p.s.left(R(x + 12, 92, 88, 36), &percentage(value), 26, 650, t.ink);
            p.s.fill(R(x + 12, 134, 82, 2), 1, t.raised);
            if let Some(v) = value {
                let fill = (82 * i32::from(v) + 500) / 1000;
                if fill > 0 {
                    p.s.fill(R(x + 12, 134, fill, 2), 1, palette[i]);
                }
            }
        }
        self.system_graph(p, R(26, 161, 304, 62));
        p.s.left(
            R(20, 228, 190, 20),
            crate::tr!(monitor_history),
            10,
            500,
            t.dim,
        );
        if let Some(r) = self.system.reading.as_ref().filter(|_| self.system.fresh())
            && let (Some(used), Some(total)) = (r.memory_used, r.memory_total)
        {
            p.s.right(
                R(190, 228, 146, 20),
                &crate::tr!(monitor_memory_detail, used = gib(used), total = gib(total)),
                10,
                550,
                t.dim,
            );
        }
        p.s.fill(R(14, 257, 328, 31), 10, t.surface);
        p.s.left(
            R(25, 257, 200, 31),
            crate::tr!(monitor_gpu_temperature),
            12,
            550,
            t.muted,
        );
        let temperature = self
            .system
            .reading
            .as_ref()
            .filter(|_| self.system.fresh())
            .and_then(|r| r.gpu_temperature)
            .map_or_else(|| "—".into(), |v| format!("{v} °C"));
        p.s.right(R(237, 257, 92, 31), &temperature, 13, 650, t.ink);
        p.s.left(
            R(18, 299, 150, 30),
            crate::tr!(monitor_apps),
            14,
            650,
            t.ink,
        );
        if !self.cfg.private_view() {
            p.choices(
                R(185, 299, 153, 30),
                &[
                    (
                        crate::tr!(monitor_cpu),
                        Action::System(Command::Sort(Sort::Cpu)),
                    ),
                    (
                        crate::tr!(monitor_ram),
                        Action::System(Command::Sort(Sort::Memory)),
                    ),
                ],
                Some(Action::System(Command::Sort(self.system.sort))),
            );
        }
        if self.cfg.private_view() {
            p.s.center(
                R(24, 355, 308, 90),
                crate::tr!(monitor_private),
                13,
                550,
                t.dim,
            );
        } else {
            p.s.left(
                R(22, 333, 173, 23),
                crate::tr!(monitor_process),
                10,
                550,
                t.dim,
            );
            p.s.right(R(201, 333, 56, 23), crate::tr!(monitor_cpu), 10, 600, t.dim);
            p.s.right(R(267, 333, 66, 23), crate::tr!(monitor_ram), 10, 600, t.dim);
            let processes = self.system.processes();
            if processes.is_empty() {
                p.s.center(
                    R(22, 374, 311, 74),
                    if self
                        .system
                        .reading
                        .as_ref()
                        .is_some_and(|r| r.processes_read && r.partial)
                    {
                        crate::tr!(monitor_apps_unavailable)
                    } else {
                        crate::tr!(monitor_waiting)
                    },
                    12,
                    500,
                    t.dim,
                );
            }
            for (i, process) in processes.iter().enumerate() {
                let y = 357 + i as i32 * 28;
                if i % 2 == 0 {
                    p.s.fill(R(15, y, 326, 27), 7, t.surface);
                }
                p.s.left(R(24, y, 173, 27), &process.name, 12, 550, t.ink);
                p.s.right(
                    R(201, y, 56, 27),
                    &percentage(process.cpu),
                    12,
                    600,
                    t.muted,
                );
                let memory = process.memory.map_or_else(
                    || "—".into(),
                    |v| {
                        crate::tr!(
                            monitor_mib,
                            value = crate::i18n::number(v as f64 / 1_048_576., 0)
                        )
                    },
                );
                p.s.right(R(264, y, 69, 27), &memory, 11, 550, t.muted);
            }
        }
    }
}
