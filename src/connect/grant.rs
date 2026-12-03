//! The servers an account may reach (EXT-042).

use crate::http_curl::Origin;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Granted {
    host: String,
    ports: Vec<u16>,
    /// the account's own server: the only one the host adds credentials for, and one that may be on this computer or its
    /// network (SEC-060); any other is a stranger's: only the public internet (SEC-050), and no login
    own: bool,
}

/// The hosts and ports a connection may go to. A name is matched whole (no wildcard, no sub-domain), a port must be one
/// that was granted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grant {
    hosts: Vec<Granted>,
}

/// A host as the grant compares it: lower case, no trailing dot, an IPv6 address without brackets.
fn plain(host: &str) -> String {
    host.trim().trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase()
}

impl Grant {
    pub fn new() -> Grant {
        Grant::default()
    }

    /// The account's own server at these ports.
    pub fn own(mut self, host: &str, ports: &[u16]) -> Grant {
        self.hosts.push(Granted { host: plain(host), ports: ports.to_vec(), own: true });
        self
    }

    /// A host the manifest names, at these ports: no login is added for it.
    #[cfg(test)]
    pub fn extra(mut self, host: &str, ports: &[u16]) -> Grant {
        self.hosts.push(Granted { host: plain(host), ports: ports.to_vec(), own: false });
        self
    }

    /// The account's own server, as the host and port of an address (a CalDAV calendar, a Mastodon server).
    pub fn own_url(self, url: &str) -> Result<Grant, String> {
        let o = Origin::parse(url)?;
        Ok(self.own(&o.host, &[o.port]))
    }

    /// Whether a connection to `host` and `port` is allowed; the reason in words when it is not (the reason names no
    /// credential).
    pub fn check(&self, host: &str, port: u16) -> Result<(), String> {
        self.find(host, port).map(|_| ())
    }

    /// Whether `host` and `port` is the account's own server (credentials are added only there).
    pub fn is_own(&self, host: &str, port: u16) -> bool {
        self.find(host, port).is_ok_and(|g| g.own)
    }

    fn find(&self, host: &str, port: u16) -> Result<&Granted, String> {
        let bare = plain(host);
        let named: Vec<&Granted> = self.hosts.iter().filter(|g| g.host == bare).collect();
        if named.is_empty() {
            return Err(format!("this account may not connect to {bare}: it is not the account's own server and the extension's manifest does not name it"));
        }
        // when a host is granted twice, an entry of the account's own server wins
        named.iter().filter(|g| g.ports.contains(&port)).max_by_key(|g| g.own).copied().ok_or_else(|| format!("this account may not connect to {bare} at port {port}: that port is not granted"))
    }
}
