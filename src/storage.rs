use crate::model::{Accent, Backdrop, BatteryStyle, Density, Effect, Filter, Priority};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub positions: crate::layout::Anchors,
    pub locked: bool,
    pub density: [Density; 3],
    pub fit_title: bool,
    pub control_gap: u8,
    pub title_limit: u16,
    pub effect: Effect,
    pub artwork_colors: bool,
    pub accent: Accent,
    pub backdrop: Backdrop,
    pub simple_controls: bool,
    pub spotify_library: bool,
    pub spotify_key: String,
    pub gap: u8,
    pub light: bool,
    pub battery: bool,
    pub bluetooth: bool,
    pub style: BatteryStyle,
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
    pub motion: bool,
    pub ai: bool,
    pub clock: bool,
    pub priority: Priority,
    pub quota_style: crate::model::QuotaStyle,
    pub hidden_providers: Vec<String>,
    pub tray_only: bool,
}
impl Settings {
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
            locked: false,
            density: [Density::Full; 3],
            fit_title: true,
            control_gap: 0,
            title_limit: 144,
            effect: Effect::Line,
            artwork_colors: true,
            accent: Accent::White,
            backdrop: Backdrop::Plain,
            simple_controls: false,
            spotify_library: false,
            spotify_key: String::new(),
            gap: 4,
            light: false,
            battery: true,
            bluetooth: false,
            style: BatteryStyle::Under,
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
fn decode_settings(value: serde_json::Value) -> Settings {
    let legacy = value.get("enabled_devices").is_none();
    let mut cfg: Settings = serde_json::from_value(value).unwrap_or_default();
    // In v1 Ring was the only default. Preserve all explicit styles after this migration.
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
    fn shortcut_is_default_even_in_preference_files_from_the_old_setup_screen() {
        let old = decode_settings(serde_json::json!({"spotify_quick":false,"media":false}));
        assert!(!old.media && !old.spotify_library);
        assert_eq!(old.chord().label(), "Alt + Shift + B");
        let custom = decode_settings(serde_json::json!({"spotify_key":"ctrl+alt+и","speed":true}));
        assert!(custom.speed);
        assert_eq!(custom.chord().label(), "Ctrl + Alt + B");
        let bad = decode_settings(serde_json::json!({"spotify_key":"ctrl+v","speed":true}));
        assert!(bad.speed);
        assert_eq!(bad.chord().label(), "Alt + Shift + B");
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
