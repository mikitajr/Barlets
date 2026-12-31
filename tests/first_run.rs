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
            Left(0)
        ]
    );
    assert!(!cfg.locked && cfg.media && cfg.ai && cfg.battery && cfg.mixer);
    assert!(!cfg.microphone && !cfg.speed && !cfg.downloads && !cfg.clock);
    assert_eq!(cfg.panel_scale(), Some(Density::Full));
    assert_eq!(cfg.appearance(), Appearance::Dark);
    assert_eq!(cfg.accent, Accent::White);
    assert!(cfg.level_colors && !cfg.thin_icons);
    assert_eq!(cfg.hover_delay_ms, 0);
    assert_eq!(
        (cfg.title_limit, cfg.control_gap, cfg.effect),
        (144, 0, Effect::Light)
    );
    assert!(cfg.fit_title && cfg.artwork_colors && cfg.motion && cfg.media_progress);
    assert!(cfg.player_artist() && cfg.player_title() && !cfg.multiple_players);
    assert_eq!(cfg.filter, Filter::All);
    assert!(cfg.music_selection.is_none() && !cfg.web_music);
    assert_eq!(
        cfg.buttons.regular,
        PlayerButtons {
            previous: true,
            play: true,
            next: true,
            favorite: true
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
    expanded.route(Downloads, barlets::screens::Route::Both);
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
    }
    assert_eq!(wire["screens"]["routes"].as_array().unwrap().len(), 6);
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
    assert_eq!(fs::read(sibling.join("settings.json")).unwrap(), sentinel);
}
