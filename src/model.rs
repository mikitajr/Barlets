use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Filter {
    #[default]
    All,
    Spotify,
    NoBrowsers,
    Browsers,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryStyle {
    #[default]
    Under,
    Cells,
    Ring,
    Bar,
    Number,
    Contour,
    Frame,
    Arc,
    Side,
    Dots,
    Fill,
    Stack,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    #[default]
    Short,
    Weekly,
    Lowest,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Spotify,
    Browser,
    App,
}
#[derive(Clone, Copy, Debug)]
pub struct Candidate {
    pub kind: Kind,
    pub playing: bool,
    pub current: bool,
}
/// App IDs are routing hints, never authorization or evidence of a particular tab URL.
pub fn kind(id: &str) -> Kind {
    let id = id
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let app = id.strip_suffix(".exe").unwrap_or(&id);
    match app {
        "spotify" | "spotifyab.spotifymusic_zpdnekdrzrea0!spotify" => Kind::Spotify,
        "chrome" | "chromium" | "msedge" | "microsoftedge" | "brave" | "firefox" | "opera"
        | "operastable" | "operagx" | "vivaldi" | "yandex" | "yandexbrowser" | "browser"
        | "waterfox" | "zen" | "arc" | "librewolf" => Kind::Browser,
        a if [
            "firefox-",
            "chrome.",
            "msedge.",
            "brave.",
            "microsoft.microsoftedge_",
            "opera.",
            "vivaldi.",
        ]
        .iter()
        .any(|prefix| a.starts_with(prefix)) =>
        {
            Kind::Browser
        }
        _ => Kind::App,
    }
}
pub fn choose(filter: Filter, sessions: &[Candidate]) -> Option<usize> {
    sessions
        .iter()
        .enumerate()
        .filter(|(_, s)| match filter {
            Filter::All => true,
            Filter::Spotify => s.kind == Kind::Spotify,
            Filter::Browsers => s.kind == Kind::Browser,
            Filter::NoBrowsers => s.kind != Kind::Browser,
        })
        .min_by_key(|(_, s)| (!s.playing, !s.current))
        .map(|(i, _)| i)
}
pub fn frame_period(exposed: bool, music: bool, sheen: bool) -> u32 {
    match (exposed, music, sheen) {
        (true, true, _) => 32,
        (true, false, true) => 64,
        _ => 0,
    }
}
/// An auto-hidden taskbar can remain visible to Win32 with only two pixels on screen.
pub fn on_screen(top: i32, bottom: i32, screen_top: i32, screen_bottom: i32) -> bool {
    let shown = bottom
        .min(screen_bottom)
        .saturating_sub(top.max(screen_top));
    shown > 0 && shown >= (bottom.saturating_sub(top) / 2).max(1)
}
pub fn animate(playing: bool, motion: bool, visible: bool) -> bool {
    playing && motion && visible
}
pub fn anchor(target: i32, extent: i32, lo: i32, hi: i32) -> i32 {
    (target - extent / 2).clamp(lo, (hi - extent).max(lo))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_spotify_ids_only() {
        for id in [
            "Spotify.exe",
            "Spotify",
            r"C:\Users\Foo\AppData\Roaming\Spotify\Spotify.exe",
            "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify",
        ] {
            assert_eq!(kind(id), Kind::Spotify);
        }
        for id in [
            "NotSpotify.exe",
            "spotify.lyrics",
            "Spotify.exe.backup",
            "fake!Spotify",
        ] {
            assert_eq!(kind(id), Kind::App)
        }
    }
    #[test]
    fn known_browser_ids_are_not_claimed_to_be_youtube() {
        for id in [
            "Chrome.Spotify",
            "chrome.exe",
            "Chrome",
            "MSEdge",
            "Firefox-308046B0AF4A39CB",
            "Brave",
            "OperaStable",
            "Vivaldi",
            "YandexBrowser",
        ] {
            assert_eq!(kind(id), Kind::Browser, "{id}");
        }
    }
    #[test]
    fn only_spotify_even_when_an_active_video_takes_focus() {
        let a = Candidate {
            kind: Kind::Browser,
            playing: true,
            current: true,
        };
        let b = Candidate {
            kind: Kind::Spotify,
            playing: false,
            current: false,
        };
        assert_eq!(choose(Filter::Spotify, &[a, b]), Some(1));
        assert_eq!(choose(Filter::Spotify, &[a]), None);
        assert_eq!(choose(Filter::NoBrowsers, &[a, b]), Some(1));
        assert_eq!(choose(Filter::Browsers, &[a, b]), Some(0));
        assert_eq!(choose(Filter::All, &[a, b]), Some(0));
    }
    #[test]
    fn prefer_playing_then_current_and_preserve_order() {
        let a = Candidate {
            kind: Kind::App,
            playing: false,
            current: true,
        };
        let b = Candidate {
            kind: Kind::Spotify,
            playing: true,
            current: false,
        };
        assert_eq!(choose(Filter::All, &[a, b, b]), Some(1));
        assert_eq!(
            choose(Filter::All, &[b, Candidate { current: true, ..b }]),
            Some(1)
        );
    }
    #[test]
    fn one_timer_follows_the_fastest_visible_effect_and_stops_when_obscured() {
        for music in [false, true] {
            for sheen in [false, true] {
                assert_eq!(frame_period(false, music, sheen), 0);
            }
        }
        assert_eq!(frame_period(true, false, false), 0);
        assert_eq!(frame_period(true, false, true), 64);
        assert_eq!(frame_period(true, true, true), 32);
        assert_eq!(frame_period(true, true, false), 32);
        assert!(on_screen(1032, 1080, 0, 1080));
        assert!(!on_screen(1078, 1126, 0, 1080));
        assert!(on_screen(-1080, -1032, -1080, 0));
        assert!(!on_screen(-110, -62, -58, 1022));
    }
    #[test]
    fn animation_cannot_run_hidden_paused_or_disabled() {
        assert!(animate(true, true, true));
        for (play, motion, visible) in [
            (true, true, false),
            (true, false, true),
            (false, true, true),
        ] {
            assert!(!animate(play, motion, visible));
        }
    }
    #[test]
    fn flyout_clamps_to_work_area_including_left_display() {
        assert_eq!(anchor(-750, 380, -1920, 0), -940);
        assert_eq!(anchor(-2, 380, -1920, 0), -380);
        assert_eq!(anchor(3, 380, 8, 1920), 8);
        assert_eq!(anchor(3, 380, 8, 308), 8);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    #[default]
    Full,
    Compact,
    Mini,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    #[default]
    #[serde(
        alias = "line",
        alias = "both",
        alias = "wave",
        alias = "light",
        alias = "dots"
    )]
    Silk,
    #[serde(alias = "sweep", alias = "halo")]
    Prism,
    #[serde(rename = "dashes", alias = "rhythm")]
    Rhythm,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Appearance {
    Dark,
    Light,
    System,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    White,
    Blue,
    Mint,
    Lilac,
    Peach,
    Rose,
}
impl Accent {
    pub const ALL: [Self; 6] = [
        Self::White,
        Self::Blue,
        Self::Mint,
        Self::Lilac,
        Self::Peach,
        Self::Rose,
    ];
    pub fn rgb(self, light: bool) -> u32 {
        let (dark, day) = match self {
            Self::White => (0xf6f6f7, 0x1b1b1e),
            Self::Blue => (0x80caf8, 0x0067ad),
            Self::Mint => (0x57dfb4, 0x037b5d),
            Self::Lilac => (0xc6a0ff, 0x8252bb),
            Self::Peach => (0xffb184, 0xb35417),
            Self::Rose => (0xff94bf, 0xbc3c76),
        };
        if light { day } else { dark }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaStyle {
    #[default]
    #[serde(alias = "standard")]
    Ink,
    Slate,
    Grid,
    Pairs,
    Paper,
}
impl QuotaStyle {
    pub const ALL: [Self; 5] = [Self::Ink, Self::Slate, Self::Grid, Self::Pairs, Self::Paper];
    pub fn slug(self) -> &'static str {
        match self {
            Self::Ink => "ink",
            Self::Slate => "slate",
            Self::Grid => "grid",
            Self::Pairs => "pairs",
            Self::Paper => "paper",
        }
    }
}
