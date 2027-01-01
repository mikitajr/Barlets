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
        if self.drag.is_some() || self.card_drag.is_some() {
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
        let mut placement = barlets::screens::StripPlacement::default();
        for idx in (0..self.desktop.bars.len()).rev() {
            let Some(bar) = self.desktop.bars[idx].as_ref() else {
                for slot in &mut self.slots[idx] {
                    slot.hide();
                }
                continue;
            };
            let all = dips.map(|width| barlets::canvas::px(width, bar.dpi));
            let alternatives = self.ui.group_widths();
            let smaller = alternatives.map(|w| barlets::canvas::px(w, bar.dpi));
            let (slots, player_width) = placement.arrange_group(
                &self.ui.cfg,
                &self.ui.displays,
                idx,
                bar.rail(barlets::layout::GAP),
                all,
                &smaller[1..],
            );
            let mut dips = dips;
            if let Some(i) = smaller.iter().position(|&w| w == player_width) {
                dips[Widget::Player as usize] = alternatives[i];
            }
            for (i, width) in dips.into_iter().enumerate() {
                let slot = &mut self.slots[idx][i];
                slot.dock(bar, slots[i], (width, 40));
                if slots[i].is_some() {
                    placement.docked(idx, i, || slot.visible());
                }
            }
        }
        self.check_glance();
        self.ui.screen_fallback = placement.fallback;
        self.ui.screen_no_room = placement.no_room;
        if self.page.is_some() {
            self.place_card(false)
        }
        self.place_volume();
        if self.ui.notice.is_some() {
            self.place_notice()
        }
        if inspect {
            self.exposure_changed();
        }
        self.schedule();
    }
    pub(super) fn place_card(&mut self, activate: bool) {
        self.present_card(activate, false)
    }
    pub(super) fn present_card(&mut self, activate: bool, from_glance: bool) {
        if self.fly.expanding() {
            return;
        }
        let anchor = match self.page {
            Some(Page::Media) => Some(Widget::Player),
            Some(Page::Battery) => Some(Widget::Battery),
            Some(Page::Speed) => Some(Widget::Speed),
            Some(Page::Downloads) => Some(Widget::Downloads),
            Some(Page::Mixer) => Some(Widget::Mixer),
            Some(Page::Limits) => Some(Widget::Limits),
            _ => self.anchor,
        };
        // Once open, settings and the device card are a stable target. Even if a
        // change moves the underlying slot to another screen, keep this work area.
        let pinned = self.fly.visible()
            && !from_glance
            && (self.card_dragged
                || (!activate
                    && matches!(
                        self.page,
                        Some(Page::Settings | Page::Battery | Page::Mixer | Page::Speed)
                    )));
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
                _ if self.origin > 0 && self.origin < self.ui.displays.len() => {
                    // A shortcut may target a hidden widget or Settings. Keep the
                    // fallback above this monitor, even when it has no taskbar.
                    let d = self.ui.displays[self.origin];
                    let x = d.x + d.width / 2;
                    let y = d.y + d.height - 1;
                    RECT {
                        left: x,
                        right: x,
                        top: y,
                        bottom: y,
                    }
                }
                _ => native::tray_rect(self.control.raw),
            };
            let bar = display.unwrap_or(self.origin);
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
        native::placement::constrain(&mut self.ui, info.rcWork, scale);
        let size = self.ui.size(self.page);
        let (point, dpi) = native::placement::place(info.rcWork, scale, target, size, pinned);
        if pinned
            && point.x == target.left
            && point.y == target.top
            && dpi == self.fly.dpi
            && target.right - target.left == barlets::canvas::px(size.0, dpi)
            && target.bottom - target.top == barlets::canvas::px(size.1, dpi)
        {
            self.fly.repaint();
            return;
        }
        let focus = activate && !self.mode.smoke && self.mode.sample.is_none();
        if from_glance && self.system_motion {
            let key = self.glance.active_key().cloned();
            if let Some(preview) = self.glance.window.as_mut() {
                if preview.render_pending() || !preview.visible() {
                    preview.paint_glance(&self.ui, key.as_ref(), now());
                }
                if let Some(page) = self.page
                    && self
                        .fly
                        .expand_from(preview, &self.ui, page, (point, dpi), focus)
                {
                    self.start_expansion();
                    return;
                }
            }
        }
        self.fly.show(point, size, dpi, focus);
        if from_glance {
            self.fly.paint(&self.ui, self.page, now());
            self.refresh_clock();
        }
    }
}
