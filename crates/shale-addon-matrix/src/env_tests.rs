//! The `matrix_env` suite (CHAT-240, DEV-005, ADR-0045): the sign-in against the real servers of the Matrix test
//! stack on the homelab, which is not a podman stack of `tests/` but one persistent stack on the LAN: Synapse
//! (`matrix-test.home.rabalyn.de`), its account service MAS (`auth-test.home.rabalyn.de`) and the identity provider
//! Keycloak (`sso-test.home.rabalyn.de`, realm `shale-test`, the users alice, bob and carol). The tests are ignored
//! unless asked for:
//!
//! ```text
//! . ~/.config/shale-test/matrix-env.env      # the servers and the test accounts (never committed, never printed)
//! cargo test -- --ignored matrix_env --test-threads=1
//! .forgejo/scripts/env-tests.sh run          # with SHALE_ENV_TESTS_SUITES=matrix_env: the way the CI runs it
//! ```
//!
//! The script also exports `SHALE_MATRIX_TEST_ENV_FILE` and `SHALE_MATRIX_TEST_CONFIG_DIR`, the files it sourced, which the
//! seeding tool reads as its defaults (#975); by hand, set them when the files are not in `~/.config/shale-test`.
//!
//! The variables are `SHALE_MATRIX_TEST_HOMESERVER`, `_SERVER_NAME`, `_ALICE_USER`, `_ALICE_PASSWORD` and the same
//! for BOB. Without them (or without `curl`) a test says "SKIPPED" and ends: the suite is for the owner's network.
//!
//! No person clicks here: the headless "browser" of `headless.rs` does what a person does in the browser,
//! through the real pages of MAS and Keycloak. The system keyring of these tests is the pretend one in memory
//! (`secrets`, as in every test), so they run on a machine without a Secret Service too.
//!
//! **Every test signs out the device it made**, also when it fails (`Signed`'s drop): the devices must not pile up on
//! the shared stack. The seeding devices SEEDALICE, SEEDBOB and SEEDCAROL are never touched: the tests never name a
//! device, they only end the ones their own sign-in created.

use super::accounts::{self, Method};
use super::browser::Browser as BrowserSeam;
use super::headless::HeadlessBrowser;
use super::hub::{Hub, Out};
use super::net::BoxFuture;
use super::sessions::{Handover, Sessions};
use super::signin_tests::{root_of, Window};
use super::*;
use crate::model::{ChatUpdate, EventItem, Pagination, RoomDiff, RoomSummary, TimelineDiff};
use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::{AuthSession, SessionMeta};
use shale_source_protocol::{ChatSecret, RedirectAnswer, RedirectGive};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use test_dir::TestDir;

/// How long a sign-in through the real pages may take.
const SIGN_IN: Duration = Duration::from_secs(120);

/// The test stack's names and the accounts, from the environment.
struct Env {
    server_name: String,
    homeserver: String,
    alice: (String, String),
    bob: (String, String),
}

impl Env {
    fn user_id(&self, user: &(String, String)) -> String {
        format!("@{}:{}", user.0, self.server_name)
    }
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// What the person does at the browser, shared by the browser of every window of a test (the suite runs on one test thread).
struct People {
    /// Whom the next page of the account service signs in, and whether anybody does.
    person: Mutex<(String, String)>,
    approves: AtomicBool,
    opened: AtomicUsize,
    addresses: Mutex<Vec<String>>,
    problem: Mutex<std::sync::mpsc::Sender<String>>,
}

fn people() -> &'static Arc<People> {
    static PEOPLE: std::sync::OnceLock<Arc<People>> = std::sync::OnceLock::new();
    PEOPLE.get_or_init(|| {
        Arc::new(People { person: Mutex::new((String::new(), String::new())), approves: AtomicBool::new(true), opened: AtomicUsize::new(0), addresses: Mutex::new(Vec::new()), problem: Mutex::new(std::sync::mpsc::channel().0) })
    })
}

/// The program's browser of these tests (the crate's [`BrowserSeam`]): it reserves a loopback address, hands the sign-in address to the headless
/// browser of `headless.rs`, and gives the answer that reaches the loopback address, as the window's browser does.
struct LiveBrowser {
    listener: Mutex<Option<std::net::TcpListener>>,
}

impl LiveBrowser {
    fn new() -> Arc<LiveBrowser> {
        Arc::new(LiveBrowser { listener: Mutex::new(None) })
    }
}

/// The answer of the loopback address: its query, once a request with the right `state` came (the others are answered "no" and ignored).
fn wait_at(listener: std::net::TcpListener, state: &str, cancel: &AtomicBool, timeout: Duration) -> Result<Vec<(String, String)>, String> {
    use std::io::{Read, Write};
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err("The sign-in was cancelled.".to_string());
        }
        if Instant::now() > deadline {
            return Err("The sign-in took too long and was given up. Try again.".to_string());
        }
        let Ok((mut stream, _)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).is_ok_and(|n| n == 1) {
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        let target = head.split_whitespace().nth(1).unwrap_or("/").to_string();
        let query: Vec<(String, String)> = matrix_sdk::reqwest::Url::parse(&format!("http://127.0.0.1{target}")).map(|u| u.query_pairs().into_owned().collect()).unwrap_or_default();
        let ours = query.iter().any(|(k, v)| k == "state" && v == state);
        let (status, text) = if ours { ("200 OK", "Shale has the answer: you can close this page.") } else { ("400 Bad Request", "not the answer of this sign-in") };
        let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
        if ours {
            return Ok(query);
        }
    }
}

impl BrowserSeam for LiveBrowser {
    fn redirect_uri(&self) -> Result<String, String> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        *self.listener.lock().unwrap() = Some(listener);
        Ok(format!("http://127.0.0.1:{port}/"))
    }

    fn open_and_give<'a>(&'a self, url: String, give: RedirectGive, cancel: Arc<AtomicBool>, timeout: Duration) -> BoxFuture<'a, Result<RedirectAnswer, String>> {
        Box::pin(async move {
            let people = people().clone();
            people.opened.fetch_add(1, Ordering::SeqCst);
            let listener = self.listener.lock().unwrap().take().ok_or_else(|| "no loopback address was reserved".to_string())?;
            let port = listener.local_addr().map_err(|e| e.to_string())?.port();
            let redirect = format!("http://127.0.0.1:{port}/");
            let state = "SHALE-TEST-STATE".to_string();
            let url = url.replace("{state}", &state);
            people.addresses.lock().unwrap().push(url.clone());
            if people.approves.load(Ordering::SeqCst) {
                let ((user, password), problem) = (people.person.lock().unwrap().clone(), people.problem.lock().unwrap().clone());
                let visit_url = url.clone();
                // the listener is waited on below: the page work must not wait for it
                std::thread::spawn(move || {
                    if let Err(message) = HeadlessBrowser::new(&user, &password).visit(&visit_url) {
                        let _ = problem.send(message);
                    }
                });
            }
            let query = tokio::task::spawn_blocking(move || wait_at(listener, &state, &cancel, timeout)).await.map_err(|e| e.to_string())??;
            let get = |name: &str| query.iter().find(|(k, _)| k == name).map(|(_, v)| ChatSecret::new(v));
            if query.iter().any(|(k, _)| k == "error") {
                return Err("The sign-in was cancelled in the browser.".to_string());
            }
            Ok(match give {
                RedirectGive::LoginToken => RedirectAnswer { code: None, state: Some("SHALE-TEST-STATE".into()), login_token: get("loginToken"), redirect_uri: Some(redirect) },
                _ => RedirectAnswer { code: get("code"), state: Some("SHALE-TEST-STATE".into()), login_token: None, redirect_uri: Some(redirect) },
            })
        })
    }
}

/// The stack of this run with the headless browser at work, or None (and a message) where the suite cannot run.
struct Stack {
    env: Env,
    people: Arc<People>,
    problems: std::sync::mpsc::Receiver<String>,
}

impl Stack {
    fn up() -> Option<Stack> {
        let (Some(server_name), Some(homeserver)) = (var("SHALE_MATRIX_TEST_SERVER_NAME"), var("SHALE_MATRIX_TEST_HOMESERVER")) else {
            eprintln!("SKIPPED: matrix_env needs SHALE_MATRIX_TEST_SERVER_NAME and SHALE_MATRIX_TEST_HOMESERVER (source ~/.config/shale-test/matrix-env.env): the Matrix sign-in was NOT tested against a real server");
            return None;
        };
        let account = |who: &str| var(&format!("SHALE_MATRIX_TEST_{who}_USER")).zip(var(&format!("SHALE_MATRIX_TEST_{who}_PASSWORD")));
        let (Some(alice), Some(bob)) = (account("ALICE"), account("BOB")) else {
            eprintln!("SKIPPED: matrix_env needs the test accounts of alice and bob in SHALE_MATRIX_TEST_*_USER and _PASSWORD: the Matrix sign-in was NOT tested against a real server");
            return None;
        };
        if !HeadlessBrowser::available() {
            eprintln!("SKIPPED: matrix_env needs curl for its headless browser: the Matrix sign-in was NOT tested against a real server");
            return None;
        }
        let people = people().clone();
        let (problem, problems) = std::sync::mpsc::channel();
        *people.problem.lock().unwrap() = problem;
        *people.person.lock().unwrap() = alice.clone();
        people.approves.store(true, Ordering::SeqCst);
        people.opened.store(0, Ordering::SeqCst);
        people.addresses.lock().unwrap().clear();
        Some(Stack { env: Env { server_name, homeserver, alice, bob }, people, problems })
    }

    fn as_user(&self, user: &(String, String)) {
        *self.people.person.lock().unwrap() = user.clone();
    }

    fn opened(&self) -> usize {
        self.people.opened.load(Ordering::SeqCst)
    }

    fn approves(&self, yes: bool) {
        self.people.approves.store(yes, Ordering::SeqCst);
    }

    fn addresses(&self) -> Vec<String> {
        self.people.addresses.lock().unwrap().clone()
    }

    /// Sign `user` in (their ID is the target unless `target` says otherwise) and wait for the end. Panics with the
    /// reason when it fails, and with the headless browser's own message when that failed first.
    fn sign_in(&self, signed: &mut Signed, user: &(String, String), target: Option<&str>, legacy: bool) -> AccountInfo {
        self.as_user(user);
        let target = target.map(str::to_string).unwrap_or_else(|| self.env.user_id(user));
        signed.window.handle.send(Command::SignIn { account: None, target, legacy });
        let deadline = Instant::now() + test_dir::HANG_GUARD;
        while Instant::now() < deadline {
            if let Ok(problem) = self.problems.try_recv() {
                panic!("the headless browser: {problem}");
            }
            let Some(event) = signed.window.handle.recv_timeout(Duration::from_millis(250)) else { continue };
            signed.window.seen.push(format!("{event:?}"));
            match event {
                Event::SignedIn { account, restored: false } => {
                    signed.accounts.push(account.id.clone());
                    return account;
                }
                Event::Failed { message, .. } => panic!("the sign-in failed: {message}"),
                _ => {}
            }
        }
        panic!("the sign-in did not end within the guard against a hang; events: {:?}", signed.window.seen);
    }
}

/// A window with the accounts that were signed in through it: dropping it signs them out on the server (a failed test too).
struct Signed {
    window: Window,
    accounts: Vec<String>,
    /// Every access token the helper handed to the host to keep (a refresh makes a new one), in the order they came.
    saved: Arc<Mutex<Vec<String>>>,
}

/// A window on `dir` with the headless browser, over the sessions the host would hold (a second window on the same folder shares them).
fn window_on(dir: &TestDir, sessions: Arc<Handover>) -> Window {
    Window::open_with_seam(dir, LiveBrowser::new(), SIGN_IN, sessions)
}

fn new_sessions() -> Arc<Handover> {
    Arc::new(Handover::new(Box::new(|_, _, _| super::sessions::kept())))
}

impl Signed {
    fn open(dir: &TestDir) -> Signed {
        let saved = Arc::new(Mutex::new(Vec::new()));
        let log = saved.clone();
        let sessions = Arc::new(Handover::new(Box::new(move |_, _, session| {
            log.lock().unwrap_or_else(|e| e.into_inner()).push(session.tokens.access_token.clone());
            super::sessions::kept()
        })));
        Signed { window: window_on(dir, sessions), accounts: Vec::new(), saved }
    }

    /// A new run of the program on the same folder: the thread ends and a new one starts, holding what the host held.
    fn restart(&mut self, dir: &TestDir) {
        let sessions = self.window.sessions.clone();
        self.window = window_on(dir, sessions);
    }

    /// Sign an account out (as the test's subject) and wait for the answer.
    fn sign_out(&mut self, account: &str) {
        self.window.handle.send(Command::SignOut { account: account.to_string() });
        self.window.until(|e| match e {
            Event::SignedOut { .. } => Some(()),
            Event::Failed { message, .. } => panic!("the sign-out failed: {message}"),
            _ => None,
        });
        self.accounts.retain(|a| a != account);
    }
}

impl Drop for Signed {
    fn drop(&mut self) {
        for account in std::mem::take(&mut self.accounts) {
            self.window.handle.send(Command::SignOut { account });
            // the answer decides nothing here: the test's own result is the one that counts
            let _ = self.window.handle.recv_timeout(test_dir::HANG_GUARD);
        }
    }
}

/// A runtime of this thread, for the checks that use the SDK on their own.
fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

/// Is a token still accepted by the homeserver? A bare client with nothing but the token (no store, no refresh).
fn token_works(homeserver: &str, session: AuthSession) -> Result<bool, String> {
    runtime().block_on(async {
        let client = matrix_sdk::Client::builder().homeserver_url(homeserver).build().await.map_err(|e| e.to_string())?;
        client.restore_session(session).await.map_err(|e| e.to_string())?;
        match client.whoami().await {
            Ok(_) => Ok(true),
            Err(e) if matches!(e.client_api_error_kind(), Some(ErrorKind::UnknownToken(_))) => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    })
}

/// Whether the server comes to refuse a session whose sign-out it has confirmed. Synapse has been seen to accept the token once more right after its answer to
/// the logout, also to a bare SDK client (#1243), so it is asked until it refuses; one that it goes on accepting is `false`.
fn comes_to_refuse(homeserver: &str, session: &AuthSession) -> bool {
    let end = Instant::now() + test_dir::HANG_GUARD;
    let mut accepted = 0;
    while token_works(homeserver, session.clone()).unwrap() {
        accepted += 1;
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if accepted > 0 {
        eprintln!("the server accepted the token {accepted} more time(s) after it had confirmed the sign-out (#1243)");
    }
    true
}

/// The tokens of a signed-in account as a session of the bare SDK, the way the account signed in.
fn session_of(layout: &accounts::Layout, sessions: &Handover, id: &str) -> AuthSession {
    let record = layout.find(id).unwrap().unwrap();
    let tokens = sessions.load(&record.id).unwrap().tokens;
    let meta = SessionMeta { user_id: matrix_sdk::ruma::UserId::parse(&record.user_id).unwrap(), device_id: record.device_id.as_str().into() };
    match record.method {
        Method::OAuth => AuthSession::OAuth(Box::new(OAuthSession { client_id: ClientId::new(record.client_id.clone().unwrap()), user: UserSession { meta, tokens } })),
        Method::Sso => AuthSession::Matrix(MatrixSession { meta, tokens }),
    }
}

/// The same session with another access token (a token that an earlier refresh replaced).
fn with_access(session: &AuthSession, access_token: &str) -> AuthSession {
    let mut session = session.clone();
    match &mut session {
        AuthSession::OAuth(oauth) => oauth.user.tokens.access_token = access_token.to_string(),
        AuthSession::Matrix(matrix) => matrix.tokens.access_token = access_token.to_string(),
        _ => unreachable!("Shale signs in with OAuth or a login token only"),
    }
    session
}

fn access_of(session: &AuthSession) -> String {
    match session {
        AuthSession::OAuth(oauth) => oauth.user.tokens.access_token.clone(),
        AuthSession::Matrix(matrix) => matrix.tokens.access_token.clone(),
        _ => unreachable!("Shale signs in with OAuth or a login token only"),
    }
}

/// After a sign-out the server accepts none of the access tokens the account ever had (CHAT-226, CHAT-562). The client renews its access
/// token by itself (`handle_refresh_tokens`) and the server may keep an earlier one valid for a while, so the check covers the token read
/// at the sign-in (`first`), the one read right before the sign-out (`last`) and every one the helper handed to the host in between.
/// The message counts the refreshes, so a failure says whether a renewal was in the way.
fn assert_all_tokens_revoked(homeserver: &str, signed: &Signed, first: &AuthSession, last: &AuthSession) {
    let mut tokens = vec![access_of(first)];
    let saved = signed.saved.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for token in saved.into_iter().chain([access_of(last)]) {
        if !tokens.contains(&token) {
            tokens.push(token);
        }
    }
    let refreshes = tokens.len() - 1;
    let last_token = access_of(last);
    let accepted: Vec<String> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| !comes_to_refuse(homeserver, &with_access(last, token)))
        .map(|(n, token)| format!("token {} of {}{}", n + 1, tokens.len(), if *token == last_token { " (the one read right before the sign-out)" } else { "" }))
        .collect();
    assert!(accepted.is_empty(), "the server still accepts after the sign-out: {accepted:?}; {refreshes} refresh(es) of the access token happened since the sign-in");
}

/// The client IDs of the list, one per account service.
fn cached_client_ids(layout: &accounts::Layout) -> Vec<String> {
    let text = std::fs::read_to_string(records_file(layout, "clients")).unwrap_or_default();
    serde_json::from_str::<std::collections::BTreeMap<String, String>>(&text).unwrap_or_default().into_values().collect()
}

/// Where the tests' store of the lists keeps a document.
fn records_file(layout: &accounts::Layout, document: &str) -> std::path::PathBuf {
    layout.root().parent().unwrap().join(format!("records-{document}.json"))
}

/// What the account has on disk and in what the host holds after a sign-out: nothing.
fn assert_gone(layout: &accounts::Layout, sessions: &Handover, id: &str) {
    assert!(sessions.load(id).is_err(), "the host holds nothing of the account any more");
    assert!(!layout.store_dir(id).exists(), "the store folder is gone");
    assert_eq!(layout.find(id).unwrap(), None, "the account is off the list");
}
// spec: CHAT-210, CHAT-212, CHAT-222, CHAT-230, CHAT-005, EXT-183
// spec: CHAT-210, CHAT-212, CHAT-222, CHAT-230, CHAT-005
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_oauth_sign_in_through_the_account_service_and_client_id_reuse() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-oauth");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);

    let account = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    assert!(account.oauth, "the server has an account service: OAuth 2.0");
    assert_eq!(account.user_id, stack.env.user_id(&stack.env.alice));
    assert!(!account.device_id.is_empty());
    assert_eq!(account.homeserver.trim_end_matches('/'), stack.env.homeserver.trim_end_matches('/'));
    // the steps: the server was found, Shale registered, the browser opened with an https address, the answer came
    let steps = signed.window.seen.join(" ");
    assert!(steps.contains("Discovering") && steps.contains("ClientRegistered { reused: false }") && steps.contains("WaitingForBrowser") && steps.contains("Finishing"), "{steps}");
    let address = stack.addresses()[0].clone();
    let address = matrix_sdk::reqwest::Url::parse(&address).unwrap();
    assert_eq!(address.scheme(), "https");
    let query: std::collections::HashMap<_, _> = address.query_pairs().into_owned().collect();
    assert_eq!(query["response_type"], "code");
    assert_eq!(query["code_challenge_method"], "S256", "PKCE");
    assert!(query["redirect_uri"].starts_with("http://127.0.0.1:"), "the one http address is the one on this computer");
    assert!(query["scope"].contains("urn:matrix:client:device:") && !query["state"].is_empty());
    assert_eq!(query["login_hint"], format!("mxid:{}", account.user_id), "the user ID that was typed is a hint for the login page");
    // kept: the list (without secrets), the encrypted store, the secrets in the keyring
    let record = layout.find(&account.id).unwrap().unwrap();
    assert_eq!(record.method, Method::OAuth);
    let client_id = record.client_id.clone().unwrap();
    assert!(layout.store_dir(&account.id).is_dir() && std::fs::read_dir(layout.store_dir(&account.id)).unwrap().count() > 0);
    let held = signed.window.sessions.load(&account.id).unwrap();
    let (tokens, key) = (held.tokens, held.store_key);
    assert!(!tokens.access_token.is_empty() && tokens.refresh_token.is_some(), "an access token and a refresh token");
    let listed = std::fs::read_to_string(records_file(&layout, "accounts")).unwrap() + std::fs::read_to_string(records_file(&layout, "clients")).unwrap().as_str();
    assert!(!listed.contains(&tokens.access_token) && !listed.contains(&key), "no secret in a file");
    for event in &signed.window.seen {
        assert!(!event.contains(&tokens.access_token) && !event.contains(&key), "no secret in an event");
    }
    // the server knows who this is
    signed.window.handle.send(Command::WhoAmI { account: account.user_id.clone() });
    assert_eq!(signed.window.next(), Event::WhoAmI { account: account.id.clone(), user_id: account.user_id.clone(), device_id: account.device_id.clone() });
    // the client ID was kept for the account service
    assert_eq!(cached_client_ids(&layout), vec![client_id.clone()], "the client ID of the account service is cached, once");

    // after a sign-out the device is gone, and a second sign-in does not register Shale again
    signed.sign_out(&account.id);
    assert_gone(&layout, &signed.window.sessions, &account.id);
    assert_eq!(cached_client_ids(&layout), vec![client_id.clone()], "the client ID outlives the account");
    let again = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    assert_ne!(again.device_id, account.device_id, "a new device");
    assert!(signed.window.seen.iter().filter(|e| e.contains("ClientRegistered { reused: true }")).count() == 1, "the second sign-in reused the client ID: {:?}", signed.window.seen);
    assert_eq!(layout.find(&again.id).unwrap().unwrap().client_id.as_deref(), Some(client_id.as_str()));
    signed.sign_out(&again.id);
}

// spec: CHAT-224, CHAT-230
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_two_accounts_come_back_after_a_restart_without_the_browser() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-restore");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    let bob = stack.sign_in(&mut signed, &stack.env.bob, None, false);
    assert_ne!(alice.id, bob.id);
    assert_eq!(stack.opened(), 2);

    // a new run of the program: the thread ends and a new one starts on the same folder
    signed.restart(&dir);
    signed.window.handle.send(Command::Restore);
    let mut restored = Vec::new();
    let all = signed.window.until(|e| match e {
        Event::SignedIn { account, restored: true } => {
            restored.push(account);
            None
        }
        Event::RestoreFailed { message, .. } => panic!("{message}"),
        Event::Accounts(all) => Some(all),
        _ => None,
    });
    assert_eq!(restored, vec![alice.clone(), bob.clone()], "both accounts, in the order they signed in");
    assert_eq!(all, restored);
    assert_eq!(stack.opened(), 2, "the browser was not opened again");
    // the restored clients work against the server
    for account in [&alice, &bob] {
        signed.window.handle.send(Command::WhoAmI { account: account.id.clone() });
        assert_eq!(signed.window.next(), Event::WhoAmI { account: account.id.clone(), user_id: account.user_id.clone(), device_id: account.device_id.clone() });
    }
    signed.sign_out(&alice.id);
    signed.sign_out(&bob.id);
}

// spec: CHAT-223
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_a_refreshed_token_is_saved_and_the_saved_session_works() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-refresh");
    let layout = root_of(&dir);
    let (events, seen) = std::sync::mpsc::channel();
    let sessions = new_sessions();
    let services = |sessions: &Arc<Handover>| Services { sessions: sessions.clone(), browser: LiveBrowser::new(), net: Network::open(dir.path().to_path_buf()), records: crate::testkit::records(dir.path()) };
    let hub = Hub::new(layout.clone(), Out { events, notify: Arc::new(|| {}) }, services(&sessions), SIGN_IN, true);
    let rt = runtime();
    // the sign-in runs on this thread: the headless browser works on threads of its own
    let target = stack.env.user_id(&stack.env.alice);
    stack.as_user(&stack.env.alice);
    let signed_in = rt.block_on(async {
        hub.sign_in(None, &target, false).await;
        seen.try_iter().find_map(|e| match e {
            Event::SignedIn { account, .. } => Some(account),
            Event::Failed { message, .. } => panic!("the sign-in failed: {message} (the browser: {:?})", stack.problems.try_recv()),
            _ => None,
        })
    });
    let account = signed_in.expect("signed in");
    let before = sessions.load(&account.id).unwrap().tokens;
    let outcome = rt.block_on(async {
        let record = layout.find(&account.id).unwrap().unwrap();
        let client = hub.client_of(&record).await.unwrap();
        client.refresh_access_token().await.map_err(|e| e.to_string())?;
        // the watcher of the hub writes the new tokens; give it its turn
        for _ in 0..500 {
            if sessions.load(&account.id).unwrap().tokens != before {
                return Ok(());
            }
            tokio::task::yield_now().await;
            std::thread::sleep(Duration::from_millis(20));
        }
        Err("the refreshed tokens were not saved".to_string())
    });
    let after = sessions.load(&account.id).unwrap().tokens;
    let verdict = outcome.and_then(|()| {
        assert_ne!(after.access_token, before.access_token, "a new access token");
        assert_ne!(after.refresh_token, before.refresh_token, "the refresh token is rotated: the old one is dead");
        // a run that starts from the saved tokens alone (a new hub, nothing in memory) is signed in
        let (events, _seen) = std::sync::mpsc::channel();
        let next_run = Hub::new(layout.clone(), Out { events, notify: Arc::new(|| {}) }, services(&sessions), SIGN_IN, true);
        let record = layout.find(&account.id).unwrap().unwrap();
        rt.block_on(next_run.whoami(&record)).map(|(user_id, _)| assert_eq!(user_id, account.user_id))
    });
    // end the device whatever came out
    let record = layout.find(&account.id).unwrap().unwrap();
    let ended = rt.block_on(hub.sign_out(&record));
    verdict.unwrap();
    ended.unwrap();
    assert_gone(&layout, &sessions, &account.id);
}

// spec: CHAT-213, CHAT-562
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_legacy_single_sign_on_through_the_homeserver() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-sso");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    // "legacy" asks for m.login.sso although the server has an account service (it offers both)
    let account = stack.sign_in(&mut signed, &stack.env.alice, Some(&stack.env.server_name), true);
    assert!(!account.oauth, "signed in with m.login.sso and a login token");
    assert_eq!(account.user_id, stack.env.user_id(&stack.env.alice));
    let steps = signed.window.seen.join(" ");
    assert!(!steps.contains("ClientRegistered"), "no OAuth registration on this path: {steps}");
    let address = stack.addresses()[0].clone();
    assert!(address.contains("/login/sso/redirect?") && address.starts_with("https://"), "{address}");
    assert!(address.contains("redirectUrl=http%3A%2F%2F127.0.0.1%3A"), "the answer goes to this computer: {address}");
    let record = layout.find(&account.id).unwrap().unwrap();
    assert_eq!((record.method, record.client_id.as_deref()), (Method::Sso, None));
    signed.window.handle.send(Command::WhoAmI { account: account.id.clone() });
    assert_eq!(signed.window.next(), Event::WhoAmI { account: account.id.clone(), user_id: account.user_id.clone(), device_id: account.device_id.clone() });
    // the server ends this one's device, and the token is dead
    let first = session_of(&layout, &signed.window.sessions, &account.id);
    assert!(token_works(&stack.env.homeserver, first.clone()).unwrap());
    let last = session_of(&layout, &signed.window.sessions, &account.id);
    signed.sign_out(&account.id);
    assert_gone(&layout, &signed.window.sessions, &account.id);
    assert_all_tokens_revoked(&stack.env.homeserver, &signed, &first, &last);
}

// spec: CHAT-226, CHAT-562
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_sign_out_revokes_the_session_on_the_server() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-signout");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    let account = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    let first = session_of(&layout, &signed.window.sessions, &account.id);
    assert!(token_works(&stack.env.homeserver, first.clone()).unwrap(), "the token works before the sign-out");
    // read the tokens again right before the sign-out: a refresh since the sign-in made the first ones the previous tokens
    let last = session_of(&layout, &signed.window.sessions, &account.id);
    signed.sign_out(&account.id);
    assert_gone(&layout, &signed.window.sessions, &account.id);
    assert_all_tokens_revoked(&stack.env.homeserver, &signed, &first, &last);
    signed.window.handle.send(Command::ListAccounts);
    assert_eq!(signed.window.next(), Event::Accounts(vec![]));
}

// spec: CHAT-227
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_forgetting_locally_leaves_the_session_on_the_server() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-forget");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    let account = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    let session = session_of(&layout, &signed.window.sessions, &account.id);
    signed.window.handle.send(Command::ForgetLocally { account: account.id.clone() });
    signed.window.until(|e| matches!(e, Event::Forgotten { .. }).then_some(()));
    signed.accounts.clear();
    assert_gone(&layout, &signed.window.sessions, &account.id);
    // the server was not asked: the token still works; this test ends the device itself with the saved token
    let works = token_works(&stack.env.homeserver, session.clone());
    let ended = runtime().block_on(async {
        let client = matrix_sdk::Client::builder().homeserver_url(&stack.env.homeserver).build().await.map_err(|e| e.to_string())?;
        client.restore_session(session.clone()).await.map_err(|e| e.to_string())?;
        client.logout().await.map_err(|e| e.to_string())
    });
    assert!(works.unwrap(), "the session lives on at the server");
    ended.unwrap();
    assert!(comes_to_refuse(&stack.env.homeserver, &session), "the server refuses the token after the sign-out");
}

// spec: CHAT-215
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_a_cancelled_sign_in_leaves_no_device_and_no_files() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-cancel");
    let mut signed = Signed::open(&dir);
    stack.approves(false);
    signed.window.handle.send(Command::SignIn { account: None, target: stack.env.user_id(&stack.env.alice), legacy: false });
    signed.window.until(|e| match e {
        Event::SignInProgress { step: SignInStep::WaitingForBrowser { .. } } => Some(()),
        Event::Failed { message, .. } => panic!("{message}"),
        _ => None,
    });
    signed.window.handle.send(Command::CancelSignIn);
    let message = signed.window.until(|e| if let Event::Failed { message, .. } = e { Some(message) } else { None });
    assert!(message.contains("cancelled"), "{message}");
    stack.approves(true);
    let layout = root_of(&dir);
    assert_eq!(layout.accounts().unwrap(), vec![]);
    let folders = std::fs::read_dir(layout.root()).map(|d| d.filter_map(Result::ok).filter(|e| e.path().is_dir()).count()).unwrap_or(0);
    assert_eq!(folders, 0, "the store of the cancelled sign-in is gone");
    // the next sign-in works after a cancel (the registration of the first try is used)
    let account = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    assert!(signed.window.seen.iter().any(|e| e.contains("ClientRegistered { reused: true }")), "{:?}", signed.window.seen);
    signed.sign_out(&account.id);
}

// ---- the chat (CHAT-150): the real source against the seeded rooms ----------------------------------------------

/// The room list as the window keeps it: by room id, in the order the helper told them.
#[derive(Default)]
struct Rooms {
    list: Vec<RoomSummary>,
}

impl Rooms {
    fn apply(&mut self, diffs: Vec<RoomDiff>) {
        for diff in diffs {
            match diff {
                RoomDiff::Reset(all) => self.list = all,
                RoomDiff::Upsert(room) => match self.list.iter_mut().find(|r| r.id == room.id) {
                    Some(old) => *old = room,
                    None => self.list.push(room),
                },
            }
        }
    }

    fn get(&self, id: &str) -> Option<&RoomSummary> {
        self.list.iter().find(|r| r.id == id)
    }
}

/// A timeline as the window keeps it: the events by the positions of the helper's diffs (the day dividers are the window's, EXT-164).
#[derive(Default)]
struct Timeline {
    items: Vec<EventItem>,
    pagination: Pagination,
    /// the first batch has come
    loaded: bool,
}

impl Timeline {
    fn apply(&mut self, diffs: Vec<TimelineDiff>) {
        for diff in diffs {
            match diff {
                TimelineDiff::Reset(all) => {
                    self.items = all;
                    self.loaded = true;
                }
                TimelineDiff::Append(more) => self.items.extend(more),
                TimelineDiff::Prepend(more) => {
                    self.items.splice(0..0, more);
                }
                TimelineDiff::Insert { index, item } => self.items.insert(index, item),
                TimelineDiff::Set { index, item } => self.items[index] = item,
                TimelineDiff::Remove { index } => {
                    self.items.remove(index);
                }
            }
        }
    }
}

/// What the chat of an account delivered so far, kept the way the window keeps it.
#[derive(Default)]
struct Watch {
    info: Option<crate::model::AccountInfo>,
    /// every state of this device that was told, in order (CHAT-300)
    trusts: Vec<crate::model::TrustState>,
    rooms: Rooms,
    timelines: std::collections::HashMap<crate::model::TimelineId, Timeline>,
    media: std::collections::HashMap<crate::model::MediaKey, Result<Vec<u8>, String>>,
    errors: Vec<String>,
    /// how often the chat said its client was built again (CHAT-516)
    restarts: u32,
    /// how many messages the chat said are in its stored send queue (CHAT-509)
    queued: u32,
    /// the files the chat said are in its stored send queue (CHAT-528), the ones it refused with the reason (CHAT-529), and
    /// the limit of the server's uploads when it said (CHAT-524)
    files_queued: Vec<String>,
    files_refused: Vec<(String, String)>,
    upload_limit: Option<Option<u64>>,
    /// every state of the verification and of the recovery, in order, and the devices of the account (CHAT-300)
    verifies: Vec<crate::model::Verify>,
    recovers: Vec<crate::model::Recover>,
    devices: Vec<crate::model::DeviceRow>,
    /// what the archive was told by the sync (CHAT-438): the events an edit or a deletion is about, the rooms that got
    /// keys, and the answers to its requests
    touched: Vec<(String, String)>,
    keys: Vec<String>,
    answers: Vec<(Vec<crate::model::EventItem>, Vec<String>)>,
    /// the questions about messages that waited too long (CHAT-583)
    held: Vec<(String, u32)>,
}

impl Watch {
    fn take(&mut self, update: ChatUpdate) {
        match update {
            ChatUpdate::ArchiveTouched { room, events } => self.touched.extend(events.into_iter().map(|e| (room.clone(), e))),
            ChatUpdate::KeysArrived { rooms } => self.keys.extend(rooms),
            ChatUpdate::ArchiveEvents { events, failed, .. } => self.answers.push((events, failed)),
            ChatUpdate::Account(i) => {
                self.trusts.push(i.trust);
                self.info = Some(i);
            }
            ChatUpdate::Rooms(d) => self.rooms.apply(d),
            ChatUpdate::Timeline { id, diffs } => self.timelines.entry(id).or_default().apply(diffs),
            ChatUpdate::Pagination { id, state } => self.timelines.entry(id).or_default().pagination = state,
            ChatUpdate::Media { key, result } | ChatUpdate::ArchiveFile { key, result } => {
                self.media.insert(key, result);
            }
            ChatUpdate::Trust(t) => match t {
                crate::model::TrustUpdate::Verify(v) => self.verifies.push(v),
                crate::model::TrustUpdate::Recover(r) => self.recovers.push(r),
                crate::model::TrustUpdate::Devices(d) => self.devices = d,
            },
            ChatUpdate::Error(e) => self.errors.push(e),
            ChatUpdate::NotifyModeFailed { room, why } => self.errors.push(format!("{room}: {why}")),
            ChatUpdate::FavouriteFailed { room, why } => self.errors.push(format!("{room}: {why}")),
            ChatUpdate::NotSent { room, why, .. } => self.errors.push(format!("{room}: {why}")),
            ChatUpdate::NotSentIn { timeline, why, .. } => self.errors.push(format!("{}: {why}", timeline.room)),
            ChatUpdate::EditNotSent { timeline, why, .. } => self.errors.push(format!("{}: {why}", timeline.room)),
            ChatUpdate::DeleteFailed { room, why, .. } => self.errors.push(format!("{room}: {why}")),
            ChatUpdate::Restarted => self.restarts += 1,
            ChatUpdate::Queued { .. } => self.queued += 1,
            ChatUpdate::FileQueued { name, .. } => self.files_queued.push(name),
            ChatUpdate::FileNotSent { name, why, .. } => self.files_refused.push((name, why)),
            ChatUpdate::UploadLimit(limit) => self.upload_limit = Some(limit),
            ChatUpdate::Outcome { update, .. } => self.take(*update),
            ChatUpdate::Stored { .. } => {}
            ChatUpdate::Held { room, count, .. } => self.held.push((room, count)),
        }
    }

    fn syncing(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.sync == crate::model::SyncState::Syncing)
    }

    /// The events of a timeline, without the dividers.
    fn events(&self, id: &crate::model::TimelineId) -> Vec<crate::model::EventItem> {
        self.timelines.get(id).map(|t| t.items.clone()).unwrap_or_default()
    }
}

impl Signed {
    /// Take in the chat's updates until `done` says so (panics when the guard against a hang ends, with what the chat said).
    fn watch(&mut self, w: &mut Watch, what: &str, mut done: impl FnMut(&Watch) -> bool) {
        let deadline = Instant::now() + test_dir::HANG_GUARD;
        while !done(w) {
            assert!(Instant::now() < deadline, "the guard against a hang ended while waiting for {what}; errors: {:?}; info: {:?}", w.errors, w.info);
            self.step(w);
        }
    }

    /// Take in the next update of the chat, if one comes within a moment.
    fn step(&mut self, w: &mut Watch) {
        match self.window.handle.recv_timeout(Duration::from_millis(250)) {
            Some(Event::Chat { update, .. }) => w.take(*update),
            Some(Event::Failed { message, .. }) => panic!("a command failed: {message}"),
            _ => {}
        }
    }

    fn chat(&self, account: &str, command: crate::model::ChatCommand) {
        self.window.handle.send(Command::Chat { account: account.to_string(), command, tag: crate::model::Tag::default() });
    }
}

/// The manifest of the seeding tool: the IDs of the rooms and events it made.
fn seed_manifest() -> Option<serde_json::Value> {
    let Some(path) = var("SHALE_MATRIX_TEST_SEED_MANIFEST") else {
        eprintln!("SKIPPED: matrix_env needs SHALE_MATRIX_TEST_SEED_MANIFEST (source ~/.config/shale-test/matrix-seed.env): the seeded rooms were NOT read");
        return None;
    };
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("the seed manifest cannot be read: {e}"));
    Some(serde_json::from_str(&text).expect("the seed manifest is JSON"))
}

fn seed_room(seed: &serde_json::Value, key: &str) -> String {
    seed["rooms"][key]["room_id"].as_str().unwrap_or_else(|| panic!("the manifest has no room {key}")).to_string()
}

// spec: SEC-065, SEC-066
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_sec_066_the_restricted_client_signs_in_syncs_and_signs_out() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-restricted");
    let mut signed = Signed::open(&dir);
    // every request of the sign-in (the homeserver, its account service: registration, token) and of the sync goes through
    // the client with the list of servers, the redirect policy and the checked resolver of `net.rs`
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    assert!(alice.oauth, "the account service was reached");
    signed.window.handle.send(Command::WhoAmI { account: alice.user_id.clone() });
    assert_eq!(signed.window.next(), Event::WhoAmI { account: alice.id.clone(), user_id: alice.user_id.clone(), device_id: alice.device_id.clone() });
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    signed.watch(&mut w, "the connection", |w| w.syncing());
    assert!(w.errors.is_empty(), "no refusal of a server on the way: {:?}", w.errors);
    // the sign-out ends the session at the account service (its revocation address is on the list too)
    signed.sign_out(&alice.id);
}

// spec: CHAT-150, CHAT-541
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_chat_bob_syncs_the_seeded_rooms_and_the_space_with_its_two_children() {
    use crate::model::RoomKind;
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let dir = TestDir::new("matrix-env-chat-rooms");
    let mut signed = Signed::open(&dir);
    let bob = stack.sign_in(&mut signed, &stack.env.bob, None, false);
    signed.window.handle.send(Command::ChatStart { account: bob.id.clone() });
    let mut w = Watch::default();
    let (dm, group, space) = (seed_room(&seed, "dm"), seed_room(&seed, "group"), seed_room(&seed, "space"));
    let (child1, child2) = (seed_room(&seed, "space_child_1"), seed_room(&seed, "space_child_2"));
    signed.watch(&mut w, "the seeded rooms and the connection", |w| w.syncing() && [&dm, &group, &space, &child1, &child2].iter().all(|r| w.rooms.get(r).is_some()) && w.rooms.get(&space).is_some_and(|s| s.children.len() == 2));

    let r = |id: &str| w.rooms.get(id).unwrap_or_else(|| panic!("room {id} is in the list")).clone();
    let g = r(&group);
    assert_eq!((g.name.as_str(), g.kind, g.encryption == crate::model::Encryption::Encrypted), ("Seed: Group", RoomKind::Room, true));
    assert_eq!(g.topic, seed["rooms"]["group"]["topic"].as_str().unwrap());
    // the seeded direct chat is in the list, encrypted, named after the other person, and a direct message (the
    // seeder marks it in `m.direct` of both accounts, CHAT-321)
    let d = r(&dm);
    assert!(d.encryption == crate::model::Encryption::Encrypted && d.kind == RoomKind::Direct && d.name.eq_ignore_ascii_case("alice"), "the seeded direct chat: {d:?}");
    let s = r(&space);
    assert_eq!((s.name.as_str(), s.kind), ("Seed: Space", RoomKind::Space));
    let mut kids = s.children.clone();
    kids.sort();
    let mut want = vec![child1.clone(), child2.clone()];
    want.sort();
    assert_eq!(kids, want, "the space has its two children");
    assert_eq!((r(&child1).name.as_str(), r(&child2).name.as_str()), ("Seed: Space child 1", "Seed: Space child 2"));
    assert!(w.rooms.get(&seed_room(&seed, "backup_only")).is_none(), "bob is not in alice's backup-only room");
    // a new device of bob's is not verified
    assert_eq!(w.info.as_ref().map(|i| i.trust), Some(crate::model::TrustState::Unverified));
    signed.sign_out(&bob.id);
}

// spec: CHAT-170, CHAT-171, CHAT-175
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_chat_alice_reads_the_notification_modes_of_the_seeded_rooms() {
    use crate::model::NotifyMode;
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let dir = TestDir::new("matrix-env-chat-notify");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    let (muted, mentions, group) = (seed_room(&seed, "notify_muted"), seed_room(&seed, "notify_mentions"), seed_room(&seed, "group"));
    signed.watch(&mut w, "the seeded rooms and the connection", |w| w.syncing() && [&muted, &mentions, &group].iter().all(|r| w.rooms.get(r).is_some()));

    // the settings come from alice's push rules (set by `seed-notify`), the default of an encrypted group is "all messages"
    let r = |id: &str| w.rooms.get(id).unwrap_or_else(|| panic!("room {id} is in the list")).clone();
    let (m, n, g) = (r(&muted), r(&mentions), r(&group));
    assert_eq!((m.name.as_str(), m.notify), ("Seed: Muted", NotifyMode::Mute), "{m:?}");
    assert_eq!((n.name.as_str(), n.notify), ("Seed: Mentions only", NotifyMode::Mentions), "{n:?}");
    assert_eq!(g.notify, NotifyMode::All, "a room with no rule of its own has the default of its kind: {g:?}");
    // (the badge of a room and the groups of the sidebar are the window's, CHAT-541: the helper tells the mode and the counts)
    assert!(m.mentions == 0 || m.notify == NotifyMode::Mute, "{m:?}");
    assert!(n.mentions <= 1, "{n:?}");
    assert!(w.errors.is_empty(), "{:?}", w.errors);
    signed.sign_out(&alice.id);
}

// spec: CHAT-530, CHAT-170, CHAT-174
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_alice_mutes_and_unmutes_a_room_and_the_push_rule_and_the_room_list_follow() {
    use crate::model::ChatCommand;
    use crate::model::NotifyMode;
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let dir = TestDir::new("matrix-env-send-notify");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    // the seeded room that has a rule of its own ("mentions and keywords only"), so the end state is the start state
    let room = seed_room(&seed, "notify_mentions");
    signed.watch(&mut w, "the seeded room and the connection", |w| w.syncing() && w.rooms.get(&room).is_some());
    assert_eq!(w.rooms.get(&room).map(|r| r.notify), Some(NotifyMode::Mentions));
    // each change is reported by the settings subscription, as the room list's new mode
    for mode in [NotifyMode::Mute, NotifyMode::All, NotifyMode::Mentions] {
        signed.chat(&alice.id, ChatCommand::SetNotifyMode { room: room.clone(), mode });
        signed.watch(&mut w, "the room list to report the new mode", |w| w.rooms.get(&room).is_some_and(|r| r.notify == mode) || !w.errors.is_empty());
        assert!(w.errors.is_empty(), "{:?}", w.errors);
    }
    // an address that is no room is an error in words and changes nothing
    signed.chat(&alice.id, ChatCommand::SetNotifyMode { room: "not a room".into(), mode: NotifyMode::Mute });
    signed.watch(&mut w, "the failure", |w| !w.errors.is_empty());
    assert!(w.errors[0].contains("This is not the address of a room."), "{:?}", w.errors);
    assert_eq!(w.rooms.get(&room).map(|r| r.notify), Some(NotifyMode::Mentions), "set back");
    signed.sign_out(&alice.id);
}

/// Does the server have the `m.favourite` tag on this room for the account (CHAT-543)? The server's truth, read through the tags API
/// (`GET .../rooms/{room}/tags`: Synapse refuses the tag event through the generic room account data endpoint) by a bare client
/// that holds the account's session. A room with no tags at all is "no"; an error of the server is a panic, never "no".
async fn favourite_on_server(client: &matrix_sdk::Client, user: &str, room: &str) -> bool {
    use matrix_sdk::ruma::api::client::tag::get_tags::v3::Request;
    use matrix_sdk::ruma::events::tag::TagName;
    let request = Request::new(matrix_sdk::ruma::UserId::parse(user).unwrap(), matrix_sdk::ruma::RoomId::parse(room).unwrap());
    let answer = client.send(request).await.unwrap_or_else(|e| panic!("the server's tags of {room}: {e}"));
    answer.tags.contains_key(&TagName::Favorite)
}

/// Removes the `m.favourite` tag of a room on the server when dropped, so a test that panics midway leaves no tag behind.
/// The result of the request is ignored (the tag may be gone already, and a panic must not turn into an abort).
struct UntagOnDrop<'a> {
    rt: &'a tokio::runtime::Runtime,
    client: &'a matrix_sdk::Client,
    user: String,
    room: String,
}

impl Drop for UntagOnDrop<'_> {
    fn drop(&mut self) {
        use matrix_sdk::ruma::api::client::tag::delete_tag::v3::Request;
        use matrix_sdk::ruma::events::tag::TagName;
        let (Ok(user), Ok(room)) = (matrix_sdk::ruma::UserId::parse(&self.user), matrix_sdk::ruma::RoomId::parse(&self.room)) else { return };
        let _ = self.rt.block_on(async { self.client.send(Request::new(user, room, TagName::Favorite.to_string())).await });
    }
}

// spec: CHAT-543, CHAT-542, CHAT-545
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_alice_marks_a_room_as_a_favourite_and_unmarks_it_and_the_account_data_and_the_room_list_follow() {
    use crate::model::ChatCommand;
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let dir = TestDir::new("matrix-env-send-favourite");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    // a seeded room that alice has joined (the one of the notification test), so the end state is the start state
    let room = seed_room(&seed, "notify_mentions");
    signed.watch(&mut w, "the seeded room and the connection", |w| w.syncing() && w.rooms.get(&room).is_some());
    // a bare client with alice's session reads the server's tags of the room (the tag is `m.favourite`)
    let rt = runtime();
    let session = session_of(&layout, &signed.window.sessions, &alice.id);
    let client = rt.block_on(async {
        let client = matrix_sdk::Client::builder().homeserver_url(&stack.env.homeserver).build().await.unwrap();
        client.restore_session(session).await.unwrap();
        client
    });
    // a leftover of an earlier failed run is removed through Shale's own command, so the test starts from the seed
    if rt.block_on(favourite_on_server(&client, &alice.user_id, &room)) {
        signed.watch(&mut w, "the room list to report the leftover tag", |w| w.rooms.get(&room).is_some_and(|r| r.favourite));
        signed.chat(&alice.id, ChatCommand::SetFavourite { room: room.clone(), on: false });
        signed.watch(&mut w, "the room list to report the removed leftover", |w| w.rooms.get(&room).is_some_and(|r| !r.favourite) || !w.errors.is_empty());
        assert!(w.errors.is_empty(), "{:?}", w.errors);
    }
    assert_eq!(w.rooms.get(&room).map(|r| r.favourite), Some(false), "the seed marks no favourite");
    assert!(!rt.block_on(favourite_on_server(&client, &alice.user_id, &room)), "not tagged at the start");
    // whatever happens below, the tag is gone when the test ends
    let _untag = UntagOnDrop { rt: &rt, client: &client, user: alice.user_id.clone(), room: room.clone() };
    // each change is reported by the sync as the room list's new tag, and the server's account data has it
    for on in [true, false] {
        signed.chat(&alice.id, ChatCommand::SetFavourite { room: room.clone(), on });
        signed.watch(&mut w, "the room list to report the tag", |w| w.rooms.get(&room).is_some_and(|r| r.favourite == on) || !w.errors.is_empty());
        assert!(w.errors.is_empty(), "{:?}", w.errors);
        assert_eq!(rt.block_on(favourite_on_server(&client, &alice.user_id, &room)), on, "the room's tags on the server");
    }
    // an address that is no room is an error in words and changes nothing
    signed.chat(&alice.id, ChatCommand::SetFavourite { room: "not a room".into(), on: true });
    signed.watch(&mut w, "the failure", |w| !w.errors.is_empty());
    assert!(w.errors[0].contains("This is not the address of a room."), "{:?}", w.errors);
    assert_eq!(w.rooms.get(&room).map(|r| r.favourite), Some(false), "set back");
    signed.sign_out(&alice.id);
}

// spec: CHAT-150, CHAT-011, CHAT-154
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_chat_bob_opens_the_old_history_and_is_told_why_it_cannot_be_read() {
    use crate::model::{ChatCommand, Content, Pagination, TimelineId, UtdReason};
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let dir = TestDir::new("matrix-env-chat-history");
    let mut signed = Signed::open(&dir);
    let bob = stack.sign_in(&mut signed, &stack.env.bob, None, false);
    signed.window.handle.send(Command::ChatStart { account: bob.id.clone() });
    let mut w = Watch::default();
    let group = seed_room(&seed, "group");
    signed.watch(&mut w, "the group room", |w| w.rooms.get(&group).is_some());

    // open it and page back to its start: every request is a command of the window, read-only (CHAT-100)
    let id = TimelineId::room(&group);
    signed.chat(&bob.id, ChatCommand::OpenRoom { room: group.clone() });
    signed.watch(&mut w, "the first items of the room", |w| w.timelines.get(&id).is_some_and(|t| t.loaded));
    for _ in 0..40 {
        if w.timelines[&id].pagination == Pagination::Done {
            break;
        }
        w.timelines.get_mut(&id).unwrap().pagination = Pagination::Loading;
        signed.chat(&bob.id, ChatCommand::Paginate(id.clone()));
        signed.watch(&mut w, "a page of older items", |w| w.timelines[&id].pagination != Pagination::Loading);
    }
    assert_eq!(w.timelines[&id].pagination, Pagination::Done, "the start of the room was reached; errors: {:?}", w.errors);
    // the thread's summary on its root comes a little after the pages do (the count is read from the server's answer, not at once)
    signed.watch(&mut w, "the thread's summary on its root", |w| w.events(&id).iter().any(|e| e.thread.is_some()));
    let events = w.events(&id);
    // this device did not exist when the seeder wrote: every message is one it has no key for, and the reason is the right one
    let unreadable: Vec<&Content> = events.iter().map(|e| &e.content).filter(|c| matches!(c, Content::Undecryptable(_))).collect();
    // the top level of the room: plain, formatted, reply, to-edit, thread root, image, PDF and large file (the edit and
    // the thread's replies are not items of their own there)
    assert!(unreadable.len() >= 8, "the seeded messages cannot be read by a new device: {events:#?}");
    assert!(unreadable.iter().all(|c| matches!(c, Content::Undecryptable(UtdReason::NoBackup))), "sent before this device was added, and bob has no key backup: {unreadable:?}");
    // the redaction is not encrypted: the message it removed is gone, whoever reads
    let redacted = seed["rooms"]["group"]["events"]["to-redact"]["event_id"].as_str().unwrap();
    assert!(events.iter().any(|e| e.event_id == redacted && e.content == Content::Redacted), "the redacted message shows as deleted: {events:#?}");
    // what is not encrypted still arrives: the reactions on those messages (by key, with who and whether it was bob), and the
    // thread's summary on its root (the replies themselves are encrypted, so its latest message has no text)
    let mut reactions: Vec<(String, Vec<String>, bool)> = events.iter().flat_map(|e| e.reactions.iter().map(|r| (r.key.clone(), r.senders.clone(), r.own))).collect();
    reactions.sort();
    assert_eq!(
        reactions,
        vec![
            ("\u{2764}\u{fe0f}".to_string(), vec!["carol".to_string()], false),
            ("\u{1f389}".to_string(), vec!["bob".to_string()], true),
            ("\u{1f44d}".to_string(), vec!["alice".to_string(), "bob".to_string()], true),
            ("\u{1f600}".to_string(), vec!["alice".to_string()], false),
        ],
        "the seeded reactions"
    );
    let roots: Vec<_> = events.iter().filter_map(|e| e.thread.as_ref().map(|t| (e.event_id.as_str(), t.reply_count))).collect();
    let thread_root = seed["rooms"]["group"]["events"]["thread-root"]["event_id"].as_str().unwrap();
    assert_eq!(roots, [(thread_root, 4)], "the thread has its four replies");
    // the items are in the order they were sent (the window puts the day dividers in, EXT-164)
    assert!(events.windows(2).all(|p| p[0].ts <= p[1].ts), "oldest first");

    // the direct chat the same way, and a space's child
    for key in ["dm", "space_child_1"] {
        let room = seed_room(&seed, key);
        let tid = TimelineId::room(&room);
        signed.watch(&mut w, "the room", |w| w.rooms.get(&room).is_some());
        signed.chat(&bob.id, ChatCommand::OpenRoom { room: room.clone() });
        signed.watch(&mut w, "the first items of the room", |w| w.timelines.get(&tid).is_some_and(|t| t.loaded));
        signed.chat(&bob.id, ChatCommand::Paginate(tid.clone()));
        signed.watch(&mut w, "a page", |w| w.timelines[&tid].pagination != Pagination::Idle || w.events(&tid).len() >= 3);
        assert!(w.events(&tid).iter().any(|e| matches!(e.content, Content::Undecryptable(UtdReason::NoBackup))), "{key}: {:?}", w.events(&tid));
    }
    // closing a timeline stops its updates
    signed.chat(&bob.id, ChatCommand::CloseTimeline(id));
    signed.sign_out(&bob.id);
}

// spec: CHAT-426, CHAT-427
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_chat_alice_clears_the_media_cache_and_keeps_her_keys_and_her_sign_in() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-clear-media");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    signed.watch(&mut w, "the connection", |w| w.syncing());
    // the store is there
    assert!(std::fs::read_dir(layout.store_dir(&alice.id)).unwrap().count() > 0, "the account has a store");
    let crypto = layout.store_dir(&alice.id).join("matrix-sdk-crypto.sqlite3");
    let keys = std::fs::metadata(&crypto).expect("the crypto store is there").len();
    assert!(keys > 0);
    // empty the media cache of the running account
    signed.window.handle.send(Command::ClearMediaCache { account: alice.id.clone() });
    let (account, result) = signed.window.until(|e| if let Event::MediaCacheCleared { account, result } = e { Some((account, result)) } else { None });
    assert_eq!(account, alice.id);
    result.unwrap_or_else(|e| panic!("the cache was not emptied: {e}"));
    // the keys and the sign-in are as they were: the crypto store is still there and not smaller, the server still knows the device, and the chat goes on
    assert!(std::fs::metadata(&crypto).expect("the crypto store is still there").len() >= keys, "the keys stay");
    let session = session_of(&layout, &signed.window.sessions, &alice.id);
    assert!(token_works(&stack.env.homeserver, session).unwrap(), "the session stays");
    signed.window.handle.send(Command::WhoAmI { account: alice.id.clone() });
    signed.window.until(|e| matches!(e, Event::WhoAmI { .. }).then_some(()));
    assert!(w.syncing() && w.errors.is_empty(), "{:?}", w.errors);
    signed.sign_out(&alice.id);
}

// spec: CHAT-107, CHAT-150, CHAT-155
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_chat_a_file_that_is_not_on_the_server_is_an_error_in_words() {
    use crate::model::{ChatCommand, MediaKey};
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-chat-media");
    let mut signed = Signed::open(&dir);
    let bob = stack.sign_in(&mut signed, &stack.env.bob, None, false);
    signed.window.handle.send(Command::ChatStart { account: bob.id.clone() });
    // the requests wait for the chat to be up (CHAT-150): no need to wait here
    let missing = MediaKey(format!("mxc://{}/shale-no-such-file", stack.env.server_name));
    let junk = MediaKey("https://evil.example/x".into());
    for key in [&missing, &junk] {
        signed.chat(&bob.id, ChatCommand::FetchMedia(key.clone()));
    }
    let mut w = Watch::default();
    signed.watch(&mut w, "both answers", |w| w.media.len() == 2);
    let a = w.media[&missing].clone().unwrap_err();
    assert!(a.contains("could not be loaded"), "{a}");
    assert!(w.media[&junk].clone().unwrap_err().contains("not the address of a file"));
    signed.sign_out(&bob.id);
}

// spec: SEC-059
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_sec_059_alice_fetches_a_file_and_an_encrypted_one_through_the_capped_fetcher_and_a_cap_below_their_size_refuses() {
    use super::capped_media::{get, install, TOO_LARGE};
    use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
    use matrix_sdk::ruma::api::client::authenticated_media;
    use matrix_sdk::ruma::api::Metadata;
    use matrix_sdk::ruma::events::room::MediaSource;
    use std::io::Read;
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-capped-media");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    let session = session_of(&layout, &signed.window.sessions, &alice.id);
    let plain: Vec<u8> = (0..20_000u32).map(|n| (n % 253) as u8).collect();
    let mut source = std::io::Cursor::new(plain.clone());
    let mut encryptor = matrix_sdk_base::crypto::AttachmentEncryptor::new(&mut source);
    let mut cipher = Vec::new();
    encryptor.read_to_end(&mut cipher).unwrap();
    let info = encryptor.finish();
    let cipher_len = cipher.len() as u64;
    runtime().block_on(async {
        // a bare client with alice's session (no store): it uploads, and fetches through the chat's capped fetcher
        let client = matrix_sdk::Client::builder().homeserver_url(&stack.env.homeserver).build().await.unwrap();
        client.restore_session(session).await.unwrap();
        install(&client).await;
        // the server speaks the authenticated media endpoint, so this is the path of Matrix 1.11 and later
        let versions = client.supported_versions().await.unwrap();
        assert!(authenticated_media::get_content::v1::Request::PATH_BUILDER.is_supported(&versions), "the test stack must support authenticated media");
        let upload = |data: Vec<u8>| {
            let (client, url) = (client.clone(), format!("{}/_matrix/media/v3/upload", stack.env.homeserver.trim_end_matches('/')));
            async move {
                let answer = client.http_client().raw().post(url).bearer_auth(client.access_token().unwrap()).header("Content-Type", "application/octet-stream").body(data).send().await.unwrap();
                assert!(answer.status().is_success(), "the upload: {}", answer.status());
                serde_json::from_slice::<serde_json::Value>(&answer.bytes().await.unwrap()).unwrap()["content_uri"].as_str().unwrap().to_string()
            }
        };
        let plain_uri = upload(plain.clone()).await;
        let cipher_uri = upload(cipher).await;
        let plain_request = MediaRequestParameters { source: MediaSource::Plain(plain_uri.as_str().into()), format: MediaFormat::File };
        let mut description = serde_json::to_value(&info).unwrap();
        description["url"] = serde_json::json!(cipher_uri);
        let encrypted: MediaSource = serde_json::from_value(serde_json::json!({ "file": description })).unwrap();
        let cipher_request = MediaRequestParameters { source: encrypted, format: MediaFormat::File };
        let cap = crate::MAX_CHAT_MEDIA_BYTES as u64;
        assert_eq!(get(&client, &plain_request, cap, false).await.unwrap(), plain, "the plain file is intact");
        assert_eq!(get(&client, &cipher_request, cap, false).await.unwrap(), plain, "the encrypted file is decrypted");
        // a cap of exactly the size allows it, one byte below refuses (the ciphertext is what the cap counts)
        assert_eq!(get(&client, &plain_request, plain.len() as u64, false).await.unwrap().len(), plain.len());
        assert_eq!(get(&client, &plain_request, plain.len() as u64 - 1, false).await, Err(TOO_LARGE.to_string()));
        assert_eq!(get(&client, &cipher_request, cipher_len - 1, false).await, Err(TOO_LARGE.to_string()));
    });
    signed.sign_out(&alice.id);
}

// ---- trust (CHAT-300 to CHAT-322, #760): a new device of alice's against the seeded account -------------------------

/// The recovery key of alice, read from the file the seeder wrote (never printed).
fn alice_recovery_key() -> Option<crate::model::Secret> {
    let Some(path) = var("SHALE_MATRIX_TEST_ALICE_RECOVERY_KEY_FILE") else {
        eprintln!("SKIPPED: matrix_env needs SHALE_MATRIX_TEST_ALICE_RECOVERY_KEY_FILE (source ~/.config/shale-test/matrix-seed.env): the recovery key was NOT tested");
        return None;
    };
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("the recovery key file cannot be read: {e}"));
    Some(crate::model::Secret::new(text.trim()))
}

impl Signed {
    /// Open a room's timeline and page back to its start; the events are in `w` afterwards.
    fn load_room(&mut self, w: &mut Watch, account: &str, room: &str) -> crate::model::TimelineId {
        use crate::model::{ChatCommand, Pagination, TimelineId};
        let id = TimelineId::room(room);
        self.watch(w, "the room in the list", |w| w.rooms.get(room).is_some());
        self.chat(account, ChatCommand::OpenRoom { room: room.to_string() });
        self.watch(w, "the first items of the room", |w| w.timelines.get(&id).is_some_and(|t| t.loaded));
        for _ in 0..40 {
            if w.timelines[&id].pagination == Pagination::Done {
                break;
            }
            w.timelines.get_mut(&id).unwrap().pagination = Pagination::Loading;
            self.chat(account, ChatCommand::Paginate(id.clone()));
            self.watch(w, "a page of older items", |w| w.timelines[&id].pagination != Pagination::Loading);
        }
        assert_eq!(w.timelines[&id].pagination, Pagination::Done, "the start of the room was reached; errors: {:?}", w.errors);
        id
    }

    fn trust(&self, account: &str, cmd: crate::model::TrustCmd) {
        self.chat(account, crate::model::ChatCommand::Trust(cmd));
    }
}

/// The text of every readable message of a timeline, and how many cannot be read.
fn bodies(events: &[crate::model::EventItem]) -> (Vec<String>, usize) {
    use crate::model::Content;
    let readable = events.iter().filter_map(|e| if let Content::Message(m) = &e.content { Some(m.body.clone()) } else { None }).collect();
    (readable, events.iter().filter(|e| matches!(e.content, Content::Undecryptable(_))).count())
}

/// What the seeder says a message of a room said.
fn said(seed: &serde_json::Value, room: &str, key: &str) -> String {
    seed["rooms"][room]["events"][key]["body"].as_str().unwrap_or_else(|| panic!("the manifest has no {room}/{key}")).to_string()
}

// spec: CHAT-300, CHAT-305, CHAT-306, CHAT-307, CHAT-308, CHAT-310, CHAT-320, CHAT-321, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_trust_a_new_device_cannot_read_the_history_until_the_recovery_key_unlocks_it() {
    use crate::model::{ChatCommand, Content, RoomKind, TimelineId, TrustState, UtdReason};
    use crate::model::{Recover, Secret, TrustCmd};
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let Some(key) = alice_recovery_key() else { return };
    let dir = TestDir::new("matrix-env-trust-recovery");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    let (group, dm, only) = (seed_room(&seed, "group"), seed_room(&seed, "dm"), seed_room(&seed, "backup_only"));
    signed.watch(&mut w, "the seeded rooms", |w| w.rooms.get(&group).is_some() && w.rooms.get(&dm).is_some() && w.rooms.get(&only).is_some());

    // (a) a new device is not verified, and says so; the old messages say why they cannot be read (CHAT-310)
    signed.watch(&mut w, "the connection", |w| w.syncing());
    assert_eq!(w.info.as_ref().map(|i| i.trust), Some(TrustState::Unverified), "{:?}", w.info);
    // the seeded direct chat is marked in m.direct of alice (the seeder's fix)
    signed.watch(&mut w, "the direct chat as a direct chat", |w| w.rooms.get(&dm).is_some_and(|r| r.kind == RoomKind::Direct));
    // (the SDK works out no latest event for a message it cannot read: before the keys the previews are empty, CHAT-320)
    assert!([&group, &dm, &only].iter().all(|r| w.rooms.get(r.as_str()).is_some_and(|r| r.last_message.is_empty() || r.last_message == "Encrypted message")));
    let id = signed.load_room(&mut w, &alice.id, &group);
    let events = w.events(&id);
    let unreadable: Vec<&Content> = events.iter().map(|e| &e.content).filter(|c| matches!(c, Content::Undecryptable(_))).collect();
    assert!(unreadable.len() >= 8, "{events:#?}");
    assert!(unreadable.iter().all(|c| matches!(c, Content::Undecryptable(UtdReason::Historical))), "sent before this device was added, and the device is not verified: {unreadable:?}");

    // (d) a wrong key says so in words and changes nothing; the typed text is not in the answer
    let wrong = "EsTg 1111 2222 3333 4444 5555 6666 7777 8888 9999 aaaa bbbb cccc";
    signed.trust(&alice.id, TrustCmd::Recover(Secret::new(wrong)));
    signed.watch(&mut w, "the answer to a wrong key", |w| matches!(w.recovers.last(), Some(Recover::Failed(_))));
    let Some(Recover::Failed(why)) = w.recovers.last().cloned() else { unreachable!() };
    assert!(why.contains("not the recovery key or passphrase"), "{why}");
    assert!(!why.contains(wrong) && !format!("{:?}", w.recovers).contains("EsTg"), "the typed key is nowhere in the answer");
    let wrong_pass = "a passphrase that is not hers";
    signed.trust(&alice.id, TrustCmd::Recover(Secret::new(wrong_pass)));
    signed.watch(&mut w, "the answer to a wrong passphrase", |w| w.recovers.iter().filter(|r| matches!(r, Recover::Failed(_))).count() == 2);
    let Some(Recover::Failed(why)) = w.recovers.last().cloned() else { unreachable!() };
    assert!(!why.contains(wrong_pass) && !why.is_empty(), "{why}");
    eprintln!("answer to a wrong passphrase: {why}");
    assert_eq!(w.info.as_ref().map(|i| i.trust), Some(TrustState::Unverified), "nothing changed");
    assert!(w.events(&id).iter().any(|e| matches!(e.content, Content::Undecryptable(_))), "the history is still locked");

    // (b) the right key: verified, the backup comes down, and the open timeline turns readable by itself
    signed.trust(&alice.id, TrustCmd::Recover(key));
    signed.watch(&mut w, "the end of the recovery", |w| w.recovers.last() == Some(&Recover::Done));
    assert!(w.recovers.iter().any(|r| matches!(r, Recover::Working)) && w.recovers.iter().any(|r| matches!(r, Recover::Restoring { .. })), "{:?}", w.recovers);
    signed.watch(&mut w, "a verified device", |w| w.info.as_ref().is_some_and(|i| i.trust == TrustState::Verified));
    signed.watch(&mut w, "the old messages in the open timeline", |w| !w.events(&id).iter().any(|e| matches!(e.content, Content::Undecryptable(_))));
    let events = w.events(&id);
    let (readable, utd) = bodies(&events);
    assert_eq!(utd, 0);
    for k in ["plain", "formatted", "reply", "thread-root"] {
        assert!(readable.contains(&said(&seed, "group", k)), "{k}: {readable:?}");
    }
    // an edit shows the latest text, once
    let edited = seed["rooms"]["group"]["events"]["to-edit"]["event_id"].as_str().unwrap();
    let item = events.iter().find(|e| e.event_id == edited).expect("the edited message");
    assert!(matches!(&item.content, Content::Message(m) if m.body == "This message was edited." && m.edited), "{item:?}");
    assert!(!readable.contains(&"This message will be edited.".to_string()));
    // the picture's bytes are fetched and decode; the PDF and the large file are described
    let attached = |name: &str| events.iter().find_map(|e| if let Content::Message(m) = &e.content { m.attachment.clone().filter(|a| a.name == name) } else { None }).unwrap_or_else(|| panic!("no attachment {name}: {events:#?}"));
    let (image, pdf, large) = (attached("seed-image.png"), attached("seed-document.pdf"), attached("seed-large-20mb.bin"));
    assert_eq!((image.mime.as_str(), pdf.mime.as_str()), ("image/png", "application/pdf"));
    // the seeder sends the large file without a size in its info: the size is 0 (unknown), never a download
    assert!(large.size == 0 || large.size == 20 * 1024 * 1024, "the large file's size: {}", large.size);
    assert_eq!(large.mime, "application/octet-stream");
    for att in [&image, &pdf] {
        signed.chat(&alice.id, ChatCommand::FetchMedia(att.source.clone()));
    }
    signed.watch(&mut w, "the picture and the PDF", |w| [&image.source, &pdf.source].iter().all(|k| w.media.contains_key(*k)));
    let png = w.media[&image.source].clone().expect("the picture's bytes");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "a PNG picture");
    let (width, height) = (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()));
    assert_eq!((width, height), (64, 64));
    assert!(w.media[&pdf.source].clone().expect("the PDF's bytes").starts_with(b"%PDF"));
    // the thread's replies, the direct chat, a space's child and the room only the backup has
    let root = seed["rooms"]["group"]["events"]["thread-root"]["event_id"].as_str().unwrap().to_string();
    signed.chat(&alice.id, ChatCommand::OpenThread { room: group.clone(), root: root.clone() });
    let tid = TimelineId::thread(&group, &root);
    signed.watch(&mut w, "the thread", |w| {
        let (replies, utd) = bodies(&w.events(&tid));
        utd == 0 && (1..=4).all(|i| replies.contains(&said(&seed, "group", &format!("thread-reply-{i}"))))
    });
    let (replies, _) = bodies(&w.events(&tid));
    for i in 1..=4 {
        assert!(replies.contains(&said(&seed, "group", &format!("thread-reply-{i}"))), "{replies:?}");
    }
    for (room_key, keys) in [("dm", vec!["dm-1", "dm-2", "dm-3"]), ("backup_only", vec!["first", "second", "third"]), ("space_child_1", vec!["first", "second"])] {
        let room = seed_room(&seed, room_key);
        let tid = signed.load_room(&mut w, &alice.id, &room);
        signed.watch(&mut w, "the room readable", |w| !w.events(&tid).iter().any(|e| matches!(e.content, Content::Undecryptable(_))) && !w.events(&tid).is_empty());
        let (readable, _) = bodies(&w.events(&tid));
        for k in keys {
            let want = said(&seed, room_key, k);
            assert!(readable.contains(&want), "{room_key}/{k}: {readable:?}");
        }
    }
    // the previews turn into what was said, without a restart
    signed.watch(&mut w, "the previews of the rooms", |w| {
        w.rooms.get(&only).is_some_and(|r| r.last_message == said(&seed, "backup_only", "third"))
            && w.rooms.get(&dm).is_some_and(|r| r.last_message == said(&seed, "dm", "dm-3"))
            && w.rooms.get(&group).is_some_and(|r| !r.last_message.is_empty() && r.last_message != "Encrypted message")
    });
    assert!(w.info.as_ref().is_some_and(|i| i.backup == crate::model::BackupStatus::On), "the backup is on: {:?}", w.info);
    signed.sign_out(&alice.id);
}

/// A program of the seeding tool that runs in the background and prints lines.
struct Helper {
    child: std::sync::Mutex<std::process::Child>,
    lines: std::sync::mpsc::Receiver<String>,
    /// What the program printed on stdout so far, and what it said on stderr (for the panic when it ends early).
    seen: std::sync::Arc<std::sync::Mutex<(Vec<String>, Vec<String>)>>,
}

impl Helper {
    fn spawn(bin: &std::path::Path, args: &[&str]) -> Helper {
        let mut child = std::process::Command::new(bin).args(args).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap_or_else(|e| panic!("{} cannot start: {e}", bin.display()));
        let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let (tx, lines) = std::sync::mpsc::channel();
        let seen = std::sync::Arc::new(std::sync::Mutex::new((Vec::new(), Vec::new())));
        let log = seen.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                eprintln!("helper: {line}");
                log.lock().unwrap().0.push(line.clone());
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let log = seen.clone();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                eprintln!("helper stderr: {line}");
                log.lock().unwrap().1.push(line);
            }
        });
        Helper { child: std::sync::Mutex::new(child), lines, seen }
    }

    /// The first line that has this text in it (what came before is dropped). A program that ends before it says so is
    /// reported with its exit status and what it printed, a real timeout with the time.
    fn wait_for(&self, part: &str, within: Duration) -> String {
        let end = Instant::now() + within;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match self.lines.recv_timeout(left) {
                Ok(line) if line.contains(part) => return line,
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    let status = self.child.lock().unwrap().wait().map(|s| s.to_string()).unwrap_or_else(|e| format!("unknown ({e})"));
                    // the stderr reader may still be draining the pipe
                    std::thread::sleep(Duration::from_millis(200));
                    let (stdout, stderr) = self.seen.lock().unwrap().clone();
                    panic!("the helper ended ({status}) before it said {part:?}; stdout: {stdout:?}; stderr: {stderr:?}");
                }
            }
        }
        panic!("the helper did not say {part:?} within {within:?}");
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let child = self.child.get_mut().unwrap_or_else(|e| e.into_inner());
        let _ = child.kill();
        let _ = child.wait();
    }
}

// A program that ends before it says what the test waits for is reported with its exit status and what it printed, not as a
// timeout of 420 seconds (#1044). `sh` is the stand-in, so this runs on Unix only: Windows has no `sh` to count on.
#[cfg(unix)]
#[test]
fn helper_that_ends_early_is_reported_with_its_status_and_output() {
    let helper = Helper::spawn(std::path::Path::new("sh"), &["-c", "echo said-this; echo complained >&2; exit 3"]);
    let message = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| helper.wait_for("room: ", Duration::from_secs(30)))).expect_err("the helper never says it");
    let message = message.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(message.contains("ended") && message.contains("exit status: 3"), "{message}");
    assert!(message.contains("said-this") && message.contains("complained"), "{message}");
    assert!(!message.contains("within"), "{message}");
}

// A program that stays silent is a timeout, with the time in the message.
#[cfg(unix)]
#[test]
fn helper_that_stays_silent_times_out() {
    let helper = Helper::spawn(std::path::Path::new("sh"), &["-c", "sleep 30"]);
    let message = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| helper.wait_for("room: ", Duration::from_millis(300)))).expect_err("the helper never says it");
    let message = message.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(message.contains("did not say") && message.contains("within"), "{message}");
}

/// The seeding tool of `tools/matrix-seed`, built by the playbook (`SHALE_MATRIX_TEST_SEED_BIN` names another).
fn seed_tool() -> Option<std::path::PathBuf> {
    let path = var("SHALE_MATRIX_TEST_SEED_BIN").map(std::path::PathBuf::from).or_else(|| {
        // the playbook's build of this checkout (#921), never a binary shared with other checkouts
        let target = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target"));
        Some(target.join("matrix-seed").join("debug").join("matrix-seed"))
    });
    match path.filter(|p| p.is_file()) {
        Some(p) => Some(p),
        None => {
            eprintln!("SKIPPED: matrix_env needs the seeding tool (SHALE_MATRIX_TEST_SEED_BIN, or the playbook's build): the verification with another device was NOT tested");
            None
        }
    }
}

/// The symbols of the seven pictures, in order, as the helper prints them.
fn symbols(emoji: &[crate::model::Emoji]) -> String {
    emoji.iter().map(|e| e.symbol.as_str()).collect::<Vec<_>>().join(" ")
}

/// A new device of alice, signed in and syncing, that is not verified; and the seeding tool with the other device's id.
struct NewDevice {
    signed: Signed,
    alice: AccountInfo,
    w: Watch,
    seeding: String,
    tool: std::path::PathBuf,
    _dir: TestDir,
    _stack: Stack,
}

/// Sign a new device of alice in (nothing else: the seeding device is started by the test, in the mode it needs).
fn new_device_of_alice(tag: &str) -> Option<NewDevice> {
    let stack = Stack::up()?;
    let seed = seed_manifest()?;
    let tool = seed_tool()?;
    let dir = TestDir::new(tag);
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    signed.watch(&mut w, "the connection", |w| w.syncing());
    assert_eq!(w.info.as_ref().map(|i| i.trust), Some(crate::model::TrustState::Unverified));
    let seeding = seed["users"]["alice"]["device_id"].as_str().unwrap().to_string();
    Some(NewDevice { signed, alice, w, seeding, tool, _dir: dir, _stack: stack })
}

impl NewDevice {
    fn trust(&self, cmd: crate::model::TrustCmd) {
        self.signed.trust(&self.alice.id, cmd);
    }

    /// The pictures this device shows, once they are there.
    fn pictures(&mut self) -> Vec<crate::model::Emoji> {
        use crate::model::Verify;
        self.signed.watch(&mut self.w, "the pictures", |w| matches!(w.verifies.last(), Some(Verify::Emoji { .. })));
        let Some(Verify::Emoji { emoji, .. }) = self.w.verifies.last().cloned() else { unreachable!() };
        assert_eq!(emoji.len(), 7);
        assert!(emoji.iter().all(|e| !e.symbol.is_empty() && !e.name.is_empty()), "{emoji:?}");
        emoji
    }

    /// Compare the pictures with the other device's line, confirm, and see the end (Done) and the verified devices.
    fn compare_and_finish(&mut self, other: &Helper, emoji: &[crate::model::Emoji]) {
        use crate::model::TrustState;
        use crate::model::{TrustCmd, Verify};
        let theirs = other.wait_for("EMOJI", test_dir::HANG_GUARD);
        assert!(theirs.ends_with(&symbols(emoji)), "the pictures differ: here {:?}, there {theirs:?}", symbols(emoji));
        self.trust(TrustCmd::Confirm);
        self.signed.watch(&mut self.w, "the end of the verification", |w| w.verifies.last().is_some_and(Verify::finished));
        assert_eq!(self.w.verifies.last(), Some(&Verify::Done), "{:?}", self.w.verifies);
        other.wait_for("DONE", test_dir::HANG_GUARD);
        let seeding = self.seeding.clone();
        self.signed.watch(&mut self.w, "a verified device", |w| w.info.as_ref().is_some_and(|i| i.trust != TrustState::Unverified));
        self.signed.watch(&mut self.w, "the device list after it", |w| w.devices.iter().any(|d| d.this && d.verified) && w.devices.iter().any(|d| d.id == seeding));
        // verified by the other device; the keys of the old messages follow from the secrets that device shares or from the
        // recovery key, so the state is Verified, or NeedsRecoveryKey for as long as they are missing (CHAT-302)
        assert!(matches!(self.w.info.as_ref().map(|i| i.trust), Some(TrustState::Verified | TrustState::NeedsRecoveryKey)), "{:?}", self.w.info);
    }
}

// spec: CHAT-301, CHAT-302, CHAT-303, CHAT-304, CHAT-300, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_trust_a_new_device_is_verified_with_the_seeding_device_by_comparing_seven_pictures() {
    use crate::model::TrustCmd;
    // the seeding device answers in the background, starts the comparison itself, and says READY when it listens
    let Some(mut d) = new_device_of_alice("matrix-env-trust-sas") else { return };
    let responder = Helper::spawn(&d.tool, &["verify-responder", "--user", "alice", "--timeout-secs", "600", "--mode", "start"]);
    responder.wait_for("READY", test_dir::HANG_GUARD);
    // the devices of the account: this one is not verified, the seeding one is
    d.trust(TrustCmd::ListDevices);
    let seeding = d.seeding.clone();
    d.signed.watch(&mut d.w, "the devices", |w| w.devices.iter().any(|x| x.id == seeding));
    // an unverified device cannot vouch for anything: neither it nor the seeding device shows as verified from here
    assert!(d.w.devices.iter().any(|x| x.this && x.id == d.alice.device_id && !x.verified), "{:?}", d.w.devices);
    assert!(d.w.devices.iter().any(|x| x.id == seeding && !x.this), "{:?}", d.w.devices);

    // this device asks; the seven pictures are the same on both devices (compared here, as a person would)
    d.trust(TrustCmd::Request { device: None });
    let emoji = d.pictures();
    let crate::model::Verify::Emoji { device, .. } = d.w.verifies.last().cloned().unwrap() else { unreachable!() };
    assert!(device.contains(&seeding), "{device}");
    d.compare_and_finish(&responder, &emoji);
    let id = d.alice.id.clone();
    d.signed.sign_out(&id);
}

// #803: the other device (Element X) accepts with SAS and the QR methods and starts nothing: this device starts the comparison
// spec: CHAT-302, CHAT-312, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_trust_a_device_that_only_accepts_the_request_is_asked_to_compare_by_this_one() {
    use crate::model::TrustCmd;
    let Some(mut d) = new_device_of_alice("matrix-env-trust-accept-only") else { return };
    let responder = Helper::spawn(&d.tool, &["verify-responder", "--user", "alice", "--timeout-secs", "600", "--mode", "accept-only"]);
    responder.wait_for("READY", test_dir::HANG_GUARD);
    d.trust(TrustCmd::Request { device: None });
    let emoji = d.pictures();
    d.compare_and_finish(&responder, &emoji);
    let id = d.alice.id.clone();
    d.signed.sign_out(&id);
}

// the other way round: a new device of alice's asks this one (CHAT-303), says it can show and scan QR codes and waits for
// this one to start the comparison (#803); this one accepts and compares
// spec: CHAT-303, CHAT-312, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_trust_a_request_of_another_device_is_accepted_and_the_comparison_started_by_this_one() {
    use crate::model::{TrustCmd, Verify};
    let Some(key) = alice_recovery_key() else { return };
    let Some(mut d) = new_device_of_alice("matrix-env-trust-incoming") else { return };
    // a device that is verified already, as a laptop is that a phone asks
    d.trust(TrustCmd::Recover(key));
    d.signed.watch(&mut d.w, "the recovery", |w| w.recovers.last() == Some(&crate::model::Recover::Done));
    let asker = Helper::spawn(&d.tool, &["verify-request", "--user", "alice", "--mode", "accept-only", "--delay-secs", "20"]);
    d.signed.watch(&mut d.w, "the request of another device", |w| matches!(w.verifies.last(), Some(Verify::Incoming { .. })));
    d.trust(TrustCmd::Accept);
    let emoji = d.pictures();
    d.compare_and_finish(&asker, &emoji);
    let id = d.alice.id.clone();
    d.signed.sign_out(&id);
}

// the account's identity signed this device, but nobody verified that identity here: the state and the list of devices both say "not verified",
// until the recovery key verifies the identity
// spec: CHAT-300, CHAT-301, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_trust_a_device_that_was_signed_without_a_comparison_is_not_called_verified() {
    use crate::model::{Recover, TrustCmd, TrustState};
    let Some(key) = alice_recovery_key() else { return };
    let Some(mut d) = new_device_of_alice("matrix-env-trust-signed") else { return };
    let device = d.alice.device_id.clone();
    assert_eq!(tool_says(&d.tool, &["sign-device", "--user", "alice", "--device", &device], "sign-device"), format!("SIGNED {device}"));
    // each list asks the server for the account's devices first, so the signature is known here after the first one, and what the state makes of
    // it was told before the second one is there
    for _ in 0..2 {
        d.w.devices.clear();
        d.trust(TrustCmd::ListDevices);
        d.signed.watch(&mut d.w, "the devices", |w| w.devices.iter().any(|x| x.this));
        assert!(d.w.devices.iter().all(|x| !x.verified), "{:?}", d.w.devices);
    }
    assert!(d.w.trusts.iter().all(|t| *t == TrustState::Unverified), "{:?}", d.w.trusts);
    // the recovery key verifies the identity: now both say so
    d.trust(TrustCmd::Recover(key));
    d.signed.watch(&mut d.w, "the recovery", |w| w.recovers.last() == Some(&Recover::Done));
    d.signed.watch(&mut d.w, "a verified device", |w| w.info.as_ref().is_some_and(|i| i.trust == TrustState::Verified));
    d.trust(TrustCmd::ListDevices);
    d.signed.watch(&mut d.w, "the verified device in the list", |w| w.devices.iter().any(|x| x.this && x.verified));
    let id = d.alice.id.clone();
    d.signed.sign_out(&id);
}

// spec: CHAT-302, CHAT-312, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_trust_a_cancel_after_the_request_is_ready_stops_the_other_device_too() {
    use crate::model::{TrustCmd, Verify};
    let Some(mut d) = new_device_of_alice("matrix-env-trust-cancel") else { return };
    let responder = Helper::spawn(&d.tool, &["verify-responder", "--user", "alice", "--timeout-secs", "600", "--mode", "accept-only"]);
    responder.wait_for("READY", test_dir::HANG_GUARD);
    d.trust(TrustCmd::Request { device: None });
    responder.wait_for("ready, waiting", test_dir::HANG_GUARD);
    d.trust(TrustCmd::Cancel);
    d.signed.watch(&mut d.w, "the end of the verification", |w| w.verifies.last().is_some_and(Verify::finished));
    assert!(matches!(d.w.verifies.last(), Some(Verify::Cancelled { reason }) if reason.contains("you cancelled it")), "{:?}", d.w.verifies);
    let theirs = responder.wait_for("CANCELLED", test_dir::HANG_GUARD);
    assert!(!theirs.is_empty());
    let id = d.alice.id.clone();
    d.signed.sign_out(&id);
}

/// A command of the seeding tool that ends: the value of its output line that starts with `key: `.
/// It may wait for the server's rate limit on rooms (the tool waits as the server asks, a minute or so each).
fn tool_says(tool: &std::path::Path, args: &[&str], key: &str) -> String {
    let helper = Helper::spawn(tool, args);
    let line = helper.wait_for(&format!("{key}: "), Duration::from_secs(420));
    line.split_once(": ").map(|(_, v)| v.trim().to_string()).unwrap_or_default()
}

// ---- sending (CHAT-509 to CHAT-516, #847): Alice writes, Bob reads --------------------------------------------------

/// Two accounts of the stack in one window, each with the chat it started and what that delivered: Alice, who writes,
/// and Bob, who reads. Both are new devices that nobody verified (the way Shale is on a person's first start).
struct Duo {
    signed: Signed,
    alice: AccountInfo,
    bob: AccountInfo,
    wa: Watch,
    wb: Watch,
}

impl Duo {
    fn up(stack: &Stack, dir: &TestDir) -> Duo {
        let mut signed = Signed::open(dir);
        let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
        let bob = stack.sign_in(&mut signed, &stack.env.bob, None, false);
        for id in [&alice.id, &bob.id] {
            signed.window.handle.send(Command::ChatStart { account: id.clone() });
        }
        let mut duo = Duo { signed, alice, bob, wa: Watch::default(), wb: Watch::default() };
        duo.until("both connections", |a, b| a.syncing() && b.syncing());
        duo
    }

    /// Take in the next update of either account's chat.
    fn step(&mut self) {
        match self.signed.window.handle.recv_timeout(Duration::from_millis(250)) {
            Some(Event::Chat { account, update }) => {
                if account == self.alice.id {
                    self.wa.take(*update)
                } else {
                    self.wb.take(*update)
                }
            }
            Some(Event::Failed { message, .. }) => panic!("a command failed: {message}"),
            _ => {}
        }
    }

    /// Updates until `done` says so (panics when the guard against a hang ends).
    fn until(&mut self, what: &str, mut done: impl FnMut(&Watch, &Watch) -> bool) {
        let deadline = Instant::now() + test_dir::HANG_GUARD;
        while !done(&self.wa, &self.wb) {
            assert!(Instant::now() < deadline, "the guard against a hang ended while waiting for {what}; alice: {:?} {:?}; bob: {:?} {:?}", self.wa.errors, self.wa.info, self.wb.errors, self.wb.info);
            self.step();
        }
    }

    /// Take in updates for this long (nothing is expected: the test looks at what did not happen).
    fn listen(&mut self, seconds: u64) {
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            self.step();
        }
    }

    /// Both open a room: its timeline is loaded for each.
    fn open(&mut self, room: &str) -> crate::model::TimelineId {
        use crate::model::{ChatCommand, TimelineId};
        let id = TimelineId::room(room);
        self.until("the room in both lists", |a, b| a.rooms.get(room).is_some() && b.rooms.get(room).is_some());
        for account in [self.alice.id.clone(), self.bob.id.clone()] {
            self.signed.chat(&account, ChatCommand::OpenRoom { room: room.to_string() });
        }
        self.until("both timelines", |a, b| a.timelines.get(&id).is_some_and(|t| t.loaded) && b.timelines.get(&id).is_some_and(|t| t.loaded));
        id
    }

    fn alice_sends(&mut self, room: &str, body: &str, html: Option<&str>) {
        let message = crate::model::Outgoing { body: body.to_string(), html: html.map(str::to_string) };
        self.signed.chat(&self.alice.id.clone(), crate::model::ChatCommand::Send { room: room.to_string(), message });
    }
}

/// A room of Bob's own for a test that sends (the seeded rooms stay as they were seeded): encrypted, Alice is in it.
fn scratch_room(tool: &std::path::Path) -> String {
    tool_says(tool, &["scratch-room"], "room")
}

/// A text that no other run of the tests has used.
fn unique(what: &str) -> String {
    format!("{what} {}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default())
}

// spec: CHAT-514
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_the_encryption_of_a_room_is_known_to_the_list_before_anything_is_sent() {
    use crate::model::Encryption;
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    // (this test uses an encrypted scratch room; the stack's Synapse no longer encrypts rooms by default, #920, and the
    // unencrypted room is `send_open`; the warning for one is also tested with the made-up source and the unit tests)
    let dir = TestDir::new("matrix-env-send-plain");
    let room = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    duo.until("the room in both lists", |a, b| a.rooms.get(&room).is_some() && b.rooms.get(&room).is_some());
    // the state is known, not "unknown" (the box would be off): the room list takes it from the SDK, and the real
    // source asks the server before it hands a message over
    assert_eq!(duo.wa.rooms.get(&room).map(|r| r.encryption), Some(Encryption::Encrypted), "{:?}", duo.wa.rooms.get(&room));
    assert_eq!(duo.wb.rooms.get(&room).map(|r| r.encryption), Some(Encryption::Encrypted));
    let id = duo.open(&room);
    let text = unique("to the encrypted room");
    duo.alice_sends(&room, &text, None);
    duo.until("Bob has it", |_, b| b.events(&id).iter().any(|e| matches!(&e.content, crate::model::Content::Message(m) if m.body == text)));
    assert!(duo.wa.errors.is_empty(), "nothing was refused: {:?}", duo.wa.errors);
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-516
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_by_default_an_unsigned_device_of_an_unverified_bob_gets_the_key_and_reads() {
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    // Bob has two devices that nobody verified (two sign-ins): by default (Element X's strategy) both get the key and read
    let (dir, dir2) = (TestDir::new("matrix-env-send-keys"), TestDir::new("matrix-env-send-keys-2"));
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let mut second = Signed::open(&dir2);
    let bob2 = stack.sign_in(&mut second, &stack.env.bob, None, false);
    second.window.handle.send(Command::ChatStart { account: bob2.id.clone() });
    let mut w2 = Watch::default();
    second.watch(&mut w2, "the second device's connection", |w| w.syncing());
    let id = duo.open(&group);
    second.chat(&bob2.id, crate::model::ChatCommand::OpenRoom { room: group.clone() });
    second.watch(&mut w2, "the second device's timeline", |w| w.timelines.get(&id).is_some_and(|t| t.loaded));
    let text = unique("for both devices of Bob");
    duo.alice_sends(&group, &text, None);
    duo.until("the first device reads it", |_, b| b.events(&id).iter().any(|e| matches!(&e.content, crate::model::Content::Message(m) if m.body == text)));
    second.watch(&mut w2, "the second, unsigned device reads it", |w| w.events(&id).iter().any(|e| matches!(&e.content, crate::model::Content::Message(m) if m.body == text)));
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
    second.sign_out(&bob2.id);
}

// ---- what `matrix-seed seed-send` provides (#862): a bob whom alice verified, a second room, an unsigned device of bob ----

/// The seed manifest, when the stack has what `matrix-seed seed-send` makes.
fn seed_send_manifest() -> Option<serde_json::Value> {
    let seed = seed_manifest()?;
    if seed["rooms"]["send_second"]["room_id"].is_null() {
        eprintln!("SKIPPED: the stack is not seeded for the sending tests (run `matrix-seed seed-send`, #862): this was NOT tested");
        return None;
    }
    Some(seed)
}

impl Duo {
    /// Alice's new device unlocks her keys with the recovery key, so that it is verified and counts Bob as verified (the
    /// seeder signed his identity with her keys).
    fn alice_recovers(&mut self, key: crate::model::Secret) {
        use crate::model::{Recover, TrustCmd};
        let account = self.alice.id.clone();
        self.signed.trust(&account, TrustCmd::Recover(key));
        self.until("the end of the recovery", |a, _| a.recovers.last() == Some(&Recover::Done));
        self.until("a verified device of Alice", |a, _| a.info.as_ref().is_some_and(|i| i.trust == crate::model::TrustState::Verified));
    }

    fn sign_out(mut self) {
        let (a, b) = (self.alice.id.clone(), self.bob.id.clone());
        self.signed.sign_out(&a);
        self.signed.sign_out(&b);
    }
}

fn has_text(events: Vec<crate::model::EventItem>, text: &str) -> bool {
    events.iter().any(|e| matches!(&e.content, crate::model::Content::Message(m) if m.body == text))
}

/// Whether a message with this `body` carries exactly this `formatted_body`.
fn has_formatted(events: Vec<crate::model::EventItem>, text: &str, html: &str) -> bool {
    events.iter().any(|e| matches!(&e.content, crate::model::Content::Message(m) if m.body == text && m.formatted.as_deref() == Some(html)))
}

// spec: CHAT-531, CHAT-514, CHAT-516, CHAT-503
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_the_seeded_stack_has_a_second_room_an_unsigned_second_device_of_bob_and_names_its_unencrypted_room_or_the_gap() {
    use crate::model::Encryption;
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_send_manifest() else { return };
    let dir = TestDir::new("matrix-env-send-seeded");
    // the seeder made Bob's second device
    assert_eq!(seed["users"]["bob2"]["device_id"], "SEEDBOB2", "{}", seed["users"]);
    assert_ne!(seed["users"]["bob2"]["device_id"], seed["users"]["bob"]["device_id"]);
    let second = seed_room(&seed, "send_second");
    let mut duo = Duo::up(&stack, &dir);
    duo.until("the second room in both lists", |a, b| a.rooms.get(&second).is_some() && b.rooms.get(&second).is_some());
    assert_eq!(duo.wa.rooms.get(&second).map(|r| r.encryption), Some(Encryption::Encrypted));
    // Alice writes in it, Bob reads: a seeded room instead of a scratch room
    let id = duo.open(&second);
    let text = unique("to the second room");
    let html = format!("<p>{text} <strong>bold</strong></p>");
    duo.alice_sends(&second, &text, Some(&html));
    duo.until("Bob has it", |_, b| has_text(b.events(&id), &text));
    assert!(has_formatted(duo.wb.events(&id), &text, &html), "Bob reads body and formatted_body in the encrypted room (CHAT-503)");
    // the room without encryption (CHAT-514): there when the server lets one be made; otherwise the seeder says it cannot be
    match seed["rooms"]["send_open"]["room_id"].as_str() {
        Some(open) => {
            duo.until("the open room in both lists", |a, b| a.rooms.get(open).is_some() && b.rooms.get(open).is_some());
            assert_eq!(duo.wa.rooms.get(open).map(|r| r.encryption), Some(Encryption::Plain), "{:?}", duo.wa.rooms.get(open));
            let open_id = duo.open(open);
            let text = unique("to the room without encryption");
            let html = format!("<p>{text} <em>plain</em></p>");
            duo.alice_sends(open, &text, Some(&html));
            duo.until("Bob has it", |_, b| has_text(b.events(&open_id), &text));
            assert!(has_formatted(duo.wb.events(&open_id), &text, &html), "Bob reads body and formatted_body in the room without encryption (CHAT-503)");
        }
        None => {
            let gap = seed["rooms"]["send_second"]["notes"]["unencrypted_room"].as_str();
            assert!(gap.is_some(), "no room without encryption and no gap named: {}", seed["rooms"]["send_second"]["notes"]);
            eprintln!("GAP (CHAT-514): the stack cannot make a room without encryption: {}", gap.unwrap_or_default());
        }
    }
    assert!(duo.wa.errors.is_empty(), "{:?}", duo.wa.errors);
    duo.sign_out();
}

// spec: CHAT-516
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_to_a_bob_that_alice_verified_fails_naming_him_while_he_has_an_unsigned_device_and_nobody_gets_the_message() {
    use crate::model::SendState;
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_send_manifest() else { return };
    let Some(key) = alice_recovery_key() else { return };
    let dir = TestDir::new("matrix-env-send-verified");
    let (room, bob) = (seed_room(&seed, "send_second"), stack.env.user_id(&stack.env.bob));
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&room);
    duo.alice_recovers(key);
    let text = unique("to a verified Bob");
    duo.alice_sends(&room, &text, None);
    // Bob's sign-in here and SEEDBOB2 are devices that Bob did not sign: Element X's default stops the send
    // (the SDK lists every verified person with an unsigned device, and Alice's own devices may be in it too:
    // the failure names Bob and offers only Bob, never the sender, whichever comes first, #919)
    let failed = |a: &Watch| a.events(&id).iter().any(|e| e.own && matches!(&e.send, Some(SendState::Failed { identities, why }) if why.contains(&bob) && why.contains("Withdraw") && *identities == [bob.clone()]));
    duo.until("the send failed naming Bob", |a, _| failed(a));
    duo.listen(5);
    assert!(!has_text(duo.wb.events(&id), &text), "Bob never got it");
    duo.sign_out();
}

// spec: CHAT-516
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_with_the_switch_on_an_unsigned_device_of_a_verified_bob_gets_no_key_and_says_so() {
    use crate::model::{Content, SendPolicy, UtdReason};
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_send_manifest() else { return };
    let Some(key) = alice_recovery_key() else { return };
    let dir = TestDir::new("matrix-env-send-withheld");
    let room = seed_room(&seed, "send_second");
    let mut duo = Duo::up(&stack, &dir);
    duo.alice_recovers(key);
    // the switch on: every client is built again with Element X's opt-in
    duo.signed.window.handle.send(Command::SetPolicy(SendPolicy { exclude_insecure: true, receipts: Default::default() }));
    duo.until("both clients built again", |a, b| a.restarts >= 1 && b.restarts >= 1);
    let id = duo.open(&room);
    duo.until("both connections", |a, b| a.syncing() && b.syncing());
    let text = unique("with the switch on");
    duo.alice_sends(&room, &text, None);
    // Alice's send goes through (no error): the devices that are not signed get a note instead of the key
    duo.until("Alice's message on the server", |a, _| a.events(&id).iter().any(|e| e.own && e.send.is_none() && e.event_id.starts_with('$') && matches!(&e.content, Content::Message(m) if m.body == text)));
    duo.until("Bob's unsigned device told the key was kept back", |_, b| b.events(&id).iter().any(|e| matches!(e.content, Content::Undecryptable(UtdReason::WithheldUnverified))));
    assert!(!has_text(duo.wb.events(&id), &text), "Bob's unsigned device cannot read it");
    assert!(duo.wa.errors.is_empty(), "{:?}", duo.wa.errors);
    duo.sign_out();
}

/// Alice has read a message of Bob's with this setting; what Bob's client sees of her receipt (`receipt-seen`).
fn receipt_after_reading(mode: crate::model::ReceiptMode, public: bool, wait_secs: &str) -> Option<String> {
    use crate::model::{ChatCommand, SendPolicy};
    let stack = Stack::up()?;
    let seed = seed_send_manifest()?;
    let tool = seed_tool()?;
    let dir = TestDir::new("matrix-env-send-receipt");
    let room = seed_room(&seed, "send_second");
    let mut duo = Duo::up(&stack, &dir);
    // the setting is the one of the rooms opened afterwards
    duo.signed.window.handle.send(Command::SetPolicy(SendPolicy { exclude_insecure: false, receipts: mode }));
    let id = duo.open(&room);
    let event = tool_says(&tool, &["scratch-send", "--room", &room, "--text", &unique("for the receipt")], "event");
    duo.until("Bob's message in Alice's timeline", |a, _| a.events(&id).iter().any(|e| e.event_id == event));
    let account = duo.alice.id.clone();
    duo.signed.chat(&account, ChatCommand::MarkRead { room: room.clone(), public });
    duo.listen(3);
    assert!(duo.wa.errors.is_empty(), "{:?}", duo.wa.errors);
    let seen = tool_says(&tool, &["receipt-seen", "--room", &room, "--event", &event, "--wait-secs", wait_secs], "receipt");
    duo.sign_out();
    Some(seen)
}

// spec: CHAT-517
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_a_public_receipt_of_alice_is_seen_by_bob_a_private_one_is_not() {
    use crate::model::ReceiptMode;
    if let Some(seen) = receipt_after_reading(ReceiptMode::Public, true, "60") {
        assert_eq!(seen, "seen", "Bob's client sees the public receipt of Alice");
        let private = receipt_after_reading(ReceiptMode::Private, false, "10").unwrap();
        assert!(private.starts_with("none"), "no one but Alice sees a private receipt");
    }
}

impl Duo {
    /// Alice's message of this text is in her timeline with its event id (the remote echo), and Bob has it too: its event id.
    fn both_have(&mut self, id: &crate::model::TimelineId, body: &str) -> String {
        let has = |events: Vec<crate::model::EventItem>| events.into_iter().find(|e| e.send.is_none() && e.event_id.starts_with('$') && matches!(&e.content, crate::model::Content::Message(m) if m.body == body)).map(|e| e.event_id);
        self.until("the message in both timelines", |a, b| has(a.events(id)).is_some() && has(b.events(id)).is_some());
        has(self.wa.events(id)).unwrap()
    }
}

// spec: CHAT-533, CHAT-534 (#863)
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_a_queued_edit_and_a_queued_deletion_leave_no_pending_line_once_the_server_has_them() {
    use crate::model::{ChatCommand, Content, Outgoing, TimelineId};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-change-line");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let (old, new) = (unique("before the edit"), unique("after the edit"));
    duo.alice_sends(&group, &old, None);
    let event = duo.both_have(&id, &old);
    let alice = duo.alice.id.clone();
    // the SDK reports the pending edit on the item itself: whatever it says while the queue is at it, it says nothing once the server has the
    // replacement (a state that stayed would show a line that never goes)
    duo.signed.chat(&alice, ChatCommand::Edit { timeline: TimelineId::room(&group), item: event.clone(), message: Outgoing { body: new.clone(), html: None } });
    duo.until("the replacement is there and nothing is pending", |a, b| {
        let item = |events: Vec<crate::model::EventItem>| events.into_iter().find(|e| e.event_id == event);
        item(a.events(&id)).is_some_and(|e| e.change.is_none() && matches!(&e.content, Content::Message(m) if m.body == new && m.edited)) && item(b.events(&id)).is_some_and(|e| matches!(&e.content, Content::Message(m) if m.body == new))
    });
    // and the same for the deletion
    duo.signed.chat(&alice, ChatCommand::Delete { room: group.clone(), item: event.clone(), reason: None });
    duo.until("the message is deleted for both and nothing is pending", |a, b| {
        let gone = |events: Vec<crate::model::EventItem>| events.iter().any(|e| e.event_id == event && e.content == Content::Redacted && e.change.is_none());
        gone(a.events(&id)) && gone(b.events(&id))
    });
    assert!(duo.wa.errors.is_empty(), "{:?}", duo.wa.errors);
    // (A queue that gives up on an edit or a deletion, and the restart after it, cannot be made on this stack: the server accepts what
    // an own message asks. Those two are checked on the SDK's states in `chat_map.rs` and with the made-up source.)
    let b = duo.bob.id.clone();
    duo.signed.sign_out(&alice);
    duo.signed.sign_out(&b);
}

/// The bodies of the text messages, the other event types and the redacted events the server has of a room.
async fn on_server(room: &matrix_sdk::Room) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut options = matrix_sdk::room::MessagesOptions::backward();
    options.limit = matrix_sdk::ruma::UInt::from(50u32);
    let (mut bodies, mut kinds, mut redacted) = (Vec::new(), Vec::new(), Vec::new());
    for event in room.messages(options).await.unwrap().chunk {
        let json: serde_json::Value = serde_json::from_str(event.raw().json().get()).unwrap();
        let kind = json["type"].as_str().unwrap_or_default().to_string();
        match json["content"]["body"].as_str() {
            Some(body) => bodies.push(body.to_string()),
            None if json["unsigned"]["redacted_because"].is_object() => redacted.push(json["event_id"].as_str().unwrap().to_string()),
            None => {}
        }
        kinds.push(kind);
    }
    (bodies, kinds, redacted)
}

/// The real queues, with a removal that can fail half way: one thing goes, then the store "fails".
struct HalfQueues {
    real: super::chat_send::SdkQueues,
    fails: Arc<AtomicBool>,
}

impl super::chat_ids::Kv for HalfQueues {
    async fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, String> {
        super::chat_ids::Kv::get(&self.real, key).await
    }

    async fn set(&self, key: &[u8], value: Vec<u8>) -> Result<(), String> {
        super::chat_ids::Kv::set(&self.real, key, value).await
    }
}

impl super::chat_resend::Queues for HalfQueues {
    async fn rooms(&self) -> Result<Vec<String>, String> {
        self.real.rooms().await
    }

    async fn waiting(&self, room: &str) -> Result<Vec<super::chat_resend::Waiting>, String> {
        self.real.waiting(room).await
    }

    async fn switch(&self, room: &str, on: bool) {
        self.real.switch(room, on).await;
    }

    async fn remove(&self, room: &str, keys: &std::collections::BTreeSet<String>) -> Result<(), String> {
        if !self.fails.load(Ordering::SeqCst) {
            return self.real.remove(room, keys).await;
        }
        self.real.remove(room, &keys.iter().take(1).cloned().collect()).await?;
        Err("the store is broken".into())
    }
}

// spec: CHAT-583
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_delete_of_what_waited_too_long_removes_only_that_from_the_real_queue() {
    use super::chat_resend::{system_now, Gate, Signal, Step, TOO_OLD_MS};
    use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-send-held");
    let store = TestDir::new("matrix-env-send-held-store");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    // the chat is not started: the bare client below is the only user of alice's device
    let session = session_of(&root_of(&dir), &signed.window.sessions, &alice.id);
    let open = || async {
        let client = matrix_sdk::Client::builder().homeserver_url(&stack.env.homeserver).sqlite_store(store.path(), None).build().await.unwrap();
        client.restore_session(session.clone()).await.unwrap();
        client
    };
    runtime().block_on(async {
        let first = open().await;
        let room = first.create_room(matrix_sdk::ruma::api::client::room::create_room::v3::Request::new()).await.unwrap();
        let room_id = room.room_id().to_owned();
        first.sync_once(Default::default()).await.unwrap();
        let text = |body: &str| RoomMessageEventContent::text_plain(body);
        let sent = room.send(text("sent and then deleted")).await.unwrap().response.event_id;
        super::chat_send::hold_queues(&first).await;
        let queue = room.send_queue();
        let old = queue.send(text("old, to be removed").into()).await.unwrap();
        old.react("+1".to_string()).await.unwrap();
        queue.send(text("old too, to be removed").into()).await.unwrap();
        queue.send_attachment("old.txt", mime::TEXT_PLAIN, b"old file".to_vec(), Default::default()).await.unwrap();
        queue.redact(sent.clone(), None).await.unwrap();
        // what follows is written after the cut, what is above before it
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let cut = system_now();
        tokio::time::sleep(Duration::from_millis(1500)).await;
        queue.send(text("young, to be sent").into()).await.unwrap();
        drop((old, queue, room, first));

        // after a restart, as the gate meets it: no queue object exists yet
        let client = open().await;
        super::chat_send::hold_queues(&client).await;
        let fails = Arc::new(AtomicBool::new(true));
        let queues = HalfQueues { real: super::chat_send::SdkQueues(client.clone()), fails: fails.clone() };
        let mut gate = Gate::new(queues, Arc::new(move || cut + TOO_OLD_MS));
        let id = room_id.to_string();
        let delete = |step: &Step| {
            let (room, _, set) = step.tell.last().expect("a question").clone();
            Signal::Answer { room, send: false, set }
        };
        let asked = gate.on(Signal::Connected).await;
        assert_eq!(asked.error, None);
        assert_eq!(asked.tell.iter().map(|t| (t.0.clone(), t.1)).collect::<Vec<_>>(), [(id.clone(), 4)], "both messages, the reaction and the file; not the deletion");

        // the store fails half way: what is left waits, its queue stays off and nothing of it reaches the server
        let failed = gate.on(delete(&asked)).await;
        assert!(failed.error.as_deref().is_some_and(|e| e.contains("the store is broken")), "{failed:?}");
        let left = failed.tell.last().map_or(0, |t| t.1);
        assert!((1..4).contains(&left), "{failed:?}");
        assert!(!client.get_room(&room_id).unwrap().send_queue().is_enabled());
        tokio::time::sleep(Duration::from_secs(2)).await;
        client.sync_once(Default::default()).await.unwrap();
        let (bodies, _, redacted) = on_server(&client.get_room(&room_id).unwrap()).await;
        assert_eq!((bodies, redacted), (vec!["sent and then deleted".to_string()], vec![]), "nothing went out");

        // asked again about what is left, and the removal works
        fails.store(false, Ordering::SeqCst);
        let step = gate.on(delete(&failed)).await;
        assert_eq!(step.error, None);
        assert_eq!(step.tell.last().map(|t| (t.0.clone(), t.1)), Some((id, 0)));
        let mut empty = false;
        for _ in 0..600 {
            let requests = matrix_sdk::StateStore::load_send_queue_requests(client.state_store(), &room_id).await.unwrap();
            let dependents = matrix_sdk::StateStore::load_dependent_queued_requests(client.state_store(), &room_id).await.unwrap();
            empty = requests.is_empty() && dependents.is_empty();
            if empty {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(empty, "what is left went out");
        client.sync_once(Default::default()).await.unwrap();
        let (bodies, kinds, redacted) = on_server(&client.get_room(&room_id).unwrap()).await;
        assert_eq!(bodies, ["young, to be sent"], "nothing removed reached the server");
        assert!(!kinds.iter().any(|k| k == "m.reaction"), "{kinds:?}");
        assert!(redacted.contains(&sent.to_string()), "the deletion went out: {redacted:?}");
        client.get_room(&room_id).unwrap().leave().await.unwrap();
    });
    signed.sign_out(&alice.id);
}

// spec: CHAT-584
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_with_a_host_that_can_ask_a_message_still_goes_out_through_the_gate() {
    use crate::model::{ChatCommand, Outgoing, TimelineId};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-gate");
    let room = scratch_room(&tool);
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::AskAboutWaiting);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    signed.watch(&mut w, "the room and the connection", |w| w.syncing() && w.rooms.get(&room).is_some());
    let id = TimelineId::room(&room);
    signed.chat(&alice.id, ChatCommand::OpenRoom { room: room.clone() });
    signed.watch(&mut w, "the timeline", |w| w.timelines.get(&id).is_some_and(|t| t.loaded));
    let text = unique("through the gate");
    signed.chat(&alice.id, ChatCommand::Send { room: room.clone(), message: Outgoing { body: text.clone(), html: None } });
    signed.watch(&mut w, "the server's echo", |w| sent_event(w.events(&id), &text).is_some());
    assert!(w.held.is_empty() && w.errors.is_empty(), "{:?} {:?}", w.held, w.errors);
    signed.sign_out(&alice.id);
}

impl Duo {
    /// Both open a thread of a room: its timeline is loaded for each.
    fn open_thread(&mut self, room: &str, root: &str) -> crate::model::TimelineId {
        use crate::model::{ChatCommand, TimelineId};
        let id = TimelineId::thread(room, root);
        for account in [self.alice.id.clone(), self.bob.id.clone()] {
            self.signed.chat(&account, ChatCommand::OpenThread { room: room.to_string(), root: root.to_string() });
        }
        self.until("both thread timelines", |a, b| a.timelines.get(&id).is_some_and(|t| t.loaded) && b.timelines.get(&id).is_some_and(|t| t.loaded));
        id
    }
}

/// The event of this text in a list of events (the remote echo: with its event id).
fn sent_event(events: Vec<crate::model::EventItem>, body: &str) -> Option<crate::model::EventItem> {
    events.into_iter().find(|e| e.send.is_none() && e.event_id.starts_with('$') && matches!(&e.content, crate::model::Content::Message(m) if m.body == body))
}

// spec: CHAT-535
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_bob_sees_the_reply_with_its_quote_and_the_mention() {
    use crate::model::{ChatCommand, Outgoing};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-reply");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let asked = unique("Bob asks a question");
    let theirs = tool_says(&tool, &["scratch-send", "--room", &group, "--text", &asked], "event");
    duo.until("Bob's message in Alice's timeline", |a, _| a.events(&id).iter().any(|e| e.event_id == theirs));
    // Alice answers it (what the window hands over after the hold): the SDK makes the relation and the mention
    let (answer, html) = (unique("Alice answers with **bold**"), "<p>Alice answers with <strong>bold</strong></p>".to_string());
    let (queued, mentions) = (duo.wa.queued, duo.wb.rooms.get(&group).map_or(0, |r| r.mentions));
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Reply { timeline: id.clone(), to: theirs.clone(), message: Outgoing { body: answer.clone(), html: Some(html.clone()) } });
    duo.until("the reply in both timelines", |a, b| sent_event(a.events(&id), &answer).is_some() && sent_event(b.events(&id), &answer).is_some());
    assert!(duo.wa.queued > queued, "the chat said the reply is in the stored send queue");
    let read = sent_event(duo.wb.events(&id), &answer).unwrap();
    assert_eq!(read.sender.user_id, duo.alice.user_id);
    let quote = read.in_reply_to.clone().expect("Bob reads it as a reply");
    assert_eq!((quote.event_id.as_str(), quote.preview.as_deref()), (theirs.as_str(), Some(asked.as_str())), "the quote is Bob's own message: {quote:?}");
    assert!(matches!(&read.content, crate::model::Content::Message(m) if m.formatted.as_deref() == Some(html.as_str())), "{read:?}");
    assert_eq!(duo.wb.events(&id).iter().filter(|e| matches!(&e.content, crate::model::Content::Message(m) if m.body == answer)).count(), 1, "one reply, no second copy");
    // the reply mentions Bob (`m.mentions`, which the SDK adds): the room counts a mention for him
    duo.until("the mention in Bob's room list", |_, b| b.rooms.get(&group).is_some_and(|r| r.mentions > mentions));
    // a reply to a message that is not there is refused in words, and nothing is sent
    let errors = duo.wa.errors.len();
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Reply { timeline: id.clone(), to: "$not-an-event-of-this-room:example.org".into(), message: Outgoing { body: "lost".into(), html: None } });
    duo.until("the refusal in words", |a, _| a.errors.len() > errors);
    assert!(duo.wa.errors.last().unwrap().contains("The reply could not be queued"), "{:?}", duo.wa.errors);
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-536
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_a_thread_reply_of_alice_is_a_thread_reply_for_bob_and_counts_under_the_root() {
    use crate::model::{ChatCommand, Outgoing};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-thread");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    // a message that has no thread: its first reply makes it the root
    let root_text = unique("a message that gets a thread");
    duo.alice_sends(&group, &root_text, None);
    let root = duo.both_have(&id, &root_text);
    let thread = duo.open_thread(&group, &root);
    let reply = unique("the first thread reply");
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::SendThread { room: group.clone(), root: root.clone(), message: Outgoing { body: reply.clone(), html: None } });
    duo.until("the reply in both thread timelines", |a, b| sent_event(a.events(&thread), &reply).is_some() && sent_event(b.events(&thread), &reply).is_some());
    let read = sent_event(duo.wb.events(&thread), &reply).unwrap();
    assert_eq!((read.thread_root.as_deref(), read.sender.user_id.as_str()), (Some(root.as_str()), duo.alice.user_id.as_str()), "Bob reads a thread reply: {read:?}");
    // the room says how many replies the root has and what the latest one is, for both
    duo.until("the count under the root", |a, b| {
        let counted = |events: Vec<crate::model::EventItem>| events.iter().any(|e| e.event_id == root && e.thread.as_ref().is_some_and(|t| t.reply_count == 1 && t.latest_preview.contains(&reply)));
        counted(a.events(&id)) && counted(b.events(&id))
    });
    // a second one, from the thread's box too, and a reply inside the thread (`send_reply` on the thread's timeline) is a thread reply as well
    let answer = unique("an answer inside the thread");
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Reply { timeline: thread.clone(), to: read.event_id.clone(), message: Outgoing { body: answer.clone(), html: None } });
    duo.until("the answer in Bob's thread", |_, b| sent_event(b.events(&thread), &answer).is_some());
    let inner = sent_event(duo.wb.events(&thread), &answer).unwrap();
    assert_eq!(inner.thread_root.as_deref(), Some(root.as_str()));
    assert_eq!(inner.in_reply_to.as_ref().map(|r| r.event_id.as_str()), Some(read.event_id.as_str()), "a reply with its quote, inside the thread");
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-533, CHAT-536
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_alice_edits_her_thread_reply_in_the_threads_timeline_and_bob_reads_the_replacement() {
    use crate::model::{ChatCommand, Content, Outgoing, TimelineId};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-thread-edit");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let root_text = unique("a message that gets a thread to edit in");
    duo.alice_sends(&group, &root_text, None);
    let root = duo.both_have(&id, &root_text);
    let thread = duo.open_thread(&group, &root);
    let (old, new) = (unique("the thread reply"), unique("the corrected thread reply"));
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::SendThread { room: group.clone(), root: root.clone(), message: Outgoing { body: old.clone(), html: None } });
    duo.until("the reply in both thread timelines", |a, b| sent_event(a.events(&thread), &old).is_some() && sent_event(b.events(&thread), &old).is_some());
    let reply = sent_event(duo.wa.events(&thread), &old).unwrap().event_id;
    // the edit names the thread's timeline (what the panel's box hands over): Bob reads the replacement in the thread
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Edit { timeline: thread.clone(), item: reply.clone(), message: Outgoing { body: new.clone(), html: None } });
    duo.until("the replacement in both thread timelines", |a, b| {
        let edited = |events: Vec<crate::model::EventItem>| events.iter().any(|e| e.event_id == reply && matches!(&e.content, Content::Message(m) if m.body == new && m.edited));
        edited(a.events(&thread)) && edited(b.events(&thread))
    });
    assert_eq!(duo.wb.events(&thread).iter().filter(|e| matches!(&e.content, Content::Message(m) if m.body == old || m.body == new)).count(), 1, "an edit is no new message");
    // somebody else's message is refused with the thread's timeline, so that the text returns to the thread's box
    let theirs = tool_says(&tool, &["scratch-send", "--room", &group, "--text", &unique("Bob's words")], "event");
    duo.until("Bob's message in Alice's room", |a, _| a.events(&id).iter().any(|e| e.event_id == theirs));
    let errors = duo.wa.errors.len();
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Edit { timeline: TimelineId::thread(&group, &root), item: theirs, message: Outgoing { body: "not mine to change".into(), html: None } });
    duo.until("the refusal", |a, _| a.errors.len() > errors);
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

/// The reactions of a message in a timeline: key and how many.
fn reactions_of(events: Vec<crate::model::EventItem>, event: &str) -> Vec<(String, usize, bool)> {
    events.into_iter().find(|e| e.event_id == event).map(|e| e.reactions.into_iter().map(|r| (r.key, r.senders.len(), r.own)).collect()).unwrap_or_default()
}

// spec: CHAT-537
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_send_alice_reacts_and_unreacts_and_bob_sees_the_count_change() {
    use crate::model::ChatCommand;
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-react");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let theirs = tool_says(&tool, &["scratch-send", "--room", &group, "--text", &unique("Bob's words to react to")], "event");
    duo.until("Bob's message in Alice's timeline", |a, _| a.events(&id).iter().any(|e| e.event_id == theirs));
    let react = |duo: &mut Duo, key: &str| duo.signed.chat(&duo.alice.id.clone(), ChatCommand::React { timeline: id.clone(), item: theirs.clone(), key: key.into() });
    // a click adds the reaction: Alice's chip is her own at once (the SDK's local echo), Bob sees one
    react(&mut duo, "👍");
    duo.until("the reaction in both timelines", |a, b| reactions_of(a.events(&id), &theirs) == [("👍".to_string(), 1, true)] && reactions_of(b.events(&id), &theirs) == [("👍".to_string(), 1, false)]);
    // a second key is a second chip; the same click again takes the first back (with the chip's own key string)
    react(&mut duo, "🎉");
    duo.until("two chips", |_, b| reactions_of(b.events(&id), &theirs).len() == 2);
    react(&mut duo, "👍");
    duo.until("the first reaction taken back, for Bob too", |a, b| reactions_of(a.events(&id), &theirs) == [("🎉".to_string(), 1, true)] && reactions_of(b.events(&id), &theirs) == [("🎉".to_string(), 1, false)]);
    react(&mut duo, "🎉");
    duo.until("no reaction left", |a, b| reactions_of(a.events(&id), &theirs).is_empty() && reactions_of(b.events(&id), &theirs).is_empty());
    // a message that is not there: the failure is told in words
    let errors = duo.wa.errors.len();
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::React { timeline: id.clone(), item: "$not-an-event-of-this-room:example.org".into(), key: "👍".into() });
    duo.until("the failure in words", |a, _| a.errors.len() > errors);
    assert!(duo.wa.errors.last().unwrap().contains("The reaction could not be sent"), "{:?}", duo.wa.errors);
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// ---- the next start (#1599): only what the host was handed to keep comes back ---------------------------------------

/// The host's keyring of these tests: the newest session it was handed for each account, and nothing else.
type Keyring = Arc<Mutex<std::collections::HashMap<String, super::sessions::Session>>>;

/// The sessions of one run of the helper: it holds what the keyring has (as `account/open` brings it) and keeps what it is told to.
fn run_of(keyring: &Keyring) -> Arc<Handover> {
    let kept = keyring.clone();
    let sessions = Arc::new(Handover::new(Box::new(move |account, _, session| {
        kept.lock().unwrap_or_else(|e| e.into_inner()).insert(account.to_string(), session.clone());
        super::sessions::kept()
    })));
    for (account, session) in keyring.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        sessions.put(account, session.clone());
    }
    sessions
}

/// A sign-in of alice and an encrypted message of hers, in a run that hands its session to `keyring`.
fn signed_in_with_a_message(stack: &Stack, dir: &TestDir, keyring: &Keyring, room: &str) -> (Signed, Before) {
    let mut signed = Signed { window: window_on(dir, run_of(keyring)), accounts: Vec::new(), saved: Arc::new(Mutex::new(Vec::new())) };
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    signed.watch(&mut w, "the room", |w| w.syncing() && w.rooms.get(room).is_some());
    assert_eq!(w.rooms.get(room).map(|r| r.encryption), Some(crate::model::Encryption::Encrypted));
    let id = crate::model::TimelineId::room(room);
    signed.chat(&alice.id, crate::model::ChatCommand::OpenRoom { room: room.to_string() });
    signed.watch(&mut w, "the timeline", |w| w.timelines.get(&id).is_some_and(|t| t.loaded));
    let text = unique("kept for the next start");
    let message = crate::model::Outgoing { body: text.clone(), html: None };
    signed.chat(&alice.id, crate::model::ChatCommand::Send { room: room.to_string(), message });
    signed.watch(&mut w, "the message", |w| w.events(&id).iter().any(|e| says(e, &text) && e.event_id.starts_with('$')));
    let trust = w.info.as_ref().map(|i| i.trust);
    (signed, Before { alice, room: room.to_string(), text, trust })
}

/// What the first run left behind.
struct Before {
    alice: AccountInfo,
    room: String,
    text: String,
    trust: Option<crate::model::TrustState>,
}

fn says(event: &crate::model::EventItem, text: &str) -> bool {
    matches!(&event.content, crate::model::Content::Message(m) if m.body == text)
}

/// The next start of the program, with only the keyring and the folder: the same device, not asked to sign in or to verify again, and the message of before
/// is readable.
fn the_next_start_has_it_all(stack: &Stack, dir: &TestDir, signed: &mut Signed, keyring: &Keyring, before: &Before) {
    let Before { alice, room, text, trust } = before;
    let (room, trust) = (room.as_str(), *trust);
    let opened = stack.opened();
    signed.window = window_on(dir, run_of(keyring));
    signed.window.handle.send(Command::Restore);
    let restored = signed.window.until(|e| match e {
        Event::SignedIn { account, restored: true } => Some(account),
        Event::RestoreFailed { message, .. } => panic!("{message}"),
        _ => None,
    });
    assert_eq!(restored.device_id, alice.device_id, "the same device");
    signed.window.handle.send(Command::WhoAmI { account: alice.id.clone() });
    signed.window.until(|e| match e {
        Event::WhoAmI { device_id, .. } => {
            assert_eq!(device_id, alice.device_id, "the server knows it as the same device");
            Some(())
        }
        Event::Failed { message, .. } => panic!("{message}"),
        _ => None,
    });
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    signed.watch(&mut w, "the connection", |w| w.syncing() && w.rooms.get(room).is_some());
    let id = crate::model::TimelineId::room(room);
    signed.chat(&alice.id, crate::model::ChatCommand::OpenRoom { room: room.to_string() });
    signed.watch(&mut w, "the message of before, decrypted", |w| w.events(&id).iter().any(|e| says(e, text)));
    assert_eq!(w.info.as_ref().map(|i| i.trust), trust, "no new verification: the device's trust is what it was");
    assert_eq!(stack.opened(), opened, "the browser was not opened again");
}

// spec: EXT-171, CHAT-230
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_ext_171_the_next_start_from_what_the_host_kept_is_the_same_device_and_reads_the_encrypted_message() {
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-next-start");
    let (room, keyring) = (scratch_room(&tool), Keyring::default());
    let (mut signed, before) = signed_in_with_a_message(&stack, &dir, &keyring, &room);
    the_next_start_has_it_all(&stack, &dir, &mut signed, &keyring, &before);
    signed.sign_out(&before.alice.id);
}

// spec: EXT-171, CHAT-223
#[test]
#[ignore = "needs the Matrix test stack on the homelab (crates/shale-addon-matrix/src/env_tests.rs)"]
fn matrix_env_ext_171_a_start_after_a_renewed_token_is_still_the_same_device() {
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-renewed-start");
    let (room, keyring) = (scratch_room(&tool), Keyring::default());
    let layout = root_of(&dir);
    let (mut signed, first) = signed_in_with_a_message(&stack, &dir, &keyring, &room);
    let alice = first.alice.clone();
    // the first run ends; the next one renews its token, as the client does by itself when it is near its end
    signed.window = window_on(&dir, run_of(&keyring));
    let token = |keyring: &Keyring| keyring.lock().unwrap().get(&alice.id).map(|s| s.tokens.access_token.clone());
    let before = token(&keyring);
    let (events, _seen) = std::sync::mpsc::channel();
    let services = Services { sessions: run_of(&keyring), browser: LiveBrowser::new(), net: Network::open(dir.path().to_path_buf()), records: crate::testkit::records(dir.path()) };
    let hub = Hub::new(layout.clone(), Out { events, notify: Arc::new(|| {}) }, services, SIGN_IN, true);
    let rt = runtime();
    rt.block_on(async {
        let record = layout.find(&alice.id).unwrap().unwrap();
        hub.client_of(&record).await.unwrap().refresh_access_token().await.unwrap();
        for _ in 0..500 {
            if token(&keyring) != before {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    });
    assert_ne!(token(&keyring), before, "the renewed token reached the keyring");
    drop(hub);
    drop(rt);
    the_next_start_has_it_all(&stack, &dir, &mut signed, &keyring, &first);
    signed.sign_out(&alice.id);
}
