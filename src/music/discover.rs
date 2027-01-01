//! Run once when the player settings open. Inspect only known package
//! families, executable registrations and exact paths. Never read a browser
//! profile, history, window title or a list of tabs.
use super::{Player::*, Source, Sources};
use crate::storage::wide;
use std::{
    env,
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER,
    Storage::Packaging::Appx::GetPackagesByPackageFamily,
    System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    pub installed: Sources,
}
fn package(name: &str) -> bool {
    let mut count = 0;
    let mut length = 0;
    // The sizing call establishes whether this user has a matching package.
    let result = unsafe {
        GetPackagesByPackageFamily(
            wide(name).as_ptr(),
            &mut count,
            null_mut(),
            &mut length,
            null_mut(),
        )
    };
    result == ERROR_INSUFFICIENT_BUFFER && count > 0
}
fn local_path(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
}
fn registered_path<'a>(value: &'a str, file: &str) -> Option<&'a Path> {
    let value = value.trim();
    let path = Path::new(if let Some(quoted) = value.strip_prefix('"') {
        quoted.strip_suffix('"')?
    } else {
        value
    });
    (local_path(path) && super::same_name(path.file_name()?.to_str()?, file)).then_some(path)
}
#[test]
fn registrations_require_a_local_path_with_the_exact_player_filename() {
    let file = "Яндекс Музыка.exe";
    assert!(registered_path(r#" "C:\Music\ЯНДЕКС МУЗЫКА.EXE" "#, file).is_some());
    for path in [
        r"Яндекс Музыка.exe",
        r"C:Яндекс Музыка.exe",
        r"\\Server\Music\Яндекс Музыка.exe",
        r"C:\Music\Яндекс Музыка.exe -play",
        r"C:\Music\Другой Яндекс Музыка.exe",
        r"C:\Music\Яндекс Музыка.exe.bak",
    ] {
        assert!(registered_path(path, file).is_none());
    }
}
fn registered(file: &str) -> bool {
    let key = wide(&format!(
        r"Software\Microsoft\Windows\CurrentVersion\App Paths\{file}"
    ));
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .any(|root| {
            let mut path = [0u16; 1024];
            let mut length = std::mem::size_of_val(&path) as u32;
            // Only read a local path string. A stale record is not an installation.
            let status = unsafe {
                RegGetValueW(
                    root,
                    key.as_ptr(),
                    null(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    path.as_mut_ptr().cast(),
                    &mut length,
                )
            };
            if status != 0 {
                return false;
            }
            let end = path.iter().position(|u| *u == 0).unwrap_or(path.len());
            let Ok(path) = String::from_utf16(&path[..end]) else {
                return false;
            };
            registered_path(&path, file).is_some_and(Path::is_file)
        })
}

pub fn detect() -> Inventory {
    let roots: Vec<PathBuf> = [
        "LOCALAPPDATA",
        "APPDATA",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ]
    .into_iter()
    .filter_map(env::var_os)
    .map(PathBuf::from)
    .filter(|dir| local_path(dir))
    .collect();
    let exists = |s: &str| roots.iter().any(|dir| dir.join(s).is_file());
    let mut installed = Sources::default();
    for (app, family) in [
        (Spotify, "SpotifyAB.SpotifyMusic_zpdnekdrzrea0"),
        (Apple, "AppleInc.AppleMusicWin_nzyj5cx40ttqa"),
        (Apple, "AppleInc.AppleMusic_nzyj5cx40ttqa"),
        (MediaPlayer, "Microsoft.ZuneMusic_8wekyb3d8bbwe"),
        (Screenbox, "18496Starpine.Screenbox_rm8wvch11q4my"),
    ] {
        if package(family) {
            installed.include(Source::app(app));
        }
    }
    for (app, path) in [
        (Spotify, "Spotify/Spotify.exe"),
        (Yandex, "Programs/YandexMusic/Яндекс Музыка.exe"),
        (Yandex, "Programs/YandexMusic/YandexMusic.exe"),
        (Yandex, "Programs/Yandex Music/Яндекс Музыка.exe"),
        (Yandex, "Yandex/YandexMusic/Яндекс Музыка.exe"),
        (Apple, "Apple Music/AppleMusic.exe"),
        (Youtube, "Programs/YouTube Music/YouTube Music.exe"),
        (Youtube, "Programs/youtube-music/YouTube Music.exe"),
        (Youtube, "Programs/ytmdesktop/YouTube Music Desktop App.exe"),
        (
            Youtube,
            "youtube-music-desktop-app/youtube-music-desktop-app.exe",
        ),
        (Youtube, "Programs/Pear Desktop/Pear Desktop.exe"),
        (Soundcloud, "Programs/SoundCloud/SoundCloud.exe"),
        (Vk, "Programs/VK Music/VK Music.exe"),
        (Deezer, "Deezer/Deezer.exe"),
        (Deezer, "Programs/deezer-desktop/Deezer.exe"),
        (Tidal, "TIDAL/TIDAL.exe"),
        (Aimp, "AIMP/AIMP.exe"),
        (Vlc, "VideoLAN/VLC/vlc.exe"),
        (Foobar, "foobar2000/foobar2000.exe"),
        (MediaPlayer, "Windows Media Player/wmplayer.exe"),
        (Amazon, "Amazon Music/Amazon Music.exe"),
        (MusicBee, "MusicBee/MusicBee.exe"),
        (Winamp, "Winamp/winamp.exe"),
    ] {
        let source = Source::app(app);
        if !installed.has(source) && (exists(path) || registered(path.rsplit('/').next().unwrap()))
        {
            installed.include(source);
        }
    }
    let browser = [
        "BraveSoftware/Brave-Browser/Application/brave.exe",
        "Google/Chrome/Application/chrome.exe",
        "Microsoft/Edge/Application/msedge.exe",
        "Mozilla Firefox/firefox.exe",
        "Vivaldi/Application/vivaldi.exe",
        "Programs/Opera/opera.exe",
        "Programs/Opera GX/opera.exe",
        "Yandex/YandexBrowser/Application/browser.exe",
        "Zen Browser/zen.exe",
    ]
    .iter()
    .any(|path| exists(path) || registered(path.rsplit('/').next().unwrap()));
    if browser {
        installed.include(Source::app(Browser));
    }
    Inventory { installed }
}

#[test]
#[ignore = "Read-only check for locally installed music players"]
fn live_music_sources() {
    let start = std::time::Instant::now();
    let inventory = detect();
    eprintln!(
        "detected {:?}, elapsed={:?}",
        inventory
            .installed
            .iter()
            .map(|s| s.player.name())
            .collect::<Vec<_>>(),
        start.elapsed()
    );
}
