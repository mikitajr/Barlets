use super::*;
use crate::{quota::Profile, view::tests::render};

const NOW: i64 = 1_798_538_400;
const CARD: Option<Page> = Some(Page::Limits);

fn profiles() -> Ui {
    let mut ui = Ui::demo(NOW);
    ui.demo = false;
    ui.clients.truncate(1);
    ui.data.truncate(1);
    ui.data[0].rows.truncate(1);
    ui.data[0].profile = Some(Profile {
        id: "alpha".into(),
        label: "Work".into(),
        hint: None,
        active: true,
    });
    let mut other = ui.data[0].clone();
    other.profile = Profile::new("beta", "Home");
    other.captured = NOW - 3601;
    other.rows[0].percent = Some(21.);
    ui.data.push(other);
    ui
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
            assert_eq!(hits.0, after.0);
            assert_eq!(
                day.pixels() != near.pixels(),
                marked,
                "{style:?}, {age}, {percent}"
            );
        }
    }
}

#[test]
fn localized_reset_dates_and_countdowns_fit_beside_the_clock() {
    use crate::i18n::{self, Language};
    let previous = i18n::language();
    let mut ui = profiles();
    ui.data.truncate(1);
    let first = &mut ui.data[0].rows[0];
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
