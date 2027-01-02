//! Inspect only known package families, executable registrations, exact paths,
//! top-level browser process images and the OS default https handler.
//! Never read a browser profile, history, window title or a list of tabs.
use super::{Player::*, Source, Sources};
use crate::storage::wide;
use std::{
    collections::HashMap,
    env,
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
    sync::Arc,
};
use windows::Win32::{
    Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICConvertBitmapSource,
    },
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::WindowsAndMessaging::HICON,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, HWND, LPARAM, RECT},
    Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
    Storage::{FileSystem::GetDriveTypeW, Packaging::Appx::GetPackagesByPackageFamily},
    System::{
        Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
    UI::{
        Shell::{ASSOCSTR_EXECUTABLE, AssocQueryStringW, ExtractIconExW},
        WindowsAndMessaging::{
            DestroyIcon, EnumWindows, GW_OWNER, GetWindow, GetWindowRect, GetWindowThreadProcessId,
            IsIconic, IsWindowVisible, PrivateExtractIconsW,
        },
    },
};
use windows_sys::core::BOOL;

/// Immutable premultiplied BGRA pixels extracted from a local browser executable.
#[derive(Clone, PartialEq, Eq)]
pub struct AppIcon {
    pub side: u32,
    pub pixels: Arc<[u8]>,
}
impl std::fmt::Debug for AppIcon {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("AppIcon")
            .field("side", &self.side)
            .finish()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    pub installed: Sources,
    pub browser_icon: Option<AppIcon>,
    pub browsers: Vec<(&'static str, AppIcon)>,
}

impl Inventory {
    pub fn browser_icon_for(&self, name: Option<&str>) -> Option<&AppIcon> {
        if let Some(label) = name.filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("Browser"))
            && let Some((_, icon)) = self
                .browsers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(label))
        {
            return Some(icon);
        }
        self.browser_icon.as_ref()
    }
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
fn exe_drive(path: &Path) -> Option<[u16; 4]> {
    let text = path.to_str()?;
    let [letter, b':', b'\\', ..] = text.as_bytes() else {
        return None;
    };
    if !letter.is_ascii_alphabetic()
        || text.encode_utf16().count() >= 260
        || text[3..].contains([':', '/', '\0'])
        || text[3..].split('\\').any(|p| matches!(p, "." | ".." | ""))
        || !path.extension()?.eq_ignore_ascii_case("exe")
    {
        return None;
    }
    Some([u16::from(*letter), b':' as u16, b'\\' as u16, 0])
}
fn is_fixed_exe(path: &Path) -> bool {
    let Some(root) = exe_drive(path) else {
        return false;
    };
    // DRIVE_FIXED = 3. Never touch network, removable or inaccessible drives.
    let fixed = unsafe { GetDriveTypeW(root.as_ptr()) == 3 };
    fixed && path.is_file()
}
fn browser_label_from_path(path: &Path) -> Option<&'static str> {
    exe_drive(path)?;
    let file = path.file_name()?.to_str()?.to_ascii_lowercase();
    let has_dir = |needle: &str| {
        path.parent().is_some_and(|dir| {
            dir.components().any(|c| {
                matches!(c, Component::Normal(part) if part.to_str().is_some_and(|s| s.to_ascii_lowercase().contains(needle)))
            })
        })
    };
    Some(match file.as_str() {
        "brave.exe" => "Brave",
        "chrome.exe" => {
            if has_dir("chromium") {
                "Chromium"
            } else {
                "Chrome"
            }
        }
        "chromium.exe" => "Chromium",
        "msedge.exe" => "Edge",
        "firefox.exe" => "Firefox",
        "vivaldi.exe" => "Vivaldi",
        "zen.exe" => "Zen",
        "arc.exe" => "Arc",
        "waterfox.exe" => "Waterfox",
        "librewolf.exe" => "LibreWolf",
        "opera.exe" => {
            if has_dir("opera gx") {
                "Opera GX"
            } else {
                "Opera"
            }
        }
        "browser.exe" => {
            let yandex = path.parent().is_some_and(|dir| {
                dir.components().any(|c| {
                    matches!(c, Component::Normal(part) if part.to_str().is_some_and(|s| s.eq_ignore_ascii_case("yandexbrowser")))
                })
            });
            if yandex {
                "Yandex Browser"
            } else {
                return None;
            }
        }
        _ => return None,
    })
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
fn registered_exe(file: &str) -> Option<PathBuf> {
    let key = wide(&format!(
        r"Software\Microsoft\Windows\CurrentVersion\App Paths\{file}"
    ));
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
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
            continue;
        }
        let end = path.iter().position(|u| *u == 0).unwrap_or(path.len());
        let Ok(path) = String::from_utf16(&path[..end]) else {
            continue;
        };
        if let Some(found) = registered_path(&path, file)
            && found.is_file()
        {
            return Some(found.to_path_buf());
        }
    }
    None
}
fn registered(file: &str) -> bool {
    registered_exe(file).is_some()
}
fn assoc_exe(scheme: &str) -> Option<PathBuf> {
    let assoc = wide(scheme);
    let verb = wide("open");
    let mut len = 0u32;
    let hr = unsafe {
        AssocQueryStringW(
            0,
            ASSOCSTR_EXECUTABLE,
            assoc.as_ptr(),
            verb.as_ptr(),
            null_mut(),
            &mut len,
        )
    };
    if hr < 0 || len <= 1 || len > 1024 {
        return None;
    }
    let mut buf = vec![0u16; len as usize];
    let hr = unsafe {
        AssocQueryStringW(
            0,
            ASSOCSTR_EXECUTABLE,
            assoc.as_ptr(),
            verb.as_ptr(),
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    if hr < 0 {
        return None;
    }
    let end = buf.iter().position(|&u| u == 0).unwrap_or(buf.len());
    let text = String::from_utf16(&buf[..end]).ok()?;
    let path = PathBuf::from(text.trim().trim_matches('"'));
    if !is_fixed_exe(&path) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    if matches!(
        stem.as_str(),
        "explorer" | "rundll32" | "cmd" | "openwith" | "dllhost"
    ) {
        return None;
    }
    Some(path)
}
fn default_browser_exe() -> Option<PathBuf> {
    assoc_exe("https").or_else(|| assoc_exe("http"))
}
fn process_exe(pid: u32) -> Option<PathBuf> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut size = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size) };
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 || size == 0 {
        return None;
    }
    let text = String::from_utf16(buf.get(..size as usize)?).ok()?;
    Some(PathBuf::from(text))
}
fn running_browser_exes(default_exe: Option<&Path>) -> Vec<(Option<&'static str>, PathBuf)> {
    struct State<'a> {
        default_exe: Option<&'a str>,
        seen_pids: Vec<u32>,
        seen_paths: Vec<String>,
        found: Vec<(Option<&'static str>, PathBuf)>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = unsafe { &mut *(lparam as *mut State<'_>) };
        if state.found.len() >= 12 {
            return 0;
        }
        if unsafe { IsWindowVisible(hwnd) } == 0 {
            return 1;
        }
        if !unsafe { GetWindow(hwnd, GW_OWNER) }.is_null() {
            return 1;
        }
        let mut cloaked = 0u32;
        let hr = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&raw mut cloaked).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        };
        if hr >= 0 && cloaked != 0 {
            return 1;
        }
        let iconic = unsafe { IsIconic(hwnd) } != 0;
        if !iconic {
            let mut rc = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if unsafe { GetWindowRect(hwnd, &mut rc) } == 0
                || rc.right - rc.left < 120
                || rc.bottom - rc.top < 80
            {
                return 1;
            }
        }
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        if pid == 0 || state.seen_pids.contains(&pid) {
            return 1;
        }
        state.seen_pids.push(pid);
        let Some(path) = process_exe(pid) else {
            return 1;
        };
        if !is_fixed_exe(&path) {
            return 1;
        }
        let Some(text) = path.to_str() else {
            return 1;
        };
        let label = browser_label_from_path(&path);
        let is_default = state
            .default_exe
            .is_some_and(|def| def.eq_ignore_ascii_case(text));
        if label.is_none() && !is_default {
            return 1;
        }
        let key = text.to_ascii_lowercase();
        if !state.seen_paths.contains(&key) {
            state.seen_paths.push(key);
            state.found.push((label, path));
        }
        1
    }
    let mut state = State {
        default_exe: default_exe.and_then(Path::to_str),
        seen_pids: Vec::new(),
        seen_paths: Vec::new(),
        found: Vec::new(),
    };
    // SAFETY: EnumWindows runs synchronously, borrowing state for this pass.
    unsafe {
        EnumWindows(Some(visit), (&raw mut state) as LPARAM);
    }
    state.found
}

struct ComGuard(bool);
impl ComGuard {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Self(hr.is_ok())
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe {
                CoUninitialize();
            }
        }
    }
}
struct IconHandle(HICON);
impl Drop for IconHandle {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0.0);
        }
    }
}
struct IconExtractor {
    _com: ComGuard,
    factory: Option<IWICImagingFactory>,
    cache: HashMap<String, Option<AppIcon>>,
}
impl IconExtractor {
    fn new() -> Self {
        let com = ComGuard::init();
        let factory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok() };
        Self {
            _com: com,
            factory,
            cache: HashMap::new(),
        }
    }
    fn get(&mut self, path: &Path) -> Option<AppIcon> {
        if !is_fixed_exe(path) {
            return None;
        }
        let text = path.to_str()?;
        let key = text.to_ascii_lowercase();
        if let Some(cached) = self.cache.get(&key) {
            return cached.clone();
        }
        let icon = self.read(text);
        self.cache.insert(key, icon.clone());
        icon
    }
    fn read(&self, path: &str) -> Option<AppIcon> {
        let factory = self.factory.as_ref()?;
        let wide_path = wide(path);
        let mut raw = null_mut();
        let mut icon_id = 0u32;
        let count = unsafe {
            PrivateExtractIconsW(wide_path.as_ptr(), 0, 64, 64, &mut raw, &mut icon_id, 1, 0)
        };
        let handle = if count >= 1 && count != u32::MAX && !raw.is_null() {
            IconHandle(HICON(raw))
        } else {
            if !raw.is_null() {
                unsafe {
                    DestroyIcon(raw);
                }
            }
            let mut fallback = null_mut();
            let n = unsafe { ExtractIconExW(wide_path.as_ptr(), 0, &mut fallback, null_mut(), 1) };
            if n != 1 || fallback.is_null() {
                if !fallback.is_null() {
                    unsafe {
                        DestroyIcon(fallback);
                    }
                }
                return None;
            }
            IconHandle(HICON(fallback))
        };
        unsafe {
            let bitmap = factory.CreateBitmapFromHICON(handle.0).ok()?;
            let src = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &bitmap).ok()?;
            let (mut width, mut height) = (0, 0);
            src.GetSize(&mut width, &mut height).ok()?;
            if !(1..=256).contains(&width) || width != height {
                return None;
            }
            let mut pixels = Arc::<[u8]>::from(vec![0u8; (4 * width * height) as usize]);
            src.CopyPixels(null(), width * 4, Arc::get_mut(&mut pixels)?)
                .ok()?;
            pixels.chunks_exact(4).any(|p| p[3] > 0).then_some(AppIcon {
                side: width,
                pixels,
            })
        }
    }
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
    let known_browsers = [
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
        r"Google\Chrome\Application\chrome.exe",
        r"Chromium\Application\chrome.exe",
        r"Microsoft\Edge\Application\msedge.exe",
        r"Mozilla Firefox\firefox.exe",
        r"Vivaldi\Application\vivaldi.exe",
        r"Programs\Opera\opera.exe",
        r"Programs\Opera GX\opera.exe",
        r"Yandex\YandexBrowser\Application\browser.exe",
        r"Zen Browser\zen.exe",
        r"Waterfox\waterfox.exe",
        r"LibreWolf\librewolf.exe",
    ];
    let mut installed_browsers = Vec::new();
    for rel in known_browsers {
        let found = roots
            .iter()
            .find_map(|dir| {
                let p = dir.join(rel);
                is_fixed_exe(&p).then_some(p)
            })
            .or_else(|| {
                let file = rel.rsplit('\\').next()?;
                let p = registered_exe(file)?;
                (is_fixed_exe(&p) && browser_label_from_path(&p).is_some()).then_some(p)
            });
        if let Some(p) = found {
            installed_browsers.push(p);
        }
    }
    let default_exe = default_browser_exe();
    let running = running_browser_exes(default_exe.as_deref());
    if default_exe.is_some() || !running.is_empty() || !installed_browsers.is_empty() {
        installed.include(Source::app(Browser));
    }
    let mut extractor = IconExtractor::new();
    let browser_icon = running
        .iter()
        .find_map(|(_, path)| extractor.get(path))
        .or_else(|| default_exe.as_deref().and_then(|p| extractor.get(p)))
        .or_else(|| installed_browsers.iter().find_map(|p| extractor.get(p)));
    let mut browsers: Vec<(&'static str, AppIcon)> = Vec::new();
    let mut add = |label: &'static str, icon: AppIcon| {
        if !browsers.iter().any(|(k, _)| *k == label) {
            browsers.push((label, icon));
        }
    };
    for (label, path) in &running {
        if let Some(label) = *label
            && let Some(icon) = extractor.get(path)
        {
            add(label, icon);
        }
    }
    if let Some(path) = default_exe.as_deref()
        && let Some(label) = browser_label_from_path(path)
        && let Some(icon) = extractor.get(path)
    {
        add(label, icon);
    }
    for path in &installed_browsers {
        if let Some(label) = browser_label_from_path(path)
            && let Some(icon) = extractor.get(path)
        {
            add(label, icon);
        }
    }
    Inventory {
        installed,
        browser_icon,
        browsers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn browser_paths_disambiguate_variants_and_reject_helpers() {
        for (path, expected) in [
            (
                r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
                Some("Brave"),
            ),
            (
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                Some("Chrome"),
            ),
            (
                r"C:\Users\Demo\AppData\Local\Chromium\Application\chrome.exe",
                Some("Chromium"),
            ),
            (
                r"C:\Users\Demo\AppData\Local\Programs\Opera\opera.exe",
                Some("Opera"),
            ),
            (
                r"C:\Users\Demo\AppData\Local\Programs\Opera GX\opera.exe",
                Some("Opera GX"),
            ),
            (
                r"C:\Users\Demo\AppData\Local\Yandex\YandexBrowser\Application\browser.exe",
                Some("Yandex Browser"),
            ),
            (r"C:\Program Files\OtherApp\browser.exe", None),
            (
                r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application\msedgewebview2.exe",
                None,
            ),
            (
                r"C:\Program Files\BraveSoftware\BraveBrowserHelper.exe",
                None,
            ),
            (r"\\server\share\chrome.exe", None),
        ] {
            assert_eq!(browser_label_from_path(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn browser_icon_lookup_prefers_named_session_then_running_or_default() {
        let icon = |b: u8| AppIcon {
            side: 1,
            pixels: [b, 0, 0, 255].into(),
        };
        let inv = Inventory {
            installed: Sources::example(),
            browser_icon: Some(icon(1)),
            browsers: vec![("Chrome", icon(2)), ("Brave", icon(3))],
        };
        assert_eq!(inv.browser_icon_for(Some("Chrome")), Some(&icon(2)));
        assert_eq!(inv.browser_icon_for(Some("chrome")), Some(&icon(2)));
        assert_eq!(inv.browser_icon_for(Some("Firefox")), Some(&icon(1)));
        assert_eq!(inv.browser_icon_for(Some("Browser")), Some(&icon(1)));
        assert_eq!(inv.browser_icon_for(Some("")), Some(&icon(1)));
        assert_eq!(inv.browser_icon_for(None), Some(&icon(1)));
        let empty = Inventory::default();
        assert_eq!(empty.browser_icon_for(Some("Chrome")), None);
        assert_eq!(empty.browser_icon_for(None), None);
    }

    #[test]
    #[ignore = "Read-only check for locally installed music players"]
    fn live_music_sources() {
        let start = std::time::Instant::now();
        let default_label = default_browser_exe()
            .as_deref()
            .and_then(browser_label_from_path);
        let inventory = detect();
        let labels: Vec<_> = inventory
            .browsers
            .iter()
            .map(|(k, v)| (*k, v.side))
            .collect();
        eprintln!(
            "detected {:?}, default_browser={default_label:?}, primary_icon_side={:?}, browser_icons={labels:?}, elapsed={:?}",
            inventory
                .installed
                .iter()
                .map(|s| s.player.name())
                .collect::<Vec<_>>(),
            inventory.browser_icon.as_ref().map(|i| i.side),
            start.elapsed()
        );
        assert!(default_browser_exe().is_some());
        let primary = inventory
            .browser_icon
            .as_ref()
            .expect("expected extracted browser icon on Windows");
        assert!(primary.side >= 16 && primary.side <= 256);
        assert_eq!(
            primary.pixels.len(),
            (primary.side * primary.side * 4) as usize
        );
        assert!(
            primary
                .pixels
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
    }
}
