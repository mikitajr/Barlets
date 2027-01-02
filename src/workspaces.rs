//! The current panel lives in Settings. Switching swaps it with the requested layout.
//! Typed allowlists prevent new private options from leaking into exports.
mod monitors;
use crate::{
    layout::Widget,
    model::{Accent, BatteryStyle, Density, Effect, Filter, Priority},
    storage::{self, ButtonSets, Hotkeys, Settings, TaskbarIcons},
};
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum Profile {
    #[default]
    Everyday,
    Work,
    Gaming,
    Recording,
}
impl Profile {
    pub const ALL: [Self; 4] = [Self::Everyday, Self::Work, Self::Gaming, Self::Recording];
    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Everyday => crate::tr!(space_everyday),
            Self::Work => crate::tr!(space_work),
            Self::Gaming => crate::tr!(space_gaming),
            Self::Recording => crate::tr!(space_recording),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Transfer {
    Export,
    Import,
    Apply,
    Cancel,
    Undo,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FileState {
    #[default]
    Idle,
    Busy,
    Exported,
    Confirm(Profile, usize),
    Imported,
    Restored,
    Failed,
}

macro_rules! preferences {
    ($name:ident { $( $(#[$meta:meta])* $key:ident: $ty:ty, )+ })=>{
        #[derive(Clone,Debug,PartialEq,Serialize,Deserialize)]
        #[serde(deny_unknown_fields)]
        struct $name {$( $(#[$meta])* $key:$ty, )+}
        impl $name{
            fn capture(cfg:&Settings)->Self{
                Self{ $($key:cfg.$key.clone(),)+ }
            }
            fn apply(self,cfg:&mut Settings){
                $(cfg.$key=self.$key;)+
            }
        }
    };
}

preferences!(Panel {
    positions: crate::layout::Anchors,
    screens: crate::screens::Screens,
    locked: bool,
    visibility: crate::visibility::Visibility,
    media: bool,
    ai: bool,
    battery: bool,
    speed: bool,
    mixer: bool,
    microphone: bool,
    downloads: bool,
    speaker: bool,
    brightness: bool,
    timers: bool,
    system: bool,
    density: [Density; 3],
    mini_widgets: Vec<Widget>,
    player_artist_only: bool,
    controls_left: bool,
    control_gap: u8,
    fit_title: bool,
    title_limit: u16,
    effect: Effect,
    motion: bool,
    media_progress: bool,
    buttons: ButtonSets,
    artwork_colors: bool,
    accent: Accent,
    level_colors: bool,
    thin_icons: bool,
    icons: TaskbarIcons,
    style: BatteryStyle,
    charge: crate::charge::Design,
    #[serde(deserialize_with = "crate::charge::LimitDesign::read")]
    limit_design: crate::charge::LimitDesign,
    show_rates: bool,
    live_traffic: bool,
    multiple_players: bool,
    priority: Priority,
    quota_style: crate::model::QuotaStyle,
});

preferences!(Preferences {
    language: crate::i18n::Language,
    hover_delay_ms: u16,
    light: bool,
    follow_windows: bool,
    download_quality: crate::download::Quality,
    quota_forecast: bool,
    reset_alerts: bool,
    bluetooth: bool,
    enabled_devices: [bool; 3],
    show_offline: bool,
    low_level: u8,
    low_notice: bool,
    release_notice: bool,
    corner: crate::notice::Corner,
    notice_secs: u8,
    refresh_mins: u16,
    mic_key: crate::shortcut::Hotkey,
    hotkeys: Hotkeys,
    audio_step: u8,
    active_only: bool,
    extended: bool,
    download_all: bool,
    download_history: bool,
    filter: Filter,
    music_selection: Option<crate::music::Sources>,
    clock: bool,
});

#[derive(Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profiles {
    pub active: Profile,
    saved: [Option<Box<Panel>>; 4],
}
impl Profiles {
    pub fn customized(&self, which: Profile) -> bool {
        which == self.active || self.saved[which as usize].is_some()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.active == Profile::Everyday && self.saved.iter().all(Option::is_none)
    }
}
impl Panel {
    fn preset(mut self, profile: Profile) -> Self {
        if profile == Profile::Everyday {
            return self;
        }
        self.media = profile == Profile::Work;
        self.ai = profile == Profile::Work;
        self.battery = true;
        self.mixer = profile != Profile::Work;
        self.microphone = profile != Profile::Work;
        self.speaker = profile == Profile::Gaming;
        self.downloads = profile == Profile::Work;
        self.speed = false;
        self.brightness = false;
        self.timers = false;
        self.system = profile == Profile::Gaming;
        self.visibility = Default::default();
        self
    }
    fn portable(mut self) -> Self {
        self.screens = self.screens.portable();
        self
    }
}

impl Settings {
    pub fn private_view(&self) -> bool {
        self.workspaces.active == Profile::Recording
    }
    pub fn switch_profile(&mut self, to: Profile) {
        let from = self.workspaces.active;
        if from == to {
            return;
        }
        self.workspaces.saved[from as usize] = Some(Box::new(Panel::capture(self)));
        let dest = self.workspaces.saved[to as usize]
            .take()
            .map(|p| *p)
            .unwrap_or_else(|| {
                let original = self.workspaces.saved[Profile::Everyday as usize]
                    .as_deref()
                    .cloned()
                    .unwrap_or_else(|| Panel::capture(self));
                original.preset(to)
            });
        dest.apply(self);
        self.workspaces.active = to;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backup {
    format: String,
    version: u32,
    preferences: Preferences,
    profiles: Profiles,
    panel: Panel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    screens: Option<monitors::PortableScreens>,
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid Barlets settings")
}

/// In-memory only. Keeps the precise monitor bindings for undo, without
/// rewinding machine-local choices changed since the import.
pub struct RestorePoint {
    preferences: Preferences,
    panel: Panel,
    profiles: Profiles,
}
impl RestorePoint {
    pub fn capture(cfg: &Settings) -> Self {
        Self {
            preferences: Preferences::capture(cfg),
            panel: Panel::capture(cfg),
            profiles: cfg.workspaces.clone(),
        }
    }
    pub fn restore(&self, cfg: &mut Settings) {
        self.preferences.clone().apply(cfg);
        self.panel.clone().apply(cfg);
        cfg.workspaces = self.profiles.clone();
    }
}

impl Backup {
    pub fn from_settings(cfg: &Settings) -> Self {
        let mut profiles = cfg.workspaces.clone();
        for p in profiles.saved.iter_mut().flatten() {
            p.screens = p.screens.portable();
        }
        Self {
            format: "barlets.settings".into(),
            version: 1,
            preferences: Preferences::capture(cfg),
            profiles,
            panel: Panel::capture(cfg).portable(),
            screens: None,
        }
    }
    pub fn summary(&self) -> FileState {
        let mut cfg = Settings::first_run();
        self.preferences.clone().apply(&mut cfg);
        let count = crate::shortcut::HotkeyAction::ALL
            .into_iter()
            .filter(|&k| cfg.active_hotkey(k).parts().is_some())
            .count();
        FileState::Confirm(self.profiles.active, count)
    }
    pub fn apply(self, target: &mut Settings) {
        self.preferences.apply(target);
        self.panel.apply(target);
        target.workspaces = self.profiles;
    }

    fn parse(bytes: &[u8]) -> io::Result<Self> {
        // Reject values the normal settings reader would silently normalize.
        let raw: serde_json::Value = serde_json::from_slice(bytes)?;
        let file: Self = serde_json::from_value(raw.clone())?;
        if file.format != "barlets.settings"
            || file.version != 1
            || !file.screen_maps_valid()
            || file.profiles.saved[file.profiles.active as usize].is_some()
            || serde_json::to_value(&file)? != raw
        {
            return Err(invalid());
        }
        for panel in std::iter::once(&file.panel)
            .chain(file.profiles.saved.iter().flatten().map(Box::as_ref))
        {
            let mut cfg = Settings::default();
            file.preferences.clone().apply(&mut cfg);
            panel.clone().apply(&mut cfg);
            let restored = storage::decode_settings(serde_json::to_value(&cfg)?);
            if Preferences::capture(&restored) != file.preferences
                || Panel::capture(&restored).portable() != *panel
            {
                return Err(invalid());
            }
        }
        Ok(file)
    }
    pub fn read(path: &Path) -> io::Result<Self> {
        Self::parse(&storage::bounded(std::fs::File::open(path)?)?)
    }
    pub fn write(&self, path: &Path) -> io::Result<()> {
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        {
            return Err(invalid());
        }
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() as u64 > storage::LIMIT {
            return Err(invalid());
        }
        Self::parse(&bytes)?;
        storage::write_atomic(path, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        layout::Anchor,
        shortcut::{Hotkey, HotkeyAction},
    };
    #[test]
    fn switch_cycle_returns_the_exact_user_layout_and_remembers_per_profile_changes() {
        let mut cfg = Settings::first_run();
        cfg.positions.0[0] = Anchor::Left(79);
        cfg.brightness = true;
        cfg.set_smart(Widget::Battery, true);
        let everyday = Panel::capture(&cfg);
        cfg.switch_profile(Profile::Work);
        assert!(cfg.ai && cfg.downloads && cfg.media && cfg.battery);
        cfg.positions.0[0] = Anchor::Right(99);
        cfg.set_panel_scale(Density::Mini);
        cfg.controls_left = false;
        let work = Panel::capture(&cfg);
        cfg.switch_profile(Profile::Gaming);
        assert!(cfg.system && cfg.mixer && cfg.microphone && !cfg.downloads && !cfg.ai);
        cfg.switch_profile(Profile::Recording);
        assert!(cfg.private_view());
        let mut cfg = storage::decode_settings(serde_json::to_value(cfg).unwrap());
        cfg.switch_profile(cfg.workspaces.active.next());
        assert_eq!(everyday, Panel::capture(&cfg));
        cfg.switch_profile(Profile::Work);
        assert_eq!(work, Panel::capture(&cfg));
    }

    #[test]
    fn backup_roundtrip_omits_personal_and_local_data_even_inside_inactive_panels() {
        let mut cfg = Settings::first_run();
        cfg.download_folder = Some(r"C:\PRIVATE\Downloads".into());
        cfg.download_proxy = "PRIVATE".to_owned();
        cfg.hidden_bluetooth.push(737_331_712);
        cfg.daylight.enabled = true;
        cfg.daylight.screens.push(683_322_349);
        cfg.icons.widgets.light_level.gauge = crate::storage::Gauge::Ring;
        cfg.set_hotkey(HotkeyAction::NextProfile, Hotkey::CtrlAltM);
        cfg.set_smart(Widget::Microphone, true);
        cfg.positions.0[1] = Anchor::Before(Widget::Timers);
        cfg.switch_profile(Profile::Recording);
        cfg.set_panel_scale(Density::Mini);
        let backup = Backup::from_settings(&cfg);
        let json = serde_json::to_string(&backup).unwrap();
        for token in [
            "PRIVATE",
            "737331712",
            "download_proxy",
            "download_folder",
            "accounts",
            "auto_install",
            "check_updates",
            "brightness_linked",
            "daylight",
            "683322349",
        ] {
            assert!(!json.contains(token), "{token}");
        }

        let restored = Backup::parse(json.as_bytes()).unwrap();
        assert_eq!(
            restored.summary(),
            FileState::Confirm(Profile::Recording, 1)
        );
        let mut local = Settings {
            auto_install: true,
            download_folder: Some(r"D:\destination".into()),
            ..Settings::default()
        };
        restored.apply(&mut local);
        assert!(local.auto_install && local.private_view());
        assert_eq!(local.daylight, Default::default());
        assert_eq!(
            local.download_folder.as_deref(),
            Some(Path::new(r"D:\destination"))
        );
        assert_eq!(Backup::from_settings(&local), backup);
        local.switch_profile(Profile::Everyday);
        assert_eq!(local.positions.0[1], Anchor::Before(Widget::Timers));
        assert_eq!(
            local.icons.widgets.light_level.gauge,
            crate::storage::Gauge::Ring
        );
        assert!(local.visibility.conditional(Widget::Microphone));
    }

    #[test]
    fn reject_invalid_or_nonportable_fields_before_application() {
        let base = serde_json::to_value(Backup::from_settings(&Settings::default())).unwrap();
        let rejects = |v: &serde_json::Value| {
            assert!(Backup::parse(&serde_json::to_vec(v).unwrap()).is_err())
        };
        let mut raw = base.clone();
        raw["version"] = 2.into();
        rejects(&raw);
        let mut raw = base.clone();
        raw["preferences"]["download_proxy"] = "host".into();
        rejects(&raw);
        let mut raw = base.clone();
        raw["panel"]["title_limit"] = 999.into();
        rejects(&raw);
        let mut raw = base;
        raw["panel"]["screens"]["primary_id"] = 86553.into();
        rejects(&raw);
    }
}
