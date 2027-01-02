//! Dependent options must leave the hit map as well as the visible layout.
use super::{tests::disjoint_controls, *};
use crate::updates::{Activity, Check, Release, Version};

const NOW: i64 = 1_798_538_400;

fn options(ui: &Ui) -> Vec<Action> {
    disjoint_controls(ui, 120)
        .0
        .into_iter()
        .map(|(_, a)| a)
        .collect()
}

#[test]
fn disabling_checks_keeps_manual_actions_and_closes_the_gap_in_history() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::App;
    ui.program
        .record
        .complete(Check::Release(Version::parse("999.9.9").unwrap()));
    for width in [404, 624, 706] {
        ui.max_width = width;
        for (installed, portable) in [(true, false), (false, true), (false, false)] {
            ui.program.installed = installed;
            ui.program.portable = portable;
            for activity in [Activity::Idle, Activity::Checking] {
                ui.program.activity = activity;
                ui.cfg.check_updates = true;
                let before = disjoint_controls(&ui, 144);
                let locate = |hits: &Hits, a| hits.0.iter().find(|it| it.1 == a).unwrap().0;
                let history = Action::Detail(Detail::Release(Release::ALL[0]));
                ui.cfg.check_updates = false;
                let after = disjoint_controls(&ui, 144);
                assert!(!after.0.iter().any(|e| e.1 == Action::Automatic));
                assert_eq!(
                    locate(&before, Action::UpdateChecks),
                    locate(&after, Action::UpdateChecks)
                );
                assert_eq!(locate(&after, history).1 + 48, locate(&before, history).1);
                for action in [
                    Action::CheckNow,
                    Action::InstallUpdate,
                    Action::OpenRelease,
                    Action::Releases,
                ] {
                    assert_eq!(
                        before.0.iter().any(|e| e.1 == action),
                        after.0.iter().any(|e| e.1 == action)
                    );
                }
            }
        }
    }
}

#[test]
fn updater_repair_is_reserved_for_incomplete_stable_copies() {
    let mut ui = Ui::demo(NOW);
    ui.demo = false;
    ui.program = Default::default();
    ui.section = Section::App;
    ui.cfg.check_updates = true;
    ui.cfg.auto_install = true;
    for (width, dpi) in [(404, 96), (624, 144), (706, 192)] {
        ui.max_width = width;
        for light in [false, true] {
            ui.cfg.light = light;
            let hits = disjoint_controls(&ui, dpi);
            for action in [
                Action::CheckNow,
                Action::UpdateChecks,
                Action::Automatic,
                Action::InstallUpdate,
                Action::DeferUpdate,
                Action::OpenRelease,
            ] {
                assert!(!hits.contains(action));
            }
            assert!(hits.contains(Action::Detail(Detail::Release(Release::ALL[0]))));
            let (link, _) = hits.0.iter().find(|e| e.1 == Action::Releases).unwrap();
            // Preview history follows the card directly. Only a genuinely
            // incomplete package needs room for the repair instructions.
            assert_eq!(link.1 < 250, crate::storage::PREVIEW);
        }
    }
}

#[test]
fn notification_options_follow_the_actual_sources() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Alerts;
    for (helper, checks, managed, auto, offered) in [
        (true, true, true, false, true),
        (true, false, true, false, false),
        (true, true, true, true, false),
        (true, true, false, true, true),
        (false, true, true, false, false),
    ] {
        ui.program.helper = helper;
        ui.program.installed = managed;
        ui.cfg.check_updates = checks;
        ui.cfg.auto_install = auto;
        for battery in [true, false] {
            ui.cfg.battery = battery;
            ui.cfg.low_notice = false;
            ui.section = Section::Alerts;
            let controls = options(&ui);
            assert_eq!(controls.contains(&Action::ReleaseNotice), offered);
            assert!(!controls.contains(&Action::LowNotice));
            ui.section = Section::Devices;
            let devices = options(&ui);
            assert_eq!(devices.contains(&Action::LowNotice), battery);
            // The threshold also drives the low-battery colour. The timer and
            // corner are shared by other toasts and the preview.
            assert_eq!(devices.contains(&Action::Low(20)), battery);
            assert!(controls.contains(&Action::NoticeDuration(8)));
            assert!(controls.contains(&Action::NoticeCorner(ui.cfg.corner)));
            assert!(controls.contains(&Action::TestNotice));
        }
    }
}

#[test]
fn level_colors_hide_only_the_unused_controls() {
    let mut ui = Ui::demo(NOW);
    for width in [404, 624, 706] {
        ui.max_width = width;
        for enabled in [false, true, false] {
            ui.section = Section::Appearance;
            ui.cfg.level_colors = enabled;
            let hits = disjoint_controls(&ui, 144);
            for mode in [false, true] {
                let action = Action::LevelColors(mode);
                assert!(hits.contains(action));
                assert_eq!(hits.slide(action, None).is_some(), mode != enabled);
            }
            for color in crate::model::Accent::ALL {
                assert_eq!(hits.contains(Action::Accent(color)), !enabled);
            }
            assert!(hits.contains(Action::Detail(Detail::Battery(
                crate::charge::Scope::Common
            ))));
            assert!(hits.contains(Action::Detail(Detail::LimitStyle(None))));
            ui.section = Section::Devices;
            for notify in [false, true] {
                ui.cfg.low_notice = notify;
                let alerts = options(&ui);
                assert_eq!(alerts.contains(&Action::Low(30)), notify || !enabled);
                assert!(alerts.contains(&Action::LowNotice));
                assert!(!alerts.contains(&Action::TestNotice));
            }
        }
    }
}

/// A preview or link may repeat. A preference must have one editor.
/// Inspect the rendered actions, so a duplicate in a different page is caught.
#[test]
fn settings_have_one_editor_per_preference() {
    use crate::shortcut::HotkeyAction as Key;
    let mut ui = Ui::demo(NOW);
    ui.cfg.bluetooth = true;
    ui.cfg.check_updates = true;
    ui.cfg.mixer = true;
    ui.cfg.speed = true;
    ui.cfg.microphone = true;
    ui.cfg.downloads = true;
    ui.cfg.fit_title = true;
    let mut owners: Vec<(Action, Section, Detail)> = Vec::new();
    let mut duplicates = Vec::new();
    for (section, detail) in Section::ALL
        .into_iter()
        .chain([Section::Alerts, Section::App])
        .map(|s| (s, Detail::Main))
        .chain([
            (Section::Panel, Detail::Screens),
            (Section::Devices, Detail::Bluetooth),
            (Section::Player, Detail::Music),
            (Section::Player, Detail::PlayerLook),
            (Section::Limits, Detail::Accounts),
            (Section::Downloads, Detail::History),
        ])
    {
        ui.section = section;
        ui.detail = detail;
        for action in options(&ui) {
            // Navigation, immediate commands and refreshes can be accessed from multiple places.
            if matches!(
                action,
                Action::Tab(_)
                    | Action::Detail(_)
                    | Action::Open(_)
                    | Action::GoTo(_)
                    | Action::StyleFor(_)
                    | Action::WidgetSettings(_)
                    | Action::Back
                    | Action::Close
                    | Action::ReadDevices
                    | Action::RefreshMusic
                    | Action::Refresh(_)
                    | Action::Rescan
                    | Action::Mute(_)
                    | Action::Download(_)
            ) {
                continue;
            }
            if let Some((_, prev, page)) = owners.iter().find(|(a, _, _)| *a == action) {
                duplicates.push(format!(
                    "{action:?} in {prev:?}/{page:?} and {section:?}/{detail:?}"
                ));
            }
            owners.push((action, section, detail));
        }
    }
    assert!(duplicates.is_empty(), "{}", duplicates.join("\n"));
    for (action, section, detail) in [
        (Action::PlayerArtist, Section::Player, Detail::Main),
        (Action::PlayerTitle, Section::Player, Detail::Main),
        (Action::MultiplePlayers, Section::Player, Detail::Main),
        (Action::MediaProgress, Section::Player, Detail::Main),
        (Action::Bluetooth, Section::Devices, Detail::Main),
        (
            Action::RecordHotkey(Key::Microphone),
            Section::Hotkeys,
            Detail::Main,
        ),
        (Action::Speaker, Section::Panel, Detail::Main),
        (Action::Microphone, Section::Panel, Detail::Main),
        (Action::LowNotice, Section::Devices, Detail::Main),
        (Action::ReleaseNotice, Section::Alerts, Detail::Main),
        (Action::UpdateChecks, Section::App, Detail::Main),
        (Action::LanguageMenu, Section::General, Detail::Main),
        (Action::ThinIcons(false), Section::Appearance, Detail::Main),
        (Action::ThinIcons(true), Section::Appearance, Detail::Main),
        (Action::LevelColors(true), Section::Appearance, Detail::Main),
        (Action::FitTitle, Section::Player, Detail::PlayerLook),
        (Action::Artwork, Section::Player, Detail::PlayerLook),
        (Action::TitleLimit(96), Section::Player, Detail::PlayerLook),
        (Action::HoverDelay(0), Section::General, Detail::Main),
    ] {
        assert!(
            owners.contains(&(action, section, detail)),
            "{action:?} missing in {section:?}/{detail:?}"
        );
    }
}

#[test]
fn label_toggles_only_live_in_player_and_remove_unavailable_size_actions() {
    let mut ui = Ui::demo(NOW);
    ui.cfg.fit_title = true;
    for width in [404, 706] {
        ui.max_width = width;
        for (artist, title) in [(true, true), (false, true), (true, false), (false, false)] {
            ui.cfg.set_player_artist(artist);
            ui.cfg.set_player_title(title);
            for section in [Section::Panel, Section::Player] {
                ui.section = section;
                let actions = options(&ui);
                for a in [
                    Action::PlayerArtist,
                    Action::PlayerTitle,
                    Action::MultiplePlayers,
                    Action::MediaProgress,
                ] {
                    assert_eq!(
                        actions.iter().filter(|&&v| v == a).count(),
                        usize::from(section == Section::Player)
                    );
                }
                assert_eq!(
                    actions.iter().any(|a| matches!(a, Action::PanelScale(_))),
                    section == Section::Panel
                );
                assert!(!actions.contains(&Action::FitTitle));
                assert!(!actions.contains(&Action::TitleLimit(144)));
                if section == Section::Player {
                    assert!(actions.contains(&Action::Detail(Detail::PlayerLook)));
                    ui.detail = Detail::PlayerLook;
                }
                let actions = options(&ui);
                ui.detail = Detail::Main;
                assert!(!actions.contains(&Action::PlayerArtist));
                assert!(!actions.contains(&Action::PlayerTitle));
                let sizing = section == Section::Player && (artist || title);
                assert_eq!(actions.contains(&Action::FitTitle), sizing);
                assert_eq!(actions.contains(&Action::TitleLimit(144)), sizing);
                assert_eq!(
                    actions.iter().any(|a| matches!(a, Action::ControlGap(_))),
                    sizing
                );
                if sizing {
                    let geometry = ui.player_geometry();
                    assert!(geometry.text_w <= i32::from(ui.cfg.title_limit));
                    ui.cfg.fit_title = false;
                    assert_eq!(ui.player_geometry().text_w, i32::from(ui.cfg.title_limit));
                    ui.cfg.fit_title = true;
                }
            }
        }
    }
}

#[test]
fn player_switches_are_independent_and_leave_room_for_the_gap_slider() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Player;
    ui.cfg.fit_title = true;
    for (width, dpi, light) in [(404, 96, false), (624, 120, true), (706, 192, false)] {
        ui.max_width = width;
        ui.cfg.light = light;
        for (multiple, progress) in [(false, true), (true, true), (true, false), (false, false)] {
            ui.cfg.multiple_players = multiple;
            ui.cfg.media_progress = progress;
            let hits = disjoint_controls(&ui, dpi);
            assert!(hits.contains(Action::Detail(Detail::PlayerLook)));
            ui.detail = Detail::PlayerLook;
            let controls = disjoint_controls(&ui, dpi);
            assert!(controls.contains(Action::ControlGap(ui.cfg.control_gap)));
            assert!(!controls.contains(Action::MultiplePlayers));
            ui.detail = Detail::Main;
            for (action, enabled) in [
                (Action::MultiplePlayers, multiple),
                (Action::MediaProgress, progress),
            ] {
                let area = hits.0.iter().find(|(_, a)| *a == action).unwrap().0;
                assert!(area.2 >= 300 && area.3 >= 30);
                for x in [area.0 + 5, area.0 + area.2 - 18] {
                    assert_eq!(hits.hit(x, area.1 + area.3 / 2), Some(action));
                }
                assert!(hits.1.iter().any(|r| {
                    matches!(r, selector::Rail::Toggle(rect, value) if *rect == area && *value == enabled)
                }));
            }
        }
    }
}

#[test]
fn player_preview_is_passive_and_does_not_move_the_button_switches() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Player;
    ui.cfg.fit_title = true;
    for width in [404, 706] {
        ui.max_width = width;
        let mut fixed = None;
        let mut states = Vec::new();
        for (artist, title) in [(true, true), (false, true), (true, false), (false, false)] {
            ui.cfg.set_player_artist(artist);
            ui.cfg.set_player_title(title);
            let (w, h) = ui.size(Some(Page::Settings));
            let mut s = Surface::new(w, h, 96).unwrap();
            let hits = ui.draw(&mut s, Some(Page::Settings), NOW, None);
            let rect = |action| hits.0.iter().find(|e| e.1 == action).unwrap().0;
            let row = rect(Action::MediaButton(crate::storage::MediaButton::Play));
            assert_eq!(row, *fixed.get_or_insert(row));
            let source = rect(Action::Detail(Detail::Music));
            let top = 69;
            let bottom = rect(Action::Detail(Detail::PlayerLook)).1;
            assert!(source.1 > bottom);
            assert!(bottom - top >= 40);
            for &(r, action) in &hits.0 {
                assert!(
                    r.0 + r.2 <= source.0 || r.1 + r.3 <= top || r.1 >= bottom,
                    "{action:?} captures part of the preview"
                );
            }
            let preview = s.pixels()[(w * top) as usize..(w * bottom) as usize].to_vec();
            assert!(states.iter().all(|other| other != &preview));
            ui.detail = Detail::PlayerLook;
            let design = ui.draw(&mut s, Some(Page::Settings), NOW, None);
            assert!(!design.contains(Action::MediaButton(crate::storage::MediaButton::Play)));
            assert!(s.pixels()[(w * top) as usize..(w * bottom) as usize] == preview);
            ui.detail = Detail::Main;
            states.push(preview);
        }
    }
}

#[test]
fn shared_size_is_never_an_editor_in_a_gallery_even_after_legacy_import() {
    use crate::charge::{Change, Scope};
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Panel;
    ui.cfg.set_widget_size(Widget::Battery, Density::Compact);
    for width in [404, 706] {
        ui.max_width = width;
        ui.detail = Detail::Main;
        let actions = options(&ui);
        assert!(actions.contains(&Action::PanelScale(Density::Full)));
        assert!(actions.contains(&Action::PanelScale(Density::Mini)));
        assert!(!actions.contains(&Action::PanelScale(Density::Compact)));
        for detail in [
            Detail::Battery(Scope::Common),
            Detail::LimitStyle(None),
            Detail::Battery(Scope::Bluetooth),
            Detail::LimitStyle(Some(0)),
        ] {
            ui.detail = detail;
            let controls = options(&ui);
            assert!(!controls.contains(&Action::GoTo(Section::Panel)));
            assert!(
                !controls
                    .iter()
                    .any(|a| matches!(a, Action::Tune(Change::Size(_)) | Action::PanelScale(_)))
            );
        }
        assert_eq!(ui.cfg.widget_size(Widget::Battery), Density::Compact);
    }
}

#[test]
fn hiding_all_widgets_keeps_the_shared_scale_and_visibility_controls() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Panel;
    ui.cfg.media = false;
    ui.cfg.ai = false;
    ui.cfg.battery = false;
    ui.cfg.speed = false;
    ui.cfg.mixer = false;
    ui.cfg.microphone = false;
    ui.cfg.downloads = false;
    for width in [404, 706] {
        ui.max_width = width;
        let controls = options(&ui);
        assert_eq!(
            controls
                .iter()
                .filter(|a| matches!(a, Action::PanelScale(_)))
                .count(),
            2
        );
        for a in [
            Action::Media,
            Action::Ai,
            Action::Battery,
            Action::Speed,
            Action::Mixer,
            Action::Speaker,
            Action::Microphone,
            Action::Downloads,
            Action::Lock,
            Action::Detail(Detail::Screens),
        ] {
            assert!(controls.contains(&a), "{a:?}");
        }
    }
}

#[test]
fn hidden_indicators_retain_independent_commands() {
    let mut ui = Ui::demo(NOW);
    ui.cfg.ai = false;
    ui.cfg.speed = false;
    ui.cfg.battery = false;
    ui.cfg.media = false;
    ui.section = Section::Network;
    let network = options(&ui);
    assert!(!network.iter().any(|a| matches!(a, Action::SpeedView(_))));
    assert!(network.contains(&Action::Extended(true)));
    assert!(network.contains(&Action::Open(Page::Speed)));
    ui.section = Section::Limits;
    let limits = options(&ui);
    assert!(
        !limits
            .iter()
            .any(|a| matches!(a, Action::SelectPriority(_) | Action::RefreshInterval(_)))
    );
    assert!(limits.contains(&Action::Rescan));
    assert!(limits.contains(&Action::ShowProvider(0)));
    ui.section = Section::Player;
    let player = options(&ui);
    assert!(!player.iter().any(|a| matches!(
        a,
        Action::Motion(_)
            | Action::ControlGap(_)
            | Action::TitleLimit(_)
            | Action::FitTitle
            | Action::MultiplePlayers
            | Action::MediaProgress
            | Action::MediaButton(_)
    )));
    assert!(player.contains(&Action::Detail(Detail::Music)));
    ui.section = Section::Devices;
    for detail in [Detail::Main, Detail::Bluetooth] {
        ui.detail = detail;
        let devices = options(&ui);
        assert!(!devices.iter().any(|a| matches!(
            a,
            Action::Bluetooth
                | Action::Detail(Detail::Bluetooth)
                | Action::Device(_)
                | Action::Offline
                | Action::ReadDevices
                | Action::GoTo(Section::Alerts)
        )));
        assert!(devices.contains(&Action::GoTo(Section::Panel)));
    }
}

#[test]
fn each_screen_control_has_a_distinct_keyboard_target() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Panel;
    ui.detail = Detail::Screens;
    let actions = options(&ui);
    for (i, a) in actions.iter().enumerate() {
        assert!(!actions[..i].contains(a), "duplicate keyboard target {a:?}");
    }
}

#[test]
fn disabling_bluetooth_hides_only_connected_device_controls() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Devices;
    for on in [true, false, true] {
        ui.cfg.bluetooth = on;
        let main = options(&ui);
        assert!(main.contains(&Action::Bluetooth));
        assert_eq!(main.contains(&Action::Detail(Detail::Bluetooth)), on);
        assert!(main.contains(&Action::Offline));
        assert!(main.contains(&Action::ReadDevices));
    }
    ui.cfg.enabled_devices = [false; 3];
    assert!(!options(&ui).contains(&Action::Offline));
}

#[test]
fn active_player_keeps_its_static_cover_setting_and_dynamic_dependencies() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Player;
    ui.detail = Detail::PlayerLook;
    ui.cfg.motion = false;
    for fit in [true, false] {
        ui.cfg.fit_title = fit;
        let player = options(&ui);
        assert!(player.contains(&Action::Artwork));
        assert_eq!(
            player.iter().any(|a| matches!(a, Action::ControlGap(_))),
            fit
        );
    }
}

#[test]
fn gap_needs_at_least_one_available_button() {
    let mut ui = Ui::demo(NOW);
    ui.detail = Detail::PlayerLook;
    ui.section = Section::Player;
    ui.cfg.fit_title = true;
    ui.cfg.density[0] = Density::Full;
    let has_gap = |ui: &Ui| {
        options(ui)
            .iter()
            .any(|a| matches!(a, Action::ControlGap(_)))
    };
    ui.cfg.buttons.regular = crate::storage::PlayerButtons::PLAY_ONLY;
    assert!(has_gap(&ui));
    ui.cfg.buttons.regular.play = false;
    assert!(!has_gap(&ui));
    ui.cfg.buttons.regular.next = true;
    assert!(has_gap(&ui));
}

#[test]
fn turning_checks_back_on_never_rearms_installation_but_remembers_notices() {
    let ui = Ui::demo(NOW);
    let mut prefs = ui.cfg;
    prefs.auto_install = true;
    prefs.release_notice = true;
    assert!(!prefs.notify_release(ui.program));
    prefs.toggle_update_checks();
    assert!(!prefs.check_updates && !prefs.auto_install);
    assert!(!prefs.can_install_automatically(ui.program));
    prefs.toggle_update_checks();
    assert!(prefs.check_updates && !prefs.auto_install);
    assert!(prefs.can_install_automatically(ui.program));
    assert!(prefs.notify_release(ui.program));
    let decoded: Settings = serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
    assert!(decoded.check_updates && !decoded.auto_install && decoded.release_notice);
}

#[test]
fn appearance_separates_style_from_visibility_without_renumbering_existing_tabs() {
    let mut ui = Ui::demo(NOW);
    assert_eq!(Section::ALL.len(), 10);
    assert_eq!(Section::ALL[1], Section::Appearance);
    assert_eq!(Section::numbered(0), Some(Section::Panel));
    assert_eq!(Section::numbered(1), Some(Section::Player));
    assert_eq!(Section::numbered(7), Some(Section::Hotkeys));
    assert_eq!(Section::numbered(8), Some(Section::General));
    assert_eq!(Section::numbered(9), None);
    for width in [404, 532, 624, 706] {
        ui.max_width = width;
        ui.section = Section::Panel;
        let panel = disjoint_controls(&ui, 144);
        ui.section = Section::Appearance;
        let style = disjoint_controls(&ui, 144);
        for action in [
            Action::Media,
            Action::Battery,
            Action::Speed,
            Action::Ai,
            Action::Mixer,
            Action::Speaker,
            Action::Microphone,
            Action::Downloads,
            Action::Detail(Detail::Screens),
            Action::Lock,
        ] {
            assert!(panel.contains(action), "{width} {action:?}");
            assert!(!style.contains(action));
        }
        for action in [
            Action::LevelColors(true),
            Action::LevelColors(false),
            Action::Detail(Detail::LimitStyle(None)),
            Action::Detail(Detail::Battery(crate::charge::Scope::Common)),
        ] {
            assert!(style.contains(action), "{width} {action:?}");
            assert!(!panel.contains(action));
        }
        assert!(!panel.contains(Action::LanguageMenu));
        assert!(!panel.contains(Action::PanelScale(Density::Compact)));
    }
    ui.section = Section::General;
    let hits = disjoint_controls(&ui, 120);
    for a in [
        Action::LanguageMenu,
        Action::GoTo(Section::App),
        Action::GoTo(Section::Alerts),
    ] {
        assert!(hits.contains(a), "{a:?}");
    }
}

#[test]
fn taskbar_has_one_size_picker_for_all_widgets() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Panel;
    ui.cfg.media = true;
    ui.cfg.ai = true;
    ui.cfg.battery = true;
    ui.cfg.speed = true;
    ui.cfg.mixer = true;
    ui.cfg.speaker = true;
    ui.cfg.microphone = true;
    ui.cfg.downloads = true;
    ui.cfg.timers = true;
    ui.cfg.system = true;
    ui.cfg.brightness = true;
    for width in [404, 532, 624, 706] {
        ui.max_width = width;
        let hits = disjoint_controls(&ui, 120);
        let scales: Vec<_> = hits
            .0
            .iter()
            .filter_map(|&(_, action)| match action {
                Action::PanelScale(size) => Some(size),
                _ => None,
            })
            .collect();
        assert_eq!(scales, [Density::Full, Density::Mini], "width {width}");
    }
}

#[test]
fn scale_hover_previews_all_changes_without_editing_preferences_or_hit_targets() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Panel;
    ui.cfg = crate::storage::Settings::first_run();
    ui.cfg.speed = true;
    ui.cfg.downloads = true;
    ui.cfg.speaker = true;
    ui.cfg.microphone = true;
    let page = Some(Page::Settings);
    for width in [404, 706] {
        ui.max_width = width;
        for (start, end) in [
            (Density::Full, Density::Mini),
            (Density::Mini, Density::Full),
        ] {
            ui.cfg.timers = true;
            ui.cfg.brightness = true;
            ui.cfg.system = true;
            let (w, h) = ui.size(page);
            let mut s = Surface::new(w, h, 96).unwrap();
            let mut verified = [false; crate::layout::N];
            for scroll in [0, ui.max_scroll()] {
                ui.scroll = scroll;
                ui.cfg.set_panel_scale(start);
                let before = ui.cfg.clone();
                let original = ui.draw(&mut s, page, NOW, None);
                let old = s.pixels().to_vec();
                let preview = ui.draw(&mut s, page, NOW, Some(Action::PanelScale(end)));
                let sample = s.pixels().to_vec();
                assert_eq!(before, ui.cfg);
                assert_eq!(original.0, preview.0);
                ui.cfg.set_panel_scale(end);
                let actual = ui.draw(&mut s, page, NOW, None);
                assert_eq!(actual.0, preview.0);
                for (i, &(r, action)) in actual.0.iter().enumerate() {
                    let Action::WidgetSettings(widget) = action else {
                        continue;
                    };
                    if r.1 < actual.first_visible_y(i) || r.1 + r.3 > h {
                        continue;
                    }
                    let area = (w * r.1) as usize..(w * (r.1 + r.3)) as usize;
                    assert!(
                        old[area.clone()] != sample[area.clone()],
                        "unchanged row {widget:?}"
                    );
                    assert!(
                        sample[area.clone()] == s.pixels()[area],
                        "scale preview disagrees with {end:?} for {widget:?} at width {width}"
                    );
                    verified[widget as usize] = true;
                }
            }
            assert!(verified.iter().all(|v| *v));
        }
    }
}

#[test]
fn dynamic_color_is_first_and_active_on_a_fresh_taskbar() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Appearance;
    ui.cfg = crate::storage::Settings::first_run();
    for width in [404, 624, 706] {
        ui.max_width = width;
        let hits = disjoint_controls(&ui, 120);
        let x = |v| {
            hits.0
                .iter()
                .find(|t| t.1 == Action::LevelColors(v))
                .unwrap()
                .0
                .0
        };
        assert!(x(true) < x(false));
        assert!(ui.cfg.level_colors);
        assert!(hits.slide(Action::LevelColors(true), None).is_none());
        assert!(hits.slide(Action::LevelColors(false), None).is_some());
        assert!(!hits.0.iter().any(|e| matches!(e.1, Action::Accent(_))));
    }
}
