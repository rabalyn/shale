//! The servers a connector may be sent on to, and the question about a redirect to a server that is not on its list
//! (SEC-065, SEC-066, ADR-0064, #994).
//!
//! A connector is named by a key: the server of a built-in connector as the person set it (`dav.example.org`,
//! `mastodon.social`, `paperless.lan:8000`: [`crate::http_curl::Origin::label`]), `addon/<id>/<account>` for an
//! extension's account. Besides its configured server a connector has a list of hosts that the person allowed
//! redirects to ("Allow redirects to <host> for this connector"): this file keeps it, under the settings folder, and
//! `http_curl::server_grant` and the extension's grant put it into the `connect::Grant` of every request. A host on the
//! list is followed without the login and never gets a body (`http_redirect::follow`); the person removes an entry in
//! Settings, Data.
//!
//! The first redirect to a host that is not on the list ends the request with `HttpError::NeedsApproval`, and
//! `http_redirect::follow` also [`post`]s it here, so the window can ask the person (`app/redirect_ask.rs`): the error
//! travels through callers that keep only its words, the question does not. No answer is "Refuse": the request failed
//! with words that say what to approve, and the question comes again when it fails again.

use crate::http_curl::Origin;
use crate::http_redirect::HttpError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// A key that starts like this is an extension's account, not a server: the answer extends its approved host list.
pub const EXTENSION_KEY_PREFIX: &str = "addon/";

/// The most hosts one connector keeps.
pub const MAX_HOSTS: usize = 64;
/// The biggest list file that is read.
const MAX_FILE_BYTES: usize = 256 * 1024;
/// The most questions that wait for the person at once.
const MAX_PENDING: usize = 16;

/// What the file holds: the hosts the person allowed redirects to, by connector key.
#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
struct Lists {
    redirects: BTreeMap<String, Vec<String>>,
}

/// `<settings folder>/shale/connector-hosts.json`.
fn file() -> Option<PathBuf> {
    crate::userdirs::config_dir().map(|d| d.join("shale").join("connector-hosts.json"))
}

fn load(path: &Path) -> Lists {
    crate::fsutil::read_small_to_string(path, MAX_FILE_BYTES).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Change the lists under a lock (two answers at once do not lose one) and write them back.
fn update(change: impl FnOnce(&mut Lists)) -> Result<(), String> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let path = file().ok_or("there is no settings folder on this computer")?;
    let mut lists = load(&path);
    change(&mut lists);
    lists.redirects.retain(|_, hosts| !hosts.is_empty());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not save the list of servers: {e}"))?;
    }
    let text = serde_json::to_string_pretty(&lists).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic_private(&path, text.as_bytes()).map_err(|e| format!("could not save the list of servers: {e}"))
}

/// The entry of the list for a server: `host`, or `host:port` when the port is not 443 (`Grant::entry` reads it back).
pub fn entry_of(server: &Origin) -> String {
    if server.port == 443 {
        server.host.clone()
    } else {
        format!("{}:{}", server.host, server.port)
    }
}

/// The hosts the person allowed redirects to for the connector `key`, as `host` or `host:port` entries.
pub fn approved(key: &str) -> Vec<String> {
    file().map(|p| load(&p)).and_then(|mut l| l.redirects.remove(key)).unwrap_or_default()
}

/// Every connector that has such a list, with its entries, for Settings.
pub fn all() -> Vec<(String, Vec<String>)> {
    file().map(|p| load(&p).redirects.into_iter().collect()).unwrap_or_default()
}

/// "Allow redirects to <host> for this connector": the host is on the connector's list from now on.
pub fn allow_redirects(key: &str, to: &Origin) -> Result<(), String> {
    let entry = entry_of(to);
    if approved(key).len() >= MAX_HOSTS && !approved(key).contains(&entry) {
        return Err(format!("{key} already has {MAX_HOSTS} hosts that redirects may go to: remove one in Settings, Data first"));
    }
    update(|lists| {
        let hosts = lists.redirects.entry(key.to_string()).or_default();
        if !hosts.contains(&entry) {
            hosts.push(entry);
        }
    })
}

/// Take one entry off the list of a connector (Settings, Data).
pub fn remove(key: &str, entry: &str) -> Result<(), String> {
    update(|lists| {
        if let Some(hosts) = lists.redirects.get_mut(key) {
            hosts.retain(|h| h != entry);
        }
    })
}

/// Forget the whole list of a connector: its server moved, and what was allowed for the old one means nothing now.
pub fn forget(key: &str) -> Result<(), String> {
    update(|lists| {
        lists.redirects.remove(key);
    })
}

/// Whether `url` is an address on `server` (the same host and port).
pub fn on_server(url: &str, server: &Origin) -> bool {
    Origin::parse(url).is_ok_and(|o| o.host == server.host && o.port == server.port)
}

/// `url` with the server `from` replaced by `to` (scheme, host and port; the path stays), or none when `url` is not on `from`
/// ("This is the new address of my server").
pub fn rehost(url: &str, from: &Origin, to: &Origin) -> Option<String> {
    if !on_server(url, from) {
        return None;
    }
    let (_, rest) = url.trim().split_once("://")?;
    let path = &rest[rest.find(['/', '?', '#']).unwrap_or(rest.len())..];
    Some(format!("{}://{}{path}", to.scheme, to.label()))
}

// ---------------------------------------------------------------- the question

/// A redirect to a host that is not on the connector's list, waiting for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// the connector's key (see the top of this file)
    pub key: String,
    /// the connector in words
    pub connector: String,
    pub from: Origin,
    pub to: Origin,
    /// the request carries data: only "new address" lets it go there
    pub with_body: bool,
}

/// Run `f` on the questions that wait. In a test build every thread has questions of its own, so the window of one test never
/// shows (or answers) the question of another; the requests of a test that run on other threads post where nobody looks.
#[cfg(not(test))]
fn with_pending<R>(f: impl FnOnce(&mut Vec<Question>) -> R) -> R {
    static PENDING: Mutex<Vec<Question>> = Mutex::new(Vec::new());
    f(&mut PENDING.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
fn with_pending<R>(f: impl FnOnce(&mut Vec<Question>) -> R) -> R {
    thread_local! {
        static PENDING: std::cell::RefCell<Vec<Question>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    PENDING.with(|p| f(&mut p.borrow_mut()))
}

/// A request ended with `error` for the connector `key`: when it is the question about a redirect, the window asks it. The
/// same question is kept once; a connector with no key (nothing to store an answer under) asks nothing.
pub fn post(key: Option<&str>, error: &HttpError) {
    let (Some(key), HttpError::NeedsApproval { connector, from, to, with_body }) = (key, error) else { return };
    let ask = Question { key: key.to_string(), connector: connector.clone(), from: (**from).clone(), to: (**to).clone(), with_body: *with_body };
    with_pending(|waiting| {
        if waiting.len() < MAX_PENDING && !waiting.contains(&ask) {
            waiting.push(ask);
        }
    });
}

/// The question that waits longest.
pub fn pending() -> Option<Question> {
    with_pending(|waiting| waiting.first().cloned())
}

/// Tests: no question waits any more.
#[cfg(test)]
pub fn resolve_all() {
    with_pending(Vec::clear);
}

/// The question is answered (or refused): it is gone, and comes again when the request fails again.
pub fn resolve(ask: &Question) {
    with_pending(|waiting| waiting.retain(|q| q != ask));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(url: &str) -> Origin {
        Origin::parse(url).unwrap()
    }

    // spec: SEC-066
    #[test]
    fn sec_066_an_entry_is_the_host_and_a_port_other_than_443() {
        assert_eq!(entry_of(&at("https://cdn.example.net/x")), "cdn.example.net");
        assert_eq!(entry_of(&at("https://files.example.net:8443/")), "files.example.net:8443");
        assert_eq!(entry_of(&at("http://127.0.0.1:5232/")), "127.0.0.1:5232");
        // what the grant reads back is the same host and port
        for url in ["https://cdn.example.net/", "https://files.example.net:8443/", "http://[::1]:5232/"] {
            let o = at(url);
            assert_eq!(crate::connect::Grant::entry(&entry_of(&o)), Ok((o.host.clone(), o.port)), "{url}");
        }
    }

    // spec: SEC-066
    #[test]
    fn sec_066_the_new_address_replaces_the_server_and_keeps_the_path() {
        let from = at("https://old.example/");
        let to = at("https://new.example:8443/");
        assert_eq!(rehost("https://Old.Example./dav/cal/", &from, &to).as_deref(), Some("https://new.example:8443/dav/cal/"));
        assert_eq!(rehost("https://old.example", &from, &to).as_deref(), Some("https://new.example:8443"));
        assert_eq!(rehost("https://old.example/a?b=c#d", &from, &at("https://new.example/")).as_deref(), Some("https://new.example/a?b=c#d"));
        assert_eq!(rehost("https://other.example/dav/", &from, &to), None, "another server is left alone");
        assert_eq!(rehost("https://old.example:8443/dav/", &from, &to), None, "another port is another server");
        assert!(on_server("https://old.example/x", &from) && !on_server("nonsense", &from));
    }

    // spec: SEC-066
    #[test]
    fn sec_066_the_lists_are_kept_per_connector_and_an_entry_can_be_removed() {
        let key = "list-test.example";
        let (a, b) = (at("https://cdn.example.net/"), at("https://files.example.net:8443/"));
        assert!(approved(key).is_empty());
        allow_redirects(key, &a).unwrap();
        allow_redirects(key, &b).unwrap();
        allow_redirects(key, &a).unwrap();
        assert_eq!(approved(key), ["cdn.example.net", "files.example.net:8443"], "each host once");
        assert!(approved("list-test-other.example").is_empty(), "another connector has its own list");
        assert!(all().iter().any(|(k, hosts)| k == key && hosts.len() == 2));
        remove(key, "cdn.example.net").unwrap();
        assert_eq!(approved(key), ["files.example.net:8443"]);
        // the list of a connector that moved is forgotten
        forget(key).unwrap();
        assert!(approved(key).is_empty() && !all().iter().any(|(k, _)| k == key), "an empty list leaves no entry");
    }

    fn ask(with_body: bool) -> HttpError {
        HttpError::NeedsApproval { connector: "Office calendar".into(), from: Box::new(at("https://a.example/")), to: Box::new(at("https://b.example/")), with_body }
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_refused_redirect_is_posted_once_and_only_with_a_key() {
        let key = "post-test.example";
        post(Some(key), &ask(false));
        post(Some(key), &ask(false));
        post(None, &ask(true));
        post(Some(key), &HttpError::Plain("a text".into()));
        let waiting = with_pending(|w| w.clone());
        assert_eq!(waiting.len(), 1, "the same question once; no key and a plain error ask nothing: {waiting:?}");
        let q = &waiting[0];
        assert_eq!((q.key.as_str(), q.connector.as_str(), q.from.host.as_str(), q.to.host.as_str(), q.with_body), (key, "Office calendar", "a.example", "b.example", false));
        assert_eq!(pending().as_ref(), Some(q));
        post(Some(key), &ask(true));
        assert_eq!(with_pending(|w| w.len()), 2, "with a body is another question");
        // the answer takes it away; no answer leaves nothing stored
        resolve(q);
        assert_eq!(with_pending(|w| w.len()), 1);
        resolve(&pending().unwrap());
        assert!(pending().is_none());
        assert!(approved(key).is_empty());
    }
}
