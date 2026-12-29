//! Short-lived, credential-free GitHub Releases client. The installer lives
//! at one fixed tag path, derived only from an already verified version.
use crate::manifest::{self, INSTALLER_NAME, MANIFEST_NAME, MAX_MANIFEST, Release};
use barlets::{
    storage::wide,
    updates::{Check, REPOSITORY, Version},
};
use std::{
    ffi::c_void,
    io::Write,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::Networking::WinHttp::*;
type Result<T> = std::result::Result<T, Check>;
const ORIGIN: &str = "github.com";
#[derive(Clone, Copy)]
enum Asset {
    Manifest,
    Installer(Version),
}
impl Asset {
    fn initial(self) -> (&'static str, String) {
        (
            ORIGIN,
            match self {
                Self::Manifest => format!("/{REPOSITORY}/releases/latest/download/{MANIFEST_NAME}"),
                Self::Installer(v) => {
                    format!("/{REPOSITORY}/releases/download/v{v}/{INSTALLER_NAME}")
                }
            },
        )
    }
    fn redirect(self, url: &str) -> Result<(&'static str, String)> {
        if url.len() > 8192
            || !url
                .bytes()
                .all(|c| c.is_ascii_graphic() && !matches!(c, b'\\' | b'#' | b'"'))
        {
            return Err(Check::Invalid);
        }
        let (host, path) = url
            .strip_prefix("https://")
            .and_then(|v| v.split_once('/'))
            .ok_or(Check::Invalid)?;
        if path.is_empty()
            || path.starts_with('/')
            || path.split('/').any(|p| matches!(p, "." | ".."))
        {
            return Err(Check::Invalid);
        }
        let matched = match host {
            ORIGIN if matches!(self, Self::Manifest) => {
                let v = path
                    .strip_prefix(&format!("{REPOSITORY}/releases/download/v"))
                    .and_then(|r| r.strip_suffix(&format!("/{MANIFEST_NAME}")))
                    .and_then(Version::parse);
                v.ok_or(Check::Invalid)?;
                ORIGIN
            }
            "release-assets.githubusercontent.com" => "release-assets.githubusercontent.com",
            "objects.githubusercontent.com" => "objects.githubusercontent.com",
            _ => return Err(Check::Invalid),
        };
        Ok((matched, format!("/{path}")))
    }
}
struct Bounded<'a, W> {
    out: &'a mut W,
    remaining: usize,
}
impl<'a, W: Write> Bounded<'a, W> {
    fn new(out: &'a mut W, remaining: usize) -> Self {
        Self { out, remaining }
    }
    fn push(&mut self, bytes: &[u8]) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(bytes.len())
            .ok_or(Check::Invalid)?;
        self.out.write_all(bytes).map_err(|_| Check::Failed)
    }
}
struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err(Check::Offline)
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // Synchronous request handles never outlive their connection or session.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn ok(n: i32) -> Result<()> {
    if n == 0 { Err(Check::Offline) } else { Ok(()) }
}
fn get(asset: Asset, mut sink: Bounded<'_, impl Write>) -> Result<()> {
    let deadline = Instant::now()
        + Duration::from_secs(match asset {
            Asset::Manifest => 20,
            _ => 120,
        });
    let (mut host, mut path) = asset.initial();
    // Synchronous WinHTTP reads into fixed-size buffers. Only a narrow set of
    // ASCII paths can reach the request. Keep certificate validation enabled.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            wide(concat!("Barlets/", env!("CARGO_PKG_VERSION"))).as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        ok(WinHttpSetTimeouts(session.0, 3000, 4000, 5000, 7000))?;
        for _ in 0..4 {
            if Instant::now() >= deadline {
                return Err(Check::Offline);
            }
            let connection = Handle::new(WinHttpConnect(session.0, wide(host).as_ptr(), 443, 0))?;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                wide("GET").as_ptr(),
                wide(&path).as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH | WINHTTP_FLAG_ESCAPE_DISABLE,
            ))?;
            let flags = WINHTTP_DISABLE_AUTHENTICATION
                | WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_REDIRECTS;
            ok(WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const flags).cast(),
                size_of::<u32>() as u32,
            ))?;
            ok(WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0))?;
            ok(WinHttpReceiveResponse(request.0, null_mut()))?;
            let mut http = 0u32;
            let mut size = size_of::<u32>() as u32;
            ok(WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut http).cast(),
                &mut size,
                null_mut(),
            ))?;
            match http {
                200 => {}
                301 | 302 | 303 | 307 | 308 => {
                    let mut loc = [0u16; 8193];
                    let mut n = size_of_val(&loc) as u32;
                    if WinHttpQueryHeaders(
                        request.0,
                        WINHTTP_QUERY_LOCATION,
                        null(),
                        loc.as_mut_ptr().cast(),
                        &mut n,
                        null_mut(),
                    ) == 0
                        || n % 2 != 0
                        || n as usize >= size_of_val(&loc)
                    {
                        return Err(Check::Invalid);
                    }
                    let url =
                        String::from_utf16(&loc[..n as usize / 2]).map_err(|_| Check::Invalid)?;
                    (host, path) = asset.redirect(&url)?;
                    continue;
                }
                404 if matches!(asset, Asset::Manifest) => return Err(Check::Unpublished),
                404 => return Err(Check::Invalid),
                _ => return Err(Check::Offline),
            }
            let mut bytes = [0u8; 32 * 1024];
            loop {
                if Instant::now() >= deadline {
                    return Err(Check::Offline);
                }
                let mut n = 0;
                ok(WinHttpReadData(
                    request.0,
                    bytes.as_mut_ptr().cast(),
                    bytes.len() as u32,
                    &mut n,
                ))?;
                if n == 0 {
                    return Ok(());
                }
                sink.push(bytes.get(..n as usize).ok_or(Check::Invalid)?)?;
            }
        }
        Err(Check::Invalid)
    }
}
pub fn check(floor: Version) -> Result<Release> {
    let key = manifest::pinned().map_err(|_| Check::Invalid)?;
    let mut bytes = Vec::new();
    get(Asset::Manifest, Bounded::new(&mut bytes, MAX_MANIFEST))?;
    manifest::verify(&bytes, &key, manifest::now(), floor.max(Version::current()))
        .map_err(|_| Check::Invalid)
}
pub fn download(item: &Release, file: &mut std::fs::File) -> Result<()> {
    get(
        Asset::Installer(item.version),
        Bounded::new(file, item.size),
    )?;
    file.sync_all().map_err(|_| Check::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_tag_in_this_repo_then_an_https_asset_host() {
        let latest = Asset::Manifest;
        let payload = Asset::Installer(Version::parse("1.2.3").unwrap());
        assert_eq!(
            latest.initial().1,
            "/mikitajr/Barlets/releases/latest/download/barlets-stable.json"
        );
        assert_eq!(
            payload.initial().1,
            "/mikitajr/Barlets/releases/download/v1.2.3/BarletsSetup-x64.exe"
        );
        let doc =
            "https://github.com/mikitajr/Barlets/releases/download/v1.2.3/barlets-stable.json";
        let cdn = "https://release-assets.githubusercontent.com/github-production-release-asset/42/x?sv=1%3A4&sig=test";
        assert!(latest.redirect(doc).is_ok());
        assert!(payload.redirect(doc).is_err());
        assert_eq!(
            latest.redirect(cdn).unwrap().1,
            "/github-production-release-asset/42/x?sv=1%3A4&sig=test"
        );
        assert!(payload.redirect(cdn).is_ok());
        for path in [
            doc.replace("https:", "http:"),
            doc.replace("v1.2.3", "v1.0_test"),
            doc.replace("Barlets", "Other"),
            doc.replace("github.com", "github.com.example.com"),
            cdn.replace("com/", "com:443/"),
            cdn.replace("com/", "com@localhost/"),
            cdn.replace("com/", "com\\/"),
            cdn.replace("com/", "com//"),
            format!("{cdn}\r\nX-Test: hi"),
            format!("{cdn}#bad"),
            "https://github.com/login".to_string(),
            "https://api.github.com/".to_string(),
        ] {
            assert!(latest.redirect(&path).is_err(), "{path}");
        }
    }
    #[test]
    fn bounded_stream_to_disk_rejects_truncation_overflow_or_alteration() {
        let bytes = b"installer";
        let item = Release::new(Version::current(), manifest::now(), bytes).unwrap();
        let mut out = Vec::new();
        let mut writer = Bounded::new(&mut out, bytes.len());
        writer.push(&bytes[..1]).unwrap();
        writer.push(&bytes[1..]).unwrap();
        assert_eq!(writer.push(b"too many").unwrap_err(), Check::Invalid);
        assert!(item.matches_reader(&out[..]));
        assert!(!item.matches_reader(&out[1..]));
        assert!(!item.matches_reader(&b"installeR"[..]));
        out.push(0);
        assert!(!item.matches_reader(&out[..]));
    }
    #[test]
    fn pinned_key_is_available_to_the_update_helper() {
        assert!(manifest::pinned().is_ok());
    }
}
