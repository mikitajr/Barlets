//! One explicit HTTP proxy for downloads, separate from the OS configuration.

use super::{Error, net};
use std::net::IpAddr;

const PREFIX: &str = "http://";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy(String);

impl Proxy {
    /// One host and a mandatory decimal port. WinHTTP treats punctuation and
    /// spaces as proxy-list syntax, so never pass on the raw settings text.
    pub fn parse(input: &str) -> Result<Self, Error> {
        if input.len() > 1024 || input.chars().any(char::is_control) {
            return Err(Error::Invalid);
        }
        let endpoint = match input.trim().split_once("://") {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
            Some(_) => return Err(Error::Invalid),
            None => input.trim(),
        };
        if endpoint.contains(['@', '%']) {
            return Err(Error::Unsafe);
        }
        let (host, port) = endpoint.rsplit_once(':').ok_or(Error::Invalid)?;
        let host = net::host_syntax(host)?;
        if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>()
            && (ip.is_unspecified()
                || ip.is_multicast()
                || matches!(ip, IpAddr::V4(v) if v.is_broadcast()))
        {
            return Err(Error::Unsafe);
        }
        let port = net::parse_port(port)?;
        Ok(Self(format!("{PREFIX}{host}:{port}")))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub(super) fn authority(&self) -> &str {
        &self.0[PREFIX.len()..]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_http_proxy_with_explicit_port() {
        for (input, expected) in [
            (" 127.0.0.1:8080 ", "http://127.0.0.1:8080"),
            ("HTTP://LocalHost:080", "http://localhost:80"),
            ("192.168.10.8:3128", "http://192.168.10.8:3128"),
            ("proxy:65535", "http://proxy:65535"),
            (
                "HTTP://PrOxy.Example.Org.:443",
                "http://proxy.example.org:443",
            ),
            ("bücher.de:8000", "http://xn--bcher-kva.de:8000"),
            ("[::1]:3128", "http://[::1]:3128"),
            ("http://[2001:DB8::0001]:123", "http://[2001:db8::1]:123"),
        ] {
            let proxy = Proxy::parse(input).unwrap();
            assert_eq!(proxy.as_str(), expected);
            assert_eq!(Proxy::parse(proxy.as_str()), Ok(proxy));
        }
    }

    #[test]
    fn no_credentials_paths_proxy_lists_or_ambiguous_endpoints() {
        for input in [
            "",
            "127.0.0.1",
            "http://proxy",
            "http://:80",
            "server:",
            "server:0",
            "server:65536",
            "server:+80",
            "server: 80",
            "server:0x50",
            "127.1:80",
            "0x7f000001:8080",
            "0177.0.0.1:80",
            "::1:8080",
            "[::1]",
            "[::]:80",
            "[fe80::1%12]:8080",
            "0.0.0.0:80",
            "http://user:pass@proxy:80",
            "user@proxy:80",
            "proxy%40example.org:8080",
            "proxy:80/",
            "server:80\\share",
            "http://proxy:8080/proxy.pac",
            "http://proxy:80?x=1",
            "proxy:80#foo",
            "proxy:80 proxy:81",
            "proxy:80;proxy:81",
            "http=proxy:80",
            "https://proxy:3128",
            "socks5://proxy:1080",
            "file:///proxy:80",
            "a\0proxy:80",
            "proxy:80\r\n",
            "a..b:80",
            "*.foo:80",
            "<local>:8080",
        ] {
            assert!(
                matches!(Proxy::parse(input), Err(Error::Invalid | Error::Unsafe)),
                "{input:?}"
            );
        }
    }
}
