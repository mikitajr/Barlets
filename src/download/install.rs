//! Explicit per-user install and verified updates of Windows x64 download helpers.
//! No shell, PATH mutation, silent auto-install, or server-selected filenames.
use super::{
    Error,
    external::{self, Tool},
    file::{self, Pending},
    net,
    proxy::Proxy,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::windows::fs::MetadataExt,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

mod queue;
pub use queue::{InstallQueue, InstallState};

pub const CHECK_INTERVAL: i64 = 86_400;
const MIN_TOOL_BYTES: u64 = 1_024 * 1024;
const MAX_TOOL_BYTES: u64 = 64 * 1_024 * 1024;
const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseSpec {
    pub version: String,
    pub download_url: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolCache {
    pub local_sha256: Option<String>,
    pub local_version: Option<String>,
    pub latest: Option<ReleaseSpec>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolRecord {
    pub last_check: Option<i64>,
    pub tools: [ToolCache; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolOffer {
    pub current: Option<String>,
    pub latest: ReleaseSpec,
}

struct Package {
    version: &'static str,
    url: &'static str,
    bytes: u64,
    sha256: &'static str,
}

// Review both the release asset length and upstream checksum list when
// updating a pin (yt-dlp SHA2-256SUMS, gallery-dl SHA256SUMS).
fn package(tool: Tool) -> &'static Package {
    match tool {
        Tool::Video => &Package {
            version: "2026.12.12",
            url: "https://github.com/yt-dlp/yt-dlp/releases/download/2026.12.12/yt-dlp.exe",
            bytes: 23_676_803,
            sha256: "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6",
        },
        Tool::Gallery => &Package {
            version: "1.32.23",
            url: "https://codeberg.org/mikf/gallery-dl/releases/download/v1.32.23/gallery-dl.exe",
            bytes: 22_783_366,
            sha256: "558efa58ac58504c2a2612f91598f6d60cd55d7a07bf7b075007c89ad2c68397",
        },
    }
}

pub fn version(tool: Tool) -> &'static str {
    package(tool).version
}

pub fn parse_version(raw: &str) -> Option<(String, [u32; 4])> {
    let trimmed = raw.trim();
    let token = trimmed.split([' ', '\t', '\r', '\n', '-']).next()?;
    let clean = token.strip_prefix(['v', 'V']).unwrap_or(token);
    if !(5..=20).contains(&clean.len()) {
        return None;
    }
    let mut parts = clean.split('.');
    let mut nums = [0u32; 4];
    let mut count = 0usize;
    for part in parts.by_ref() {
        if count >= 4 || !(1..=4).contains(&part.len()) || !part.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        nums[count] = part.parse().ok()?;
        count += 1;
    }
    if !(3..=4).contains(&count) {
        return None;
    }
    Some((clean.to_owned(), nums))
}

pub fn is_newer(current: &str, latest: &str) -> bool {
    let (Some((_, cur)), Some((_, next))) = (parse_version(current), parse_version(latest)) else {
        return false;
    };
    next > cur
}

pub fn parse_checksum(body: &str, filename: &str) -> Option<String> {
    for line in body.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some((digest, rest)) = line.split_once(char::is_whitespace) else {
            continue;
        };
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        let target = rest.trim_start();
        let target = target.strip_prefix('*').unwrap_or(target).trim();
        if target == filename {
            return Some(digest.to_ascii_lowercase());
        }
    }
    None
}

fn valid_release_spec(tool: Tool, spec: &ReleaseSpec) -> bool {
    // Cached offers must refer to the exact asset for the displayed release.
    let Some((version, components)) = parse_version(&spec.version) else {
        return false;
    };
    let asset = match tool {
        Tool::Video if (2020..=2100).contains(&components[0]) => {
            format!("https://github.com/yt-dlp/yt-dlp/releases/download/{version}/yt-dlp.exe")
        }
        Tool::Video => return false,
        Tool::Gallery => {
            format!(
                "https://codeberg.org/mikf/gallery-dl/releases/download/v{version}/gallery-dl.exe"
            )
        }
    };
    version == spec.version
        && spec.download_url == asset
        && spec.sha256.len() == 64
        && spec
            .sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn read_text_bounded(
    url: &str,
    max_bytes: usize,
    proxy: Option<&Proxy>,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let mut stream = net::open_with_proxy(url, cancel, proxy)?;
    if !stream.url.starts_with("https://") {
        return Err(Error::Unsafe);
    }
    if let Some(size) = stream.size
        && size > max_bytes as u64
    {
        return Err(Error::TooLarge);
    }
    let mut out = Vec::new();
    let mut buf = [0u8; 8 * 1024];
    loop {
        check(cancel)?;
        let n = stream.read(&mut buf, cancel)?;
        if n == 0 {
            break;
        }
        if out.len() + n > max_bytes {
            return Err(Error::TooLarge);
        }
        out.extend_from_slice(&buf[..n]);
    }
    String::from_utf8(out).map_err(|_| Error::Unsafe)
}

/// Discover the latest official release tag via HTTPS redirect (avoiding REST
/// API rate limits) and verify its SHA-256 digest from the official checksums file.
pub fn fetch_latest(
    tool: Tool,
    proxy: Option<&Proxy>,
    cancel: &AtomicBool,
) -> Result<ReleaseSpec, Error> {
    check(cancel)?;
    let (latest_url, tag_prefix, sums_name, asset_name) = match tool {
        Tool::Video => (
            "https://github.com/yt-dlp/yt-dlp/releases/latest",
            "https://github.com/yt-dlp/yt-dlp/releases/tag/",
            "SHA2-256SUMS",
            "yt-dlp.exe",
        ),
        Tool::Gallery => (
            "https://codeberg.org/mikf/gallery-dl/releases/latest",
            "https://codeberg.org/mikf/gallery-dl/releases/tag/",
            "SHA256SUMS",
            "gallery-dl.exe",
        ),
    };
    let stream = net::open_with_proxy(latest_url, cancel, proxy)?;
    let final_url = stream.url.clone();
    drop(stream);
    let raw_tag = final_url.strip_prefix(tag_prefix).ok_or(Error::Unsafe)?;
    if raw_tag.is_empty() || raw_tag.contains(['/', '?', '#', '@', '\\']) {
        return Err(Error::Unsafe);
    }
    let version = match tool {
        Tool::Video => {
            if raw_tag.starts_with(['v', 'V']) {
                return Err(Error::Unsafe);
            }
            let (ver, nums) = parse_version(raw_tag).ok_or(Error::Unsafe)?;
            if !(2020..=2100).contains(&nums[0]) {
                return Err(Error::Unsafe);
            }
            ver
        }
        Tool::Gallery => {
            let stripped = raw_tag.strip_prefix('v').ok_or(Error::Unsafe)?;
            let (ver, _) = parse_version(stripped).ok_or(Error::Unsafe)?;
            ver
        }
    };
    let base = match tool {
        Tool::Video => format!("https://github.com/yt-dlp/yt-dlp/releases/download/{raw_tag}"),
        Tool::Gallery => {
            format!("https://codeberg.org/mikf/gallery-dl/releases/download/{raw_tag}")
        }
    };
    let sums_url = format!("{base}/{sums_name}");
    let body = read_text_bounded(&sums_url, MAX_CHECKSUMS_BYTES, proxy, cancel)?;
    let sha256 = parse_checksum(&body, asset_name).ok_or(Error::Unsafe)?;
    let spec = ReleaseSpec {
        version,
        download_url: format!("{base}/{asset_name}"),
        sha256,
    };
    if !valid_release_spec(tool, &spec) {
        return Err(Error::Unsafe);
    }
    Ok(spec)
}

fn evaluate_offer(
    tool: Tool,
    path: &std::path::Path,
    local_sha: &str,
    cache: &mut ToolCache,
    cancel: &AtomicBool,
) -> Option<ToolOffer> {
    let latest = cache
        .latest
        .as_ref()
        .filter(|s| valid_release_spec(tool, s));
    let mut local_version = if let Some(spec) = latest
        && spec.sha256 == local_sha
    {
        Some(spec.version.clone())
    } else if local_sha == package(tool).sha256 {
        Some(package(tool).version.to_owned())
    } else if cache.local_sha256.as_deref() == Some(local_sha)
        && let Some((version, _)) = cache.local_version.as_deref().and_then(parse_version)
    {
        Some(version)
    } else {
        external::query_version(tool, path, cancel)
            .and_then(|raw| parse_version(&raw))
            .map(|(clean, _)| clean)
    };
    if cache.local_sha256.as_deref() != Some(local_sha) || cache.local_version != local_version {
        cache.local_sha256 = Some(local_sha.to_owned());
        cache.local_version = local_version.clone();
    }
    let latest = latest?.clone();
    if latest.sha256 == local_sha {
        return None;
    }
    if let Some(cur) = local_version.take() {
        is_newer(&cur, &latest.version).then_some(ToolOffer {
            current: Some(cur),
            latest,
        })
    } else if external::managed_path(tool).as_deref() == Some(path) {
        Some(ToolOffer {
            current: None,
            latest,
        })
    } else {
        None
    }
}

/// A version is only current for the exact executable that was inspected.
fn inspect_file(
    tool: Tool,
    path: Option<&std::path::Path>,
    cache: &mut ToolCache,
    cancel: &AtomicBool,
) -> Option<ToolOffer> {
    if let Some(path) = path
        && let Ok((_, local_sha)) = external::sha256_file(path, cancel)
    {
        return evaluate_offer(tool, path, &local_sha, cache, cancel);
    }
    cache.local_sha256 = None;
    cache.local_version = None;
    None
}

/// Fast local presence + cached offer inspection with zero network traffic.
pub fn inspect_local(
    record: &mut ToolRecord,
    cancel: &AtomicBool,
) -> ([bool; 2], [Option<ToolOffer>; 2]) {
    let mut present = [false; 2];
    let mut offers: [Option<ToolOffer>; 2] = [None, None];
    for tool in Tool::ALL {
        let i = tool.index();
        let path = external::installed(tool);
        present[i] = path.is_some();
        offers[i] = inspect_file(tool, path.as_deref(), &mut record.tools[i], cancel);
    }
    (present, offers)
}

/// Inspect installed tools and check upstream releases ONLY for tools currently
/// present on disk. Returns `(present, offers, all_ok)`.
pub fn check_all(
    record: &mut ToolRecord,
    proxy: Option<&Proxy>,
    cancel: &AtomicBool,
) -> ([bool; 2], [Option<ToolOffer>; 2], bool) {
    let mut present = [false; 2];
    let mut offers: [Option<ToolOffer>; 2] = [None, None];
    let mut ok = true;
    for tool in Tool::ALL {
        if cancel.load(Ordering::Acquire) {
            return (present, offers, false);
        }
        let i = tool.index();
        let path = external::installed(tool);
        present[i] = path.is_some();
        if present[i] {
            match fetch_latest(tool, proxy, cancel) {
                Ok(spec) => record.tools[i].latest = Some(spec),
                Err(_) => ok = false,
            }
        }
        offers[i] = inspect_file(tool, path.as_deref(), &mut record.tools[i], cancel);
    }
    (present, offers, ok)
}

fn stage_for(tool: Tool, replace: bool) -> Result<Pending, Error> {
    let app = crate::storage::folder().map_err(|_| Error::Folder)?;
    let tools = app.join("tools");
    let folder = tools.join(tool.name());
    // Pin the existing profile before creating each child individually.
    // Recheck even a newly created directory before descending into it.
    let mut guards = file::lock_folder(app.parent().ok_or(Error::Folder)?)?;
    for dir in [&app, &tools, &folder] {
        match fs::create_dir(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(Error::Folder),
        }
        guards = file::lock_folder(dir)?;
    }
    let destination = folder.join(format!("{}.exe", tool.name()));
    match fs::symlink_metadata(&destination) {
        Ok(meta) if replace => {
            if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(Error::Unsafe);
            }
        }
        Ok(_) => return Err(Error::Busy),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(Error::Folder),
    }
    let file = Pending::create(&folder, "package.bin")?;
    drop(guards);
    Ok(file)
}

fn check_response_bounds(
    url: &str,
    mime: &str,
    size: Option<u64>,
    exact_bytes: Option<u64>,
) -> Result<u64, Error> {
    let kind = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if !url.starts_with("https://")
        || !matches!(
            kind.as_str(),
            "application/octet-stream"
                | "application/x-msdownload"
                | "application/x-dosexec"
                | "application/vnd.microsoft.portable-executable"
                | "application/x-msdos-program"
                | "application/x-executable"
        )
    {
        return Err(Error::Unsafe);
    }
    if let Some(expected) = exact_bytes {
        match size {
            Some(n) if n > expected => Err(Error::TooLarge),
            Some(n) if n < expected => Err(Error::Incomplete),
            _ => Ok(expected),
        }
    } else {
        match size {
            Some(n) if n > MAX_TOOL_BYTES => Err(Error::TooLarge),
            Some(n) if n < MIN_TOOL_BYTES => Err(Error::Incomplete),
            Some(n) => Ok(n),
            None => Err(Error::Incomplete),
        }
    }
}

fn copy_verified_stream(
    expected_bytes: u64,
    expected_sha256: &str,
    require_pe: bool,
    cancel: &AtomicBool,
    mut read: impl FnMut(&mut [u8]) -> Result<usize, Error>,
    mut write: impl FnMut(&[u8]) -> Result<(), Error>,
    mut progress: impl FnMut(u8),
) -> Result<(), Error> {
    let mut buffer = vec![0u8; 64 * 1024];
    let mut hash = Sha256::new();
    let mut total = 0u64;
    let mut last = 0;
    let mut header = [0u8; 2];
    let mut header_len = 0usize;
    loop {
        check(cancel)?;
        let n = read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if n > buffer.len() || n as u64 > expected_bytes - total {
            return Err(Error::TooLarge);
        }
        let bytes = &buffer[..n];
        if require_pe && header_len < 2 {
            let take = (2 - header_len).min(bytes.len());
            header[header_len..header_len + take].copy_from_slice(&bytes[..take]);
            header_len += take;
            if header_len == 2 && header != *b"MZ" {
                return Err(Error::Unsafe);
            }
        }
        write(bytes)?;
        hash.update(bytes);
        total += n as u64;
        let pct = (total * 100 / expected_bytes).min(99) as u8;
        if pct > last {
            progress(pct);
            last = pct;
        }
    }
    if total != expected_bytes {
        return Err(Error::Incomplete);
    }
    if require_pe && (header_len < 2 || header != *b"MZ") {
        return Err(Error::Unsafe);
    }
    if format!("{:x}", hash.finalize()) != expected_sha256 {
        return Err(Error::Unsafe);
    }
    check(cancel)
}

/// Called on a worker only after the user selects the missing tool.
pub fn install(
    tool: Tool,
    proxy: Option<&Proxy>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u8),
) -> Result<(), Error> {
    check(cancel)?;
    if external::installed(tool).is_some() {
        return Err(Error::Busy);
    }
    let item = package(tool);
    let mut pending = stage_for(tool, false)?;
    progress(0);
    // The normal network client validates every redirect and range retry.
    let mut response = net::open_with_proxy(item.url, cancel, proxy)?;
    let expected = check_response_bounds(
        &response.url,
        &response.mime,
        response.size,
        Some(item.bytes),
    )?;
    copy_verified_stream(
        expected,
        item.sha256,
        true,
        cancel,
        |buf| response.read(buf, cancel),
        |buf| pending.write(buf),
        &mut progress,
    )?;
    pending.finish_tool(tool, cancel)?;
    progress(100);
    Ok(())
}

/// Install a missing tool (preferring the latest verified upstream release,
/// falling back to the compiled-in pin) or atomically update an existing tool.
pub fn apply_spec(
    tool: Tool,
    spec: Option<&ReleaseSpec>,
    replace: bool,
    proxy: Option<&Proxy>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u8),
) -> Result<(String, String), Error> {
    check(cancel)?;
    if !replace && external::installed(tool).is_some() {
        return Err(Error::Busy);
    }
    let (target_version, target_url, target_sha256, exact_bytes) = if let Some(s) = spec {
        if !valid_release_spec(tool, s) {
            return Err(Error::Unsafe);
        }
        (
            s.version.clone(),
            s.download_url.clone(),
            s.sha256.clone(),
            None,
        )
    } else if replace {
        let s = fetch_latest(tool, proxy, cancel)?;
        (s.version, s.download_url, s.sha256, None)
    } else if let Ok(s) = fetch_latest(tool, proxy, cancel) {
        (s.version, s.download_url, s.sha256, None)
    } else {
        let item = package(tool);
        (
            item.version.to_owned(),
            item.url.to_owned(),
            item.sha256.to_owned(),
            Some(item.bytes),
        )
    };
    let mut pending = stage_for(tool, replace)?;
    progress(0);
    let mut response = net::open_with_proxy(&target_url, cancel, proxy)?;
    let expected =
        check_response_bounds(&response.url, &response.mime, response.size, exact_bytes)?;
    copy_verified_stream(
        expected,
        &target_sha256,
        true,
        cancel,
        |buf| response.read(buf, cancel),
        |buf| pending.write(buf),
        &mut progress,
    )?;
    pending.finish_tool_replace(tool, replace, cancel)?;
    progress(100);
    Ok((target_version, target_sha256))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Read, path::PathBuf};

    fn sample(bytes: &[u8], cancel: &AtomicBool, progress: impl FnMut(u8)) -> Result<(), Error> {
        let mut bytes = bytes;
        copy_verified_stream(
            3,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            false,
            cancel,
            |out| bytes.read(out).map_err(|_| Error::Network),
            |_| Ok(()),
            progress,
        )
    }

    #[test]
    fn only_a_complete_matching_stream_passes_and_progress_waits_for_publication() {
        let cancel = AtomicBool::new(false);
        let mut updates = vec![];
        sample(b"abc", &cancel, |pct| updates.push(pct)).unwrap();
        assert_eq!(updates, [99]);
        assert_eq!(sample(b"ab", &cancel, |_| {}), Err(Error::Incomplete));
        assert_eq!(sample(b"abcd", &cancel, |_| {}), Err(Error::TooLarge));
        assert_eq!(sample(b"abd", &cancel, |_| {}), Err(Error::Unsafe));
        assert_eq!(
            sample(b"abc", &cancel, |_| cancel.store(true, Ordering::Release)),
            Err(Error::Cancelled)
        );
    }

    #[test]
    fn reject_pages_downgrades_and_wrong_declared_sizes() {
        let item = package(Tool::Video);
        assert!(
            check_response_bounds(
                item.url,
                "application/octet-stream",
                Some(item.bytes),
                Some(item.bytes),
            )
            .is_ok()
        );
        assert!(
            check_response_bounds(
                "http://example.test/file",
                "application/octet-stream",
                Some(item.bytes),
                Some(item.bytes),
            )
            .is_err()
        );
        assert!(
            check_response_bounds(
                item.url,
                "Text/HTML; charset=utf-8",
                Some(item.bytes),
                Some(item.bytes),
            )
            .is_err()
        );
        assert!(
            check_response_bounds(
                item.url,
                "application/octet-stream",
                Some(item.bytes - 1),
                Some(item.bytes),
            )
            .is_err()
        );
        assert!(
            check_response_bounds(
                item.url,
                "application/octet-stream",
                Some(item.bytes + 1),
                Some(item.bytes),
            )
            .is_err()
        );
        assert!(
            check_response_bounds(item.url, "application/octet-stream", Some(512), None).is_err()
        );
        assert!(
            check_response_bounds(
                item.url,
                "application/octet-stream",
                Some(MAX_TOOL_BYTES + 1),
                None,
            )
            .is_err()
        );
        assert!(check_response_bounds(item.url, "application/octet-stream", None, None).is_err());
    }

    #[test]
    fn version_parsing_and_comparison_handle_calendar_and_semver_tags() {
        assert_eq!(
            parse_version("2026.03.04"),
            Some(("2026.03.04".into(), [2026, 3, 4, 0]))
        );
        assert_eq!(
            parse_version("v1.32.23\r\n"),
            Some(("1.32.23".into(), [1, 32, 23, 0]))
        );
        assert_eq!(
            parse_version("2026.12.12.1"),
            Some(("2026.12.12.1".into(), [2026, 12, 12, 1]))
        );
        assert!(is_newer("2026.12.12", "2027.01.10"));
        assert!(is_newer("2026.12.12", "2026.12.12.1"));
        assert!(is_newer("1.9.9", "1.10.0"));
        assert!(is_newer("1.32.23", "1.32.24"));
        assert!(!is_newer("2026.12.12", "2026.12.12"));
        assert!(!is_newer("2027.01.10", "2026.12.12"));
        for bad in ["", "1.2", "v1.2.3.4.5", "2026.12.12/..", "abc.def.ghi"] {
            assert!(parse_version(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn missing_helper_does_not_keep_an_installed_version() {
        let mut cache = ToolCache {
            local_sha256: Some(package(Tool::Video).sha256.into()),
            local_version: Some(package(Tool::Video).version.into()),
            ..Default::default()
        };
        assert!(inspect_file(Tool::Video, None, &mut cache, &AtomicBool::new(false)).is_none());
        assert_eq!(cache.local_version, None);
        assert_eq!(cache.local_sha256, None);
    }

    #[test]
    fn restored_offers_match_only_the_exact_tool_version_and_asset() {
        for tool in Tool::ALL {
            let item = package(tool);
            let mut spec = ReleaseSpec {
                version: item.version.into(),
                download_url: item.url.into(),
                sha256: item.sha256.into(),
            };
            assert!(valid_release_spec(tool, &spec));
            spec.version.push_str(".1");
            assert!(!valid_release_spec(tool, &spec));
            spec.version = item.version.into();
            spec.download_url = item.url.replace("/download/", "/download/extra/");
            assert!(!valid_release_spec(tool, &spec));
        }
    }

    #[test]
    fn checksum_parser_matches_exact_asset_filenames_only() {
        let sha_a = "4ecf269cf8d492df9a1e5c8b52658a2b531bb18cb7739045229707fa3d8c76b6";
        let sha_b = "558efa58ac58504c2a2612f91598f6d60cd55d7a07bf7b075007c89ad2c68397";
        let body = format!(
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  yt-dlp_x86.exe\n\
             {}  yt-dlp.exe\r\n\
             {} *gallery-dl.exe\n\
             not-hex  yt-dlp.exe\n",
            sha_a.to_uppercase(),
            sha_b
        );
        assert_eq!(parse_checksum(&body, "yt-dlp.exe").as_deref(), Some(sha_a));
        assert_eq!(
            parse_checksum(&body, "gallery-dl.exe").as_deref(),
            Some(sha_b)
        );
        assert_eq!(parse_checksum(&body, "other.exe"), None);
    }

    #[test]
    fn cancellation_precedes_discovery_disk_and_network() {
        assert_eq!(
            install(Tool::Gallery, None, &AtomicBool::new(true), |_| panic!()),
            Err(Error::Cancelled)
        );
        assert_eq!(
            apply_spec(
                Tool::Video,
                None,
                true,
                None,
                &AtomicBool::new(true),
                |_| panic!()
            ),
            Err(Error::Cancelled)
        );
    }

    #[test]
    fn late_cancellation_or_a_competing_install_discards_only_the_partial() {
        use std::hash::{BuildHasher, RandomState};
        let tool = Tool::Video;
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!(
                "barlets-commit-{:016x}",
                RandomState::new().hash_one("fixture")
            ));
        fs::create_dir(&dir).unwrap();
        let pending = Pending::create(&dir, "package.bin").unwrap();
        assert_eq!(
            pending.finish_tool(tool, &AtomicBool::new(true)),
            Err(Error::Cancelled)
        );
        assert_eq!(dir.read_dir().unwrap().count(), 0);
        let pending = Pending::create(&dir, "package.bin").unwrap();
        let target = dir.join(format!("{}.exe", tool.name()));
        fs::write(&target, b"existing").unwrap();
        assert_eq!(
            pending.finish_tool(tool, &AtomicBool::new(false)),
            Err(Error::Busy)
        );
        assert_eq!(fs::read(&target).unwrap(), b"existing");
        // Atomic update replaces the existing file cleanly while cancel leaves it intact.
        let mut cancel_update = Pending::create(&dir, "package.bin").unwrap();
        cancel_update.write(b"MZnew-cancelled").unwrap();
        assert_eq!(
            cancel_update.finish_tool_replace(tool, true, &AtomicBool::new(true)),
            Err(Error::Cancelled)
        );
        assert_eq!(fs::read(&target).unwrap(), b"existing");
        let mut replacement = Pending::create(&dir, "package.bin").unwrap();
        replacement.write(b"MZupdated-binary").unwrap();
        replacement
            .finish_tool_replace(tool, true, &AtomicBool::new(false))
            .unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"MZupdated-binary");
        let (len, digest) = external::sha256_file(&target, &AtomicBool::new(false)).unwrap();
        assert_eq!(len, 16);
        let expected_sha = format!("{:x}", Sha256::digest(b"MZupdated-binary"));
        assert_eq!(digest, expected_sha);
        fs::remove_file(target).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "Read-only HTTPS check against official yt-dlp GitHub and gallery-dl Codeberg releases"]
    fn live_upstream_tool_release_checks() {
        let cancel = AtomicBool::new(false);
        for tool in [Tool::Video, Tool::Gallery] {
            let spec = fetch_latest(tool, None, &cancel).unwrap();
            assert!(valid_release_spec(tool, &spec), "{tool:?} {spec:?}");
            eprintln!(
                "upstream {} latest={} sha256={}...",
                tool.name(),
                spec.version,
                &spec.sha256[..16]
            );
        }
    }

    // Only the test process receives a temporary LOCALAPPDATA. A bare
    // --ignored invocation must never run this against the real profile.
    #[test]
    #[ignore = "Fetches both official binaries. Set LOCALAPPDATA to an empty target/barlets-install-probe and clear PATH in the test process only."]
    fn live_isolated_install() {
        let local = std::env::current_dir()
            .unwrap()
            .join("target")
            .join("barlets-install-probe");
        assert_eq!(
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()),
            local
        );
        assert!(std::env::var_os("PATH").is_none_or(|v| v.is_empty()));
        assert!(local.read_dir().unwrap().next().is_none());
        let root = crate::storage::folder().unwrap();
        assert_eq!(root, local.join(crate::storage::PROFILE));
        for tool in [Tool::Video, Tool::Gallery] {
            let item = package(tool);
            let dir = root.join("tools").join(tool.name());
            let path = dir.join(format!("{}.exe", tool.name()));
            let mut advances = vec![];
            install(tool, None, &AtomicBool::new(false), |pct| {
                advances.push(pct)
            })
            .unwrap();
            assert_eq!(advances.first(), Some(&0));
            assert_eq!(advances.last(), Some(&100));
            assert!(advances.windows(2).all(|p| p[0] < p[1]));
            assert_eq!(external::installed(tool), Some(path.clone()));
            assert_eq!(dir.read_dir().unwrap().count(), 1);
            let mut hash = Sha256::new();
            assert_eq!(
                std::io::copy(&mut fs::File::open(&path).unwrap(), &mut hash).unwrap(),
                item.bytes
            );
            assert_eq!(format!("{:x}", hash.finalize()), item.sha256);
            let mut zone = path.clone().into_os_string();
            zone.push(":Zone.Identifier");
            assert_eq!(fs::read(zone).unwrap(), b"[ZoneTransfer]\r\nZoneId=3\r\n");
            assert!(
                install(tool, None, &AtomicBool::new(false), |_| panic!(
                    "unexpected repeat transfer"
                ))
                .is_err()
            );
            eprintln!(
                "{} {} verified {} bytes",
                tool.name(),
                version(tool),
                item.bytes
            );
            fs::remove_file(path).unwrap();
            fs::remove_dir(dir).unwrap();
        }
        fs::remove_dir(root.join("tools")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
