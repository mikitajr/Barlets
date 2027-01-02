//! Optional, one-shot public metadata helpers. The caller selects an extractor
//! for an individual public post, then validates every returned media URL.
use super::{Error, Quality, net, proxy::Proxy};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_BROKEN_PIPE, ERROR_NO_DATA, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, GetDriveTypeW,
    },
    System::{
        JobObjects::*,
        Pipes::{CreatePipe, PIPE_NOWAIT, SetNamedPipeHandleState},
        SystemInformation::GetSystemDirectoryW,
        Threading::*,
    },
};

const MAX_OUTPUT: usize = 4 * 1024 * 1024;
const MAX_WAIT: Duration = Duration::from_secs(45);
const DRIVE_FIXED: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Video,
    Gallery,
}

impl Tool {
    pub const ALL: [Self; 2] = [Self::Video, Self::Gallery];

    pub const fn index(self) -> usize {
        match self {
            Self::Video => 0,
            Self::Gallery => 1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Video => "yt-dlp",
            Self::Gallery => "gallery-dl",
        }
    }
}

// Inspect each component from the drive down. Never probe UNC paths, mounted
// network drives, relative paths, or files behind symlinks and junctions.
fn local(path: &Path) -> bool {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return false;
    };
    let Prefix::Disk(letter) = prefix.kind() else {
        return false;
    };
    if parts.next() != Some(Component::RootDir) {
        return false;
    }
    let root = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: root is a nul-terminated drive root, and lives through this call.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return false;
    }
    let mut current = PathBuf::from(format!("{}:\\", letter as char));
    for part in parts {
        let Component::Normal(name) = part else {
            return false;
        };
        if !name
            .to_str()
            .is_some_and(|s| !s.contains(':') && !s.ends_with([' ', '.']))
        {
            return false;
        }
        current.push(name);
        if !fs::symlink_metadata(&current)
            .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
        {
            return false;
        }
    }
    true
}

fn under(dir: &Path, root: &Path) -> bool {
    let mut parts = dir.components();
    root.components().all(|p| {
        parts
            .next()
            .is_some_and(|d| d.as_os_str().eq_ignore_ascii_case(p.as_os_str()))
    })
}

fn trusted_dir(dir: &Path, roots: &[PathBuf], cwd: Option<&Path>) -> bool {
    roots.iter().any(|root| under(dir, root))
        && !cwd.is_some_and(|p| under(dir, p) && under(p, dir))
        && local(dir)
        && !dir
            .ancestors()
            .any(|p| fs::symlink_metadata(p.join("Cargo.toml")).is_ok())
}

fn executable(path: &Path) -> Option<File> {
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let info = file.metadata().ok()?;
    if !info.is_file() || info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return None;
    }
    let mut header = [0; 2];
    file.read_exact(&mut header).ok()?;
    (header == *b"MZ").then_some(file)
}

pub fn managed_path(tool: Tool) -> Option<PathBuf> {
    let app = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())?;
    let dir = app
        .join(crate::storage::PROFILE)
        .join("tools")
        .join(tool.name());
    local(&dir).then(|| dir.join(format!("{}.exe", tool.name())))
}

pub fn sha256_file(path: &Path, cancel: &AtomicBool) -> Result<(u64, String), Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    let mut file = executable(path).ok_or(Error::EngineMissing)?;
    // executable() already verified and consumed the leading "MZ" header bytes.
    let mut hash = Sha256::new();
    hash.update(b"MZ");
    let mut total = 2u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let n = file.read(&mut buffer).map_err(|_| Error::Disk)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((total, format!("{:x}", hash.finalize())))
}

pub fn query_version(tool: Tool, path: &Path, cancel: &AtomicBool) -> Option<String> {
    if cancel.load(Ordering::Acquire) {
        return None;
    }
    let _image = executable(path)?;
    let args = match tool {
        Tool::Video => " \"--ignore-config\" \"--no-plugin-dirs\" \"--version\"",
        Tool::Gallery => " \"--config-ignore\" \"--version\"",
    };
    let output = run_io(path, args, None, 256, cancel, Duration::from_secs(6)).ok()?;
    let text = std::str::from_utf8(&output).ok()?;
    let line = text.lines().next()?.trim();
    (!line.is_empty()).then(|| line.to_owned())
}

pub fn installed(tool: Tool) -> Option<PathBuf> {
    let name = tool.name();
    let filename = format!("{name}.exe");
    let mut roots = Vec::new();
    if let Some(app) = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        let dir = app.join(crate::storage::PROFILE).join("tools").join(name);
        let path = dir.join(&filename);
        if local(&dir) && executable(&path).is_some() {
            return Some(path);
        }
        roots.push(app.join("Python"));
        roots.push(app.join("Programs"));
        roots.push(app.join(r"Microsoft\WinGet\Packages"));
    }
    for (variable, sub) in [
        ("ProgramFiles", ""),
        ("ProgramFiles(x86)", ""),
        ("ProgramW6432", ""),
        ("APPDATA", "Python"),
        ("USERPROFILE", r".local\bin"),
    ] {
        if let Some(root) = env::var_os(variable)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        {
            roots.push(root.join(sub));
        }
    }
    let cwd = env::current_dir().ok();
    env::split_paths(&env::var_os("PATH")?).find_map(|dir| {
        if !trusted_dir(&dir, &roots, cwd.as_deref()) {
            return None;
        }
        let path = dir.join(&filename);
        executable(&path).map(|_| path)
    })
}

// Replaced by a per-job selector in prepare_with_quality. Native track joining
// accepts complete clear AVC/AAC MP4s, never a remote DASH manifest.
const MEDIA_FORMAT: &str = "barlets-video-selection";
const VIDEO: &[&str] = &[
    "--ignore-config",
    "--no-plugin-dirs",
    "--no-js-runtimes",
    "--no-remote-components",
    "--no-cache-dir",
    "--no-cookies",
    "--no-cookies-from-browser",
    "--xff",
    "never",
    "--no-playlist",
    "--playlist-items",
    "1",
    "--flat-playlist",
    "--match-filters",
    "!is_live & !has_drm & live_status!=?is_live & live_status!=?is_upcoming & live_status!=?post_live",
    "--format",
    MEDIA_FORMAT,
    "--no-check-formats",
    "--socket-timeout",
    "10",
    "--extractor-retries",
    "0",
    "--retries",
    "0",
    "--simulate",
    "--dump-single-json",
    "--batch-file",
    "-",
];
const GALLERY: &[&str] = &[
    "--config-ignore",
    "--cache-file",
    ":memory:",
    "--no-input",
    "--option",
    "extractor.netrc=false",
    "--option",
    "extractor.cookies=null",
    "--option",
    "extractor.cookies-update=false",
    "--option",
    "extractor.proxy-env=false",
    "--http-timeout",
    "10",
    "--retries",
    "0",
    "--range",
    "1-101",
    "--dump-json",
    "--input-file",
    "-",
];

#[cfg(test)]
fn prepare(
    tool: Tool,
    link: &str,
    proxy: Option<&str>,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    prepare_with_quality(tool, link, proxy, cancel, Quality::default())
}

fn media_format(quality: Quality) -> String {
    let cap = quality
        .cap()
        .map(|height| format!("[height<=?{height}]"))
        .unwrap_or_default();
    format!(
        "best{cap}[protocol=https][acodec!=?none]/bv[ext=mp4][vcodec^=avc1]{cap}[protocol=https]+ba[ext=m4a][acodec^=mp4a][protocol=https]/best{cap}[protocol~='^m3u8(_native)?$'][acodec!=?none]/bestaudio[protocol=https]"
    )
}

fn prepare_with_quality(
    tool: Tool,
    link: &str,
    proxy: Option<&str>,
    cancel: &AtomicBool,
    quality: Quality,
) -> Result<String, Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    // A batch file can describe multiple operations. Accept exactly one
    // canonical web URL; the caller has already checked its site and route.
    if net::normalize(link)? != link {
        return Err(Error::Invalid);
    }
    if let Some(raw) = proxy
        && Proxy::parse(raw).map_err(|_| Error::Proxy)?.as_str() != raw
    {
        return Err(Error::Proxy);
    }
    let flags = match tool {
        Tool::Video => VIDEO,
        Tool::Gallery => GALLERY,
    };
    // These arguments are constants or canonical proxy authorities. None
    // includes a quote or a trailing backslash; the URL goes only to stdin.
    let mut args = String::new();
    let original_only = link.starts_with("https://soundcloud.com/")
        || link.starts_with("https://on.soundcloud.com/");
    let format = media_format(quality);
    for &flag in flags {
        let flag = if flag == MEDIA_FORMAT {
            if original_only {
                "download[protocol=https]"
            } else {
                &format
            }
        } else {
            flag
        };
        args.push_str(&format!(" \"{flag}\""));
    }
    // Each image in a single Imgur album counts as a separate post. The
    // extra range element lets the caller reject overlarge albums intact.
    if tool == Tool::Gallery && !link.starts_with("https://imgur.com/") {
        args.push_str(" \"--post-range\" \"1\"");
    }
    if proxy.is_some() || tool == Tool::Video {
        args.push_str(&format!(" --proxy \"{}\"", proxy.unwrap_or_default()));
    }
    Ok(args)
}

pub(super) fn query(
    tool: Tool,
    link: &str,
    proxy: Option<&str>,
    cancel: &AtomicBool,
    quality: Quality,
) -> Result<Vec<u8>, Error> {
    let args = prepare_with_quality(tool, link, proxy, cancel, quality)?;
    let path = installed(tool).ok_or(Error::EngineMissing)?;
    // Keep the executable open without write/delete sharing through creation.
    let _image = executable(&path).ok_or(Error::EngineMissing)?;
    run(&path, &args, link, cancel, MAX_WAIT)
}

fn environment() -> Result<(Vec<u16>, Vec<u16>), Error> {
    let mut system = [0u16; 512];
    // SAFETY: GetSystemDirectoryW receives the writable buffer's exact length.
    let n = unsafe { GetSystemDirectoryW(system.as_mut_ptr(), system.len() as u32) } as usize;
    if n == 0 || n >= system.len() {
        return Err(Error::EngineMissing);
    }
    let dir = String::from_utf16(&system[..n]).map_err(|_| Error::EngineMissing)?;
    let (root, _) = dir.rsplit_once('\\').ok_or(Error::EngineMissing)?;
    // Never inherit ambient Python, profile, authentication or proxy settings.
    let mut block = format!(
        "PATH={dir}\0PYTHONDONTWRITEBYTECODE=1\0PYTHONIOENCODING=utf-8\0PYTHONNOUSERSITE=1\0PYTHONSAFEPATH=1\0PYTHONUTF8=1\0SystemRoot={root}\0"
    );
    // Standalone Windows packages may require a temporary runtime directory.
    let temp = env::temp_dir();
    if local(&temp)
        && let Some(tmp) = temp.to_str()
    {
        block.push_str(&format!("TEMP={tmp}\0TMP={tmp}\0"));
    }
    block.push_str(&format!("windir={root}\0YTDLP_NO_PLUGINS=1\0\0"));
    Ok((system[..=n].to_vec(), block.encode_utf16().collect()))
}

fn pipe(parent_reads: bool) -> Result<(File, File), Error> {
    let (mut read, mut write) = (null_mut(), null_mut());
    // SAFETY: On success each end is a new, independently owned handle.
    unsafe {
        if CreatePipe(&mut read, &mut write, null(), 65536) == 0 {
            return Err(Error::Busy);
        }
        let ends = (File::from_raw_handle(read), File::from_raw_handle(write));
        let ours = if parent_reads { read } else { write };
        if SetNamedPipeHandleState(ours, &PIPE_NOWAIT, null(), null()) == 0 {
            return Err(Error::Busy);
        }
        Ok(ends)
    }
}

fn job() -> Result<OwnedHandle, Error> {
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_JOB_MEMORY,
            ActiveProcessLimit: 4,
            ..Default::default()
        },
        JobMemoryLimit: 384 * 1024 * 1024,
        ..Default::default()
    };
    // SAFETY: The unnamed job is owned exactly once, never inheritable.
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(Error::Busy);
        }
        let owned = OwnedHandle::from_raw_handle(raw);
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ) == 0
        {
            return Err(Error::Busy);
        }
        Ok(owned)
    }
}

fn start(
    path: &Path,
    args: &str,
    job: &OwnedHandle,
    handles: [HANDLE; 3],
) -> Result<OwnedHandle, Error> {
    let (cwd, env) = environment()?;
    let program: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut line: Vec<u16> = format!("\"{}\"{args}\0", path.to_str().ok_or(Error::Invalid)?)
        .encode_utf16()
        .collect();
    let jobs = [job.as_raw_handle()];
    let mut info = PROCESS_INFORMATION::default();
    let mut bytes = 0;
    // SAFETY: The attribute list is backed by aligned storage of the size
    // Windows requests. Both attribute arrays and all strings outlive its use.
    unsafe {
        InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes);
        if bytes == 0 {
            return Err(Error::Busy);
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let attrs = storage.as_mut_ptr().cast();
        if InitializeProcThreadAttributeList(attrs, 2, 0, &mut bytes) == 0 {
            return Err(Error::Busy);
        }
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW,
                hStdInput: handles[0],
                hStdOutput: handles[1],
                hStdError: handles[2],
                ..Default::default()
            },
            lpAttributeList: attrs,
        };
        // Associate the entire tree at creation, before its first instruction.
        let started = handles
            .iter()
            .all(|h| SetHandleInformation(*h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) != 0)
            && UpdateProcThreadAttribute(
                attrs,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                size_of_val(&handles),
                null_mut(),
                null(),
            ) != 0
            && UpdateProcThreadAttribute(
                attrs,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                jobs.as_ptr().cast(),
                size_of_val(&jobs),
                null_mut(),
                null(),
            ) != 0
            && CreateProcessW(
                program.as_ptr(),
                line.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                env.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut info,
            ) != 0;
        DeleteProcThreadAttributeList(attrs);
        if !started {
            return Err(Error::EngineMissing);
        }
        drop(OwnedHandle::from_raw_handle(info.hThread));
        Ok(OwnedHandle::from_raw_handle(info.hProcess))
    }
}

fn run(
    path: &Path,
    args: &str,
    link: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<Vec<u8>, Error> {
    run_io(path, args, Some(link), MAX_OUTPUT, cancel, timeout)
}

fn run_io(
    path: &Path,
    args: &str,
    stdin_line: Option<&str>,
    max_output: usize,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<Vec<u8>, Error> {
    let start_time = Instant::now();
    let job = job()?;
    let (mut reader, writer) = pipe(true)?;
    let (input, mut sender) = pipe(false)?;
    let sink = File::options()
        .write(true)
        .open(r"\\.\NUL")
        .map_err(|_| Error::Busy)?;
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    let child = start(
        path,
        args,
        &job,
        [
            input.as_raw_handle(),
            writer.as_raw_handle(),
            sink.as_raw_handle(),
        ],
    )?;
    drop((input, writer, sink));
    // The full bounded input fits in the fresh pipe. A short nonblocking
    // write fails closed instead of blocking if the child never reads stdin.
    if let Some(link) = stdin_line {
        writeln!(sender, "{link}").map_err(|_| Error::NoLink)?;
    }
    drop(sender);
    let mut output = Vec::new();
    let mut buffer = [0u8; 32 * 1024];
    let mut done = false;
    loop {
        if cancel.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        if start_time.elapsed() >= timeout {
            return Err(Error::Timeout);
        }
        match reader.read(&mut buffer) {
            Ok(0) => {}
            Ok(n) => {
                if output.len() + n > max_output {
                    return Err(Error::TooLarge);
                }
                output.extend_from_slice(&buffer[..n]);
                continue;
            }
            Err(e)
                if matches!(
                    e.raw_os_error().map(|n| n as u32),
                    Some(ERROR_NO_DATA | ERROR_BROKEN_PIPE)
                ) => {}
            Err(_) => return Err(Error::Incomplete),
        }
        if done {
            break;
        }
        // SAFETY: The owned process handle remains open until the loop ends.
        match unsafe { WaitForSingleObject(child.as_raw_handle(), 25) } {
            WAIT_OBJECT_0 => done = true, // Drain any last bytes before checking exit status.
            WAIT_TIMEOUT => {}
            _ => return Err(Error::Incomplete),
        }
    }
    #[cfg(test)]
    {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let mut usage = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // Both counters include children of the standalone package. They are
        // sampled only in explicit tests, never in the foreground executable.
        let measured = unsafe {
            QueryInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            ) != 0
                && QueryInformationJobObject(
                    job.as_raw_handle(),
                    JobObjectBasicAccountingInformation,
                    (&raw mut usage).cast(),
                    size_of_val(&usage) as u32,
                    null_mut(),
                ) != 0
        };
        if measured {
            eprintln!(
                "metadata elapsed_ms={} peak_job_commit={} cpu_ms={}",
                start_time.elapsed().as_millis(),
                info.PeakJobMemoryUsed,
                (usage.TotalUserTime + usage.TotalKernelTime) / 10_000
            );
        }
    }
    let mut code = 0;
    // SAFETY: Wait observed the process exit; code is a live writable DWORD.
    if unsafe { GetExitCodeProcess(child.as_raw_handle(), &mut code) } == 0
        || code != 0
        || output.is_empty()
        || std::str::from_utf8(&output).is_err()
    {
        return Err(Error::NoLink);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_and_bad_inputs_fail_before_discovery() {
        let link = "https://example.org/post/1";
        assert_eq!(
            prepare(Tool::Video, link, None, &AtomicBool::new(true)),
            Err(Error::Cancelled)
        );
        for invalid in [
            "file:///post",
            "https://u:p@example.org/",
            "https://example.org/1\nhttps://example.org/2",
            "https://example.org/1\r--exec",
            "http://127.0.0.1/",
        ] {
            assert!(matches!(
                prepare(Tool::Gallery, invalid, None, &AtomicBool::new(false)),
                Err(Error::Invalid | Error::Unsafe | Error::Unsupported)
            ));
        }
        for bad in [
            "https://example.org:8080",
            "http://u:p@proxy:80",
            "host:8080",
            "http://host:80/",
            "http://proxy:9\n--exec",
        ] {
            assert_eq!(
                prepare(Tool::Video, link, Some(bad), &AtomicBool::new(false)),
                Err(Error::Proxy)
            );
        }
    }

    #[test]
    fn link_is_only_on_stdin_and_proxy_is_explicit() {
        let link = "https://example.org/post/1?x=6&y=3";
        let proxy = "http://127.0.0.1:8080";
        for tool in [Tool::Video, Tool::Gallery] {
            let args = prepare(tool, link, Some(proxy), &AtomicBool::new(false)).unwrap();
            assert!(!args.contains(link));
            assert_eq!(args.matches(proxy).count(), 1);
            assert!(args.contains("--proxy"));
            let direct = prepare(tool, link, None, &AtomicBool::new(false)).unwrap();
            match tool {
                Tool::Video => {
                    for flag in [
                        "--ignore-config",
                        "--batch-file",
                        "--no-plugin-dirs",
                        "--no-cookies",
                        "--no-cache-dir",
                        "--no-remote-components",
                        "--no-js-runtimes",
                        "--simulate",
                        "--no-playlist",
                        "live_status!=?is_upcoming",
                        "!has_drm",
                        "--dump-single-json",
                        "--proxy \"\"",
                    ] {
                        assert!(direct.contains(flag), "{flag}");
                    }
                    assert!(direct.contains("bv[ext=mp4]") && direct.contains("+ba[ext=m4a]"));
                }
                Tool::Gallery => {
                    for flag in [
                        "--config-ignore",
                        "--input-file",
                        "--no-input",
                        "--dump-json",
                        ":memory:",
                        "extractor.netrc=false",
                        "extractor.proxy-env=false",
                        "1-101",
                        "--post-range",
                    ] {
                        assert!(direct.contains(flag), "{flag}");
                    }
                }
            }
        }
    }

    #[test]
    fn soundcloud_requests_only_the_original_format() {
        let args = prepare(
            Tool::Video,
            "https://soundcloud.com/artist/title",
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(args.contains("download[protocol=https]"));
        assert!(!args.contains("bestaudio"));
    }

    #[test]
    fn video_caps_apply_to_every_video_branch_but_leave_audio_and_galleries_alone() {
        let cancel = AtomicBool::new(false);
        for quality in Quality::ALL {
            let args = prepare_with_quality(
                Tool::Video,
                "https://www.youtube.com/watch?v=BaW_jenozKc",
                None,
                &cancel,
                quality,
            )
            .unwrap();
            if let Some(cap) = quality.cap() {
                assert_eq!(args.matches(&format!("[height<=?{cap}]")).count(), 3);
            } else {
                assert!(!args.contains("height<="));
            }
            for (tool, link) in [
                (Tool::Gallery, "https://imgur.com/a/TcBmP"),
                (Tool::Video, "https://soundcloud.com/artist/title"),
            ] {
                assert_eq!(
                    prepare_with_quality(tool, link, None, &cancel, quality).unwrap(),
                    prepare(tool, link, None, &cancel).unwrap()
                );
            }
        }
    }

    #[test]
    fn imgur_album_is_bounded_by_file_count_instead_of_one_photo() {
        let args = prepare(
            Tool::Gallery,
            "https://imgur.com/a/TcBmP",
            None,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(!args.contains("--post-range"));
        assert!(args.contains("1-101"));
    }
    #[test]
    fn excludes_remote_relative_and_project_candidates() {
        for p in [
            r".",
            r"tools\bin",
            r"\\example.org\share",
            r"\\?\C:\tools",
            r"C:tools",
            r"C:\..\tools",
        ] {
            assert!(!local(Path::new(p)), "{p}");
        }
        let root = Path::new(r"C:\Tools");
        assert!(!trusted_dir(
            Path::new(r"C:\Tools\Project"),
            &[root.to_owned()],
            Some(Path::new(r"C:\Tools\project"))
        ));
        assert!(!under(Path::new(r"C:\Tools-copy"), root));
    }
}
