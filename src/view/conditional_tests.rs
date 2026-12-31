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
            let controls = options(&ui);
            assert_eq!(controls.contains(&Action::ReleaseNotice), offered);
            assert_eq!(controls.contains(&Action::LowNotice), battery);
            // The threshold also drives the low-battery colour. The timer and
            // corner are shared by other toasts and the preview.
            assert_eq!(controls.contains(&Action::Low(20)), battery);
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
            ui.section = Section::General;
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
            ui.section = Section::Alerts;
            for notify in [false, true] {
                ui.cfg.low_notice = notify;
                let alerts = options(&ui);
                assert_eq!(alerts.contains(&Action::Low(30)), notify || !enabled);
                assert!(alerts.contains(&Action::TestNotice));
            }
        }
    }
}

#[test]
fn a_hidden_widget_has_no_size_targets_and_keeps_its_switch() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Display;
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
        assert!(controls.iter().all(|a| !matches!(a, Action::Density(..))));
        for a in [
            Action::Media,
            Action::Ai,
            Action::Battery,
            Action::Speed,
            Action::Mixer,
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
        assert!(devices.contains(&Action::GoTo(Section::Display)));
    }
}

#[test]
fn hide_favorite_in_the_picker_when_only_the_website_is_available() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Player;
    ui.inventory.installed = crate::music::Sources::default();
    ui.sessions = crate::music::Sources::default();
    ui.sessions
        .include(crate::music::Source::site(crate::music::Player::Spotify));
    ui.track = Default::default();
    let actions = options(&ui);
    assert!(!actions.contains(&Action::MediaButton(crate::storage::MediaButton::Favorite)));
    assert!(actions.contains(&Action::MediaButton(crate::storage::MediaButton::Play)));
}

#[test]
fn each_screen_control_has_a_distinct_keyboard_target() {
    let mut ui = Ui::demo(NOW);
    ui.section = Section::Display;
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
    ui.cfg.buttons.regular.favorite = true;
    assert!(has_gap(&ui));
    ui.inventory.installed = crate::music::Sources::default();
    ui.sessions = crate::music::Sources::default();
    ui.track = Default::default();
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
