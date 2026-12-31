//! Explicit per-user install of a pinned Windows x64 helper. No shell, PATH
//! mutation, executable launch, automatic updates, or server-selected names.
use super::{
    Error,
    external::{self, Tool},
    file::{self, Pending},
    net,
    proxy::Proxy,
};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    sync::atomic::{AtomicBool, Ordering},
};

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

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn stage(tool: Tool) -> Result<Pending, Error> {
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
    match fs::symlink_metadata(destination) {
        Ok(_) => return Err(Error::Busy),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err(Error::Folder),
    }
    let file = Pending::create(&folder, "package.bin")?;
    drop(guards);
    Ok(file)
}

fn check_response(item: &Package, url: &str, mime: &str, size: Option<u64>) -> Result<(), Error> {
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
    match size {
        Some(n) if n > item.bytes => Err(Error::TooLarge),
        Some(n) if n < item.bytes => Err(Error::Incomplete),
        _ => Ok(()),
    }
}

fn copy_verified(
    item: &Package,
    cancel: &AtomicBool,
    mut read: impl FnMut(&mut [u8]) -> Result<usize, Error>,
    mut write: impl FnMut(&[u8]) -> Result<(), Error>,
    mut progress: impl FnMut(u8),
) -> Result<(), Error> {
    let mut buffer = vec![0u8; 64 * 1024];
    let mut hash = Sha256::new();
    let mut total = 0u64;
    let mut last = 0;
    loop {
        check(cancel)?;
        let n = read(&mut buffer)?;
        if n == 0 {
            break;
        }
        if n > buffer.len() || n as u64 > item.bytes - total {
            return Err(Error::TooLarge);
        }
        let bytes = &buffer[..n];
        write(bytes)?;
        hash.update(bytes);
        total += n as u64;
        let pct = (total * 100 / item.bytes).min(99) as u8;
        if pct > last {
            progress(pct);
            last = pct;
        }
    }
    if total != item.bytes {
        return Err(Error::Incomplete);
    }
    if format!("{:x}", hash.finalize()) != item.sha256 {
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
    let mut pending = stage(tool)?;
    progress(0);
    // The normal network client validates every redirect and range retry.
    let mut response = net::open_with_proxy(item.url, cancel, proxy)?;
    check_response(item, &response.url, &response.mime, response.size)?;
    copy_verified(
        item,
        cancel,
        |buf| response.read(buf, cancel),
        |buf| pending.write(buf),
        &mut progress,
    )?;
    pending.finish_tool(tool, cancel)?;
    progress(100);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Read, path::PathBuf};

    fn sample(bytes: &[u8], cancel: &AtomicBool, progress: impl FnMut(u8)) -> Result<(), Error> {
        let expected = Package {
            version: "test",
            url: "https://example.test/test",
            bytes: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let mut bytes = bytes;
        copy_verified(
            &expected,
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
            check_response(item, item.url, "application/octet-stream", Some(item.bytes)).is_ok()
        );
        assert!(
            check_response(
                item,
                "http://example.test/file",
                "application/octet-stream",
                Some(item.bytes)
            )
            .is_err()
        );
        assert!(
            check_response(item, item.url, "Text/HTML; charset=utf-8", Some(item.bytes)).is_err()
        );
        assert!(
            check_response(
                item,
                item.url,
                "application/octet-stream",
                Some(item.bytes - 1)
            )
            .is_err()
        );
        assert!(
            check_response(
                item,
                item.url,
                "application/octet-stream",
                Some(item.bytes + 1)
            )
            .is_err()
        );
    }

    #[test]
    fn cancellation_precedes_discovery_disk_and_network() {
        assert_eq!(
            install(Tool::Gallery, None, &AtomicBool::new(true), |_| panic!()),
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
        fs::remove_file(target).unwrap();
        fs::remove_dir(dir).unwrap();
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
