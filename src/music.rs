//! Music selection is an allow-list. A generic browser transport never
//! identifies a site. Web players are opt-in and have separate identities.
use crate::{model::Filter, storage::Settings};
use serde::{Deserialize, Serialize};
mod discover;
pub mod web;
pub use discover::{Inventory, detect};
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
    const SITES: [Self; 9] = [
        Youtube, Yandex, Apple, Soundcloud, Spotify, Vk, Deezer, Tidal, Bandcamp,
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
    pub web: bool,
}
impl Source {
    pub const fn app(player: Player) -> Self {
        Self { player, web: false }
    }
    pub const fn site(player: Player) -> Self {
        Self { player, web: true }
    }
    const fn bit(self) -> u64 {
        1u64 << ((self.player as u8) + (self.web as u8) * 32)
    }
}
/// Stable bit positions, independent of display order, discovery or locale.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Sources(u64);
impl Sources {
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
        Self(self.0 & 0xffffffff)
    }
    pub fn sites(self) -> Self {
        Self(self.0 & 0xffffffff00000000)
    }
    pub fn iter(self) -> impl Iterator<Item = Source> {
        Player::APPS
            .into_iter()
            .map(Source::app)
            .chain(Player::SITES.into_iter().map(Source::site))
            .filter(move |s| self.has(*s))
    }
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
    pub fn count(self) -> usize {
        self.0.count_ones() as usize
    }
    pub fn example() -> Self {
        let mut s = Self::default();
        for p in [Spotify, Yandex, Apple, Aimp] {
            s.include(Source::app(p));
        }
        for p in [Youtube, Soundcloud] {
            s.include(Source::site(p));
        }
        s
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    chosen: Sources,
    pub browser: bool,
    pub multiple: bool,
}
impl From<Filter> for Policy {
    fn from(f: Filter) -> Self {
        let allowed = match f {
            Filter::All => u64::MAX,
            Filter::Spotify => Source::app(Spotify).bit(),
            Filter::NoBrowsers => 0xffffffff & !Source::app(Browser).bit(),
            Filter::Browsers => 0xffffffff00000000 | Source::app(Browser).bit(),
        };
        Self {
            chosen: Sources(allowed),
            browser: false,
            multiple: false,
        }
    }
}
impl Policy {
    pub fn allows(self, s: Source) -> bool {
        (!s.web || self.browser)
            && (s.player != Browser || (self.multiple && !s.web))
            && self.chosen.has(s)
    }
    pub fn only(self, s: Source) -> bool {
        self.chosen.0 == s.bit()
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
            browser: self.web_music,
            multiple: self.multiple_players,
        }
    }
    pub fn all_sources(&self) -> bool {
        self.filter == Filter::All && self.music_selection.is_none()
    }
    /// Editing one row commits the visible selection across all pages. Starting
    /// from the unrestricted mask would silently include future apps and sites.
    pub fn toggle_available_source(&mut self, source: Source, available: Sources) {
        let visible = if self.web_music {
            available
        } else {
            available.apps()
        };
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
        "msedge" | "microsoft edge" | "microsoft.microsoftedge_8wekyb3d8bbwe!microsoftedge" => {
            "Edge"
        }
        "firefox" | "mozilla firefox" | "308046b0af4a39cb" | "e7cf176e110c211b" => "Firefox",
        "opera" | "operastable" | "opera stable" => "Opera",
        "operagx" | "opera gx" | "operagxstable" => "Opera GX",
        "vivaldi" | "vivaldistable" => "Vivaldi",
        "yandex" | "yandexbrowser" | "yandex browser" => "Yandex Browser",
        "zen" | "zen browser" => "Zen",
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
pub fn web(name: &str) -> Option<Player> {
    Some(match name {
        "YouTube Music" => Youtube,
        "Yandex Music" => Yandex,
        "Apple Music" => Apple,
        "Spotify" => Spotify,
        "SoundCloud" => Soundcloud,
        "VK" => Vk,
        "Deezer" => Deezer,
        "Tidal" | "TIDAL" => Tidal,
        "Bandcamp" => Bandcamp,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_browser_is_explicit_in_multi_player_and_never_a_named_site() {
        let source = Source::app(Player::Browser);
        let mut cfg = Settings::first_run();
        assert!(!cfg.multiple_players);
        assert!(cfg.media_progress);
        assert!(!cfg.music().allows(source));
        cfg.multiple_players = true;
        assert!(cfg.music().allows(source));
        assert!(!cfg.music().allows(Source::site(Player::Youtube)));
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
    fn a_single_checked_desktop_player_excludes_future_apps_and_sites() {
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
        cfg.web_music = true;
        for source in [
            Source::site(Spotify),
            Source::site(Youtube),
            Source::app(Aimp),
        ] {
            available.include(source);
            assert!(!cfg.music().allows(source));
        }
        cfg.toggle_available_source(spotify, available);
        assert!(cfg.music_selection.unwrap().is_empty());
        assert!(!available.iter().any(|s| cfg.music().allows(s)));
    }
    #[test]
    fn all_none_and_manual_selection_obey_the_browser_opt_in() {
        let mut cfg = Settings::default();
        let available = Sources::example();
        cfg.toggle_all_sources();
        assert!(!cfg.all_sources());
        assert!(cfg.music_selection.unwrap().is_empty());
        cfg.toggle_available_source(Source::site(Youtube), available);
        cfg.toggle_available_source(Source::app(Vlc), available);
        assert!(cfg.music_selection.unwrap().is_empty());
        let desktop = Source::app(Spotify);
        cfg.toggle_available_source(desktop, available);
        cfg.web_music = true;
        assert!(cfg.music().only(desktop));
        cfg.toggle_available_source(Source::site(Youtube), available);
        assert!(cfg.music().allows(desktop));
        assert!(cfg.music().allows(Source::site(Youtube)));
        assert!(!cfg.music().allows(Source::site(Spotify)));
        cfg.toggle_all_sources();
        assert!(cfg.all_sources());
        assert!(available.iter().all(|s| cfg.music().allows(s)));
        cfg.web_music = false;
        assert!(!cfg.music().allows(Source::site(Youtube)));
        assert!(cfg.music().allows(Source::app(Vlc)));
    }
    #[test]
    fn captions_match_exactly_in_both_alphabets() {
        for player in Player::APPS.into_iter().chain(Player::SITES) {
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
    fn enabling_a_group_honors_legacy_browser_filters() {
        let cfg = |filter| {
            Settings {
                multiple_players: true,
                web_music: true,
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
        assert!(cfg(Filter::Browsers).allows(Source::site(Youtube)));
        assert!(!cfg(Filter::Browsers).allows(Source::app(Spotify)));
    }
    #[test]
    fn exact_clients_and_browser_services_do_not_alias_other_players() {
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
        for (name, expected) in [
            ("Spotify", Spotify),
            ("Apple Music", Apple),
            ("YouTube Music", Youtube),
            ("SoundCloud", Soundcloud),
            ("Deezer", Deezer),
            ("Yandex Music", Yandex),
            ("VK", Vk),
            ("Tidal", Tidal),
        ] {
            assert_eq!(web(name), Some(expected));
        }
        for name in [
            "YouTube",
            "YouTube Embeds",
            "YouTube Music (video)",
            "Kinopoisk",
            "Twitch",
            "Other",
            "Netflix",
            "Plex",
            "Jellyfin",
            "",
        ] {
            assert_eq!(web(name), None);
        }
    }
    #[test]
    fn custom_allow_list_is_independent_per_route_and_survives_restart() {
        let mut cfg = Settings {
            filter: Filter::Spotify,
            ..Default::default()
        };
        let spotify = Source::app(Player::Spotify);
        let apple = Source::app(Player::Apple);
        let browser = Source::site(Player::Spotify);
        let yt = Source::site(Player::Youtube);
        assert!(cfg.music().allows(spotify));
        assert!(!cfg.music().allows(apple));
        assert!(!cfg.music().allows(browser));
        cfg.web_music = true;
        cfg.toggle_available_source(yt, Sources::example());
        assert!(cfg.music().allows(yt));
        assert!(cfg.music().allows(spotify));
        assert!(!cfg.music().allows(browser));
        cfg.toggle_available_source(spotify, Sources::example());
        assert!(!cfg.music().allows(spotify));
        cfg.web_music = false;
        assert!(!cfg.music().allows(yt));
        let mut next: Settings =
            serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        next.web_music = true;
        assert!(next.music().allows(yt));
        next.toggle_available_source(yt, Sources::example());
        next.toggle_available_source(apple, Sources::example());
        assert!(!next.music().allows(yt));
        assert!(next.music().allows(apple));
        next.toggle_all_sources();
        assert!(next.music().allows(browser));
        assert!(next.music().allows(apple));
    }
    #[test]
    fn discovery_has_no_placeholders_and_no_duplicates() {
        let mut s = Sources::default();
        assert_eq!(s.iter().count(), 0);
        s.include(Source::app(Player::Spotify));
        s.include(Source::site(Player::Spotify));
        s.include(Source::app(Player::Spotify));
        assert_eq!(s.iter().count(), 2);
        assert_eq!(s.apps().iter().count(), 1);
    }
}
