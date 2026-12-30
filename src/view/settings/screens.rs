//! Per-widget placement is independent of whether the source is enabled.
use super::*;
use crate::screens::{NoticeScreen, Route};

fn label_size(s: &Surface, label: &str, width: i32, size: i32, weight: i32) -> i32 {
    (12..=size)
        .rev()
        .find(|&font| s.text_width(label, font, weight) + 2 <= width)
        .unwrap_or(11)
}

impl Ui {
    /// Number shown on an individual monitor by the Identify button.
    /// The caller presents the bitmap without activating a window.
    pub fn display_label(
        number: usize,
        d: crate::screens::Display,
        light: bool,
    ) -> Option<Surface> {
        let dpi = d.dpi.clamp(96, 768);
        let text = number.to_string();
        let size = (144, 114);
        let mut surface = Surface::new(size.0, size.1, dpi)?;
        let (bg, line, ink, muted) = if light {
            (0xfaf9f8, 0xdedddc, 0x15151a, 0x52525d)
        } else {
            (0x111115, 0x393940, 0xf6f6f7, 0xb4b4bc)
        };
        surface.clear(0);
        let r = R(0, 0, size.0, size.1);
        surface.fill(r, 24, line);
        surface.fill(r.inset(1), 23, bg);
        let point = (28..=64)
            .rev()
            .find(|&pt| surface.text_width(&text, pt, 700) < 132)
            .unwrap_or(26);
        surface.center(R(4, 4, 136, 77), &text, point, 700, ink);
        let resolution = crate::tr!(screen_resolution, width = d.width, height = d.height);
        surface.center(R(4, 78, 136, 23), &resolution, 14, 500, muted);
        surface.finish();
        Some(surface)
    }

    // Page size depends only on the space for readable labels. The
    // number of displays comes from Windows, independently of this page.
    fn screens_per_page(&self) -> usize {
        if self.settings_size().0 < 624 { 3 } else { 4 }
    }
    pub fn screen_pages(&self) -> usize {
        self.displays.len().div_ceil(self.screens_per_page()).max(1)
    }
    pub(super) fn screen_options(&self, p: &mut Paint, b: Body) {
        let t = p.t;
        let c = &self.cfg;
        let narrow = b.w < 386;
        let first = self.displays.first().copied().unwrap_or_default();
        let multiple = self.displays.len() > 2;
        let pages = self.screen_pages();
        let current = self.screen_page.min(pages - 1);
        let capacity = self.screens_per_page();
        let start = current * capacity;
        let count = if multiple {
            (self.displays.len() - start).min(capacity)
        } else {
            2
        };
        let columns = if pages > 1 { capacity } else { count };
        for i in start..start + count {
            let info = self.displays.get(i).copied().unwrap_or_default();
            let connected = info.connected();
            let title = if i == 0 {
                crate::tr!(screen_primary)
            } else if !connected || !first.connected() {
                crate::tr!(screen_secondary)
            } else {
                info.side(first)
            };
            let col = (i - start) as i32;
            let unit = |v: i32| (b.w + 8) * v / columns as i32;
            let width = unit(col + 1) - unit(col) - 8;
            let r = R(b.x + unit(col), b.y + 80, width, 62);
            p.s.fill(r, 16, t.surface);
            let ink = if connected { t.ink } else { t.dim };
            if multiple {
                let number = (i + 1).to_string();
                let label = crate::tr!(screen_resolution, width = info.width, height = info.height);
                // Four columns just above the sidebar breakpoint leave as little
                // as 88 DIPs per display. Stack the label instead of clipping it.
                let stacked = width < 104;
                let top = if stacked {
                    R(r.0 + (width - 22) / 2, r.1 + 4, 22, 18)
                } else {
                    R(r.0 + 9, r.1 + 9, 23, 22)
                };
                p.s.fill(top, 7, t.raised);
                p.s.center(
                    top,
                    &number,
                    label_size(p.s, &number, 22, 13, 700),
                    700,
                    ink,
                );
                if stacked {
                    p.s.center(
                        R(r.0 + 3, r.1 + 22, width - 6, 19),
                        title,
                        label_size(p.s, title, width - 6, 12, 600),
                        600,
                        ink,
                    );
                } else {
                    p.s.left(
                        R(r.0 + 38, r.1 + 8, width - 41, 24),
                        title,
                        label_size(p.s, title, width - 41, 13, 600),
                        600,
                        ink,
                    );
                }
                p.s.center(
                    if stacked {
                        R(r.0 + 3, r.1 + 40, width - 6, 18)
                    } else {
                        R(r.0 + 3, r.1 + 31, width - 6, 23)
                    },
                    &label,
                    label_size(p.s, &label, width - 6, 12, 500),
                    500,
                    if info.taskbar { t.muted } else { t.warning },
                );
                continue;
            }
            let x = r.0 + if narrow { 9 } else { 14 };
            let y = r.1 + 16;
            let display = R(x, y, if narrow { 30 } else { 34 }, 24);
            let center = x + display.2 / 2;
            p.s.fill(display, 6, if connected { t.muted } else { t.dim });
            p.s.fill(display.inset(2), 4, t.surface);
            p.s.center(display, if i == 0 { "1" } else { "2" }, 13, 700, ink);
            p.s.fill(R(center - 2, y + 23, 4, 5), 1, ink);
            p.s.fill(R(center - 8, y + 27, 16, 2), 1, ink);
            let l = x + display.2 + if narrow { 8 } else { 12 };
            let w = r.0 + width - l - 8;
            let status = if connected {
                let full = crate::tr!(
                    screen_scaled,
                    width = info.width,
                    height = info.height,
                    scale = (u64::from(info.dpi) * 100 + 48) / 96
                );
                if info.dpi > 0 && p.s.text_width(&full, 12, 500) + 2 <= w {
                    full
                } else {
                    crate::tr!(screen_resolution, width = info.width, height = info.height)
                }
            } else {
                crate::tr!(screen_disconnected).to_owned()
            };
            let title_font = label_size(p.s, title, w, b.text() + 1, 650);
            let status_font = label_size(p.s, &status, w, 12, 500);
            p.s.left(R(l, r.1 + 9, w, 23), title, title_font, 650, ink);
            p.s.left(
                R(l, r.1 + 31, w, 21),
                &status,
                status_font,
                500,
                if connected && !info.taskbar {
                    t.warning
                } else if connected {
                    t.muted
                } else {
                    t.dim
                },
            );
        }
        let rows = self.widget_rows();
        let mut fallback = false;
        let mut no_room = false;
        let label_width = b.w - b.width() - 32;
        for (i, (widget, label, mark, enabled)) in rows.into_iter().enumerate() {
            let y = 155 + 37 * i as i32;
            let a = |v| Action::Route(widget, v);
            let link = Action::WidgetSettings(widget);
            let ink = if enabled { t.ink } else { t.dim };
            let r = R(b.x, b.y + y, b.w - b.width() - 4, 34);
            p.target(r, link);
            let over = p.hover == Some(link);
            if over {
                p.s.fill(r, 12, t.surface)
            }
            p.s.mark(
                R(b.x + 3, b.y + y + 8, 18, 18),
                mark,
                if enabled { t.muted } else { t.dim },
            );
            // The checks still describe the saved destinations. Only an
            // affected widget gets a badge showing its current outcome.
            if enabled {
                let issue = if self.screen_no_room[widget as usize] {
                    no_room = true;
                    Some(("!", t.warning))
                } else if self.screen_fallback[widget as usize] {
                    fallback = true;
                    Some(("1", t.accent))
                } else {
                    None
                };
                if let Some((symbol, tone)) = issue {
                    let badge = R(b.x + 13, b.y + y + 18, 13, 13);
                    p.s.fill(badge, 7, tone);
                    p.s.center(badge, symbol, 10, 700, t.contrast);
                }
            }
            let font = label_size(p.s, label, label_width, b.text(), 500);
            p.s.left(R(b.x + 28, b.y + y, label_width, 34), label, font, 500, ink);
            let off = crate::tr!(screen_off);
            if !narrow
                && !enabled
                && p.s.text_width(label, font, 500) + p.s.text_width(off, 12, 500) + 18
                    <= label_width
            {
                p.s.right(
                    R(b.x, b.y + y, b.w - b.width() - 12, 34),
                    off,
                    12,
                    500,
                    t.dim,
                )
            }
            let route = &c.screens;
            if multiple {
                let col_w = |v: i32| (b.width() + 6) * v / columns as i32;
                for index in start..start + count {
                    let col = (index - start) as i32;
                    let r = R(
                        b.x + b.w - b.width() + col_w(col),
                        b.y + y + 2,
                        col_w(col + 1) - col_w(col) - 6,
                        30,
                    );
                    let on = route.selected(widget, index, &self.displays);
                    let number = (index + 1).to_string();
                    let ink = if on { t.contrast } else { t.muted };
                    p.button(
                        r,
                        Action::ToggleScreen(widget, index),
                        if on { t.accent } else { t.surface },
                        15,
                    );
                    if on && r.2 >= 47 && number.len() <= 2 {
                        let mid = r.0 + r.2 / 2;
                        p.s.mark(R(mid - 15, r.1 + 8, 14, 14), Mark::Check, ink);
                        p.s.center(R(mid, r.1, 18, r.3), &number, 13, 650, ink);
                    } else {
                        p.s.center(r, &number, 13, 600, ink);
                    }
                }
            } else {
                let selected = match (
                    route.selected(widget, 0, &self.displays),
                    route.selected(widget, 1, &self.displays),
                ) {
                    (true, true) => Some(Route::Both),
                    (true, false) => Some(Route::Primary),
                    (false, true) => Some(Route::Secondary),
                    (false, false) => None,
                };
                p.choices(
                    R(b.x + b.w - b.width(), b.y + y, b.width(), 34),
                    &[
                        ("1", a(Route::Primary)),
                        ("2", a(Route::Secondary)),
                        (crate::tr!(screen_both), a(Route::Both)),
                    ],
                    selected.map(a),
                );
            }
        }
        let n = Action::NoticeScreen;
        p.s.mark(R(b.x + 3, b.y + 425, 18, 18), Mark::Bell, t.muted);
        let label = crate::tr!(screen_notifications);
        let label = if narrow || p.s.text_width(label, b.text(), 500) + 2 > label_width {
            crate::tr!(screen_alerts)
        } else {
            label
        };
        let font = label_size(p.s, label, label_width, b.text(), 500);
        p.s.left(
            R(b.x + 28, b.y + 416, label_width, 36),
            label,
            font,
            500,
            t.ink,
        );
        let destination = c.screens.notice_index(&self.displays);
        if multiple {
            // Reserve a separate choice for following the cursor, on every page.
            let labels: [String; 4] = std::array::from_fn(|i| (start + i + 1).to_string());
            let mut options = [(crate::tr!(screen_cursor), n(NoticeScreen::Cursor)); 5];
            for i in 0..count {
                options[i] = (&labels[i], Action::NoticeDisplay(start + i));
            }
            p.choices(
                b.end(416, b.width()),
                &options[..=count],
                Some(destination.map_or(n(NoticeScreen::Cursor), Action::NoticeDisplay)),
            );
        } else {
            let which = if self.displays.get(1).is_some_and(|d| d.connected()) {
                match destination {
                    None => NoticeScreen::Cursor,
                    Some(1) => NoticeScreen::Secondary,
                    _ => NoticeScreen::Primary,
                }
            } else {
                c.screens.notice
            };
            p.choices(
                b.end(416, b.width()),
                &[
                    ("1", n(NoticeScreen::Primary)),
                    ("2", n(NoticeScreen::Secondary)),
                    (crate::tr!(screen_cursor), n(NoticeScreen::Cursor)),
                ],
                Some(n(which)),
            );
        }
        let y = b.y + 467;
        let width = if pages > 1 { b.w - 146 } else { b.w };
        if pages > 1 {
            let x = b.x + b.w - 136;
            if current > 0 {
                p.head_icon(
                    R(x, y, 34, 34),
                    Action::ScreenPage(current - 1),
                    Mark::Left,
                    18,
                );
            }
            p.s.center(
                R(x + 33, y, 70, 34),
                &format!("{} / {}", current + 1, pages),
                13,
                550,
                t.muted,
            );
            if current + 1 < pages {
                p.head_icon(
                    R(x + 102, y, 34, 34),
                    Action::ScreenPage(current + 1),
                    Mark::Right,
                    18,
                );
            }
        }
        let missing = (start..start + count).find(|&idx| {
            self.displays
                .get(idx)
                .is_some_and(|d| d.connected() && !d.taskbar)
        });
        if first.connected() {
            let identify = crate::tr!(screen_identify);
            let button_width = (p.s.text_width(identify, 13, 600) + 38)
                .clamp(108, 150)
                .min(width);
            let button = R(b.x, y, button_width, 36);
            p.button(button, Action::IdentifyScreens, t.surface, 18);
            p.s.center(
                button,
                identify,
                label_size(p.s, identify, button_width - 8, 13, 600),
                600,
                t.ink,
            );
        }
        if self.status.is_empty() {
            let missing = missing.map(|idx| crate::tr!(screen_no_taskbar, display = idx + 1));
            let notes = [
                no_room.then_some((crate::tr!(screen_no_room), t.warning)),
                fallback.then_some((crate::tr!(screen_fallback), t.muted)),
                missing.as_deref().map(|note| (note, t.muted)),
            ];
            let h = if notes.iter().flatten().count() > 1 {
                15
            } else {
                24
            };
            for (i, (note, tone)) in notes.into_iter().flatten().take(2).enumerate() {
                p.s.left(
                    R(b.x, b.y + 504 + i as i32 * h, b.w, h),
                    note,
                    label_size(p.s, note, b.w, 12, 500),
                    500,
                    tone,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_affected_screen_rows_and_footer_change_when_a_widget_cannot_fit() {
        use crate::screens::Display;
        let now = 1_798_538_400;
        let mut ui = Ui::demo(now);
        ui.detail = Detail::Screens;
        ui.cfg.media = true;
        ui.cfg.mixer = true;
        ui.displays = (1..=2)
            .map(|id| Display {
                id,
                width: 1920,
                height: 1080,
                taskbar: true,
                dpi: 96,
                ..Default::default()
            })
            .collect();
        ui.cfg
            .route_on(Widget::Player, Route::Secondary, &ui.displays);
        for (width, light) in [(404, false), (624, true)] {
            ui.max_width = width;
            ui.cfg.light = light;
            let (w, h) = ui.size(Some(Page::Settings));
            let draw = |ui: &Ui| {
                let mut s = Surface::new(w, h, 96).unwrap();
                let hits = ui.draw(&mut s, Some(Page::Settings), now, None);
                (s.pixels().to_vec(), hits.0)
            };
            let (normal, targets) = draw(&ui);
            let rows = |y: usize, h: usize| y * w as usize..(y + h) * w as usize;
            let player = rows(155, 34);
            let mixer = rows(155 + 37 * 4, 34);
            let note = rows(504, 24);
            ui.screen_fallback[Widget::Player as usize] = true;
            let (fallback, links) = draw(&ui);
            assert_eq!(targets, links);
            assert!(normal[player.clone()] != fallback[player.clone()]);
            assert!(normal[mixer.clone()] == fallback[mixer.clone()]);
            assert!(normal[note.clone()] != fallback[note.clone()]);
            ui.screen_fallback.fill(false);
            ui.screen_no_room[Widget::Player as usize] = true;
            let (full, links) = draw(&ui);
            assert_eq!(targets, links);
            assert!(normal[player.clone()] != full[player.clone()]);
            assert!(fallback[player.clone()] != full[player]);
            assert!(normal[mixer.clone()] == full[mixer]);
            assert!(normal[note.clone()] != full[note.clone()]);
            assert!(fallback[note.clone()] != full[note]);
            ui.screen_no_room.fill(false);
            assert!(normal == draw(&ui).0);
        }
    }

    #[test]
    fn identify_is_the_only_footer_control_when_all_screens_fit() {
        use crate::{canvas::px, screens::Display};
        let now = 1_798_538_400;
        let mut ui = Ui::demo(now);
        ui.detail = Detail::Screens;
        for (total, scale, light) in [(2, 96, false), (4, 144, true), (3, 192, false)] {
            ui.cfg.light = light;
            ui.displays = (0..total)
                .map(|i| Display {
                    id: 1 + i as u64,
                    x: 1920 * i,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    taskbar: true,
                    dpi: scale,
                })
                .collect();
            let (w, h) = ui.size(Some(Page::Settings));
            let mut s = Surface::new(w, h, scale).unwrap();
            let hits = ui.draw(&mut s, Some(Page::Settings), now, None);
            let &(r, _) = hits
                .0
                .iter()
                .find(|(_, a)| *a == Action::IdentifyScreens)
                .unwrap();
            assert_eq!(
                hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2),
                Some(Action::IdentifyScreens)
            );
            let x = px(r.0 + r.2 + 8, scale) as usize;
            let right = px(w - 26, scale) as usize;
            let top = px(r.1, scale) as usize;
            let bottom = px(r.1 + r.3, scale) as usize;
            let stride = s.size().0;
            let background = s.pixels()[top * stride + x];
            assert!(x < right);
            for row in top..bottom {
                assert!(
                    s.pixels()[row * stride + x..row * stride + right]
                        .iter()
                        .all(|&pixel| pixel == background),
                    "unexpected decoration beside Identify for {total} displays"
                );
            }
        }
    }

    #[test]
    fn all_display_choices_are_reachable_in_wide_and_compact_windows() {
        use crate::screens::Display;
        let mut ui = Ui::demo(1_798_538_400);
        ui.detail = Detail::Screens;
        for (total, screen_width, scale) in [
            (3, 404, 120),
            (4, 706, 96),
            (5, 706, 192),
            (9, 404, 144),
            (19, 706, 120),
        ] {
            ui.max_width = screen_width;
            ui.displays = (0..total)
                .map(|i| Display {
                    id: 100 + i as u64,
                    x: 1920 * i as i32,
                    y: 0,
                    width: 1920,
                    height: 1080,
                    dpi: scale,
                    taskbar: i != 2,
                })
                .collect();
            let (w, h) = ui.size(Some(Page::Settings));
            let mut s = Surface::new(w, h, scale).unwrap();
            let mut seen = vec![[false; crate::layout::N]; total];
            let mut notices = vec![false; total];
            for index in 0..ui.screen_pages() {
                ui.screen_page = index;
                let hits = ui.draw(&mut s, Some(Page::Settings), 1_798_538_400, None);
                let mut forward = false;
                let mut back = false;
                for &(r, action) in &hits.0 {
                    assert_eq!(
                        hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2),
                        Some(action),
                        "{total} at {index}: {action:?}"
                    );
                    assert!(r.0 >= 0 && r.1 >= 0 && r.0 + r.2 <= w && r.1 + r.3 <= h);
                    match action {
                        Action::ToggleScreen(widget, i) => {
                            let slot = &mut seen[i][widget as usize];
                            assert!(!*slot);
                            *slot = true;
                        }
                        Action::NoticeDisplay(i) => {
                            assert!(!notices[i]);
                            notices[i] = true;
                        }
                        Action::ScreenPage(p) if p == index + 1 => forward = true,
                        Action::ScreenPage(p) if p + 1 == index => back = true,
                        Action::ScreenPage(_) => panic!("page skipped"),
                        _ => {}
                    }
                }
                assert_eq!(forward, index + 1 < ui.screen_pages());
                assert_eq!(back, index > 0);
            }
            assert!(seen.iter().flatten().all(|v| *v));
            assert!(notices.iter().all(|v| *v));
        }
    }

    #[test]
    fn monitor_cards_are_informational_and_routes_keep_their_hit_targets() {
        let mut ui = Ui::demo(1_798_538_400);
        ui.detail = Detail::Screens;
        for width in [404, 706] {
            ui.max_width = width;
            let (w, h) = ui.size(Some(Page::Settings));
            let mut s = Surface::new(w, h, 144).unwrap();
            let hits = ui.draw(&mut s, Some(Page::Settings), 1_798_538_400, None);
            let left = ui.settings_pane().0;
            assert!(
                hits.0
                    .iter()
                    .all(|(r, _)| r.0 < left || r.1 < 80 || (155..452).contains(&r.1))
            );
            if width == 706 {
                assert_eq!(
                    hits.hit(550, 174),
                    Some(Action::Route(Widget::Player, Route::Secondary))
                );
                assert_eq!(
                    hits.hit(640, 248),
                    Some(Action::Route(Widget::Battery, Route::Both))
                );
                assert_eq!(
                    hits.hit(550, 397),
                    Some(Action::Route(Widget::Downloads, Route::Secondary))
                );
                assert_eq!(
                    hits.hit(550, 434),
                    Some(Action::NoticeScreen(NoticeScreen::Secondary))
                );
            }
        }
    }
}
