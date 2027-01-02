//! Treat server names as untrusted display text. Publish only by renaming the
//! original open handle after writing the Internet zone marker and all bytes.
use super::Error;
use std::{
    fs::{File, OpenOptions},
    hash::{BuildHasher, RandomState},
    io::{self, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix},
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES,
    FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FileDispositionInfo,
    FileRenameInfo, GetDriveTypeW, SetFileInformationByHandle,
};

const MAX_NAME: usize = 220;

// Only known data formats can become the final suffix. Default to .bin.
// Reject known active downloads even when a title or a misleading
// Content-Type tries to override the filename.
const SAFE: &str = "bin jpg jpeg avif png apng webp gif bmp tif tiff heif heic jxl ico \
    mp4 m4v mov mkv webm avi mpg mpeg 3gp flv wmv ogv ts m2ts mp3 m4a m4b aac opus ogg oga \
    flac alac wav aif aiff wma weba srt vtt ass \
    pdf txt md csv tsv json rtf doc docx xls xlsx ppt pptx odt ods odp epub mobi \
    zip rar 7z tar gz gzip bz2 tgz xz zst";
const ACTIVE: &str = "exe com scr msi msp mst msu msix msixbundle appx appxbundle appinstaller \
    application gadget dll sys ocx cpl pif reg inf ini drv chm hlp hta htm html mht mhtml svg \
    cmd bat ps1 ps2 psc1 psc2 psd1 psm1 ps1xml js jse vbs vbe vb ws wsf wsc wsh sct sh py pyw \
    jar jnlp lnk url webloc scf website settingcontent-ms library-ms search-ms searchconnector-ms \
    desktop rdp diagcab cab iso img vhd vhdx docm xlsm pptm xll xlam addin \
    msc csh bash pl php rb lua command workflow action pkg dmg apk \
    crt cer pfx p12 appref-ms vmdk xht xhtml svgz";
const BAD: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

fn listed(list: &str, ext: &str) -> bool {
    list.split_ascii_whitespace()
        .any(|e| e.eq_ignore_ascii_case(ext))
}

fn mime_extension(mime: &str) -> Result<&'static str, Error> {
    let kind = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    Ok(match kind.as_str() {
        "application/x-msdownload"
        | "application/x-ms-shortcut"
        | "application/x-msdos-windows"
        | "application/x-msdos-program"
        | "application/x-dosexec"
        | "application/vnd.microsoft.portable-executable"
        | "application/x-msi"
        | "application/x-powershell"
        | "application/javascript"
        | "text/javascript"
        | "application/x-javascript"
        | "application/java-archive"
        | "image/svg+xml"
        | "application/x-sh"
        | "application/hta"
        | "text/html"
        | "application/xhtml+xml" => return Err(Error::Unsafe),
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/avif" => "avif",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        "image/heic" => "heic",
        "image/heif" => "heif",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "video/mp2t" => "ts",
        "video/x-matroska" => "mkv",
        "video/mpeg" => "mpg",
        "video/x-msvideo" => "avi",
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/aac" => "aac",
        "audio/ogg" | "application/ogg" => "ogg",
        "audio/webm" => "weba",
        "audio/opus" => "opus",
        "audio/flac" | "audio/x-flac" => "flac",
        "audio/wav" | "audio/x-wav" => "wav",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "application/json" => "json",
        "application/pdf" => "pdf",
        "application/epub+zip" => "epub",
        "application/msword" => "doc",
        "application/vnd.ms-excel" => "xls",
        "application/vnd.ms-powerpoint" => "ppt",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "application/zip" | "application/x-zip-compressed" => "zip",
        "application/x-7z-compressed" => "7z",
        "application/vnd.rar" | "application/x-rar-compressed" => "rar",
        "application/gzip" | "application/x-gzip" => "gz",
        "application/x-tar" => "tar",
        _ => "bin",
    })
}

fn reserved(name: &str) -> bool {
    let base = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) {
        return true;
    }
    base.strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"))
        .is_some_and(|s| {
            matches!(
                s,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
}

fn unsafe_text(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || matches!(c,
                '\u{ad}' | '\u{61c}' | '\u{200b}'..='\u{200f}' |
                '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            )
    })
}

fn check_component(name: &str) -> Result<(), Error> {
    if name.contains(BAD) || unsafe_text(name) || reserved(name) || matches!(name, "." | "..") {
        Err(Error::Unsafe)
    } else {
        Ok(())
    }
}

pub(super) fn validate(name: &str) -> Result<(), Error> {
    check_component(name)?;
    if name.starts_with('.')
        || name.trim() != name
        || name.encode_utf16().count() > MAX_NAME
        || !name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| listed(SAFE, ext))
    {
        return Err(Error::Unsafe);
    }
    Ok(())
}

// Split on unquoted semicolons. Backslashes and escaped quotes aren't
// legal filename characters on Windows. Extended UTF-8 wins in either order.
fn suggested(header: &str) -> Result<Option<&str>, Error> {
    let (mut plain, mut extended) = (None, None);
    let mut quoted = false;
    for field in header.split(|c| {
        if c == '"' {
            quoted = !quoted;
        }
        !quoted && c == ';'
    }) {
        let Some((key, value)) = field.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(value);
        let (slot, text) = if key.eq_ignore_ascii_case("filename*") {
            let mut fields = value.splitn(3, '\'');
            let (Some(charset), Some(_language), Some(encoded)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if !charset.eq_ignore_ascii_case("utf-8") {
                continue;
            }
            (&mut extended, encoded)
        } else if key.eq_ignore_ascii_case("filename") {
            (&mut plain, value)
        } else {
            continue;
        };
        if slot.replace(text).is_some() {
            return Err(Error::Unsafe);
        }
    }
    if quoted {
        return Err(Error::Unsafe);
    }
    Ok(extended.or(plain).filter(|s| !s.is_empty()))
}

fn decode(name: &str) -> Result<String, Error> {
    let mut bytes = Vec::with_capacity(name.len());
    let mut input = name.as_bytes();
    while let Some((&ch, rest)) = input.split_first() {
        if ch == b'%'
            && let [hi, lo, tail @ ..] = rest
            && let (Some(a), Some(b)) = (char::from(*hi).to_digit(16), char::from(*lo).to_digit(16))
        {
            bytes.push((a * 16 + b) as u8);
            input = tail;
        } else {
            bytes.push(ch);
            input = rest;
        }
    }
    String::from_utf8(bytes).map_err(|_| Error::Invalid)
}

/// For queue labels only. Never include a path, query or control characters in
/// the row. The real output name is resolved from the response at save time.
pub(super) fn queue_leaf(path: &str) -> Option<String> {
    let leaf = path.rsplit('/').next()?;
    if leaf.len() > MAX_NAME * 12 {
        return None;
    }
    let decoded = decode(leaf).ok()?;
    check_component(&decoded).ok()?;
    let (stem, ext) = decoded.rsplit_once('.')?;
    (!stem.is_empty()
        && (1..=8).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        && decoded.trim() == decoded
        && decoded.chars().count() <= MAX_NAME)
        .then_some(decoded)
}

pub(super) fn filename(
    url: &str,
    disposition: &str,
    mime: &str,
    title: &str,
) -> Result<String, Error> {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let leaf = path
        .split_once("://")
        .and_then(|(_, host)| host.split_once('/'))
        .and_then(|(_, path)| path.rsplit('/').next())
        .unwrap_or_default();
    let source = decode(suggested(disposition)?.unwrap_or(leaf))?;
    check_component(&source)?;
    let source = source.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if source
        .rsplit_once('.')
        .is_some_and(|(_, ext)| listed(ACTIVE, ext.trim()))
    {
        return Err(Error::Unsafe);
    }
    let fallback = mime_extension(mime)?;
    let (stem, ext) = source
        .rsplit_once('.')
        .filter(|(_, ext)| listed(SAFE, ext))
        .unwrap_or((source, fallback));
    let title = title.replace(BAD, "_");
    let title = title.trim();
    let stem = if !title.is_empty() {
        title
            .rsplit_once('.')
            .filter(|(_, e)| e.eq_ignore_ascii_case(ext))
            .map_or(title, |(s, _)| s)
    } else {
        stem
    };
    let mut left = MAX_NAME - 1 - ext.len();
    let mut shortened = String::new();
    for c in stem.chars() {
        if left < c.len_utf16() {
            break;
        }
        left -= c.len_utf16();
        shortened.push(c);
    }
    let stem = shortened.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let stem = if stem.is_empty() { "download" } else { stem };
    let result = format!("{stem}.{ext}");
    validate(&result)?;
    Ok(result)
}

// Pin every path component against replacement while creating the file and
// its named stream. Opening junctions themselves avoids following redirects.
pub(super) fn lock_folder(folder: &Path) -> Result<Vec<File>, Error> {
    let mut parts = folder.components();
    let drive = match parts.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => drive,
            _ => return Err(Error::Folder),
        },
        _ => return Err(Error::Folder),
    };
    if parts.next() != Some(Component::RootDir) || !drive.is_ascii_alphabetic() {
        return Err(Error::Folder);
    }
    for part in parts {
        let Component::Normal(name) = part else {
            return Err(Error::Folder);
        };
        let bytes = name.as_encoded_bytes();
        if bytes.contains(&b':') || matches!(bytes.last(), Some(b'.' | b' ')) {
            return Err(Error::Folder);
        }
    }
    let root = [u16::from(drive), 58, 92, 0];
    // SAFETY: null-terminated drive root. Only removable, fixed and RAM disks.
    if !matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, 2 | 3 | 6) {
        return Err(Error::Folder);
    }
    folder
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|dir| {
            let guard = OpenOptions::new()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(dir)
                .map_err(|_| Error::Folder)?;
            let meta = guard.metadata().map_err(|_| Error::Folder)?;
            if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(Error::Folder);
            }
            Ok(guard)
        })
        .collect()
}

fn publish(file: &File, target: &Path, replace: bool) -> io::Result<()> {
    let path: Vec<_> = target.as_os_str().encode_wide().collect();
    if path.len() >= 32_767 {
        return Err(io::ErrorKind::InvalidFilename.into());
    }
    let bytes = size_of::<FILE_RENAME_INFO>() + path.len() * 2;
    let mut buffer = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    let request = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: the aligned zeroed buffer holds the header, UTF-16 absolute
    // path and its terminator. RootDirectory stays null and ReplaceIfExists
    // is explicitly requested only for verified managed tool updates.
    // The handle and buffer survive the synchronous rename.
    let ok = unsafe {
        (*request).Anonymous.ReplaceIfExists = replace;
        (*request).FileNameLength = (path.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(
            path.as_ptr(),
            (&raw mut (*request).FileName).cast(),
            path.len(),
        );
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileRenameInfo,
            request.cast(),
            bytes as u32,
        )
    };
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub(super) struct Pending {
    file: File,
    zone: Option<File>,
    _guards: Vec<File>,
    folder: PathBuf,
    name: String,
    published: bool,
}

impl Pending {
    pub(super) fn create(folder: &Path, name: &str) -> Result<Self, Error> {
        Self::stage(folder, name, false)
    }
    pub(super) fn track(folder: &Path) -> Result<Self, Error> {
        Self::stage(folder, "track.mp4", true)
    }
    pub(super) fn stream(&mut self) -> &mut File {
        &mut self.file
    }
    fn stage(folder: &Path, name: &str, readable: bool) -> Result<Self, Error> {
        validate(name)?;
        let guards = lock_folder(folder)?;
        for _ in 0..16 {
            let path = folder.join(format!(
                ".barlets-{:016x}.part",
                RandomState::new().hash_one(name)
            ));
            let file = match OpenOptions::new()
                .create_new(true)
                .write(true)
                .access_mode(
                    FILE_GENERIC_WRITE | DELETE | if readable { FILE_GENERIC_READ } else { 0 },
                )
                .share_mode(0)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&path)
            {
                Ok(file) => file,
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(Error::Disk),
            };
            let mut pending = Self {
                file,
                zone: None,
                _guards: guards,
                folder: folder.into(),
                name: name.into(),
                published: false,
            };
            let mut zone = path.into_os_string();
            zone.push(":Zone.Identifier");
            // Refuse volumes that cannot carry the Internet zone marker.
            // Grant only the sharing required for the final rename.
            let mut marker = OpenOptions::new()
                .create_new(true)
                .write(true)
                .share_mode(FILE_SHARE_DELETE)
                .open(zone)
                .map_err(|_| Error::Folder)?;
            marker
                .write_all(b"[ZoneTransfer]\r\nZoneId=3\r\n")
                .map_err(|_| Error::Disk)?;
            pending.zone = Some(marker);
            return Ok(pending);
        }
        Err(Error::Busy)
    }

    pub(super) fn write(&mut self, data: &[u8]) -> Result<(), Error> {
        self.file.write_all(data).map_err(|_| Error::Disk)
    }

    fn sync(&self) -> Result<(), Error> {
        self.zone
            .as_ref()
            .ok_or(Error::Incomplete)?
            .sync_all()
            .map_err(|_| Error::Disk)?;
        self.file.sync_all().map_err(|_| Error::Disk)
    }

    // Only the two verified installers can publish an executable. Ordinary
    // downloads still pass through validate and the safe suffix allowlist.
    pub(super) fn finish_tool(
        self,
        tool: super::external::Tool,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), Error> {
        self.finish_tool_replace(tool, false, cancel)
    }

    pub(super) fn finish_tool_replace(
        mut self,
        tool: super::external::Tool,
        replace: bool,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(), Error> {
        let target = self.folder.join(format!("{}.exe", tool.name()));
        self.sync()?;
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        publish(&self.file, &target, replace).map_err(|err| match err.kind() {
            io::ErrorKind::AlreadyExists | io::ErrorKind::PermissionDenied => Error::Busy,
            _ => Error::Disk,
        })?;
        self.published = true;
        Ok(())
    }

    pub(super) fn finish(mut self) -> Result<PathBuf, Error> {
        self.sync()?;
        let (stem, ext) = self.name.rsplit_once('.').ok_or(Error::Unsafe)?;
        // Keep multi-part archive extensions together on name collisions.
        let split = if listed("gz gzip bz2 xz zst", ext)
            && let Some((base, tar)) = stem.rsplit_once('.')
            && tar.eq_ignore_ascii_case("tar")
        {
            base.len()
        } else {
            stem.len()
        };
        let (stem, suffix) = self.name.split_at(split);
        for index in 0..10_000 {
            let target = if index == 0 {
                self.folder.join(&self.name)
            } else {
                self.folder.join(format!("{stem} ({index}){suffix}"))
            };
            let Err(err) = publish(&self.file, &target, false) else {
                self.published = true;
                return Ok(target);
            };
            if err.kind() != io::ErrorKind::AlreadyExists && target.symlink_metadata().is_err() {
                return Err(Error::Disk);
            }
        }
        Err(Error::Busy)
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        if self.published {
            return;
        }
        let remove = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: this handle still owns DELETE access to our newly created
        // partial. Never remove by path, which could name someone else's file.
        unsafe {
            SetFileInformationByHandle(
                self.file.as_raw_handle(),
                FileDispositionInfo,
                (&raw const remove).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_utf8_takes_priority_and_query_never_becomes_a_filename() {
        let header =
            "attachment; filename=\"fallback.mp3\"; filename*=UTF-8'en'Caf%C3%A9%20%2B%20%231.mp3";
        assert_eq!(
            filename("https://example.test/a?token=x", header, "audio/mpeg", "").unwrap(),
            "Café + #1.mp3"
        );
        assert_eq!(
            filename(
                "https://example.test/%E2%9C%93+file.pdf?a=/run.exe#b",
                "",
                "application/pdf",
                ""
            )
            .unwrap(),
            "✓+file.pdf"
        );
        assert_eq!(
            filename(
                "https://example.test/",
                "attachment; filename=\"notes;draft.txt\"",
                "text/plain",
                ""
            )
            .unwrap(),
            "notes;draft.txt"
        );
        assert_eq!(
            filename("https://example.test/", "", "application/octet-stream", "").unwrap(),
            "download.bin"
        );
        assert_eq!(
            filename(
                "https://example.test/watch",
                "",
                "VIDEO/MP4; charset=binary",
                "Track: Demo / One"
            )
            .unwrap(),
            "Track_ Demo _ One.mp4"
        );
    }

    #[test]
    fn paths_devices_controls_and_active_content_never_reach_disk() {
        for name in [
            "CON.jpg",
            "aux .txt",
            "COM¹.mp3",
            "LPT².mp4",
            "conin$.txt",
            "NUL.tar.gz",
            r"..\evil.pdf",
            "../file",
            "doc.pdf:payload",
            "x%2Fname.txt",
            "a%00.mp3",
            "x\u{202e}gpj.exe",
            "x\u{2069}.txt",
            "foo.lnk ",
            "run.Ps1...",
            "a.zip.exe",
            "setup.MsIx",
            "a.Js",
            "shortcut.url",
            "login.HTA",
            "desktop.ini",
            "x.SCR",
        ] {
            let header = format!("attachment; filename=\"{name}\"");
            assert!(
                matches!(
                    filename(
                        "https://example.test/download",
                        &header,
                        "audio/mp4",
                        "Song"
                    ),
                    Err(Error::Unsafe)
                ),
                "{name}"
            );
        }
        assert!(filename("https://example.test/test%2Ebat", "", "image/png", "").is_err());
        assert!(
            filename(
                "https://example.test/test.zip",
                "",
                "application/x-msdownload",
                ""
            )
            .is_err()
        );
    }

    #[test]
    fn indirect_media_keeps_dots_in_titles_and_direct_files_keep_their_types() {
        let base = "https://example.test/stream";
        for (kind, expected) in [
            ("video/mp2t", "Clip on example.com.ts"),
            ("video/webm", "Clip on example.com.webm"),
            ("audio/mpeg", "Clip on example.com.mp3"),
        ] {
            assert_eq!(
                filename(base, "", kind, "Clip on example.com").unwrap(),
                expected
            );
        }
        assert_eq!(
            filename(base, "filename=slides.pptx", "application/octet-stream", "").unwrap(),
            "slides.pptx"
        );
        assert!(filename(base, "filename=a.pdf; filename=b.exe", "", "").is_err());
    }

    #[test]
    fn rejects_nonlocal_and_missing_folders_without_creating_them() {
        for folder in [
            "",
            "relative",
            r"C:relative",
            r"\\server\share",
            r"\\.\pipe\test",
        ] {
            assert!(matches!(lock_folder(Path::new(folder)), Err(Error::Folder)));
        }
        let missing = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!(
                "missing-{:016x}",
                RandomState::new().hash_one("folder")
            ));
        assert!(matches!(
            Pending::create(&missing, "ok.txt"),
            Err(Error::Folder)
        ));
        assert!(!missing.exists());
    }

    #[test]
    fn bounded_names_keep_the_safe_extension() {
        let result = filename(
            "https://example.test/clip.mkv",
            "",
            "application/octet-stream",
            &"🎵".repeat(300),
        )
        .unwrap();
        assert!(result.ends_with(".mkv"));
        assert!(result.encode_utf16().count() <= 220);
        assert!(
            filename("https://example.test/export", "", "application/pdf", "")
                .unwrap()
                .ends_with(".pdf")
        );
    }

    #[test]
    fn staged_file_is_exclusive_marked_and_published_without_overwriting() {
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!(
                "test-download-{:016x}",
                std::hash::RandomState::new().hash_one("test")
            ));
        std::fs::create_dir(&dir).unwrap();
        for bad in [
            "..",
            r"a\b.txt",
            "a.txt:evil",
            "x.EXE",
            "LPT3.pdf",
            "foo.txt.",
        ] {
            assert!(Pending::create(&dir, bad).is_err(), "{bad}");
        }
        let mut a = Pending::create(&dir, "café.mp4").unwrap();
        let mut b = Pending::create(&dir, "café.mp4").unwrap();
        let old = dir.join("café.mp4");
        assert!(!old.exists());
        let temp_paths: Vec<_> = dir.read_dir().unwrap().map(|e| e.unwrap().path()).collect();
        assert_eq!(temp_paths.len(), 2);
        for p in &temp_paths {
            assert_eq!(p.extension().unwrap(), "part");
            assert!(std::fs::File::open(p).is_err());
            let mut zone = p.clone().into_os_string();
            zone.push(":Zone.Identifier");
            assert!(OpenOptions::new().write(true).open(zone).is_err());
        }
        std::fs::write(&old, b"original").unwrap();
        a.write(b"abc").unwrap();
        b.write(b"new").unwrap();
        a.write(b"def").unwrap();
        let x = a.finish().unwrap();
        let y = b.finish().unwrap();
        assert_eq!(x, dir.join("café (1).mp4"));
        assert_eq!(y, dir.join("café (2).mp4"));
        assert_eq!(std::fs::read(&old).unwrap(), b"original");
        assert_eq!(std::fs::read(&x).unwrap(), b"abcdef");
        assert_eq!(std::fs::read(&y).unwrap(), b"new");
        let zone = std::fs::read(dir.join("café (1).mp4:Zone.Identifier")).unwrap();
        assert_eq!(zone, b"[ZoneTransfer]\r\nZoneId=3\r\n");
        drop(Pending::create(&dir, "cancel.pdf").unwrap());
        let collision = dir.join("archive.tar.gz");
        std::fs::create_dir(&collision).unwrap();
        let mut archive = Pending::create(&dir, "archive.tar.gz").unwrap();
        archive.write(b"archive").unwrap();
        let next = archive.finish().unwrap();
        assert_eq!(next, dir.join("archive (1).tar.gz"));
        std::fs::remove_file(next).unwrap();
        std::fs::remove_dir(collision).unwrap();
        for path in [old, x, y] {
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }
}
