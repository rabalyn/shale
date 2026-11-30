//! Addresses that only this computer or its network can reach (SEC-050). A server name that a stranger
//! supplies (the host of a `did:web` account, the address of a picture or a link in a post or a note) must
//! not lead Shale to a service on this computer or in the local network: such a request is refused after the
//! name is resolved, and the request is pinned to the address that was checked.

use crate::sandbox::Target;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};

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

/// The address a request to `host` and `port` is pinned to and what kind it is, for a request that is not pinned by
/// [`pin`] (a server of the person's own, SEC-060): the first of the addresses `resolve` gives, so that the address that
/// is classified is the one curl connects to (`--resolve`), and never a guess from the host text. `None` when a proxy
/// takes the connection (the server's address is not the one connected to) or the name has no address.
pub fn pinned_target(host: &str, port: u16, proxied: bool, resolve: &dyn Fn(&str, u16) -> Vec<IpAddr>) -> Option<(SocketAddr, Target)> {
    if proxied {
        return None;
    }
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let ip = match bare.parse::<IpAddr>() {
        Ok(ip) => ip,
        Err(_) => *resolve(bare, port).first()?,
    };
    Some((SocketAddr::new(ip, port), classify(ip)))
}

/// [`pinned_target`] with the system's resolver.
pub fn pinned_target_system(host: &str, port: u16, proxied: bool) -> Option<(SocketAddr, Target)> {
    pinned_target(host, port, proxied, &|h, p| (h, p).to_socket_addrs().map(|a| a.map(|a| a.ip()).collect()).unwrap_or_default())
}

fn public_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || o[0] == 0 || (o[0] == 100 && (64..128).contains(&o[1])) || (o[0] == 192 && o[1] == 0 && o[2] == 0))
}

fn public_v6(a: Ipv6Addr) -> bool {
    let first = a.segments()[0];
    !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80)
}

/// The address a request to `host` (a name, `1.2.3.4` or `[::1]`) and `port` is pinned to, when every address the
/// name resolves to is public; otherwise the reason in words.
pub fn pin(host: &str, port: u16) -> Result<SocketAddr, String> {
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let addrs: Vec<SocketAddr> = match bare.parse::<IpAddr>() {
        Ok(ip) => vec![SocketAddr::new(ip, port)],
        Err(_) => (bare, port).to_socket_addrs().map_err(|_| format!("the server name {host} could not be found"))?.collect(),
    };
    if addrs.is_empty() || addrs.iter().any(|a| !is_public(a.ip())) {
        return Err(format!("{host} is an address on this computer or its network, not on the internet; Shale does not reach it from an address another person supplied"));
    }
    Ok(addrs[0])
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
        assert!(pin("localhost", 80).is_err());
        assert!(pin("127.0.0.1", 8080).is_err());
        assert!(pin("[::1]", 80).is_err());
        assert!(pin("192.168.0.10", 443).is_err());
        assert_eq!(pin("8.8.4.4", 443).unwrap(), "8.8.4.4:443".parse().unwrap());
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

    // spec: SEC-060
    #[test]
    fn sec_060_a_name_is_private_only_by_the_address_it_is_pinned_to() {
        let names = |h: &str, _p: u16| -> Vec<IpAddr> {
            match h {
                "nas.example.com" => vec!["192.168.1.20".parse().unwrap(), "8.8.8.8".parse().unwrap()],
                "looks-private.example.com" => vec!["93.184.216.34".parse().unwrap()],
                _ => vec![],
            }
        };
        // a name that resolves to a private address: private, pinned to that very address
        let (addr, kind) = pinned_target("nas.example.com", 5232, false, &names).unwrap();
        assert_eq!((addr, kind), ("192.168.1.20:5232".parse().unwrap(), Target::Private));
        // text that looks private (a host called `192.168.1.1.example.com`, `localhost`-like labels) counts as what it resolves to
        for host in ["looks-private.example.com", "192.168.1.1.example.com", "localhost.example.com"] {
            let got = pinned_target(host, 443, false, &|_, _| vec!["93.184.216.34".parse().unwrap()]).unwrap();
            assert_eq!(got.1, Target::Public, "{host}");
        }
        // an address in the URL is its own pin, also in brackets
        assert_eq!(pinned_target("10.1.2.3", 80, false, &names).unwrap().1, Target::Private);
        assert_eq!(pinned_target("[::1]", 80, false, &names).unwrap().1, Target::Loopback);
        assert_eq!(pinned_target("[fd00::5]", 443, false, &names).unwrap().0, "[fd00::5]:443".parse().unwrap());
        // a name with no address, and a run behind a proxy (the connection goes to the proxy): nothing to classify
        assert!(pinned_target("unknown.example.com", 443, false, &names).is_none());
        assert!(pinned_target("10.1.2.3", 80, true, &names).is_none());
    }
}
