//! Run-time host grants of a chat add-on (EXT-172, ADR-0072 decision 2, ADR-0065): the hosts that appear while an account is open (a delegation
//! `.well-known`, the account service of the homeserver, a media host) are put on the account's list by a request of the add-on, `net/allow`
//! (protocol feature `net-allow`). The host checks each one with what it can check **without waiting** (the request is answered on the supervisor's
//! thread): the name must be a server name or an address in its usual form (SEC-073), an address must be a public one (SEC-065), the list has a
//! limit, and nothing else. The broker, which resolves, classifies and pins every address of a name again for **every connection** (SEC-065, SEC-066),
//! is the check that cannot be got round: a name that points inside the network is refused there, whatever this list says.
//!
//! The list feeds the grant of the account's broker endpoint ([`RunHosts::grant`]: the account's grant, the hosts of this list and the hosts the person
//! approved when a redirect asked, `connector_hosts`). A redirect to a host that is not on the list is not followed and adds nothing: only this
//! request adds a host, never a redirect.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard};

/// The most hosts one account has on its list at run time.
pub const MAX_RUN_HOSTS: usize = 64;

/// Why a host is not put on the list, in words for the add-on and the log (the text names no secret).
fn refusal(host: &str, why: &str) -> String {
    format!("{host:?} is not put on the list of the account: {why}")
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The hosts the add-on asked for, by account.
#[derive(Default)]
pub struct RunHosts {
    by_account: Mutex<BTreeMap<String, Vec<(String, u16)>>>,
}

impl RunHosts {
    /// Puts `host` and `port` on the list of `account`, or says why not. Asking again for a host that is on it is no error.
    pub fn allow(&self, account: &str, host: &str, port: u16) -> Result<(), String> {
        if port == 0 {
            return Err(refusal(host, "port 0 is no port"));
        }
        // the usual form of the name: a number-like name, a zone id or a broken name is no host (SEC-073)
        let name = crate::http_curl::normalize_host(host).map_err(|e| refusal(host, &e))?;
        if let Ok(ip) = name.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>() {
            if !crate::netguard::is_public(ip) {
                return Err(refusal(&name, "it is an address inside a network, and a chat server is reached on the public internet only"));
            }
        }
        let mut all = lock(&self.by_account);
        let list = all.entry(account.to_string()).or_default();
        if list.iter().any(|(h, p)| *h == name && *p == port) {
            return Ok(());
        }
        if list.len() >= MAX_RUN_HOSTS {
            return Err(refusal(&name, &format!("the account has {MAX_RUN_HOSTS} hosts on its list already")));
        }
        list.push((name, port));
        Ok(())
    }

    /// The account was closed or removed: what it asked for is forgotten, so the next run starts from the account's own hosts.
    /// Built for tests only until the window closes the accounts of an add-on (EXT-170, L4).
    #[cfg(test)]
    pub fn forget(&self, account: &str) {
        lock(&self.by_account).remove(account);
    }

    /// The hosts on the list of `account`, in the order they were asked for: what the UI shows next to the account (ADR-0072).
    /// Built for tests only until the broker's endpoint is made for an add-on's helper (EXT-173) and the page of an account shows the list.
    #[cfg(test)]
    pub fn entries(&self, account: &str) -> Vec<(String, u16)> {
        lock(&self.by_account).get(account).cloned().unwrap_or_default()
    }

    /// The grant of the account's broker endpoint: `base` (the account's own server and the hosts of its manifest), the hosts of this list and the hosts
    /// the person approved for redirects of the account (the question of `connector_hosts`, SEC-066), none of them with a login.
    /// Built for tests only until the broker's endpoint is made for an add-on's helper (EXT-173).
    #[cfg(test)]
    pub fn grant(&self, addon: &str, account: &str, base: crate::grant::Grant) -> crate::grant::Grant {
        use crate::extension::accounts::credential::redirect_key;
        let mut grant = base;
        for (host, port) in self.entries(account) {
            grant = grant.extra(&host, &[port]);
        }
        grant.approved(&crate::connector_hosts::approved(&redirect_key(addon, account)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grant::Grant;

    // spec: EXT-172
    #[test]
    fn ext_172_a_host_that_appears_is_put_on_the_list_in_its_usual_form_and_once() {
        let hosts = RunHosts::default();
        hosts.allow("m1", "Matrix.Example.ORG.", 443).unwrap();
        hosts.allow("m1", "matrix.example.org", 443).unwrap();
        hosts.allow("m1", "auth.example.org", 8448).unwrap();
        hosts.allow("m2", "other.example.net", 443).unwrap();
        assert_eq!(hosts.entries("m1"), [("matrix.example.org".to_string(), 443), ("auth.example.org".to_string(), 8448)], "normalised, and asked for twice is on it once");
        assert_eq!(hosts.entries("m2").len(), 1, "the list of one account is not the list of another");
        hosts.forget("m1");
        assert!(hosts.entries("m1").is_empty() && hosts.entries("m2").len() == 1);
    }

    // spec: EXT-172
    #[test]
    fn ext_172_a_host_that_fails_the_checks_is_refused_with_the_reason() {
        let hosts = RunHosts::default();
        for (host, port, word) in [
            ("10.0.0.5", 443, "inside a network"),
            ("[::1]", 443, "inside a network"),
            ("127.0.0.1", 8008, "inside a network"),
            ("2130706433", 443, "bad server name"),
            ("a b", 443, "bad server name"),
            ("host.example", 0, "no port"),
            ("fe80::1%eth0", 443, "bad server name"),
        ] {
            let e = hosts.allow("m1", host, port).unwrap_err();
            assert!(e.contains(word), "{host}: {e}");
        }
        assert!(hosts.entries("m1").is_empty(), "nothing was added");
        hosts.allow("m1", "93.184.216.34", 443).unwrap();
        assert_eq!(hosts.entries("m1").len(), 1, "a public address is fine");
    }

    // spec: EXT-172
    #[test]
    fn ext_172_the_list_has_a_limit() {
        let hosts = RunHosts::default();
        for i in 0..MAX_RUN_HOSTS {
            hosts.allow("m1", &format!("h{i}.example.org"), 443).unwrap();
        }
        assert!(hosts.allow("m1", "one-more.example.org", 443).unwrap_err().contains("64 hosts"));
        hosts.allow("m1", "h3.example.org", 443).unwrap();
    }

    // spec: EXT-172, EXT-173
    #[test]
    fn ext_172_the_grant_of_the_account_has_its_own_server_and_the_hosts_of_the_list_and_nothing_else() {
        let hosts = RunHosts::default();
        let base = Grant::new().named("Ada").keyed("addon/matrix/grant-test").own_url("https://matrix.example.org").unwrap();
        hosts.allow("grant-test", "auth.example.org", 443).unwrap();
        hosts.allow("grant-test", "media.example.org", 8443).unwrap();
        let grant = hosts.grant("matrix", "grant-test", base);
        assert!(grant.permits("matrix.example.org", 443) && grant.is_own("matrix.example.org", 443));
        assert!(grant.permits("auth.example.org", 443) && !grant.is_own("auth.example.org", 443), "a listed host is reached, and gets no login");
        assert!(grant.permits("media.example.org", 8443));
        assert!(!grant.permits("media.example.org", 443), "the port is the one that was asked for");
        assert!(!grant.permits("evil.example.net", 443), "a redirect to a host that is not on the list is not followed (it is no entry)");
        assert!(grant.check("evil.example.net", 443).is_err());
    }
}
