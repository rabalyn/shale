//! Addresses that only this computer or its network can reach (SEC-050). A server name that a stranger
//! supplies (the host of a `did:web` account, the address of a picture or a link in a post or a note) must
//! not lead Shale to a service on this computer or in the local network: such a request is refused after the
//! name is resolved, and the request is pinned to the address that was checked.

use crate::sandbox::Target;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

/// Whether `ip` is an address on the public internet: not this computer, not a private, link-local, shared
/// (carrier-grade NAT), multicast or unspecified one. An IPv4 address inside an IPv6 one counts as the IPv4 one.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => match a.to_ipv4_mapped() {
            Some(v4) => public_v4(v4),
            None => public_v6(a),
        },
    }
}

/// What kind of address `ip` is (SEC-060): [`Target::Loopback`] for this computer (also an IPv4 loopback inside an
/// IPv6 address, and the unspecified address, which connects to this computer), [`Target::Public`] for [`is_public`]
/// addresses and [`Target::Private`] for every other (private, shared, link-local, unique local, multicast).
pub fn classify(ip: IpAddr) -> Target {
    let ip = match ip {
        IpAddr::V6(a) => a.to_ipv4_mapped().map_or(IpAddr::V6(a), IpAddr::V4),
        v4 => v4,
    };
    if ip.is_loopback() || ip.is_unspecified() {
        Target::Loopback
    } else if is_public(ip) {
        Target::Public
    } else {
        Target::Private
    }
}

/// How internal a kind of address is: the public internet 0, the local network 1, this computer 2. A redirect may go to
/// a kind of the same rank or a lower one than the first request, never to a higher one (SEC-066).
pub fn rank(kind: Target) -> u8 {
    match kind {
        Target::Public => 0,
        Target::Private => 1,
        Target::Loopback => 2,
    }
}

/// The kind of a set of addresses: the most internal of them (the sandbox must allow every address curl may try).
/// [`Target::Public`] for an empty set.
pub fn most_internal(ips: &[IpAddr]) -> Target {
    ips.iter().map(|ip| classify(*ip)).max_by_key(|k| rank(*k)).unwrap_or(Target::Public)
}

/// The addresses of `host` (a name, `1.2.3.4` or `[::1]`) as `resolve` gives them, each once and in order; an address
/// in the text is its own only address. Empty when the name has none.
pub fn addresses(host: &str, port: u16, resolve: &dyn Fn(&str, u16) -> Vec<IpAddr>) -> Vec<IpAddr> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return vec![ip];
    }
    let mut out: Vec<IpAddr> = Vec::new();
    for ip in resolve(bare, port) {
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

/// The system's resolver, for [`addresses`].
pub fn system_resolve(host: &str, port: u16) -> Vec<IpAddr> {
    (host, port).to_socket_addrs().map(|a| a.map(|a| a.ip()).collect()).unwrap_or_default()
}

fn public_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || o[0] == 0 || (o[0] == 100 && (64..128).contains(&o[1])) || (o[0] == 192 && o[1] == 0 && o[2] == 0))
}

fn public_v6(a: Ipv6Addr) -> bool {
    let first = a.segments()[0];
    !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80)
}

/// The addresses a request to `host` and `port` is pinned to when the server is not the person's own (SEC-050): every
/// address the name resolves to must be public, and curl may try all of them; otherwise the reason in words.
pub fn pin_public(host: &str, port: u16, resolve: &dyn Fn(&str, u16) -> Vec<IpAddr>) -> Result<Vec<IpAddr>, String> {
    let addrs = addresses(host, port, resolve);
    if addrs.is_empty() {
        return Err(format!("the server name {host} could not be found"));
    }
    if addrs.iter().any(|a| !is_public(*a)) {
        return Err(format!("{host} is an address on this computer or its network, not on the internet; Shale does not reach it from an address another person supplied"));
    }
    Ok(addrs)
}

#[cfg(test)]
thread_local! {
    /// Tests talk to pretend servers on this computer: the guard is off in a test unless it turns it on.
    pub static ENFORCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether requests for public servers are checked; always outside tests.
pub fn enforced() -> bool {
    #[cfg(test)]
    return ENFORCE.with(|e| e.get());
    #[cfg(not(test))]
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-050
    #[test]
    fn only_addresses_of_the_public_internet_pass() {
        for ok in ["8.8.8.8", "93.184.216.34", "2606:4700:4700::1111"] {
            assert!(is_public(ok.parse().unwrap()), "{ok}");
        }
        for no in [
            "127.0.0.1",
            "127.8.8.8",
            "10.0.0.1",
            "172.16.5.5",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "fd12::1",
            "::ffff:127.0.0.1",
            "::ffff:10.1.1.1",
            "ff02::1",
        ] {
            assert!(!is_public(no.parse().unwrap()), "{no}");
        }
    }

    // spec: SEC-050
    #[test]
    fn a_name_is_pinned_only_when_what_it_resolves_to_is_public() {
        let none = |_: &str, _: u16| -> Vec<IpAddr> { vec![] };
        assert!(pin_public("127.0.0.1", 8080, &none).is_err());
        assert!(pin_public("[::1]", 80, &none).is_err());
        assert!(pin_public("192.168.0.10", 443, &none).is_err());
        assert_eq!(pin_public("8.8.4.4", 443, &none).unwrap(), vec!["8.8.4.4".parse::<IpAddr>().unwrap()]);
        assert!(pin_public("gone.example", 443, &none).unwrap_err().contains("could not be found"));
        let names = |h: &str, _: u16| -> Vec<IpAddr> {
            match h {
                "localhost" => vec!["127.0.0.1".parse().unwrap()],
                "mixed.example" => vec!["8.8.8.8".parse().unwrap(), "10.0.0.1".parse().unwrap()],
                "two.example" => vec!["8.8.8.8".parse().unwrap(), "2606:4700:4700::1111".parse().unwrap(), "8.8.8.8".parse().unwrap()],
                _ => vec![],
            }
        };
        assert!(pin_public("localhost", 80, &names).is_err());
        assert!(pin_public("mixed.example", 443, &names).is_err(), "one internal address makes the name internal");
        assert_eq!(pin_public("two.example", 443, &names).unwrap().len(), 2, "every public address, each once");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_an_address_is_public_private_or_loopback() {
        let kind = |a: &str| classify(a.parse().unwrap());
        for public in ["8.8.8.8", "93.184.216.34", "2606:4700:4700::1111", "::ffff:8.8.8.8"] {
            assert_eq!(kind(public), Target::Public, "{public}");
        }
        for private in ["10.0.0.1", "172.16.5.5", "192.168.1.1", "169.254.1.1", "100.64.0.1", "fe80::1", "fc00::1", "fd12::1", "::ffff:10.1.1.1", "224.0.0.1"] {
            assert_eq!(kind(private), Target::Private, "{private}");
        }
        for loopback in ["127.0.0.1", "127.8.8.8", "::1", "0.0.0.0", "::", "::ffff:127.0.0.1"] {
            assert_eq!(kind(loopback), Target::Loopback, "{loopback}");
        }
    }

    // spec: SEC-060, SEC-066
    #[test]
    fn sec_060_a_name_is_as_internal_as_the_most_internal_address_it_resolves_to() {
        let names = |h: &str, _p: u16| -> Vec<IpAddr> {
            match h {
                "nas.example.com" => vec!["8.8.8.8".parse().unwrap(), "192.168.1.20".parse().unwrap()],
                "looks-private.example.com" => vec!["93.184.216.34".parse().unwrap()],
                _ => vec![],
            }
        };
        let ips = addresses("nas.example.com", 5232, &names);
        assert_eq!(ips.len(), 2);
        assert_eq!(most_internal(&ips), Target::Private);
        // text that looks private counts as what it resolves to
        for host in ["looks-private.example.com", "192.168.1.1.example.com", "localhost.example.com"] {
            let got = addresses(host, 443, &|_, _| vec!["93.184.216.34".parse().unwrap()]);
            assert_eq!(most_internal(&got), Target::Public, "{host}");
        }
        // an address in the URL is its own, also in brackets
        assert_eq!(most_internal(&addresses("10.1.2.3", 80, &names)), Target::Private);
        assert_eq!(most_internal(&addresses("[::1]", 80, &names)), Target::Loopback);
        assert_eq!(addresses("[fd00::5]", 443, &names), vec!["fd00::5".parse::<IpAddr>().unwrap()]);
        // a name with no address
        assert!(addresses("unknown.example.com", 443, &names).is_empty());
        assert_eq!(most_internal(&[]), Target::Public);
        assert!(rank(Target::Public) < rank(Target::Private) && rank(Target::Private) < rank(Target::Loopback));
    }
}
