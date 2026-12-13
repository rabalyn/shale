//! What the program gives the Matrix add-on where it runs **in process** (Windows and macOS, EXT-178, owner decision 2026-12-12; Linux never does): the checked
//! resolver of its direct route (SEC-065, SEC-066). The keyring (`account/session`, `account/open`, [`super::session`]), the browser and its loopback listener (the
//! backend's sign-in) and the question about a redirect (`net/allow`, [`super::services`]) are the ones the helper out of process has: the in-process add-on speaks
//! the same protocol over in-process pipes, so none of them is made twice. The logic of the resolver ([`Ceilings`]) is plain code that the tests run on every system.

#[cfg(any(test, windows, target_os = "macos"))]
use crate::sandbox::Target;
#[cfg(any(test, windows, target_os = "macos"))]
use std::collections::HashMap;
#[cfg(any(test, windows, target_os = "macos"))]
use std::net::IpAddr;
#[cfg(any(test, windows, target_os = "macos"))]
use std::sync::Mutex;

/// How internal each typed server may reach: the first address of the typed server sets it (the person's own server may be on this computer or in the local network);
/// a later answer, and any other server, is never more internal than that.
#[cfg(any(test, windows, target_os = "macos"))]
#[derive(Default)]
pub struct Ceilings {
    ceilings: Mutex<HashMap<String, Option<Target>>>,
}

#[cfg(any(test, windows, target_os = "macos"))]
impl Ceilings {
    /// Whether the addresses `ips` that `host` resolved to may be used for the account whose typed server is `typed`.
    pub fn check(&self, typed: &str, host: &str, ips: &[IpAddr]) -> Result<(), String> {
        let now = crate::netguard::most_internal(ips)?;
        let literal = typed.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>().ok();
        let mut ceilings = self.ceilings.lock().unwrap_or_else(|e| e.into_inner());
        let mut ceiling = match ceilings.get(typed) {
            Some(c) => *c,
            // a typed address is its own first answer
            None => literal.map(crate::netguard::classify).transpose()?,
        };
        if ceiling.is_none() && host != typed {
            ceiling = Some(Target::Public);
        }
        let to = crate::http_curl::Origin { scheme: "https".into(), host: host.to_string(), port: 443 };
        let checked = crate::http_redirect::check_class(&mut ceiling, now, &to).map_err(|e| format!("Matrix: {e}"));
        ceilings.insert(typed.to_string(), ceiling);
        checked
    }
}

/// The resolver of the in-process route: every name is resolved here and checked by [`Ceilings`].
#[cfg(any(windows, target_os = "macos"))]
#[derive(Default)]
pub struct CheckedResolver {
    ceilings: Ceilings,
}

#[cfg(any(windows, target_os = "macos"))]
impl shale_addon_matrix::net::Resolver for CheckedResolver {
    fn resolve<'a>(&'a self, typed: &'a str, host: &'a str) -> shale_addon_matrix::net::BoxFuture<'a, Result<Vec<std::net::SocketAddr>, String>> {
        Box::pin(async move {
            let asked = host.to_string();
            let ips: Vec<IpAddr> = tokio::task::spawn_blocking(move || crate::netguard::system_resolve(&asked, 0)).await.map_err(|e| e.to_string())?;
            if ips.is_empty() {
                return Err(format!("the server's name {host} could not be found — check the address and your network"));
            }
            self.ceilings.check(typed, host, &ips)?;
            Ok(ips.iter().map(|ip| std::net::SocketAddr::new(*ip, 0)).collect())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> Vec<IpAddr> {
        vec![text.parse().unwrap()]
    }

    // spec: EXT-178, SEC-065
    #[test]
    fn ext_178_in_process_the_typed_server_sets_how_internal_the_account_may_reach_and_no_other_name_is_more_internal() {
        let c = Ceilings::default();
        // a name that resolves to a public address: the account reaches the public internet only
        c.check("matrix.example.org", "matrix.example.org", &ip("93.184.216.34")).unwrap();
        assert!(c.check("matrix.example.org", "auth.example.org", &ip("10.0.0.5")).is_err(), "a later name is never more internal than the typed server");
        // the ceilings of two typed servers are apart
        assert!(c.check("elsewhere.example.org", "elsewhere.example.org", &ip("93.184.216.35")).is_ok());
    }

    // spec: SEC-066, SEC-065
    #[test]
    fn sec_066_a_later_answer_of_the_name_is_never_more_internal_than_the_first() {
        // a public server: its address sets the ceiling, and an address inside the network is refused after it
        let public = Ceilings::default();
        public.check("8.8.8.8", "8.8.8.8", &ip("8.8.8.8")).unwrap();
        let why = public.check("8.8.8.8", "127.0.0.1", &ip("127.0.0.1")).unwrap_err();
        assert!(why.contains("Matrix"), "a name that turns to an address inside is refused: {why}");
        assert!(public.check("8.8.8.8", "10.0.0.1", &ip("10.0.0.1")).is_err(), "so is any other server of the account that is more internal");
        // the person's own server in the local network: an address of the same kind is fine, a more internal one is not
        let own = Ceilings::default();
        assert!(own.check("192.168.1.5", "192.168.1.5", &ip("192.168.1.5")).is_ok());
        assert!(own.check("192.168.1.5", "192.168.1.6", &ip("192.168.1.6")).is_ok());
        assert!(own.check("192.168.1.5", "127.0.0.1", &ip("127.0.0.1")).is_err(), "this computer is more internal than the local network");
    }
}
