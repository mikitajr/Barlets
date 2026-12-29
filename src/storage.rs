use crate::model::{BatteryStyle, Filter, Priority};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub light: bool,
    pub battery: bool,
    pub style: BatteryStyle,
    pub media: bool,
    pub filter: Filter,
    pub motion: bool,
    pub ai: bool,
    pub clock: bool,
    pub priority: Priority,
    pub hidden_providers: Vec<String>,
    pub tray_only: bool,
}
impl Settings {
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
            light: false,
            battery: true,
            style: BatteryStyle::Ring,
            media: true,
            filter: Filter::All,
            motion: true,
            ai: true,
            clock: false,
            priority: Priority::default(),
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
    if key != "settings" && !CLIENTS.iter().any(|c| c.0 == key) {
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
pub fn settings() -> Settings {
    read::<Settings>("settings").unwrap_or_default()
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
