//! Music selection is an allow-list. A generic browser transport never
//! identifies a site. Web players are opt-in and have separate identities.
use crate::{model::Filter, storage::Settings};
use serde::{Deserialize, Serialize};
mod discover;
pub mod web;
pub use discover::{Inventory, detect};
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
}
use Player::*;
impl Player {
    const APPS: [Self; 16] = [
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
    ];
    const SITES: [Self; 9] = [
        Youtube, Yandex, Apple, Soundcloud, Spotify, Vk, Deezer, Tidal, Bandcamp,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Spotify => "Spotify",
            Yandex => "Яндекс Музыка",
            Apple => "Apple Music",
            Youtube => "YouTube Music",
            Soundcloud => "SoundCloud",
            Vk => "VK Музыка",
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
        }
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
}
impl From<Filter> for Policy {
    fn from(f: Filter) -> Self {
        let allowed = match f {
            Filter::All => u64::MAX,
            Filter::Spotify => Source::app(Spotify).bit(),
            Filter::NoBrowsers => 0xffffffff,
            Filter::Browsers => 0xffffffff00000000,
        };
        Self {
            chosen: Sources(allowed),
            browser: false,
        }
    }
}
impl Policy {
    pub fn allows(self, s: Source) -> bool {
        (!s.web || self.browser) && self.chosen.has(s)
    }
    pub fn only(self, s: Source) -> bool {
        self.chosen.0 == s.bit()
    }
}
impl Settings {
    pub fn music(&self) -> Policy {
        Policy {
            chosen: self
                .music_selection
                .unwrap_or_else(|| Policy::from(self.filter).chosen),
            browser: self.web_music,
        }
    }
    pub fn toggle_source(&mut self, source: Source) {
        self.music_selection = Some(Sources(self.music().chosen.0 ^ source.bit()));
        self.filter = Filter::All;
    }
    pub fn solo(&mut self, source: Source) {
        self.filter = Filter::All;
        self.music_selection = Some(Sources(source.bit()));
    }
    pub fn select_music(&mut self, f: Filter) {
        self.filter = f;
        self.music_selection = None;
    }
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
        cfg.toggle_source(yt);
        assert!(cfg.music().allows(yt));
        assert!(cfg.music().allows(spotify));
        assert!(!cfg.music().allows(browser));
        cfg.toggle_source(spotify);
        assert!(!cfg.music().allows(spotify));
        cfg.web_music = false;
        assert!(!cfg.music().allows(yt));
        let mut next: Settings =
            serde_json::from_slice(&serde_json::to_vec(&cfg).unwrap()).unwrap();
        next.web_music = true;
        assert!(next.music().allows(yt));
        next.solo(apple);
        assert!(!next.music().allows(yt));
        assert!(next.music().allows(apple));
        next.select_music(Filter::All);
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
