//! The servers an account may reach (EXT-042, SEC-065).

use crate::http_curl::{normalize_host, Origin};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Granted {
    /// the normalised host (`http_curl::normalize_host`); for a pattern the suffix without `*.`
    host: String,
    ports: Vec<u16>,
    /// the account's own server: the only one the host adds credentials for, and one that may be on this computer or its
    /// network (SEC-060); any other is a stranger's: only the public internet (SEC-050), and no login
    own: bool,
    /// a `*.suffix` pattern: names with at least one whole label before the suffix, never the suffix itself
    wild: bool,
    /// a stranger's host that a request with a body may go to all the same ([`Grant::data_to`]); it still gets no login
    #[serde(default)]
    data: bool,
}

/// The hosts and ports a connection may go to. A name is matched whole after it is normalised (lower case, IDNA to
/// punycode, one trailing dot removed, an address in its canonical form), a port must be one that was granted, and a
/// subdomain is never implied: only a `*.example.org` pattern (port 443 only, never the account's own server) allows
/// the names below it.
/// A grant is serialisable so that it can be handed to the broker process exactly (`broker::BrokerSpec`, SEC-072).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Grant {
    hosts: Vec<Granted>,
    /// the name of the connector or account in messages
    name: Option<String>,
    /// what the stored answers to the question about a redirect are kept under (`connector_hosts`): the server of a
    /// built-in connector, `addon/<id>/<account>` for an extension; none: no answer is stored and no question is asked
    key: Option<String>,
    /// every host: for an address that another person named, where the public-internet rule (SEC-050) is the limit
    any: bool,
    /// the path of the account's address, without a trailing slash; empty when the address is only the server
    #[serde(default)]
    base_path: String,
    /// a download may be redirected to any public `https` host at port 443 without a question ([`Grant::public_downloads`])
    #[serde(default)]
    public_downloads: bool,
    /// set: only the account's own server may be on this computer or its network; the words say what the person can do
    #[serde(default)]
    local_refusal: Option<String>,
    /// the request is for a file (an object of Git LFS), not for the API ([`Grant::file_address`])
    #[serde(default)]
    file_address: bool,
}

/// A host as the grant compares it; text that is no host (a number-like text such as `2130706433`, a zone id, a broken
/// name) has no form: an entry of it is left out and a request for it is refused (SEC-073).
fn plain(host: &str) -> Option<String> {
    normalize_host(host).ok()
}

/// Whether the normalised host is an IP literal (an address, IPv6 in brackets).
fn is_literal(host: &str) -> bool {
    host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok()
}

impl Grant {
    pub fn new() -> Grant {
        Grant::default()
    }

    /// Every host is reachable, none is the account's own: the grant of a request to an address that another person
    /// supplied (a picture of a post, a link preview). Only the public internet is reached, checked for every hop
    /// (SEC-050), and no login goes along.
    pub fn any() -> Grant {
        Grant { any: true, ..Grant::default() }
    }

    /// A `GET` without a body that is redirected to a public `https` host at port 443 is followed without a question, as a
    /// stranger's: no login, no header of the request (SEC-105, the download of an LFS object).
    pub fn public_downloads(mut self) -> Grant {
        self.public_downloads = true;
        self
    }

    pub fn follows_public_downloads(&self) -> bool {
        self.public_downloads
    }

    /// Refuse every address on this computer or its network that is not the account's own server, saying `what_to_do`
    /// (SEC-105).
    pub fn server_alone_is_local(mut self, what_to_do: &str) -> Grant {
        self.local_refusal = Some(what_to_do.to_string());
        self
    }

    pub fn local_refusal(&self) -> Option<&str> {
        self.local_refusal.as_deref()
    }

    /// The request is for a file. Under [`Grant::server_alone_is_local`] it may go to another port of the server's own
    /// machine (SEC-105); no login and no client certificate go there, as it is not the server's port.
    pub fn file_address(mut self) -> Grant {
        self.file_address = true;
        self
    }

    /// For a request of [`Grant::file_address`] to `host` under [`Grant::server_alone_is_local`]: the ports of the
    /// account's own server of exactly that name. Empty for every other request.
    pub fn server_ports_for_file(&self, host: &str) -> Vec<u16> {
        let Some(bare) = plain(host).filter(|_| self.file_address && self.local_refusal.is_some()) else { return Vec::new() };
        self.hosts.iter().filter(|g| g.own && !g.wild && g.host == bare).flat_map(|g| g.ports.iter().copied()).collect()
    }

    /// Name the connector or account (a display name for messages: "Zammad of the office").
    pub fn named(mut self, name: &str) -> Grant {
        self.name = Some(name.to_string());
        self
    }

    /// The key the person's answers about redirects of this connector are kept under (`connector_hosts`, SEC-066).
    pub fn keyed(mut self, key: &str) -> Grant {
        self.key = Some(key.to_string());
        self
    }

    /// The account's own server at these ports.
    pub fn own(mut self, host: &str, ports: &[u16]) -> Grant {
        if let Some(host) = plain(host) {
            self.hosts.push(Granted { host, ports: ports.to_vec(), own: true, wild: false, data: false });
        }
        self
    }

    /// A host the manifest names, or the person approved for redirects, at these ports: no login is added for it. A
    /// `*.example.org` pattern allows names below it at port 443 only (the ports given are ignored for it).
    pub fn extra(mut self, host: &str, ports: &[u16]) -> Grant {
        self.push_extra(host, ports);
        self
    }

    fn push_extra(&mut self, host: &str, ports: &[u16]) {
        match host.trim().strip_prefix("*.") {
            Some(suffix) => {
                // a pattern over an address (`*.10.0.0.1`) means nothing
                if let Some(suffix) = plain(suffix).filter(|s| !is_literal(s) && !s.contains(['*', ':'])) {
                    self.hosts.push(Granted { host: suffix, ports: vec![443], own: false, wild: true, data: false });
                }
            }
            None => {
                if let Some(host) = plain(host) {
                    self.hosts.push(Granted { host, ports: ports.to_vec(), own: false, wild: false, data: false });
                }
            }
        }
    }

    /// A host the account's own server names for data to be **sent** to, at these ports: unlike [`Grant::extra`] a request
    /// with a body may go there (an LFS upload to the storage a batch answer names, SEC-105). No login is added for it, and
    /// it must be a public one, as every host that is not the own server.
    pub fn data_to(mut self, host: &str, ports: &[u16]) -> Grant {
        if let Some(host) = plain(host) {
            self.hosts.push(Granted { host, ports: ports.to_vec(), own: false, wild: false, data: true });
        }
        self
    }

    /// Whether a request with a body may go to `host` and `port` although it is not the account's own server.
    pub fn takes_data(&self, host: &str, port: u16) -> bool {
        plain(host).is_some_and(|bare| self.hosts.iter().any(|g| g.data && g.ports.contains(&port) && matches_host(g, &bare)))
    }

    /// The hosts the person approved for redirects of this connector, as `host`, `host:port` (port 443 when none) or
    /// `*.example.org`; none of them is the account's own server. An entry that is no host is left out (it can never
    /// match); `Grant::entry` says why. The list is the one `connector_hosts` keeps for the connector (SEC-066).
    pub fn approved(mut self, entries: &[String]) -> Grant {
        for e in entries {
            if let Ok((host, port)) = Grant::entry(e) {
                self.push_extra(&host, &[port]);
            }
        }
        self
    }

    /// Split an approved-host entry into its host (normalised, a pattern keeps its `*.`) and port.
    pub fn entry(text: &str) -> Result<(String, u16), String> {
        let t = text.trim();
        let (wild, rest) = match t.strip_prefix("*.") {
            Some(r) => (true, r),
            None => (false, t),
        };
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') || h.ends_with(']') => (h, p.parse::<u16>().map_err(|_| format!("bad port in {text}"))?),
            _ => (rest, 443),
        };
        if wild && port != 443 {
            return Err(format!("a pattern like {text} allows port 443 only"));
        }
        let host = normalize_host(host)?;
        Ok((if wild { format!("*.{host}") } else { host }, port))
    }

    /// The account's own server, as the host and port of an address (a CalDAV calendar, a Mastodon server). The
    /// connector's name in messages is that host unless [`Grant::named`] says another.
    pub fn own_url(self, url: &str) -> Result<Grant, String> {
        let o = Origin::parse(url)?;
        Ok(self.own(&o.host, &[o.port]))
    }

    /// Keep the path of the account's address, below which the paths of `read_posts` are (EXT-442).
    pub fn below(mut self, address: &str) -> Grant {
        let rest = address.trim().split_once("://").map_or("", |(_, rest)| rest);
        let path = rest.find(['/', '?', '#']).map_or("", |at| &rest[at..]);
        self.base_path = path.trim_end_matches('/').to_string();
        self
    }

    /// The path [`Grant::below`] kept.
    pub fn base_path(&self) -> &str {
        &self.base_path
    }

    /// The connector or account in messages: its display name, else its own server, else "this connection".
    pub fn connector(&self) -> String {
        self.name.clone().or_else(|| self.hosts.iter().find(|g| g.own).map(|g| g.host.clone())).unwrap_or_else(|| "this connection".to_string())
    }

    /// The key of the stored answers about redirects, when the grant has one.
    pub fn key(&self) -> Option<&str> {
        self.key.as_deref()
    }

    /// Why a host that is not on the list is refused: for an extension its manifest does not name it, for a built-in
    /// connector it is not the server set for it and no redirect to it was approved.
    fn why_not_listed(&self) -> &'static str {
        if self.key.as_deref().is_some_and(|k| k.starts_with(crate::connector_hosts::EXTENSION_KEY_PREFIX)) {
            "it is not the account's own server and the extension's manifest does not name it"
        } else {
            "it is not the server set for it and no redirect to it was approved (Settings, Data, Servers a connection may be sent on to)"
        }
    }

    fn who(&self) -> &str {
        self.name.as_deref().unwrap_or("this account")
    }

    /// Whether a connection to `host` and `port` is allowed; the reason in words when it is not (the reason names no
    /// credential).
    pub fn check(&self, host: &str, port: u16) -> Result<(), String> {
        self.find(host, port).map(|_| ())
    }

    /// Whether a connection to `host` and `port` is allowed.
    pub fn permits(&self, host: &str, port: u16) -> bool {
        self.find(host, port).is_ok()
    }

    /// Whether `host` and `port` is the account's own server (credentials are added only there).
    pub fn is_own(&self, host: &str, port: u16) -> bool {
        self.find(host, port).is_ok_and(|g| g.is_some_and(|g| g.own))
    }

    /// The entry of the grant for the host and port (`None`: every host of an [`Grant::any`] grant), or the reason.
    fn find(&self, host: &str, port: u16) -> Result<Option<&Granted>, String> {
        if self.any {
            return Ok(None);
        }
        let Some(bare) = plain(host) else {
            return Err(format!("{} may not connect to {:?}: that is no server name or address in its usual form", self.who(), host.trim()));
        };
        let named: Vec<&Granted> = self.hosts.iter().filter(|g| matches_host(g, &bare)).collect();
        if named.is_empty() {
            return Err(format!("{} may not connect to {bare}: {}", self.who(), self.why_not_listed()));
        }
        // when a host is granted twice, an entry of the account's own server wins
        named.iter().filter(|g| g.ports.contains(&port)).max_by_key(|g| g.own).map(|g| Some(*g)).ok_or_else(|| format!("{} may not connect to {bare} at port {port}: that port is not granted", self.who()))
    }
}

/// Whether the normalised host `bare` is the entry's host, or a name below the suffix of its pattern.
fn matches_host(g: &Granted, bare: &str) -> bool {
    if !g.wild {
        return g.host == bare;
    }
    // an address is its own entry only: no pattern covers it (SEC-073)
    if is_literal(bare) {
        return false;
    }
    // whole labels: "a.example.org" and "a.b.example.org" match "*.example.org", "example.org" and "xexample.org" do not
    bare.strip_suffix(g.host.as_str()).and_then(|head| head.strip_suffix('.')).is_some_and(|labels| !labels.is_empty() && !labels.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-073
    #[test]
    fn sec_073_a_literal_matches_only_an_entry_that_is_that_literal_and_a_name_never_matches_a_literal_entry() {
        let literal = Grant::new().own("127.0.0.1", &[80]).extra("[2001:db8::1]", &[443]);
        assert!(literal.check("127.0.0.1", 80).is_ok() && literal.check("127.0.0.1.", 80).is_ok());
        assert!(literal.check("[2001:db8::1]", 443).is_ok() && literal.check("2001:DB8:0:0:0:0:0:1", 443).is_ok(), "one form of an IPv6 literal");
        for other in ["127.0.0.2", "localhost", "127.0.0.1.example", "[::1]", "[::ffff:127.0.0.1]", "[2001:db8::2]"] {
            assert!(literal.check(other, 80).is_err() && literal.check(other, 443).is_err(), "{other}");
        }
        // a name entry does not match the address the name resolves to, written as a literal
        let name = Grant::new().own("localhost", &[80]).extra("dav.example.com", &[443]).extra("*.example.org", &[443]);
        for lit in ["127.0.0.1", "[::1]", "93.184.216.34", "[2001:db8::1]"] {
            assert!(name.check(lit, 80).is_err() && name.check(lit, 443).is_err(), "{lit}");
        }
        // no pattern covers an address, also not by its last labels
        let wild = Grant::new().extra("*.4", &[443]).extra("*.0.0.1", &[443]).extra("*.example.org", &[443]);
        for lit in ["1.2.3.4", "10.0.0.1", "127.0.0.1", "[::1]"] {
            assert!(wild.check(lit, 443).is_err(), "{lit}");
        }
    }

    // spec: SEC-073
    #[test]
    fn sec_073_a_host_that_is_no_name_or_address_has_no_entry_and_is_never_allowed() {
        for bad in ["2130706433", "0x7f.1", "0177.0.0.1", "127.1", "1.2.3.04", "fe80::1%eth0", "[fe80::1%25eth0]"] {
            let g = Grant::new().own(bad, &[80]).extra(bad, &[80]);
            assert_eq!(g, Grant::new(), "{bad}: no entry is made");
            assert!(g.check(bad, 80).is_err(), "{bad}");
            let granted = Grant::new().own("127.0.0.1", &[80]).extra("dav.example.com", &[80]);
            assert!(granted.check(bad, 80).is_err(), "{bad}: not the address it may mean");
            assert!(!granted.permits(bad, 80) && !granted.is_own(bad, 80), "{bad}");
        }
        assert!(Grant::any().check("anything.example", 1).is_ok(), "the any-grant is limited by the address rules, not by names");
    }
}
