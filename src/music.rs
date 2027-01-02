//! Music selection is an allow-list across installed players and native browser sessions.
use crate::{model::Filter, storage::Settings};
use serde::{Deserialize, Serialize};
mod discover;
pub use discover::{AppIcon, Inventory, detect};
pub const MAX_SESSIONS: usize = 8;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Player {
    Spotify = 0,
    Yandex = 1,
    Apple = 2,
    Youtube = 3,
    Soundcloud = 4,
    Vk = 5,
    Deezer = 6,
    Tidal = 7,
    Aimp = 8,
    Vlc = 9,
    Foobar = 10,
    MediaPlayer = 11,
    Screenbox = 12,
    Amazon = 13,
    MusicBee = 14,
    Winamp = 15,
    Bandcamp = 16,
    Browser = 17,
}
use Player::*;
fn same_name(name: &str, expected: &str) -> bool {
    name.eq_ignore_ascii_case(expected)
        || (!expected.is_ascii()
            && name
                .chars()
                .flat_map(char::to_lowercase)
                .eq(expected.chars().flat_map(char::to_lowercase)))
}
impl Player {
    const APPS: [Self; 17] = [
        Spotify,
        Yandex,
        Apple,
        Youtube,
        Soundcloud,
        Vk,
        Deezer,
        Tidal,
        Aimp,
        Vlc,
        Foobar,
        MediaPlayer,
        Screenbox,
        Amazon,
        MusicBee,
        Winamp,
        Browser,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Spotify => "Spotify",
            Yandex => "Yandex Music",
            Apple => "Apple Music",
            Youtube => "YouTube Music",
            Soundcloud => "SoundCloud",
            Vk => "VK Music",
            Deezer => "Deezer",
            Tidal => "TIDAL",
            Aimp => "AIMP",
            Vlc => "VLC",
            Foobar => "foobar2000",
            MediaPlayer => "Media Player",
            Screenbox => "Screenbox",
            Amazon => "Amazon Music",
            MusicBee => "MusicBee",
            Winamp => "Winamp",
            Bandcamp => "Bandcamp",
            Browser => "Browser",
        }
    }
    /// Display names can change with the UI language. Session labels remain
    /// stable when a worker outlives the previous language selection.
    pub fn caption(self) -> &'static str {
        match self {
            Yandex => crate::tr!(music_yandex),
            Vk => crate::tr!(music_vk),
            Browser => crate::tr!(music_browser),
            _ => self.name(),
        }
    }

    /// Resolve a display caption for artwork only. This is never sufficient
    /// to identify an executable, browser site or media session.
    pub fn from_label(name: &str) -> Option<Self> {
        if !name.is_ascii() {
            if same_name(name, "Яндекс Музыка") {
                return Some(Yandex);
            }
            if same_name(name, "VK Музыка") {
                return Some(Vk);
            }
        }
        Self::APPS
            .into_iter()
            .chain([Bandcamp])
            .find(|p| same_name(name, p.name()))
    }
    pub fn video_capable(self) -> bool {
        matches!(self, Vlc | MediaPlayer | Screenbox)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    pub player: Player,
}
impl Source {
    pub const fn app(player: Player) -> Self {
        Self { player }
    }
    const fn bit(self) -> u64 {
        1u64 << (self.player as u8)
    }
}
/// Stable bit positions, independent of display order, discovery or locale.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Sources(u64);
impl Sources {
    const APP_MASK: u64 = 0xffffffff & !(1u64 << (Bandcamp as u8));
    pub fn include(&mut self, source: Source) {
        self.0 |= source.bit();
    }
    pub fn has(self, source: Source) -> bool {
        self.0 & source.bit() != 0
    }
    pub fn merge(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
    pub fn without(self, source: Source) -> Self {
        Self(self.0 & !source.bit())
    }
    pub fn apps(self) -> Self {
        Self(self.0 & Self::APP_MASK)
    }
    pub fn iter(self) -> impl Iterator<Item = Source> {
        Player::APPS
            .into_iter()
            .map(Source::app)
            .filter(move |s| self.has(*s))
    }
    pub fn is_empty(self) -> bool {
        self.apps().0 == 0
    }
    pub fn count(self) -> usize {
        self.apps().0.count_ones() as usize
    }
    pub fn example() -> Self {
        let mut s = Self::default();
        for p in [Spotify, Yandex, Apple, Aimp, Browser] {
            s.include(Source::app(p));
        }
        s
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    chosen: Sources,
    pub multiple: bool,
}
impl From<Filter> for Policy {
    fn from(f: Filter) -> Self {
        let allowed = match f {
            Filter::All => Sources::APP_MASK,
            Filter::Spotify => Source::app(Spotify).bit(),
            Filter::NoBrowsers => Sources::APP_MASK & !Source::app(Browser).bit(),
            Filter::Browsers => Source::app(Browser).bit(),
        };
        Self {
            chosen: Sources(allowed),
            multiple: false,
        }
    }
}
impl Policy {
    pub fn allows(self, s: Source) -> bool {
        self.chosen.has(s)
    }
    pub fn only(self, s: Source) -> bool {
        (self.chosen.0 & Sources::APP_MASK) == s.bit()
    }
}
impl Settings {
    pub fn music(&self) -> Policy {
        // Existing profiles may still name a legacy filter. The first edit
        // replaces it with either an explicit set of players or automatic all.
        Policy {
            chosen: self
                .music_selection
                .unwrap_or_else(|| Policy::from(self.filter).chosen),
            multiple: self.multiple_players,
        }
    }
    pub fn all_sources(&self) -> bool {
        self.filter == Filter::All && self.music_selection.is_none()
    }
    /// Editing one row commits the visible selection across all pages. Starting
    /// from the unrestricted mask would silently include future apps.
    pub fn toggle_available_source(&mut self, source: Source, available: Sources) {
        let visible = available.apps();
        if !visible.has(source) {
            return;
        }
        let selected = self.music().chosen.0 & visible.0;
        self.music_selection = Some(Sources(selected ^ source.bit()));
        self.filter = Filter::All;
    }
    pub fn toggle_all_sources(&mut self) {
        self.music_selection = self.all_sources().then(Sources::default);
        self.filter = Filter::All;
    }
}

/// A Windows browser session identifies an application, not a website.
pub fn browser(id: &str) -> Option<&'static str> {
    let id = id.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    Some(match id.strip_suffix(".exe").unwrap_or(&id) {
        "brave" | "bravesoftware.brave-browser" => "Brave",
        "chrome" | "google chrome" | "googlechrome" => "Chrome",
        "chromium" => "Chromium",
        "msedge" | "microsoft edge" | "microsoft.microsoftedge_8wekyb3d8bbwe!microsoftedge" => {
            "Edge"
        }
        "firefox" | "mozilla firefox" | "308046b0af4a39cb" | "e7cf176e110c211b" => "Firefox",
        "opera" | "operastable" | "opera stable" => "Opera",
        "operagx" | "opera gx" | "operagxstable" => "Opera GX",
        "vivaldi" | "vivaldistable" => "Vivaldi",
        "yandex" | "yandexbrowser" | "yandex browser" => "Yandex Browser",
        "zen" | "zen browser" => "Zen",
        "arc" => "Arc",
        "waterfox" => "Waterfox",
        "librewolf" => "LibreWolf",
        _ => return None,
    })
}

pub fn native(id: &str) -> Option<Player> {
    let id = id.rsplit(['\\', '/']).next()?.to_lowercase();
    let app = id.strip_suffix(".exe").unwrap_or(&id);
    Some(match app {
        "spotify" | "spotifyab.spotifymusic_zpdnekdrzrea0!spotify" => Spotify,
        "яндекс музыка"
        | "яндекс.музыка"
        | "yandex.music"
        | "yandex music"
        | "yandexmusic"
        | "ru.yandex.music"
        | "ru.yandex.desktop.music" => Yandex,
        "applemusic"
        | "apple music"
        | "appleinc.applemusicwin_nzyj5cx40ttqa!app"
        | "appleinc.applemusic_nzyj5cx40ttqa!app"
        | "appleinc.applemusicwin_nzyj5cx40ttqa!applemusic" => Apple,
        "youtube music"
        | "youtube-music"
        | "youtube-music-desktop-app"
        | "ytmdesktop"
        | "ytmdesktop2"
        | "youtube music desktop app"
        | "com.github.th-ch.youtube-music"
        | "pear-desktop"
        | "pear desktop" => Youtube,
        "soundcloud" => Soundcloud,
        "vk music" | "vkmusic" | "vk музыка" => Vk,
        "deezer" | "com.squirrel.deezer.deezer" => Deezer,
        "tidal" | "com.squirrel.tidal.tidal" => Tidal,
        "aimp" | "aimp3" | "aimp4" | "aimp5" => Aimp,
        "vlc" | "videolan.vlc" => Vlc,
        "foobar2000" => Foobar,
        "wmplayer"
        | "microsoft.windows.mediaplayer32"
        | "microsoft.zunemusic_8wekyb3d8bbwe!microsoft.zunemusic"
        | "microsoft.zunemusic_8wekyb3d8bbwe!app" => MediaPlayer,
        "screenbox" | "18496starpine.screenbox_rm8wvch11q4my!app" => Screenbox,
        "amazon music" | "amazonmusic" => Amazon,
        "musicbee" => MusicBee,
        "winamp" => Winamp,
        _ => return None,
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_browser_works_in_both_single_and_multi_player_modes() {
        let source = Source::app(Player::Browser);
        let mut cfg = Settings::first_run();
        assert!(!cfg.multiple_players);
        assert!(cfg.media_progress);
        assert!(cfg.music().allows(source));
        cfg.multiple_players = true;
        assert!(cfg.music().allows(source));
        cfg.music_selection = Some(Sources(Source::app(Player::Spotify).bit()));
        assert!(!cfg.music().allows(source));
        for id in ["Brave", "BRAVE.EXE", "C:\\Applications\\Brave.exe"] {
            assert_eq!(browser(id), Some("Brave"));
            assert_eq!(native(id), None);
        }
        for id in [
            "Spotify",
            "BraveBrowserHelper",
            "chrome.evil",
            "YouTube - Brave",
            "notfirefox.exe",
        ] {
            assert_eq!(browser(id), None);
        }
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.multiple_players && old.media_progress);
        let round: Settings = serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        assert_eq!(round, cfg);
    }

    #[test]
    fn changing_language_keeps_the_same_source_and_artwork() {
        use crate::i18n::{self, Language};
        let previous = i18n::language();
        for player in [Yandex, Vk] {
            let slot = Source::app(player).bit();
            i18n::set_language(Language::Ru);
            let ru = player.caption();
            assert!(!ru.is_ascii());
            i18n::set_language(Language::En);
            assert!(player.caption().is_ascii());
            for label in [ru, player.caption()] {
                assert_eq!(Player::from_label(label), Some(player));
            }
            assert_eq!(Source::app(player).bit(), slot);
        }
        i18n::set_language(previous);
    }
    #[test]
    fn a_single_checked_desktop_player_excludes_future_apps() {
        let spotify = Source::app(Spotify);
        let apple = Source::app(Apple);
        let mut available = Sources::default();
        available.include(spotify);
        available.include(apple);
        let mut cfg = Settings::default();
        assert!(cfg.all_sources());
        cfg.toggle_available_source(apple, available);
        assert!(!cfg.all_sources());
        assert!(cfg.music().only(spotify));
        for source in [Source::app(Browser), Source::app(Aimp)] {
            available.include(source);
            assert!(!cfg.music().allows(source));
        }
        cfg.toggle_available_source(spotify, available);
        assert!(cfg.music_selection.unwrap().is_empty());
        assert!(!available.iter().any(|s| cfg.music().allows(s)));
    }
    #[test]
    fn all_none_and_manual_selection_work_for_apps_and_browser() {
        let mut cfg = Settings::default();
        let available = Sources::example();
        cfg.toggle_all_sources();
        assert!(!cfg.all_sources());
        assert!(cfg.music_selection.unwrap().is_empty());
        cfg.toggle_available_source(Source::app(Vlc), available);
        assert!(cfg.music_selection.unwrap().is_empty());
        let desktop = Source::app(Spotify);
        let browser_src = Source::app(Browser);
        cfg.toggle_available_source(desktop, available);
        assert!(cfg.music().only(desktop));
        cfg.toggle_available_source(browser_src, available);
        assert!(cfg.music().allows(desktop));
        assert!(cfg.music().allows(browser_src));
        assert!(!cfg.music().allows(Source::app(Apple)));
        cfg.toggle_all_sources();
        assert!(cfg.all_sources());
        assert!(available.iter().all(|s| cfg.music().allows(s)));
        assert!(cfg.music().allows(Source::app(Vlc)));
    }
    #[test]
    fn captions_match_exactly_in_both_alphabets() {
        for player in Player::APPS {
            assert_eq!(
                Player::from_label(&player.name().to_uppercase()),
                Some(player)
            );
            assert_eq!(
                Player::from_label(&player.name().to_lowercase()),
                Some(player)
            );
        }
        for other in [
            "Spotify.exe",
            " Spotify",
            "YouTube",
            "юТуб",
            "Яндекс Музыка в браузере",
            "",
        ] {
            assert_eq!(Player::from_label(other), None, "{other}");
        }
    }
    #[test]
    fn legacy_browser_filters_map_to_native_browser_source() {
        let cfg = |filter| {
            Settings {
                filter,
                ..Settings::default()
            }
            .music()
        };
        let browser = Source::app(Browser);
        assert!(cfg(Filter::All).allows(browser));
        assert!(cfg(Filter::Browsers).allows(browser));
        assert!(!cfg(Filter::NoBrowsers).allows(browser));
        assert!(!cfg(Filter::Spotify).allows(browser));
        assert!(!cfg(Filter::Browsers).allows(Source::app(Spotify)));
    }
    #[test]
    fn exact_clients_do_not_alias_other_players() {
        use Player::*;
        for (id, music) in [
            ("Spotify.exe", Spotify),
            ("Яндекс Музыка.exe", Yandex),
            ("Yandex.Music.exe", Yandex),
            ("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", Apple),
            ("AppleMusic.exe", Apple),
            ("YouTube Music.exe", Youtube),
            ("ytmdesktop.exe", Youtube),
            (r"C:\Music\youtube-music-desktop-app.exe", Youtube),
            ("SoundCloud.exe", Soundcloud),
            ("VK Music.exe", Vk),
            ("Deezer.exe", Deezer),
            ("TIDAL.exe", Tidal),
            ("AIMP.exe", Aimp),
            ("foobar2000.exe", Foobar),
            ("vlc.exe", Vlc),
            (
                "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic",
                MediaPlayer,
            ),
            ("18496Starpine.Screenbox_rm8wvch11q4my!App", Screenbox),
        ] {
            assert_eq!(native(id), Some(music), "{id}");
        }
        for id in [
            "kinopoisk.exe",
            "YouTube",
            "YouTube.exe",
            "YouTube-desktop-app.exe",
            "youtube-music-desktop-app-updater.exe",
            "chrome.exe",
            "Brave",
            "Chrome._crx_unverified",
            "Spotify.exe.bak",
            "NotAppleMusic.exe",
            "YandexBrowser",
            "fake!Spotify",
        ] {
            assert_eq!(native(id), None, "{id}");
        }
    }
    #[test]
    fn custom_allow_list_survives_restart_and_ignores_legacy_site_bits() {
        let mut cfg = Settings {
            filter: Filter::Spotify,
            ..Default::default()
        };
        let spotify = Source::app(Player::Spotify);
        let apple = Source::app(Player::Apple);
        let browser = Source::app(Player::Browser);
        assert!(cfg.music().allows(spotify));
        assert!(!cfg.music().allows(apple));
        assert!(!cfg.music().allows(browser));
        cfg.toggle_available_source(browser, Sources::example());
        assert!(cfg.music().allows(browser));
        assert!(cfg.music().allows(spotify));
        cfg.toggle_available_source(spotify, Sources::example());
        assert!(!cfg.music().allows(spotify));
        let mut next: Settings =
            serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        assert!(next.music().allows(browser));
        next.toggle_available_source(browser, Sources::example());
        next.toggle_available_source(apple, Sources::example());
        assert!(!next.music().allows(browser));
        assert!(next.music().allows(apple));
        next.toggle_all_sources();
        assert!(next.music().allows(browser));
        assert!(next.music().allows(apple));
        // Legacy upper-32-bit site masks deserialize without affecting visible sources.
        let legacy: Sources = serde_json::from_str(&format!("{}", 1u64 << 35)).unwrap();
        assert!(legacy.is_empty());
        assert_eq!(legacy.count(), 0);
    }
    #[test]
    fn discovery_has_no_placeholders_and_no_duplicates() {
        let mut s = Sources::default();
        assert_eq!(s.iter().count(), 0);
        s.include(Source::app(Player::Spotify));
        s.include(Source::app(Player::Browser));
        s.include(Source::app(Player::Spotify));
        assert_eq!(s.iter().count(), 2);
        assert_eq!(s.apps().iter().count(), 2);
    }
}
