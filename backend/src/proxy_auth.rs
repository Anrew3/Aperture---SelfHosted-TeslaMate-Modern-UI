//! Identity from a trusted reverse proxy (`pangolin` / `proxy_header` modes).
//!
//! The proxy (Pangolin's Badger, or any SSO proxy) authenticates the user and
//! forwards the identity in a request header. A header alone can be spoofed by
//! anything that can reach Aperture's port, so it is trusted only when:
//!
//! 1. the **socket peer** (never `X-Forwarded-For`) is inside
//!    `APERTURE_TRUSTED_PROXIES`, if that list is set, **and**
//! 2. the shared-secret header matches `APERTURE_PROXY_SECRET` (compared in
//!    constant time), if a secret is set.
//!
//! At least one of the two is required (enforced in [`crate::config`]).

use std::{fmt, net::IpAddr, str::FromStr};

use axum::http::{HeaderMap, HeaderName};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::error::AppError;

/// Pangolin's forwarded identity headers, in order of preference
/// (<https://docs.pangolin.net/manage/access-control/forwarded-headers>).
pub const PANGOLIN_USER_HEADERS: &[&str] = &["remote-email", "remote-user"];
pub const DEFAULT_SECRET_HEADER: &str = "x-aperture-proxy-secret";
/// Minimum length of `APERTURE_PROXY_SECRET`.
pub const MIN_SECRET_LEN: usize = 32;

/// An IPv4 or IPv6 network in CIDR notation (a bare address is a /32 or /128).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    addr: IpAddr,
    prefix: u8,
}

impl fmt::Debug for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.prefix)
    }
}

impl FromStr for Cidr {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let s = s.trim();
        let (a, p) = match s.split_once('/') {
            Some((a, p)) => (a, Some(p)),
            None => (s, None),
        };
        let addr: IpAddr = a.parse().map_err(|_| format!("{s:?} is not an IP address or CIDR"))?;
        let addr = addr.to_canonical();
        let max = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = match p {
            None => max,
            Some(p) => match p.parse::<u8>() {
                Ok(n) if n <= max => n,
                _ => return Err(format!("{s:?} has an invalid prefix length")),
            },
        };
        Ok(Cidr { addr, prefix })
    }
}

impl Cidr {
    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        // Docker dual-stack sockets report IPv4 peers as ::ffff:a.b.c.d.
        match (self.addr, ip.to_canonical()) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                let mask = if self.prefix == 0 { 0 } else { u32::MAX << (32 - self.prefix) };
                u32::from(net) & mask == u32::from(ip) & mask
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                let mask = if self.prefix == 0 { 0 } else { u128::MAX << (128 - self.prefix) };
                u128::from(net) & mask == u128::from(ip) & mask
            }
            _ => false,
        }
    }
}

pub fn parse_cidr_list(s: &str) -> Result<Vec<Cidr>, String> {
    s.split(',').map(str::trim).filter(|v| !v.is_empty()).map(Cidr::from_str).collect()
}

pub fn ip_trusted(list: &[Cidr], ip: IpAddr) -> bool {
    list.iter().any(|c| c.contains(ip))
}

#[derive(Clone)]
pub struct ProxyAuthConfig {
    /// Empty = any peer (only allowed together with a secret).
    pub trusted: Vec<Cidr>,
    pub secret_header: HeaderName,
    pub secret: Option<secrecy::SecretSlice<u8>>,
    /// Identity headers, first non-empty wins.
    pub user_headers: Vec<HeaderName>,
}

impl fmt::Debug for ProxyAuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProxyAuthConfig")
            .field("trusted", &self.trusted)
            .field("secret_header", &self.secret_header)
            .field("secret", &self.secret.as_ref().map(|_| "<redacted>"))
            .field("user_headers", &self.user_headers)
            .finish()
    }
}

/// Constant-time comparison (hashing first so the length is not leaked either).
pub fn secret_matches(expected: &[u8], given: &[u8]) -> bool {
    let a = Sha256::digest(expected);
    let b = Sha256::digest(given);
    bool::from(a.as_slice().ct_eq(b.as_slice()))
}

/// Who the proxy says the user is. `peer` is the TCP socket peer address;
/// `None` (no connect info) is treated as untrusted.
pub fn authenticate(cfg: &ProxyAuthConfig, headers: &HeaderMap, peer: Option<IpAddr>) -> Result<String, AppError> {
    if !cfg.trusted.is_empty() {
        let trusted = peer.is_some_and(|ip| ip_trusted(&cfg.trusted, ip));
        if !trusted {
            tracing::warn!(peer = ?peer, "identity header from an untrusted peer rejected");
            return Err(AppError::unauthorized("request did not come through the trusted proxy"));
        }
    }
    if let Some(secret) = &cfg.secret {
        let given = headers.get(&cfg.secret_header).map(|v| v.as_bytes()).unwrap_or_default();
        if !secret_matches(secrecy::ExposeSecret::expose_secret(secret), given) {
            tracing::warn!(peer = ?peer, "proxy shared secret missing or wrong");
            return Err(AppError::unauthorized("request did not come through the trusted proxy"));
        }
    }
    cfg.user_headers
        .iter()
        .find_map(|h| {
            headers
                .get(h)
                .and_then(|v| v.to_str().ok())
                .map(str::trim)
                .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("null"))
        })
        .map(str::to_string)
        .ok_or_else(|| AppError::unauthorized("the proxy did not send a user identity"))
}

/// Best-effort client address for logs: the socket peer, or, only when the
/// peer is a trusted proxy, the right-most untrusted `X-Forwarded-For` hop.
pub fn client_ip(trusted: &[Cidr], headers: &HeaderMap, peer: Option<IpAddr>) -> Option<IpAddr> {
    let peer = peer?;
    if !ip_trusted(trusted, peer) {
        return Some(peer);
    }
    let hops: Vec<IpAddr> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|v| v.trim().parse::<IpAddr>().ok())
        .collect();
    hops.into_iter().rev().find(|ip| !ip_trusted(trusted, *ip)).or(Some(peer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn cidr_parsing_and_matching() {
        let l = parse_cidr_list("172.20.0.0/24, 10.1.2.3 ,fd00::/8").unwrap();
        assert_eq!(l.len(), 3);
        assert!(ip_trusted(&l, ip("172.20.0.7")));
        assert!(!ip_trusted(&l, ip("172.20.1.7")));
        assert!(ip_trusted(&l, ip("10.1.2.3")));
        assert!(!ip_trusted(&l, ip("10.1.2.4")));
        assert!(ip_trusted(&l, ip("fd12::1")));
        assert!(!ip_trusted(&l, ip("fe80::1")));
        // IPv4-mapped IPv6 peers match IPv4 networks.
        assert!(ip_trusted(&l, ip("::ffff:172.20.0.9")));
        assert!(Cidr::from_str("0.0.0.0/0").unwrap().contains(ip("8.8.8.8")));
        for bad in ["172.20.0.0/33", "fd00::/129", "nope", "1.2.3.4/x", "1.2.3/24"] {
            assert!(Cidr::from_str(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn secret_compare() {
        assert!(secret_matches(b"abc", b"abc"));
        assert!(!secret_matches(b"abc", b"abd"));
        assert!(!secret_matches(b"abc", b""));
        assert!(!secret_matches(b"abc", b"abcd"));
    }

    fn cfg(trusted: &str, secret: Option<&str>) -> ProxyAuthConfig {
        ProxyAuthConfig {
            trusted: parse_cidr_list(trusted).unwrap(),
            secret_header: HeaderName::from_static(DEFAULT_SECRET_HEADER),
            secret: secret.map(|s| s.as_bytes().to_vec().into()),
            user_headers: PANGOLIN_USER_HEADERS.iter().map(|h| HeaderName::from_static(h)).collect(),
        }
    }

    fn h(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        m
    }

    #[test]
    fn trusted_peer_and_secret() {
        let c = cfg("172.20.0.0/24", Some("s3cret"));
        let ok = h(&[("remote-email", "you@example.com"), ("x-aperture-proxy-secret", "s3cret")]);
        assert_eq!(authenticate(&c, &ok, Some(ip("172.20.0.2"))).unwrap(), "you@example.com");
        // Untrusted peer, even with the right headers.
        assert!(authenticate(&c, &ok, Some(ip("192.0.2.1"))).is_err());
        // No connect info → untrusted.
        assert!(authenticate(&c, &ok, None).is_err());
        // Wrong or missing secret.
        let wrong = h(&[("remote-email", "you@example.com"), ("x-aperture-proxy-secret", "nope")]);
        assert!(authenticate(&c, &wrong, Some(ip("172.20.0.2"))).is_err());
        let missing = h(&[("remote-email", "you@example.com")]);
        assert!(authenticate(&c, &missing, Some(ip("172.20.0.2"))).is_err());
    }

    #[test]
    fn header_fallback_and_missing_identity() {
        let c = cfg("10.0.0.0/8", None);
        let peer = Some(ip("10.0.0.2"));
        assert_eq!(authenticate(&c, &h(&[("remote-user", "demo")]), peer).unwrap(), "demo");
        assert_eq!(
            authenticate(&c, &h(&[("remote-email", "null"), ("remote-user", "demo")]), peer).unwrap(),
            "demo"
        );
        assert!(authenticate(&c, &h(&[]), peer).is_err());
        assert!(authenticate(&c, &h(&[("remote-email", "  ")]), peer).is_err());
    }

    #[test]
    fn secret_only_accepts_any_peer() {
        let c = cfg("", Some("s3cret"));
        let ok = h(&[("remote-user", "demo"), ("x-aperture-proxy-secret", "s3cret")]);
        assert!(authenticate(&c, &ok, Some(ip("203.0.113.9"))).is_ok());
    }

    #[test]
    fn forwarded_for_only_from_trusted_peers() {
        let t = parse_cidr_list("172.20.0.0/24").unwrap();
        let xff = h(&[("x-forwarded-for", "198.51.100.7, 172.20.0.3")]);
        assert_eq!(client_ip(&t, &xff, Some(ip("172.20.0.2"))), Some(ip("198.51.100.7")));
        // Untrusted peer: XFF ignored.
        assert_eq!(client_ip(&t, &xff, Some(ip("192.0.2.5"))), Some(ip("192.0.2.5")));
        assert_eq!(client_ip(&t, &h(&[]), Some(ip("172.20.0.2"))), Some(ip("172.20.0.2")));
    }
}
