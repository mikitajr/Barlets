mod buttons;
mod hardware;
mod hotkeys;
mod icons;
mod widget_style;
pub use hardware::{DeviceFamily, DeviceGlyph, DeviceIcons};
pub use icons::{DownloadIcon, MixerIcon, SpeedIcon, TaskbarIcons};
pub use widget_style::{
    BrightnessIcon, Gauge, PlayerIcon, Reading, SystemIcon, TimerIcon, WidgetChange, WidgetStyle,
};
mod layout_compat;
mod player;
mod scale;
pub use hotkeys::Hotkeys;
mod profiles;
use crate::layout::Widget;
use crate::model::{Accent, Appearance, BatteryStyle, Density, Effect, Filter, Priority};
pub use buttons::{ButtonSets, MediaButton, PlayerButtons};
pub use profiles::{Publication, publish_snapshot, snapshot, snapshots, snapshots_in};

pub const HOVER_STEP_MS: u16 = 100;
pub const HOVER_STEPS: u8 = 30;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    #[serde(default, deserialize_with = "soft_setting")]
    pub positions: crate::layout::Anchors,
    #[serde(default, deserialize_with = "soft_setting")]
    pub language: crate::i18n::Language,
    #[serde(default, deserialize_with = "soft_setting")]
    pub screens: crate::screens::Screens,
    pub locked: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub visibility: crate::visibility::Visibility,
    #[serde(
        default,
        deserialize_with = "soft_setting",
        skip_serializing_if = "crate::workspaces::Profiles::is_empty"
    )]
    pub workspaces: crate::workspaces::Profiles,
    #[serde(default, deserialize_with = "soft_setting")]
    pub brightness: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub brightness_linked: bool,
    #[serde(
        default,
        deserialize_with = "read_daylight",
        skip_serializing_if = "crate::brightness::schedule::Schedule::is_default"
    )]
    pub daylight: crate::brightness::schedule::Schedule,
    #[serde(default, deserialize_with = "soft_setting")]
    pub timers: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub system: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub download_quality: crate::download::Quality,
    #[serde(deserialize_with = "read_progress")]
    pub quota_forecast: bool,
    #[serde(deserialize_with = "read_progress")]
    pub reset_alerts: bool,
    #[serde(deserialize_with = "read_density")]
    pub density: [Density; 3],
    // Keep density at three entries for readers that expect a fixed-length array.
    #[serde(
        default,
        deserialize_with = "read_mini_widgets",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub mini_widgets: Vec<Widget>,
    // Both one-line choices use the 0.1.3 Compact geometry. Older builds
    // ignore this key and continue to show the title in Compact mode.
    #[serde(
        default,
        deserialize_with = "soft_setting",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub player_artist_only: bool,
    #[serde(deserialize_with = "read_progress")]
    pub controls_left: bool,
    pub fit_title: bool,
    pub control_gap: u8,
    #[serde(default, deserialize_with = "read_hover_delay")]
    pub hover_delay_ms: u16,
    pub title_limit: u16,
    pub effect: Effect,
    pub artwork_colors: bool,
    pub accent: Accent,
    #[serde(default, deserialize_with = "soft_setting")]
    pub level_colors: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub buttons: ButtonSets,
    pub light: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub follow_windows: bool,
    pub battery: bool,
    pub bluetooth: bool,
    #[serde(
        default,
        deserialize_with = "soft_setting",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub hidden_bluetooth: Vec<u64>,
    #[serde(
        default,
        deserialize_with = "soft_setting",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub hidden_devices: Vec<u64>,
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
    pub refresh_mins: u16,
    pub mixer: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub speaker: bool,
    pub microphone: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub mic_key: crate::shortcut::Hotkey,
    #[serde(
        default,
        deserialize_with = "soft_setting",
        skip_serializing_if = "Hotkeys::is_empty"
    )]
    pub hotkeys: Hotkeys,
    pub audio_step: u8,
    pub active_only: bool,
    pub speed: bool,
    pub extended: bool,
    pub show_rates: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub live_traffic: bool,
    #[serde(deserialize_with = "soft_setting")]
    pub downloads: bool,
    #[serde(deserialize_with = "soft_setting")]
    pub download_all: bool,
    #[serde(
        default,
        deserialize_with = "soft_setting",
        skip_serializing_if = "Option::is_none"
    )]
    pub download_folder: Option<PathBuf>,
    #[serde(deserialize_with = "soft_setting")]
    pub download_history: bool,
    #[serde(
        default,
        deserialize_with = "proxy_setting",
        skip_serializing_if = "String::is_empty"
    )]
    pub download_proxy: String,
    pub media: bool,
    pub filter: Filter,
    #[serde(default, deserialize_with = "soft_setting")]
    pub music_selection: Option<crate::music::Sources>,
    #[serde(default, deserialize_with = "soft_setting")]
    pub multiple_players: bool,
    #[serde(deserialize_with = "read_progress")]
    pub media_progress: bool,
    #[serde(default, deserialize_with = "soft_setting")]
    pub thin_icons: bool,
    #[serde(
        default,
        deserialize_with = "soft_setting",
        skip_serializing_if = "TaskbarIcons::is_default"
    )]
    pub icons: TaskbarIcons,
    pub motion: bool,
    pub ai: bool,
    pub clock: bool,
    pub priority: Priority,
    pub quota_style: crate::model::QuotaStyle,
    #[serde(default, deserialize_with = "crate::charge::LimitDesign::read")]
    pub limit_design: crate::charge::LimitDesign,
    pub hidden_providers: Vec<String>,
    #[serde(
        default,
        deserialize_with = "soft_setting",
        skip_serializing_if = "crate::quota::accounts::Accounts::is_empty"
    )]
    pub accounts: crate::quota::accounts::Accounts,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpeedView {
    Icon,
    Result,
    Live,
}
impl Settings {
    /// Initial presentation for a PC with no preferences. Keep Default as
    /// the migration baseline for partial profiles written by older clients.
    /// No inventory, OS display IDs, paths, accounts or shortcuts belong here.
    pub fn first_run() -> Self {
        use crate::layout::{Anchor::*, Anchors, Widget::*};
        Self {
            // Offsets are measured in DIPs from the free taskbar edges.
            // The player follows the mixer even as its title changes width.
            positions: Anchors([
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
            ]),
            level_colors: true,
            bluetooth: false,
            brightness: true,
            mixer: true,
            downloads: false,
            ..Self::default()
        }
    }

    pub fn widget_size(&self, widget: Widget) -> Density {
        match widget {
            Widget::Player | Widget::Battery => self.density[widget as usize],
            Widget::Limits => self.limit_look(None).size,
            _ if self.mini_widgets.contains(&widget) => Density::Mini,
            _ => Density::Full,
        }
    }
    pub fn set_widget_size(&mut self, widget: Widget, size: Density) {
        use crate::charge::Change;
        match widget {
            Widget::Player => {
                self.density[widget as usize] = size;
                self.player_artist_only = false;
            }
            Widget::Battery => self.set_battery_size(size),
            Widget::Limits => self.adjust_limit(None, Change::Size(size)),
            Widget::Speed
            | Widget::Mixer
            | Widget::Speaker
            | Widget::Microphone
            | Widget::Brightness
            | Widget::Timers
            | Widget::System
            | Widget::Downloads => match size {
                Density::Mini if !self.mini_widgets.contains(&widget) => {
                    self.mini_widgets.push(widget)
                }
                Density::Full => self.mini_widgets.retain(|&w| w != widget),
                _ => {}
            },
        }
    }
    pub fn speed_view(&self) -> SpeedView {
        if self.live_traffic {
            SpeedView::Live
        } else if self.show_rates {
            SpeedView::Result
        } else {
            SpeedView::Icon
        }
    }
    pub fn set_speed_view(&mut self, view: SpeedView) {
        self.live_traffic = view == SpeedView::Live;
        // A previous build still understands show_rates.
        self.show_rates = view != SpeedView::Icon;
    }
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
    pub fn can_install_automatically(&self, updates: crate::updates::Dashboard) -> bool {
        self.check_updates && updates.managed() && updates.configurable()
    }
    pub fn toggle_update_checks(&mut self) {
        self.check_updates = !self.check_updates;
        // A later opt-in to checks alone must not silently opt in to installation.
        self.auto_install &= self.check_updates;
    }
    pub fn release_notice_available(&self, updates: crate::updates::Dashboard) -> bool {
        self.check_updates && updates.helper
    }
    pub fn notify_release(&self, updates: crate::updates::Dashboard) -> bool {
        self.release_notice
            && self.release_notice_available(updates)
            && !(updates.managed() && self.auto_install)
    }
    pub fn notify_auto_updated(&self, updates: crate::updates::Dashboard) -> bool {
        self.release_notice
            && self.release_notice_available(updates)
            && updates.managed()
            && self.auto_install
    }
    pub fn bluetooth_visible(&self, key: u64) -> bool {
        !self.hidden_bluetooth.contains(&key)
    }
    pub fn toggle_bluetooth_device(&mut self, key: u64) {
        if key == 0 {
            return;
        }
        if self.bluetooth_visible(key) {
            // Bound old entries from paired accessories that never return.
            if self.hidden_bluetooth.len() >= 128 {
                self.hidden_bluetooth.remove(0);
            }
            self.hidden_bluetooth.push(key);
        } else {
            self.hidden_bluetooth.retain(|v| *v != key);
        }
    }
    pub fn extra_device_visible(&self, key: u64) -> bool {
        !self.hidden_devices.contains(&key)
    }
    pub fn toggle_extra_device(&mut self, key: u64) {
        if key == 0 {
            return;
        }
        if self.extra_device_visible(key) {
            if self.hidden_devices.len() >= 128 {
                self.hidden_devices.remove(0);
            }
            self.hidden_devices.push(key);
        } else {
            self.hidden_devices.retain(|v| *v != key);
        }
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
            language: crate::i18n::Language::System,
            screens: Default::default(),
            locked: false,
            visibility: Default::default(),
            workspaces: Default::default(),
            brightness: Default::default(),
            brightness_linked: Default::default(),
            daylight: Default::default(),
            timers: Default::default(),
            system: Default::default(),
            download_quality: Default::default(),
            quota_forecast: true,
            reset_alerts: true,
            density: [Density::Full; 3],
            mini_widgets: Vec::new(),
            player_artist_only: false,
            controls_left: true,
            fit_title: true,
            control_gap: 0,
            hover_delay_ms: 0,
            title_limit: 144,
            effect: Effect::Silk,
            artwork_colors: true,
            accent: Accent::White,
            level_colors: false,
            buttons: Default::default(),
            light: false,
            follow_windows: false,
            battery: true,
            bluetooth: true,
            hidden_bluetooth: Vec::new(),
            hidden_devices: Vec::new(),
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
            refresh_mins: 10,
            mixer: false,
            speaker: false,
            microphone: false,
            mic_key: Default::default(),
            hotkeys: Default::default(),
            audio_step: 2,
            active_only: false,
            speed: false,
            extended: false,
            show_rates: true,
            live_traffic: false,
            downloads: true,
            download_all: true,
            download_folder: None,
            download_history: true,
            download_proxy: String::new(),
            media: true,
            filter: Filter::All,
            music_selection: None,
            multiple_players: false,
            media_progress: true,
            thin_icons: false,
            icons: TaskbarIcons::default(),
            motion: true,
            ai: true,
            clock: false,
            priority: Priority::default(),
            quota_style: Default::default(),
            limit_design: Default::default(),
            hidden_providers: Vec::new(),
            accounts: Default::default(),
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
    Ok(base.join(PROFILE))
}
fn file(key: &str) -> io::Result<PathBuf> {
    if !matches!(
        key,
        "settings" | "devices" | "speed" | "updates" | "alerts" | "downloads" | "tools"
    ) && !CLIENTS.iter().any(|c| c.0 == key)
    {
        return Err(io::Error::other("Invalid key"));
    }
    Ok(folder()?.join(format!("{key}.json")))
}
pub fn save(key: &str, value: &impl Serialize) -> io::Result<()> {
    let bytes = if key == "settings" {
        layout_compat::encode(value)?
    } else {
        serde_json::to_vec(value)?
    };
    if bytes.len() as u64 > LIMIT {
        return Err(io::Error::other("Snapshot too large"));
    }
    write_atomic(&file(key)?, &bytes)
}
pub(crate) fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(
        path.parent()
            .ok_or_else(|| io::Error::other("Invalid path"))?,
    )?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut writer = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = writer.write_all(bytes);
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
pub(crate) fn read<T: serde::de::DeserializeOwned>(key: &str) -> Option<T> {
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
pub fn tool_updates() -> crate::download::install::ToolRecord {
    read("tools").unwrap_or_default()
}
pub fn speed(now: i64) -> crate::speed::State {
    crate::speed::State::from_history(read("speed").unwrap_or_default(), now)
}
pub fn devices(now: i64) -> crate::devices::DeviceBook {
    crate::devices::DeviceBook::from_history(read("devices").unwrap_or_default(), now)
}
pub fn settings() -> Settings {
    let Some(value) = read::<serde_json::Value>("settings") else {
        return Settings::first_run();
    };
    decode_settings(value)
}
// A broken or manually edited endpoint must not silently switch a transfer
// to the direct connection or echo invalid credentials into the UI.
fn proxy_setting<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(match value.as_str() {
        Some("") => String::new(),
        raw => raw
            .and_then(|s| crate::download::proxy::Proxy::parse(s).ok())
            .map(|p| p.as_str().to_owned())
            .unwrap_or_else(|| "!".into()),
    })
}
fn read_hover_delay<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u16, D::Error> {
    let ms: u16 = soft_setting(d)?;
    Ok(ms
        .saturating_add(HOVER_STEP_MS / 2)
        .div_euclid(HOVER_STEP_MS)
        .min(u16::from(HOVER_STEPS))
        * HOVER_STEP_MS)
}
fn read_progress<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(serde_json::Value::deserialize(d)?.as_bool().unwrap_or(true))
}
fn read_daylight<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<crate::brightness::schedule::Schedule, D::Error> {
    let v: crate::brightness::schedule::Schedule = soft_setting(d)?;
    Ok(if v.valid() { v } else { Default::default() })
}
fn soft_setting<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned + Default,
{
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).unwrap_or_default())
}
fn read_mini_widgets<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Widget>, D::Error> {
    let raw = serde_json::Value::deserialize(d)?;
    let mut widgets = Vec::new();
    for item in raw.as_array().into_iter().flatten() {
        if let Ok(
            w @ (Widget::Speed
            | Widget::Mixer
            | Widget::Speaker
            | Widget::Microphone
            | Widget::Brightness
            | Widget::Timers
            | Widget::System
            | Widget::Downloads),
        ) = Widget::deserialize(item)
            && !widgets.contains(&w)
        {
            widgets.push(w);
        }
    }
    Ok(widgets)
}
fn read_density<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[Density; 3], D::Error> {
    // A future size for one indicator must not discard the entire profile.
    let raw = serde_json::Value::deserialize(d)?;
    let mut density = std::array::from_fn(|i| Density::deserialize(&raw[i]).unwrap_or_default());
    let limits = &mut density[crate::layout::Widget::Limits as usize];
    if *limits == Density::Compact {
        *limits = Density::Full;
    }
    Ok(density)
}
pub(crate) fn decode_settings(mut value: serde_json::Value) -> Settings {
    layout_compat::restore(&mut value);
    if let Some(fields) = value.as_object_mut()
        && fields.contains_key("battery_style")
    {
        fields.remove("style");
    }
    let legacy = value.get("enabled_devices").is_none() && value.get("battery_style").is_none();
    let legacy_limits = value.get("limit_design").is_none();
    let legacy_color = value.get("level_colors").is_none();
    let legacy_size = value.get("brightness").is_none();
    let legacy_speaker = value.get("speaker").is_none();
    // The old single switch applied to Full and Compact. Mini always had play only.
    let play_only = value.get("buttons").is_none()
        && value.get("simple_controls").and_then(|v| v.as_bool()) == Some(true);
    let mut cfg: Settings = serde_json::from_value(value).unwrap_or_default();
    if legacy_speaker
        && cfg.mini_widgets.len() == 4
        && [
            Widget::Speed,
            Widget::Mixer,
            Widget::Microphone,
            Widget::Downloads,
        ]
        .into_iter()
        .all(|w| cfg.mini_widgets.contains(&w))
    {
        cfg.mini_widgets.push(Widget::Speaker);
    }
    if legacy_size
        && cfg.mini_widgets.len() == 5
        && cfg
            .mini_widgets
            .iter()
            .all(|w| (*w as usize) < Widget::Brightness as usize)
    {
        cfg.mini_widgets
            .extend([Widget::Brightness, Widget::Timers, Widget::System]);
    }
    // Older builds stored a fixed accent without a mode switch. Preserve
    // custom colors, and adopt the current default for the untouched palette.
    if legacy_color {
        cfg.level_colors = cfg.accent == Accent::White;
    }
    cfg.player_artist_only &= cfg.widget_size(Widget::Player) == Density::Compact;
    // Mini used to be a ring around the logo. Once a design has been saved,
    // size and preset are independent, including Mini with an explicit number.
    if legacy_limits && cfg.density[crate::layout::Widget::Limits as usize] == Density::Mini {
        cfg.adjust_limit(None, crate::charge::Change::Style(BatteryStyle::Contour));
    }
    if play_only {
        cfg.buttons.regular = PlayerButtons::PLAY_ONLY;
    }
    // In v1 Ring was the only default. Preserve all explicit styles after this migration.
    cfg.auto_install &= cfg.check_updates;
    if !matches!(cfg.low_level, 10 | 20 | 30) {
        cfg.low_level = 20;
    }
    if !matches!(cfg.refresh_mins, 0 | 10 | 30) {
        cfg.refresh_mins = 10;
    }
    if !(72..=256).contains(&cfg.title_limit) {
        cfg.title_limit = 144;
    }
    if cfg.control_gap > 32 {
        cfg.control_gap = 0;
    }
    cfg.hidden_bluetooth.retain(|key| *key != 0);
    cfg.hidden_bluetooth.truncate(128);
    cfg.hidden_devices.retain(|key| *key != 0);
    cfg.hidden_devices.truncate(128);
    cfg.accounts.normalize();
    cfg.normalize_hotkeys();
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
fn valid_snapshot(provider: &str, s: &Snapshot) -> bool {
    let line = |text: &str, limit| {
        text.len() <= limit
            && !text.trim().is_empty()
            && !text
                .chars()
                .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    };
    s.provider == provider
        && CLIENTS.iter().any(|c| c.0 == provider)
        && s.profile.as_ref().is_none_or(|p| {
            crate::quota::Profile::valid(&p.id, &p.label)
                && p.hint
                    .as_deref()
                    .is_none_or(crate::quota::Profile::local_id)
        })
        && (1..=chrono::Utc::now().timestamp() + 60).contains(&s.captured)
        && (1..=64).contains(&s.rows.len())
        && s.rows.iter().all(|q| {
            line(&q.label, 200)
                && q.reset.is_none_or(|t| (1..253402300800).contains(&t))
                && match (q.percent, &q.amount) {
                    (Some(n), None) => (0.0..=100.0).contains(&n),
                    (None, Some(v)) => line(v, 48),
                    _ => false,
                }
        })
}
/// Preview builds use their own files and window messages even if the
/// executable has the same file name as a public build.
pub const PREVIEW: bool = cfg!(feature = "local-preview");
pub const PROFILE: &str = if PREVIEW {
    "Barlets Preview"
} else {
    "Barlets"
};
pub const STABLE_CLASS: &str = "Barlets.Anchor.v1";
pub const CLASS: &str = if PREVIEW {
    "Barlets.Preview.Anchor.v1"
} else {
    STABLE_CLASS
};
pub const CHANGE: &str = if PREVIEW {
    "Barlets.Preview.QuotaChanged.v1"
} else {
    "Barlets.QuotaChanged.v1"
};
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn helper_update_cache_has_its_own_profile_file() {
        assert_eq!(file("tools").unwrap(), folder().unwrap().join("tools.json"));
        for key in ["tools.json", "tools/yt-dlp", r"..\tools"] {
            assert!(file(key).is_err());
        }
    }

    #[test]
    fn legacy_colors_keep_the_existing_palette_and_alert_settings() {
        assert!(Settings::first_run().level_colors);
        assert!(decode_settings(serde_json::json!({})).level_colors);
        assert!(decode_settings(serde_json::json!({"accent":"white"})).level_colors);
        assert!(
            !decode_settings(serde_json::json!({"accent":"white","level_colors":false}))
                .level_colors
        );
        let mut input = serde_json::json!({"accent":"lilac","low_level":30,"low_notice":false});
        let mut expected = decode_settings(input.clone());
        assert_eq!(expected.accent, Accent::Lilac);
        assert!(!expected.level_colors);
        for bad in [
            serde_json::json!("false"),
            serde_json::json!(12),
            serde_json::Value::Null,
        ] {
            input["level_colors"] = bad;
            assert_eq!(decode_settings(input.clone()), expected);
        }
        input["level_colors"] = true.into();
        expected.level_colors = true;
        let active = decode_settings(input);
        assert_eq!(active, expected);
        assert_eq!(
            decode_settings(serde_json::to_value(active).unwrap()),
            expected
        );
    }
    #[test]
    fn copied_or_legacy_preferences_cannot_enable_usage_statistics() {
        let cfg = decode_settings(serde_json::json!({"usage_reports":true,"check_updates":true}));
        assert!(cfg.check_updates);
        assert!(
            serde_json::to_value(cfg)
                .unwrap()
                .get("usage_reports")
                .is_none()
        );
    }

    #[test]
    fn obsolete_spotify_login_and_simple_controls_are_migrated_out_of_preferences() {
        let saved = decode_settings(serde_json::json!({
            "spotify_library":true, "spotify_shortcut":false, "spotify_key":"Ctrl+Shift+K",
            "simple_controls":true, "media":false, "speed":true
        }));
        let json = serde_json::to_value(&saved).unwrap();
        for field in [
            "spotify_library",
            "spotify_shortcut",
            "simple_controls",
            "spotify_key",
        ] {
            assert!(
                json.get(field).is_none(),
                "unexpected legacy option {field}"
            );
        }
        assert!(!saved.media && saved.speed);
        assert_eq!(json["buttons"]["regular"]["play"], true);
        assert!(json["buttons"]["regular"].get("favorite").is_none());
    }
    #[test]
    fn hover_opens_immediately_by_default_and_saved_delays_have_bounded_precision() {
        assert_eq!(Settings::first_run().hover_delay_ms, 0);
        assert_eq!(decode_settings(serde_json::json!({})).hover_delay_ms, 0);
        for (v, want) in [
            (0, 0),
            (46, 0),
            (76, 100),
            (1000, 1000),
            (2890, 2900),
            (65535, 3000),
            (-1, 0),
        ] {
            let cfg = decode_settings(serde_json::json!({"motion":false,"hover_delay_ms":v}));
            assert_eq!(cfg.hover_delay_ms, want);
            assert!(!cfg.motion);
            assert_eq!(decode_settings(serde_json::to_value(&cfg).unwrap()), cfg);
        }
    }

    #[test]
    fn player_group_progress_and_icon_defaults_survive_old_or_malformed_settings() {
        for data in [
            serde_json::json!({"motion": false}),
            serde_json::json!({"motion": false, "multiple_players": 1, "media_progress": [], "thin_icons": "no"}),
        ] {
            let mut cfg = decode_settings(data);
            assert!(!cfg.motion);
            assert!(!cfg.multiple_players && cfg.media_progress && !cfg.thin_icons);
            cfg.multiple_players = true;
            cfg.media_progress = false;
            cfg.thin_icons = true;
            assert_eq!(decode_settings(serde_json::to_value(&cfg).unwrap()), cfg);
        }
    }

    #[test]
    fn paused_hotkeys_survive_restart_and_free_their_keys_until_explicitly_enabled() {
        use crate::shortcut::{Chord, Hotkey, HotkeyAction as A};
        let chord = Chord::parse("Ctrl + Shift + M").unwrap();
        let mut settings = Settings::default();
        for action in A::ALL {
            assert_eq!(settings.active_hotkey(action), Hotkey::Off);
            assert!(!settings.enable_hotkey(action, true));
            settings.set_hotkey(action, Hotkey::CtrlShiftM);
            assert_eq!(settings.active_hotkey(action), Hotkey::CtrlShiftM);
            assert!(settings.uses_chord(chord));
            assert!(settings.enable_hotkey(action, false));
            assert!(!settings.uses_chord(chord));
            assert_eq!(settings.active_hotkey(action), Hotkey::Off);
            assert_eq!(settings.hotkey(action), Hotkey::CtrlShiftM);
        }
        let serialized = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            serialized["hotkeys"]["paused"].as_array().unwrap().len(),
            A::ALL.len()
        );
        let mut restored = decode_settings(serialized);
        assert_eq!(restored, settings);
        assert!(restored.enable_hotkey(A::Downloads, true));
        assert_eq!(
            restored.conflicting_hotkey(A::Limits, Hotkey::CtrlShiftM),
            Some(A::Downloads)
        );
        assert!(!restored.enable_hotkey(A::Limits, true));
        assert_eq!(restored.active_hotkey(A::Limits), Hotkey::Off);
        assert_eq!(
            decode_settings(serde_json::to_value(&restored).unwrap()),
            restored
        );
        restored.set_hotkey(A::Downloads, Hotkey::Off);
        assert!(restored.enable_hotkey(A::Limits, true));
        for action in A::ALL {
            restored.set_hotkey(action, Hotkey::Off);
        }
        assert_eq!(restored.hotkeys, Default::default());
        let old = decode_settings(serde_json::json!({"mic_key":"ctrl_shift_m"}));
        assert_eq!(old.active_hotkey(A::Microphone), Hotkey::CtrlShiftM);
    }

    #[test]
    fn hotkeys_do_not_claim_defaults_or_lose_the_microphone_binding() {
        use crate::shortcut::{Hotkey, HotkeyAction as A};
        let empty = decode_settings(serde_json::json!({}));
        assert!(A::ALL.into_iter().all(|a| empty.hotkey(a) == Hotkey::Off));
        assert!(
            serde_json::to_value(empty)
                .unwrap()
                .get("hotkeys")
                .is_none()
        );
        let mut cfg = decode_settings(serde_json::json!({
            "mic_key": "ctrl_shift_m",
            "hotkeys": { "limits": "F7", "battery": "Ctrl + Shift + B", "mixer": true,
                         "settings": "F12", "media": "invalid", "downloads": "ctrl_shift_m" },
            "audio_step": 5
        }));
        assert_eq!(cfg.audio_step, 5);
        assert_eq!(cfg.hotkey(A::Microphone), Hotkey::CtrlShiftM);
        assert_eq!(cfg.hotkey(A::Downloads), Hotkey::Off);
        assert_eq!(cfg.hotkey(A::Limits).label(), "F7");
        assert_eq!(cfg.hotkey(A::Battery).label(), "Ctrl + Shift + B");
        for a in [A::Media, A::Mixer, A::Settings, A::Speed] {
            assert_eq!(cfg.hotkey(a), Hotkey::Off);
        }
        let old = cfg.clone();
        let other = cfg.hotkey(A::Battery);
        assert_eq!(cfg.conflicting_hotkey(A::Limits, other), Some(A::Battery));
        assert_eq!(cfg.conflicting_hotkey(A::Battery, other), None);
        assert_eq!(cfg.conflicting_hotkey(A::Media, Hotkey::Off), None);
        assert_eq!(cfg, old);
        for (i, a) in A::ALL.into_iter().enumerate() {
            let key = Hotkey::from_parts(true, false, true, u16::from(b'A') + i as u16).unwrap();
            cfg.set_hotkey(a, key);
            assert_eq!(cfg.hotkey(a), key);
        }
        let saved = serde_json::to_value(&cfg).unwrap();
        assert_eq!(
            saved["hotkeys"].as_object().unwrap().len(),
            crate::shortcut::HotkeyAction::ALL.len() - 1
        );
        assert_eq!(decode_settings(saved), cfg);
    }

    #[test]
    fn microphone_hotkey_needs_an_explicit_supported_choice() {
        use crate::shortcut::{Chord, MicKey};
        for value in [
            serde_json::Value::Null,
            serde_json::json!({"mic_key":true}),
            serde_json::json!({"mic_key":"Ctrl+X"}),
        ] {
            assert_eq!(decode_settings(value).mic_key, MicKey::Off);
        }
        let cfg = decode_settings(serde_json::json!({"mic_key":"ctrl_alt_m","microphone":false}));
        assert_eq!(cfg.mic_key, MicKey::CtrlAltM);
        assert!(cfg.mic_key.matches(Chord::parse("alt + Ctrl + M").unwrap()));
        assert!(!cfg.mic_key.matches(Chord::DEFAULT));
        assert_eq!(decode_settings(serde_json::to_value(&cfg).unwrap()), cfg);
    }
    #[test]
    fn microphone_hotkey_roundtrips_custom_keys_and_preserves_old_settings() {
        use crate::shortcut::MicKey;
        for saved in [
            "ctrl_alt_m",
            "ctrl_shift_m",
            "Ctrl + Alt + K",
            "Shift + F8",
            "F24",
        ] {
            let cfg = decode_settings(serde_json::json!({"mic_key":saved, "light":true}));
            assert_ne!(cfg.mic_key, MicKey::Off, "{saved}");
            assert!(cfg.light);
            let written = serde_json::to_value(&cfg).unwrap();
            assert_eq!(written["mic_key"], saved);
            assert_eq!(decode_settings(written), cfg);
        }
    }

    #[test]
    fn retired_spotify_keys_do_not_reset_the_microphone_key() {
        use crate::shortcut::MicKey;
        for key in ["Alt + Shift + B", "Ctrl + Alt + K"] {
            let cfg = decode_settings(
                serde_json::json!({"mic_key":key,"spotify_key":key,"spotify_shortcut":true}),
            );
            assert_ne!(cfg.mic_key, MicKey::Off);
            assert_eq!(decode_settings(serde_json::to_value(&cfg).unwrap()), cfg);
        }
    }

    #[test]
    fn microphone_hotkey_invalid_setting_only_disables_the_shortcut() {
        use crate::shortcut::MicKey;
        for value in [
            "K",
            "Shift + K",
            "Win + L",
            "Alt + F4",
            "F12",
            "Ctrl + F25",
            "Ctrl + C",
        ] {
            let cfg = decode_settings(serde_json::json!({"mic_key":value, "light":true}));
            assert_eq!(cfg.mic_key, MicKey::Off, "{value}");
            assert!(cfg.light);
        }
    }
    #[test]
    fn old_network_settings_never_start_the_local_meter() {
        for (old, mode) in [(true, SpeedView::Result), (false, SpeedView::Icon)] {
            let mut cfg = decode_settings(serde_json::json!({"show_rates":old,"speed":true}));
            assert_eq!(cfg.speed_view(), mode);
            assert!(!cfg.live_traffic);
            cfg.set_speed_view(SpeedView::Live);
            let restored = decode_settings(serde_json::to_value(&cfg).unwrap());
            assert_eq!(restored.speed_view(), SpeedView::Live);
            cfg.set_speed_view(mode);
            assert_eq!(cfg.speed_view(), mode);
            assert_eq!(cfg.show_rates, old);
        }
    }
    #[test]
    fn user_settings_do_not_turn_corrupt_wire_values_into_warnings() {
        let c = decode_settings(
            serde_json::json!({"low_level": 255,"refresh_mins":1,"control_gap": 255, "ai": false, "title_limit":1}),
        );
        assert_eq!(c.low_level, 20);
        assert_eq!(c.refresh_mins, 10);
        assert_eq!(c.control_gap, 0);
        assert_eq!(c.title_limit, 144);
        assert!(!c.ai);
        for low_level in [10, 20, 30] {
            let c = decode_settings(serde_json::json!({"low_level":low_level,"refresh_mins":0}));
            assert_eq!(c.low_level, low_level);
            assert_eq!(c.refresh_mins, 0);
        }
    }
    #[test]
    fn normalized_readings_are_unambiguous_and_single_line() {
        let good = Snapshot {
            provider: "codex".into(),
            profile: None,
            captured: 1735000000,
            rows: vec![crate::quota::Quota {
                label: "5 часов".into(),
                percent: Some(0.),
                amount: None,
                reset: Some(1735011111),
            }],
        };
        assert!(valid_snapshot("codex", &good));
        for n in 0..6 {
            let mut s = good.clone();
            match n {
                0 => s.rows[0].amount = Some("111".into()),
                1 => s.rows[0].percent = None,
                2 => s.rows[0].label = " ".into(),
                3 => s.rows[0].label = "label\nhidden".into(),
                4 => s.captured = -1,
                _ => {
                    s.rows[0].percent = None;
                    s.rows[0].amount = Some("a\0b".into())
                }
            }
            assert!(!valid_snapshot("codex", &s), "case {n}");
        }
    }
    #[test]
    fn downloads_default_on_for_old_profiles_and_keep_only_folder_preferences() {
        use crate::{
            layout::{Anchor, Preset, Widget},
            screens::{NoticeScreen, Route, Screen},
        };
        let mut primary = Preset::Edges.anchors();
        primary.0[1] = Anchor::Left(227);
        let secondary = Preset::Right.anchors();
        let mut cfg = decode_settings(serde_json::json!({
            "positions": &primary.0[..6], "filter": "spotify", "ai": false,
            "screens": {
                "routes": ["secondary", "both", "primary", "secondary", "primary", "both"],
                "secondary": &secondary.0[..6], "notice": "cursor",
            }
        }));
        assert!(cfg.downloads && cfg.download_all && cfg.download_folder.is_none());
        assert!(cfg.download_history && cfg.download_proxy.is_empty());
        assert!(
            serde_json::to_value(&cfg)
                .unwrap()
                .get("download_folder")
                .is_none()
        );
        assert!(!cfg.ai && cfg.filter == Filter::Spotify);
        assert_eq!(cfg.positions, primary);
        assert_eq!(cfg.positions_for(Screen::Secondary), secondary);
        assert_eq!(cfg.screens.route(Widget::Microphone), Route::Both);
        assert_eq!(cfg.screens.route(Widget::Downloads), Route::Primary);
        assert_eq!(cfg.screens.notice, NoticeScreen::Cursor);
        cfg.route(Widget::Downloads, Route::Secondary);
        cfg.downloads = false;
        cfg.download_all = false;
        cfg.download_folder = Some(PathBuf::from(r"D:\Мои загрузки"));
        let mut saved = serde_json::to_value(&cfg).unwrap();
        assert_eq!(decode_settings(saved.clone()), cfg);
        saved["download_folder"] = serde_json::json!(42);
        cfg.download_folder = None;
        assert_eq!(decode_settings(saved), cfg);
    }
    #[test]
    fn invalid_proxy_never_reverts_to_direct_or_displays_secrets() {
        for raw in [
            serde_json::json!(42),
            serde_json::json!(null),
            serde_json::json!("http://user:example@host:80"),
        ] {
            let cfg = decode_settings(serde_json::json!({"download_proxy":raw,"media":false}));
            assert!(!cfg.media);
            assert!(crate::download::Control::for_proxy(&cfg.download_proxy).is_err());
            assert!(
                !serde_json::to_string(&cfg)
                    .unwrap()
                    .contains("user:example")
            );
        }
        let cfg = decode_settings(serde_json::json!({"download_proxy":"localhost:1234"}));
        assert_eq!(cfg.download_proxy, "http://localhost:1234");
    }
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
        let widths = [184, 102, 60, 54, 24, 0, 36, 0, 0, 0, 0];
        assert_eq!(cfg.screens.filter(Screen::Primary, true, widths), widths);
        assert_eq!(
            cfg.screens.filter(Screen::Secondary, true, widths),
            [0; crate::layout::N]
        );
        cfg.route(Widget::Player, Route::Secondary);
        cfg.route(Widget::Battery, Route::Both);
        cfg.screens.notice = NoticeScreen::Secondary;
        assert_eq!(cfg.positions_for(Screen::Secondary), primary);
        assert_eq!(
            cfg.screens.filter(Screen::Primary, true, widths),
            [0, 102, 60, 54, 24, 0, 36, 0, 0, 0, 0]
        );
        assert_eq!(
            cfg.screens.filter(Screen::Secondary, true, widths),
            [184, 0, 60, 0, 0, 0, 0, 0, 0, 0, 0]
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
            [0; crate::layout::N]
        );
        loaded.place(Screen::Primary, Preset::Left.anchors());
        assert_eq!(loaded.positions_for(Screen::Secondary), second);
        assert_eq!(
            loaded.screens.filter(Screen::Secondary, true, widths),
            [184, 0, 60, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        let mut bad = serde_json::to_value(&loaded).unwrap();
        bad["screens"]["routes"] = serde_json::json!(["some_future_destination"]);
        let safe = decode_settings(bad);
        assert_eq!(safe.filter, Filter::Spotify);
        assert_eq!(safe.positions, loaded.positions);
        assert_eq!(safe.screens.filter(Screen::Primary, true, widths), widths);
    }
    #[test]
    fn hidden_bluetooth_follows_the_device_after_restart() {
        let mut cfg = Settings::default();
        cfg.toggle_bluetooth_device(68);
        let mut restored = decode_settings(serde_json::to_value(cfg).unwrap());
        assert!(!restored.bluetooth_visible(68));
        assert!(restored.bluetooth_visible(82));
        restored.toggle_bluetooth_device(68);
        assert!(restored.bluetooth_visible(68));
        let bad = decode_settings(serde_json::json!({"hidden_bluetooth":["bad"],"ai":false}));
        assert!(!bad.ai && bad.hidden_bluetooth.is_empty());
    }
    #[test]
    fn edges_bluetooth_and_only_current_controls_are_the_defaults() {
        let cfg = decode_settings(serde_json::json!({"gap":12,"tray_only":true,"eco":true}));
        assert_eq!(cfg.positions, crate::layout::Preset::Edges.anchors());
        assert!(cfg.bluetooth && cfg.enabled_devices.into_iter().all(|v| v));
        let current = serde_json::to_value(&cfg).unwrap();
        for k in ["gap", "eco", "tray_only"] {
            assert!(current.get(k).is_none());
        }
        let custom = crate::layout::Preset::Left.anchors();
        let cfg = decode_settings(serde_json::json!({"positions":custom, "bluetooth":false}));
        assert_eq!(cfg.positions, custom);
        assert!(!cfg.bluetooth);
    }

    #[test]
    fn mini_widgets_keep_valid_choices_and_leave_legacy_density_intact() {
        let cfg = decode_settings(serde_json::json!({
            "density":["compact", "full", "mini"], "audio_step":5,
            "mini_widgets":["speed", null, "future", "microphone", "speed", "player"]
        }));
        let saved = serde_json::to_value(&cfg).unwrap();
        assert_eq!(
            saved["mini_widgets"],
            serde_json::json!(["speed", "microphone"])
        );
        assert_eq!(
            saved["density"],
            serde_json::json!(["compact", "full", "mini"])
        );
        assert_eq!(cfg.audio_step, 5);
        assert_eq!(decode_settings(saved), cfg);
        let bad = decode_settings(serde_json::json!({"audio_step":5, "mini_widgets":true}));
        assert_eq!(bad.audio_step, 5);
        assert!(
            serde_json::to_value(&bad)
                .unwrap()
                .get("mini_widgets")
                .is_none()
        );
    }

    #[test]
    fn widget_sizes_roundtrip_independently_and_reject_unsupported_compact() {
        use crate::layout::{ALL, Widget::*};
        let mut cfg = decode_settings(serde_json::json!({"density":["compact", "full", "mini"]}));
        for w in [
            Speed, Mixer, Speaker, Microphone, Downloads, Brightness, Timers, System,
        ] {
            assert_eq!(cfg.widget_size(w), Density::Full);
            cfg.set_widget_size(w, Density::Mini);
        }
        cfg.set_widget_size(Limits, Density::Mini);
        for w in ALL {
            cfg.set_widget_size(w, Density::Compact);
        }
        cfg.set_widget_size(Mixer, Density::Full);
        let cfg = decode_settings(serde_json::to_value(&cfg).unwrap());
        assert_eq!(
            cfg.density,
            [Density::Compact, Density::Mini, Density::Compact]
        );
        for w in ALL {
            let expected = match w {
                Player | Battery => Density::Compact,
                Mixer => Density::Full,
                _ => Density::Mini,
            };
            assert_eq!(cfg.widget_size(w), expected, "{w:?}");
        }
    }

    #[test]
    fn reapplying_widget_size_releases_only_local_size_overrides() {
        use crate::charge::{Change, Scope};
        use crate::devices::Peripheral;
        use crate::layout::Widget;
        let mut cfg = Settings::default();
        let mouse = Scope::Device(Peripheral::Mouse);
        cfg.adjust(mouse, Change::Size(Density::Mini));
        cfg.adjust(mouse, Change::Style(BatteryStyle::Ring));
        cfg.adjust(Scope::Bluetooth, Change::Size(Density::Mini));
        cfg.adjust_limit(Some(0), Change::Size(Density::Mini));
        cfg.adjust_limit(Some(0), Change::Style(BatteryStyle::Arc));
        cfg.set_widget_size(Widget::Battery, Density::Full);
        cfg.set_widget_size(Widget::Limits, Density::Full);
        assert_eq!(cfg.look(mouse).size, Density::Full);
        assert_eq!(cfg.look(mouse).style, BatteryStyle::Ring);
        assert!(!cfg.charge.custom(Scope::Bluetooth));
        assert_eq!(cfg.limit_look(Some(0)).size, Density::Full);
        assert_eq!(cfg.limit_look(Some(0)).style, BatteryStyle::Arc);
    }

    #[test]
    fn limit_design_migrates_density_once_without_changing_other_widgets() {
        for (old, size, style) in [
            ("full", Density::Full, "number"),
            ("compact", Density::Full, "number"),
            ("mini", Density::Mini, "contour"),
        ] {
            let cfg = decode_settings(serde_json::json!({
                "density":["compact", old, "compact"], "quota_style":"grid",
                "hidden_providers":["grok"], "priority":"weekly", "ai":false
            }));
            assert_eq!(cfg.density, [Density::Compact, size, Density::Compact]);
            assert_eq!(cfg.quota_style, crate::model::QuotaStyle::Grid);
            assert_eq!(cfg.priority, Priority::Weekly);
            assert!(!cfg.ai && !cfg.provider_visible("grok"));
            let saved = serde_json::to_value(&cfg).unwrap();
            assert_eq!(saved["limit_design"]["style"], style);
            assert_eq!(decode_settings(saved), cfg);
        }
    }

    #[test]
    fn limit_design_unknown_density_keeps_valid_appearance_and_other_settings() {
        let cfg = decode_settings(serde_json::json!({
            "density":["compact", "unknown", "mini"], "filter":"spotify",
            "limit_design":{"style":"bar", "providers":false}
        }));
        assert_eq!(
            cfg.density,
            [Density::Compact, Density::Full, Density::Mini]
        );
        assert_eq!(cfg.limit_look(None).style, BatteryStyle::Bar);
        assert_eq!(cfg.filter, Filter::Spotify);
    }

    #[test]
    fn limit_design_discards_only_invalid_fields_and_unknown_providers() {
        let cfg = decode_settings(serde_json::json!({
            "density":["mini","mini","compact"], "battery_style":"fill", "media":false,
            "limit_design":{
                "style":"future", "size":"full", "icon":"second", "weight":"fine",
                "space": true, "shine":42,
                "providers":{
                    "codex":{"style":"arc","size":"compact","weight":"future","shine":false},
                    "claude":{"style":"future","size":"full","space":"airy"},
                    "cursor":{"icon":"third"}, "grok":5, "0":{"style":"bar"},
                    "unknown":{"style":"ring"}
                }
            }
        }));
        assert_eq!(
            cfg.density,
            [Density::Mini, Density::Mini, Density::Compact]
        );
        assert_eq!(cfg.style, BatteryStyle::Fill);
        assert!(!cfg.media);
        let saved = serde_json::to_value(&cfg).unwrap();
        assert_eq!(
            saved["limit_design"],
            serde_json::json!({
                "style":"number", "weight":"fine", "space":"normal", "shine":true,
                "providers":{
                    "codex":{"style":"arc","shine":false}, "claude":{"size":"full","space":"airy"}
                }
            })
        );
        assert_eq!(decode_settings(saved), cfg);
    }

    #[test]
    fn limit_design_all_reapplies_the_active_field_to_every_provider() {
        use crate::charge::{Change, Space, Weight};
        let mut cfg = Settings::default();
        cfg.toggle_provider(CLIENTS[0].0);
        for i in 0..CLIENTS.len() {
            cfg.adjust_limit(Some(i), Change::Style(BatteryStyle::Ring));
            cfg.adjust_limit(Some(i), Change::Size(Density::Mini));
            cfg.adjust_limit(Some(i), Change::Weight(Weight::Fine));
            cfg.adjust_limit(Some(i), Change::Space(Space::Tight));
            cfg.adjust_limit(Some(i), Change::Shine(false));
        }
        let common = cfg.limit_look(None);
        let mut expected = cfg.limit_look(Some(0));
        for change in [
            Change::Style(BatteryStyle::Number),
            Change::Size(Density::Full),
            Change::Weight(Weight::Regular),
            Change::Space(Space::Normal),
            Change::Shine(true),
        ] {
            cfg.adjust_limit(None, change);
            expected.apply(change);
            cfg = decode_settings(serde_json::to_value(&cfg).unwrap());
            assert_eq!(cfg.limit_look(None), common);
            for i in 0..CLIENTS.len() {
                assert_eq!(cfg.limit_look(Some(i)), expected, "{i} after {change:?}");
                assert_eq!(cfg.custom_limit(i), expected != common);
            }
        }
        assert!(!cfg.provider_visible(CLIENTS[0].0));
    }

    #[test]
    fn limit_design_all_changes_saved_styles_without_clearing_other_fields() {
        use crate::charge::Change;
        let mut cfg = decode_settings(serde_json::json!({
            "limit_design":{"style":"number", "providers":{
                "codex":{"style":"arc","space":"tight","shine":false},
                "claude":{"style":"ring","weight":"bold","size":"mini"},
                "grok":{"style":"number"}
            }}
        }));
        cfg.adjust_limit(None, Change::Style(BatteryStyle::Frame));
        for i in 0..CLIENTS.len() {
            assert_eq!(cfg.limit_look(Some(i)).style, BatteryStyle::Frame);
        }
        let saved = serde_json::to_value(&cfg).unwrap();
        assert_eq!(
            saved["limit_design"]["providers"],
            serde_json::json!({
                "codex":{"space":"tight","shine":false},
                "claude":{"weight":"bold","size":"mini"}
            })
        );
        assert_eq!(decode_settings(saved), cfg);
    }

    #[test]
    fn limit_design_matching_style_removes_only_the_local_style() {
        use crate::charge::{Change, Weight};
        let mut cfg = Settings::default();
        cfg.adjust_limit(None, Change::Size(Density::Mini));
        cfg.adjust_limit(Some(1), Change::Weight(Weight::Bold));
        for i in [0, 1] {
            cfg.adjust_limit(Some(i), Change::Style(BatteryStyle::Contour));
            assert!(cfg.custom_limit(i));
            cfg.adjust_limit(Some(i), Change::Style(BatteryStyle::Number));
        }
        assert!(!cfg.custom_limit(0) && cfg.custom_limit(1));
        let saved = serde_json::to_value(&cfg).unwrap();
        assert_eq!(
            saved["limit_design"]["providers"],
            serde_json::json!({
                (CLIENTS[1].0):{"weight":"bold"}
            })
        );
        let mut restored = decode_settings(saved);
        assert_eq!(restored, cfg);
        assert_eq!(restored.limit_look(None).style, BatteryStyle::Number);
        assert_eq!(restored.limit_look(None).size, Density::Mini);
        restored.adjust_limit(Some(1), Change::Reset);
        assert!(!restored.custom_limit(1));
        assert_eq!(restored.limit_look(Some(1)), restored.limit_look(None));
    }

    #[test]
    fn gallery_reset_restores_limit_styles_without_resizing_the_taskbar() {
        use crate::charge::{Change, Scope, Space, Weight};
        let mut original = Settings::default();
        original.adjust(Scope::Common, Change::Size(Density::Compact));
        original.adjust(Scope::Bluetooth, Change::Style(BatteryStyle::Frame));
        original.toggle_provider("grok");
        let mut cfg = original.clone();
        cfg.adjust_limit(None, Change::Size(Density::Mini));
        cfg.adjust_limit(None, Change::Style(BatteryStyle::Stack));
        cfg.adjust_limit(None, Change::Space(Space::Airy));
        cfg.adjust_limit(Some(0), Change::Weight(Weight::Bold));
        cfg.adjust_limit(Some(1), Change::Shine(false));
        cfg.adjust_limit(None, Change::Reset);
        original.set_widget_size(Widget::Limits, Density::Mini);
        assert_eq!(cfg, original);
    }

    #[test]
    fn limit_design_ignores_icons_compact_and_unknown_provider_indices() {
        use crate::charge::{Change, Icon, Scope};
        let mut cfg = Settings::default();
        cfg.adjust(Scope::Common, Change::Size(Density::Compact));
        cfg.adjust_limit(None, Change::Size(Density::Mini));
        let before = cfg.clone();
        for target in [None, Some(0), Some(usize::MAX)] {
            cfg.adjust_limit(target, Change::Icon(Icon::Third));
            cfg.adjust_limit(target, Change::Size(Density::Compact));
        }
        cfg.adjust_limit(Some(usize::MAX), Change::Reset);
        assert_eq!(cfg.limit_look(Some(usize::MAX)), cfg.limit_look(None));
        assert!(!cfg.custom_limit(usize::MAX));
        assert_eq!(cfg, before);
    }

    #[test]
    fn gallery_reset_keeps_legacy_size_and_charge_overrides_across_a_restart() {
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
        assert_eq!(
            new.look(m),
            crate::charge::Look {
                size: Density::Compact,
                ..Settings::default().look(m)
            }
        );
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
    fn existing_button_choices_outrank_the_retired_simple_switch() {
        let cfg = decode_settings(
            serde_json::json!({"simple_controls":true,"buttons":{"regular":{"previous":false,"play":false,"next":true,"favorite":false}}}),
        );
        assert_eq!(
            cfg.buttons.regular,
            PlayerButtons {
                next: true,
                play: false,
                ..PlayerButtons::PLAY_ONLY
            }
        );
        assert_eq!(cfg.buttons.mini, PlayerButtons::PLAY_ONLY);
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

    #[test]
    fn legacy_wave_and_flow_effects_migrate_to_silk_and_prism() {
        for old in ["line", "wave", "both", "light", "dots", "silk"] {
            let cfg = decode_settings(serde_json::json!({"effect": old}));
            assert_eq!(cfg.effect, Effect::Silk, "{old}");
        }
        for old in ["sweep", "halo", "prism"] {
            let cfg = decode_settings(serde_json::json!({"effect": old}));
            assert_eq!(cfg.effect, Effect::Prism, "{old}");
        }
        assert_eq!(
            decode_settings(serde_json::json!({"effect": "dashes"})).effect,
            Effect::Rhythm
        );
    }
}
