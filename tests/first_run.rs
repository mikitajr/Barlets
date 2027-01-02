//! Exercise the real storage boundary in a private directory. No environment
//! variable is mutated in the process running the rest of the test suite.
use barlets::{
    charge::{Space, Weight},
    layout::{Anchor::*, Widget::*},
    model::{Accent, Appearance, BatteryStyle, Density, Effect, Filter, Priority, QuotaStyle},
    notice::Corner,
    quota::CLIENTS,
    shortcut::{Hotkey, HotkeyAction},
    storage::{self, PlayerButtons},
};
use std::{env, fs, process::Command};

/// Runs in the same isolated child as the first-run test. Exercise both the
/// portable JSON on disk and the regular settings reader after restarting.
fn transfer_panels_between_pcs(root: &std::path::Path, mut source: storage::Settings) {
    use barlets::{
        download::Quality,
        screens::{Display, Route},
        workspaces::{Backup, FileState, Profile, RestorePoint},
    };
    let display = |id| Display {
        id,
        width: 1920,
        height: 1080,
        dpi: 96,
        taskbar: true,
        ..Default::default()
    };
    let original = [display(7018071), display(7029072)];
    source.bind_displays(&original);
    source.route_on(Downloads, Route::Secondary, &original);
    source.controls_left = false;
    source.timers = true;
    source.brightness = true;
    source.brightness_linked = true;
    source.download_folder = Some(root.join("PRIVATE-DOWNLOADS"));
    source.download_proxy = "PRIVATE-PROXY".into();
    source.hidden_bluetooth.push(887744332);
    source.download_quality = Quality::Qhd;
    source.set_hotkey(HotkeyAction::NextProfile, Hotkey::CtrlAltM);
    source.switch_profile(Profile::Work);
    source.set_smart(Player, true);
    source.control_gap = 11;
    source.controls_left = true;
    source.switch_profile(Profile::Gaming);
    source.positions.0[System as usize] = Before(Battery);
    let backup = Backup::from_settings(&source);
    let path = root.join("portable.json");
    backup.write(&path).unwrap();
    // An existing export is replaceable, other file types are not.
    backup.write(&path).unwrap();
    assert!(backup.write(&root.join("other.txt")).is_err());
    let json = fs::read_to_string(&path).unwrap();
    for excluded in [
        "Local mouse",
        "PRIVATE",
        "7018071",
        "7029072",
        "887744332",
        "download_proxy",
        "download_folder",
        "accounts",
        "auto_install",
        "check_updates",
        "brightness_linked",
        "analytics",
    ] {
        assert!(!json.contains(excluded), "export leaked {excluded}");
    }
    let file = Backup::read(&path).unwrap();
    assert_eq!(file, backup);
    assert_eq!(file.summary(), FileState::Confirm(Profile::Gaming, 1));
    let mut local = storage::Settings::first_run();
    let next = [display(11331), display(11441)];
    local.bind_displays(&next);
    let before = local.clone();
    let undo = RestorePoint::capture(&local);
    file.apply(&mut local);
    assert_eq!(Backup::from_settings(&local), backup);
    assert!(!local.brightness_linked && local.download_folder.is_none());
    assert!(local.hidden_bluetooth.is_empty() && local.download_proxy.is_empty());
    assert_eq!(local.auto_install, before.auto_install);
    assert_eq!(local.profiles, before.profiles);
    local.bind_displays(&next);
    storage::save("settings", &local).unwrap();
    let mut rebooted = storage::settings();
    assert_eq!(rebooted, local);
    assert_eq!(rebooted.download_quality, Quality::Qhd);
    assert_eq!(
        rebooted.active_hotkey(HotkeyAction::NextProfile),
        Hotkey::CtrlAltM
    );
    assert!(rebooted.system && rebooted.microphone);
    rebooted.switch_profile(Profile::Work);
    assert!(rebooted.smart(Player) && rebooted.controls_left);
    assert_eq!(rebooted.control_gap, 11);
    rebooted.switch_profile(Profile::Everyday);
    rebooted.bind_displays(&next);
    assert!(rebooted.brightness && rebooted.timers && !rebooted.controls_left);
    assert!(rebooted.screens.selected(Downloads, 1, &next));
    assert!(!rebooted.screens.selected(Downloads, 0, &next));
    let local_folder = root.join("new-folder");
    local.download_folder = Some(local_folder.clone());
    undo.restore(&mut local);
    let mut restored = before;
    restored.download_folder = Some(local_folder);
    assert_eq!(local, restored);
    for invalid in [
        br#"{"version":22}"#.to_vec(),
        vec![b' '; storage::LIMIT as usize + 1],
        b"bad json".to_vec(),
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(Backup::read(&path).is_err());
    }
    assert!(storage::settings().system);
}

#[test]
fn first_run_and_upgrade() {
    const CHILD: &str = "BARLETS_TEST_FIRST_RUN";
    if env::var_os(CHILD).is_none() {
        let root = env::temp_dir().join(format!("barlets-first-run-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let result = Command::new(env::current_exe().unwrap())
            .args(["--exact", "first_run_and_upgrade", "--nocapture"])
            .env(CHILD, &root)
            .env("LOCALAPPDATA", &root)
            .output()
            .unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert!(
            result.status.success(),
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let root = std::path::PathBuf::from(env::var_os(CHILD).unwrap());
    assert_eq!(root.parent(), Some(env::temp_dir().as_path()));
    assert!(
        root.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("barlets-first-run-")
    );
    let preview = cfg!(feature = "local-preview");
    let (active, other) = if preview {
        ("Barlets Preview", "Barlets")
    } else {
        ("Barlets", "Barlets Preview")
    };
    assert_eq!(storage::folder().unwrap(), root.join(active));
    assert_ne!(storage::CLASS == "Barlets.Anchor.v1", preview);
    assert_ne!(storage::CHANGE == "Barlets.QuotaChanged.v1", preview);
    let sibling = root.join(other);
    fs::create_dir(&sibling).unwrap();
    let sentinel =
        br#"{"locked":true,"title_limit":99,"profiles":{"aliases":["Remote device","",""]}}"#;
    fs::write(sibling.join("settings.json"), sentinel).unwrap();
    fs::write(
        sibling.join("devices.json"),
        br#"[{"percent":73,"seen":100},null,null]"#,
    )
    .unwrap();

    let cfg = storage::settings();
    assert_eq!(
        cfg.positions.0,
        [
            After(Mixer),
            Right(108),
            Right(0),
            Before(Battery),
            Left(0),
            Left(0),
            Left(0),
            Left(0),
            Before(Speaker),
            After(Downloads),
            After(Timers),
        ]
    );
    assert!(!cfg.locked && cfg.media && cfg.ai && cfg.battery && cfg.mixer);
    assert!(!cfg.speaker && !cfg.microphone && !cfg.speed && !cfg.downloads && !cfg.clock);
    assert_eq!(cfg.panel_scale(), Some(Density::Full));
    assert_eq!(cfg.appearance(), Appearance::Dark);
    assert_eq!(cfg.accent, Accent::White);
    assert!(cfg.level_colors && !cfg.thin_icons);
    assert_eq!(cfg.hover_delay_ms, 0);
    assert_eq!(
        (cfg.title_limit, cfg.control_gap, cfg.effect),
        (144, 0, Effect::Silk)
    );
    assert!(cfg.fit_title && cfg.artwork_colors && cfg.motion && cfg.media_progress);
    assert!(cfg.controls_left && cfg.quota_forecast && cfg.reset_alerts);
    assert!(cfg.brightness && !cfg.brightness_linked && !cfg.timers && !cfg.system);
    assert_eq!(cfg.download_quality, barlets::download::Quality::FullHd);
    assert!(cfg.player_artist() && cfg.player_title() && !cfg.multiple_players);
    assert_eq!(cfg.filter, Filter::All);
    assert!(cfg.music_selection.is_none());
    assert_eq!(
        cfg.buttons.regular,
        PlayerButtons {
            previous: true,
            play: true,
            next: true,
        }
    );
    assert_eq!(cfg.buttons.mini, PlayerButtons::PLAY_ONLY);
    assert!(!cfg.active_only && cfg.audio_step == 2);
    assert!(!cfg.extended && !cfg.live_traffic && cfg.show_rates);
    assert!(cfg.download_all && cfg.download_history);
    assert!(cfg.show_offline && !cfg.bluetooth && cfg.enabled_devices == [true; 3]);
    assert!(cfg.low_notice && cfg.release_notice);
    assert_eq!(
        (cfg.low_level, cfg.notice_secs, cfg.corner),
        (20, 8, Corner::BottomRight)
    );
    assert_eq!(cfg.style, BatteryStyle::Under);
    assert_eq!(cfg.charge, Default::default());
    assert_eq!(
        (cfg.priority, cfg.quota_style, cfg.refresh_mins),
        (Priority::Short, QuotaStyle::Ink, 10)
    );
    let look = cfg.limit_look(None);
    assert_eq!(look.style, BatteryStyle::Number);
    assert_eq!((look.weight, look.space), (Weight::Regular, Space::Normal));
    assert!(look.shine);
    for i in 0..CLIENTS.len() {
        assert_eq!(cfg.limit_look(Some(i)), look);
    }
    assert!(cfg.check_updates && !cfg.auto_install);
    assert_eq!(cfg.language, barlets::i18n::Language::System);
    assert_eq!(cfg.screens, Default::default());
    assert_eq!(cfg.profiles, Default::default());
    assert!(cfg.hidden_bluetooth.is_empty() && cfg.hidden_providers.is_empty());
    assert_eq!(cfg.accounts, Default::default());
    assert!(cfg.download_folder.is_none() && cfg.download_proxy.is_empty());
    assert!(
        HotkeyAction::ALL
            .into_iter()
            .all(|a| cfg.hotkey(a) == Hotkey::Off && cfg.active_hotkey(a) == Hotkey::Off)
    );
    assert!(
        storage::devices(101)
            .0
            .iter()
            .all(|d| !d.present() && d.last.is_none())
    );
    assert!(!root.join(active).exists());
    storage::save("settings", &cfg).unwrap();
    assert_eq!(storage::settings(), cfg);

    // A profile saved by 0.1.5 keeps even that version's original preset.
    // Applying a fresh layout during an update would move users' widgets.
    let earlier = storage::Settings {
        positions: barlets::layout::Anchors([
            Left(0),
            Before(Battery),
            Before(Microphone),
            Left(364),
            Left(0),
            Right(0),
            After(Player),
            Before(Microphone),
            Before(Speaker),
            After(Downloads),
            After(Timers),
        ]),
        follow_windows: true,
        microphone: true,
        bluetooth: true,
        priority: Priority::Weekly,
        title_limit: 200,
        control_gap: 7,
        auto_install: true,
        ..cfg.clone()
    };
    storage::save("settings", &earlier).unwrap();
    assert_eq!(storage::settings(), earlier);

    // A previous client rejects an entire settings file if positions or
    // routes have a seventh slot. Keep it able to recover after rollback.
    let raw = || {
        serde_json::from_slice::<serde_json::Value>(
            &fs::read(root.join(active).join("settings.json")).unwrap(),
        )
        .unwrap()
    };
    let mut expanded = cfg.clone();
    expanded.positions.0[Limits as usize] = After(Downloads);
    expanded.positions.0[Battery as usize] = After(Speaker);
    expanded.route(Downloads, barlets::screens::Route::Both);
    expanded.route(Speaker, barlets::screens::Route::Both);
    expanded.route(Player, barlets::screens::Route::Secondary);
    expanded.place(
        barlets::screens::Screen::Secondary,
        barlets::layout::Preset::Right.anchors(),
    );
    storage::save("settings", &expanded).unwrap();
    let wire = raw();
    for anchors in [&wire["positions"], &wire["screens"]["secondary"]] {
        assert_eq!(anchors.as_array().unwrap().len(), 6);
        assert!(!anchors.to_string().contains("downloads"));
        assert!(!anchors.to_string().contains("speaker"));
    }
    for anchors in [&wire["positions_v2"], &wire["screens"]["secondary_v2"]] {
        assert_eq!(anchors.as_array().unwrap().len(), 7);
        assert!(!anchors.to_string().contains("speaker"));
    }
    assert_eq!(wire["screens"]["routes"].as_array().unwrap().len(), 6);
    assert_eq!(wire["screens"]["routes_v2"].as_array().unwrap().len(), 7);
    assert_eq!(wire["screens"]["routes_v3"].as_array().unwrap().len(), 8);
    assert_eq!(wire["screens"]["routes_v4"].as_array().unwrap().len(), 11);
    assert_eq!(wire["positions_v4"].as_array().unwrap().len(), 11);
    for legacy in [&wire["positions_v3"], &wire["screens"]["secondary_v3"]] {
        assert_eq!(legacy.as_array().unwrap().len(), 8);
        for id in ["brightness", "timers", "system"] {
            assert!(!legacy.to_string().contains(id));
        }
    }
    assert_eq!(wire["screens"]["routes"][0], "secondary");
    assert_eq!(storage::settings(), expanded);

    // A six-widget profile from 0.1.3 keeps its own layout and preferences.
    let old = serde_json::json!({
        "positions":[{"right":80},{"left":53},{"right":5},{"before":"battery"},{"before":"speed"},{"left":16}],
        "title_limit":168,"control_gap":3,"follow_windows":false,"light":true,
        "motion":true,"mixer":false,"microphone":false,"speed":true,
        "auto_install":true,"check_updates":true,"audio_step":1,"priority":"short",
        "profiles":{"aliases":["Local mouse","",""]}
    });
    storage::save("settings", &old).unwrap();
    let upgraded = storage::settings();
    assert_eq!(
        &upgraded.positions.0[..6],
        &[
            Right(80),
            Left(53),
            Right(5),
            Before(Battery),
            Before(Speed),
            Left(16)
        ]
    );
    assert_eq!(upgraded.appearance(), Appearance::Light);
    assert!(upgraded.controls_left);
    assert!(!upgraded.brightness && !upgraded.system && !upgraded.timers);
    assert_eq!(
        (
            upgraded.title_limit,
            upgraded.control_gap,
            upgraded.audio_step
        ),
        (168, 3, 1)
    );
    assert!(upgraded.motion && !upgraded.mixer && !upgraded.microphone && upgraded.speed);
    assert!(upgraded.auto_install && upgraded.check_updates);
    assert_eq!(upgraded.priority, Priority::Short);
    assert_eq!(
        serde_json::to_value(&upgraded.profiles).unwrap()["aliases"][0],
        "Local mouse"
    );
    assert!(storage::devices(101).0.iter().all(|d| !d.present()));
    storage::save("settings", &upgraded).unwrap();
    assert_eq!(storage::settings(), upgraded);
    transfer_panels_between_pcs(&root, upgraded);
    assert_eq!(fs::read(sibling.join("settings.json")).unwrap(), sentinel);
}
