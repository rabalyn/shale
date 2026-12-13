//! Tests of the sign-in commands against a pretend homeserver on this computer (CHAT-210 to CHAT-230): the older
//! single sign-on path, the restore, the sign-out and the cancel, all through the Matrix thread as the window drives
//! it. The real servers (OAuth 2.0 through the account service) are the `matrix_env` suite (`env_tests.rs`).

use super::accounts::{self, Layout};
use super::browser::Browser as BrowserSeam;
use super::net::BoxFuture;
use super::sessions::{Handover, Sessions};
use super::tests::PretendServer;
use super::*;
use serde_json::{json, Value};
use shale_source_protocol::{ChatSecret, RedirectAnswer, RedirectGive};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use test_dir::TestDir;

const WAIT: Duration = Duration::from_secs(30);
const ACCESS: &str = "FAKE-ACCESS-TOKEN-1";
const LOGIN_TOKEN: &str = "FAKE-LOGIN-TOKEN-1";

/// What the pretend homeserver was asked and how it is set up.
#[derive(Default)]
struct FakeState {
    /// The login flows it offers: with `m.login.sso`, or passwords only.
    password_only: AtomicBool,
    /// The logout fails (the server is "down").
    logout_fails: AtomicBool,
    revoked: AtomicBool,
    whoami_calls: AtomicUsize,
    /// The bodies of the logins it took (the login token is in them).
    logins: Mutex<Vec<Value>>,
}

/// A Matrix homeserver on 127.0.0.1 with no account service: the flows `m.login.sso` and `m.login.token`, a
/// single sign-on page that approves at once, one user, `whoami` and `logout`. It stops when dropped.
pub(super) struct FakeHomeserver {
    port: u16,
    state: Arc<FakeState>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeHomeserver {
    pub(super) fn start() -> FakeHomeserver {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (state, stop) = (Arc::new(FakeState::default()), Arc::new(AtomicBool::new(false)));
        let (served, stopped) = (state.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let served = served.clone();
                        std::thread::spawn(move || answer(stream, &served));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        FakeHomeserver { port, state, stop, thread: Some(thread) }
    }

    pub(super) fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for FakeHomeserver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One request: read it, answer it, close.
fn answer(mut stream: TcpStream, state: &FakeState) {
    let _ = stream.set_nonblocking(false);
    let (mut seen, mut buf) = (Vec::new(), [0u8; 4096]);
    let split = loop {
        if let Some(at) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => seen.extend_from_slice(&buf[..n]),
        }
    };
    let head = String::from_utf8_lossy(&seen[..split]).into_owned();
    let length = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse::<usize>().ok())).unwrap_or(0);
    let mut body = seen[split + 4..].to_vec();
    while body.len() < length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
        }
    }
    let mut first = head.lines().next().unwrap_or("").split(' ');
    let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let bearer = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.trim().to_string()));
    let json_reply = |status: &str, value: Value, extra: &str| format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{value}", value.to_string().len());
    let unknown = json!({ "errcode": "M_UNKNOWN_TOKEN", "error": "Unknown access token", "soft_logout": false });
    let tail = path.trim_start_matches("/_matrix/client");
    let reply = match (method, tail) {
        ("GET", "/versions") => json_reply("200 OK", json!({ "versions": ["v1.11"], "unstable_features": {} }), ""),
        ("GET", "/v3/login") if state.password_only.load(Ordering::Relaxed) => json_reply("200 OK", json!({ "flows": [{ "type": "m.login.password" }] }), ""),
        ("GET", "/v3/login") => json_reply("200 OK", json!({ "flows": [{ "type": "m.login.sso" }, { "type": "m.login.token" }] }), ""),
        ("GET", "/v3/login/sso/redirect") => {
            let redirect = matrix_sdk::reqwest::Url::parse(&format!("http://x/?{query}")).unwrap().query_pairs().find(|(k, _)| k == "redirectUrl").map(|(_, v)| v.into_owned()).unwrap_or_default();
            let sep = if redirect.contains('?') { '&' } else { '?' };
            format!("HTTP/1.1 302 Found\r\nLocation: {redirect}{sep}loginToken={LOGIN_TOKEN}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        }
        ("POST", "/v3/login") => {
            let login: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let ok = login["type"] == "m.login.token" && login["token"] == LOGIN_TOKEN;
            state.logins.lock().unwrap().push(login);
            if ok {
                json_reply("200 OK", json!({ "user_id": "@alice:fake.test", "access_token": ACCESS, "device_id": "FAKEDEVICE" }), "")
            } else {
                json_reply("403 Forbidden", json!({ "errcode": "M_FORBIDDEN", "error": "Invalid login token" }), "")
            }
        }
        ("GET", "/v3/account/whoami") => {
            state.whoami_calls.fetch_add(1, Ordering::SeqCst);
            if bearer.as_deref() == Some(&format!("Bearer {ACCESS}")) && !state.revoked.load(Ordering::SeqCst) {
                json_reply("200 OK", json!({ "user_id": "@alice:fake.test", "device_id": "FAKEDEVICE" }), "")
            } else {
                json_reply("401 Unauthorized", unknown, "")
            }
        }
        // a refusal that is no reason to try again (a 500 would be retried with a back-off)
        ("POST", "/v3/logout") if state.logout_fails.load(Ordering::Relaxed) => json_reply("403 Forbidden", json!({ "errcode": "M_FORBIDDEN", "error": "the server does not log out today" }), ""),
        ("POST", "/v3/logout") => {
            let known = bearer.as_deref() == Some(&format!("Bearer {ACCESS}")) && !state.revoked.swap(true, Ordering::SeqCst);
            if known {
                json_reply("200 OK", json!({}), "")
            } else {
                json_reply("401 Unauthorized", unknown, "")
            }
        }
        _ => json_reply("404 Not Found", json!({ "errcode": "M_UNRECOGNIZED", "error": "Unrecognized request" }), ""),
    };
    let _ = stream.write_all(reply.as_bytes());
}

/// A plain GET to an address on this computer, the way a browser makes the last step of a sign-in.
fn get_local(url: &str) -> String {
    let parsed = matrix_sdk::reqwest::Url::parse(url).unwrap();
    let port = parsed.port().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let path = format!("{}?{}", parsed.path(), parsed.query().unwrap_or(""));
    write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

/// The `redirectUrl` of a single sign-on address.
fn redirect_of(sso_url: &str) -> String {
    let parsed = matrix_sdk::reqwest::Url::parse(sso_url).unwrap();
    parsed.query_pairs().find(|(k, _)| k == "redirectUrl").map(|(_, v)| v.into_owned()).unwrap()
}

/// What the pretend browser does with the address it is given.
#[derive(Clone, Copy)]
pub(super) enum Browse {
    /// Sign in at the single sign-on page, after a wrong answer (wrong state, a login token of another) that must be ignored.
    Approve,
    /// The person says no.
    Deny,
    /// Nothing: the person never comes back.
    Nothing,
}

/// The pretend browser: it counts the addresses it was given and does what a person does with them, as the program's [`Browser`](BrowserSeam) would.
/// The state of the answer is the program's own ([`HOST_STATE`]).
pub(super) struct Browser {
    how: Browse,
    opened: Arc<AtomicUsize>,
    addresses: Arc<Mutex<Vec<String>>>,
}

/// The `state` the pretend program puts where the crate's `{state}` stands.
const HOST_STATE: &str = "HOSTSTATE";

impl Browser {
    pub(super) fn new(how: Browse) -> Arc<Browser> {
        Arc::new(Browser { how, opened: Arc::new(AtomicUsize::new(0)), addresses: Arc::new(Mutex::new(Vec::new())) })
    }

    fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }
}

impl BrowserSeam for Browser {
    fn redirect_uri(&self) -> Result<String, String> {
        // nobody listens here: the pretend browser never connects to it
        Ok("http://127.0.0.1:9/".to_string())
    }

    fn open_and_give<'a>(&'a self, url: String, give: RedirectGive, cancel: Arc<AtomicBool>, timeout: Duration) -> BoxFuture<'a, Result<RedirectAnswer, String>> {
        Box::pin(async move {
            self.opened.fetch_add(1, Ordering::SeqCst);
            self.addresses.lock().unwrap().push(url.clone());
            match self.how {
                Browse::Deny => Err("The sign-in was cancelled in the browser.".to_string()),
                Browse::Nothing => {
                    let started = std::time::Instant::now();
                    loop {
                        if cancel.load(Ordering::SeqCst) {
                            return Err("The sign-in was cancelled.".to_string());
                        }
                        if started.elapsed() > timeout {
                            return Err("The sign-in took too long and was given up. Try again.".to_string());
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
                Browse::Approve => {
                    let url = url.replace("{state}", HOST_STATE);
                    let answer = tokio::task::spawn_blocking(move || get_local(&url)).await.map_err(|e| e.to_string())?;
                    let location = answer.lines().find_map(|l| l.strip_prefix("Location: ")).ok_or_else(|| format!("no redirect from the single sign-on page: {answer}"))?.trim().to_string();
                    let parsed = matrix_sdk::reqwest::Url::parse(&location).map_err(|e| e.to_string())?;
                    let get = |name: &str| parsed.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
                    if get("state").as_deref() != Some(HOST_STATE) {
                        return Err("the state does not match".to_string());
                    }
                    let secret = |v: Option<String>| v.map(|t| ChatSecret::new(&t));
                    Ok(match give {
                        RedirectGive::LoginToken => RedirectAnswer { code: None, state: Some(HOST_STATE.into()), login_token: secret(get("loginToken")), redirect_uri: Some(redirect_of_location(&location)) },
                        _ => RedirectAnswer { code: secret(get("code")), state: Some(HOST_STATE.into()), login_token: None, redirect_uri: Some(redirect_of_location(&location)) },
                    })
                }
            }
        })
    }
}

fn redirect_of_location(location: &str) -> String {
    location.split('?').next().unwrap_or_default().to_string()
}

/// The window's side of a test: a handle on a folder of its own, and every event it saw, as text.
pub(super) struct Window {
    pub(super) handle: MatrixHandle,
    pub(super) seen: Vec<String>,
    pub(super) sessions: Arc<Handover>,
}

impl Window {
    pub(super) fn open(dir: &TestDir, browser: &Arc<Browser>) -> Window {
        Window::open_with(dir, browser, WAIT)
    }

    pub(super) fn open_with(dir: &TestDir, browser: &Arc<Browser>, signin_timeout: Duration) -> Window {
        Window::open_sharing(dir, browser, signin_timeout, Arc::new(Handover::new(Box::new(|_, _, _| {}))))
    }

    /// A window whose sessions are the given ones (a second run on the same folder holds what the first one had).
    pub(super) fn open_sharing(dir: &TestDir, browser: &Arc<Browser>, signin_timeout: Duration, sessions: Arc<Handover>) -> Window {
        let services = Services { sessions: sessions.clone(), browser: browser.clone(), net: Network::open(dir.path().to_path_buf()) };
        let handle = MatrixHandle::spawn(Config::for_test(dir.path().join("matrix"), signin_timeout, services), || {}).unwrap();
        Window { handle, seen: Vec::new(), sessions }
    }

    pub(super) fn next(&mut self) -> Event {
        let event = self.handle.recv_timeout(WAIT).expect("the Matrix thread said nothing");
        self.seen.push(format!("{event:?}"));
        event
    }

    /// Events until one that `pick` takes (the others are dropped, they stay in `seen`).
    pub(super) fn until<T>(&mut self, mut pick: impl FnMut(Event) -> Option<T>) -> T {
        loop {
            let event = self.next();
            if let Some(found) = pick(event) {
                return found;
            }
        }
    }

    fn signed_in(&mut self) -> AccountInfo {
        self.until(|e| match e {
            Event::SignedIn { account, restored: false } => Some(account),
            Event::Failed { message, .. } => panic!("the sign-in failed: {message}"),
            _ => None,
        })
    }

    fn failure(&mut self) -> String {
        self.until(|e| match e {
            Event::Failed { message, .. } => Some(message),
            Event::SignedIn { .. } => panic!("signed in, a failure was expected"),
            _ => None,
        })
    }
}

pub(super) fn root_of(dir: &TestDir) -> Layout {
    Layout::new(dir.path().join("matrix"))
}

/// A sign-in at the pretend server, with the pretend browser approving.
fn signed_in_fixture() -> (TestDir, FakeHomeserver, Arc<Browser>, Window, AccountInfo) {
    let (dir, server, browser) = (TestDir::new("matrix-signin"), FakeHomeserver::start(), Browser::new(Browse::Approve));
    let mut window = Window::open(&dir, &browser);
    window.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    let account = window.signed_in();
    (dir, server, browser, window, account)
}

// spec: CHAT-213, CHAT-005
#[test]
fn chat_213_a_server_without_an_account_service_signs_in_with_its_own_single_sign_on() {
    let (dir, server, browser, mut window, account) = signed_in_fixture();
    assert_eq!((account.user_id.as_str(), account.device_id.as_str(), account.oauth), ("@alice:fake.test", "FAKEDEVICE", false));
    assert!(account.homeserver.starts_with(&server.address()), "{}", account.homeserver);
    assert_eq!(browser.opened(), 1, "the browser was opened once");
    assert!(browser.problems.try_recv().is_err(), "the pretend browser had no problem");
    // the steps: found, the browser, the answer
    assert!(window.seen[0].contains("Discovering"), "{:?}", window.seen);
    assert!(window.seen.iter().any(|e| e.contains("WaitingForBrowser")) && window.seen.iter().any(|e| e.contains("Finishing")), "{:?}", window.seen);
    // the address was the homeserver's single sign-on page, with a redirect to this computer
    let opened = browser.addresses.lock().unwrap()[0].clone();
    assert!(opened.starts_with(&format!("{}/_matrix/client/v3/login/sso/redirect?", server.address())), "{opened}");
    assert!(redirect_of(&opened).starts_with("http://127.0.0.1:"), "{opened}");
    // the stray answers (a wrong state) were ignored: the real login token was used, and the device has the name of Shale
    let logins = server.state.logins.lock().unwrap().clone();
    assert_eq!(logins.len(), 1, "{logins:?}");
    assert_eq!((logins[0]["type"].as_str(), logins[0]["token"].as_str(), logins[0]["initial_device_display_name"].as_str()), (Some("m.login.token"), Some(LOGIN_TOKEN), Some("Shale")));
    // kept: the list without secrets, the store folder, the tokens and the passphrase in the keyring
    let layout = root_of(&dir);
    let record = layout.find("@alice:fake.test").unwrap().unwrap();
    assert_eq!((record.id.as_str(), record.method, record.client_id.as_deref()), (account.id.as_str(), accounts::Method::Sso, None));
    assert!(layout.store_dir(&account.id).is_dir());
    assert_eq!(window.sessions.load(&account.id).unwrap().tokens.access_token, ACCESS);
    assert!(!window.sessions.load(&account.id).unwrap().store_key.is_empty());
    let listed = std::fs::read_to_string(layout.root().join("accounts.json")).unwrap();
    assert!(!listed.contains(ACCESS) && !listed.contains(LOGIN_TOKEN), "{listed}");
    // CHAT-005: nothing the window was told holds a token or the passphrase
    let key = window.sessions.load(&account.id).unwrap().store_key;
    for event in &window.seen {
        assert!(!event.contains(ACCESS) && !event.contains(LOGIN_TOKEN) && !event.contains(&key), "{event}");
    }
    window.handle.send(Command::SignOut { account: account.id });
    window.until(|e| matches!(e, Event::SignedOut { .. }).then_some(()));
}

// spec: CHAT-224
#[test]
fn chat_224_an_account_comes_back_after_a_restart_without_the_browser() {
    let (dir, server, browser, window, account) = signed_in_fixture();
    // what the host holds stays with it when the thread ends
    let sessions = window.sessions.clone();
    drop(window);
    // a new run: the thread starts again on the same folder
    let mut window = Window::open_sharing(&dir, &browser, WAIT, sessions);
    window.handle.send(Command::Restore);
    let restored = window.until(|e| match e {
        Event::SignedIn { account, restored: true } => Some(account),
        Event::RestoreFailed { message, .. } => panic!("{message}"),
        _ => None,
    });
    assert_eq!(restored, account);
    let all = window.until(|e| if let Event::Accounts(all) = e { Some(all) } else { None });
    assert_eq!(all, vec![account.clone()], "the end of the restore lists the accounts");
    window.handle.send(Command::WhoAmI { account: "@alice:fake.test".into() });
    assert_eq!(window.next(), Event::WhoAmI { account: account.id.clone(), user_id: "@alice:fake.test".into(), device_id: "FAKEDEVICE".into() });
    assert_eq!(browser.opened(), 1, "no second sign-in");
    assert_eq!(server.state.logins.lock().unwrap().len(), 1);
    window.handle.send(Command::ListAccounts);
    assert_eq!(window.next(), Event::Accounts(vec![account.clone()]));
    window.handle.send(Command::SignOut { account: account.id });
    window.until(|e| matches!(e, Event::SignedOut { .. }).then_some(()));
}

// spec: CHAT-225
#[test]
fn chat_225_an_account_whose_keyring_entry_is_gone_is_reported_and_can_be_forgotten() {
    let (dir, _server, browser, window, account) = signed_in_fixture();
    let sessions = window.sessions.clone();
    drop(window);
    // the host's keyring has lost it: it hands over nothing
    sessions.clear(&account.id);
    let mut window = Window::open_sharing(&dir, &browser, WAIT, sessions);
    window.handle.send(Command::Restore);
    let failed = window.until(|e| match e {
        Event::RestoreFailed { account, message } => Some((account, message)),
        Event::SignedIn { .. } => panic!("restored without a keyring entry"),
        _ => None,
    });
    assert_eq!(failed.0, account);
    assert!(failed.1.contains("no sign-in"), "{}", failed.1);
    window.handle.send(Command::WhoAmI { account: account.id.clone() });
    assert!(window.failure().contains("no sign-in"));
    window.handle.send(Command::ForgetLocally { account: account.id.clone() });
    assert_eq!(window.until(|e| if let Event::Forgotten { account } = e { Some(account) } else { None }), account);
    assert_eq!(root_of(&dir).accounts().unwrap(), vec![]);
    assert!(!root_of(&dir).store_dir(&account.id).exists());
}

// spec: CHAT-226
#[test]
fn chat_226_sign_out_ends_the_device_on_the_server_and_removes_everything_here() {
    let (dir, server, _browser, mut window, account) = signed_in_fixture();
    window.handle.send(Command::SignOut { account: account.user_id.clone() });
    assert_eq!(window.until(|e| if let Event::SignedOut { account } = e { Some(account) } else { None }), account);
    assert!(server.state.revoked.load(Ordering::SeqCst), "the server ended the session");
    assert!(window.sessions.load(&account.id).is_err(), "the host holds nothing of it any more");
    assert!(!root_of(&dir).store_dir(&account.id).exists(), "the store is gone");
    assert_eq!(root_of(&dir).accounts().unwrap(), vec![], "the account is off the list");
    window.handle.send(Command::SignOut { account: account.id.clone() });
    assert!(window.failure().contains("There is no Matrix account"), "an account that is gone cannot be signed out again");
}

// spec: CHAT-226, CHAT-227
#[test]
fn chat_227_when_the_server_cannot_end_the_session_nothing_is_removed_until_the_account_is_forgotten_locally() {
    let (dir, server, _browser, mut window, account) = signed_in_fixture();
    server.state.logout_fails.store(true, Ordering::Relaxed);
    window.handle.send(Command::SignOut { account: account.id.clone() });
    let message = window.failure();
    assert!(message.contains("Forget locally") && message.contains("Nothing was removed"), "{message}");
    assert_eq!(root_of(&dir).accounts().unwrap().len(), 1);
    assert!(window.sessions.load(&account.id).is_ok() && root_of(&dir).store_dir(&account.id).is_dir());
    // the person gives up on the server
    window.handle.send(Command::ForgetLocally { account: account.id.clone() });
    window.until(|e| matches!(e, Event::Forgotten { .. }).then_some(()));
    assert!(window.sessions.load(&account.id).is_err());
    assert!(!root_of(&dir).store_dir(&account.id).exists());
    assert_eq!(root_of(&dir).accounts().unwrap(), vec![]);
    assert!(!server.state.revoked.load(Ordering::SeqCst), "the server was not asked, its session lives on");
}

// spec: CHAT-226
#[test]
fn chat_226_a_session_the_server_has_forgotten_is_signed_out_without_an_error() {
    let (dir, server, _browser, mut window, account) = signed_in_fixture();
    server.state.revoked.store(true, Ordering::SeqCst);
    window.handle.send(Command::SignOut { account: account.id.clone() });
    window.until(|e| matches!(e, Event::SignedOut { .. }).then_some(()));
    assert_eq!(root_of(&dir).accounts().unwrap(), vec![]);
}

// spec: CHAT-215
#[test]
fn chat_215_a_second_sign_in_waits_its_turn_and_the_first_can_be_cancelled() {
    let (dir, server, browser) = (TestDir::new("matrix-cancel"), FakeHomeserver::start(), Browser::new(Browse::Nothing));
    let mut window = Window::open(&dir, &browser);
    window.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    window.until(|e| matches!(e, Event::SignInProgress { step: SignInStep::WaitingForBrowser { .. } }).then_some(()));
    window.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    assert!(window.failure().contains("already waiting"));
    window.handle.send(Command::CancelSignIn);
    assert!(window.failure().contains("cancelled"));
    assert_eq!(browser.opened(), 1);
    // nothing of the account is left: no store folder, no list entry
    assert_eq!(root_of(&dir).accounts().unwrap(), vec![]);
    let folders = std::fs::read_dir(root_of(&dir).root()).map(|d| d.filter_map(Result::ok).filter(|e| e.path().is_dir()).count()).unwrap_or(0);
    assert_eq!(folders, 0, "the store of the failed sign-in was removed");
    // and the next sign-in is possible
    window.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    window.until(|e| matches!(e, Event::SignInProgress { step: SignInStep::WaitingForBrowser { .. } }).then_some(()));
    window.handle.send(Command::CancelSignIn);
    assert!(window.failure().contains("cancelled"));
}

// spec: CHAT-215
#[test]
fn chat_215_a_no_in_the_browser_and_a_browser_that_never_answers_end_with_a_message() {
    let (dir, server, browser) = (TestDir::new("matrix-deny"), FakeHomeserver::start(), Browser::new(Browse::Deny));
    let mut window = Window::open(&dir, &browser);
    window.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    assert!(window.failure().contains("cancelled in the browser"));
    assert_eq!(root_of(&dir).accounts().unwrap(), vec![]);
    let silent = Browser::new(Browse::Nothing);
    let mut impatient = Window::open_with(&dir, &silent, Duration::from_millis(400));
    impatient.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    assert!(impatient.failure().contains("took too long"));
    assert!(server.state.logins.lock().unwrap().is_empty(), "no login was made");
}

// spec: CHAT-213
#[test]
fn chat_213_a_server_with_no_browser_sign_in_is_refused_in_words_and_leaves_nothing() {
    let (dir, server) = (TestDir::new("matrix-passwords"), FakeHomeserver::start());
    server.state.password_only.store(true, Ordering::Relaxed);
    let browser = Browser::new(Browse::Approve);
    let mut window = Window::open(&dir, &browser);
    window.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    let message = window.failure();
    assert!(message.contains("no sign-in with a browser") && message.contains("passwords"), "{message}");
    assert_eq!(browser.opened(), 0);
    let folders = std::fs::read_dir(root_of(&dir).root()).map(|d| d.filter_map(Result::ok).filter(|e| e.path().is_dir()).count()).unwrap_or(0);
    assert_eq!(folders, 0);
}

// spec: CHAT-201
#[test]
fn chat_201_a_wrong_target_is_refused_before_anything_is_made() {
    let dir = TestDir::new("matrix-target");
    let browser = Browser::new(Browse::Nothing);
    let mut window = Window::open(&dir, &browser);
    for bad in ["", "http://matrix.example.org", "not a server", "https://user:pw@example.org"] {
        window.handle.send(Command::SignIn { account: None, target: bad.into(), legacy: false });
        assert!(!window.failure().is_empty(), "{bad:?}");
    }
    assert!(!root_of(&dir).root().exists(), "nothing was made on disk");
    // a server that does not exist: told in words
    window.handle.send(Command::SignIn { account: None, target: PretendServer::closed_address(), legacy: false });
    assert!(window.failure().starts_with("Could not reach a Matrix server at"));
}

/// Sessions that cannot be kept: a keyring that refuses.
struct NoKeyring;

impl Sessions for NoKeyring {
    fn available(&self) -> bool {
        false
    }
    fn load(&self, _: &str) -> Result<super::sessions::Session, String> {
        Err("none".into())
    }
    fn save(&self, _: &str, _: Option<&str>, _: &super::sessions::Session) -> Result<(), String> {
        Err("none".into())
    }
    fn clear(&self, _: &str) {}
}

// spec: CHAT-230
#[test]
fn chat_230_without_a_keyring_nothing_is_signed_in() {
    let dir = TestDir::new("matrix-nokeyring");
    let (events, seen) = std::sync::mpsc::channel();
    let services = Services { sessions: Arc::new(NoKeyring), browser: Browser::new(Browse::Nothing), net: Network::open(dir.path().to_path_buf()) };
    let hub = hub::Hub::new(Layout::new(dir.path().join("matrix")), hub::Out { events, notify: Arc::new(|| {}) }, services, WAIT, true);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(hub.sign_in(None, "example.org", false));
    assert_eq!(seen.try_recv().unwrap(), Event::Failed { command: "sign in", message: signin::NO_KEYRING.to_string() });
    assert!(!dir.path().join("matrix").exists());
}

// spec: CHAT-005
#[test]
fn chat_005_what_is_printed_of_a_sign_in_holds_no_secret_and_no_query() {
    let step = SignInStep::WaitingForBrowser { url: "https://auth.example.org/authorize?client_id=C&state=STATE-SECRET&code_challenge=CHALLENGE".to_string() };
    let shown = format!("{step:?} {:?}", Event::SignInProgress { step: step.clone() });
    assert!(shown.contains("auth.example.org"), "{shown}");
    assert!(!shown.contains("STATE-SECRET") && !shown.contains("CHALLENGE") && !shown.contains("client_id"), "{shown}");
    let tokens = matrix_sdk::SessionTokens { access_token: "ACCESS-SECRET".into(), refresh_token: Some("REFRESH-SECRET".into()) };
    let shown = format!("{tokens:?}");
    assert!(!shown.contains("SECRET"), "{shown}");
    assert_eq!(format!("{:?} {:?} {:?}", SignInStep::Discovering, SignInStep::Finishing, SignInStep::ClientRegistered { reused: true }), "Discovering Finishing ClientRegistered { reused: true }");
}

// spec: CHAT-004, CHAT-215
#[test]
fn chat_215_dropping_the_handle_ends_a_sign_in_that_waits_for_the_browser() {
    let (dir, server, browser) = (TestDir::new("matrix-drop"), FakeHomeserver::start(), Browser::new(Browse::Nothing));
    let mut window = Window::open(&dir, &browser);
    window.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    window.until(|e| matches!(e, Event::SignInProgress { step: SignInStep::WaitingForBrowser { .. } }).then_some(()));
    let started = std::time::Instant::now();
    drop(window);
    assert!(started.elapsed() < Duration::from_secs(10), "the end did not wait for the person, who has five minutes");
}

// spec: CHAT-227
// proves on Windows, which refuses to remove a folder with a file open that was shared without the right to delete (as the SDK's
// SQLite files are): the removal waits on the runtime for the file to be closed, and a store that stays is noted for the next start
#[cfg(windows)]
#[test]
fn chat_227_a_store_with_an_open_file_is_noted_for_the_next_start_and_removed_there() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TestDir::new("matrix-store-open");
    let layout = root_of(&dir);
    std::fs::create_dir_all(layout.store_dir("a1")).unwrap();
    // read and write shared, delete not: how SQLite opens its files
    let held = std::fs::OpenOptions::new().write(true).create(true).truncate(false).share_mode(3).open(layout.store_dir("a1").join("x.sqlite3")).unwrap();
    let services = Services { sessions: Arc::new(NoKeyring), browser: Browser::new(Browse::Nothing), net: Network::open(dir.path().to_path_buf()) };
    let hub = hub::Hub::new(layout.clone(), hub::Out { events: std::sync::mpsc::channel().0, notify: Arc::new(|| {}) }, services, WAIT, false);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let message = runtime.block_on(hub.remove_store("a1")).unwrap_err();
    assert!(message.contains("tries again when it starts next"), "{message}");
    assert!(layout.store_dir("a1").is_dir() && layout.root().join("a1.remove").exists(), "the store stays, and the removal is noted");
    assert_eq!(layout.finish_pending_removals().len(), 1, "a start while the file is open cannot remove it either, and says so");
    drop(held);
    assert!(layout.finish_pending_removals().is_empty());
    assert!(!layout.store_dir("a1").exists() && !layout.root().join("a1.remove").exists(), "the next start removes it");
}
