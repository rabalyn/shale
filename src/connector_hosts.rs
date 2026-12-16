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

/// What the file holds, or why it does not give a list (#1370).
enum Stored {
    /// The lists (none when there is no file).
    Lists(Lists),
    /// The file is there and does not parse: it can be set aside, and a new one written.
    Damaged(String),
    /// The file cannot be read or is over [`MAX_FILE_BYTES`]: it is left alone.
    Unusable(String),
}

fn read_file(path: &Path) -> Stored {
    use std::io::Read;
    let file = match crate::fsutil::open_read(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Stored::Lists(Lists::default()),
        Err(e) => return Stored::Unusable(format!("{} cannot be read: {e}", path.display())),
    };
    let mut bytes = Vec::new();
    // (a file that big is not read whole into memory)
    if let Err(e) = file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes) {
        return Stored::Unusable(format!("{} cannot be read: {e}", path.display()));
    }
    if bytes.len() > MAX_FILE_BYTES {
        return Stored::Unusable(format!("{} is over {MAX_FILE_BYTES} bytes", path.display()));
    }
    match serde_json::from_slice::<Lists>(&bytes) {
        Ok(lists) => Stored::Lists(lists),
        Err(e) => Stored::Damaged(format!("{} is damaged: {e}", path.display())),
    }
}

/// The lists for reading: a file that is damaged or cannot be read gives no approvals (the cautious answer), and nothing is renamed or written here.
fn load(path: &Path) -> Lists {
    match read_file(path) {
        Stored::Lists(lists) => lists,
        Stored::Damaged(_) | Stored::Unusable(_) => Lists::default(),
    }
}

/// Change the lists under a lock (two answers at once do not lose one) and write them back.
fn update(change: impl FnOnce(&mut Lists)) -> Result<(), String> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _guard = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let path = file().ok_or("there is no settings folder on this computer")?;
    update_at(&path, change)
}

/// [`update`] for the file `path`. A file that does not exist is an empty list. A file that does not parse is kept as `connector-hosts.json.broken-<date>` before
/// the new one is written (the answers of the person are not thrown away); a file that cannot be read, is too big or cannot be set aside is left alone and the
/// error names it (#1370).
fn update_at(path: &Path, change: impl FnOnce(&mut Lists)) -> Result<(), String> {
    let mut lists = match read_file(path) {
        Stored::Lists(lists) => lists,
        Stored::Unusable(why) => return Err(format!("the list of servers is left as it is: {why}")),
        Stored::Damaged(why) => {
            let kept = crate::fsutil::broken_name(path);
            crate::fsutil::rename_noreplace(path, &kept).map_err(|e| format!("the list of servers is left as it is: {why}, and it could not be set aside ({e})"))?;
            Lists::default()
        }
    };
    change(&mut lists);
    lists.redirects.retain(|_, hosts| !hosts.is_empty());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not save the list of servers: {e}"))?;
    }
    let text = serde_json::to_string_pretty(&lists).map_err(|e| e.to_string())?;
    crate::fsutil::write_atomic_private(path, text.as_bytes()).map_err(|e| format!("could not save the list of servers: {e}"))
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

/// The account behind `key` is gone (removed, or never saved): what the person allowed for it, the questions that wait and the refusals of this run go with
/// it (#1455). The file is written only when it holds something of the account, so nothing else of it is touched for an account that never asked.
pub fn account_gone(key: &str) -> Result<(), String> {
    with_state(|st| {
        st.pending.retain(|q| q.key != key);
        st.refused.retain(|(k, _)| k != key);
    });
    if approved(key).is_empty() {
        return Ok(());
    }
    forget(key)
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

/// The questions that wait, and the answers "Refuse" of this run.
#[derive(Default)]
struct State {
    pending: Vec<Question>,
    /// (connector key, entry of the host): refused on purpose, so the question is not asked again until Shale restarts
    refused: Vec<(String, String)>,
}

/// Run `f` on the state. In a test build every thread has a state of its own, so the window of one test never shows (or
/// answers) the question of another; the requests of a test that run on other threads post where nobody looks.
#[cfg(not(test))]
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    static STATE: Mutex<State> = Mutex::new(State { pending: Vec::new(), refused: Vec::new() });
    f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    thread_local! {
        static STATE: std::cell::RefCell<State> = std::cell::RefCell::new(State::default());
    }
    STATE.with(|s| f(&mut s.borrow_mut()))
}

/// A request ended with `error` for the connector `key`: when it is the question about a redirect, the window asks it. The
/// same question is kept once; a connector with no key (nothing to store an answer under) asks nothing, and neither does a
/// host the person refused on purpose in this run ([`refuse`]).
pub fn post(key: Option<&str>, error: &HttpError) {
    let (Some(key), HttpError::NeedsApproval { connector, from, to, with_body }) = (key, error) else { return };
    let ask = Question { key: key.to_string(), connector: connector.clone(), from: (**from).clone(), to: (**to).clone(), with_body: *with_body };
    with_state(|st| {
        if st.refused.contains(&(ask.key.clone(), entry_of(&ask.to))) {
            return;
        }
        if st.pending.len() < MAX_PENDING && !st.pending.contains(&ask) {
            st.pending.push(ask);
        }
    });
}

/// The question that waits longest.
pub fn pending() -> Option<Question> {
    with_state(|st| st.pending.first().cloned())
}

/// The question is answered: it is gone.
pub fn resolve(ask: &Question) {
    with_state(|st| st.pending.retain(|q| q != ask));
}

/// The person answered "Refuse": the question is gone and is not asked again for this connector and host until Shale restarts
/// (in memory only; the request fails with the words that say what to approve). Only no answer at all asks again.
pub fn refuse(ask: &Question) {
    with_state(|st| {
        st.pending.retain(|q| q != ask);
        let refused = (ask.key.clone(), entry_of(&ask.to));
        if !st.refused.contains(&refused) {
            st.refused.push(refused);
        }
    });
}

/// What was refused on purpose in this run, as (connector key, host entry), for Settings.
pub fn refused() -> Vec<(String, String)> {
    with_state(|st| st.refused.clone())
}

/// Ask again about a refused host: the next request that is sent there asks the question again.
pub fn ask_again(key: &str, entry: &str) {
    with_state(|st| st.refused.retain(|(k, e)| !(k == key && e == entry)));
}

/// Tests: no question waits and nothing is refused any more.
#[cfg(test)]
pub fn resolve_all() {
    with_state(|st| *st = State::default());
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

    fn add_host(lists: &mut Lists) {
        lists.redirects.entry("k.example".into()).or_default().push("cdn.example.net".into());
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_damaged_list_is_set_aside_by_an_update_and_a_plain_read_changes_nothing() {
        let dir = test_dir::TestDir::new("connector-hosts-damaged");
        let path = dir.join("connector-hosts.json");
        std::fs::write(&path, b"{ not json").unwrap();
        assert!(load(&path).redirects.is_empty(), "a read of a damaged file gives no approvals");
        assert_eq!(std::fs::read(&path).unwrap(), b"{ not json", "and renames nothing");
        update_at(&path, add_host).unwrap();
        assert_eq!(load(&path).redirects["k.example"], ["cdn.example.net"]);
        let kept: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("connector-hosts.json.broken-")).collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(std::fs::read(&kept[0]).unwrap(), b"{ not json", "the old bytes are kept");
    }

    // spec: SEC-066
    #[test]
    fn sec_066_a_list_that_cannot_be_read_or_is_too_big_is_left_alone_and_the_update_says_so() {
        let dir = test_dir::TestDir::new("connector-hosts-unusable");
        // too big
        let big = dir.join("big.json");
        let bytes = vec![b' '; MAX_FILE_BYTES + 1];
        std::fs::write(&big, &bytes).unwrap();
        let why = update_at(&big, add_host).unwrap_err();
        assert!(why.contains("big.json") && why.contains("over"), "{why}");
        assert_eq!(std::fs::read(&big).unwrap(), bytes, "the old bytes are still there");
        assert!(load(&big).redirects.is_empty());
        // unreadable: a folder where the file should be (portable; a file with no permission reads fine for root)
        let folder = dir.join("folder.json");
        std::fs::create_dir_all(folder.join("inside")).unwrap();
        let why = update_at(&folder, add_host).unwrap_err();
        assert!(why.contains("folder.json"), "{why}");
        assert!(folder.join("inside").is_dir(), "left alone");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing was set aside");
        // no file: an empty list, and the update makes it
        let fresh = dir.join("sub").join("connector-hosts.json");
        update_at(&fresh, add_host).unwrap();
        assert_eq!(load(&fresh).redirects.len(), 1);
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
        let waiting = with_state(|st| st.pending.clone());
        assert_eq!(waiting.len(), 1, "the same question once; no key and a plain error ask nothing: {waiting:?}");
        let q = &waiting[0];
        assert_eq!((q.key.as_str(), q.connector.as_str(), q.from.host.as_str(), q.to.host.as_str(), q.with_body), (key, "Office calendar", "a.example", "b.example", false));
        assert_eq!(pending().as_ref(), Some(q));
        post(Some(key), &ask(true));
        assert_eq!(with_state(|st| st.pending.len()), 2, "with a body is another question");
        // the answer takes it away; no answer leaves nothing stored
        resolve(q);
        assert_eq!(with_state(|st| st.pending.len()), 1);
        resolve(&pending().unwrap());
        assert!(pending().is_none());
        assert!(approved(key).is_empty());
    }

    // spec: SEC-066
    #[test]
    fn sec_066_an_explicit_refuse_is_remembered_for_the_run_and_no_answer_is_not() {
        let key = "refuse-test.example";
        let other = HttpError::NeedsApproval { connector: "Office calendar".into(), from: Box::new(at("https://a.example/")), to: Box::new(at("https://c.example/")), with_body: false };
        post(Some(key), &ask(false));
        let q = pending().unwrap();
        // no answer (the question is gone without one): the next failure asks again
        resolve(&q);
        post(Some(key), &ask(false));
        assert_eq!(pending().as_ref(), Some(&q));
        // "Refuse": gone and remembered; the failure goes on with its words but asks nothing
        refuse(&q);
        post(Some(key), &ask(false));
        post(Some(key), &ask(true));
        assert!(pending().is_none() && refused() == [(key.to_string(), "b.example".to_string())]);
        assert!(approved(key).is_empty(), "nothing is stored on disk");
        // another host of the same connector, and the same host of another connector, are asked
        post(Some(key), &other);
        post(Some("refuse-test-2.example"), &ask(false));
        assert_eq!(with_state(|st| st.pending.len()), 2);
        resolve_all();
        // the connector's settings bring the question back
        refuse(&q);
        ask_again(key, "b.example");
        post(Some(key), &ask(false));
        assert_eq!(pending().as_ref(), Some(&q));
        resolve_all();
    }
}
