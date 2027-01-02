use super::*;
use crate::{quota::Profile, view::tests::render};

const NOW: i64 = 1_798_538_400;
const CARD: Option<Page> = Some(Page::Limits);

// Forecast availability must never move a quota or force another page.
fn measured() -> Ui {
    let mut ui = Ui::demo(NOW);
    ui.demo = false;
    ui.cfg.level_colors = true;
    crate::view::tools_tests::trend(&mut ui);
    ui
}

#[test]
fn forecast_preserves_card_height_pagination_and_all_existing_targets() {
    use crate::insights::Command;
    let mut ui = measured();
    let pages = |ui: &Ui| {
        ui.pages()
            .into_iter()
            .map(|page| {
                page.into_iter()
                    .map(|g| (g.provider, g.start, g.count))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    for style in QuotaStyle::ALL {
        ui.cfg.quota_style = style;
        for height in [1200, 460, 315, 220] {
            ui.max_height = height;
            ui.cfg.quota_forecast = false;
            let base = pages(&ui);
            ui.cfg.quota_forecast = true;
            assert_eq!(pages(&ui), base, "{style:?}, screen height {height}");
            for (index, page) in base.iter().enumerate() {
                ui.group = index;
                let rows = page.iter().map(|g| g.2).sum::<usize>();
                ui.cfg.quota_forecast = false;
                let size = ui.size(CARD);
                let (_, before) = render(&ui, CARD, 96);
                ui.cfg.quota_forecast = true;
                assert_eq!(
                    ui.size(CARD),
                    size,
                    "forecast resized {style:?}, {rows} rows"
                );
                let (_, after) = render(&ui, CARD, 96);
                let detail = |a| matches!(a, Action::Insight(Command::Evidence(_)));
                assert_eq!(after.0.iter().filter(|e| detail(e.1)).count(), rows);
                assert_eq!(
                    after
                        .0
                        .into_iter()
                        .filter(|e| !detail(e.1))
                        .collect::<Vec<_>>(),
                    before.0
                );
            }
        }
    }
}

#[test]
fn forecast_hover_uses_the_row_and_its_header_only() {
    use crate::insights::Command;
    let mut ui = measured();
    for style in QuotaStyle::ALL {
        ui.cfg.quota_style = style;
        for (dpi, light, alerts) in [(96, false, true), (144, true, false), (192, false, false)] {
            ui.cfg.light = light;
            ui.cfg.reset_alerts = alerts;
            let (w, h) = ui.size(CARD);
            let (rest, hits) = render(&ui, CARD, dpi);
            let mut active = Surface::new(w, h, dpi).unwrap();
            let &(r, action) = hits
                .0
                .iter()
                .find(|e| matches!(e.1, Action::Insight(Command::Evidence(_))))
                .unwrap();
            let first = style.header();
            let end = first + style.height(2);
            assert!(
                r.1 >= first && r.1 + r.3 <= end && r.3 >= 22,
                "{style:?} {r:?}"
            );
            assert_eq!(hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(action));
            let hover_hits = ui.draw(&mut active, CARD, NOW, Some(action));
            assert_eq!(hits.0, hover_hits.0);
            let range = |y| crate::canvas::px(y, dpi) as usize * active.size().0;
            let provider = range(first)..range(r.1);
            let row = range(r.1)..range(r.1 + r.3);
            assert!(active.pixels()[provider.clone()] != rest.pixels()[provider]);
            assert!(active.pixels()[row.clone()] != rest.pixels()[row]);
            assert!(active.pixels()[..range(first)] == rest.pixels()[..range(first)]);
            assert!(active.pixels()[range(end)..] == rest.pixels()[range(end)..]);
            ui.draw(&mut active, CARD, NOW, None);
            assert!(active.pixels() == rest.pixels());
        }
    }
}

#[test]
fn an_expired_forecast_leaves_neither_a_trace_nor_a_hover_target() {
    use crate::insights::Command;
    let mut ui = measured();
    for style in QuotaStyle::ALL {
        ui.cfg.quota_style = style;
        ui.cfg.quota_forecast = true;
        let (mut chart, hits) = render(&ui, CARD, 96);
        let forecast = |a| matches!(a, Action::Insight(Command::Evidence(_)));
        let hover = hits.0.iter().find(|e| forecast(e.1)).unwrap().1;
        let stale = ui.draw(&mut chart, CARD, NOW + 901, Some(hover));
        assert!(!stale.0.iter().any(|e| forecast(e.1)));
        ui.cfg.quota_forecast = false;
        let (w, h) = ui.size(CARD);
        let mut plain = Surface::new(w, h, 96).unwrap();
        ui.draw(&mut plain, CARD, NOW + 901, None);
        assert!(chart.pixels() == plain.pixels());
    }
}

#[test]
#[ignore = "DirectWrite audit of compact usage and reminder hints"]
fn translated_forecast_hovers() {
    use crate::i18n::{self, Language};
    use crate::insights::Command;
    let prev = i18n::language();
    let mut bad = std::collections::BTreeSet::new();
    let mut ui = Ui::demo(NOW);
    ui.demo = false;
    ui.cfg.reset_alerts = false;
    // The sample now includes depletion, pace and balance at reset.
    ui.data[2].rows[0].reset = Some(NOW + 7200);
    crate::view::tools_tests::trend(&mut ui);
    let mut count = 0;
    for lang in Language::ALL {
        if lang == Language::System {
            continue;
        }
        i18n::set_language(lang);
        for style in QuotaStyle::ALL {
            ui.cfg.quota_style = style;
            for dpi in [96, 144] {
                let (mut s, hits) = render(&ui, CARD, dpi);
                let mut details = hits
                    .0
                    .iter()
                    .filter(|e| matches!(e.1, Action::Insight(Command::Evidence(_))));
                let pace = details.next().unwrap();
                let reset = details.nth(1).unwrap();
                let depleted = details.nth(2).unwrap();
                let bell = hits
                    .0
                    .iter()
                    .find(|e| matches!(e.1, Action::Insight(Command::Bell(_))))
                    .unwrap();
                for &(_, action) in [pace, reset, depleted, bell] {
                    s.overflow = Some(Vec::new());
                    ui.draw(&mut s, CARD, NOW, Some(action));
                    count += 1;
                    for (rect, label, actual) in s.overflow.take().unwrap() {
                        bad.insert(format!(
                            "{lang:?} {style:?} {dpi}: {label} {actual}/{}",
                            rect.2
                        ));
                    }
                }
            }
        }
    }
    i18n::set_language(prev);
    eprintln!("{count} quota hints, {} overflows", bad.len());
    assert!(
        bad.is_empty(),
        "{}",
        bad.into_iter().collect::<Vec<_>>().join("\n")
    );
}

fn profiles() -> Ui {
    let mut ui = Ui::demo(NOW);
    ui.demo = false;
    ui.clients.truncate(1);
    ui.data.truncate(1);
    ui.data[0].rows.truncate(1);
    ui.data[0].profile = Profile::new("alpha", "Work");
    ui.data[0].profile.as_mut().unwrap().active = true;
    let mut other = ui.data[0].clone();
    other.profile = Profile::new("beta", "Home");
    other.captured = NOW - 3601;
    other.rows[0].percent = Some(21.);
    ui.data.push(other);
    ui
}

#[test]
fn insight_bells_are_fresh_percentage_only_and_do_not_overlap_other_controls() {
    use crate::insights::Command;
    let mut ui = profiles();
    // With global alerts on, repeating a reminder in each row is redundant.
    assert!(ui.cfg.reset_alerts);
    assert!(
        !render(&ui, CARD, 96)
            .1
            .0
            .iter()
            .any(|(_, a)| matches!(a, Action::Insight(Command::Bell(_))))
    );
    ui.cfg.reset_alerts = false;
    for style in QuotaStyle::ALL {
        ui.cfg.quota_style = style;
        for (dpi, light) in [(96, false), (144, true), (192, false)] {
            ui.cfg.light = light;
            let (_, hits) = render(&ui, CARD, dpi);
            assert_eq!(
                hits.0
                    .iter()
                    .filter(|(_, action)| matches!(action, Action::Insight(Command::Bell(_))))
                    .count(),
                1
            );
            for (i, (r, action)) in hits.0.iter().enumerate() {
                for (other, second) in hits.0.iter().skip(i + 1) {
                    assert!(
                        r.0 + r.2 <= other.0
                            || other.0 + other.2 <= r.0
                            || r.1 + r.3 <= other.1
                            || other.1 + other.3 <= r.1,
                        "{style:?}: {action:?} {r:?} vs {second:?} {other:?}"
                    );
                }
            }
        }
    }
    ui.data[0].rows[0].amount = Some("12 USD".into());
    assert!(
        !render(&ui, CARD, 96)
            .1
            .0
            .iter()
            .any(|(_, action)| matches!(action, Action::Insight(Command::Bell(_))))
    );
}

#[test]
fn each_profile_has_its_own_label_value_and_age_but_only_one_refresh_target() {
    let mut ui = profiles();
    for style in QuotaStyle::ALL {
        ui.cfg.quota_style = style;
        assert_eq!(
            ui.limit_height(),
            style.header() + FOOT + 2 * style.height(1)
        );
        for (dpi, light) in [(96, false), (144, true)] {
            ui.cfg.light = light;
            let (before, hits) = render(&ui, CARD, dpi);
            let action = Action::Refresh(0);
            let check = |hits: &Hits| {
                let mut refresh = hits.0.iter().filter(|e| e.1 == action);
                let &(r, _) = refresh.next().expect("active profile");
                assert!(refresh.next().is_none());
                assert_eq!(hits.hit(r.0 + r.2 / 2, r.1 + r.3 / 2), Some(action));
            };
            check(&hits);
            let second_only = |ui: &Ui| {
                let (after, _) = render(ui, CARD, dpi);
                let top = crate::canvas::px(style.header() + style.height(1), dpi) as usize;
                let split = top * before.size().0;
                assert!(before.pixels()[..split] == after.pixels()[..split]);
                assert!(before.pixels()[split..] != after.pixels()[split..]);
            };
            let other = ui.data[1].clone();
            ui.data[1].profile.as_mut().unwrap().label = "Personal".into();
            second_only(&ui);
            ui.data[1] = other.clone();
            ui.data[1].rows[0].percent = Some(41.);
            second_only(&ui);
            ui.data[1] = other.clone();
            ui.data[1].captured = NOW;
            second_only(&ui);
            ui.data[1] = other;
            ui.refreshes.example(action);
            check(&render(&ui, CARD, dpi).1);
            ui.refreshes.cancel(action);
        }
    }
}

#[test]
fn current_profile_can_appear_after_a_read_only_profile() {
    let mut ui = profiles();
    ui.data.swap(0, 1);
    let action = Action::Refresh(0);
    ui.refreshes.example(action);
    let style = ui.cfg.quota_style;
    for anonymous in [false, true] {
        if anonymous {
            ui.data[1].profile = None;
        }
        let (_, hits) = render(&ui, CARD, 96);
        let mut buttons = hits.0.iter().filter(|e| e.1 == action);
        let (r, _) = buttons.next().expect("current profile");
        assert!(r.1 >= style.header() + style.height(1));
        assert!(buttons.next().is_none());
    }
    ui.commands[0] = false;
    assert!(!render(&ui, CARD, 96).1.0.iter().any(|e| e.1 == action));
}

#[test]
fn short_cards_page_all_profile_rows_and_keep_discovered_empty_sources() {
    let mut ui = profiles();
    ui.clients.push(CLIENTS[1].1);
    ui.max_height = 230;
    for (snapshot, count) in ui.data.iter_mut().zip([11, 7]) {
        snapshot.rows.resize(count, snapshot.rows[0].clone());
    }
    for style in QuotaStyle::ALL {
        ui.cfg.quota_style = style;
        let pages = ui.pages();
        let groups = pages.iter().flatten();
        assert_eq!(
            groups
                .clone()
                .filter(|g| g.provider == 1 && g.count == 0)
                .count(),
            1
        );
        assert_eq!(
            groups
                .clone()
                .filter(|g| g.provider == 0 && g.start == 0)
                .count(),
            2
        );
        assert_eq!(groups.map(|g| g.count).sum::<usize>(), 18);
        for page in 0..pages.len() {
            ui.group = page;
            assert!(ui.limit_height() <= ui.max_height);
        }
    }
}

#[test]
fn reset_clock_marks_only_fresh_high_balances_inside_the_last_day() {
    let mut ui = profiles();
    ui.data.truncate(1);
    ui.data[0].rows[0].label = "Неделя".into();
    ui.cfg.clock = false;
    // Both countdowns round up to one day. The clock is the only visual change.
    for style in QuotaStyle::ALL {
        ui.cfg.quota_style = style;
        for (age, percent, marked) in [(0, 50., false), (0, 50.1, true), (3601, 84., false)] {
            ui.data[0].captured = NOW - age;
            ui.data[0].rows[0].percent = Some(percent);
            ui.data[0].rows[0].reset = Some(NOW + 86_400);
            let (day, hits) = render(&ui, CARD, 120);
            ui.data[0].rows[0].reset = Some(NOW + 86_399);
            let (near, after) = render(&ui, CARD, 120);
            assert_eq!(
                hits.0
                    .iter()
                    .filter(|(_, action)| !matches!(action, Action::Insight(_)))
                    .collect::<Vec<_>>(),
                after
                    .0
                    .iter()
                    .filter(|(_, action)| !matches!(action, Action::Insight(_)))
                    .collect::<Vec<_>>()
            );
            assert_eq!(
                day.pixels() != near.pixels(),
                marked,
                "{style:?}, {age}, {percent}"
            );
        }
    }
    // Five-hour rolling limits never show the final-day clock marker.
    ui.data[0].captured = NOW;
    ui.data[0].rows[0].percent = Some(90.);
    for short in ["5 часов", "gemini-5h", "3p-5h"] {
        ui.data[0].rows[0].label = short.into();
        ui.data[0].rows[0].reset = Some(NOW + 3600);
        assert!(!ui.data[0].rows[0].reset_soon(NOW));
        assert_eq!(ui.data[0].rows[0].reminder_at(), None);
    }
}

#[test]
fn localized_reset_dates_and_countdowns_fit_beside_the_clock() {
    use crate::i18n::{self, Language};
    let previous = i18n::language();
    let mut ui = profiles();
    ui.data.truncate(1);
    let first = &mut ui.data[0].rows[0];
    first.label = "Неделя".into();
    first.reset = Some(NOW + 23 * 3600 + 59 * 60);
    first.percent = Some(100.);
    let other = first.clone();
    ui.data[0].rows.push(other);
    for style in QuotaStyle::ALL {
        ui.cfg.quota_style = style;
        let (width, height) = ui.size(CARD);
        for dpi in [96, 144, 192] {
            let mut s = Surface::new(width, height, dpi).unwrap();
            s.overflow = Some(Vec::new());
            for language in Language::ALL {
                i18n::set_language(language);
                for clock in [true, false] {
                    ui.cfg.clock = clock;
                    ui.draw(&mut s, CARD, NOW, None);
                    for (rect, label, actual) in s.overflow.as_mut().unwrap().drain(..) {
                        assert!(
                            rect.1 < style.header(),
                            "{style:?} {dpi} {language:?} {label} {actual}/{}",
                            rect.2
                        );
                    }
                }
            }
        }
    }
    i18n::set_language(previous);
}
