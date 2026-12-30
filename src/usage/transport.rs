//! One synchronous request on the usage worker. The ledger owns all retries.
use crate::storage::wide;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::{Win32::Networking::WinHttp::*, w};

pub(super) fn valid_host(host: &str) -> bool {
    host.len() <= 253
        && host
            .rsplit_once('.')
            .is_some_and(|(_, tld)| tld.as_bytes().first().is_some_and(u8::is_ascii_alphabetic))
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

fn can_post(host: &str, body: &[u8], active: &AtomicBool) -> bool {
    active.load(Ordering::Acquire) && (1..=320).contains(&body.len()) && valid_host(host)
}

pub(super) fn post(host: &str, body: &[u8], active: &AtomicBool) -> bool {
    can_post(host, body, active) && request(host, body, active) == Some(204)
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        if raw.is_null() { None } else { Some(Self(raw)) }
    }

    fn option(&self, key: u32, value: u32) -> Option<()> {
        // SAFETY: Each option passed here takes a DWORD by value via this buffer.
        ok(unsafe { WinHttpSetOption(self.0, key, (&raw const value).cast(), 4) })
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Each non-null handle is owned by this thread and closed once.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn ok(result: i32) -> Option<()> {
    (result != 0).then_some(())
}

fn request(host: &str, body: &[u8], active: &AtomicBool) -> Option<u32> {
    // SAFETY: Synchronous WinHTTP consumes NUL-terminated inputs. The bounded
    // body stays live through the response. On every exit the request drops
    // before its parent connection and session. No callbacks are registered.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("Barlets"),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        session.option(WINHTTP_OPTION_DISABLE_GLOBAL_POOLING, 1)?;
        session.option(WINHTTP_OPTION_CONNECT_RETRIES, 1)?;
        ok(WinHttpSetTimeouts(session.0, 2500, 3000, 3000, 4000))?;
        let connection = Handle::new(WinHttpConnect(
            session.0,
            wide(host).as_ptr(),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("POST"),
            w!("/v1/daily"),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        request.option(
            WINHTTP_OPTION_DISABLE_FEATURE,
            WINHTTP_DISABLE_AUTHENTICATION
                | WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_KEEP_ALIVE,
        )?;
        request.option(
            WINHTTP_OPTION_AUTOLOGON_POLICY,
            WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        )?;
        // WINHTTP_NO_CLIENT_CERT_CONTEXT: decline TLS client authentication.
        ok(WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_CLIENT_CERT_CONTEXT,
            null(),
            0,
        ))?;
        request.option(WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, 4000)?;
        let len = body.len() as u32;
        if !active.load(Ordering::Acquire) {
            return None;
        }
        ok(WinHttpSendRequest(
            request.0,
            w!("Content-Type: application/json\r\n"),
            u32::MAX,
            body.as_ptr().cast(),
            len,
            len,
            0,
        ))?;
        if !active.load(Ordering::Acquire) {
            return None;
        }
        ok(WinHttpReceiveResponse(request.0, null_mut()))?;
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        ok(WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut size,
            null_mut(),
        ))?;
        active.load(Ordering::Acquire).then_some(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Contacts the build-time HTTPS endpoint with an intentionally invalid empty object"]
    fn configured_endpoint_rejects_an_empty_object_over_native_https() {
        let host = crate::usage::recipient().expect("BARLETS_USAGE_HOST");
        let consent = AtomicBool::new(true);
        assert_eq!(request(host, b"{}", &consent), Some(400));
    }

    #[test]
    fn host_is_a_bare_ascii_domain_with_bounded_dns_labels() {
        for host in [
            "a.io",
            "Reports.eu-west-1.example.org",
            "xn--e1afmkfd.xn--p1ai",
        ] {
            assert!(valid_host(host), "{host:?}");
        }
        for host in [
            "",
            "localhost",
            "https://a.org",
            "x.y/a",
            "x.y?query",
            "x.y#part",
            "a@b.c",
            "x.org:443",
            " x.org",
            "x.org ",
            "a.b\r\nX",
            "x.org\0suffix",
            "пример.рф",
            ".example.org",
            "example.org.",
            "a..org",
            "-a.org",
            "a-.org",
            "a_b.org",
            "127.0.0.1",
            "127.1",
            "0x7f.0x1",
            "[::1]",
            "name.123",
        ] {
            assert!(!valid_host(host), "{host:?}");
        }
        let label = "a".repeat(63);
        assert!(!valid_host(&format!("{label}b.org")));
        let max = format!("{label}.{label}.{label}.{}", "b".repeat(61));
        assert!(valid_host(&max));
        assert!(!valid_host(&format!("{max}c")));
    }

    #[test]
    fn sending_requires_current_consent_valid_host_and_bounded_body() {
        let active = AtomicBool::new(true);
        let host = "metrics.example.org";
        assert!(can_post(host, &[0], &active));
        assert!(can_post(host, &[0; 320], &active));
        assert!(!can_post(host, &[], &active));
        assert!(!can_post(host, &[0; 321], &active));
        assert!(!can_post("bad", &[0], &active));
        active.store(false, std::sync::atomic::Ordering::Release);
        assert!(!can_post(host, &[0], &active));
    }
}
