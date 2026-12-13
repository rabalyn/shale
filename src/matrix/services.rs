//! What the program gives the Matrix crate when it runs it in process (EXT-178, EXT-179): the session in the system keyring (EXT-171), the browser and
//! the loopback listener of a sign-in (EXT-168), and the checked resolver of the in-process route (SEC-065, SEC-066, EXT-173).

use crate::connector_hosts;
use crate::oauth_loopback::{self, Callback, Loopback};
use crate::sandbox::Target;
use crate::secret::Secret;
use crate::secrets::{self, MatrixSecret};
use shale_addon_matrix::net::{BoxFuture, Grants, Network, Redirect, Resolver, Route};
use shale_addon_matrix::{Browser, Config, Services, Session, Sessions};
use shale_source_protocol::{ChatSecret, RedirectAnswer, RedirectGive};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Why nothing is signed in without a keyring (CHAT-230): the tokens and the key of the store are never kept in a file.
pub const NO_KEYRING: &str = "Shale keeps the Matrix sign-in in the system keyring, and the keyring cannot be used (none is running, or it refused). Nothing was saved.";

/// The sessions of the accounts in the system keyring (CHAT-005, CHAT-230).
pub struct KeyringSessions;

impl Sessions for KeyringSessions {
    fn available(&self) -> bool {
        secrets::keyring_available()
    }

    fn load(&self, account: &str) -> Result<Session, String> {
        let key: Secret = secrets::matrix_secret(account, MatrixSecret::StoreKey).ok_or_else(|| "The key of this account's local data is not in the system keyring any more.".to_string())?;
        let tokens = secrets::matrix_secret(account, MatrixSecret::Tokens).ok_or_else(|| "The sign-in of this account is not in the system keyring any more.".to_string())?;
        let tokens = serde_json::from_str(tokens.expose()).map_err(|_| "The sign-in of this account in the system keyring is damaged.".to_string())?;
        Ok(Session { tokens, store_key: key.expose().to_string() })
    }

    fn save(&self, account: &str, _device_id: Option<&str>, session: &Session) -> Result<(), String> {
        let text = zeroize::Zeroizing::new(serde_json::to_string(&session.tokens).map_err(|e| e.to_string())?);
        if secrets::set_matrix_secret(account, MatrixSecret::Tokens, &text) && secrets::set_matrix_secret(account, MatrixSecret::StoreKey, &session.store_key) {
            Ok(())
        } else {
            Err(NO_KEYRING.to_string())
        }
    }

    fn clear(&self, account: &str) {
        secrets::clear_matrix_secret(account, MatrixSecret::Tokens);
        secrets::clear_matrix_secret(account, MatrixSecret::StoreKey);
    }
}

/// The browser of a sign-in: the loopback listener of the core and `opener::open_signin_url` (https only).
#[derive(Default)]
pub struct LoopbackBrowser {
    reserved: Mutex<Option<Loopback>>,
}

impl Browser for LoopbackBrowser {
    fn redirect_uri(&self) -> Result<String, String> {
        let loopback = Loopback::bind().map_err(|e| e.to_string())?;
        let uri = format!("http://127.0.0.1:{}/", loopback.port);
        *self.reserved.lock().unwrap_or_else(|e| e.into_inner()) = Some(loopback);
        Ok(uri)
    }

    fn open_and_give<'a>(&'a self, url: String, give: RedirectGive, cancel: Arc<AtomicBool>, timeout: Duration) -> BoxFuture<'a, Result<RedirectAnswer, String>> {
        Box::pin(async move {
            let loopback = self.reserved.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or_else(|| "No address for the browser's answer was reserved.".to_string())?;
            let (state, port) = (crate::random::random_hex(16), loopback.port);
            let (wanted, give) = match give {
                RedirectGive::LoginToken => ("loginToken", RedirectGive::LoginToken),
                other => ("code", other),
            };
            crate::opener::open_signin_url(&url.replace("{state}", &state), false).map_err(|e| format!("The browser could not be opened: {e}"))?;
            let expected = state.clone();
            let query = tokio::task::spawn_blocking(move || loopback.wait(&cancel, timeout, &move |head| judge(head, port, &expected, wanted)))
                .await
                .map_err(|_| "The wait for the browser ended unexpectedly.".to_string())?
                .map_err(|e| e.to_string())?;
            let found = crate::encoding::parse_query(&query).into_iter().find(|(k, _)| k == wanted).map(|(_, v)| ChatSecret::new(&v));
            let redirect_uri = Some(format!("http://127.0.0.1:{port}/"));
            Ok(match give {
                RedirectGive::LoginToken => RedirectAnswer { code: None, state: Some(state), login_token: found, redirect_uri },
                _ => RedirectAnswer { code: found, state: Some(state), login_token: None, redirect_uri },
            })
        })
    }
}

/// Judge one request that reached the listener: the right path and host (the loopback rules of the mail sign-in), the `state` that was sent, and
/// either the key `wanted` (`code`, `loginToken`) or the server's `error`. The query as sent is what the crate reads.
pub fn judge(head: &str, port: u16, state: &str, wanted: &str) -> Callback {
    let (query, params) = match oauth_loopback::parse_request(head, port) {
        Ok(request) => request,
        Err(rejected) => return rejected,
    };
    let get = |k: &str| params.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if !get("state").is_some_and(|s| oauth_loopback::same_bytes(s, state)) {
        return Callback::Reject(400, "the state does not match");
    }
    if let Some(error) = get("error") {
        return Callback::Denied(match error {
            "access_denied" => "The sign-in was cancelled in the browser.".to_string(),
            other => format!("The server refused the sign-in: {}{}", oauth_loopback::clean(other), get("error_description").map(|d| format!(" ({})", oauth_loopback::clean(d))).unwrap_or_default()),
        });
    }
    if get(wanted).is_some_and(|v| !v.is_empty()) {
        Callback::Code(query)
    } else {
        Callback::Reject(400, "no sign-in in the answer")
    }
}

/// `net/allow` in process (EXT-172): the helper's transport is a pipe to the host's connection broker; in process there is none, so the program answers the
/// crate's [`Grants`] itself. A host that gets on a list is vetted by the resolver (the address kind, SEC-066); a redirect to a host that is not on the list is
/// the window's question "Allow redirects to …" (`connector_hosts`), posted at once, as the helper's `net/allow` is sent at once: the request fails ("asks first"), and
/// the person's answer is read by the next try, as the old client did. Nothing waits.
#[derive(Default)]
pub struct HostGrants {
    /// the questions that were posted and are not read yet: by account key, host and port
    asked: Mutex<std::collections::HashSet<(String, String, u16)>>,
}

impl Grants for HostGrants {
    fn allow<'a>(&'a self, _account: &'a str, _host: &'a str, _port: u16) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn redirect(&self, account: &str, from: (&str, u16), host: &str, port: u16, with_body: bool) -> Redirect {
        let key = super::redirects::account_key(account);
        let item = (key.clone(), host.to_string(), port);
        let mut asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        // the answers of the person, as the old client read them: the new address of the server, or "Allow redirects"
        if super::redirects::moved(&key, host, Some(port)) {
            asked.remove(&item);
            return Redirect::AllowedAsAddress;
        }
        if connector_hosts::approved(&key).iter().filter_map(|e| crate::grant::Grant::entry(e).ok()).any(|(h, p)| h == host && p == port) {
            asked.remove(&item);
            return Redirect::Allowed;
        }
        let origin = |host: &str, port: u16| crate::http_curl::Origin { scheme: "https".into(), host: host.to_string(), port };
        let error = crate::http_redirect::HttpError::NeedsApproval { connector: "Matrix".to_string(), from: Box::new(origin(from.0, from.1)), to: Box::new(origin(host, port)), with_body };
        if !asked.contains(&item) {
            connector_hosts::post(Some(&key), &error);
            asked.insert(item);
            return Redirect::Asked;
        }
        if connector_hosts::pending().is_some_and(|q| q.key == key) {
            return Redirect::Asked;
        }
        // the question is gone and nothing was allowed: the person said no
        asked.remove(&item);
        Redirect::Refused(error.to_string())
    }
}

/// The resolver of the in-process route (SEC-065, SEC-066): every name is resolved here and checked: the first address of the typed server sets how
/// internal the account may reach (the person's own server may be on this computer or in the local network); a later answer, and any other server, is
/// never more internal than that.
#[derive(Default)]
pub struct CheckedResolver {
    ceilings: Mutex<HashMap<String, Option<Target>>>,
}

impl Resolver for CheckedResolver {
    fn resolve<'a>(&'a self, typed: &'a str, host: &'a str) -> BoxFuture<'a, Result<Vec<std::net::SocketAddr>, String>> {
        Box::pin(async move {
            let asked = host.to_string();
            let ips: Vec<IpAddr> = tokio::task::spawn_blocking(move || crate::netguard::system_resolve(&asked, 0)).await.map_err(|e| e.to_string())?;
            if ips.is_empty() {
                return Err(format!("the server's name {host} could not be found — check the address and your network"));
            }
            let now = crate::netguard::most_internal(&ips)?;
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
            checked?;
            Ok(ips.iter().map(|ip| std::net::SocketAddr::new(*ip, 0)).collect())
        })
    }
}

/// The services of the program: the keyring, the loopback browser, the question about a redirect and the checked resolver.
pub fn host_services(folder: std::path::PathBuf) -> Services {
    Services { sessions: Arc::new(KeyringSessions), browser: Arc::new(LoopbackBrowser::default()), net: Network::new(Route::Direct, Arc::new(HostGrants::default()), Arc::new(CheckedResolver::default()), folder) }
}

/// The configuration of the window and the command line: the accounts' folder of the person and the host's services.
pub fn host_config() -> Config {
    let root = super::default_root();
    Config::new(root.clone(), host_services(root))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(target: &str, port: u16) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n")
    }

    // spec: CHAT-211
    #[test]
    fn chat_211_the_answer_of_the_browser_needs_the_state_the_host_and_the_key() {
        let ok = judge(&head("/?state=S1&code=C1", 4000), 4000, "S1", "code");
        assert_eq!(ok, Callback::Code("state=S1&code=C1".to_string()), "the query goes on as sent");
        assert_eq!(judge(&head("/?state=S1&loginToken=T1", 4000), 4000, "S1", "loginToken"), Callback::Code("state=S1&loginToken=T1".to_string()));
        assert!(matches!(judge(&head("/?state=OTHER&code=C1", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "a wrong state");
        assert!(matches!(judge(&head("/?code=C1", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "no state");
        assert!(matches!(judge(&head("/?state=S1", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "no code");
        assert!(matches!(judge(&head("/?state=S1&code=", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "an empty code");
        assert!(matches!(judge(&head("/?state=S1&loginToken=T", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "the other flow's key");
        assert!(matches!(judge(&head("/other?state=S1&code=C", 4000), 4000, "S1", "code"), Callback::Reject(404, _)), "a wrong path");
        assert!(matches!(judge(&head("/?state=S1&code=C", 4001), 4000, "S1", "code"), Callback::Reject(400, _)), "a wrong host");
        assert!(matches!(judge("POST / HTTP/1.1\r\nHost: 127.0.0.1:4000\r\n", 4000, "S1", "code"), Callback::Reject(405, _)));
    }

    // spec: CHAT-211
    #[test]
    fn chat_211_a_no_in_the_browser_is_a_denial_with_words() {
        match judge(&head("/?state=S1&error=access_denied", 4000), 4000, "S1", "code") {
            Callback::Denied(text) => assert!(text.contains("cancelled")),
            other => panic!("{other:?}"),
        }
        match judge(&head("/?state=S1&error=server_error&error_description=It%20broke", 4000), 4000, "S1", "code") {
            Callback::Denied(text) => assert!(text.contains("server_error") && text.contains("It broke"), "{text}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(judge(&head("/?error=access_denied", 4000), 4000, "S1", "code"), Callback::Reject(400, _)), "an error without the state is not ours");
    }

    // spec: CHAT-230
    #[test]
    fn chat_230_the_session_of_an_account_goes_to_the_keyring_and_comes_back_and_a_keyring_that_refuses_keeps_nothing() {
        let id = shale_addon_matrix::accounts::new_account_id().unwrap();
        let sessions = KeyringSessions;
        assert!(sessions.load(&id).unwrap_err().contains("keyring"));
        let session = Session { tokens: matrix_sdk_tokens("ACCESS-1", "REFRESH-1"), store_key: "KEY-1".into() };
        sessions.save(&id, None, &session).unwrap();
        assert_eq!(sessions.load(&id).unwrap(), session);
        sessions.clear(&id);
        assert!(sessions.load(&id).is_err());
        crate::secrets::pretend_no_keyring(true);
        assert_eq!(sessions.save(&id, None, &session).unwrap_err(), NO_KEYRING);
        crate::secrets::pretend_no_keyring(false);
    }

    // spec: EXT-172, SEC-066
    #[test]
    fn ext_172_in_process_a_redirect_asks_the_window_at_once_and_the_answer_is_read_by_the_next_try() {
        use crate::http_curl::Origin;
        connector_hosts::resolve_all();
        let (account, grants) = ("ext172-in-process", HostGrants::default());
        let key = super::super::redirects::account_key(account);
        let cdn = Origin { scheme: "https".into(), host: "cdn.example.net".into(), port: 443 };
        let ask = || grants.redirect(account, ("matrix.example.org", 443), "cdn.example.net", 443, false);
        // the first try posts the question and does not wait; the second, with the question still open, does not post it again
        assert_eq!(ask(), Redirect::Asked);
        let question = connector_hosts::pending().filter(|q| q.key == key).expect("the question is posted");
        assert_eq!((question.connector.as_str(), question.from.host.as_str(), question.to.host.as_str(), question.with_body), ("Matrix", "matrix.example.org", "cdn.example.net", false));
        assert_eq!(ask(), Redirect::Asked);
        // no: the window resolves it and allows nothing; the next try is refused with the words, and the one after asks again
        connector_hosts::resolve(&question);
        assert!(matches!(ask(), Redirect::Refused(why) if why.contains("approve")));
        assert_eq!(ask(), Redirect::Asked);
        // yes: the host is allowed for the account; the next try reads it
        let question = connector_hosts::pending().filter(|q| q.key == key).expect("asked again");
        connector_hosts::resolve(&question);
        connector_hosts::allow_redirects(&key, &cdn).expect("kept");
        assert_eq!(ask(), Redirect::Allowed);
        connector_hosts::forget(&key).expect("forgotten");
    }

    // spec: SEC-066, SEC-065
    #[test]
    fn sec_066_a_later_answer_of_the_name_is_never_more_internal_than_the_first() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let resolve = |resolver: &CheckedResolver, typed: &str, host: &str| rt.block_on(resolver.resolve(typed, host));
        // a public server: its address sets the ceiling, and an address inside the network is refused after it
        let public = CheckedResolver::default();
        assert_eq!(resolve(&public, "8.8.8.8", "8.8.8.8").unwrap().len(), 1, "the typed address is its own first answer");
        let why = resolve(&public, "8.8.8.8", "127.0.0.1").unwrap_err();
        assert!(why.contains("Matrix"), "a name that turns to an address inside is refused: {why}");
        assert!(resolve(&public, "8.8.8.8", "10.0.0.1").is_err(), "so is any other server of the account that is more internal");
        // the person's own server in the local network: an address of the same kind is fine, a more internal one is not
        let own = CheckedResolver::default();
        assert!(resolve(&own, "192.168.1.5", "192.168.1.5").is_ok());
        assert!(resolve(&own, "192.168.1.5", "192.168.1.6").is_ok());
        assert!(resolve(&own, "192.168.1.5", "127.0.0.1").is_err(), "this computer is more internal than the local network");
    }

    fn matrix_sdk_tokens(access: &str, refresh: &str) -> shale_addon_matrix::SessionTokens {
        shale_addon_matrix::SessionTokens { access_token: access.into(), refresh_token: Some(refresh.into()) }
    }
}
