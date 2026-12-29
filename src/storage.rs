use crate::model::{Accent, Appearance, BatteryStyle, Density, Effect, Filter, Priority};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub positions: crate::layout::Anchors,
    #[serde(default, deserialize_with = "soft_setting")]
    pub screens: crate::screens::Screens,
    pub locked: bool,
    pub density: [Density; 3],
    pub fit_title: bool,
    pub control_gap: u8,
    pub title_limit: u16,
    pub effect: Effect,
    pub artwork_colors: bool,
    pub accent: Accent,
    pub simple_controls: bool,
    pub spotify_library: bool,
    pub spotify_key: String,
    #[serde(default, deserialize_with = "soft_setting")]
    pub spotify_shortcut: bool,
    pub gap: u8,
    pub light: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub follow_windows: bool,
    pub battery: bool,
    pub bluetooth: bool,
    // Older programs ignore the new key rather than resetting their whole
    // profile on a style name introduced after their release.
    #[serde(
        default,
        rename = "battery_style",
        alias = "style",
        deserialize_with = "soft_setting"
    )]
    pub style: BatteryStyle,
    #[serde(default, deserialize_with = "soft_setting")]
    pub charge: crate::charge::Design,
    pub enabled_devices: [bool; 3],
    #[serde(default, deserialize_with = "crate::devices::Profiles::read")]
    pub profiles: crate::devices::Profiles,
    pub show_offline: bool,
    pub low_level: u8,
    pub low_notice: bool,
    pub release_notice: bool,
    pub check_updates: bool,
    pub auto_install: bool,
    pub corner: crate::notice::Corner,
    pub notice_secs: u8,
    pub eco: bool,
    pub refresh_mins: u16,
    pub mixer: bool,
    pub microphone: bool,
    pub audio_step: u8,
    pub active_only: bool,
    pub speed: bool,
    pub extended: bool,
    pub show_rates: bool,
    pub media: bool,
    pub filter: Filter,
    #[serde(default, deserialize_with = "soft_setting")]
    pub music_selection: Option<crate::music::Sources>,
    #[serde(default, deserialize_with = "soft_setting")]
    pub web_music: bool,
    pub motion: bool,
    pub ai: bool,
    pub clock: bool,
    pub priority: Priority,
    pub quota_style: crate::model::QuotaStyle,
    pub hidden_providers: Vec<String>,
    pub tray_only: bool,
}
impl Settings {
    pub fn appearance(&self) -> Appearance {
        if self.follow_windows {
            Appearance::System
        } else if self.light {
            Appearance::Light
        } else {
            Appearance::Dark
        }
    }
    pub fn set_appearance(&mut self, choice: Appearance, light_apps: bool) {
        self.follow_windows = choice == Appearance::System;
        self.light = choice == Appearance::Light || (self.follow_windows && light_apps);
    }
    pub fn resolve_windows(&mut self, light_apps: bool) {
        if self.follow_windows {
            self.light = light_apps
        }
    }
    pub fn notify_release(&self) -> bool {
        self.release_notice && self.check_updates
    }
    pub fn chord(&self) -> crate::shortcut::Chord {
        crate::shortcut::Chord::parse(&self.spotify_key).unwrap_or(crate::shortcut::Chord::DEFAULT)
    }
    pub fn provider_visible(&self, id: &str) -> bool {
        !self.hidden_providers.iter().any(|entry| entry == id)
    }
    pub fn toggle_provider(&mut self, id: &str) {
        if self.provider_visible(id) {
            self.hidden_providers.push(id.into());
        } else {
            self.hidden_providers.retain(|entry| entry != id);
        }
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            positions: Default::default(),
            screens: Default::default(),
            locked: false,
            density: [Density::Full; 3],
            fit_title: true,
            control_gap: 0,
            title_limit: 144,
            effect: Effect::Light,
            artwork_colors: true,
            accent: Accent::White,
            simple_controls: false,
            spotify_library: false,
            spotify_key: String::new(),
            spotify_shortcut: false,
            gap: 4,
            light: false,
            follow_windows: false,
            battery: true,
            bluetooth: false,
            style: BatteryStyle::Under,
            charge: Default::default(),
            enabled_devices: [true; 3],
            profiles: Default::default(),
            show_offline: true,
            low_level: 20,
            low_notice: true,
            release_notice: true,
            check_updates: true,
            auto_install: false,
            corner: Default::default(),
            notice_secs: 8,
            eco: false,
            refresh_mins: 10,
            mixer: false,
            microphone: false,
            audio_step: 2,
            active_only: false,
            speed: false,
            extended: false,
            show_rates: true,
            media: true,
            filter: Filter::All,
            music_selection: None,
            web_music: false,
            motion: true,
            ai: true,
            clock: false,
            priority: Priority::default(),
            quota_style: Default::default(),
            hidden_providers: Vec::new(),
            tray_only: false,
        }
    }
}
use crate::quota::{CLIENTS, Snapshot};
use std::{
    fs,
    io::{self, Read, Write},
    os::windows::ffi::OsStrExt,
    path::PathBuf,
};
use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW};
pub const LIMIT: u64 = 256 * 1024;
pub fn bounded(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("Input larger than 256 KiB"));
    }
    Ok(bytes)
}
pub fn folder() -> io::Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("LOCALAPPDATA missing"))?;
    Ok(base.join("Barlets"))
}
fn file(key: &str) -> io::Result<PathBuf> {
    if !matches!(key, "settings" | "devices" | "speed" | "updates" | "alerts")
        && !CLIENTS.iter().any(|c| c.0 == key)
    {
        return Err(io::Error::other("Invalid key"));
    }
    Ok(folder()?.join(format!("{key}.json")))
}
pub fn save(key: &str, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("Snapshot too large"));
    }
    let path = file(key)?;
    fs::create_dir_all(folder()?)?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut writer = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = writer.write_all(&bytes);
    drop(writer);
    let result = result.and_then(|_| {
        let from: Vec<u16> = temp.as_os_str().encode_wide().chain([0]).collect();
        let to: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // Both paths are local, NUL-terminated and in the same directory.
        if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_REPLACE_EXISTING) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    });
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
fn read<T: serde::de::DeserializeOwned>(key: &str) -> Option<T> {
    serde_json::from_slice(&bounded(fs::File::open(file(key).ok()?).ok()?).ok()?).ok()
}
pub fn alerts(now: i64) -> crate::devices::LowCharge {
    read::<crate::devices::LowCharge>("alerts")
        .unwrap_or_default()
        .restored(now)
}
pub fn updates() -> crate::updates::Record {
    read("updates").unwrap_or_default()
}
pub fn speed(now: i64) -> crate::speed::State {
    crate::speed::State::from_history(read("speed").unwrap_or_default(), now)
}
pub fn devices(now: i64) -> crate::devices::DeviceBook {
    crate::devices::DeviceBook::from_history(read("devices").unwrap_or_default(), now)
}
pub fn settings() -> Settings {
    let Some(value) = read::<serde_json::Value>("settings") else {
        return Settings::default();
    };
    decode_settings(value)
}
fn soft_setting<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}
fn decode_settings(mut value: serde_json::Value) -> Settings {
    if let Some(fields) = value.as_object_mut()
        && fields.contains_key("battery_style")
    {
        fields.remove("style");
    }
    let legacy = value.get("enabled_devices").is_none() && value.get("battery_style").is_none();
    // Preserve a previously chosen combination. Unconfigured desktop clients
    // use their native Liked Songs button, independent of keyboard layout.
    let keep_key = value.get("spotify_shortcut").is_none();
    let mut cfg: Settings = serde_json::from_value(value).unwrap_or_default();
    if keep_key && crate::shortcut::Chord::parse(&cfg.spotify_key).is_some() {
        cfg.spotify_shortcut = true;
    }
    // In v1 Ring was the only default. Preserve all explicit styles after this migration.
    cfg.auto_install &= cfg.check_updates;
    if !matches!(cfg.notice_secs, 5 | 8 | 15) {
        cfg.notice_secs = 8;
    }
    if !matches!(cfg.audio_step, 1 | 2 | 5 | 10) {
        cfg.audio_step = 2;
    }
    if legacy && cfg.style == BatteryStyle::Ring {
        cfg.style = BatteryStyle::Under;
    }
    cfg
}
pub fn snapshot(provider: &str) -> Option<Snapshot> {
    read::<Snapshot>(provider).filter(|s| {
        s.provider == provider
            && (1..=64).contains(&s.rows.len())
            && s.rows.iter().all(|q| {
                q.label.len() <= 200
                    && q.percent.is_none_or(|n| (0.0..=100.0).contains(&n))
                    && q.amount.as_ref().is_none_or(|v| v.len() <= 48)
                    && q.reset.is_none_or(|t| (1..253402300800).contains(&t))
            })
    })
}
pub const CLASS: &str = "Barlets.Anchor.v1";
pub const CHANGE: &str = "Barlets.QuotaChanged.v1";
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen_routing_survives_disconnect_reorder_and_legacy_settings() {
        use crate::{
            layout::{Preset, Widget},
            screens::{NoticeScreen, Route, Screen},
        };
        let mut cfg = decode_settings(
            serde_json::json!({"filter":"spotify","ai":false,"density":["full","mini","compact"]}),
        );
        let primary = Preset::Edges.anchors();
        cfg.positions = primary;
        let widths = [184, 102, 60, 54, 24, 0];
        assert_eq!(cfg.screens.filter(Screen::Primary, true, widths), widths);
        assert_eq!(cfg.screens.filter(Screen::Secondary, true, widths), [0; 6]);
        cfg.route(Widget::Player, Route::Secondary);
        cfg.route(Widget::Battery, Route::Both);
        cfg.screens.notice = NoticeScreen::Secondary;
        assert_eq!(cfg.positions_for(Screen::Secondary), primary);
        assert_eq!(
            cfg.screens.filter(Screen::Primary, true, widths),
            [0, 102, 60, 54, 24, 0]
        );
        assert_eq!(
            cfg.screens.filter(Screen::Secondary, true, widths),
            [184, 0, 60, 0, 0, 0]
        );
        let second = Preset::Right.anchors();
        cfg.place(Screen::Secondary, second);
        assert_eq!(cfg.positions, primary);
        let mut loaded = decode_settings(serde_json::to_value(&cfg).unwrap());
        assert_eq!(loaded, cfg);
        assert_eq!(
            loaded.screens.filter(Screen::Primary, false, widths),
            widths
        );
        assert_eq!(
            loaded.screens.filter(Screen::Secondary, false, widths),
            [0; 6]
        );
        loaded.place(Screen::Primary, Preset::Left.anchors());
        assert_eq!(loaded.positions_for(Screen::Secondary), second);
        assert_eq!(
            loaded.screens.filter(Screen::Secondary, true, widths),
            [184, 0, 60, 0, 0, 0]
        );
        let mut bad = serde_json::to_value(&loaded).unwrap();
        bad["screens"]["routes"] = serde_json::json!(["some_future_destination"]);
        let safe = decode_settings(bad);
        assert_eq!(safe.filter, Filter::Spotify);
        assert_eq!(safe.positions, loaded.positions);
        assert_eq!(safe.screens.filter(Screen::Primary, true, widths), widths);
    }
    #[test]
    fn charge_appearance_is_per_field_and_survives_restart_and_reordering() {
        use crate::charge::{Change, Icon, Scope, Space, Weight};
        use crate::devices::Peripheral::{Headset, Mouse};
        let m = Scope::Device(Mouse);
        let h = Scope::Device(Headset);
        let mut cfg = decode_settings(
            serde_json::json!({"style":"cells","filter":"spotify","enabled_devices":[true,true,true]}),
        );
        assert_eq!(cfg.look(m).style, BatteryStyle::Cells);
        cfg.adjust(m, Change::Style(BatteryStyle::Frame));
        cfg.adjust(Scope::Common, Change::Style(BatteryStyle::Contour));
        cfg.adjust(Scope::Common, Change::Size(Density::Compact));
        cfg.adjust(Scope::Common, Change::Weight(Weight::Bold));
        cfg.adjust(Scope::Common, Change::Space(Space::Tight));
        cfg.adjust(h, Change::Icon(Icon::Third));
        cfg.adjust(Scope::Bluetooth, Change::Shine(false));
        let mut order = cfg.profiles.edit(Headset);
        order.rank = 0;
        cfg.profiles.apply(order);
        let value = serde_json::to_value(&cfg).unwrap();
        // An older Barlets must not see an unsupported "style" and reset every preference on rollback.
        assert_ne!(value["style"], "contour");
        let mut new = decode_settings(value);
        assert_eq!(cfg, new);
        assert_eq!(new.look(m).style, BatteryStyle::Frame);
        assert_eq!(new.look(m).size, Density::Compact);
        assert_eq!(new.look(h).style, BatteryStyle::Contour);
        assert_eq!(new.look(h).weight, Weight::Bold);
        assert_eq!(new.look(h).space, Space::Tight);
        assert_eq!(new.look(h).icon, Icon::Third);
        assert_eq!(new.look(m).icon, Icon::Classic);
        assert!(new.look(h).shine && !new.look(Scope::Bluetooth).shine);
        new.adjust(m, Change::Reset);
        assert!(!new.charge.custom(m));
        assert_eq!(new.look(m), new.look(Scope::Common));
        new.adjust(Scope::Common, Change::Reset);
        assert_eq!(new.look(m), Settings::default().look(m));
        assert_eq!(new.look(h).icon, Icon::Third);
        assert_eq!(new.profiles.order()[0], Headset);
        assert_eq!(new.filter, Filter::Spotify);
    }
    #[test]
    fn malformed_or_future_charge_display_never_discards_unrelated_preferences() {
        let cfg = decode_settings(
            serde_json::json!({"style":"future_option","charge":{"tint":"custom_x", "individual": [3,0]},"filter":"spotify","ai":false,"media":false}),
        );
        assert_eq!(cfg.style, BatteryStyle::Under);
        assert_eq!(cfg.filter, Filter::Spotify);
        assert!(!cfg.ai && !cfg.media);
    }
    #[test]
    fn shortcut_is_default_even_in_preference_files_from_the_old_setup_screen() {
        let old = decode_settings(serde_json::json!({"spotify_quick":false,"media":false}));
        assert!(!old.media && !old.spotify_library);
        assert_eq!(old.chord().label(), "Alt + Shift + B");
        let custom = decode_settings(serde_json::json!({"spotify_key":"ctrl+alt+и","speed":true}));
        assert!(custom.speed && custom.spotify_shortcut);
        let explicit = decode_settings(
            serde_json::json!({"spotify_key":"ctrl+alt+и","spotify_shortcut":false}),
        );
        assert!(!explicit.spotify_shortcut);
        assert!(!Settings::default().spotify_shortcut);
        assert_eq!(custom.chord().label(), "Ctrl + Alt + B");
        let bad = decode_settings(serde_json::json!({"spotify_key":"ctrl+v","speed":true}));
        assert!(bad.speed);
        assert_eq!(bad.chord().label(), "Alt + Shift + B");
    }
    #[test]
    fn window_theme_remembers_explicit_choices_and_reacts_only_in_system_mode() {
        use crate::model::Appearance;
        for light in [false, true] {
            let mut cfg = decode_settings(serde_json::json!({"light":light}));
            assert_eq!(
                cfg.appearance(),
                if light {
                    Appearance::Light
                } else {
                    Appearance::Dark
                }
            );
            cfg.resolve_windows(!light);
            assert_eq!(cfg.light, light);
            cfg.set_appearance(Appearance::System, !light);
            assert_eq!(cfg.light, !light);
            let mut next = decode_settings(serde_json::to_value(&cfg).unwrap());
            assert_eq!(next.appearance(), Appearance::System);
            next.resolve_windows(light);
            assert_eq!(next.light, light);
            next.set_appearance(Appearance::Light, false);
            next.resolve_windows(false);
            assert!(next.light);
            next.set_appearance(Appearance::Dark, true);
            assert!(!next.light);
        }
    }
    #[test]
    fn obsolete_background_ignored_and_omitted_from_new_preferences() {
        for value in ["plain", "soft", "tinted", "obsolete"] {
            let cfg =
                decode_settings(serde_json::json!({"backdrop":value,"accent":"blue","speed":true}));
            assert_eq!(cfg.accent, Accent::Blue);
            assert!(cfg.speed);
            assert!(
                serde_json::to_value(&cfg)
                    .unwrap()
                    .get("backdrop")
                    .is_none()
            );
        }
    }
    #[test]
    fn explicit_battery_style_is_never_an_old_default() {
        let cfg = decode_settings(serde_json::json!({"battery_style":"ring","style":"number"}));
        assert_eq!(cfg.style, BatteryStyle::Ring);
    }
    #[test]
    fn migrate_legacy_ring_once_without_touching_user_placement_or_filter() {
        let mut cfg = decode_settings(
            serde_json::json!({"style":"ring","filter":"spotify","priority":"weekly"}),
        );
        assert_eq!(cfg.style, BatteryStyle::Under);
        assert_eq!(cfg.filter, Filter::Spotify);
        assert_eq!(cfg.priority, Priority::Weekly);
        cfg.style = BatteryStyle::Ring;
        assert_eq!(decode_settings(serde_json::to_value(&cfg).unwrap()), cfg);
    }
    #[test]
    fn settings_migrate_missing_fields_and_remember_disabled_states() {
        let mut s: Settings =
            serde_json::from_str(r#"{"filter":"spotify","battery":false,"preferred":"codex"}"#)
                .unwrap();
        assert!(!s.battery);
        assert!(s.media && s.ai && s.motion);
        assert_eq!(s.filter, Filter::Spotify);
        s.style = BatteryStyle::Number;
        s.clock = true;
        s.toggle_provider("grok");
        s.priority = Priority::Weekly;
        assert_eq!(
            s,
            serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap()
        );
    }
}
