//! Addresses that only this computer or its network can reach (SEC-050). A server name that a stranger
//! supplies (the host of a `did:web` account, the address of a picture or a link in a post or a note) must
//! not lead Shale to a service on this computer or in the local network: such a request is refused after the
//! name is resolved, and the request is pinned to the address that was checked.

use crate::sandbox::Target;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

/// Whether `ip` is an address on the public internet: not this computer, not a private, link-local, shared
/// (carrier-grade NAT), multicast or unspecified one, and not one that [`classify`] refuses. An IPv4 address inside an
/// IPv6 one counts as the IPv4 one.
pub fn is_public(ip: IpAddr) -> bool {
    matches!(classify(ip), Ok(Target::Public))
}

/// What kind of address `ip` is (SEC-060, SEC-073): [`Target::Loopback`] for this computer (also an IPv4 loopback inside
/// an IPv6 address), [`Target::Public`] for [`is_public`] addresses and [`Target::Private`] for every other (private,
/// shared, link-local, unique local). An IPv4 address inside an IPv6 one (IPv4-mapped, IPv4-compatible, NAT64
/// `64:ff9b::/96`, 6to4 `2002::/16`) is classified by the IPv4 address. No kind fits, and the reason in words comes back
/// instead, for `0.0.0.0` and the rest of `0.0.0.0/8`, `::`, multicast (IPv4 and IPv6), the local-use NAT64 prefix
/// `64:ff9b:1::/48` and Teredo `2001::/32`: such an address never passes as public nor as an internal one that an own
/// server may use.
pub fn classify(ip: IpAddr) -> Result<Target, String> {
    let inner = unwrap_address(ip).map_err(|why| format!("{ip} is not an address Shale connects to ({why})"))?;
    let public = match inner {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    };
    Ok(if inner.is_loopback() {
        Target::Loopback
    } else if public {
        Target::Public
    } else {
        Target::Private
    })
}

/// The address that decides the class of `ip`: the IPv4 address inside a translated IPv6 one, else `ip`; the reason
/// when the address is one that is refused.
fn unwrap_address(ip: IpAddr) -> Result<IpAddr, &'static str> {
    let v4 = match ip {
        IpAddr::V4(a) => a,
        IpAddr::V6(a) => match embedded_v4(a)? {
            Some(v4) => v4,
            None if a.is_unspecified() => return Err("the unspecified address"),
            None if a.is_multicast() => return Err("a multicast address"),
            None => return Ok(ip),
        },
    };
    if v4.is_multicast() {
        Err("a multicast address")
    } else if v4.octets()[0] == 0 {
        Err("this network, 0.0.0.0/8")
    } else {
        Ok(IpAddr::V4(v4))
    }
}

/// The IPv4 address that an IPv6 address carries (IPv4-mapped, IPv4-compatible, NAT64, 6to4); none for an ordinary one;
/// the reason for the prefixes that are refused (local-use NAT64, Teredo).
fn embedded_v4(a: Ipv6Addr) -> Result<Option<Ipv4Addr>, &'static str> {
    let s = a.segments();
    let tail = v4_of(s[6], s[7]);
    Ok(match s {
        _ if a.is_unspecified() || a.is_loopback() => None,
        [0, 0, 0, 0, 0, 0xffff, ..] | [0, 0, 0, 0, 0, 0, ..] | [0x64, 0xff9b, 0, 0, 0, 0, ..] => Some(tail),
        [0x64, 0xff9b, 1, ..] => return Err("the local-use NAT64 prefix"),
        [0x2002, ..] => Some(v4_of(s[1], s[2])),
        [0x2001, 0, ..] => return Err("a Teredo address"),
        _ => None,
    })
}

fn v4_of(high: u16, low: u16) -> Ipv4Addr {
    let [a, b] = high.to_be_bytes();
    let [c, d] = low.to_be_bytes();
    Ipv4Addr::new(a, b, c, d)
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
/// [`Target::Public`] for an empty set. One address that [`classify`] refuses refuses the whole set.
pub fn most_internal(ips: &[IpAddr]) -> Result<Target, String> {
    let mut most = Target::Public;
    for ip in ips {
        let kind = classify(*ip)?;
        if rank(kind) > rank(most) {
            most = kind;
        }
    }
    Ok(most)
}

/// The addresses of `host` (a name, `1.2.3.4` or `[::1]`) as `resolve` gives them, each once and in order; an address
/// in the text is its own only address. Empty when the name has none. **Unchecked**: nothing refuses an address here,
/// use [`own_addresses`] or [`pin_public`] to connect.
pub fn addresses(host: &str, port: u16, resolve: &dyn Fn(&str, u16) -> Vec<IpAddr>) -> Vec<IpAddr> {
    let bare = bare_host(host);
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

fn bare_host(host: &str) -> &str {
    host.trim_start_matches('[').trim_end_matches(']')
}

/// Whether `host` is text that a resolver may read as an IPv4 address although it is not one in dotted decimal: its last
/// label is only digits or `0x` and hex digits (`2130706433`, `0x7f.1`, `127.1`, `0177.0.0.1`, `1.2.3.04`). A name never
/// ends so, and the text is refused, never interpreted (SEC-073). Dotted decimal without leading zeros is not
/// asked here: it parses as an address first.
pub fn number_like(host: &str) -> bool {
    let last = host.strip_suffix('.').unwrap_or(host).rsplit('.').next().unwrap_or("");
    let hex = last.strip_prefix("0x").or_else(|| last.strip_prefix("0X"));
    last.chars().all(|c| c.is_ascii_digit()) || hex.is_some_and(|r| r.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The host text must be an address in its canonical form or a name (SEC-073): no zone id (`fe80::1%eth0`), no
/// number-like text and no broken address, else the reason; the resolver never sees such text.
fn check_text(host: &str) -> Result<(), String> {
    let bare = bare_host(host);
    if bare.contains('%') {
        return Err(format!("{host} has a zone id; Shale does not connect to an address with one"));
    }
    if bare.parse::<IpAddr>().is_ok() {
        return Ok(());
    }
    if bare.contains(':') || number_like(bare) {
        return Err(format!("{host} is not a server name or an address in its usual form"));
    }
    Ok(())
}

/// The addresses of a server that may be on this computer or its network (the account's own, SEC-060), resolved once;
/// empty when the name has none. A host text that is no name or address ([`check_text`]) and any address that
/// [`classify`] refuses (multicast, `0.0.0.0`, Teredo, …) refuse the whole host: no answer is dropped, so the
/// connection goes only to checked addresses (SEC-073).
pub fn own_addresses(host: &str, port: u16, resolve: &dyn Fn(&str, u16) -> Vec<IpAddr>) -> Result<Vec<IpAddr>, String> {
    check_text(host)?;
    let addrs = addresses(host, port, resolve);
    for ip in &addrs {
        classify(*ip).map_err(|e| format!("{host}: {e}"))?;
    }
    Ok(addrs)
}

/// The system's resolver, for [`addresses`].
pub fn system_resolve(host: &str, port: u16) -> Vec<IpAddr> {
    (host, port).to_socket_addrs().map(|a| a.map(|a| a.ip()).collect()).unwrap_or_default()
}

/// The ranges for documentation (RFC 5737) are not refused: the UI test network has one of them, `198.51.100.0/24`
/// (`tests/ui-env/ui-env.sh`, DEV-084), so that the pictures of posts load in the recordings. Who refuses them here must
/// give that network another way, or the pictures disappear from the clips.
fn public_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast() || o[0] == 0 || (o[0] == 100 && (64..128).contains(&o[1])) || (o[0] == 192 && o[1] == 0 && o[2] == 0))
}

fn public_v6(a: Ipv6Addr) -> bool {
    let first = a.segments()[0];
    !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80)
}

/// The addresses a request to `host` and `port` is pinned to when the server is not the person's own (SEC-050): every
/// address the name resolves to must be public, and curl may try all of them; one that is internal or refused
/// ([`classify`]) refuses the host (SEC-073); otherwise the reason in words.
pub fn pin_public(host: &str, port: u16, resolve: &dyn Fn(&str, u16) -> Vec<IpAddr>) -> Result<Vec<IpAddr>, String> {
    check_text(host)?;
    let addrs = addresses(host, port, resolve);
    if addrs.is_empty() {
        return Err(format!("the server name {host} could not be found"));
    }
    for ip in &addrs {
        classify(*ip).map_err(|e| format!("{host}: {e}"))?;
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

    // spec: DEV-084
    #[test]
    fn dev_084_the_range_of_the_ui_test_network_counts_as_public() {
        assert!(include_str!("../tests/ui-env/ui-env.sh").contains("SUBNET=\"198.51.100.0/24\""), "the network has another range: change the addresses here too");
        for a in ["198.51.100.1", "198.51.100.254"] {
            assert!(is_public(a.parse().unwrap()), "{a}: the pictures of posts would not load in the UI test network and the recordings");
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
        let kind = |a: &str| classify(a.parse().unwrap()).unwrap();
        for public in ["8.8.8.8", "93.184.216.34", "2606:4700:4700::1111", "::ffff:8.8.8.8"] {
            assert_eq!(kind(public), Target::Public, "{public}");
        }
        for private in ["10.0.0.1", "172.16.5.5", "192.168.1.1", "169.254.1.1", "100.64.0.1", "fe80::1", "fc00::1", "fd12::1", "::ffff:10.1.1.1"] {
            assert_eq!(kind(private), Target::Private, "{private}");
        }
        for loopback in ["127.0.0.1", "127.8.8.8", "::1", "::ffff:127.0.0.1"] {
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
        assert_eq!(most_internal(&ips).unwrap(), Target::Private);
        // text that looks private counts as what it resolves to
        for host in ["looks-private.example.com", "192.168.1.1.example.com", "localhost.example.com"] {
            let got = addresses(host, 443, &|_, _| vec!["93.184.216.34".parse().unwrap()]);
            assert_eq!(most_internal(&got).unwrap(), Target::Public, "{host}");
        }
        // an address in the URL is its own, also in brackets
        assert_eq!(most_internal(&addresses("10.1.2.3", 80, &names)).unwrap(), Target::Private);
        assert_eq!(most_internal(&addresses("[::1]", 80, &names)).unwrap(), Target::Loopback);
        assert_eq!(addresses("[fd00::5]", 443, &names), vec!["fd00::5".parse::<IpAddr>().unwrap()]);
        // a name with no address
        assert!(addresses("unknown.example.com", 443, &names).is_empty());
        assert_eq!(most_internal(&[]).unwrap(), Target::Public);
        assert!(rank(Target::Public) < rank(Target::Private) && rank(Target::Private) < rank(Target::Loopback));
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    // spec: SEC-073
    #[test]
    fn sec_073_an_ipv4_address_inside_an_ipv6_one_is_classified_by_the_ipv4_address() {
        for (text, want) in [
            ("::ffff:8.8.8.8", Target::Public),
            ("::ffff:10.1.1.1", Target::Private),
            ("::ffff:127.0.0.1", Target::Loopback),
            ("::8.8.8.8", Target::Public),
            ("::192.168.1.1", Target::Private),
            ("::127.0.0.1", Target::Loopback),
            ("64:ff9b::808:808", Target::Public),
            ("64:ff9b::a00:1", Target::Private),
            ("64:ff9b::7f00:1", Target::Loopback),
            ("2002:808:808::1", Target::Public),
            ("2002:c0a8:101::1", Target::Private),
            ("2002:7f00:1::", Target::Loopback),
        ] {
            assert_eq!(classify(ip(text)).unwrap(), want, "{text}");
            assert_eq!(is_public(ip(text)), want == Target::Public, "{text}");
        }
        assert_eq!(classify(ip("::1")).unwrap(), Target::Loopback, "::1 is not the compatible form of 0.0.0.1");
    }

    // spec: SEC-073
    #[test]
    fn sec_073_addresses_that_never_pass_are_refused_with_a_reason() {
        for text in [
            "0.0.0.0",
            "0.1.2.3",
            "::",
            "224.0.0.1",
            "239.255.255.250",
            "ff02::1",
            "ff0e::1",
            "64:ff9b:1::1",
            "64:ff9b:1:ffff::1",
            "2001::1",
            "2001:0:4136:e378:8000:63bf:3fff:fdd2",
            "::ffff:224.0.0.1",
            "::ffff:0.0.0.0",
            "64:ff9b::e000:1",
            "2002:e000:1::",
            "::0.0.0.5",
        ] {
            assert!(classify(ip(text)).is_err(), "{text}");
            assert!(!is_public(ip(text)), "{text}");
        }
        assert!(classify(ip("2001:db8::1")).is_ok(), "only 2001::/32 is Teredo");
        assert!(classify(ip("2001:4860:4860::8888")).is_ok());
        assert!(most_internal(&[ip("8.8.8.8"), ip("224.0.0.1")]).is_err(), "one refused address refuses the set");
    }

    // spec: SEC-073
    #[test]
    fn sec_073_one_refused_answer_refuses_the_whole_host_on_both_paths() {
        let answers = |h: &str, _: u16| -> Vec<IpAddr> {
            match h {
                "multi.example" => vec![ip("8.8.8.8"), ip("224.0.0.1")],
                "zero.example" => vec![ip("0.0.0.0")],
                "teredo.example" => vec![ip("2001:0:4136:e378:8000:63bf:3fff:fdd2"), ip("8.8.4.4")],
                "lan.example" => vec![ip("192.168.1.5"), ip("8.8.8.8")],
                "fine.example" => vec![ip("8.8.8.8"), ip("2606:4700:4700::1111")],
                _ => vec![],
            }
        };
        for host in ["multi.example", "zero.example", "teredo.example"] {
            assert!(pin_public(host, 443, &answers).unwrap_err().contains("not an address Shale connects to"), "{host}");
            assert!(own_addresses(host, 443, &answers).unwrap_err().contains("not an address Shale connects to"), "{host}: an own server is refused too");
        }
        assert!(pin_public("lan.example", 443, &answers).is_err());
        assert_eq!(own_addresses("lan.example", 443, &answers).unwrap().len(), 2, "an own server may be internal");
        assert_eq!(own_addresses("fine.example", 443, &answers).unwrap().len(), 2);
        assert!(own_addresses("gone.example", 443, &answers).unwrap().is_empty(), "no address is for the caller to word");
        for literal in ["224.0.0.1", "[ff02::1]", "0.0.0.0", "[::]", "[64:ff9b:1::1]", "[2001::1]"] {
            assert!(pin_public(literal, 443, &answers).is_err(), "{literal}");
            assert!(own_addresses(literal, 443, &answers).is_err(), "{literal}");
        }
        assert_eq!(own_addresses("127.0.0.1", 80, &answers).unwrap(), vec![ip("127.0.0.1")], "this computer is an own server's right");
    }

    // spec: SEC-073
    #[test]
    fn sec_073_text_that_looks_like_a_number_or_has_a_zone_never_reaches_the_resolver() {
        let asked = std::cell::Cell::new(0);
        let resolver = |_: &str, _: u16| -> Vec<IpAddr> {
            asked.set(asked.get() + 1);
            vec![ip("127.0.0.1")]
        };
        for host in ["2130706433", "0x7f.1", "0177.0.0.1", "127.1", "1.2.3.04", "0x7f000001", "fe80::1%eth0", "[fe80::1%eth0]", "fe80::1%25eth0", "1:2:zz"] {
            assert!(pin_public(host, 443, &resolver).is_err(), "{host}");
            assert!(own_addresses(host, 443, &resolver).is_err(), "{host}");
        }
        assert_eq!(asked.get(), 0);
        assert!(number_like("2130706433") && number_like("0x7f.1") && number_like("127.1.") && number_like("a.0X7F"));
        assert!(!number_like("example.com") && !number_like("1.example") && !number_like("a.b1"));
    }
}
