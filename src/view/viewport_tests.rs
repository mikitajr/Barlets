//! Off-screen Windows UI verification. No display mode changes or screen captures.
use super::*;
use crate::{
    canvas::{dip, px},
    i18n::{self, Language},
};

const NOW: i64 = 1_798_538_400;

fn settings_pages() -> impl Iterator<Item = (Section, Detail)> {
    Section::ALL
        .into_iter()
        .chain([Section::Alerts, Section::App])
        .map(|section| (section, Detail::Main))
        .chain([
            (Section::Panel, Detail::Screens),
            (Section::Panel, Detail::Visibility),
            (Section::Panel, Detail::Profiles),
            (
                Section::Appearance,
                Detail::Battery(crate::charge::Scope::Common),
            ),
            (Section::Appearance, Detail::LimitStyle(None)),
            (Section::Appearance, Detail::Daylight),
            (
                Section::Appearance,
                Detail::DeviceIcons(DeviceFamily::Controller, None),
            ),
            (Section::Devices, Detail::Bluetooth),
            (Section::Limits, Detail::Accounts),
            (Section::Player, Detail::Music),
            (Section::Player, Detail::PlayerLook),
            (Section::Downloads, Detail::History),
        ])
        .chain(super::settings::widget::EDITORS.map(|w| (Section::Appearance, Detail::Widget(w))))
        .chain(crate::updates::Release::ALL.map(|r| (Section::App, Detail::Release(r))))
}

#[test]
#[ignore = "DirectWrite width audit for every translation and sidebar layout"]
fn translated_control_widths() {
    let previous = i18n::language();
    let mut violations = std::collections::BTreeSet::new();
    let mut draws = 0;
    for language in Language::ALL {
        if language == Language::System {
            continue;
        }
        i18n::set_language(language);
        let mut ui = Ui::demo(NOW);
        ui.cfg.mixer = true;
        ui.data[0].profile =
            crate::quota::Profile::new("local-00000000000000000000000000000000", "#1");
        for (limit, dpi) in [(404, 96), (624, 120), (706, 144)] {
            ui.max_width = limit;
            let (w, h) = ui.size(Some(Page::Settings));
            let mut s = Surface::new(w, h, dpi).unwrap();
            s.overflow = Some(Vec::new());
            for can_back in [false, true] {
                ui.can_back = can_back;
                for (section, detail) in settings_pages() {
                    ui.section = section;
                    ui.detail = detail;
                    ui.draw(&mut s, Some(Page::Settings), NOW, None);
                    draws += 1;
                    for (rect, label, actual) in s.overflow.as_mut().unwrap().drain(..) {
                        violations.insert(format!(
                            "{section:?}/{detail:?} back={can_back} {language:?} at {limit}, {:?} {actual}/{} {label}",
                            (rect.0, rect.1),
                            rect.2
                        ));
                    }
                }
            }
        }
    }
    i18n::set_language(previous);
    let count = violations.len();
    let report = violations.into_iter().collect::<Vec<_>>().join("\n");
    eprintln!("{draws} layouts. {count} lines wider than their slots.\n{report}");
    assert_eq!(count, 0);
}

#[test]
fn settings_header_back_button_tracks_navigation_history() {
    let mut ui = Ui::demo(NOW);
    ui.data[0].profile = crate::quota::Profile::new("local-00000000000000000000000000000000", "#1");
    for (limit, side, pad) in [(706, 194, 26), (404, 62, 16)] {
        ui.max_width = limit;
        let (w, h) = ui.size(Some(Page::Settings));
        let mut s = Surface::new(w, h, 96).unwrap();
        let bx = side + pad;
        for section in [
            Section::Panel,
            Section::Player,
            Section::Devices,
            Section::Limits,
            Section::Sound,
            Section::Network,
            Section::Downloads,
        ] {
            ui.section = section;
            ui.detail = Detail::Main;
            ui.can_back = false;
            let without = ui.draw(&mut s, Some(Page::Settings), NOW, None);
            assert!(!without.contains(Action::Back), "{section:?} at {limit}");

            ui.can_back = true;
            let with = ui.draw(&mut s, Some(Page::Settings), NOW, None);
            assert!(with.contains(Action::Back), "{section:?} at {limit}");
            assert_eq!(
                with.hit(bx - 5 + 16, 20 + 16),
                Some(Action::Back),
                "{section:?} at {limit}"
            );
        }
        // General sub-sections preserve Action::GoTo(Section::General).
        ui.section = Section::App;
        ui.detail = Detail::Main;
        ui.can_back = true;
        let app = ui.draw(&mut s, Some(Page::Settings), NOW, None);
        assert_eq!(
            app.hit(bx - 5 + 16, 20 + 16),
            Some(Action::GoTo(Section::General))
        );
    }
}

/// Stress the longest supported keycaps, live recording and error labels.
#[test]
#[ignore = "DirectWrite width audit for hotkeys in all languages and window sizes"]
fn translated_hotkey_states() {
    use crate::shortcut::{Hotkey, HotkeyAction as A, Modifiers, Recording};
    let previous = i18n::language();
    let mut violations = std::collections::BTreeSet::new();
    let mut draws = 0;
    for language in Language::ALL.into_iter().filter(|l| *l != Language::System) {
        i18n::set_language(language);
        for (limit, dpi) in [(404, 96), (404, 192), (624, 120), (706, 144)] {
            let mut ui = Ui::demo(NOW);
            ui.max_width = limit;
            ui.section = Section::Hotkeys;
            for (i, action) in A::ALL.into_iter().enumerate() {
                ui.cfg.set_hotkey(
                    action,
                    Hotkey::from_parts(
                        true,
                        true,
                        true,
                        if i < 10 {
                            0x60 + i as u16
                        } else {
                            0x70 + i as u16 - 10
                        },
                    )
                    .unwrap(),
                );
            }
            let (w, h) = ui.size(Some(Page::Settings));
            let mut s = Surface::new(w, h, dpi).unwrap();
            s.overflow = Some(Vec::new());
            for state in 0..6 {
                ui.cfg.enable_hotkey(A::Downloads, state != 5);
                ui.cfg.enable_hotkey(A::Microphone, state != 4);
                ui.status = if state == 3 {
                    crate::tr!(hotkey_conflict, action = A::Microphone.title())
                } else {
                    String::new()
                };
                ui.key_unavailable[A::Battery as usize] = state == 0;
                ui.recording = matches!(state, 1..=3).then_some(Recording {
                    action: A::Microphone,
                    held: if state == 2 {
                        Modifiers {
                            ctrl: true,
                            alt: true,
                            shift: true,
                            win: false,
                        }
                    } else {
                        Modifiers::default()
                    },
                });
                let hits = ui.draw(&mut s, Some(Page::Settings), NOW, None);
                {
                    for a in A::ALL {
                        assert!(hits.contains(Action::RecordHotkey(a)));
                        assert!(hits.contains(Action::ToggleHotkey(a)));
                        assert_eq!(
                            hits.contains(Action::ClearHotkey(a)),
                            ui.recording.is_none_or(|r| r.action != a)
                        );
                    }
                }
                for &(R(x, y, w, h), a) in &hits.0 {
                    assert_eq!(
                        hits.hit(x + w / 2, y + h / 2),
                        Some(a),
                        "{language:?} at {limit} for {a:?}"
                    );
                }
                draws += 1;
                for (rect, label, actual) in s.overflow.as_mut().unwrap().drain(..) {
                    violations.insert(format!(
                        "{language:?} at {limit} / {dpi}, {:?} {actual}/{} {label}",
                        (rect.0, rect.1),
                        rect.2
                    ));
                }
            }
        }
    }
    i18n::set_language(previous);
    let count = violations.len();
    let report = violations.into_iter().collect::<Vec<_>>().join("\n");
    eprintln!("{draws} hotkey states. {count} lines wider than their slots.\n{report}");
    assert_eq!(count, 0);
}

/// Exercise controls that disappear or move when their parent switch changes.
/// Include multi-display cards on both sides of the three-to-four column break.
#[test]
#[ignore = "DirectWrite width audit for conditional controls, monitor pages and player buttons"]
fn conditional_control_widths() {
    use crate::screens::Display;
    let previous = i18n::language();
    let mut violations = std::collections::BTreeSet::new();
    let mut draws = 0;
    for language in Language::ALL {
        if language == Language::System {
            continue;
        }
        i18n::set_language(language);
        for (limit, dpi) in [(404, 96), (624, 120), (706, 144)] {
            let mut ui = Ui::demo(NOW);
            ui.max_width = limit;
            let mut check = |ui: &Ui, page: Page, branch: &str| {
                let (w, h) = ui.size(Some(page));
                let mut s = Surface::new(w, h, dpi).unwrap();
                s.overflow = Some(Vec::new());
                let hits = ui.draw(&mut s, Some(page), NOW, None);
                draws += 1;
                for (rect, label, actual) in s.overflow.take().unwrap() {
                    violations.insert(format!(
                        "{branch} {:?}/{:?} {language:?} at {limit}, {:?} {actual}/{} {label}",
                        ui.section,
                        ui.detail,
                        (rect.0, rect.1),
                        rect.2
                    ));
                }
                for &(R(x, y, w, h), a) in &hits.0 {
                    assert_eq!(
                        hits.hit(x + w / 2, y + h / 2),
                        Some(a),
                        "{language:?} {branch} {limit} {a:?}"
                    );
                }
            };
            ui.cfg.level_colors = true;
            ui.section = Section::Appearance;
            check(&ui, Page::Settings, "level colors");
            ui.section = Section::Panel;
            ui.cfg.mixer = true;
            ui.cfg.microphone = true;
            ui.cfg.speed = true;
            ui.cfg.downloads = true;
            ui.cfg.set_widget_size(Widget::Battery, Density::Compact);
            check(&ui, Page::Settings, "mixed taskbar sizes");
            ui.cfg.set_panel_scale(Density::Mini);
            check(&ui, Page::Settings, "mini taskbar");
            ui.cfg.set_panel_scale(Density::Full);
            check(&ui, Page::Settings, "regular taskbar");
            ui.cfg.level_colors = false;
            ui.cfg.battery = false;
            ui.cfg.media = false;
            ui.cfg.speed = false;
            ui.cfg.mixer = false;
            ui.cfg.microphone = false;
            ui.cfg.downloads = false;
            ui.cfg.ai = false;
            ui.cfg.check_updates = false;
            for section in Section::ALL
                .into_iter()
                .chain([Section::Alerts, Section::App])
            {
                ui.section = section;
                check(&ui, Page::Settings, "disabled");
            }
            ui.cfg.battery = true;
            ui.cfg.low_notice = false;
            ui.section = Section::Devices;
            check(&ui, Page::Settings, "threshold");
            ui.cfg.level_colors = true;
            check(&ui, Page::Settings, "hidden threshold");
            ui.cfg.level_colors = false;
            ui.section = Section::Panel;
            ui.detail = Detail::Screens;
            for total in [1usize, 3, 4, 5] {
                ui.displays = (0..total)
                    .map(|i| Display {
                        id: 100 + i as u64,
                        x: if i < 2 { -(i as i32) * 3840 } else { 3840 },
                        y: if i == 3 { -4320 } else { 0 },
                        width: if i == 0 { 5120 } else { 7680 },
                        height: 4320,
                        dpi,
                        taskbar: i != 2,
                    })
                    .collect();
                for index in 0..ui.screen_pages() {
                    ui.screen_page = index;
                    check(&ui, Page::Settings, "monitors");
                }
            }
            ui.detail = Detail::Main;
            ui.section = Section::Player;
            ui.cfg.media = true;
            for mode in [Density::Mini, Density::Full] {
                ui.cfg.set_widget_size(Widget::Player, mode);
                check(&ui, Page::Settings, "player buttons");
                ui.detail = Detail::PlayerLook;
                check(&ui, Page::Settings, "player look");
                ui.detail = Detail::Main;
            }
            ui.cfg.fit_title = true;
            ui.cfg.buttons.regular = crate::storage::PlayerButtons::PLAY_ONLY;
            ui.cfg.buttons.regular.play = false;
            ui.detail = Detail::PlayerLook;
            check(&ui, Page::Settings, "no player buttons");
            ui.detail = Detail::Main;
            for mode in [Density::Full, Density::Mini] {
                ui.cfg.set_widget_size(Widget::Limits, mode);
                ui.cfg.ai = true;
                ui.cfg.level_colors = true;
                ui.data[0].rows[0].percent = Some(19.9);
                ui.data[0].rows[1].percent = Some(39.9);
                check(&ui, Page::Strip(Widget::Limits), "fractional quota");
            }
        }
    }
    i18n::set_language(previous);
    let count = violations.len();
    let report = violations.into_iter().collect::<Vec<_>>().join("\n");
    eprintln!("{draws} conditional layouts. {count} lines wider than their slots.\n{report}");
    assert_eq!(count, 0);
}

/// Check actual DirectWrite ink, including fractional scale and localized dates.
fn history_alignment(ui: &Ui, dpi: u32) -> (f64, f64) {
    use crate::updates::Release;
    let page = Some(Page::Settings);
    let (w, h) = ui.size(page);
    let mut surface = Surface::new(w, h, dpi).unwrap();
    let hits = ui.draw(&mut surface, page, NOW, None);
    let row = |release| {
        hits.0
            .iter()
            .find(|e| e.1 == Action::Detail(Detail::Release(release)))
            .unwrap()
            .0
    };
    let at = |v| px(v, dpi);
    let pixel =
        |x: i32, y: i32| surface.pixels()[y as usize * surface.size().0 + x as usize] & 0xffffff;
    let R(x, y, w, h) = row(Release::ALL[0]);
    let center = y + h / 2;
    for dy in -1..=1 {
        for dx in -1..=1 {
            assert_eq!(
                pixel(at(x + 24 + dx), at(center + dy)),
                0xffffff,
                "white star"
            );
        }
    }
    let bg = pixel(at(x + 3), at(center));
    for dy in at(y + 6)..at(y + 22) {
        assert!(
            (at(x + 154)..at(x + w - 118)).all(|dx| pixel(dx, dy) == bg),
            "badge"
        );
    }
    let R(x, y, w, h) = row(Release::ALL[1]);
    let card = pixel(at(x + 3), at(y + h / 2));
    let ink_center = |left, right| {
        let mut ink = (at(y + 4)..at(y + h - 4))
            .filter(|&dy| (at(x + w - left)..at(x + w - right)).any(|dx| pixel(dx, dy) != card));
        let first = ink.next().expect("publication date or arrow is missing");
        let last = ink.next_back().unwrap();
        f64::from(first + last + 1) / 2.
    };
    let date = ink_center(86, 38);
    let arrow = ink_center(28, 12);
    let pane = pixel(at(x + 5), at(y + h + 8));
    for dy in at(y + h + 6)..at(y + h + 32) {
        assert!(
            (at(x + 2)..at(x + w - 2)).all(|dx| pixel(dx, dy) == pane),
            "channel footer"
        );
    }
    let dip = |offset: f64| offset.abs() * 96. / f64::from(dpi);
    let row_offset = dip(date - f64::from(at(y + h / 2)));
    let arrow_offset = dip(date - arrow);
    assert!(
        row_offset <= 2. && arrow_offset <= 2.,
        "date at {date}, arrow at {arrow}, {dpi} DPI"
    );
    (row_offset, arrow_offset)
}

#[test]
fn release_history_uses_a_white_star_centered_dates_and_no_channel_footer() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::App;
    for width in [404, 706] {
        ui.max_width = width;
        for light in [false, true] {
            ui.cfg.light = light;
            history_alignment(&ui, 96);
        }
    }
}

#[test]
#[ignore = "renders the update history across locales and fractional scales"]
fn localized_history_alignment() {
    let previous = i18n::language();
    let (mut count, mut row, mut arrow) = (0, 0_f64, 0_f64);
    for language in Language::ALL {
        if language == Language::System {
            continue;
        }
        i18n::set_language(language);
        let mut ui = Ui::demo(NOW);
        ui.section = Section::App;
        for dpi in [96, 108, 120, 132, 144, 168, 192, 216, 240, 288] {
            for width in [404, 624, 706] {
                ui.max_width = width;
                for light in [false, true] {
                    ui.cfg.light = light;
                    let (a, b) = history_alignment(&ui, dpi);
                    count += 1;
                    row = row.max(a);
                    arrow = arrow.max(b);
                }
            }
        }
    }
    i18n::set_language(previous);
    eprintln!(
        "{count} layouts. Date offset from row {row:.2} DIP max, from arrow {arrow:.2} DIP max."
    );
}

fn check_targets(ui: &mut Ui, surface: &mut Surface, dpi: u32) -> usize {
    let page = Some(Page::Settings);
    let (width, height) = ui.size(page);
    let mut missing = Vec::new();
    let mut count = 0;
    for scroll in (0..ui.max_scroll())
        .step_by((height - 212).max(16) as usize)
        .chain([ui.max_scroll()])
    {
        ui.scroll = scroll;
        let hits = ui.draw(surface, page, NOW, None);
        if count == 0 {
            missing.extend(hits.0.iter().map(|&(_, a)| a));
            count = missing.len();
        }
        for (index, &(r, action)) in hits.0.iter().enumerate() {
            if r.1 < hits.first_visible_y(index) || r.1 + r.3 > height {
                continue;
            }
            assert!(r.0 >= 0 && r.0 + r.2 <= width, "{action:?} {r:?} {width}");
            let scaled = r.scaled(dpi);
            let x = dip((scaled.left + scaled.right) / 2, dpi);
            let y = dip((scaled.top + scaled.bottom) / 2, dpi);
            assert_eq!(hits.hit(x, y), Some(action), "{dpi} dpi {r:?}");
            missing.retain(|a| *a != action);
        }
    }
    assert!(
        missing.is_empty(),
        "{:?} {:?} {width}x{height} {dpi} dpi {missing:?}",
        ui.section,
        ui.detail
    );
    count
}

fn desktop(ui: &mut Ui, width: i32, height: i32, dpi: u32) -> Surface {
    let work = height - px(48, dpi);
    ui.max_width = dip(width, dpi) - 24;
    ui.max_height = dip(work, dpi) - 24;
    let (w, h) = ui.size(Some(Page::Settings));
    assert!(px(w, dpi) <= width && px(h, dpi) <= work);
    Surface::new(w, h, dpi).unwrap()
}

#[test]
fn all_settings_controls_have_distinct_non_overlapping_hit_areas() {
    let mut ui = Ui::demo(NOW);
    ui.cfg.download_folder = Some(r"C:\My Files\Music".into());
    ui.cfg.mixer = true;
    ui.cfg.microphone = true;
    ui.cfg.speed = true;
    ui.cfg.fit_title = true;
    crate::view::sample::download_offers(&mut ui);
    for (width, dpi) in [(404, 96), (624, 120), (706, 144)] {
        ui.max_width = width;
        for (section, detail) in settings_pages() {
            ui.section = section;
            ui.detail = detail;
            ui.can_back = true;
            let hits = super::tests::disjoint_controls(&ui, dpi);
            for (index, (_, action)) in hits.0.iter().enumerate() {
                assert!(
                    !hits.0[..index].iter().any(|e| e.1 == *action),
                    "{section:?} {detail:?}: duplicate target {action:?}"
                );
            }
        }
    }
}

#[test]
fn direct_links_reveal_the_actual_editor_on_a_short_screen() {
    let mut ui = Ui::demo(NOW);
    ui.cfg.battery = true;
    for (from, to) in [
        (Section::Sound, Section::Hotkeys),
        (Section::Alerts, Section::Devices),
        (Section::Devices, Section::Panel),
        (Section::Player, Section::Panel),
    ] {
        ui.section = from;
        let action = ui.link_target(to).unwrap();
        ui.section = to;
        for height in [174, 288, 384, 440, 536] {
            ui.max_height = height;
            ui.scroll = ui.link_scroll(action);
            let (_, hits) = super::tests::render(&ui, Some(Page::Settings), 120);
            let r = hits.0.iter().find(|e| e.1 == action).unwrap().0;
            assert!(r.1 >= 0 && r.1 + r.3 <= height, "{height} {action:?} {r:?}");
        }
    }
}

#[test]
fn scrolled_content_cannot_paint_or_click_through_the_toolbar() {
    let mut ui = Ui::demo(NOW);
    ui.can_back = true;
    for (width, height, dpi) in [
        (404, 384, 96),
        (624, 390, 120),
        (706, 440, 144),
        (706, 468, 192),
    ] {
        ui.max_width = width;
        ui.max_height = height;
        for (section, detail) in [
            (Section::Panel, Detail::Main),
            (Section::Downloads, Detail::Main),
            (Section::Player, Detail::PlayerLook),
            (Section::Appearance, Detail::LimitStyle(None)),
        ] {
            ui.section = section;
            ui.detail = detail;
            ui.scroll = 0;
            let page = Some(Page::Settings);
            let (top, original) = super::tests::render(&ui, page, dpi);
            let (count, height) = original.5.unwrap();
            let size = top.size().0 * px(height, dpi) as usize;
            ui.scroll = ui.max_scroll();
            let (bottom, after) = super::tests::render(&ui, page, dpi);
            assert_eq!(original.0[..count], after.0[..count]);
            assert!(
                top.pixels()[..size] == bottom.pixels()[..size],
                "{width} {dpi} {section:?}"
            );
            for y in 0..height {
                for x in (0..width).step_by(4) {
                    assert_eq!(
                        original.hit(x, y),
                        after.hit(x, y),
                        "{section:?} {detail:?} {x} {y}"
                    );
                }
            }
        }
    }
}

#[test]
fn rail_stays_still_and_all_ten_destinations_fit_at_fractional_scales() {
    let mut ui = Ui::demo(NOW);
    for (width, height, dpi) in [
        (404, 384, 96),
        (624, 390, 144),
        (706, 440, 144),
        (706, 468, 192),
    ] {
        ui.max_width = width;
        ui.max_height = height;
        let mut baseline = Vec::new();
        for scroll in [0, ui.max_scroll() / 2, ui.max_scroll()] {
            ui.scroll = scroll;
            let (_, hits) = super::tests::render(&ui, Some(Page::Settings), dpi);
            let rail: Vec<_> = hits
                .0
                .into_iter()
                .filter(|(_, action)| matches!(action, Action::Tab(_)))
                .collect();
            assert_eq!(rail.len(), Section::ALL.len());
            for (r, _) in &rail {
                assert!(r.1 >= 0 && r.3 >= 28 && r.1 + r.3 <= height);
            }
            if baseline.is_empty() {
                baseline = rail;
            } else {
                assert_eq!(baseline, rail);
            }
        }
    }
}

#[test]
fn settings_controls_are_reachable_across_scaled_desktops() {
    let mut ui = Ui::demo(NOW);
    ui.cfg.speed = true;
    ui.cfg.microphone = true;
    ui.cfg.mixer = true;
    for &(width, height, dpi) in &[
        (1366, 768, 144),
        (1920, 1080, 120),
        (2560, 1440, 144),
        (3840, 2160, 192),
    ] {
        let mut surface = desktop(&mut ui, width, height, dpi);
        ui.section = Section::Panel;
        ui.detail = Detail::Main;
        // The three optional tools must remain reachable even at high DPI.
        let panel = check_targets(&mut ui, &mut surface, dpi);
        assert!(panel >= Section::ALL.len() + 2 * crate::layout::N + 5);
        ui.section = Section::Appearance;
        let style = check_targets(&mut ui, &mut surface, dpi);
        assert!(style > Section::ALL.len() + 2 + 2 + 2 + 12);
        for (section, detail) in [
            (Section::Panel, Detail::Visibility),
            (Section::Panel, Detail::Profiles),
            (Section::Hotkeys, Detail::Main),
            (Section::Player, Detail::Main),
            (Section::Limits, Detail::Main),
            (Section::Panel, Detail::Screens),
        ] {
            ui.section = section;
            ui.detail = detail;
            ui.cfg.set_smart(Widget::Battery, true);
            assert!(check_targets(&mut ui, &mut surface, dpi) > Section::ALL.len());
        }
        for detail in super::settings::widget::EDITORS
            .map(Detail::Widget)
            .into_iter()
            .chain([Detail::Daylight])
        {
            ui.section = Section::Appearance;
            ui.detail = detail;
            assert!(check_targets(&mut ui, &mut surface, dpi) > Section::ALL.len());
        }
        ui.section = Section::Panel;
        ui.detail = Detail::Screens;
        let saved = std::mem::take(&mut ui.displays);
        ui.displays = (1..=5)
            .map(|id| crate::screens::Display {
                id,
                width: 1920,
                height: 1080,
                dpi,
                taskbar: true,
                ..Default::default()
            })
            .collect();
        for screen_page in 0..ui.screen_pages() {
            ui.screen_page = screen_page;
            check_targets(&mut ui, &mut surface, dpi);
        }
        ui.screen_page = 0;
        ui.displays = saved;
    }
}

#[test]
#[ignore = "renders sample Display panels in target/scaled and exercises every settings section"]
fn export_scaled_desktops() {
    let previous = i18n::language();
    i18n::set_language(Language::Ru);
    let dir = std::path::Path::new("target/scaled");
    std::fs::create_dir_all(dir).unwrap();
    let mut report =
        String::from("width,height,dpi,window_width,window_height,scroll_dip,targets_per_theme\n");
    for (width, height, dpi) in [
        (1280, 720, 96),
        (1366, 768, 144),
        (1920, 1080, 120),
        (1920, 1080, 192),
        (2048, 1080, 96),
        (2560, 1440, 120),
        (2560, 1440, 144),
        (2560, 1600, 168),
        (3440, 1440, 144),
        (3840, 2160, 192),
        (1080, 1920, 192),
        (5120, 2880, 240),
    ] {
        let mut ui = Ui::demo(NOW);
        ui.cfg.speed = true;
        ui.cfg.microphone = true;
        ui.cfg.mixer = true;
        ui.cfg.set_panel_scale(Density::Mini);
        let mut surface = desktop(&mut ui, width, height, dpi);
        for light in [false, true] {
            ui.cfg.light = light;
            let mut count = 0;
            for (section, detail) in settings_pages() {
                ui.section = section;
                ui.detail = detail;
                count += check_targets(&mut ui, &mut surface, dpi);
                if section == Section::Panel && detail == Detail::Main {
                    let theme = if light { "light" } else { "dark" };
                    let filename = format!("{width}x{height}-{dpi}-{theme}");
                    if ui.max_scroll() > 0 {
                        save_preview(&surface, light, &dir.join(format!("{filename}-end.png")));
                        ui.scroll = 0;
                        ui.draw(&mut surface, Some(Page::Settings), NOW, None);
                    }
                    save_preview(&surface, light, &dir.join(format!("{filename}.png")));
                }
            }
            if !light {
                let (w, h) = surface.size();
                report.push_str(&format!(
                    "{width},{height},{dpi},{w},{h},{},{count}\n",
                    ui.max_scroll()
                ));
            }
        }
    }
    i18n::set_language(previous);
    std::fs::write(dir.join("matrix.csv"), &report).unwrap();
    eprintln!("{report}");
}

pub(super) fn save_preview(s: &Surface, light: bool, path: &std::path::Path) {
    let (w, h) = s.size();
    let f = std::fs::File::create(path).unwrap();
    let mut png = png::Encoder::new(f, w as u32, h as u32);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    let background = if light { 0xf6f6f6 } else { 0x202020 };
    let bytes: Vec<u8> = s
        .pixels()
        .iter()
        .map(|&p| {
            let alpha = p >> 24;
            let inv = 255 - alpha;
            (p & 0xffffff) + blend(0, background, inv as f32 / 255.)
        })
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
        .collect();
    png.write_header()
        .unwrap()
        .write_image_data(&bytes)
        .unwrap();
}
