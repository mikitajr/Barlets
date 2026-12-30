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
        ERROR_WINHTTP_CONNECTION_ERROR
        | ERROR_WINHTTP_CANNOT_CONNECT
        | ERROR_WINHTTP_RESEND_REQUEST => Failure::Connection,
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
        408 | 504 | 522 | 524 => Err(Failure::TimedOut),
        502 | 503 => Err(Failure::Connection),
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
fn transfer(
    connection: &Handle,
    phase: Phase,
    bytes: u32,
    deadline: Instant,
    mut report_bytes: impl FnMut(u32) -> bool,
) -> Result<Sample> {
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
        let mut last = Instant::now();
        let mut progress = |count| {
            if last.elapsed() >= Duration::from_millis(180) {
                last = Instant::now();
                if !report_bytes(count) {
                    return Err(Failure::Cancelled);
                }
            }
            Ok(())
        };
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
            progress(sent)?;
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
            if !upload {
                progress(read)?;
            }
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
struct Transport {
    connection: Handle,
    // Struct fields drop in declaration order. The connection must close first.
    _session: Handle,
}
fn connect() -> Result<Transport> {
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

    Ok(Transport {
        connection: conn,
        _session: session,
    })
}
fn run(large: bool) -> Result<Report> {
    let deadline = Instant::now() + MAX_TIME;
    let closed = std::cell::Cell::new(false);
    let mut transport: Option<Transport> = None;
    speed::measure_streamed(
        large,
        |phase, size, report| {
            if closed.get() {
                return Err(Failure::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(Failure::TimedOut);
            }
            let session = match &mut transport {
                Some(current) => current,
                empty => empty.insert(connect()?),
            };
            let result = transfer(&session.connection, phase, size, deadline, |count| {
                report(count);
                !closed.get()
            });
            if result.is_err() {
                // A stalled connection, including a proxy tunnel, must not be
                // reused by the bounded retry. Keep normal OS proxy and TLS policy.
                transport = None;
            }
            result
        },
        |event| {
            if !send(event) {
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
            barlets::i18n::set_language(barlets::i18n::Language::System);
            println!("{}", barlets::tr!(speed_cli));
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
        assert_eq!(status(524, true), Err(Failure::TimedOut));
        assert_eq!(status(522, false), Err(Failure::TimedOut));
        assert_eq!(status(502, false), Err(Failure::Connection));
        assert_eq!(status(302, true), Err(Failure::Unavailable));
        assert!(status(204, false).is_err());
    }
}
