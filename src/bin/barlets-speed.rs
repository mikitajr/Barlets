//! One-shot test against the public speed.cloudflare.com transfer service.
//! The regular taskbar executable doesn't initialize WinHTTP or a network timer.
use barlets::{
    speed::{self, Event, Failure, Phase, Report, Sample},
    storage::wide,
};
use std::{
    ffi::c_void,
    io::{self, Write},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::GetLastError, Networking::WinHttp::*};

const SITE: &str = "speed.cloudflare.com";
const MAX_TIME: Duration = Duration::from_secs(42);
type Result<T> = std::result::Result<T, Failure>;
struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err(error())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        // Handles are synchronous and owned by this thread. Requests drop before
        // their connection, which drops before the session.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn error() -> Failure {
    match unsafe { GetLastError() } {
        ERROR_WINHTTP_TIMEOUT => Failure::TimedOut,
        _ => Failure::Unavailable,
    }
}
fn ok(value: i32) -> Result<()> {
    if value == 0 { Err(error()) } else { Ok(()) }
}
fn send(event: Event) -> bool {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, &event).is_ok()
        && out.write_all(b"\n").is_ok()
        && out.flush().is_ok()
}
fn status(value: u32, upload: bool) -> Result<()> {
    match value {
        200 => Ok(()),
        204 if upload => Ok(()),
        403 | 401 | 429 => Err(Failure::Limit),
        408 | 504 => Err(Failure::TimedOut),
        _ => Err(Failure::Unavailable),
    }
}
fn path(stage: Phase, bytes: u32) -> (&'static str, String) {
    if stage == Phase::Upload {
        ("POST", format!("/__up?bytes={bytes}"))
    } else {
        ("GET", format!("/__down?bytes={bytes}"))
    }
}
fn transfer(connection: &Handle, phase: Phase, bytes: u32, deadline: Instant) -> Result<Sample> {
    let upload = phase == Phase::Upload;
    let (verb, resource) = path(phase, bytes);
    let mut buffer = [0u8; 32 * 1024];
    // WinHTTP buffers are synchronous and scoped. Only the exact public hostname,
    // paths above and fixed zero-filled upload data are supported. Refuse redirects,
    // cookies, integrated authentication and every non-success status.
    unsafe {
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            wide(verb).as_ptr(),
            wide(&resource).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
        ))?;
        let flags =
            WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
        ok(WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&raw const flags).cast(),
            size_of::<u32>() as u32,
        ))?;
        let hdr = wide(if upload {
            "Content-Type: application/octet-stream\r\nCache-Control: no-store\r\n"
        } else {
            "Cache-Control: no-store\r\n"
        });
        let start = Instant::now();
        if start >= deadline {
            return Err(Failure::TimedOut);
        }
        ok(WinHttpSendRequest(
            request.0,
            hdr.as_ptr(),
            (hdr.len() - 1) as u32,
            null(),
            0,
            if upload { bytes } else { 0 },
            0,
        ))?;
        let mut sent = 0;
        while upload && sent < bytes {
            if Instant::now() >= deadline {
                return Err(Failure::TimedOut);
            }
            let mut n = 0;
            let block = (bytes - sent).min(buffer.len() as u32);
            ok(WinHttpWriteData(
                request.0,
                buffer.as_ptr().cast(),
                block,
                &mut n,
            ))?;
            if n == 0 || n > block {
                return Err(Failure::Invalid);
            }
            sent += n;
        }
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
        status(http, upload)?;
        let mut read = 0u32;
        loop {
            let mut n = 0;
            if Instant::now() >= deadline {
                return Err(Failure::TimedOut);
            }
            ok(WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut n,
            ))?;
            if n == 0 {
                break;
            }
            read = read.checked_add(n).ok_or(Failure::Invalid)?;
            if read > if upload { 16 * 1024 } else { bytes } {
                return Err(Failure::Invalid);
            }
        }
        let length = if upload { sent } else { read };
        if length != bytes {
            return Err(Failure::Invalid);
        }
        Ok(Sample {
            bytes: length,
            elapsed_us: start.elapsed().as_micros() as u64,
        })
    }
}
fn run(large: bool) -> Result<Report> {
    let deadline = Instant::now() + MAX_TIME;
    // Use the system's normal TLS validation and proxy configuration.
    let session = Handle::new(unsafe {
        WinHttpOpen(
            wide(concat!("Barlets/", env!("CARGO_PKG_VERSION"))).as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        )
    })?;
    ok(unsafe { WinHttpSetTimeouts(session.0, 4000, 5000, 7000, 7000) })?;
    let conn = Handle::new(unsafe { WinHttpConnect(session.0, wide(SITE).as_ptr(), 443, 0) })?;
    let closed = std::cell::Cell::new(false);
    speed::measure(
        large,
        |phase, size| {
            if closed.get() {
                return Err(Failure::Cancelled);
            }
            transfer(&conn, phase, size, deadline)
        },
        |phase, pct| {
            if !send(Event::Progress(phase, pct)) {
                closed.set(true)
            }
        },
    )
}
fn main() {
    let large = match std::env::args().nth(1).as_deref() {
        Some("--quick") => false,
        Some("--extended") => true,
        _ => {
            println!("Run a speed test from the Barlets panel.");
            return;
        }
    };
    let _ = send(Event::Finished(run(large)));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_fixed_paths_and_errors_never_look_like_a_measurement() {
        assert_eq!(path(Phase::Latency, 0), ("GET", "/__down?bytes=0".into()));
        assert_eq!(path(Phase::Upload, 777), ("POST", "/__up?bytes=777".into()));
        assert_eq!(status(403, false), Err(Failure::Limit));
        assert_eq!(status(429, true), Err(Failure::Limit));
        assert_eq!(status(302, true), Err(Failure::Unavailable));
        assert!(status(204, false).is_err());
    }
}
