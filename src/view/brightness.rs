//! Brightness flyout: live values, pending intent and unavailable controls are
//! distinct. Every hit carries the generation of the displayed hardware row.
use super::*;
use crate::brightness::{Backend, Command, Display, Status, Target};

const TOP: i32 = 94;
const ROW: i32 = 91;
const FOOTER: i32 = 14;
const PAGER: i32 = 32;

fn action(command: Command) -> Action {
    Action::Brightness(command)
}
fn level_label(display: Option<&Display>) -> String {
    let Some(display) = display else {
        return "—".into();
    };
    match (display.shown(), display.status) {
        (Some(value), Status::Unconfirmed(_)) if display.pending.is_none() => format!("≈{value}%"),
        (Some(value), _) => format!("{value}%"),
        _ => "—".into(),
    }
}

fn track(row: usize) -> R {
    R(57, TOP + row as i32 * ROW + 49, 242, 28)
}

impl Ui {
    fn brightness_footer(&self) -> i32 {
        if self.cfg.brightness_linked || self.brightness.displays.len() >= 2 {
            FOOTER + 38
        } else {
            FOOTER
        }
    }
    fn brightness_capacity(&self) -> usize {
        if self.max_height <= 0 {
            3
        } else {
            ((self.max_height - TOP - self.brightness_footer() - PAGER) / ROW).clamp(1, 4) as usize
        }
    }
    pub fn brightness_pages(&self) -> usize {
        self.brightness
            .displays
            .len()
            .max(1)
            .div_ceil(self.brightness_capacity())
    }
    fn brightness_page(&self) -> usize {
        self.brightness.page.min(self.brightness_pages() - 1)
    }

    /// Returns an unscrolled DIP hit rectangle for the current page. Callers
    /// must keep the original Target during capture and cancel on topology.
    pub fn brightness_slider(&self, target: Target) -> Option<R> {
        self.brightness
            .get(target)
            .filter(|display| display.compatible())?;
        let start = self.brightness_page() * self.brightness_capacity();
        self.brightness
            .displays
            .iter()
            .skip(start)
            .take(self.brightness_capacity())
            .position(|display| display.target == target)
            .map(track)
    }
    pub fn brightness_slider_value(&self, target: Target, x: i32) -> Option<u8> {
        let r = self.brightness_slider(target)?;
        Some(
            (((i64::from(x) - i64::from(r.0)) * 100 + i64::from(r.2 - 1) / 2) / i64::from(r.2 - 1))
                .clamp(0, 100) as u8,
        )
    }

    pub(super) fn brightness_strip(&self, p: &mut Paint) {
        let look = self.cfg.icons.widgets;
        let width = self.level_width(Widget::Brightness, look.light_level);
        let rect = R(0, 0, width, 40);
        p.bare(rect, Action::Open(Page::Brightness));
        let display = self
            .displays
            .get(self.brightness_display)
            .and_then(|screen| {
                let (x, y) = screen.midpoint();
                self.brightness
                    .target_at(screen.id, x, y)
                    .and_then(|target| self.brightness.get(target))
            });
        let color = if display.is_some() && !self.brightness.loading {
            p.t.ink
        } else {
            p.t.dim
        };
        let estimated = display
            .is_some_and(|d| d.pending.is_none() && matches!(d.status, Status::Unconfirmed(_)));
        let icon = p.level_slot(
            rect,
            self.cfg.widget_size(Widget::Brightness),
            look.light_level,
            display.and_then(Display::shown),
            estimated,
            color,
        );
        p.s.mark(icon, look.brightness.mark(), color);
    }

    pub(super) fn brightness_height(&self) -> i32 {
        let rows = self
            .brightness
            .displays
            .len()
            .clamp(1, self.brightness_capacity()) as i32;
        TOP + rows * ROW
            + self.brightness_footer()
            + if self.brightness_pages() > 1 {
                PAGER
            } else {
                0
            }
    }

    pub(super) fn brightness_card(&self, p: &mut Paint) {
        let t = p.t;
        p.header(crate::tr!(brightness_title));
        if self.brightness.loading {
            let label = crate::tr!(brightness_reading);
            let font = indicators::caption_size(p.s, label, 178, 13, 600);
            p.s.left(R(20, 52, 178, 32), label, font, 600, t.muted);
        } else {
            let link = Action::Detail(Detail::Daylight);
            let r = R(18, 52, 182, 32);
            p.button(r, link, t.surface, 16);
            let ink = if self.cfg.daylight.enabled {
                t.ink
            } else {
                t.dim
            };
            p.s.mark(R(30, 60, 16, 16), Mark::Clock, ink);
            let label = crate::tr!(daylight_short);
            let font = indicators::caption_size(p.s, label, 114, 13, 580);
            p.s.left(R(54, 52, 114, 32), label, font, 580, t.ink);
            let glyph = if self.cfg.daylight.enabled {
                Mark::Check
            } else {
                Mark::Right
            };
            p.s.mark(R(173, 60, 16, 16), glyph, ink);
        }
        self.refresh_button(
            p,
            R(213, 52, 125, 32),
            action(Command::Refresh),
            Some(crate::tr!(brightness_refresh)),
            self.brightness.loading,
        );

        let start = self.brightness_page() * self.brightness_capacity();
        if self.brightness.displays.is_empty() {
            p.s.fill(R(18, TOP, 320, ROW - 6), 11, t.surface);
            let message = if self.brightness.loading {
                crate::tr!(brightness_reading)
            } else if self.brightness.failed {
                crate::tr!(brightness_read_failed)
            } else {
                crate::tr!(brightness_no_displays)
            };
            p.s.center(R(29, TOP + 10, 298, 30), message, 14, 600, t.ink);
            p.s.center(
                R(29, TOP + 41, 298, 25),
                crate::tr!(brightness_read_only),
                11,
                450,
                t.dim,
            );
        } else {
            for (row, display) in self
                .brightness
                .displays
                .iter()
                .skip(start)
                .take(self.brightness_capacity())
                .enumerate()
            {
                self.brightness_row(p, display, start + row, row);
            }
        }
        let rows = self
            .brightness
            .displays
            .len()
            .clamp(1, self.brightness_capacity()) as i32;
        let mut y = TOP + rows * ROW;
        if self.brightness_pages() > 1 {
            let page = self.brightness_page();
            if page > 0 {
                let prev = R(18, y, 34, 27);
                p.bare(prev, action(Command::Page(page - 1)));
                p.s.center(prev, "‹", 21, 500, t.ink);
            }
            p.s.center(
                R(58, y, 240, 27),
                &format!("{} / {}", page + 1, self.brightness_pages()),
                12,
                500,
                t.dim,
            );
            if page + 1 < self.brightness_pages() {
                let next = R(304, y, 34, 27);
                p.bare(next, action(Command::Page(page + 1)));
                p.s.center(next, "›", 21, 500, t.ink);
            }
            y += PAGER;
        }
        if self.brightness_footer() > FOOTER {
            let linked = self.cfg.brightness_linked;
            let can_link = self.brightness.compatible_count() >= 2 || linked;
            let label = if can_link {
                crate::tr!(brightness_link)
            } else {
                crate::tr!(brightness_link_waiting)
            };
            let width = if can_link { 267 } else { 312 };
            let font = indicators::caption_size(p.s, label, width, 13, 500);
            p.s.left(
                R(22, y + 3, width, 34),
                label,
                font,
                500,
                if can_link { t.ink } else { t.dim },
            );
            if can_link {
                p.switch(R(22, y + 3, 312, 34), action(Command::ToggleLinked), linked);
            }
        }
    }

    fn brightness_row(&self, p: &mut Paint, display: &Display, number: usize, row: usize) {
        let t = p.t;
        let y = TOP + row as i32 * ROW;
        let enabled = !self.brightness.loading && display.compatible();
        p.s.fill(R(18, y, 320, ROW - 6), 11, t.surface);
        p.s.fill(R(29, y + 9, 23, 23), 11, t.raised);
        p.s.center(
            R(29, y + 9, 23, 23),
            &(number + 1).to_string(),
            11,
            650,
            t.ink,
        );
        let name = if self.cfg.private_view() || display.name.is_empty() {
            format!("{} {}", crate::tr!(brightness_display), number + 1)
        } else {
            display.name.clone()
        };
        p.s.left(R(60, y + 5, 199, 25), &name, 13, 600, t.ink);
        let value = level_label(Some(display));
        p.s.right(
            R(263, y + 5, 63, 26),
            &value,
            15,
            650,
            if enabled { t.ink } else { t.dim },
        );
        let status = if self.brightness.loading {
            crate::tr!(brightness_stale)
        } else if display.pending.is_some() {
            crate::tr!(brightness_applying)
        } else {
            match display.status {
                Status::Ready => match display.backend {
                    Backend::Ddc => "DDC/CI",
                    Backend::Internal => crate::tr!(brightness_internal),
                    Backend::None => crate::tr!(brightness_unsupported),
                },
                Status::Unconfirmed(_) => crate::tr!(brightness_unconfirmed),
                Status::Unsupported => crate::tr!(brightness_unsupported),
                Status::Ambiguous => crate::tr!(brightness_ambiguous),
                Status::Unavailable => crate::tr!(brightness_unavailable),
                Status::Failed => crate::tr!(brightness_write_failed),
                Status::Stale => crate::tr!(brightness_stale),
            }
        };
        let warning = matches!(display.status, Status::Failed | Status::Unavailable);
        p.s.left(
            R(60, y + 29, 266, 18),
            status,
            11,
            450,
            if warning { t.warning } else { t.dim },
        );
        if !self.brightness.loading && !display.compatible() {
            if display.status == Status::Unsupported
                && display.value.is_none()
                && display.backend == Backend::None
            {
                let help = crate::tr!(brightness_ddc_help);
                let font = indicators::caption_size(p.s, help, 296, 11, 500);
                p.s.center(R(30, y + 50, 296, 24), help, font, 500, t.dim);
            }
            return;
        }
        let line = track(row);
        let center_y = line.1 + line.3 / 2;
        p.s.fill(R(line.0, center_y - 3, line.2, 6), 3, t.raised);
        if let Some(value) = display.shown() {
            let x = line.0 + (i32::from(value) * (line.2 - 1) + 50) / 100;
            let color = if enabled { t.accent } else { t.dim };
            p.s.fill(R(line.0, center_y - 3, x - line.0, 6), 3, color);
            let focused = p.hover == Some(action(Command::Slider(display.target)));
            let radius = if focused { 7 } else { 5 };
            p.s.fill(
                R(x - radius, center_y - radius, radius * 2, radius * 2),
                radius,
                color,
            );
        }
        if enabled {
            p.target(line, action(Command::Slider(display.target)));
            for (x, delta, text) in [(25, -5, "−"), (304, 5, "+")] {
                let button = R(x, y + 49, 25, 28);
                if display
                    .shown()
                    .is_some_and(|value| (delta < 0 && value > 0) || (delta > 0 && value < 100))
                {
                    p.bare(button, action(Command::Step(display.target, delta)));
                    p.s.center(button, text, 19, 500, t.ink);
                } else {
                    p.s.center(button, text, 19, 500, t.dim);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_and_off_page_slider_targets_do_not_survive_refresh_or_paging() {
        let mut ui = Ui {
            max_height: 400,
            ..Default::default()
        };
        ui.brightness.epoch = 3;
        ui.brightness.displays = (1..=4)
            .map(|id| Display {
                target: Target { epoch: 3, id },
                value: Some(50),
                backend: Backend::Ddc,
                status: Status::Ready,
                ..Display::default()
            })
            .collect();
        let first = ui.brightness.displays[0].target;
        let fourth = ui.brightness.displays[3].target;
        assert!(ui.brightness_slider(first).is_some());
        assert!(ui.brightness_slider(fourth).is_none());
        let r = ui.brightness_slider(first).unwrap();
        assert_eq!(ui.brightness_slider_value(first, r.0), Some(0));
        assert_eq!(ui.brightness_slider_value(first, r.0 + r.2 - 1), Some(100));
        assert_eq!(ui.brightness_slider_value(first, i32::MIN), Some(0));
        assert_eq!(ui.brightness_slider_value(first, i32::MAX), Some(100));
        ui.brightness.page = ui.brightness_pages() - 1;
        assert!(ui.brightness_slider(first).is_none());
        assert!(ui.brightness_slider(fourth).is_some());
        ui.brightness.begin(4);
        assert!(ui.brightness_slider(fourth).is_none());
    }
}
