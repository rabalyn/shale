//! Addresses that only this computer or its network can reach (SEC-050). A server name that a stranger
//! supplies (the host of a `did:web` account, the address of a picture or a link in a post or a note) must
//! not lead Shale to a service on this computer or in the local network: such a request is refused after the
//! name is resolved, and the request is pinned to the address that was checked.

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
}
