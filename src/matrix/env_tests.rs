//! The `matrix_env` suite (CHAT-240, DEV-005, ADR-0045): the sign-in against the real servers of the Matrix test
//! stack on the homelab, which is not a podman stack of `tests/` but one persistent stack on the LAN: Synapse
//! (`matrix-test.home.rabalyn.de`), its account service MAS (`auth-test.home.rabalyn.de`) and the identity provider
//! Keycloak (`sso-test.home.rabalyn.de`, realm `shale-test`, the users alice, bob and carol). The tests are ignored
//! unless asked for:
//!
//! ```text
//! . ~/.config/shale-test/matrix-env.env      # the servers and the test accounts (never committed, never printed)
//! cargo test --features matrix -- --ignored matrix_env --test-threads=1
//! .forgejo/scripts/env-tests.sh run          # with SHALE_ENV_TESTS_SUITES=matrix_env: the way the CI runs it
//! ```
//!
//! The variables are `SHALE_MATRIX_TEST_HOMESERVER`, `_SERVER_NAME`, `_ALICE_USER`, `_ALICE_PASSWORD` and the same
//! for BOB. Without them (or without `curl`) a test says "SKIPPED" and ends: the suite is for the owner's network.
//!
//! No person clicks here: the headless "browser" of `browser_tests.rs` does what a person does in the browser,
//! through the real pages of MAS and Keycloak. The system keyring of these tests is the pretend one in memory
//! (`secrets`, as in every test), so they run on a machine without a Secret Service too.
//!
//! **Every test signs out the device it made**, also when it fails (`Signed`'s drop): the devices must not pile up on
//! the shared stack. The seeding devices SEEDALICE, SEEDBOB and SEEDCAROL are never touched: the tests never name a
//! device, they only end the ones their own sign-in created.

use super::accounts::{self, Method};
use super::browser_tests::HeadlessBrowser;
use super::hub::{Hub, Out};
use super::signin_tests::{root_of, Window};
use super::*;
use crate::chat::ChatUpdate;
use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::authentication::oauth::{ClientId, OAuthSession, UserSession};
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::{AuthSession, SessionMeta};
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

/// The stack of this run with the pretend browser installed, or None (and a message) where the suite cannot run.
struct Stack {
    env: Env,
    /// Whom the next page of the account service signs in, and whether anybody does.
    person: Arc<Mutex<(String, String)>>,
    approves: Arc<AtomicBool>,
    opened: Arc<AtomicUsize>,
    addresses: Arc<Mutex<Vec<String>>>,
    problems: std::sync::mpsc::Receiver<String>,
    _browser: crate::opener::BrowserGuard,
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
        let person = Arc::new(Mutex::new(alice.clone()));
        let (approves, opened, addresses) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())));
        let (problem, problems) = std::sync::mpsc::channel();
        let (who, yes, count, seen) = (person.clone(), approves.clone(), opened.clone(), addresses.clone());
        let browser = crate::opener::install_test_browser(Box::new(move |url| {
            count.fetch_add(1, Ordering::SeqCst);
            seen.lock().unwrap().push(url.to_string());
            if !yes.load(Ordering::SeqCst) {
                return;
            }
            let ((user, password), url, problem) = (who.lock().unwrap().clone(), url.to_string(), problem.clone());
            // the listener is on the Matrix thread, which is in here: the page work must not wait for it
            std::thread::spawn(move || {
                if let Err(message) = HeadlessBrowser::new(&user, &password).visit(&url) {
                    let _ = problem.send(message);
                }
            });
        }));
        Some(Stack { env: Env { server_name, homeserver, alice, bob }, person, approves, opened, addresses, problems, _browser: browser })
    }

    fn as_user(&self, user: &(String, String)) {
        *self.person.lock().unwrap() = user.clone();
    }

    /// Sign `user` in (their ID is the target unless `target` says otherwise) and wait for the end. Panics with the
    /// reason when it fails, and with the headless browser's own message when that failed first.
    fn sign_in(&self, signed: &mut Signed, user: &(String, String), target: Option<&str>, legacy: bool) -> AccountInfo {
        self.as_user(user);
        let target = target.map(str::to_string).unwrap_or_else(|| self.env.user_id(user));
        signed.window.handle.send(Command::SignIn { target, legacy });
        let deadline = Instant::now() + SIGN_IN;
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
        panic!("the sign-in did not end in {SIGN_IN:?}; events: {:?}", signed.window.seen);
    }
}

/// A window with the accounts that were signed in through it: dropping it signs them out on the server (a failed test too).
struct Signed {
    window: Window,
    accounts: Vec<String>,
}

impl Signed {
    fn open(dir: &TestDir) -> Signed {
        Signed { window: Window::open_with(dir, SIGN_IN), accounts: Vec::new() }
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
            let _ = self.window.handle.recv_timeout(Duration::from_secs(60));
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

/// The tokens of a signed-in account as a session of the bare SDK, the way the account signed in.
fn session_of(layout: &accounts::Layout, id: &str) -> AuthSession {
    let record = layout.find(id).unwrap().unwrap();
    let tokens = accounts::load_tokens(&record.id).unwrap();
    let meta = SessionMeta { user_id: matrix_sdk::ruma::UserId::parse(&record.user_id).unwrap(), device_id: record.device_id.as_str().into() };
    match record.method {
        Method::OAuth => AuthSession::OAuth(Box::new(OAuthSession { client_id: ClientId::new(record.client_id.clone().unwrap()), user: UserSession { meta, tokens } })),
        Method::Sso => AuthSession::Matrix(MatrixSession { meta, tokens }),
    }
}

/// The client IDs in `clients.json`, one per account service.
fn cached_client_ids(layout: &accounts::Layout) -> Vec<String> {
    let text = std::fs::read_to_string(layout.root().join("clients.json")).unwrap_or_default();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    value["clients"].as_object().map(|m| m.values().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default()
}

/// What the account has on disk and in the keyring after a sign-out: nothing.
fn assert_gone(layout: &accounts::Layout, id: &str) {
    assert!(accounts::load_tokens(id).is_err() && accounts::load_store_key(id).is_err(), "the keyring entries of the account are gone");
    assert!(!layout.store_dir(id).exists(), "the store folder is gone");
    assert_eq!(layout.find(id).unwrap(), None, "the account is off the list");
}

// spec: CHAT-210, CHAT-212, CHAT-222, CHAT-230, CHAT-005
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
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
    let address = stack.addresses.lock().unwrap()[0].clone();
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
    let tokens = accounts::load_tokens(&account.id).unwrap();
    assert!(!tokens.access_token.is_empty() && tokens.refresh_token.is_some(), "an access token and a refresh token");
    let key = accounts::load_store_key(&account.id).unwrap();
    let listed = std::fs::read_to_string(layout.root().join("accounts.json")).unwrap() + std::fs::read_to_string(layout.root().join("clients.json")).unwrap().as_str();
    assert!(!listed.contains(&tokens.access_token) && !listed.contains(key.expose()), "no secret in a file");
    for event in &signed.window.seen {
        assert!(!event.contains(&tokens.access_token) && !event.contains(key.expose()), "no secret in an event");
    }
    // the server knows who this is
    signed.window.handle.send(Command::WhoAmI { account: account.user_id.clone() });
    assert_eq!(signed.window.next(), Event::WhoAmI { account: account.id.clone(), user_id: account.user_id.clone(), device_id: account.device_id.clone() });
    // the client ID was kept for the account service
    assert_eq!(cached_client_ids(&layout), vec![client_id.clone()], "the client ID of the account service is cached, once");

    // after a sign-out the device is gone, and a second sign-in does not register Shale again
    signed.sign_out(&account.id);
    assert_gone(&layout, &account.id);
    assert_eq!(cached_client_ids(&layout), vec![client_id.clone()], "the client ID outlives the account");
    let again = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    assert_ne!(again.device_id, account.device_id, "a new device");
    assert!(signed.window.seen.iter().filter(|e| e.contains("ClientRegistered { reused: true }")).count() == 1, "the second sign-in reused the client ID: {:?}", signed.window.seen);
    assert_eq!(layout.find(&again.id).unwrap().unwrap().client_id.as_deref(), Some(client_id.as_str()));
    signed.sign_out(&again.id);
}

// spec: CHAT-224, CHAT-230
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_two_accounts_come_back_after_a_restart_without_the_browser() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-restore");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    let bob = stack.sign_in(&mut signed, &stack.env.bob, None, false);
    assert_ne!(alice.id, bob.id);
    assert_eq!(stack.opened.load(Ordering::SeqCst), 2);

    // a new run of the program: the thread ends and a new one starts on the same folder
    signed.window = Window::open_with(&dir, SIGN_IN);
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
    assert_eq!(stack.opened.load(Ordering::SeqCst), 2, "the browser was not opened again");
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_a_refreshed_token_is_saved_and_the_saved_session_works() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-refresh");
    let layout = root_of(&dir);
    let (events, seen) = std::sync::mpsc::channel();
    let hub = Hub::new(layout.clone(), Out { events, notify: Arc::new(|| {}) }, SIGN_IN);
    let rt = runtime();
    // the sign-in runs on this thread: the headless browser works on threads of its own
    let target = stack.env.user_id(&stack.env.alice);
    stack.as_user(&stack.env.alice);
    let signed_in = rt.block_on(async {
        hub.sign_in(&target, false).await;
        seen.try_iter().find_map(|e| match e {
            Event::SignedIn { account, .. } => Some(account),
            Event::Failed { message, .. } => panic!("the sign-in failed: {message} (the browser: {:?})", stack.problems.try_recv()),
            _ => None,
        })
    });
    let account = signed_in.expect("signed in");
    let before = accounts::load_tokens(&account.id).unwrap();
    let outcome = rt.block_on(async {
        let record = layout.find(&account.id).unwrap().unwrap();
        let client = hub.client_of(&record).await.unwrap();
        client.refresh_access_token().await.map_err(|e| e.to_string())?;
        // the watcher of the hub writes the new tokens; give it its turn
        for _ in 0..500 {
            if accounts::load_tokens(&account.id).unwrap() != before {
                return Ok(());
            }
            tokio::task::yield_now().await;
            std::thread::sleep(Duration::from_millis(20));
        }
        Err("the refreshed tokens were not saved".to_string())
    });
    let after = accounts::load_tokens(&account.id).unwrap();
    let verdict = outcome.and_then(|()| {
        assert_ne!(after.access_token, before.access_token, "a new access token");
        assert_ne!(after.refresh_token, before.refresh_token, "the refresh token is rotated: the old one is dead");
        // a run that starts from the saved tokens alone (a new hub, nothing in memory) is signed in
        let (events, _seen) = std::sync::mpsc::channel();
        let next_run = Hub::new(layout.clone(), Out { events, notify: Arc::new(|| {}) }, SIGN_IN);
        let record = layout.find(&account.id).unwrap().unwrap();
        rt.block_on(next_run.whoami(&record)).map(|(user_id, _)| assert_eq!(user_id, account.user_id))
    });
    // end the device whatever came out
    let record = layout.find(&account.id).unwrap().unwrap();
    let ended = rt.block_on(hub.sign_out(&record));
    verdict.unwrap();
    ended.unwrap();
    assert_gone(&layout, &account.id);
}

// spec: CHAT-213
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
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
    let address = stack.addresses.lock().unwrap()[0].clone();
    assert!(address.contains("/login/sso/redirect?") && address.starts_with("https://"), "{address}");
    assert!(address.contains("redirectUrl=http%3A%2F%2F127.0.0.1%3A"), "the answer goes to this computer: {address}");
    let record = layout.find(&account.id).unwrap().unwrap();
    assert_eq!((record.method, record.client_id.as_deref()), (Method::Sso, None));
    signed.window.handle.send(Command::WhoAmI { account: account.id.clone() });
    assert_eq!(signed.window.next(), Event::WhoAmI { account: account.id.clone(), user_id: account.user_id.clone(), device_id: account.device_id.clone() });
    // the server ends this one's device, and the token is dead
    let session = session_of(&layout, &account.id);
    assert!(token_works(&stack.env.homeserver, session.clone()).unwrap());
    signed.sign_out(&account.id);
    assert_gone(&layout, &account.id);
    assert!(!token_works(&stack.env.homeserver, session).unwrap(), "the server no longer accepts the token");
}

// spec: CHAT-226
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_sign_out_revokes_the_session_on_the_server() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-signout");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    let account = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    let session = session_of(&layout, &account.id);
    assert!(token_works(&stack.env.homeserver, session.clone()).unwrap(), "the token works before the sign-out");
    signed.sign_out(&account.id);
    assert_gone(&layout, &account.id);
    assert!(!token_works(&stack.env.homeserver, session).unwrap(), "the server rejects the token after the sign-out");
    signed.window.handle.send(Command::ListAccounts);
    assert_eq!(signed.window.next(), Event::Accounts(vec![]));
}

// spec: CHAT-227
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_forgetting_locally_leaves_the_session_on_the_server() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-forget");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    let account = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    let session = session_of(&layout, &account.id);
    signed.window.handle.send(Command::ForgetLocally { account: account.id.clone() });
    signed.window.until(|e| matches!(e, Event::Forgotten { .. }).then_some(()));
    signed.accounts.clear();
    assert_gone(&layout, &account.id);
    // the server was not asked: the token still works; this test ends the device itself with the saved token
    let works = token_works(&stack.env.homeserver, session.clone());
    let ended = runtime().block_on(async {
        let client = matrix_sdk::Client::builder().homeserver_url(&stack.env.homeserver).build().await.map_err(|e| e.to_string())?;
        client.restore_session(session.clone()).await.map_err(|e| e.to_string())?;
        client.logout().await.map_err(|e| e.to_string())
    });
    assert!(works.unwrap(), "the session lives on at the server");
    ended.unwrap();
    assert!(!token_works(&stack.env.homeserver, session).unwrap());
}

// spec: CHAT-215
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_a_cancelled_sign_in_leaves_no_device_and_no_files() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-cancel");
    let mut signed = Signed::open(&dir);
    stack.approves.store(false, Ordering::SeqCst);
    signed.window.handle.send(Command::SignIn { target: stack.env.user_id(&stack.env.alice), legacy: false });
    signed.window.until(|e| match e {
        Event::SignInProgress { step: SignInStep::WaitingForBrowser { .. } } => Some(()),
        Event::Failed { message, .. } => panic!("{message}"),
        _ => None,
    });
    signed.window.handle.send(Command::CancelSignIn);
    let message = signed.window.until(|e| if let Event::Failed { message, .. } = e { Some(message) } else { None });
    assert!(message.contains("cancelled"), "{message}");
    stack.approves.store(true, Ordering::SeqCst);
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

/// What the chat of an account delivered so far, kept the way the window keeps it.
#[derive(Default)]
struct Watch {
    info: Option<crate::chat::AccountInfo>,
    rooms: crate::chat::rooms::RoomList,
    timelines: std::collections::HashMap<crate::chat::TimelineId, crate::chat::timeline::TimelineState>,
    media: std::collections::HashMap<crate::chat::MediaKey, Result<Vec<u8>, String>>,
    errors: Vec<String>,
}

impl Watch {
    fn take(&mut self, update: ChatUpdate) {
        match update {
            ChatUpdate::Account(i) => self.info = Some(i),
            ChatUpdate::Rooms(d) => self.rooms.apply(d),
            ChatUpdate::Timeline { id, diffs } => self.timelines.entry(id).or_default().apply(diffs),
            ChatUpdate::Pagination { id, state } => self.timelines.entry(id).or_default().pagination = state,
            ChatUpdate::Media { key, result } | ChatUpdate::ArchiveFile { key, result } => {
                self.media.insert(key, result);
            }
            ChatUpdate::Error(e) => self.errors.push(e),
        }
    }

    fn syncing(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.sync == crate::chat::SyncState::Syncing)
    }

    /// The events of a timeline, without the dividers.
    fn events(&self, id: &crate::chat::TimelineId) -> Vec<crate::chat::EventItem> {
        self.timelines.get(id).map(|t| t.items.iter().filter_map(|i| if let crate::chat::TimelineItem::Event(e) = i { Some((**e).clone()) } else { None }).collect()).unwrap_or_default()
    }
}

impl Signed {
    /// Take in the chat's updates until `done` says so (panics after two minutes, with what the chat said).
    fn watch(&mut self, w: &mut Watch, what: &str, mut done: impl FnMut(&Watch) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !done(w) {
            assert!(Instant::now() < deadline, "waited two minutes for {what}; errors: {:?}; info: {:?}", w.errors, w.info);
            match self.window.handle.recv_timeout(Duration::from_millis(250)) {
                Some(Event::Chat { update, .. }) => w.take(*update),
                Some(Event::Failed { message, .. }) => panic!("a command failed: {message}"),
                _ => {}
            }
        }
    }

    fn chat(&self, account: &str, command: crate::chat::ChatCommand) {
        self.window.handle.send(Command::Chat { account: account.to_string(), command });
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

// spec: CHAT-150
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_chat_bob_syncs_the_seeded_rooms_and_the_space_with_its_two_children() {
    use crate::chat::RoomKind;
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
    assert_eq!((g.name.as_str(), g.kind, g.encrypted), ("Seed: Group", RoomKind::Room, true));
    assert_eq!(g.topic, seed["rooms"]["group"]["topic"].as_str().unwrap());
    // the seeded direct chat is in the list, encrypted, and named after the other person; whether it is a *direct* message
    // is up to the account data `m.direct` (the SDK, like every client, takes it from there), which the seeder does not
    // set for either account, so it is a room here (the mapping of a direct room is a unit test: `chat_map.rs`)
    let d = r(&dm);
    assert!(d.encrypted && d.kind == RoomKind::Room && d.name.eq_ignore_ascii_case("alice"), "the seeded direct chat: {d:?}");
    let s = r(&space);
    assert_eq!((s.name.as_str(), s.kind), ("Seed: Space", RoomKind::Space));
    let mut kids = s.children.clone();
    kids.sort();
    let mut want = vec![child1.clone(), child2.clone()];
    want.sort();
    assert_eq!(kids, want, "the space has its two children");
    assert_eq!((r(&child1).name.as_str(), r(&child2).name.as_str()), ("Seed: Space child 1", "Seed: Space child 2"));
    // the tree of the sidebar: the space with its children, the direct messages, the rooms that are in no space
    let tree = w.rooms.tree("");
    let shape: Vec<(String, usize)> = tree.iter().map(|g| (g.title.clone(), g.rooms.len())).collect();
    assert!(shape.contains(&("Seed: Space".to_string(), 2)), "{shape:?}");
    assert!(tree.iter().any(|g| g.title == "Rooms" && g.rooms.contains(&group) && g.rooms.contains(&dm)), "{shape:?}");
    assert!(w.rooms.get(&seed_room(&seed, "backup_only")).is_none(), "bob is not in alice's backup-only room");
    // a new device of bob's is not verified
    assert_eq!(w.info.as_ref().map(|i| i.trust), Some(crate::chat::TrustState::Unverified));
    signed.sign_out(&bob.id);
}

// spec: CHAT-150, CHAT-011, CHAT-154
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_chat_bob_opens_the_old_history_and_is_told_why_it_cannot_be_read() {
    use crate::chat::{ChatCommand, Content, Pagination, TimelineId, UtdReason};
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
    let events = w.events(&id);
    // this device did not exist when the seeder wrote: every message is one it has no key for, and the reason is the right one
    let unreadable: Vec<&Content> = events.iter().map(|e| &e.content).filter(|c| matches!(c, Content::Undecryptable(_))).collect();
    // the top level of the room: plain, formatted, reply, to-edit, thread root, image, PDF and large file (the edit and
    // the thread's replies are not items of their own there)
    assert!(unreadable.len() >= 8, "the seeded messages cannot be read by a new device: {events:#?}");
    assert!(unreadable.iter().all(|c| matches!(c, Content::Undecryptable(UtdReason::Historical))), "sent before this device was added: {unreadable:?}");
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
    // days are divided, and the items are in the order they were sent
    assert!(w.timelines[&id].items.iter().any(|i| matches!(i, crate::chat::TimelineItem::DayDivider(_))));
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
        assert!(w.events(&tid).iter().any(|e| matches!(e.content, Content::Undecryptable(UtdReason::Historical))), "{key}: {:?}", w.events(&tid));
    }
    // closing a timeline stops its updates
    signed.chat(&bob.id, ChatCommand::CloseTimeline(id));
    signed.sign_out(&bob.id);
}

// spec: CHAT-107, CHAT-150, CHAT-155
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_chat_a_file_that_is_not_on_the_server_is_an_error_in_words() {
    use crate::chat::{ChatCommand, MediaKey};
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
