//! Three small tools share one card and one quiet taskbar indicator.
use super::*;
use crate::timers::{Clock, Command as C, Notice, Tab, duration};
use chrono::{Local, TimeZone};

const LAPS_PER_PAGE: usize = 3;
// Keep the tabs, primary action and footer fixed while switching tools or adding laps.
const ACTION_Y: i32 = 282;
const CARD_HEIGHT: i32 = ACTION_Y + 36 + 20;

fn command(p: &mut Paint, r: R, text: &str, action: C, primary: bool) {
    let a = Action::Time(action);
    p.button(r, a, if primary { p.t.ink } else { p.t.surface }, 10);
    let ink = if primary { p.t.bg } else { p.t.ink };
    let font = indicators::caption_size(p.s, text, r.2 - 12, 13, 620);
    p.s.center(r, text, font, 620, ink);
}

pub(super) fn notice_label(notice: Notice) -> &'static str {
    match notice {
        Notice::Countdown => crate::tr!(timers_done),
        Notice::Alarm => crate::tr!(timers_alarm_due),
        Notice::MissedCountdown => crate::tr!(timers_missed_timer),
        Notice::MissedAlarm => crate::tr!(timers_missed_alarm),
    }
}

fn next_second(remaining: u64) -> u32 {
    match remaining % 1_000 {
        0 => 1_000,
        ms => ms as u32,
    }
}

impl Ui {
    pub(super) fn timer_span(&self, show_time: bool) -> i32 {
        if !show_time {
            self.icon_strip_width(Widget::Timers)
        } else if self.cfg.widget_size(Widget::Timers) == Density::Mini {
            92
        } else {
            104
        }
    }

    pub(super) fn timers_width(&self) -> i32 {
        self.timer_span(self.cfg.icons.widgets.timer_time)
    }

    pub(super) fn timer_sample(
        &self,
        p: &mut Paint,
        area: R,
        style: crate::storage::WidgetStyle,
        label: &str,
        progress: Option<f64>,
        ink: Color,
    ) {
        let R(x, y, width, _) = area;
        let size = self.cfg.widget_size(Widget::Timers);
        let icon = if style.timer_time {
            R(x, y, 28, 40)
        } else {
            area
        };
        p.s.mark(Self::icon_rect(icon, size, 20), style.timers.mark(), ink);
        if style.timer_time {
            let font = indicators::caption_size(p.s, label, width - 32, 12, 650);
            p.s.center(R(x + 28, y + 8, width - 32, 24), label, font, 650, ink);
        }
        if style.timer_progress
            && let Some(fraction) = progress
        {
            let bar = width - if style.timer_time { 14 } else { 8 };
            let left = x + (width - bar) / 2;
            p.s.fill(R(left, y + 35, bar, 2), 1, p.t.edge);
            let fill = (f64::from(bar) * fraction.clamp(0., 1.)).round() as i32;
            if fill > 0 {
                p.s.fill(R(left, y + 35, fill, 2), 1, ink);
            }
        }
    }

    pub(super) fn timers_strip(&self, p: &mut Paint) {
        let state = &self.timers;
        let style = self.cfg.icons.widgets;
        let clock = Clock::now();
        let area = R(0, 0, self.timers_width(), 40);
        p.bare(area, Action::Open(Page::Timers));
        let remaining = state.countdown.remaining(clock);
        let label = if !style.timer_time {
            String::new()
        } else if state.countdown.running() {
            duration(remaining, false)
        } else if state.stopwatch.running() || (!state.alarm.enabled && state.tab == Tab::Stopwatch)
        {
            crate::timers::elapsed_label(state.stopwatch.elapsed(clock))
        } else if state.alarm.enabled {
            format!("{:02}:{:02}", state.alarm.hour, state.alarm.minute)
        } else {
            duration(remaining, false)
        };
        let ink = if state.notice.is_some() {
            p.t.warning
        } else {
            p.t.ink
        };
        let progress = (style.timer_progress && state.countdown.running())
            .then(|| remaining as f64 / state.countdown.duration_ms.max(1) as f64);
        self.timer_sample(p, area, style, &label, progress, ink);
        if state.countdown.running() && (style.timer_time || style.timer_progress) {
            p.wake_after(area, next_second(remaining));
        } else if style.timer_time && state.stopwatch.running() {
            p.wake_after(area, 1_000);
        }
    }

    pub(super) fn timers_height(&self) -> i32 {
        CARD_HEIGHT
            + if self.timers.notice.is_some() || self.timers.save_failed {
                54
            } else {
                0
            }
    }

    pub(super) fn timers_card(&self, p: &mut Paint) {
        p.header(crate::tr!(timers_title));
        p.tabs(
            R(16, 51, 324, 37),
            &[
                (
                    crate::tr!(timers_timer),
                    Action::Time(C::Tab(Tab::Countdown)),
                ),
                (
                    crate::tr!(timers_stopwatch),
                    Action::Time(C::Tab(Tab::Stopwatch)),
                ),
                (crate::tr!(timers_alarm), Action::Time(C::Tab(Tab::Alarm))),
            ],
            Action::Time(C::Tab(self.timers.tab)),
        );
        match self.timers.tab {
            Tab::Countdown => self.countdown_card(p),
            Tab::Stopwatch => self.stopwatch_card(p),
            Tab::Alarm => self.alarm_card(p),
        }
        if let Some(notice) = self.timers.notice {
            p.s.fill(R(16, CARD_HEIGHT - 8, 324, 45), 10, p.t.surface);
            p.s.left(
                R(27, CARD_HEIGHT - 4, 255, 35),
                notice_label(notice),
                12,
                550,
                p.t.warning,
            );
            command(p, R(293, CARD_HEIGHT - 1, 36, 31), "×", C::Dismiss, false);
        } else if self.timers.save_failed {
            p.s.center(
                R(20, CARD_HEIGHT - 3, 316, 36),
                crate::tr!(timers_save_failed),
                11,
                500,
                p.t.warning,
            );
        }
    }

    fn editable_time(&self, p: &mut Paint, value: &str, enabled: bool) {
        let t = p.t;
        let area = R(20, 102, 316, 63);
        if let Some(entry) = self.time_entry {
            p.head_icon(
                R(20, 113, 38, 40),
                Action::SubmitClock(false),
                Mark::Close,
                17,
            );
            let fields = entry.fields();
            let start = 178 - ((fields.len() as i32 * 76) - 16) / 2;
            for (i, &field) in fields.iter().enumerate() {
                let r = R(start + i as i32 * 76, 105, 60, 55);
                let a = Action::EditClock(Some(field));
                let selected = entry.active() == field;
                p.target(r, a);
                p.s.fill(
                    r,
                    12,
                    if selected {
                        t.ink
                    } else if p.hover == Some(a) {
                        t.raised
                    } else {
                        t.surface
                    },
                );
                p.s.center(
                    r,
                    &format!("{:02}", entry.value(field)),
                    32,
                    650,
                    if selected { t.bg } else { t.ink },
                );
                if i > 0 {
                    p.s.center(R(r.0 - 16, r.1, 16, r.3), ":", 27, 620, t.dim);
                }
            }
            let apply = R(297, 113, 38, 40);
            if entry.command().is_some() {
                p.head_icon(apply, Action::SubmitClock(true), Mark::Done, 21);
            } else {
                p.s.mark(apply.inset(10), Mark::Done, t.edge);
            }
            return;
        }
        let action = Action::EditClock(None);
        if enabled {
            p.target(area, action);
            if p.hover == Some(action) {
                let width = (p.s.text_width(value, 42, 650) + 42).min(area.2);
                p.s.fill(R(178 - width / 2, 104, width, 59), 14, t.surface);
                p.s.mark(R(186 + width / 2, 125, 17, 17), Mark::Edit, t.dim);
            }
        }
        p.s.center(area, value, 42, 650, t.ink);
    }

    fn countdown_card(&self, p: &mut Paint) {
        let timer = &self.timers.countdown;
        let remaining = timer.remaining(Clock::now());
        self.editable_time(p, &duration(remaining, false), !timer.running());
        let progress = (remaining as f64 / timer.duration_ms.max(1) as f64).clamp(0., 1.);
        p.s.fill(R(24, 175, 308, 4), 2, p.t.edge);
        p.s.fill(R(24, 175, (308. * progress) as i32, 4), 2, p.t.ink);
        for (i, secs) in [60, 300, 900, 1_500].into_iter().enumerate() {
            let label = crate::tr!(timers_minutes, value = secs / 60);
            command(
                p,
                R(20 + i as i32 * 81, 196, 73, 31),
                &label,
                C::SetCountdown(secs),
                false,
            );
        }
        for (i, (label, delta)) in [
            (crate::tr!(timers_minus_minute), -60),
            (crate::tr!(timers_minus_second), -1),
            (crate::tr!(timers_plus_second), 1),
            (crate::tr!(timers_plus_minute), 60),
        ]
        .into_iter()
        .enumerate()
        {
            command(
                p,
                R(20 + i as i32 * 81, 235, 73, 31),
                label,
                C::AdjustCountdown(delta),
                false,
            );
        }
        command(
            p,
            R(20, ACTION_Y, 194, 36),
            if timer.running() {
                crate::tr!(timers_pause)
            } else if remaining != timer.duration_ms && remaining > 0 {
                crate::tr!(timers_resume)
            } else {
                crate::tr!(timers_start)
            },
            C::CountdownToggle,
            true,
        );
        command(
            p,
            R(222, ACTION_Y, 114, 36),
            crate::tr!(timers_reset),
            C::CountdownReset,
            false,
        );
        if timer.running() {
            p.wake_after(R(20, 102, 316, 77), next_second(remaining));
        }
    }

    pub fn browse_laps(&mut self, by: i32) -> bool {
        if self.timers.tab != Tab::Stopwatch {
            return false;
        }
        let pages = self.timers.stopwatch.laps.len().div_ceil(LAPS_PER_PAGE);
        let page = self
            .lap_page
            .saturating_add_signed(by as isize)
            .min(pages.saturating_sub(1));
        let changed = self.lap_page != page;
        self.lap_page = page;
        changed
    }

    fn stopwatch_card(&self, p: &mut Paint) {
        let watch = &self.timers.stopwatch;
        let elapsed = watch.elapsed(Clock::now());
        let value = duration(elapsed, true);
        let blank = watch.laps.is_empty();
        let font = indicators::caption_size(p.s, &value, 308, if blank { 44 } else { 39 }, 650);
        let digits = R(20, if blank { 151 } else { 94 }, 316, 62);
        p.s.center(digits, &value, font, 650, p.t.ink);
        let pages = watch.laps.len().div_ceil(LAPS_PER_PAGE);
        let page = self.lap_page.min(pages.saturating_sub(1));
        if pages > 1 {
            if page > 0 {
                p.head_icon(R(109, 152, 32, 32), Action::LapPage(-1), Mark::Left, 16);
            }
            p.s.center(
                R(143, 152, 70, 32),
                &format!("{} / {}", page + 1, pages),
                12,
                550,
                p.t.dim,
            );
            if page + 1 < pages {
                p.head_icon(R(215, 152, 32, 32), Action::LapPage(1), Mark::Right, 16);
            }
        }
        if !watch.running() && elapsed == 0 && blank {
            command(
                p,
                R(20, ACTION_Y, 316, 36),
                crate::tr!(timers_start),
                C::StopwatchToggle,
                true,
            );
            return;
        }
        let can_lap = watch.running() && watch.laps.len() < crate::timers::MAX_LAPS;
        command(
            p,
            R(20, ACTION_Y, if can_lap { 150 } else { 194 }, 36),
            if watch.running() {
                crate::tr!(timers_pause)
            } else {
                crate::tr!(timers_resume)
            },
            C::StopwatchToggle,
            true,
        );
        if can_lap {
            command(
                p,
                R(178, ACTION_Y, 76, 36),
                crate::tr!(timers_lap),
                C::Lap,
                false,
            );
        }
        command(
            p,
            if can_lap {
                R(262, ACTION_Y, 74, 36)
            } else {
                R(222, ACTION_Y, 114, 36)
            },
            crate::tr!(timers_reset),
            C::StopwatchReset,
            false,
        );
        for (row, (index, &lap)) in watch
            .laps
            .iter()
            .enumerate()
            .rev()
            .skip(page * LAPS_PER_PAGE)
            .take(LAPS_PER_PAGE)
            .enumerate()
        {
            let y = if pages > 1 {
                188 + row as i32 * 29
            } else {
                167 + row as i32 * 34
            };
            let previous = index.checked_sub(1).map_or(0, |i| watch.laps[i]);
            p.s.left(
                R(24, y, 92, 27),
                &crate::tr!(timers_lap_number, value = index + 1),
                12,
                550,
                p.t.muted,
            );
            p.s.center(
                R(116, y, 102, 27),
                &duration(lap.saturating_sub(previous), true),
                12,
                550,
                p.t.dim,
            );
            p.s.right(R(220, y, 112, 27), &duration(lap, true), 12, 650, p.t.ink);
        }
        if watch.running() {
            p.wake_after(digits, if self.reduced { 1_000 } else { 50 });
        }
    }

    fn alarm_card(&self, p: &mut Paint) {
        let alarm = &self.timers.alarm;
        let time = format!("{:02}:{:02}", alarm.hour, alarm.minute);
        self.editable_time(p, &time, true);
        if alarm.enabled
            && self.time_entry.is_none()
            && let Some(next) = alarm
                .next_utc_ms
                .and_then(|t| Local.timestamp_millis_opt(t).single())
        {
            let when = crate::tr!(timers_next_alarm, value = next.format("%d.%m   %H:%M"));
            p.s.center(R(20, 161, 316, 23), &when, 12, 500, p.t.dim);
        }
        for (i, (label, action)) in [
            (crate::tr!(timers_minus_hour), C::AlarmHour(-1)),
            (crate::tr!(timers_minus_minute), C::AlarmMinute(-1)),
            (crate::tr!(timers_plus_minute), C::AlarmMinute(1)),
            (crate::tr!(timers_plus_hour), C::AlarmHour(1)),
        ]
        .into_iter()
        .enumerate()
        {
            command(p, R(20 + i as i32 * 81, 191, 73, 32), label, action, false);
        }
        p.s.left(
            R(24, 239, 225, 28),
            crate::tr!(timers_repeat_daily),
            13,
            550,
            p.t.ink,
        );
        p.switch(
            R(274, 237, 62, 32),
            Action::Time(C::AlarmRepeat),
            alarm.repeat,
        );
        command(
            p,
            R(20, ACTION_Y, 316, 36),
            if alarm.enabled {
                crate::tr!(timers_turn_off)
            } else {
                crate::tr!(timers_set_alarm)
            },
            C::AlarmToggle,
            !alarm.enabled,
        );
    }
}
