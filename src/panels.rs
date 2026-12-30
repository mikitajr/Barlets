//! All taskbars share the same data workers, popup and animation clock.
use super::*;

impl Host {
    fn refresh_displays(&mut self) {
        let desktop = native::Desktop::inspect();
        let count = desktop.displays.len();
        if self.ui.displays != desktop.displays || self.slots.len() != count {
            // A press on an old monitor number must never change a different one.
            self.labels.clear();
            if self.ui.detail == Detail::Screens {
                self.down = None;
                self.fly.focus = None;
                self.end_slide();
            }
            self.origin = self
                .ui
                .displays
                .get(self.origin)
                .and_then(|d| {
                    desktop
                        .displays
                        .iter()
                        .position(|v| d.id != 0 && v.id == d.id)
                })
                .unwrap_or_default();
            self.ui.displays.clone_from(&desktop.displays);
            self.ui.screen_page = self.ui.screen_page.min(self.ui.screen_pages() - 1);
            if self.ui.cfg.bind_displays(&self.ui.displays) {
                self.save();
            }
            for row in self.slots.iter_mut().skip(count) {
                for slot in row {
                    slot.destroy();
                }
            }
            self.slots.truncate(count);
            while self.slots.len() < count {
                let suffix = match self.slots.len() {
                    0 => String::new(),
                    1 => ".Second".into(),
                    i => format!(".Display{}", i + 1),
                };
                self.slots.push(
                    [
                        "Player",
                        "Metrics",
                        "Battery",
                        "Speed",
                        "Mixer",
                        "Microphone",
                        "Downloads",
                    ]
                    .map(|role| {
                        Window::slot(
                            format!("{}{suffix}.{role}", self.mode.class),
                            Some(procedure),
                        )
                    }),
                );
            }
        }
        self.desktop = desktop;
    }
    pub(super) fn widget_at(&self, screen: usize, item: Widget) -> &Window {
        &self.slots[screen][item as usize]
    }
    pub(super) fn any_visible(&self, item: Widget) -> bool {
        self.slots.iter().any(|row| row[item as usize].visible())
    }
    pub(super) fn repaint_widget(&self, item: Widget) {
        for row in &self.slots {
            row[item as usize].repaint();
        }
    }
    pub(super) fn layout(&mut self) {
        self.place_strips(true)
    }
    pub(super) fn arrange(&mut self) {
        self.place_strips(false)
    }
    fn place_strips(&mut self, inspect: bool) {
        if self.drag.is_some() {
            unsafe {
                SetTimer(self.control.raw, T_POSITION, 150, None);
            }
            return;
        }
        // Shell hooks invalidate the work areas. Internal visual changes may
        // use the current rails without synchronously querying Explorer.
        if inspect {
            self.refresh_displays();
            self.ui.light_bar = native::light_taskbar();
        }
        let dips = if self.desktop.bars.iter().any(Option::is_some) {
            self.ui.strip_widths()
        } else {
            Default::default()
        };
        // Allocate other taskbars first. Fall back only if no selected
        // destination could actually create and fit a copy of the widget.
        let mut placed = [false; barlets::layout::N];
        for idx in (0..self.desktop.bars.len()).rev() {
            let Some(bar) = self.desktop.bars[idx].as_ref() else {
                for slot in &mut self.slots[idx] {
                    slot.hide();
                }
                continue;
            };
            let cfg = &self.ui.cfg;
            let all = dips.map(|width| barlets::canvas::px(width, bar.dpi));
            let mut widths = cfg.screens.filter_on(idx, &self.ui.displays, all);
            if idx == 0 {
                for (i, &on_other) in placed.iter().enumerate() {
                    if !on_other {
                        widths[i] = all[i]
                    }
                }
            }
            let slots = bar
                .rail(barlets::layout::GAP)
                .arrange(widths, cfg.positions_on(idx, &self.ui.displays));
            for (i, width) in dips.into_iter().enumerate() {
                self.slots[idx][i].dock(bar, slots[i], (width, 40));
                if idx != 0 && widths[i] > 0 {
                    placed[i] |= self.slots[idx][i].visible();
                }
            }
        }
        if self.page.is_some() {
            self.place_card(false)
        }
        if self.ui.notice.is_some() {
            self.place_notice()
        }
        if inspect {
            self.exposure_changed();
        }
        self.schedule();
    }
    pub(super) fn place_card(&mut self, activate: bool) {
        let anchor = match self.page {
            Some(Page::Media | Page::Spotify) => Some(Widget::Player),
            Some(Page::Battery) => Some(Widget::Battery),
            Some(Page::Speed) => Some(Widget::Speed),
            Some(Page::Downloads) => Some(Widget::Downloads),
            Some(Page::Mixer) => Some(Widget::Mixer),
            Some(Page::Limits) => Some(Widget::Limits),
            _ => self.anchor,
        };
        // Once open, settings and the device card are a stable target. Even if a
        // change moves the underlying slot to another screen, keep this work area.
        let pinned = !activate
            && self.fly.visible()
            && matches!(
                self.page,
                Some(Page::Settings | Page::Battery | Page::Mixer | Page::Speed)
            );
        let target = if pinned {
            self.fly.rect()
        } else {
            let display = std::iter::once(self.origin)
                .filter(|&s| s < self.slots.len())
                .chain((0..self.slots.len()).filter(|&s| s != self.origin))
                .find(|&s| anchor.is_some_and(|item| self.widget_at(s, item).visible()));
            if let Some(s) = display {
                self.origin = s;
            }
            let mut r = match (display, anchor) {
                (Some(s), Some(w)) => self.widget_at(s, w).rect(),
                _ => native::tray_rect(self.control.raw),
            };
            let bar = display.unwrap_or(0);
            if let Some(Some(bar)) = self.desktop.bars.get(bar) {
                r.top = bar.bounds.top;
                r.bottom = bar.bounds.bottom;
            }
            r
        };
        let (info, scale) = native::monitor(POINT {
            x: (target.left + target.right) / 2,
            y: (target.top + target.bottom) / 2,
        });
        self.ui.max_height = barlets::canvas::dip(info.rcWork.bottom - info.rcWork.top, scale) - 24;
        self.ui.max_width = barlets::canvas::dip(info.rcWork.right - info.rcWork.left, scale) - 24;
        self.ui.scroll = self.ui.scroll.clamp(0, self.ui.max_scroll());
        let size = self.ui.size(self.page);
        let (point, dpi) = if pinned {
            let r = target;
            let dpi = scale;
            let mut point = POINT::default();
            let gap = barlets::canvas::px(8, dpi);
            let area = info.rcWork;
            point.x = r.left.clamp(
                area.left + gap,
                (area.right - gap - barlets::canvas::px(size.0, dpi)).max(area.left + gap),
            );
            point.y = r.top.clamp(
                area.top + gap,
                (area.bottom - gap - barlets::canvas::px(size.1, dpi)).max(area.top + gap),
            );
            if point.x == r.left
                && point.y == r.top
                && dpi == self.fly.dpi
                && r.right - r.left == barlets::canvas::px(size.0, dpi)
                && r.bottom - r.top == barlets::canvas::px(size.1, dpi)
            {
                self.fly.repaint();
                return;
            }
            (point, dpi)
        } else {
            native::flyout_position(target, size)
        };
        self.fly.show(
            point,
            size,
            dpi,
            activate && !self.mode.smoke && self.mode.sample.is_none(),
        );
    }
}
