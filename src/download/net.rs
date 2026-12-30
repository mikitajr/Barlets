//! Synchronous, anonymous GETs on the download worker.
use super::{Error, proxy::Proxy};
use std::{
    ffi::c_void,
    net::{IpAddr, Ipv6Addr},
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, WAIT_TIMEOUT},
    Globalization::{IDN_USE_STD3_ASCII_RULES, IdnToAscii},
    Networking::{WinHttp::*, WinSock},
    System::{
        IO::OVERLAPPED,
        Threading::{INFINITE, WaitForSingleObject},
    },
};

const MAX_URL: usize = 16 * 1024;
const MAX_REDIRECTS: usize = 6;

struct Address {
    host: String,
    port: u16,
    secure: bool,
    target: String,
}

fn reference(raw: &str) -> Result<&str, Error> {
    if raw.len() > MAX_URL || raw.contains('\\') || raw.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    Ok(raw.trim().split('#').next().unwrap_or_default())
}

pub(super) fn parse_port(port: &str) -> Result<u16, Error> {
    if !port.as_bytes().iter().all(u8::is_ascii_digit) {
        return Err(Error::Invalid);
    }
    port.parse::<u16>()
        .ok()
        .filter(|&p| p > 0)
        .ok_or(Error::Invalid)
}

impl Address {
    fn parse(raw: &str) -> Result<Self, Error> {
        let (scheme, rest) = reference(raw)?.split_once("://").ok_or(Error::Invalid)?;
        let secure = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return Err(Error::Unsupported),
        };
        let (authority, path) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
        if authority.contains(['@', '%']) {
            return Err(Error::Unsafe);
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((h, p)) if !authority.ends_with(']') => (h, parse_port(p)?),
            _ => (authority, if secure { 443 } else { 80 }),
        };
        let addr = Self {
            host: ascii_host(host)?,
            port,
            secure,
            target: request_target(path),
        };
        if addr.origin().len() + addr.target.len() > MAX_URL {
            return Err(Error::Invalid);
        }
        Ok(addr)
    }

    fn origin(&self) -> String {
        let scheme = if self.secure { "https" } else { "http" };
        let mut origin = format!("{scheme}://{}", self.host);
        if self.port != if self.secure { 443 } else { 80 } {
            origin.push(':');
            origin.push_str(&self.port.to_string());
        }
        origin
    }

    fn url(&self) -> String {
        self.origin() + &self.target
    }
}

pub(super) fn normalize(url: &str) -> Result<String, Error> {
    Ok(Address::parse(url)?.url())
}

pub(super) fn resolve(base: &str, link: &str) -> Result<String, Error> {
    Ok(follow(&Address::parse(base)?, link)?.url())
}

fn follow(base: &Address, link: &str) -> Result<Address, Error> {
    let link = reference(link)?;
    let path = base.target.split('?').next().unwrap_or("/");
    let url = if link.starts_with("//") {
        format!("{}:{link}", if base.secure { "https" } else { "http" })
    } else if link
        .split(['/', '?'])
        .next()
        .is_some_and(|s| s.contains(':'))
    {
        link.to_owned()
    } else if link.starts_with('/') {
        base.origin() + link
    } else if link.starts_with('?') {
        base.origin() + path + link
    } else if link.is_empty() {
        base.url()
    } else {
        let (dir, _) = path.rsplit_once('/').ok_or(Error::Invalid)?;
        base.origin() + dir + "/" + link
    };
    let next = Address::parse(&url)?;
    if base.secure && !next.secure {
        return Err(Error::Unsafe);
    }
    Ok(next)
}

// Remove only literal dot segments. Preserve repeated slashes, existing escapes,
// plus signs and the exact query order used by signed download links.
fn request_target(raw: &str) -> String {
    let (path, query) = raw.split_at(raw.find('?').unwrap_or(raw.len()));
    let mut segments = Vec::new();
    for segment in path.split('/').skip(1) {
        match segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    if path.ends_with("/.") || path.ends_with("/..") {
        segments.push("");
    }
    let target = format!("/{}{query}", segments.join("/"));
    let bytes = target.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    const HEX: &[u8] = b"0123456789ABCDEF";
    for (i, &b) in bytes.iter().enumerate() {
        if b.is_ascii_alphanumeric()
            || b"-._~:/?[]@!$&'()*+,;=".contains(&b)
            || (b == b'%'
                && bytes
                    .get(i + 1..i + 3)
                    .is_some_and(|d| d.iter().all(u8::is_ascii_hexdigit)))
        {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
    out
}

// Syntax shared with the explicitly chosen proxy endpoint, which may be on
// the local machine. Destination URLs always go through ascii_host as well.
pub(super) fn host_syntax(host: &str) -> Result<String, Error> {
    if let Some(inner) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let ip = inner.parse::<Ipv6Addr>().map_err(|_| Error::Invalid)?;
        return Ok(format!("[{ip}]"));
    }
    let mut host = if host.is_ascii() {
        host.to_ascii_lowercase()
    } else {
        let input: Vec<u16> = host.encode_utf16().collect();
        let mut ascii = [0u16; 255];
        // SAFETY: Both UTF-16 buffers live through the synchronous call. The
        // explicit lengths are in code units and the input is URL-size bounded.
        let n = unsafe {
            IdnToAscii(
                IDN_USE_STD3_ASCII_RULES,
                input.as_ptr(),
                input.len() as i32,
                ascii.as_mut_ptr(),
                ascii.len() as i32,
            )
        };
        if n <= 0 {
            return Err(Error::Invalid);
        }
        String::from_utf16(&ascii[..n as usize])
            .map_err(|_| Error::Invalid)?
            .to_ascii_lowercase()
    };
    if host.ends_with('.') {
        host.pop();
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        return Ok(ip.to_string());
    }
    if host.len() > 253
        || host.split('.').any(|s| {
            s.is_empty()
                || s.len() > 63
                || s.starts_with('-')
                || s.ends_with('-')
                || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err(Error::Invalid);
    }
    // Exclude shortened, octal and hexadecimal IPv4 representations.
    let last = host.rsplit('.').next().unwrap_or_default();
    if last.bytes().all(|b| b.is_ascii_digit())
        || last
            .strip_prefix("0x")
            .is_some_and(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(Error::Unsafe);
    }
    Ok(host)
}

fn ascii_host(host: &str) -> Result<String, Error> {
    let host = host_syntax(host)?;
    if let Ok(ip) = host.trim_matches(['[', ']']).parse() {
        select_address(&[ip])?;
        return Ok(host);
    }
    // Exclude single-label names and DNS search domains.
    let (_, tld) = host.rsplit_once('.').ok_or(Error::Unsafe)?;
    if tld.starts_with(|c: char| c.is_ascii_digit())
        || matches!(
            tld,
            "local" | "localhost" | "localdomain" | "internal" | "lan" | "home" | "arpa"
        )
        || matches!(host.as_str(), "metadata.azure.com" | "metadata.google.com")
    {
        return Err(Error::Unsafe);
    }
    Ok(host)
}

fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || matches!(
                    v.octets(),
                    [0 | 224..=255, ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                        | [198, 18..=19, ..]
                        | [168, 63, 129, 16]
                ))
        }
        IpAddr::V6(v) => {
            // Global unicast only. Exclude transition and documentation ranges.
            matches!(v.segments(), [0x2000..=0x3fff, ..])
                && !matches!(
                    v.segments(),
                    [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..]
                )
        }
    }
}

fn select_address(addresses: &[IpAddr]) -> Result<IpAddr, Error> {
    if addresses.iter().any(|&ip| !is_public(ip)) {
        return Err(Error::Unsafe);
    }
    addresses.first().copied().ok_or(Error::Network)
}

fn response(status: u16, redirects: usize) -> Result<bool, Error> {
    match status {
        200 => Ok(false),
        301 | 302 | 303 | 307 | 308 if redirects < MAX_REDIRECTS => Ok(true),
        401 | 403 | 407 | 429 | 451 => Err(Error::Blocked),
        404 | 410 => Err(Error::Missing),
        408 | 504 | 522 | 524 => Err(Error::Timeout),
        206 | 416 => Err(Error::Incomplete),
        413 => Err(Error::TooLarge),
        204 | 205 | 415 => Err(Error::Unsupported),
        _ => Err(Error::Network),
    }
}

fn length(size: &str, transfer: &str, encoding: &str) -> Result<Option<u64>, Error> {
    if (!encoding.is_empty() && !encoding.eq_ignore_ascii_case("identity"))
        || (!transfer.is_empty() && !transfer.eq_ignore_ascii_case("chunked"))
    {
        return Err(Error::Unsupported);
    }
    if size.is_empty() {
        return Ok(None);
    }
    if !transfer.is_empty() || !size.bytes().all(|b| b.is_ascii_digit()) {
        return Err(Error::Incomplete);
    }
    size.parse().map(Some).map_err(|_| Error::TooLarge)
}

fn received(size: Option<u64>, previous: u64, n: u32) -> Result<u64, Error> {
    let total = previous.checked_add(n as u64).ok_or(Error::TooLarge)?;
    if size.is_some_and(|s| total > s || (n == 0 && total != s)) {
        return Err(Error::Incomplete);
    }
    Ok(total)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn check(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    Ok(())
}

// Wait only while a download is active. The OS resolver needs overlapped
// mode to support cancellation and a deadline.
fn lookup(host: &str, cancel: &AtomicBool) -> Result<IpAddr, Error> {
    use WinSock::*;
    if let Ok(ip) = host.trim_matches(['[', ']']).parse() {
        return select_address(&[ip]);
    }
    let name = wide(&format!("{host}."));
    let hints = ADDRINFOEXW {
        ai_socktype: SOCK_STREAM,
        ai_protocol: IPPROTO_TCP,
        ..Default::default()
    };
    let mut list = null_mut();
    let mut addresses = Vec::new();
    // SAFETY: All pointers refer to live local buffers. A successful startup
    // and successful lookup are paired with cleanup before any early return.
    unsafe {
        if WSAStartup(0x0202, &mut WSADATA::default()) != 0 {
            return Err(Error::Network);
        }
        let event = WSACreateEvent();
        if event == WSA_INVALID_EVENT {
            WSACleanup();
            return Err(Error::Network);
        }
        let mut operation = OVERLAPPED {
            hEvent: event as _,
            ..Default::default()
        };
        let mut token = null_mut();
        let mut code = GetAddrInfoExW(
            name.as_ptr(),
            null(),
            NS_DNS,
            null(),
            &hints,
            &raw mut list,
            null(),
            &raw mut operation,
            None,
            &raw mut token,
        );
        if code == WSA_IO_PENDING {
            let start = std::time::Instant::now();
            while WaitForSingleObject(event as _, 100) == WAIT_TIMEOUT {
                if cancel.load(Ordering::Acquire) || start.elapsed().as_secs() >= 5 {
                    GetAddrInfoExCancel(&token);
                    // Cancellation is asynchronous. All input and output buffers
                    // must stay live until the completion event has fired.
                    WaitForSingleObject(event as _, INFINITE);
                    break;
                }
            }
            code = GetAddrInfoExOverlappedResult(&operation);
        }
        WSACloseEvent(event);
        if code == 0 && !list.is_null() {
            let mut item = list;
            while let Some(record) = item.as_ref() {
                item = record.ai_next;
                let addr = record.ai_addr;
                if addr.is_null() {
                    continue;
                }
                // Winsock owns the list and defines each sockaddr layout by
                // family. Read the network-order bytes before releasing it.
                if record.ai_family == AF_INET as i32
                    && record.ai_addrlen >= size_of::<SOCKADDR_IN>()
                {
                    let v4 = (*addr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr;
                    addresses.push(IpAddr::from(v4.to_ne_bytes()));
                } else if record.ai_family == AF_INET6 as i32
                    && record.ai_addrlen >= size_of::<SOCKADDR_IN6>()
                {
                    addresses.push(IpAddr::from(
                        (*addr.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte,
                    ));
                }
            }
            FreeAddrInfoExW(list);
        }
        WSACleanup();
        if matches!(code, WSAETIMEDOUT | WSA_OPERATION_ABORTED | WSA_E_CANCELLED) {
            return Err(Error::Timeout);
        }
    }
    select_address(&addresses)
}

fn failure(proxied: bool) -> Error {
    // SAFETY: Called immediately after a failed WinHTTP operation.
    match unsafe { GetLastError() } {
        ERROR_WINHTTP_NAME_NOT_RESOLVED
        | ERROR_WINHTTP_CANNOT_CONNECT
        | ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED_PROXY
        | ERROR_WINHTTP_SECURE_FAILURE_PROXY
        | ERROR_WINHTTP_LOGIN_FAILURE
            if proxied =>
        {
            Error::Proxy
        }
        ERROR_WINHTTP_TIMEOUT => Error::Timeout,
        ERROR_WINHTTP_OPERATION_CANCELLED => Error::Cancelled,
        ERROR_WINHTTP_SECURE_FAILURE
        | ERROR_WINHTTP_SECURE_INVALID_CA
        | ERROR_WINHTTP_SECURE_CERT_CN_INVALID
        | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID => Error::Unsafe,
        ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED => Error::Blocked,
        _ => Error::Network,
    }
}

fn ok(result: i32) -> Result<(), Error> {
    request_result(result, false)
}

fn request_result(result: i32, proxied: bool) -> Result<(), Error> {
    if result == 0 {
        Err(failure(proxied))
    } else {
        Ok(())
    }
}

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: Each successful WinHTTP handle has one owner.
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, Error> {
        if raw.is_null() {
            Err(failure(false))
        } else {
            Ok(Self(raw))
        }
    }

    fn option(&self, key: u32, value: u32) -> Result<(), Error> {
        // SAFETY: These options each accept a four-byte BOOL or DWORD.
        ok(unsafe { WinHttpSetOption(self.0, key, (&raw const value).cast(), 4) })
    }

    fn header(&self, key: u32) -> Result<String, Error> {
        let mut buf = [0u16; MAX_URL + 1];
        let mut bytes = size_of_val(&buf) as u32;
        // SAFETY: The buffer is writable over the advertised byte count.
        // On success the returned size excludes the terminating NUL.
        unsafe {
            if WinHttpQueryHeaders(
                self.0,
                key,
                null(),
                buf.as_mut_ptr().cast(),
                &mut bytes,
                null_mut(),
            ) == 0
            {
                return if GetLastError() == ERROR_WINHTTP_HEADER_NOT_FOUND {
                    Ok(String::new())
                } else {
                    Err(Error::Network)
                };
            }
        }
        let value = String::from_utf16(&buf[..bytes as usize / 2]).map_err(|_| Error::Invalid)?;
        Ok(value.trim().to_owned())
    }
}

/// RFC 9110 §13.1.5. Retry only the final URL and exactly the remaining bytes.
/// Treat an entity tag as untrusted data before copying it into a request.
#[derive(Clone, Copy)]
struct Continuation<'a> {
    offset: u64,
    size: u64,
    tag: &'a str,
}
impl<'a> Continuation<'a> {
    fn new(offset: u64, size: Option<u64>, tag: &'a str) -> Option<Self> {
        let size = size?;
        let token = tag.strip_prefix('"')?.strip_suffix('"')?;
        (offset > 0
            && offset < size
            && token.len() <= 256
            && token.bytes().all(|b| matches!(b, b'!' | b'#'..=b'~')))
        .then_some(Self { offset, size, tag })
    }
    fn headers(self) -> String {
        format!(
            "Range: bytes={}-\r\nIf-Range: {}\r\n",
            self.offset, self.tag
        )
    }
    fn verify(self, status: u16, range: &str, length: Option<u64>, tag: &str) -> Result<(), Error> {
        if status != 206
            || tag != self.tag
            || length != Some(self.size - self.offset)
            || !range.eq_ignore_ascii_case(&format!(
                "bytes {}-{}/{}",
                self.offset,
                self.size - 1,
                self.size
            ))
        {
            return Err(Error::Incomplete);
        }
        Ok(())
    }
}

pub(super) struct Stream {
    pub url: String,
    pub mime: String,
    pub size: Option<u64>,
    pub disposition: String,
    total: u64,
    validator: String,
    retries: u8,
    proxy: Option<Proxy>,
    // Fields drop in declaration order, child before parent.
    request: Handle,
    _connection: Handle,
    _session: Handle,
}

impl Stream {
    pub(super) fn read(&mut self, buf: &mut [u8], cancel: &AtomicBool) -> Result<usize, Error> {
        loop {
            let error = match self.read_once(buf, cancel) {
                Err(e @ (Error::Timeout | Error::Incomplete | Error::Network)) => e,
                result => return result,
            };
            if self.retries >= 2 {
                return Err(error);
            }
            self.reconnect(cancel)
                .map_err(|e| if e == Error::Unsupported { error } else { e })?;
        }
    }

    fn reconnect(&mut self, cancel: &AtomicBool) -> Result<(), Error> {
        check(cancel)?;
        let range =
            Continuation::new(self.total, self.size, &self.validator).ok_or(Error::Unsupported)?;
        let mut next = fetch(&self.url, cancel, self.proxy.as_ref(), Some(range))?;
        next.retries = self.retries + 1;
        *self = next;
        Ok(())
    }

    fn read_once(&mut self, buf: &mut [u8], cancel: &AtomicBool) -> Result<usize, Error> {
        check(cancel)?;
        if buf.is_empty() {
            return Ok(0);
        }
        let mut n = 0;
        let count = buf.len().min(64 * 1024) as u32;
        // SAFETY: The request is synchronous and the caller lends exactly
        // this writable buffer until the function returns.
        let result =
            ok(unsafe { WinHttpReadData(self.request.0, buf.as_mut_ptr().cast(), count, &mut n) });
        check(cancel)?;
        match result {
            Err(Error::Network) if self.total > 0 || self.size.is_some() => {
                return Err(Error::Incomplete);
            }
            other => other?,
        }
        self.total = received(self.size, self.total, n)?;
        Ok(n as usize)
    }
}

#[cfg(test)]
pub(super) fn open(url: &str, cancel: &AtomicBool) -> Result<Stream, Error> {
    open_with_proxy(url, cancel, None)
}

/// The selected proxy is fixed for this stream, including redirects and range
/// retries. In proxy mode the proxy resolves destination names and must enforce
/// network boundaries for its DNS answers. We still reject nonpublic literals,
/// local names, credentials and HTTPS downgrades before sending each request.
pub(super) fn open_with_proxy(
    url: &str,
    cancel: &AtomicBool,
    proxy: Option<&Proxy>,
) -> Result<Stream, Error> {
    fetch(url, cancel, proxy, None)
}

fn fetch(
    url: &str,
    cancel: &AtomicBool,
    proxy: Option<&Proxy>,
    resume: Option<Continuation<'_>>,
) -> Result<Stream, Error> {
    check(cancel)?;
    let mut headers = String::from("Accept-Encoding: identity\r\n");
    if let Some(next) = resume {
        headers.push_str(&next.headers());
    }
    let headers = wide(&headers);
    let mut addr = Address::parse(url)?;
    // Exactly one named proxy for both HTTP GET and HTTPS CONNECT. A null
    // bypass list means no exceptions. Never consult PAC or OS proxy settings.
    let proxy_name = proxy.map(|p| wide(p.authority()));
    let (access, endpoint) = match &proxy_name {
        Some(name) => (WINHTTP_ACCESS_TYPE_NAMED_PROXY, name.as_ptr()),
        None => (WINHTTP_ACCESS_TYPE_NO_PROXY, null()),
    };
    for redirects in 0..=MAX_REDIRECTS {
        check(cancel)?;
        let peer = if proxy.is_none() {
            let resolved = lookup(&addr.host, cancel);
            check(cancel)?;
            Some(wide(&resolved?.to_string()))
        } else {
            None
        };
        let flags = WINHTTP_FLAG_ESCAPE_DISABLE
            | WINHTTP_FLAG_ESCAPE_DISABLE_QUERY
            | if addr.secure { WINHTTP_FLAG_SECURE } else { 0 };
        // SAFETY: Each handle is checked on creation. WinHTTP consumes these
        // NUL-terminated inputs synchronously. No callback outlives the stack.
        let (session, connection, request) = unsafe {
            let session = Handle::new(WinHttpOpen(
                wide("Barlets").as_ptr(),
                access,
                endpoint,
                null(),
                0,
            ))?;
            session.option(WINHTTP_OPTION_DISABLE_GLOBAL_POOLING, 1)?;
            session.option(WINHTTP_OPTION_CONNECT_RETRIES, 1)?;
            if proxy.is_some() {
                session.option(
                    WINHTTP_OPTION_DISABLE_PROXY_AUTH_SCHEMES,
                    WINHTTP_PROXY_DISABLE_SCHEME_BASIC
                        | WINHTTP_PROXY_DISABLE_SCHEME_DIGEST
                        | WINHTTP_PROXY_DISABLE_SCHEME_NTLM
                        | WINHTTP_PROXY_DISABLE_SCHEME_KERBEROS
                        | WINHTTP_PROXY_DISABLE_SCHEME_NEGOTIATE,
                )?;
            }
            ok(WinHttpSetTimeouts(session.0, 4000, 5000, 7000, 8000))?;
            let connection = Handle::new(WinHttpConnect(
                session.0,
                wide(&addr.host).as_ptr(),
                addr.port,
                0,
            ))?;
            let request = Handle::new(WinHttpOpenRequest(
                connection.0,
                wide("GET").as_ptr(),
                wide(&addr.target).as_ptr(),
                null(),
                null(),
                null(),
                flags,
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
            request.option(WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, 12_000)?;
            if let Some(peer) = &peer {
                // Pin direct connections to the checked IP, preserving TLS
                // and HTTP host names. Proxied destinations skip local DNS.
                ok(WinHttpSetOption(
                    request.0,
                    WINHTTP_OPTION_RESOLUTION_HOSTNAME,
                    peer.as_ptr().cast(),
                    ((peer.len() - 1) * 2) as u32,
                ))?;
            }
            check(cancel)?;
            let send = request_result(
                WinHttpSendRequest(request.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0),
                proxy.is_some(),
            );
            check(cancel)?;
            send?;
            let receive = request_result(
                WinHttpReceiveResponse(request.0, null_mut()),
                proxy.is_some(),
            );
            check(cancel)?;
            receive?;
            (session, connection, request)
        };
        let status = request
            .header(WINHTTP_QUERY_STATUS_CODE)?
            .parse()
            .map_err(|_| Error::Network)?;
        if status == 407 && proxy.is_some() {
            return Err(Error::Proxy);
        }
        if resume.is_some() && status != 206 {
            return Err(Error::Incomplete);
        }
        if resume.is_none() && response(status, redirects)? {
            let location = request.header(WINHTTP_QUERY_LOCATION)?;
            if location.is_empty() {
                return Err(Error::Network);
            }
            addr = follow(&addr, &location)?;
            continue;
        }
        let size = length(
            &request.header(WINHTTP_QUERY_CONTENT_LENGTH)?,
            &request.header(WINHTTP_QUERY_TRANSFER_ENCODING)?,
            &request.header(WINHTTP_QUERY_CONTENT_ENCODING)?,
        )?;
        let validator = request.header(WINHTTP_QUERY_ETAG).unwrap_or_default();
        if let Some(next) = resume {
            next.verify(
                status,
                &request.header(WINHTTP_QUERY_CONTENT_RANGE)?,
                size,
                &validator,
            )?;
        }
        return Ok(Stream {
            url: addr.url(),
            mime: request.header(WINHTTP_QUERY_CONTENT_TYPE)?,
            disposition: request.header(WINHTTP_QUERY_CONTENT_DISPOSITION)?,
            size: resume.map(|r| r.size).or(size),
            total: resume.map_or(0, |r| r.offset),
            validator,
            retries: 0,
            proxy: proxy.cloned(),
            request,
            _connection: connection,
            _session: session,
        });
    }
    Err(Error::Network)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "Starts a synthetic loopback HTTP proxy. No external server required."]
    fn local_proxy_redirect_resume_and_connect() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            time::Duration,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = Proxy::parse(&listener.local_addr().unwrap().to_string()).unwrap();
        let (sent, received) = std::sync::mpsc::channel();
        let mock = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for response in [
                "302 Found\r\nLocation: http://cdn.example.org/file?a=%26+b\r\nSet-Cookie: test=1; Domain=example.org\r\nContent-Length: 0\r\n\r\n",
                "200 OK\r\nContent-Length: 6\r\nETag: \"sample\"\r\n\r\nabc",
                "206 Partial Content\r\nContent-Length: 3\r\nETag: \"sample\"\r\nContent-Range: bytes 3-5/6\r\n\r\ndef",
                "302 Found\r\nLocation: http://127.0.0.1/private\r\nContent-Length: 0\r\n\r\n",
                "407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"mock\"\r\nContent-Length: 0\r\n\r\n",
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(3)))
                    .unwrap();
                let mut request = String::new();
                let mut lines = BufReader::new((&socket).take(16_384));
                while !request.ends_with("\r\n\r\n") {
                    assert_ne!(lines.read_line(&mut request).unwrap(), 0);
                }
                requests.push(request.to_ascii_lowercase());
                write!(socket, "HTTP/1.1 {response}").unwrap();
            }
            sent.send(requests).unwrap();
        });
        let cancel = AtomicBool::new(false);
        let get = |url| open_with_proxy(url, &cancel, Some(&proxy));
        assert!(matches!(get("http://[::1]/private"), Err(Error::Unsafe)));
        assert!(matches!(get("http://169.254.169.254/"), Err(Error::Unsafe)));
        let mut stream = get("http://example.org/start").unwrap();
        assert_eq!(stream.url, "http://cdn.example.org/file?a=%26+b");
        let mut bytes = [0; 6];
        assert_eq!(stream.read(&mut bytes[..3], &cancel), Ok(3));
        assert_eq!(stream.read(&mut bytes[3..], &cancel), Ok(3));
        assert_eq!(&bytes, b"abcdef");
        assert_eq!(stream.retries, 1);
        assert!(matches!(
            get("http://example.org/redirect"),
            Err(Error::Unsafe)
        ));
        assert_eq!(get("https://example.org/file").err(), Some(Error::Proxy));
        let requests = received.recv_timeout(Duration::from_secs(3)).unwrap();
        mock.join().unwrap();
        // The proxy port is closed. A direct retry would resolve the reserved
        // .invalid domain locally and report a different failure.
        assert_eq!(
            get("http://unreachable.invalid/file").err(),
            Some(Error::Proxy)
        );
        assert!(requests[0].starts_with("get http://example.org/start "));
        for request in &requests[1..3] {
            assert!(request.starts_with("get http://cdn.example.org/file?a=%26+b "));
        }
        assert!(requests[2].contains("\r\nrange: bytes=3-\r\n"));
        assert!(requests[2].contains("\r\nif-range: \"sample\"\r\n"));
        assert!(requests[3].starts_with("get http://example.org/redirect "));
        assert!(requests[4].starts_with("connect example.org:443 "));
        assert!(
            requests
                .iter()
                .all(|r| !r.contains("authorization:") && !r.contains("cookie:"))
        );
    }

    #[test]
    fn only_a_known_partial_object_with_a_strong_header_can_resume() {
        let tag = "\"version-1\"";
        for bad in [
            "",
            "W/\"weak\"",
            "token",
            "\"a\" \"b\"",
            "\"x\r\nNew: y\"",
            "\"\0\"",
        ] {
            assert!(Continuation::new(1, Some(99), bad).is_none());
        }
        for (start, size) in [(0, Some(3)), (3, Some(3)), (4, Some(3)), (1, None)] {
            assert!(Continuation::new(start, size, tag).is_none());
        }
        let next = Continuation::new(123, Some(456), tag).unwrap();
        assert_eq!(
            next.headers(),
            "Range: bytes=123-\r\nIf-Range: \"version-1\"\r\n"
        );
        assert_eq!(
            next.verify(206, "bytes 123-455/456", Some(333), tag),
            Ok(())
        );
        // No appending fresh 200 bodies, content from a new version, overlapping
        // bytes or a fragment of unknown length to an existing partial file.
        for args in [
            (200, "bytes 123-455/456", Some(333), tag),
            (206, "bytes 123-455/456", Some(333), "\"v2\""),
            (206, "bytes 122-455/456", Some(334), tag),
            (206, "bytes 123-455/457", Some(333), tag),
            (206, "bytes 123-455/456", Some(332), tag),
            (206, "bytes 123-455/456", None, tag),
            (206, "", Some(333), tag),
            (206, "bytes 123-455/*", Some(333), tag),
            (206, "bytes 123-455/456", Some(333), ""),
        ] {
            assert_eq!(
                next.verify(args.0, args.1, args.2, args.3),
                Err(Error::Incomplete)
            );
        }
    }

    #[test]
    #[ignore = "Two public GETs plus a conditional range request for an MDN test clip"]
    fn check_public_byte_resume_matches_uninterrupted_download() {
        let cancelled = AtomicBool::new(false);
        let url = "https://developer.mozilla.org/shared-assets/videos/flower.mp4";
        let mut sample = open(url, &cancelled).unwrap();
        let mut reference = open(url, &cancelled).unwrap();
        let mut buffer = vec![0; 16384];
        let mut actual = Vec::new();
        let n = sample.read(&mut buffer, &cancelled).unwrap();
        assert!(n > 0);
        actual.extend_from_slice(&buffer[..n]);
        // Replace the initial connection as after a timed-out pause.
        sample.reconnect(&cancelled).unwrap();
        assert_eq!(sample.total, n as u64);
        let mut expected = Vec::new();
        for (stream, bytes) in [(&mut sample, &mut actual), (&mut reference, &mut expected)] {
            loop {
                let n = stream.read(&mut buffer, &cancelled).unwrap();
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&buffer[..n]);
            }
        }
        assert!(actual == expected && actual.len() > 100_000);
        eprintln!(
            "Verified {} bytes after reconnect at byte {n}",
            actual.len()
        );
    }

    #[test]
    fn cancellation_precedes_resolution() {
        let cancelled = AtomicBool::new(true);
        assert!(matches!(
            open("https://localhost/", &cancelled),
            Err(Error::Cancelled)
        ));
    }

    #[test]
    fn eof_must_match_declared_size() {
        assert!(matches!(received(Some(8), 3, 0), Err(Error::Incomplete)));
        assert!(matches!(received(Some(8), 3, 6), Err(Error::Incomplete)));
        assert!(matches!(received(Some(8), 8, 0), Ok(8)));
        assert!(matches!(received(None, 3, 0), Ok(3)));
    }

    #[test]
    fn signed_paths_keep_escapes_and_query_order() {
        assert_eq!(
            normalize("HTTPS://ExAmple.Org:443/a%2fb/文 件?q=a+b%26%2F&x=%23&x=1#here")
                .ok()
                .as_deref(),
            Some("https://example.org/a%2fb/%E6%96%87%20%E4%BB%B6?q=a+b%26%2F&x=%23&x=1")
        );
        assert_eq!(
            normalize("https://bücher.de?x=3").ok().as_deref(),
            Some("https://xn--bcher-kva.de/?x=3")
        );
        assert_eq!(
            normalize("http://[2606:4700:4700::1111]:8080")
                .ok()
                .as_deref(),
            Some("http://[2606:4700:4700::1111]:8080/")
        );
    }

    #[test]
    fn accepted_urls_fit_after_encoding_and_normalize_idempotently() {
        let host = "https://bücher.de/";
        assert!(normalize(&format!("{host}{}", "a".repeat(MAX_URL - host.len()))).is_err());
        let raw = "https://bücher.de:443/песня 20%.mp3?x=%22&sig=%2b+%2f";
        let Ok(normalized) = normalize(raw) else {
            panic!("valid IDN link")
        };
        assert_eq!(normalize(&normalized).ok(), Some(normalized));
    }

    #[test]
    fn relative_references_use_the_current_hop() {
        let base = "https://example.org/a/b/p?q=1";
        for (link, expected) in [
            ("../x//./y?k=/../", "https://example.org/a/x//y?k=/../"),
            ("../../../../x", "https://example.org/x"),
            ("/foo/..", "https://example.org/"),
            ("//cdn.example.org/file", "https://cdn.example.org/file"),
            ("?q=a%26b", "https://example.org/a/b/p?q=a%26b"),
            ("#foo", base),
        ] {
            assert_eq!(resolve(base, link).ok().as_deref(), Some(expected));
        }
        for link in [
            "http://example.org/file",
            "//localhost/x",
            "file:///a",
            "data:text/html,test",
            "//127.0.0.1/x",
            "//user:pass@example.org/x",
            "\\\\example.org/x",
            "path\r\nX-Injected: yes",
        ] {
            assert!(resolve(base, link).is_err());
        }
    }

    #[test]
    fn reject_ambiguous_authorities_and_nonpublic_literals_offline() {
        for host in [
            "localhost.",
            "server",
            "a.local",
            "metadata.google.internal",
            "127.1",
            "0x7f000001",
            "0177.0.0.1",
            "2130706433",
            "0x7f.0x0.0x0.0x1",
            "user@example.org",
            "example.org%2f@local",
            "a..b",
            "example.org:0",
            "example.org:65536",
            "127.0.0.1",
            "10.0.0.1",
            "100.100.100.200",
            "169.254.169.254",
            "168.63.129.16",
            "172.20.1.1",
            "192.168.1.1",
            "224.1.1.1",
            "[::1]",
            "[fc00::1]",
            "[fe80::1%25eth0]",
            "[::ffff:7f00:1]",
            "[2002:7f00:1::]",
            "[64:ff9b::7f00:1]",
        ] {
            assert!(normalize(&format!("https://{host}/x")).is_err(), "{host}");
        }
        assert!(normalize("https://1.1.1.1/").is_ok());
    }

    #[test]
    fn mixed_dns_answers_fail_closed() {
        let public = IpAddr::from([1, 1, 1, 1]);
        assert!(matches!(
            select_address(&[public, IpAddr::from([10, 0, 0, 5])]),
            Err(Error::Unsafe)
        ));
        assert!(matches!(select_address(&[]), Err(Error::Network)));
        assert_eq!(select_address(&[public]).ok(), Some(public));
    }

    #[test]
    fn limit_redirects_and_distinguish_http_errors() {
        assert!(matches!(response(200, 6), Ok(false)));
        assert!(matches!(response(308, 5), Ok(true)));
        assert!(response(301, 6).is_err());
        assert!(matches!(response(403, 0), Err(Error::Blocked)));
        assert!(matches!(response(404, 0), Err(Error::Missing)));
        assert!(matches!(response(408, 0), Err(Error::Timeout)));
        assert!(matches!(response(206, 0), Err(Error::Incomplete)));
    }

    #[test]
    fn use_only_unambiguous_identity_bodies() {
        assert!(matches!(
            length("4294967296", "", "identity"),
            Ok(Some(4294967296))
        ));
        assert!(matches!(length("", "chunked", ""), Ok(None)));
        assert!(length("", "", "gzip").is_err());
        assert!(length("123", "chunked", "").is_err());
        assert!(length("1,2", "", "").is_err());
    }
}
