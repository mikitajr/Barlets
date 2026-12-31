use super::*;
const NOW: i64 = 1_798_538_400;
fn strip(ui: &Ui, w: Widget) -> Hits {
    let page = Some(Page::Strip(w));
    let (width, height) = ui.size(page);
    let mut surface = Surface::new(width, height, 96).unwrap();
    ui.draw(&mut surface, page, NOW, None)
}
fn preview(ui: &Ui, key: &Glance, dpi: u32) -> Vec<u32> {
    let (w, h) = ui.glance_size(key).unwrap();
    let mut s = Surface::new(w, h, dpi).unwrap();
    let hits = ui.draw_glance(&mut s, key, NOW, None);
    assert!(hits.contains(key.action()));
    assert_eq!(s.pixels()[0], 0);
    s.pixels().to_vec()
}
#[test]
fn the_hovered_profile_cannot_turn_into_its_neighbor() {
    let mut ui = Ui::demo(NOW);
    let mut copy = ui.data[0].clone();
    copy.profile = crate::quota::Profile::new("other", "Work");
    copy.rows[0].percent = Some(8.);
    ui.data.insert(1, copy);
    let keys = strip(&ui, Widget::Limits);
    let (r, key) = keys
        .3
        .iter()
        .find(|(_, id)| matches!(id,Glance::Limit(_,Some(name)) if name.as_ref()=="other"))
        .unwrap();
    assert_eq!(keys.glance(r.0, r.1).unwrap().1, *key);
    assert_ne!(keys.glance(r.0 - 1, 12).unwrap().1, *key);
    let before = preview(&ui, key, 120);
    ui.data[0].rows[0].percent = Some(11.);
    assert!(before == preview(&ui, key, 120));
    ui.data[1].rows[0].percent = Some(100.);
    assert!(before != preview(&ui, key, 120));
    ui.data.remove(1);
    assert!(ui.glance_size(key).is_none());
}
#[test]
fn accessory_keys_survive_reordering_and_player_buttons_use_their_own_card() {
    let mut ui = Ui::demo(NOW);
    ui.cfg.bluetooth = true;
    ui.accessories = (1..=2)
        .map(|id| crate::devices::bluetooth::Accessory {
            key: id,
            name: format!("Audio {id}"),
            percent: 12 + id as u8,
        })
        .collect();
    let devices = strip(&ui, Widget::Battery);
    let key = Glance::Bluetooth(2);
    assert!(devices.glance_bounds(&key).is_some());
    let before = preview(&ui, &key, 96);
    ui.accessories.reverse();
    assert!(before == preview(&ui, &key, 96));
    ui.accessories.remove(0);
    assert!(ui.glance_size(&key).is_none());
    let mut other = ui.track.clone();
    other.session_id = 7;
    other.revision = 33;
    other.title = "New".into();
    ui.players = vec![(ui.track.clone(), ui.timeline), (other, None)];
    let players = strip(&ui, Widget::Player);
    let r = players
        .0
        .iter()
        .find(|(_, a)| *a == Action::PlayerControl(33, Transport::Toggle))
        .unwrap()
        .0;
    assert_eq!(players.glance(r.0 + 1, 20).unwrap().1, Glance::Player(7));
    assert_ne!(
        ui.glance_size(&Glance::Player(1)),
        ui.glance_size(&Glance::Player(7))
    );
    for light in [false, true] {
        ui.cfg.light = light;
        for dpi in [96, 120, 144, 192] {
            for w in [
                Widget::Limits,
                Widget::Battery,
                Widget::Downloads,
                Widget::Player,
            ] {
                let hits = strip(&ui, w);
                assert!(!hits.3.is_empty());
                for (_, key) in hits.3 {
                    preview(&ui, &key, dpi);
                }
            }
        }
    }
}

#[test]
#[ignore = "writes synthetic item cards to target/previews"]
fn export_glances() {
    let dir = std::path::Path::new("target/previews");
    std::fs::create_dir_all(dir).unwrap();
    let mut ui = Ui::demo(NOW);
    let lang = std::env::var("BARLETS_PREVIEW_LANGUAGE")
        .ok()
        .and_then(|code| serde_json::from_value(serde_json::Value::String(code)).ok())
        .unwrap_or(crate::i18n::Language::Ru);
    crate::i18n::set_language(lang);
    ui.cfg.level_colors = true;
    sample::players(&mut ui, 3);
    ui.download.name = "Atlas 4K.mp4".into();
    ui.download.cover = Some(sample::cover(1));
    ui.download.stage = Stage::Receiving;
    ui.download.progress = crate::download::Progress {
        bytes: 88_300_000,
        total: Some(124_000_000),
        rate: 3_630_000,
        fraction: Some(0.712),
        ..Default::default()
    };
    for light in [true, false] {
        ui.cfg.light = light;
        let theme = if light { "light" } else { "dark" };
        for dpi in [96, 144, 192] {
            for widget in [
                Widget::Limits,
                Widget::Battery,
                Widget::Downloads,
                Widget::Player,
            ] {
                for (i, (_, key)) in strip(&ui, widget).3.iter().enumerate() {
                    let (w, h) = ui.glance_size(key).unwrap();
                    let mut s = Surface::new(w, h, dpi).unwrap();
                    ui.draw_glance(&mut s, key, NOW, None);
                    let file =
                        format!("glance-{widget:?}-{i}-{theme}-{dpi}.png").to_ascii_lowercase();
                    viewport_tests::save_preview(&s, light, &dir.join(file));
                }
            }
        }
    }
}

#[test]
#[ignore = "DirectWrite width audit for hover cards with synthetic data"]
fn translated_glances_fit_across_monitors() {
    use crate::i18n::{self, Language};
    let previous = i18n::language();
    let mut violations = std::collections::BTreeSet::new();
    let mut draws = 0;
    for lang in Language::ALL.into_iter().filter(|l| *l != Language::System) {
        i18n::set_language(lang);
        let mut ui = Ui::demo(NOW);
        ui.cfg.level_colors = true;
        sample::players(&mut ui, 3);
        ui.download.name = "Atlas 4K.mp4".into();
        ui.download.progress = crate::download::Progress {
            bytes: 88_300_000,
            total: Some(124_000_000),
            rate: 3_630_000,
            fraction: Some(0.712),
            ..Default::default()
        };
        let items: Vec<_> = [
            Widget::Limits,
            Widget::Battery,
            Widget::Downloads,
            Widget::Player,
        ]
        .into_iter()
        .flat_map(|w| strip(&ui, w).3)
        .collect();
        for (dpi, light) in [
            (96, false),
            (120, true),
            (144, false),
            (192, true),
            (240, false),
        ] {
            ui.cfg.light = light;
            for (_, key) in &items {
                let scenarios: &[(Stage, i64)] = match key {
                    Glance::Limit(..) => &[(Stage::Idle, NOW), (Stage::Idle, NOW + 3601)],
                    Glance::Download => &[
                        (Stage::Idle, NOW),
                        (Stage::Receiving, NOW),
                        (Stage::Paused, NOW),
                        (Stage::Done, NOW),
                    ],
                    _ => &[(Stage::Idle, NOW)],
                };
                for &(stage, now) in scenarios {
                    ui.download.stage = stage;
                    let (w, h) = ui.glance_size(key).unwrap();
                    let mut s = Surface::new(w, h, dpi).unwrap();
                    s.overflow = Some(Vec::new());
                    let hits = ui.draw_glance(&mut s, key, now, None);
                    assert!(hits.contains(key.action()));
                    for (rect, label, actual) in s.overflow.take().unwrap() {
                        violations.insert(format!(
                            "{lang:?} @ {dpi} {key:?} {actual}/{} {label}",
                            rect.2
                        ));
                    }
                    draws += 1;
                }
            }
        }
    }
    i18n::set_language(previous);
    let count = violations.len();
    let report = violations.into_iter().collect::<Vec<_>>().join("\n");
    eprintln!("{draws} hover cards, {count} lines wider than their slots.\n{report}");
    assert_eq!(count, 0);
}
