//! Which resolved addresses the proxy may connect to: public unicast only.
//!
//! The proxy resolves allowlisted names itself and connects to the address it
//! checked, so a DNS answer pointing at the LAN, the Docker network, loopback or
//! a cloud metadata endpoint can never be reached through it.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// `None` if the address is public, else why it is refused.
pub fn refused(ip: IpAddr) -> Option<&'static str> {
    match ip {
        IpAddr::V4(v4) => refused_v4(v4),
        IpAddr::V6(v6) => refused_v6(v6),
    }
}

fn refused_v4(ip: Ipv4Addr) -> Option<&'static str> {
    let o = ip.octets();
    let reason = match o {
        [0, ..] => "unspecified/this-network",
        [127, ..] => "loopback",
        [10, ..] => "private",
        [172, b, ..] if (16..=31).contains(&b) => "private",
        [192, 168, ..] => "private",
        [169, 254, ..] => "link-local/metadata",
        [100, b, ..] if (64..=127).contains(&b) => "shared/cgnat",
        [192, 0, 0, _] => "ietf-reserved",
        [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _] => "documentation",
        [198, b, ..] if b == 18 || b == 19 => "benchmarking",
        [a, ..] if (224..=239).contains(&a) => "multicast",
        [a, ..] if a >= 240 => "reserved/broadcast",
        _ => return None,
    };
    Some(reason)
}

fn refused_v6(ip: Ipv6Addr) -> Option<&'static str> {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return refused_v4(v4);
    }
    let s = ip.segments();
    if ip.is_unspecified() {
        return Some("unspecified/this-network");
    }
    if ip.is_loopback() {
        return Some("loopback");
    }
    // Only global unicast (2000::/3) is ever public.
    if s[0] & 0xe000 != 0x2000 {
        return Some(match s[0] {
            x if x & 0xfe00 == 0xfc00 => "private", // fc00::/7 ULA (incl. fd00:ec2::254 metadata)
            x if x & 0xffc0 == 0xfe80 => "link-local/metadata",
            x if x & 0xff00 == 0xff00 => "multicast",
            _ => "reserved",
        });
    }
    match s[0] {
        // 6to4 relays can forward to any embedded IPv4 address: never needed here.
        0x2002 => Some("6to4"),
        // 2001::/23 IETF protocol assignments (Teredo, ORCHID, ...) and 2001:db8::/32 documentation.
        0x2001 if s[1] < 0x0200 => Some("ietf-reserved"),
        0x2001 if s[1] == 0x0db8 => Some("documentation"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn public_allowed() {
        for a in ["1.1.1.1", "8.8.8.8", "104.16.0.1", "2606:4700::1111", "2a00:1450:4001::1", "::ffff:1.1.1.1"] {
            assert_eq!(refused(ip(a)), None, "{a}");
        }
    }

    #[test]
    fn internal_refused() {
        let cgnat = IpAddr::V4(Ipv4Addr::new(100, 64, 1, 2));
        assert!(refused(cgnat).is_some());
        for a in [
            "0.0.0.0",
            "127.0.0.1",
            "127.1.2.3",
            "10.0.0.5",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.1",
            "169.254.169.254",
            "192.0.0.170",
            "192.0.2.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:10.1.2.3",
            "::ffff:169.254.169.254",
            "fd00:ec2::254",
            "fc00::1",
            "fe80::1",
            "ff02::1",
            "2001:db8::1",
            "2001::1",
            "2002:0a00:0001::1",
            "64:ff9b::a00:1",
            "::a00:1",
        ] {
            assert!(refused(ip(a)).is_some(), "{a}");
        }
        assert_eq!(refused(ip("172.32.0.1")), None);
        assert_eq!(refused(ip("100.128.0.1")), None);
    }
}
