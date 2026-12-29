//! Two sets of slots share the same data workers, popup and animation clock.
use super::*;
use barlets::{layout::ALL, screens::Route};

impl Host {
    pub(super) fn widget_at(&self, screen: Screen, item: Widget) -> &Window {
        &self.slots[screen as usize][item as usize]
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
        if self.drag.is_some() {
            unsafe {
                SetTimer(self.control.raw, T_POSITION, 150, None);
            }
            return;
        }
        self.desktop = native::Desktop::inspect();
        self.ui.displays = self.desktop.displays;
        let tray_only = self.ui.cfg.tray_only && self.tray.is_some();
        if !tray_only {
            self.ui.light_bar = native::light_taskbar();
        }
        let has_secondary = self.desktop.bars[1].is_some();
        // Allocate secondary first. If an assigned slot cannot fit or Windows
        // rejects a child, temporarily try that one slot on the primary too.
        for screen in [Screen::Secondary, Screen::Primary] {
            let idx = screen as usize;
            let Some(bar) = self.desktop.bars[idx].as_ref().filter(|_| !tray_only) else {
                for slot in &mut self.slots[idx] {
                    slot.hide();
                }
                continue;
            };
            let cfg = &self.ui.cfg;
            let all = self.ui.widths(bar.dpi);
            let mut widths = cfg.screens.filter(screen, has_secondary, all);
            if screen == Screen::Primary && has_secondary {
                for w in ALL {
                    if cfg.screens.route(w) == Route::Secondary
                        && !self.widget_at(Screen::Secondary, w).visible()
                    {
                        widths[w as usize] = all[w as usize]
                    }
                }
            }
            let slots = bar.rail(cfg.gap).arrange(widths, cfg.positions_for(screen));
            for (i, item) in ALL.into_iter().enumerate() {
                self.slots[idx][i].dock(bar, slots[i], self.ui.size(Some(Page::Strip(item))));
            }
        }
        if self.page.is_some() {
            self.place_card(false)
        }
        if self.ui.notice.is_some() {
            self.place_notice()
        }
        self.exposure_changed();
        self.schedule();
    }
    pub(super) fn place_card(&mut self, activate: bool) {
        let anchor = match self.page {
            Some(Page::Media | Page::Spotify) => Some(Widget::Player),
            Some(Page::Battery) => Some(Widget::Battery),
            Some(Page::Speed) => Some(Widget::Speed),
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
            let display = [self.origin, self.origin.other()]
                .into_iter()
                .find(|&s| anchor.is_some_and(|item| self.widget_at(s, item).visible()));
            if let Some(s) = display {
                self.origin = s;
            }
            let mut r = match (display, anchor) {
                (Some(s), Some(w)) => self.widget_at(s, w).rect(),
                _ => native::tray_rect(self.control.raw),
            };
            let bar = display.unwrap_or(Screen::Primary);
            if let Some(bar) = &self.desktop.bars[bar as usize] {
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
