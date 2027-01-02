//! Native folder selection, Explorer reveal and explicit opening of local downloads.
use super::Error;
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf},
    ptr::null_mut,
};
use windows::{
    Win32::{
        Foundation::{E_FAIL, ERROR_CANCELLED, HWND, RPC_E_CHANGED_MODE},
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
            CoTaskMemFree, CoUninitialize,
        },
        UI::Shell::{
            FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST,
            FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
            SHCreateItemFromParsingName, SHGetNameFromIDList, SHOpenFolderAndSelectItems,
            SHParseDisplayName, SIGDN_FILESYSPATH,
        },
    },
    core::{HRESULT, HSTRING, PWSTR, w},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND},
    Storage::FileSystem::{
        FILE_ATTRIBUTE_DEVICE, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
        GetDriveTypeW,
    },
    UI::{
        Shell::{
            FOLDERID_Downloads, KF_FLAG_DONT_VERIFY, SEE_MASK_FLAG_NO_UI, SEE_MASK_IDLIST,
            SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SHGetKnownFolderPath, ShellExecuteExW,
        },
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Present,
    Missing,
    Changed,
    Unavailable,
}

// History is persistent input, so it must pass the same device-name and
// display-control restrictions as a newly suggested download name.
fn unsafe_component(component: &[u8]) -> bool {
    let Ok(name) = std::str::from_utf8(component) else {
        return true;
    };
    if name.ends_with(['.', ' '])
        || name.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' |
            '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
        })
    {
        return true;
    }
    let stem = name.split('.').next().unwrap_or_default().trim();
    ["CON", "NUL", "PRN", "AUX", "CONIN$", "CONOUT$", "CLOCK$"]
        .iter()
        .any(|s| stem.eq_ignore_ascii_case(s))
        || stem.get(..3).is_some_and(|p| {
            (p.eq_ignore_ascii_case("COM") || p.eq_ignore_ascii_case("LPT"))
                && matches!(
                    &stem[3..],
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
        })
}

fn open_type(path: &Path) -> Option<&'static str> {
    const TYPES: &str = "jpg jpeg avif png apng webp gif bmp tif tiff heif heic jxl ico \
        mp4 m4v mov mkv webm avi mpg mpeg 3gp flv wmv ogv ts m2ts mp3 m4a m4b aac opus ogg oga \
        flac alac wav aif aiff wma weba pdf txt";
    drive_root(path)?;
    let name = path.file_name()?.to_str()?;
    if name.starts_with('.')
        || name.trim() != name
        || path
            .as_os_str()
            .as_encoded_bytes()
            .last()
            .is_some_and(|b| matches!(b, b'\\' | b'/'))
    {
        return None;
    }
    let suffix = path.extension()?.to_str()?;
    TYPES
        .split_ascii_whitespace()
        .find(|ty| ty.eq_ignore_ascii_case(suffix))
}

/// Lexical UI hint only. The actual open repeats validation on locked handles.
pub fn can_open(path: &Path) -> bool {
    open_type(path).is_some()
}

fn access_error(err: io::Error, accessible_root: bool) -> Presence {
    if accessible_root
        && matches!(
            err.raw_os_error().map(|n| n as u32),
            Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
        )
    {
        Presence::Missing
    } else {
        Presence::Unavailable
    }
}

pub(super) fn checked_file(path: &Path, size: u64, read: bool) -> Result<Vec<File>, Presence> {
    let (guards, info) = local_entry(path, read)?;
    if !info.is_file() || info.len() != size {
        return Err(Presence::Changed);
    }
    Ok(guards)
}

/// Metadata only. A matching archive can still be located in Explorer.
pub fn inspect(path: &Path, expected_size: u64) -> Presence {
    match checked_file(path, expected_size, false) {
        Ok(_) => Presence::Present,
        Err(state) => state,
    }
}

struct Apartment(bool);
impl Apartment {
    fn enter(require_sta: bool) -> Result<Self, Error> {
        // The modal picker is called on a dedicated STA. Other shell operations
        // can also run on an already initialized COM worker.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == RPC_E_CHANGED_MODE && !require_sta {
            return Ok(Self(false));
        }
        hr.ok().map_err(|_| Error::Folder)?;
        Ok(Self(true))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // Balance both S_OK and S_FALSE after the dialog and its items drop.
            unsafe { CoUninitialize() };
        }
    }
}

fn drive_root(path: &Path) -> Option<[u16; 4]> {
    let [letter, b':', b'\\' | b'/', tail @ ..] = path.as_os_str().as_encoded_bytes() else {
        return None;
    };
    if !letter.is_ascii_alphabetic()
        || tail
            .iter()
            .any(|b| matches!(b, 0..=31 | b':' | b'"' | b'<' | b'>' | b'|' | b'?' | b'*'))
        || tail
            .split(|b| matches!(b, b'\\' | b'/'))
            .any(unsafe_component)
    {
        return None;
    }
    Some([u16::from(*letter), 58, 92, 0])
}

// Reject UNC/device names and mapped network drives before touching an entry.
// Keep each ancestor open without delete sharing until the operation finishes.
// OPEN_REPARSE_POINT lets us reject a junction before walking through it.
fn local_entry(path: &Path, read: bool) -> Result<(Vec<File>, fs::Metadata), Presence> {
    let root = drive_root(path).ok_or(Presence::Unavailable)?;
    // The drive root is a terminated X:\ string. Allow removable, fixed and RAM disks.
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6) {
        return Err(Presence::Unavailable);
    }
    let mut prefix = PathBuf::new();
    let mut guards = Vec::new();
    let mut components = path.components().peekable();
    while let Some(component) = components.next() {
        prefix.push(component);
        if matches!(component, Component::Prefix(_)) {
            continue;
        }
        let last = components.peek().is_none();
        let mut options = OpenOptions::new();
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
        if last && read {
            options.read(true).share_mode(FILE_SHARE_READ);
        } else {
            options
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        }
        let handle = options
            .open(&prefix)
            .map_err(|e| access_error(e, !guards.is_empty()))?;
        let info = handle.metadata().map_err(|_| Presence::Unavailable)?;
        if info.file_attributes()
            & (FILE_ATTRIBUTE_REPARSE_POINT
                | FILE_ATTRIBUTE_DEVICE
                | FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_OPEN
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
            != 0
        {
            return Err(Presence::Unavailable);
        }
        guards.push(handle);
        if last {
            return Ok((guards, info));
        }
        if !info.is_dir() {
            return Err(Presence::Changed);
        }
    }
    Err(Presence::Unavailable)
}

fn is_directory(path: &Path) -> Result<bool, Error> {
    local_entry(path, false)
        .map(|(_, m)| m.is_dir())
        .map_err(|_| Error::Folder)
}

pub(crate) fn local_directory(path: &Path) -> bool {
    matches!(is_directory(path), Ok(true))
}

// The caller passes a non-null, terminated shell string allocated by COM.
unsafe fn take_path(value: PWSTR) -> PathBuf {
    let path = PathBuf::from(OsString::from_wide(unsafe { value.as_wide() }));
    unsafe { CoTaskMemFree(Some(value.as_ptr().cast())) };
    path
}

fn known_downloads() -> Option<PathBuf> {
    let _apartment = Apartment::enter(false).ok()?;
    let mut path = null_mut();
    // DONT_VERIFY avoids creating a directory or testing a redirected share.
    unsafe {
        let hr = SHGetKnownFolderPath(
            &FOLDERID_Downloads,
            KF_FLAG_DONT_VERIFY as u32,
            null_mut(),
            &mut path,
        );
        if hr < 0 || path.is_null() {
            CoTaskMemFree(Some(path.cast()));
            return None;
        }
        Some(take_path(PWSTR(path)))
    }
}

pub fn default_folder() -> Option<PathBuf> {
    known_downloads()
        .filter(|p| local_directory(p))
        .or_else(|| {
            let fallback = PathBuf::from(std::env::var_os("USERPROFILE")?).join("Downloads");
            local_directory(&fallback).then_some(fallback)
        })
}

// File I/O accepts mixed separators but shell parsing can reject them
// with E_INVALIDARG. Use the already checked local path, retaining UTF-16
// code units and without resolving links or adding a device prefix.
fn shell_path(path: &Path) -> HSTRING {
    let path: PathBuf = path.components().collect();
    HSTRING::from(path.as_os_str())
}

fn choose(owner: usize, initial: &Path) -> windows::core::Result<PathBuf> {
    // Called with a live STA. COM retains the initial item, and the window
    // handle is borrowed only for the modal Show call.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            dialog.GetOptions()?
                | FOS_PICKFOLDERS
                | FOS_FORCEFILESYSTEM
                | FOS_PATHMUSTEXIST
                | FOS_NOCHANGEDIR
                | FOS_DONTADDTORECENT,
        )?;
        let start = local_directory(initial)
            .then(|| initial.to_owned())
            .or_else(default_folder);
        if let Some(start) = start {
            let item: IShellItem = SHCreateItemFromParsingName(&shell_path(&start), None)?;
            dialog.SetFolder(&item)?;
        }
        dialog.Show((owner != 0).then_some(HWND(owner as *mut _)))?;
        // GetDisplayName transfers ownership of its COM string to the caller.
        let value = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        if value.is_null() {
            return Err(E_FAIL.into());
        }
        Ok(take_path(value))
    }
}

fn selection(result: windows::core::Result<PathBuf>) -> Result<Option<PathBuf>, Error> {
    match result {
        Ok(path) if local_directory(&path) => Ok(Some(path)),
        Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(None),
        _ => Err(Error::Folder),
    }
}

pub fn pick(owner: usize, initial: &Path) -> Result<Option<PathBuf>, Error> {
    let _apartment = Apartment::enter(true)?;
    selection(choose(owner, initial))
}

const HEADER_LEN: usize = 512;

fn plain_text(data: &[u8]) -> bool {
    let text = match std::str::from_utf8(data) {
        Ok(text) => text,
        // A bounded read may end in the middle of a UTF-8 character.
        Err(e) if data.len() == HEADER_LEN && e.error_len().is_none() => {
            std::str::from_utf8(&data[..e.valid_up_to()]).unwrap_or_default()
        }
        Err(_) => return false,
    };
    let text = text.trim_start_matches('\u{feff}').trim_start();
    !text.is_empty()
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
        && ![
            "<html",
            "<!doctype",
            "<script",
            "<svg",
            "<?xml",
            "#!",
            "[InternetShortcut]",
        ]
        .iter()
        .any(|s| {
            text.get(..s.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(s))
        })
}

// Inspect only a bounded prefix. In particular, .ts is eligible for the media
// player only when it actually contains MPEG transport packets.
fn matches_type(kind: &str, data: &[u8]) -> bool {
    let tag = |at: usize, value: &[u8]| data.get(at..at + value.len()) == Some(value);
    if tag(0, b"MZ") || tag(0, b"PK\x03\x04") || tag(0, b"\x7fELF") {
        return false;
    }
    let container = || tag(4, b"ftyp");
    let mpeg_audio = || matches!(data, [0xff, 0xe0..=0xff, ..]) || tag(0, b"ID3");
    match kind {
        "jpg" | "jpeg" => tag(0, b"\xff\xd8\xff"),
        "png" | "apng" => tag(0, b"\x89PNG\r\n\x1a\n"),
        "gif" => tag(0, b"GIF87a") || tag(0, b"GIF89a"),
        "bmp" => tag(0, b"BM"),
        "ico" => tag(0, b"\0\0\x01\0"),
        "tif" | "tiff" => matches!(
            data,
            [b'I', b'I', 42 | 43, 0, ..] | [b'M', b'M', 0, 42 | 43, ..]
        ),
        "jxl" => tag(0, b"\xff\x0a") || tag(0, b"\0\0\0\x0cJXL \r\n\x87\n"),
        "webp" => tag(0, b"RIFF") && tag(8, b"WEBP"),
        "mp4" | "m4v" | "m4a" | "m4b" | "alac" | "3gp" | "avif" | "heif" | "heic" => container(),
        "mov" => container() || tag(4, b"moov") || tag(4, b"mdat") || tag(4, b"wide"),
        "mkv" | "webm" | "weba" => tag(0, b"\x1a\x45\xdf\xa3"),
        "avi" => tag(0, b"RIFF") && tag(8, b"AVI "),
        "mpeg" | "mpg" => tag(0, b"\0\0\x01"),
        "flv" => tag(0, b"FLV"),
        "wmv" | "wma" => tag(
            0,
            b"\x30\x26\xb2\x75\x8e\x66\xcf\x11\xa6\xd9\0\xaa\0\x62\xce\x6c",
        ),
        "ts" => data.len() >= 188 && tag(0, b"G") && (data.len() == 188 || tag(188, b"G")),
        "m2ts" => data.len() >= 192 && tag(4, b"G") && (data.len() == 192 || tag(196, b"G")),
        "mp3" => mpeg_audio(),
        "aac" => mpeg_audio() || tag(0, b"ADIF"),
        "flac" => tag(0, b"fLaC") || tag(0, b"ID3"),
        "ogg" | "oga" | "ogv" | "opus" => tag(0, b"OggS"),
        "wav" => (tag(0, b"RIFF") || tag(0, b"RF64")) && tag(8, b"WAVE"),
        "aif" | "aiff" => tag(0, b"FORM") && (tag(8, b"AIFF") || tag(8, b"AIFC")),
        "pdf" => tag(0, b"%PDF-"),
        "txt" => plain_text(data),
        _ => false,
    }
}

fn verified(path: &Path, expected_size: u64) -> Result<Vec<File>, Error> {
    let kind = open_type(path).ok_or(Error::Unsafe)?;
    let mut guards = checked_file(path, expected_size, true).map_err(|status| match status {
        Presence::Missing => Error::Missing,
        Presence::Changed => Error::Unsafe,
        _ => Error::Folder,
    })?;
    let mut header = [0; HEADER_LEN];
    let count = expected_size.min(header.len() as u64) as usize;
    let mut file = guards.last().ok_or(Error::Folder)?;
    file.read_exact(&mut header[..count])
        .map_err(|_| Error::Folder)?;
    if !matches_type(kind, &header[..count]) {
        return Err(Error::Unsafe);
    }

    // Pending::create writes exactly this stream. No caller-supplied stream
    // name ever reaches the filesystem. Preserve Windows' Internet-zone checks.
    const ZONE: &[u8] = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    let mut name = path.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    let mut zone = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(name)
        .map_err(|_| Error::Unsafe)?;
    let mut bytes = [0; ZONE.len()];
    if zone.read_exact(&mut bytes).is_err()
        || bytes != ZONE
        || !matches!(zone.read(&mut [0]), Ok(0))
    {
        return Err(Error::Unsafe);
    }
    guards.push(zone);
    Ok(guards)
}

/// Call only after an explicit user click. Keep both data streams and ancestor
/// directories pinned until the synchronous handoff to the file association.
pub fn open_download(path: &Path, expected_size: u64) -> Result<(), Error> {
    let _guards = verified(path, expected_size)?;
    dispatch(path, Action::Open)
}

enum Action {
    Select,
    Explore,
    Open,
}

pub fn reveal(file: &Path) -> Result<(), Error> {
    let (_guards, info) = local_entry(file, false).map_err(|_| Error::Folder)?;
    dispatch(
        file,
        if info.is_dir() {
            Action::Explore
        } else {
            Action::Select
        },
    )
}

fn dispatch(file: &Path, action: Action) -> Result<(), Error> {
    let _apartment = Apartment::enter(false)?;
    let mut id = null_mut();
    // Only the absolute PIDL and a fixed verb go to the shell. Never supply
    // lpFile, command-line parameters or a flag suppressing zone checks.
    unsafe {
        let parsed = SHParseDisplayName(&shell_path(file), None, &mut id, 0, None);
        let result = if parsed.is_err() || id.is_null() {
            Err(Error::Folder)
        } else if matches!(action, Action::Select) {
            SHOpenFolderAndSelectItems(id, None, 0).map_err(|_| Error::Folder)
        } else if matches!(action, Action::Open)
            && !SHGetNameFromIDList(id, SIGDN_FILESYSPATH)
                .is_ok_and(|name| !name.is_null() && take_path(name) == file)
        {
            // A shell alias must not resolve to a different file or extension.
            Err(Error::Unsafe)
        } else {
            let mut request = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_IDLIST | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                lpVerb: if matches!(action, Action::Open) {
                    w!("open")
                } else {
                    w!("explore")
                }
                .as_ptr(),
                lpIDList: id.cast(),
                nShow: SW_SHOWNORMAL,
                ..Default::default()
            };
            (ShellExecuteExW(&mut request) != 0)
                .then_some(())
                .ok_or(Error::Folder)
        };
        CoTaskMemFree(Some(id.cast()));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_direct_local_data_files_are_candidates_for_open() {
        for suffix in [
            "PNG", "jpeg", "webp", "m4a", "MP3", "mp4", "mkv", "ts", "pdf", "txt",
        ] {
            assert!(can_open(Path::new(&format!(
                r"C:/Мои файлы\動画.1.{suffix}"
            ))));
        }
        for suffix in [
            "exe",
            "exe ",
            "lnk",
            "URL",
            "scf",
            "bat",
            "cmd",
            "com",
            "hta",
            "ps1",
            "js",
            "docx",
            "zip",
            "bin",
            "html",
            "svg",
            "m3u8",
            "jpg.exe",
            "txt:other",
            "txt.",
        ] {
            assert!(
                !can_open(Path::new(&format!(r"C:\Saved\file.{suffix}"))),
                "{suffix}"
            );
        }
        for path in [
            "movie.mp4",
            r"C:track.mp3",
            r"\\server\share\a.png",
            r"\\?\C:\file.txt",
            r"\\.\pipe\bad.jpg",
            r"C:\a\..\file.pdf",
            r"C:\CON.mp4",
            r"C:\aux .txt",
            r"C:\LPT¹.png",
            r"C:\COM8\file.pdf",
            r"C:\x.jpg\",
            r"C:\bad:zone\file.jpg",
            "C:\\a\u{202e}.txt",
            "C:\\a\0b.jpg",
            "https://example.test/clip.mp4",
        ] {
            assert!(!can_open(Path::new(path)), "{path:?}");
        }
    }

    #[test]
    fn history_distinguishes_changed_missing_and_offline_without_launching() {
        let exe = std::env::current_exe().unwrap();
        let size = exe.metadata().unwrap().len();
        assert_eq!(inspect(&exe, size), Presence::Present);
        assert!(!can_open(&exe));
        assert_eq!(inspect(&exe, size + 1), Presence::Changed);
        let dir = exe.parent().unwrap();
        assert_eq!(inspect(dir, 0), Presence::Changed);
        assert_eq!(
            inspect(&dir.join("absent-test-file.png"), 17),
            Presence::Missing
        );
        assert_eq!(
            inspect(&dir.join("absent-test-dir/file.mp4"), 17),
            Presence::Missing
        );
        assert_eq!(
            inspect(Path::new(r"\\server\share\file.png"), 17),
            Presence::Unavailable
        );
    }

    #[test]
    fn only_missing_entries_on_an_accessible_drive_count_as_removed() {
        for code in [2, 3] {
            assert_eq!(
                access_error(io::Error::from_raw_os_error(code), true),
                Presence::Missing
            );
            assert_eq!(
                access_error(io::Error::from_raw_os_error(code), false),
                Presence::Unavailable
            );
        }
        for code in [5, 21, 32, 53] {
            assert_eq!(
                access_error(io::Error::from_raw_os_error(code), true),
                Presence::Unavailable
            );
        }
    }

    #[test]
    fn mismatched_data_is_not_handed_off_to_an_association() {
        assert!(matches_type("txt", "あいう\r\nHello".as_bytes()));
        assert!(matches_type("ts", &[0x47; 188]));
        assert!(matches_type("png", b"\x89PNG\r\n\x1a\n"));
        assert!(matches_type("mp4", b"\0\0\0\x18ftypisom"));
        assert!(matches_type("mp3", b"ID3"));
        assert!(matches_type("pdf", b"%PDF-1.6"));
        assert!(!matches_type("ts", b"export const value = 42;"));
        assert!(!matches_type("mp4", b"MZ..ftypisom"));
        for bad in [
            b"\x7fELF".as_slice(),
            b"PK\x03\x04",
            b"\xef\xbb\xbf  <HtML>",
            b"[InternetShortcut]\r\n",
            b"\xff\xfe\xff",
        ] {
            assert!(!matches_type("txt", bad), "{bad:?}");
        }
    }

    #[test]
    fn explicit_open_pins_matching_bytes_and_download_marker_before_dispatch() {
        use std::{
            hash::{BuildHasher, RandomState},
            io::Write,
        };
        let id = RandomState::new().hash_one("open-test");
        let exe = std::env::current_exe().unwrap();
        let mut path = exe.parent().unwrap().as_os_str().to_owned();
        path.push(format!("/履歴-{id:x}.txt"));
        let path = PathBuf::from(path);
        assert_eq!(Path::new(&shell_path(&path).to_string_lossy()), path);
        let mut file = fs::File::create_new(&path).unwrap();
        file.write_all(b"hello").unwrap();
        drop(file);
        assert!(matches!(verified(&path, 5), Err(Error::Unsafe)));
        let mut marker = path.as_os_str().to_owned();
        marker.push(":Zone.Identifier");
        fs::write(&marker, b"[ZoneTransfer]\r\nZoneId=0\r\n").unwrap();
        assert!(matches!(verified(&path, 5), Err(Error::Unsafe)));
        fs::write(&marker, b"[ZoneTransfer]\r\nZoneId=3\r\nZoneId=0\r\n").unwrap();
        assert!(matches!(verified(&path, 5), Err(Error::Unsafe)));
        fs::write(&marker, b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert!(matches!(verified(&path, 4), Err(Error::Unsafe)));
        let locks = verified(&path, 5).unwrap();
        assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
        assert!(fs::OpenOptions::new().write(true).open(&marker).is_err());
        drop(locks);
        fs::write(&path, b"MZ\x90\0x").unwrap();
        assert!(matches!(verified(&path, 5), Err(Error::Unsafe)));
        fs::remove_file(&path).unwrap();
        assert!(matches!(verified(&path, 5), Err(Error::Missing)));
    }

    #[test]
    fn only_unambiguous_absolute_drive_paths_reach_the_shell() {
        for valid in [r"C:\", r"C:\動画\Мои файлы", "C:/Downloads/clip 1.mp4"] {
            assert_eq!(drive_root(Path::new(valid)), Some([67, 58, 92, 0]));
        }
        for invalid in [
            "",
            "relative",
            r"C:relative",
            r"\rooted",
            r"\\server\share",
            r"\\?\UNC\server\share",
            r"\\.\pipe\item",
            "shell:Downloads",
            "https://example.com/",
            r"C:\temp\..\item",
            r"C:\name:stream",
            "C:\\a\0b",
            "C:\\file\"bad",
            r"C:\file. ",
            r"C:\foo\.\item",
        ] {
            assert_eq!(drive_root(Path::new(invalid)), None, "{invalid:?}");
        }
    }

    #[test]
    fn normalize_shell_separators_without_losing_unicode() {
        let path = Path::new("C:/Barlets/Мои файлы\\写真/file.png");
        assert_eq!(
            shell_path(path).to_string_lossy(),
            r"C:\Barlets\Мои файлы\写真\file.png"
        );
    }
    #[test]
    fn cancellation_does_not_replace_the_folder_or_report_failure() {
        let cancelled = HRESULT::from_win32(ERROR_CANCELLED.0);
        assert!(matches!(selection(Err(cancelled.into())), Ok(None)));
        assert!(matches!(selection(Err(E_FAIL.into())), Err(Error::Folder)));
        assert!(matches!(
            selection(Ok(PathBuf::from(r"\\host\share"))),
            Err(Error::Folder)
        ));
    }

    #[test]
    fn directory_checks_do_not_create_a_missing_target() {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().unwrap();
        let missing = dir.join("absent-test-download-folder");
        assert!(local_directory(dir));
        assert!(matches!(selection(Ok(dir.to_owned())), Ok(Some(chosen)) if chosen == dir));
        assert!(!local_directory(&exe));
        assert!(matches!(is_directory(&exe), Ok(false)));
        assert!(!local_directory(&missing));
        assert!(!missing.exists());
    }
}
