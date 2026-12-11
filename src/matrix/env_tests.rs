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
    let hub = Hub::new(layout.clone(), Out { events, notify: Arc::new(|| {}) }, SIGN_IN, true);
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
        let next_run = Hub::new(layout.clone(), Out { events, notify: Arc::new(|| {}) }, SIGN_IN, true);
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
    verifies: Vec<crate::chat::trust::Verify>,
    recovers: Vec<crate::chat::trust::Recover>,
    devices: Vec<crate::chat::trust::DeviceRow>,
    /// what the archive was told by the sync (CHAT-438): the events an edit or a deletion is about, the rooms that got
    /// keys, and the answers to its requests
    touched: Vec<(String, String)>,
    keys: Vec<String>,
    answers: Vec<(Vec<crate::chat::EventItem>, Vec<String>)>,
}

impl Watch {
    fn take(&mut self, update: ChatUpdate) {
        match update {
            ChatUpdate::ArchiveTouched { room, events } => self.touched.extend(events.into_iter().map(|e| (room.clone(), e))),
            ChatUpdate::KeysArrived { rooms } => self.keys.extend(rooms),
            ChatUpdate::ArchiveEvents { events, failed, .. } => self.answers.push((events, failed)),
            ChatUpdate::Account(i) => self.info = Some(i),
            ChatUpdate::Rooms(d) => self.rooms.apply(d),
            ChatUpdate::Timeline { id, diffs } => self.timelines.entry(id).or_default().apply(diffs),
            ChatUpdate::Pagination { id, state } => self.timelines.entry(id).or_default().pagination = state,
            ChatUpdate::Media { key, result } | ChatUpdate::ArchiveFile { key, result } => {
                self.media.insert(key, result);
            }
            ChatUpdate::Trust(t) => match t {
                crate::chat::trust::TrustUpdate::Verify(v) => self.verifies.push(v),
                crate::chat::trust::TrustUpdate::Recover(r) => self.recovers.push(r),
                crate::chat::trust::TrustUpdate::Devices(d) => self.devices = d,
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

// spec: SEC-065, SEC-066
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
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
    assert_eq!((g.name.as_str(), g.kind, g.encryption == crate::chat::Encryption::Encrypted), ("Seed: Group", RoomKind::Room, true));
    assert_eq!(g.topic, seed["rooms"]["group"]["topic"].as_str().unwrap());
    // the seeded direct chat is in the list, encrypted, named after the other person, and a direct message (the
    // seeder marks it in `m.direct` of both accounts, CHAT-321)
    let d = r(&dm);
    assert!(d.encryption == crate::chat::Encryption::Encrypted && d.kind == RoomKind::Direct && d.name.eq_ignore_ascii_case("alice"), "the seeded direct chat: {d:?}");
    let s = r(&space);
    assert_eq!((s.name.as_str(), s.kind), ("Seed: Space", RoomKind::Space));
    let mut kids = s.children.clone();
    kids.sort();
    let mut want = vec![child1.clone(), child2.clone()];
    want.sort();
    assert_eq!(kids, want, "the space has its two children");
    assert_eq!((r(&child1).name.as_str(), r(&child2).name.as_str()), ("Seed: Space child 1", "Seed: Space child 2"));
    // the tree of the sidebar (CHAT-541): a room is shown once, in "Unread" when it is no space, not muted and has a badge
    // (what the seed leaves unread is not assumed), else in "Favourites" when marked, else where it belongs: the space
    // with the children that are in neither of those, the direct messages, the rooms that are in no space
    let tree = w.rooms.tree("");
    let shape: Vec<(String, usize)> = tree.iter().map(|g| (g.title.clone(), g.rooms.len())).collect();
    let in_unread = |id: &str| {
        let room = r(id);
        room.kind != RoomKind::Space && room.notify != crate::chat::notify::NotifyMode::Mute && !crate::chat::notify::badge(&room).is_empty()
    };
    let in_favourites = |id: &str| !in_unread(id) && r(id).favourite;
    let group_of = |id: &str, home: &str| {
        if in_unread(id) {
            "Unread".to_string()
        } else if in_favourites(id) {
            "Favourites".to_string()
        } else {
            home.to_string()
        }
    };
    for (id, home) in [(&dm, "Direct messages"), (&group, "Rooms")] {
        let want = group_of(id, home);
        let holders: Vec<&str> = tree.iter().filter(|t| t.rooms.contains(id)).map(|t| t.title.as_str()).collect();
        assert_eq!(holders, vec![want.as_str()], "the room is shown once, in its group: {shape:?}");
    }
    let space_group = tree.iter().find(|t| t.title == "Seed: Space").unwrap_or_else(|| panic!("the space has its group: {shape:?}"));
    let mut shown = space_group.rooms.clone();
    shown.sort();
    let mut expected: Vec<String> = [&child1, &child2].into_iter().filter(|c| group_of(c, "Seed: Space") == "Seed: Space").cloned().collect();
    expected.sort();
    assert_eq!(shown, expected, "the space holds the children that are in neither Unread nor Favourites: {shape:?}");
    assert!(w.rooms.get(&seed_room(&seed, "backup_only")).is_none(), "bob is not in alice's backup-only room");
    // a new device of bob's is not verified
    assert_eq!(w.info.as_ref().map(|i| i.trust), Some(crate::chat::TrustState::Unverified));
    signed.sign_out(&bob.id);
}

// spec: CHAT-170, CHAT-171, CHAT-175
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_chat_alice_reads_the_notification_modes_of_the_seeded_rooms() {
    use crate::chat::notify::{badge, NotifyMode};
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
    // a muted room counts nothing, whatever the device found unread in it, and adds nothing to its group or the account
    assert!(badge(&m).is_empty(), "{m:?}");
    let tree = w.rooms.tree("");
    let rooms_group = tree.iter().find(|t| t.rooms.contains(&muted)).expect("the muted room is in a group");
    let others = rooms_group.rooms.iter().filter(|id| **id != muted).fold(crate::chat::notify::Badge::default(), |b, id| b.add(badge(&r(id))));
    assert_eq!(rooms_group.badge, others, "the group counts the rooms that are not muted");
    // mentions only: nothing but the mentions count (this device is new and cannot read the seeded messages, so it cannot
    // find the mention in them either: the highlight of a readable mention is the unit tests' `notify.rs`)
    let b = badge(&n);
    assert_eq!((b.count, b.mentions), (n.mentions, n.mentions), "{n:?}");
    assert!(n.mentions <= 1, "{n:?}");
    assert!(w.errors.is_empty(), "{:?}", w.errors);
    signed.sign_out(&alice.id);
}

// spec: CHAT-530, CHAT-170, CHAT-174
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_alice_mutes_and_unmutes_a_room_and_the_push_rule_and_the_room_list_follow() {
    use crate::chat::notify::NotifyMode;
    use crate::chat::ChatCommand;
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_alice_marks_a_room_as_a_favourite_and_unmarks_it_and_the_account_data_and_the_room_list_follow() {
    use crate::chat::ChatCommand;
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
    let session = session_of(&layout, &alice.id);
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
        assert!(w.events(&tid).iter().any(|e| matches!(e.content, Content::Undecryptable(UtdReason::NoBackup))), "{key}: {:?}", w.events(&tid));
    }
    // closing a timeline stops its updates
    signed.chat(&bob.id, ChatCommand::CloseTimeline(id));
    signed.sign_out(&bob.id);
}

// spec: CHAT-163, CHAT-154
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_chat_alice_sees_a_day_divider_before_every_day_of_the_group_room_and_its_thread() {
    use crate::chat::{ChatCommand, Pagination, TimelineId, TimelineItem};
    use crate::time as t;
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let dir = TestDir::new("matrix-env-chat-days");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    let group = seed_room(&seed, "group");
    signed.watch(&mut w, "the group room", |w| w.rooms.get(&group).is_some());
    let id = TimelineId::room(&group);
    signed.chat(&alice.id, ChatCommand::OpenRoom { room: group.clone() });
    signed.watch(&mut w, "the first items of the room", |w| w.timelines.get(&id).is_some_and(|t| t.loaded));
    for _ in 0..40 {
        if w.timelines[&id].pagination == Pagination::Done {
            break;
        }
        w.timelines.get_mut(&id).unwrap().pagination = Pagination::Loading;
        signed.chat(&alice.id, ChatCommand::Paginate(id.clone()));
        signed.watch(&mut w, "a page of older items", |w| w.timelines[&id].pagination != Pagination::Loading);
    }
    assert_eq!(w.timelines[&id].pagination, Pagination::Done, "the start of the room was reached; errors: {:?}", w.errors);
    // the days of the items as they are in the window: a divider comes before the first event of every local day, and says that day
    let days_ok = |items: &[TimelineItem]| {
        let mut shown: Option<i64> = None;
        let mut events = 0;
        for item in items {
            match item {
                TimelineItem::DayDivider(ts) => shown = Some(t::utc_to_local(*ts).0),
                TimelineItem::Event(e) => {
                    events += 1;
                    if shown != Some(t::utc_to_local(e.ts).0) {
                        return Err(format!("the event {} of day {} has the divider {shown:?}", e.event_id, t::utc_to_local(e.ts).0));
                    }
                }
            }
        }
        if events == 0 {
            Err("no event".to_string())
        } else {
            Ok(())
        }
    };
    let items = &w.timelines[&id].items;
    assert!(matches!(items.first(), Some(TimelineItem::DayDivider(_))), "the room starts with a divider: {items:#?}");
    days_ok(items).unwrap();

    // a thread has its dividers too
    let root = seed["rooms"]["group"]["events"]["thread-root"]["event_id"].as_str().unwrap().to_string();
    let tid = TimelineId::thread(&group, &root);
    signed.chat(&alice.id, ChatCommand::OpenThread { room: group.clone(), root });
    signed.watch(&mut w, "the first items of the thread", |w| w.timelines.get(&tid).is_some_and(|t| t.loaded && t.items.len() > 1));
    let items = &w.timelines[&tid].items;
    assert!(matches!(items.first(), Some(TimelineItem::DayDivider(_))), "the thread starts with a divider: {items:#?}");
    days_ok(items).unwrap();
    signed.sign_out(&alice.id);
}

// spec: CHAT-426, CHAT-427
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_chat_alice_clears_the_media_cache_and_keeps_her_keys_and_her_sign_in() {
    let Some(stack) = Stack::up() else { return };
    let dir = TestDir::new("matrix-env-clear-media");
    let mut signed = Signed::open(&dir);
    let layout = root_of(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    signed.watch(&mut w, "the connection", |w| w.syncing());
    // Data usage's numbers: the store is there and the media cache is a part of it
    let before = crate::matrix::usage::measure(layout.root()).unwrap();
    let store = before.iter().find(|s| s.account == alice.id).expect("the account has a store");
    assert!(store.bytes > 0 && store.bytes >= store.media_bytes, "{store:?}");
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
    let session = session_of(&layout, &alice.id);
    assert!(token_works(&stack.env.homeserver, session).unwrap(), "the session stays");
    signed.window.handle.send(Command::WhoAmI { account: alice.id.clone() });
    signed.window.until(|e| matches!(e, Event::WhoAmI { .. }).then_some(()));
    assert!(w.syncing() && w.errors.is_empty(), "{:?}", w.errors);
    signed.sign_out(&alice.id);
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

// spec: SEC-059
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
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
    let session = session_of(&layout, &alice.id);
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
        let cap = crate::limits::MAX_CHAT_MEDIA_BYTES as u64;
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
fn alice_recovery_key() -> Option<crate::chat::trust::Secret> {
    let Some(path) = var("SHALE_MATRIX_TEST_ALICE_RECOVERY_KEY_FILE") else {
        eprintln!("SKIPPED: matrix_env needs SHALE_MATRIX_TEST_ALICE_RECOVERY_KEY_FILE (source ~/.config/shale-test/matrix-seed.env): the recovery key was NOT tested");
        return None;
    };
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("the recovery key file cannot be read: {e}"));
    Some(crate::chat::trust::Secret::new(text.trim()))
}

impl Signed {
    /// Open a room's timeline and page back to its start; the events are in `w` afterwards.
    fn load_room(&mut self, w: &mut Watch, account: &str, room: &str) -> crate::chat::TimelineId {
        use crate::chat::{ChatCommand, Pagination, TimelineId};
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

    fn trust(&self, account: &str, cmd: crate::chat::trust::TrustCmd) {
        self.chat(account, crate::chat::ChatCommand::Trust(cmd));
    }
}

/// The text of every readable message of a timeline, and how many cannot be read.
fn bodies(events: &[crate::chat::EventItem]) -> (Vec<String>, usize) {
    use crate::chat::Content;
    let readable = events.iter().filter_map(|e| if let Content::Message(m) = &e.content { Some(m.body.clone()) } else { None }).collect();
    (readable, events.iter().filter(|e| matches!(e.content, Content::Undecryptable(_))).count())
}

/// What the seeder says a message of a room said.
fn said(seed: &serde_json::Value, room: &str, key: &str) -> String {
    seed["rooms"][room]["events"][key]["body"].as_str().unwrap_or_else(|| panic!("the manifest has no {room}/{key}")).to_string()
}

// spec: CHAT-300, CHAT-305, CHAT-306, CHAT-307, CHAT-308, CHAT-310, CHAT-320, CHAT-321, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_trust_a_new_device_cannot_read_the_history_until_the_recovery_key_unlocks_it() {
    use crate::chat::trust::{Recover, Secret, TrustCmd};
    use crate::chat::{ChatCommand, Content, RoomKind, TimelineId, TrustState, UtdReason};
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
    let decoded = image::load_from_memory(&png).expect("the picture decodes");
    assert_eq!((decoded.width(), decoded.height()), (64, 64));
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
    assert!(w.info.as_ref().is_some_and(|i| i.backup == crate::chat::trust::BackupStatus::On), "the backup is on: {:?}", w.info);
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
fn symbols(emoji: &[crate::chat::trust::Emoji]) -> String {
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
    assert_eq!(w.info.as_ref().map(|i| i.trust), Some(crate::chat::TrustState::Unverified));
    let seeding = seed["users"]["alice"]["device_id"].as_str().unwrap().to_string();
    Some(NewDevice { signed, alice, w, seeding, tool, _dir: dir, _stack: stack })
}

impl NewDevice {
    fn trust(&self, cmd: crate::chat::trust::TrustCmd) {
        self.signed.trust(&self.alice.id, cmd);
    }

    /// The pictures this device shows, once they are there.
    fn pictures(&mut self) -> Vec<crate::chat::trust::Emoji> {
        use crate::chat::trust::Verify;
        self.signed.watch(&mut self.w, "the pictures", |w| matches!(w.verifies.last(), Some(Verify::Emoji { .. })));
        let Some(Verify::Emoji { emoji, .. }) = self.w.verifies.last().cloned() else { unreachable!() };
        assert_eq!(emoji.len(), 7);
        assert!(emoji.iter().all(|e| !e.symbol.is_empty() && !e.name.is_empty()), "{emoji:?}");
        emoji
    }

    /// Compare the pictures with the other device's line, confirm, and see the end (Done) and the verified devices.
    fn compare_and_finish(&mut self, other: &Helper, emoji: &[crate::chat::trust::Emoji]) {
        use crate::chat::trust::{TrustCmd, Verify};
        use crate::chat::TrustState;
        let theirs = other.wait_for("EMOJI", Duration::from_secs(60));
        assert!(theirs.ends_with(&symbols(emoji)), "the pictures differ: here {:?}, there {theirs:?}", symbols(emoji));
        self.trust(TrustCmd::Confirm);
        self.signed.watch(&mut self.w, "the end of the verification", |w| w.verifies.last().is_some_and(Verify::finished));
        assert_eq!(self.w.verifies.last(), Some(&Verify::Done), "{:?}", self.w.verifies);
        other.wait_for("DONE", Duration::from_secs(60));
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_trust_a_new_device_is_verified_with_the_seeding_device_by_comparing_seven_pictures() {
    use crate::chat::trust::TrustCmd;
    // the seeding device answers in the background, starts the comparison itself, and says READY when it listens
    let Some(mut d) = new_device_of_alice("matrix-env-trust-sas") else { return };
    let responder = Helper::spawn(&d.tool, &["verify-responder", "--user", "alice", "--timeout-secs", "600", "--mode", "start"]);
    responder.wait_for("READY", Duration::from_secs(180));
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
    let crate::chat::trust::Verify::Emoji { device, .. } = d.w.verifies.last().cloned().unwrap() else { unreachable!() };
    assert!(device.contains(&seeding), "{device}");
    d.compare_and_finish(&responder, &emoji);
    let id = d.alice.id.clone();
    d.signed.sign_out(&id);
}

// #803: the other device (Element X) accepts with SAS and the QR methods and starts nothing: this device starts the comparison
// spec: CHAT-302, CHAT-312, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_trust_a_device_that_only_accepts_the_request_is_asked_to_compare_by_this_one() {
    use crate::chat::trust::TrustCmd;
    let Some(mut d) = new_device_of_alice("matrix-env-trust-accept-only") else { return };
    let responder = Helper::spawn(&d.tool, &["verify-responder", "--user", "alice", "--timeout-secs", "600", "--mode", "accept-only"]);
    responder.wait_for("READY", Duration::from_secs(180));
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_trust_a_request_of_another_device_is_accepted_and_the_comparison_started_by_this_one() {
    use crate::chat::trust::{TrustCmd, Verify};
    let Some(key) = alice_recovery_key() else { return };
    let Some(mut d) = new_device_of_alice("matrix-env-trust-incoming") else { return };
    // a device that is verified already, as a laptop is that a phone asks
    d.trust(TrustCmd::Recover(key));
    d.signed.watch(&mut d.w, "the recovery", |w| w.recovers.last() == Some(&crate::chat::trust::Recover::Done));
    let asker = Helper::spawn(&d.tool, &["verify-request", "--user", "alice", "--mode", "accept-only", "--delay-secs", "20"]);
    d.signed.watch(&mut d.w, "the request of another device", |w| matches!(w.verifies.last(), Some(Verify::Incoming { .. })));
    d.trust(TrustCmd::Accept);
    let emoji = d.pictures();
    d.compare_and_finish(&asker, &emoji);
    let id = d.alice.id.clone();
    d.signed.sign_out(&id);
}

// spec: CHAT-302, CHAT-312, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_trust_a_cancel_after_the_request_is_ready_stops_the_other_device_too() {
    use crate::chat::trust::{TrustCmd, Verify};
    let Some(mut d) = new_device_of_alice("matrix-env-trust-cancel") else { return };
    let responder = Helper::spawn(&d.tool, &["verify-responder", "--user", "alice", "--timeout-secs", "600", "--mode", "accept-only"]);
    responder.wait_for("READY", Duration::from_secs(180));
    d.trust(TrustCmd::Request { device: None });
    responder.wait_for("ready, waiting", Duration::from_secs(60));
    d.trust(TrustCmd::Cancel);
    d.signed.watch(&mut d.w, "the end of the verification", |w| w.verifies.last().is_some_and(Verify::finished));
    assert!(matches!(d.w.verifies.last(), Some(Verify::Cancelled { reason }) if reason.contains("you cancelled it")), "{:?}", d.w.verifies);
    let theirs = responder.wait_for("CANCELLED", Duration::from_secs(60));
    assert!(!theirs.is_empty());
    let id = d.alice.id.clone();
    d.signed.sign_out(&id);
}

// ---- the archive follows the server (CHAT-438…CHAT-441, #827) -------------------------------------------------------

/// The archive of an account in a vault of its own, driven the way the window drives it: what the sources tell goes into
/// `Follow`, what `Follow` asks goes to the chat, what is answered is written into the notes.
struct Archive {
    vault: crate::vault::Vault,
    entry: crate::chat::ChatAccountEntry,
    follow: crate::chat::archive::follow::Follow,
    /// how much of `Watch::touched`, `keys` and `answers` was taken in
    seen: (usize, usize, usize),
    _dir: TestDir,
}

impl Archive {
    /// The vault of a test, the consent of the account and these rooms archived by themselves.
    fn new(tag: &str, alice: &AccountInfo, rooms: &[&str]) -> Archive {
        use crate::chat::archive::{consent, AutoRoom};
        let dir = TestDir::new(tag);
        let mut entry = crate::chat::ChatAccountEntry { id: alice.id.clone(), user_id: alice.user_id.clone(), homeserver: alice.homeserver.clone(), display_name: "alice".into(), ..Default::default() };
        assert!(consent::give(&mut entry, consent::phrase(), 1_800_000_000));
        entry.auto_archive = rooms.iter().map(|r| AutoRoom { room: r.to_string(), since: 0, attachments: None }).collect();
        Archive { vault: crate::vault::Vault::open(&dir).unwrap(), entry, follow: Default::default(), seen: (0, 0, 0), _dir: dir }
    }

    /// What the timeline of a room shows, written as the automatic archive writes it.
    fn timeline(&mut self, room: &str, name: &str, events: &[crate::chat::EventItem]) {
        let room = crate::chat::archive::auto::Room { entry: &self.entry, room_id: room, room_name: name, folder: std::path::Path::new("Chat"), since: 0 };
        crate::chat::archive::auto::sync_room(&mut self.vault, &room, events).unwrap();
    }

    /// The text of the archive's notes.
    fn text(&self) -> String {
        let mut paths: Vec<&std::path::PathBuf> = self.vault.notes.keys().collect();
        paths.sort();
        paths.iter().map(|p| std::fs::read_to_string(self.vault.root.join(p)).unwrap_or_default()).collect::<Vec<_>>().join("\n=====\n")
    }

    /// How many messages the notes list as not readable.
    fn waiting(&self) -> usize {
        crate::chat::archive::index::Index::read(&self.vault).undecrypted(&self.entry.user_id).len()
    }

    /// One round of the window's tick: take in what the chat told, write the answers, send what is to be asked.
    fn pump(&mut self, signed: &Signed, w: &Watch) {
        use crate::chat::archive::follow::{apply, Acct};
        let id = self.entry.id.clone();
        let mut touched: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
        for (room, event) in &w.touched[self.seen.0..] {
            touched.entry(room.as_str()).or_default().push(event.clone());
        }
        for (room, events) in touched {
            self.follow.touched(&id, room, events);
        }
        if w.keys.len() > self.seen.1 {
            self.follow.keys_arrived(&id, w.keys[self.seen.1..].to_vec(), Instant::now());
        }
        for (events, _failed) in &w.answers[self.seen.2..] {
            self.follow.answered(&id, events.clone());
        }
        self.seen = (w.touched.len(), w.keys.len(), w.answers.len());
        for (_, events) in self.follow.take_answers() {
            apply(&mut self.vault, &self.entry, &events).unwrap();
        }
        for (account, command) in self.follow.plan(&self.vault, &[Acct { entry: &self.entry, ready: true }], Instant::now()) {
            signed.chat(&account, command);
        }
    }
}

impl Signed {
    /// Run the archive's rounds, taking in the chat's updates between them, until `done` says so (two minutes at most).
    fn drive(&mut self, w: &mut Watch, a: &mut Archive, what: &str, mut done: impl FnMut(&Archive, &Watch) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            a.pump(self, w);
            if done(a, w) {
                return;
            }
            assert!(Instant::now() < deadline, "waited two minutes for {what}; errors: {:?}; notes:\n{}", w.errors, a.text());
            self.step(w);
        }
    }
}

// spec: CHAT-439, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_archive_the_messages_a_new_device_could_not_read_get_their_text_when_the_recovery_key_unlocks_the_history() {
    use crate::chat::trust::{Recover, TrustCmd};
    use crate::chat::{ChatCommand, Content};
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let Some(key) = alice_recovery_key() else { return };
    let dir = TestDir::new("matrix-env-archive-keys");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    let group = seed_room(&seed, "group");
    signed.watch(&mut w, "the connection", |w| w.syncing());
    // the room is loaded, and archived while its messages cannot be read
    let id = signed.load_room(&mut w, &alice.id, &group);
    let events = w.events(&id);
    assert!(events.iter().filter(|e| matches!(e.content, Content::Undecryptable(_))).count() >= 8, "{events:#?}");
    let mut archive = Archive::new("matrix-env-archive-keys-vault", &alice, &[&group]);
    archive.timeline(&group, "Seed: Group", &events);
    let locked = archive.waiting();
    assert!(locked >= 8, "the unreadable messages are listed by their event ids: {}", archive.text());
    assert!(archive.text().contains("[!warning]") && !archive.text().contains("This message was edited."));
    // the window lets go of the timeline: from here on only the archive's own requests read the room
    signed.chat(&alice.id, ChatCommand::CloseTimeline(id.clone()));
    w.timelines.remove(&id);
    // the start asks once, and the messages are still locked: nothing changes
    signed.drive(&mut w, &mut archive, "the start's requests to be answered", |_, w| w.answers.len() >= 2);
    assert_eq!(archive.waiting(), locked, "still locked: {:?}", w.answers.iter().map(|a| (a.0.len(), a.1.len())).collect::<Vec<_>>());
    // the recovery key unlocks the history: keys arrive, the archive asks again and writes what it is told
    signed.trust(&alice.id, TrustCmd::Recover(key));
    signed.watch(&mut w, "the end of the recovery", |w| w.recovers.last() == Some(&Recover::Done));
    signed.drive(&mut w, &mut archive, "the archive to read what it could not", |a, _| a.waiting() == 0);
    assert!(w.keys.contains(&group), "the sync told that keys came: {:?}", w.keys);
    let text = archive.text();
    for k in ["plain", "reply", "thread-root"] {
        assert!(text.contains(&said(&seed, "group", k)), "{k} in the notes:\n{text}");
    }
    assert!(text.contains("This message was edited.") && text.contains("*(edited)*") && !text.contains("This message will be edited."), "the latest text of an edit:\n{text}");
    assert!(!text.contains("[!warning]") && !text.contains("undecrypted-ids"), "nothing is left unread:\n{text}");
    signed.sign_out(&alice.id);
}

/// A command of the seeding tool that ends: the value of its output line that starts with `key: `.
/// It may wait for the server's rate limit on rooms (the tool waits as the server asks, a minute or so each).
fn tool_says(tool: &std::path::Path, args: &[&str], key: &str) -> String {
    let helper = Helper::spawn(tool, args);
    let line = helper.wait_for(&format!("{key}: "), Duration::from_secs(420));
    line.split_once(": ").map(|(_, v)| v.trim().to_string()).unwrap_or_default()
}

// spec: CHAT-438, CHAT-440, CHAT-441
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_archive_an_edit_and_a_deletion_of_a_message_no_timeline_holds_reach_its_note() {
    use crate::chat::{ChatCommand, Content};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-archive-follow");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.window.handle.send(Command::ChatStart { account: alice.id.clone() });
    let mut w = Watch::default();
    signed.watch(&mut w, "the connection", |w| w.syncing());
    // bob makes a room of his own (the seeded rooms stay as they are) and says something in it
    let room = tool_says(&tool, &["scratch-room"], "room");
    let first = tool_says(&tool, &["scratch-send", "--room", &room, "--text", "The first message"], "event");
    let id = signed.load_room(&mut w, &alice.id, &room);
    signed.watch(&mut w, "the message in the timeline", |w| w.events(&id).iter().any(|e| e.event_id == first && matches!(&e.content, Content::Message(m) if m.body == "The first message")));
    let mut archive = Archive::new("matrix-env-archive-follow-vault", &alice, &[&room]);
    archive.timeline(&room, "Scratch", &w.events(&id));
    assert!(archive.text().contains("The first message"), "{}", archive.text());
    // the timeline is closed: only the sync's handlers and the archive's requests see what happens next
    signed.chat(&alice.id, ChatCommand::CloseTimeline(id.clone()));
    w.timelines.remove(&id);
    signed.drive(&mut w, &mut archive, "the start's look through the room", |_, w| !w.answers.is_empty());
    // an edit while the timeline is closed
    tool_says(&tool, &["scratch-edit", "--room", &room, "--event", &first, "--text", "The first message, corrected"], "event");
    signed.drive(&mut w, &mut archive, "the edit in the note", |a, _| a.text().contains("The first message, corrected"));
    let text = archive.text();
    assert!(text.contains("*(edited)*"), "{text}");
    assert!(w.touched.iter().any(|(r, e)| r == &room && e == &first), "the sync told of the edit: {:?}", w.touched);
    // a second edit: the latest one wins
    tool_says(&tool, &["scratch-edit", "--room", &room, "--event", &first, "--text", "The first message, corrected twice"], "event");
    signed.drive(&mut w, &mut archive, "the second edit in the note", |a, _| a.text().contains("corrected twice"));
    assert!(!archive.text().contains("corrected *(edited)*"), "{}", archive.text());
    // an edit that came while the window was closed: the archive looks through the latest events of the room for it
    let second = tool_says(&tool, &["scratch-send", "--room", &room, "--text", "The second message"], "event");
    signed.chat(&alice.id, ChatCommand::OpenRoom { room: room.clone() });
    signed.watch(&mut w, "the second message in the timeline", |w| w.events(&id).iter().any(|e| e.event_id == second));
    archive.timeline(&room, "Scratch", &w.events(&id));
    signed.chat(&alice.id, ChatCommand::CloseTimeline(id.clone()));
    w.timelines.remove(&id);
    tool_says(&tool, &["scratch-edit", "--room", &room, "--event", &second, "--text", "The second message, edited while closed"], "event");
    let anchors = std::sync::Arc::new(crate::chat::archive::index::Index::read(&archive.vault).archive_anchors(&archive.entry.user_id));
    // (the look is asked for here, not by the archive's rounds: the edit was told by the sync as well, so it is tried until the server bundles it)
    let looked = w.answers.len();
    let deadline = Instant::now() + Duration::from_secs(60);
    let found = loop {
        signed.chat(&alice.id, ChatCommand::ArchiveCatchUp { room: room.clone(), anchors: anchors.clone(), limit: 300 });
        let before = w.answers.len();
        signed.watch(&mut w, "the look through the history", |w| w.answers.len() > before);
        let found: Vec<_> = w.answers[looked..].iter().flat_map(|a| a.0.iter()).filter(|e| e.event_id == second).cloned().collect();
        if !found.is_empty() || Instant::now() > deadline {
            break found;
        }
    };
    assert!(matches!(found.first().map(|e| &e.content), Some(Content::Message(m)) if m.body == "The second message, edited while closed" && m.edited), "{found:?}");
    crate::chat::archive::follow::apply(&mut archive.vault, &archive.entry, &found).unwrap();
    assert!(archive.text().contains("The second message, edited while closed"), "{}", archive.text());
    // a deletion
    tool_says(&tool, &["scratch-redact", "--room", &room, "--event", &first], "event");
    signed.drive(&mut w, &mut archive, "the deletion in the note", |a, _| !a.text().contains("corrected twice"));
    let text = archive.text();
    assert!(text.contains("*Message deleted*") && !text.contains("The first message"), "{text}");
    assert!(text.contains("The second message, edited while closed"), "the other message is as it was");
    signed.sign_out(&alice.id);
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

    /// Updates until `done` says so (two minutes at most).
    fn until(&mut self, what: &str, mut done: impl FnMut(&Watch, &Watch) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !done(&self.wa, &self.wb) {
            assert!(Instant::now() < deadline, "waited two minutes for {what}; alice: {:?} {:?}; bob: {:?} {:?}", self.wa.errors, self.wa.info, self.wb.errors, self.wb.info);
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
    fn open(&mut self, room: &str) -> crate::chat::TimelineId {
        use crate::chat::{ChatCommand, TimelineId};
        let id = TimelineId::room(room);
        self.until("the room in both lists", |a, b| a.rooms.get(room).is_some() && b.rooms.get(room).is_some());
        for account in [self.alice.id.clone(), self.bob.id.clone()] {
            self.signed.chat(&account, ChatCommand::OpenRoom { room: room.to_string() });
        }
        self.until("both timelines", |a, b| a.timelines.get(&id).is_some_and(|t| t.loaded) && b.timelines.get(&id).is_some_and(|t| t.loaded));
        id
    }

    fn alice_sends(&mut self, room: &str, body: &str, html: Option<&str>) {
        let message = crate::chat::Outgoing { body: body.to_string(), html: html.map(str::to_string) };
        self.signed.chat(&self.alice.id.clone(), crate::chat::ChatCommand::Send { room: room.to_string(), message });
    }
}

/// A room of Bob's own for a test that sends (the seeded rooms stay as they were seeded): encrypted, Alice is in it.
fn scratch_room(tool: &std::path::Path) -> String {
    tool_says(tool, &["scratch-room"], "room")
}

/// A text that no other run of the tests has used.
fn unique(what: &str) -> String {
    format!("{what} {}", crate::time::now())
}

fn message_bodies(events: &[crate::chat::EventItem]) -> Vec<String> {
    events.iter().filter_map(|e| if let crate::chat::Content::Message(m) = &e.content { Some(m.body.clone()) } else { None }).collect()
}

// spec: CHAT-509, CHAT-510, CHAT-515, CHAT-503
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_undo_within_the_window_sends_nothing_and_after_it_bob_gets_the_message() {
    use crate::chat::composer::hold::{Held, Hold};
    use crate::chat::{ChatCommand, ChatRef, Outgoing};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-undo");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    // the device that writes is not verified: it may send (CHAT-515)
    assert_eq!(duo.wa.info.as_ref().map(|i| i.trust), Some(crate::chat::TrustState::Unverified));
    // the undo window: the message is held, taken back, and nothing has left the device (Bob sees nothing)
    let undone = unique("undone before it left");
    let chat = ChatRef { account: duo.alice.id.clone(), room: group.clone() };
    let mut hold = Hold::default();
    hold.push(Held { chat, message: Outgoing { body: undone.clone(), html: None }, text: undone.clone(), edit: None, reply: None, thread: None, encrypted: true, due: 5.0 });
    assert!(hold.due(4.0).is_empty(), "not before its time");
    assert_eq!(hold.undo(0).map(|h| h.text), Some(undone.clone()), "Undo gives the text back");
    duo.listen(8);
    assert!(!message_bodies(&duo.wb.events(&id)).contains(&undone) && !message_bodies(&duo.wa.events(&id)).contains(&undone), "nothing left: the other account sees nothing");
    // after the hold the message goes: Alice's timeline shows it at once and then once, with its event id; Bob reads body and HTML
    let (body, html) = (unique("after the hold: **bold**"), "<p>after the hold: <strong>bold</strong></p>");
    duo.alice_sends(&group, &body, Some(html));
    duo.until("Bob has the message and Alice's timeline has its event", |a, b| {
        b.events(&id).iter().any(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == body))
            && a.events(&id).iter().any(|e| e.event_id.starts_with('$') && e.send.is_none() && matches!(&e.content, crate::chat::Content::Message(m) if m.body == body))
    });
    assert!(duo.wa.queued >= 1, "the chat said the message is in its stored send queue (what a quit waits for)");
    let read = duo.wb.events(&id).into_iter().find(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == body)).unwrap();
    assert!(matches!(&read.content, crate::chat::Content::Message(m) if m.formatted.as_deref() == Some(html)), "{read:?}");
    assert_eq!(read.sender.user_id, duo.alice.user_id);
    let mine: Vec<_> = duo.wa.events(&id).into_iter().filter(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == body)).collect();
    assert_eq!(mine.len(), 1, "the remote echo replaced the local one, no second copy: {mine:?}");
    assert!(mine[0].own && mine[0].send.is_none());
    // a message that the server has cannot be taken back (CHAT-523): the cancel says so in words, and a retry of it too
    for command in [ChatCommand::Cancel { room: group.clone(), item: mine[0].event_id.clone() }, ChatCommand::Retry { room: group.clone(), item: mine[0].event_id.clone() }] {
        let errors = duo.wa.errors.len();
        duo.signed.chat(&duo.alice.id.clone(), command);
        duo.until("the answer in words", |a, _| a.errors.len() > errors);
        assert!(duo.wa.errors.last().unwrap().contains("left already, or is gone"), "{:?}", duo.wa.errors);
    }
    // sending started no verification and made no keys (CHAT-515): the device is as it was
    assert_eq!(duo.wa.info.as_ref().map(|i| i.trust), Some(crate::chat::TrustState::Unverified));
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-511
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_a_sent_message_is_in_the_archive_note_after_the_sync_and_an_undone_one_is_not() {
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-archive");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let mut archive = Archive::new("matrix-env-send-archive-vault", &duo.alice, &[&group]);
    // what the archive reads is what the sync brought: a local echo is not an event of the archive (CHAT-511)
    let words = |events: Vec<crate::chat::EventItem>| events.into_iter().filter(|e| e.send.is_none()).collect::<Vec<_>>();
    let sent = unique("a message that goes");
    duo.alice_sends(&group, &sent, None);
    duo.until("the message in Alice's timeline with its event id", |a, _| a.events(&id).iter().any(|e| e.event_id.starts_with('$') && e.send.is_none() && matches!(&e.content, crate::chat::Content::Message(m) if m.body == sent)));
    let before = archive.text();
    assert!(!before.contains(&sent));
    archive.timeline(&group, "Seed: Group", &words(duo.wa.events(&id)));
    let note = archive.text();
    assert!(note.contains(&sent), "the sent message is in the note once the sync brought it: {note}");
    assert_eq!(note.matches(&sent).count(), 1, "once");
    // a message that was undone never left: it is in no note, and Bob never saw it
    let undone = unique("a message that was undone");
    duo.listen(3);
    archive.timeline(&group, "Seed: Group", &words(duo.wa.events(&id)));
    assert!(!archive.text().contains(&undone) && !message_bodies(&duo.wb.events(&id)).contains(&undone));
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-514
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_the_encryption_of_a_room_is_known_to_the_list_before_anything_is_sent() {
    use crate::chat::Encryption;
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
    duo.until("Bob has it", |_, b| b.events(&id).iter().any(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == text)));
    assert!(duo.wa.errors.is_empty(), "nothing was refused: {:?}", duo.wa.errors);
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-516
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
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
    second.chat(&bob2.id, crate::chat::ChatCommand::OpenRoom { room: group.clone() });
    second.watch(&mut w2, "the second device's timeline", |w| w.timelines.get(&id).is_some_and(|t| t.loaded));
    let text = unique("for both devices of Bob");
    duo.alice_sends(&group, &text, None);
    duo.until("the first device reads it", |_, b| b.events(&id).iter().any(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == text)));
    second.watch(&mut w2, "the second, unsigned device reads it", |w| w.events(&id).iter().any(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == text)));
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
    fn alice_recovers(&mut self, key: crate::chat::trust::Secret) {
        use crate::chat::trust::{Recover, TrustCmd};
        let account = self.alice.id.clone();
        self.signed.trust(&account, TrustCmd::Recover(key));
        self.until("the end of the recovery", |a, _| a.recovers.last() == Some(&Recover::Done));
        self.until("a verified device of Alice", |a, _| a.info.as_ref().is_some_and(|i| i.trust == crate::chat::TrustState::Verified));
    }

    fn sign_out(mut self) {
        let (a, b) = (self.alice.id.clone(), self.bob.id.clone());
        self.signed.sign_out(&a);
        self.signed.sign_out(&b);
    }
}

fn has_text(events: Vec<crate::chat::EventItem>, text: &str) -> bool {
    events.iter().any(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == text))
}

/// Whether a message with this `body` carries exactly this `formatted_body`.
fn has_formatted(events: Vec<crate::chat::EventItem>, text: &str, html: &str) -> bool {
    events.iter().any(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == text && m.formatted.as_deref() == Some(html)))
}

// spec: CHAT-531, CHAT-514, CHAT-516, CHAT-503
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_the_seeded_stack_has_a_second_room_an_unsigned_second_device_of_bob_and_names_its_unencrypted_room_or_the_gap() {
    use crate::chat::Encryption;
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_to_a_bob_that_alice_verified_fails_naming_him_while_he_has_an_unsigned_device_and_nobody_gets_the_message() {
    use crate::chat::SendState;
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_with_the_switch_on_an_unsigned_device_of_a_verified_bob_gets_no_key_and_says_so() {
    use crate::chat::{Content, SendPolicy, UtdReason};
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
fn receipt_after_reading(mode: crate::chat::ReceiptMode, public: bool, wait_secs: &str) -> Option<String> {
    use crate::chat::{ChatCommand, SendPolicy};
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_a_public_receipt_of_alice_is_seen_by_bob_a_private_one_is_not() {
    use crate::chat::ReceiptMode;
    if let Some(seen) = receipt_after_reading(ReceiptMode::Public, true, "60") {
        assert_eq!(seen, "seen", "Bob's client sees the public receipt of Alice");
        let private = receipt_after_reading(ReceiptMode::Private, false, "10").unwrap();
        assert!(private.starts_with("none"), "no one but Alice sees a private receipt");
    }
}

impl Duo {
    /// Run the archive's rounds of Alice's account, taking in the updates of both accounts between them, until `done` says so.
    fn drive(&mut self, a: &mut Archive, what: &str, mut done: impl FnMut(&Archive, &Watch) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            a.pump(&self.signed, &self.wa);
            if done(a, &self.wa) {
                return;
            }
            assert!(Instant::now() < deadline, "waited two minutes for {what}; alice: {:?}; notes:\n{}", self.wa.errors, a.text());
            self.step();
        }
    }

    /// Alice's message of this text is in her timeline with its event id (the remote echo), and Bob has it too: its event id.
    fn both_have(&mut self, id: &crate::chat::TimelineId, body: &str) -> String {
        let has = |events: Vec<crate::chat::EventItem>| events.into_iter().find(|e| e.send.is_none() && e.event_id.starts_with('$') && matches!(&e.content, crate::chat::Content::Message(m) if m.body == body)).map(|e| e.event_id);
        self.until("the message in both timelines", |a, b| has(a.events(id)).is_some() && has(b.events(id)).is_some());
        has(self.wa.events(id)).unwrap()
    }
}

// spec: CHAT-533, CHAT-538
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_alice_edits_her_message_bob_reads_the_replacement_and_the_archive_note_has_the_new_text() {
    use crate::chat::{ChatCommand, Content, Outgoing};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-edit");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let mut archive = Archive::new("matrix-env-send-edit-vault", &duo.alice, &[&group]);
    let (old, new) = (unique("the first text"), unique("the **corrected** text"));
    duo.alice_sends(&group, &old, None);
    let event = duo.both_have(&id, &old);
    let words = |events: Vec<crate::chat::EventItem>| events.into_iter().filter(|e| e.send.is_none()).collect::<Vec<_>>();
    archive.timeline(&group, "Scratch", &words(duo.wa.events(&id)));
    assert!(archive.text().contains(&old));
    // Alice edits it (what the window hands over after the hold): the SDK sends the `m.replace`
    let html = format!("<p>{}</p>", new.replace("**corrected**", "<strong>corrected</strong>"));
    let queued = duo.wa.queued;
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Edit { timeline: crate::chat::TimelineId::room(&group), item: event.clone(), message: Outgoing { body: new.clone(), html: Some(html.clone()) } });
    duo.until("Bob reads the replacement and Alice's timeline too", |a, b| {
        let edited = |events: Vec<crate::chat::EventItem>| events.iter().any(|e| e.event_id == event && matches!(&e.content, Content::Message(m) if m.body == new && m.edited && m.formatted.as_deref() == Some(html.as_str())));
        edited(a.events(&id)) && edited(b.events(&id))
    });
    assert!(duo.wa.queued > queued, "the chat said the edit is in the stored send queue");
    // one message, not two: an edit is no new message
    assert_eq!(duo.wb.events(&id).iter().filter(|e| matches!(&e.content, Content::Message(m) if m.body == old || m.body == new)).count(), 1);
    // the archive follows the edit that the sync brought: the block is changed where it is
    duo.drive(&mut archive, "the edit in the note", |a, _| a.text().contains(&new));
    let note = archive.text();
    assert!(note.contains("*(edited)*") && !note.contains(&old), "{note}");
    assert_eq!(note.matches(&new).count(), 1, "in place, once");
    assert!(duo.wa.touched.iter().any(|(r, e)| r == &group && e == &event), "the sync told the archive of the edit: {:?}", duo.wa.touched);
    // somebody else's message is not edited: the SDK refuses, and the text goes back with the reason in words
    let theirs = tool_says(&tool, &["scratch-send", "--room", &group, "--text", &unique("Bob's own words")], "event");
    duo.until("Bob's message in Alice's timeline", |a, _| a.events(&id).iter().any(|e| e.event_id == theirs));
    let errors = duo.wa.errors.len();
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Edit { timeline: crate::chat::TimelineId::room(&group), item: theirs, message: Outgoing { body: "not mine to change".into(), html: None } });
    duo.until("the refusal in words", |a, _| a.errors.len() > errors);
    assert!(duo.wa.errors.last().unwrap().contains("Only your own messages"), "{:?}", duo.wa.errors);
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-534, CHAT-538, CHAT-444
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_alice_deletes_her_message_bob_sees_it_deleted_and_the_archive_note_is_purged_after_the_sync() {
    use crate::chat::{ChatCommand, Content};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-delete");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let mut archive = Archive::new("matrix-env-send-delete-vault", &duo.alice, &[&group]);
    let secret = unique("the password is hunter2");
    duo.alice_sends(&group, &secret, None);
    let event = duo.both_have(&id, &secret);
    let words = |events: Vec<crate::chat::EventItem>| events.into_iter().filter(|e| e.send.is_none()).collect::<Vec<_>>();
    archive.timeline(&group, "Scratch", &words(duo.wa.events(&id)));
    assert!(archive.text().contains(&secret), "the message is in the note");
    // somebody else's message is not deleted (moderation is out of scope, CHAT-523): the refusal is in words
    let theirs = tool_says(&tool, &["scratch-send", "--room", &group, "--text", &unique("Bob's words")], "event");
    duo.until("Bob's message in Alice's timeline", |a, _| a.events(&id).iter().any(|e| e.event_id == theirs));
    let errors = duo.wa.errors.len();
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Delete { room: group.clone(), item: theirs.clone(), reason: None });
    duo.until("the refusal in words", |a, _| a.errors.len() > errors);
    assert!(duo.wa.errors.last().unwrap().contains("Only your own messages"), "{:?}", duo.wa.errors);
    // Alice deletes hers, with a reason: Bob and Alice's own timeline show it deleted
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Delete { room: group.clone(), item: event.clone(), reason: Some("shared by mistake".into()) });
    duo.until("both timelines show it deleted", |a, b| {
        let gone = |events: Vec<crate::chat::EventItem>| events.iter().any(|e| e.event_id == event && matches!(e.content, Content::Redacted));
        gone(a.events(&id)) && gone(b.events(&id))
    });
    assert!(!message_bodies(&duo.wb.events(&id)).contains(&secret) && !message_bodies(&duo.wa.events(&id)).contains(&secret));
    // the purge follows the redaction that the sync brought (CHAT-438): the block is "Message deleted", nothing of the text is left,
    // and the deletion is queued for the history (CHAT-444, CHAT-446)
    duo.drive(&mut archive, "the deletion in the note", |a, _| !a.text().contains(&secret));
    let note = archive.text();
    assert!(note.contains("*Message deleted*") && !note.contains("hunter2"), "{note}");
    assert!(duo.wa.touched.iter().any(|(r, e)| r == &group && e == &event), "the sync told the archive of the redaction: {:?}", duo.wa.touched);
    let queued = crate::git::purge::pending(&crate::chat::archive::NoteIo::purge_store(&archive.vault).unwrap());
    assert_eq!(queued.len(), 1, "queued for the history rewrite: {queued:?}");
    assert!(!serde_json::to_string(&queued).unwrap().contains("hunter2"), "no text is queued");
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-533, CHAT-534 (#863)
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_a_queued_edit_and_a_queued_deletion_leave_no_pending_line_once_the_server_has_them() {
    use crate::chat::{ChatCommand, Content, Outgoing, TimelineId};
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
        let item = |events: Vec<crate::chat::EventItem>| events.into_iter().find(|e| e.event_id == event);
        item(a.events(&id)).is_some_and(|e| e.change.is_none() && matches!(&e.content, Content::Message(m) if m.body == new && m.edited)) && item(b.events(&id)).is_some_and(|e| matches!(&e.content, Content::Message(m) if m.body == new))
    });
    // and the same for the deletion
    duo.signed.chat(&alice, ChatCommand::Delete { room: group.clone(), item: event.clone(), reason: None });
    duo.until("the message is deleted for both and nothing is pending", |a, b| {
        let gone = |events: Vec<crate::chat::EventItem>| events.iter().any(|e| e.event_id == event && e.content == Content::Redacted && e.change.is_none());
        gone(a.events(&id)) && gone(b.events(&id))
    });
    assert!(duo.wa.errors.is_empty(), "{:?}", duo.wa.errors);
    // (A queue that gives up on an edit or a deletion, and the restart after it, cannot be made on this stack: the server accepts what
    // an own message asks. Those two are checked on the SDK's states in `chat_map.rs` and with the made-up source.)
    let b = duo.bob.id.clone();
    duo.signed.sign_out(&alice);
    duo.signed.sign_out(&b);
}

/// A vault folder with these files, the way a person has one: the files of CHAT-524 come out of it by their links.
fn vault_with(tag: &str, files: &[(&str, &[u8])]) -> (TestDir, crate::vault::Vault) {
    let dir = TestDir::new(tag);
    for (rel, bytes) in files {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    let vault = crate::vault::Vault::open(dir.path()).unwrap();
    (dir, vault)
}

/// What the window does for a file of a box (CHAT-524 to CHAT-526) up to the command: the link is resolved in the vault, the file is
/// looked at and checked, and read again after the confirmation; the command carries the file's name, type and bytes.
fn file_command(vault: &crate::vault::Vault, room: &str, link: &str) -> (crate::chat::ChatCommand, crate::chat::composer::attach::Prepared) {
    use crate::chat::composer::attach::{self, CheckEnv, Link, ReadError};
    use std::sync::atomic::AtomicBool;
    let links = attach::resolve(vault, link);
    let Link::Attach(cand) = &links.items[0].link else { panic!("{link} is not a file: {:?}", links.items) };
    let no = AtomicBool::new(false);
    let prepared = attach::prepare(&vault.root, cand, &CheckEnv { private_folders: vec![], archive_folder: "Chat".into() }, attach::FALLBACK_CAP, &no).unwrap();
    let bytes = attach::read_confirmed(&vault.root, cand, &prepared, attach::FALLBACK_CAP, &no).unwrap_or_else(|e: ReadError| panic!("{e:?}"));
    let file = crate::chat::FileOut { name: cand.name.clone(), mime: cand.mime.clone(), bytes: std::sync::Arc::new(bytes) };
    (crate::chat::ChatCommand::SendFile { room: room.to_string(), file }, prepared)
}

/// The event of a timeline that carries a file of this name.
fn file_event(events: Vec<crate::chat::EventItem>, name: &str) -> Option<crate::chat::EventItem> {
    events.into_iter().find(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == name)))
}

// spec: CHAT-524, CHAT-527, CHAT-528
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_a_linked_note_arrives_as_m_file_decryptable_by_bob_in_the_encrypted_room() {
    use crate::chat::{ChatCommand, Content, MediaKey, MsgKind};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    // (this test uses an encrypted scratch room; the upload of a file to a room that is not encrypted is the SDK's own
    // `send_attachment` branch and is not tested here, and the confirmation says "NOT encrypted", CHAT-525, made-up source)
    let dir = TestDir::new("matrix-env-send-file");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let note = format!("# Plan\nsee the plan {}\n", crate::time::now());
    let picture = crate::chat::fake::picture("env-file");
    let (_vault_dir, vault) = vault_with("matrix-env-send-file-vault", &[("Notes/Plan.md", note.as_bytes()), ("pics/photo.png", &picture)]);
    // the server's limit is known before anything is sent (CHAT-524)
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::UploadLimit);
    duo.until("the limit", |a, _| a.upload_limit.is_some());
    assert!(matches!(duo.wa.upload_limit, Some(Some(limit)) if limit > 1024), "{:?}", duo.wa.upload_limit);
    // a text, then the note and the picture: the files go after the text, in the order of the links
    let text = unique("the plan is attached");
    duo.alice_sends(&group, &text, None);
    for link in ["[[Plan]]", "[[photo.png]]"] {
        let (command, _) = file_command(&vault, &group, link);
        duo.signed.chat(&duo.alice.id.clone(), command);
    }
    duo.until("Bob has the text, the note and the picture", |_, b| {
        let events = b.events(&id);
        file_event(events.clone(), "Plan.md").is_some() && file_event(events.clone(), "photo.png").is_some() && message_bodies(&events).contains(&text)
    });
    assert_eq!(duo.wa.files_queued, ["Plan.md", "photo.png"], "the chat said both are in its stored send queue, in order; refused: {:?}", duo.wa.files_refused);
    let events = duo.wb.events(&id);
    let at = |pred: &dyn Fn(&crate::chat::EventItem) -> bool| events.iter().position(pred).unwrap();
    let (t, n, p) = (
        at(&|e| matches!(&e.content, Content::Message(m) if m.body == text)),
        at(&|e| matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == "Plan.md"))),
        at(&|e| matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == "photo.png"))),
    );
    assert!(t < n && n < p, "the text reads first, then the files: {t} {n} {p}");
    // as the event types of the spec: `m.file` for a note, `m.image` for a picture; the name only, never a path
    let (Content::Message(note_msg), Content::Message(pic_msg)) = (&file_event(events.clone(), "Plan.md").unwrap().content, &file_event(events.clone(), "photo.png").unwrap().content) else { panic!("messages") };
    assert_eq!(note_msg.kind, MsgKind::File);
    assert_eq!(pic_msg.kind, MsgKind::Image);
    let (note_att, pic_att) = (note_msg.attachment.clone().unwrap(), pic_msg.attachment.clone().unwrap());
    assert_eq!((note_att.name.as_str(), note_att.mime.as_str(), note_att.size), ("Plan.md", "text/markdown", note.len() as u64));
    assert_eq!((pic_att.name.as_str(), pic_att.mime.as_str()), ("photo.png", "image/png"));
    assert!(!note_msg.body.contains('/') && !pic_msg.body.contains('/'), "no path: {:?} {:?}", note_msg.body, pic_msg.body);
    // Bob decrypts them: the bytes are the files' bytes, as they were on disk
    for key in [&note_att.source, &pic_att.source] {
        duo.signed.chat(&duo.bob.id.clone(), ChatCommand::FetchMedia(MediaKey(key.0.clone())));
    }
    duo.until("Bob's downloads", |_, b| b.media.contains_key(&note_att.source) && b.media.contains_key(&pic_att.source));
    assert_eq!(duo.wb.media[&note_att.source].as_ref().unwrap().as_slice(), note.as_bytes());
    assert_eq!(duo.wb.media[&pic_att.source].as_ref().unwrap().as_slice(), picture.as_slice());
    // Alice's timeline shows each once: the remote echo replaced the local one
    let mine = duo.wa.events(&id);
    assert_eq!(mine.iter().filter(|e| matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == "Plan.md"))).count(), 1);
    assert!(mine.iter().filter(|e| e.own && e.send.is_some()).count() == 0, "nothing is left on its way: {mine:?}");
    // a file larger than the server takes is refused before it is handed over, naming both sizes (CHAT-524, CHAT-529)
    if let Some(Some(limit)) = duo.wa.upload_limit {
        if limit <= 64 * 1024 * 1024 {
            let big = crate::chat::FileOut { name: "Big.bin".into(), mime: "application/octet-stream".into(), bytes: std::sync::Arc::new(vec![1u8; limit as usize + 1]) };
            duo.signed.chat(&duo.alice.id.clone(), ChatCommand::SendFile { room: group.clone(), file: big });
            duo.until("the refusal", |a, _| !a.files_refused.is_empty());
            let (name, why) = duo.wa.files_refused[0].clone();
            assert_eq!(name, "Big.bin");
            assert!(why.contains("takes") && why.contains("at most") && why.contains("MB"), "{why}");
            duo.listen(3);
            assert!(file_event(duo.wb.events(&id), "Big.bin").is_none() && file_event(duo.wa.events(&id), "Big.bin").is_none(), "nothing was handed over");
        }
    }
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-526, CHAT-528
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_a_note_with_planted_personal_data_is_blocked_until_checked_and_then_arrives() {
    use crate::chat::composer::attach::{self, CheckEnv};
    use crate::chat::state::files::{Pending, Stage};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-planted");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    // the planted-data vault: a note with an address, one without, and one of the chat archive
    let planted = "# Contact\nwrite to anna.beispiel@example.org\n";
    let (_vault_dir, vault) = vault_with("matrix-env-send-planted-vault", &[("Planted.md", planted.as_bytes()), ("Clean.md", b"# Clean\nnothing\n"), ("Chat/ada/Room/day.md", b"---\ntype: chat-messages\n---\nhi\n")]);
    let no = std::sync::atomic::AtomicBool::new(false);
    let env = CheckEnv { private_folders: vec![], archive_folder: "Chat".into() };
    let check = |link: &str| {
        let links = attach::resolve(&vault, link);
        let attach::Link::Attach(c) = &links.items[0].link else { panic!("{link}") };
        (c.clone(), attach::prepare(&vault.root, c, &env, attach::FALLBACK_CAP, &no).unwrap())
    };
    // the note with the address: a finding, and the dialog's button is not enabled before the note was opened from there
    let (cand, prepared) = check("[[Planted]]");
    assert!(prepared.findings.iter().any(|f| f.kind == crate::personal_data::Kind::Email) && prepared.needs_check(), "{prepared:?}");
    let blocked = |opened: bool, p: &attach::Prepared| {
        let pending = Pending::for_test(cand.clone(), Stage::Ready(p.clone()), opened);
        pending.blocked(None)
    };
    assert!(blocked(false, &prepared).is_some_and(|why| why.contains("Open it and check it first")));
    assert_eq!(blocked(true, &prepared), None, "after it was opened and the dialog asked again");
    // the clean note needs nothing; the archive note needs the step without any finding
    assert!(!check("[[Clean]]").1.needs_check());
    assert!(check("[[day]]").1.guarded.is_some());
    // after the step it arrives: the note as it is on disk
    let (command, _) = file_command(&vault, &group, "[[Planted]]");
    duo.signed.chat(&duo.alice.id.clone(), command);
    duo.until("Bob has the note", |_, b| file_event(b.events(&id), "Planted.md").is_some());
    let Some(crate::chat::Content::Message(m)) = file_event(duo.wb.events(&id), "Planted.md").map(|e| e.content) else { panic!("a message") };
    let key = m.attachment.unwrap().source;
    duo.signed.chat(&duo.bob.id.clone(), crate::chat::ChatCommand::FetchMedia(crate::chat::MediaKey(key.0.clone())));
    duo.until("Bob's download", |_, b| b.media.contains_key(&key));
    assert_eq!(duo.wb.media[&key].as_ref().unwrap().as_slice(), planted.as_bytes());
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}

// spec: CHAT-528, CHAT-529
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_a_file_that_waits_in_the_queue_can_be_cancelled_and_never_arrives() {
    use crate::chat::{ChatCommand, Content};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-cancel");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    // two large files keep the room's send queue busy while a small one waits behind them: the small one is taken back
    let big = |n: &str| crate::chat::FileOut { name: n.into(), mime: "application/octet-stream".into(), bytes: std::sync::Arc::new((0..20 * 1024 * 1024u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8).collect()) };
    let small = crate::chat::FileOut { name: "Waits.txt".into(), mime: "text/plain".into(), bytes: std::sync::Arc::new(b"never sent".to_vec()) };
    let alice = duo.alice.id.clone();
    for file in [big("First.bin"), big("Second.bin"), small] {
        duo.signed.chat(&alice, ChatCommand::SendFile { room: group.clone(), file });
    }
    duo.until("the echo of the small file", |a, _| a.events(&id).iter().any(|e| e.send.is_some() && matches!(&e.content, Content::Message(m) if m.attachment.as_ref().is_some_and(|x| x.name == "Waits.txt"))));
    let echo = file_event(duo.wa.events(&id), "Waits.txt").unwrap();
    assert!(echo.send.is_some() && echo.own);
    duo.signed.chat(&alice, ChatCommand::Cancel { room: group.clone(), item: echo.event_id.clone() });
    duo.until("the echo is gone", |a, _| file_event(a.events(&id), "Waits.txt").is_none());
    // the others arrive; the cancelled one never does
    duo.until("Bob has both large files", |_, b| file_event(b.events(&id), "First.bin").is_some() && file_event(b.events(&id), "Second.bin").is_some());
    duo.until("Alice's timeline has nothing on its way", |a, _| a.events(&id).iter().all(|e| e.send.is_none()));
    duo.listen(5);
    assert!(file_event(duo.wb.events(&id), "Waits.txt").is_none() && file_event(duo.wa.events(&id), "Waits.txt").is_none(), "taken back before it left: nobody has it");
    assert!(duo.wa.errors.is_empty(), "{:?}", duo.wa.errors);
    let b = duo.bob.id.clone();
    duo.signed.sign_out(&alice);
    duo.signed.sign_out(&b);
}

impl Duo {
    /// Both open a thread of a room: its timeline is loaded for each.
    fn open_thread(&mut self, room: &str, root: &str) -> crate::chat::TimelineId {
        use crate::chat::{ChatCommand, TimelineId};
        let id = TimelineId::thread(room, root);
        for account in [self.alice.id.clone(), self.bob.id.clone()] {
            self.signed.chat(&account, ChatCommand::OpenThread { room: room.to_string(), root: root.to_string() });
        }
        self.until("both thread timelines", |a, b| a.timelines.get(&id).is_some_and(|t| t.loaded) && b.timelines.get(&id).is_some_and(|t| t.loaded));
        id
    }
}

/// The event of this text in a list of events (the remote echo: with its event id).
fn sent_event(events: Vec<crate::chat::EventItem>, body: &str) -> Option<crate::chat::EventItem> {
    events.into_iter().find(|e| e.send.is_none() && e.event_id.starts_with('$') && matches!(&e.content, crate::chat::Content::Message(m) if m.body == body))
}

// spec: CHAT-535
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_bob_sees_the_reply_with_its_quote_and_the_mention() {
    use crate::chat::{ChatCommand, Outgoing};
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
    assert!(matches!(&read.content, crate::chat::Content::Message(m) if m.formatted.as_deref() == Some(html.as_str())), "{read:?}");
    assert_eq!(duo.wb.events(&id).iter().filter(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.body == answer)).count(), 1, "one reply, no second copy");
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_a_thread_reply_of_alice_is_a_thread_reply_for_bob_and_counts_under_the_root() {
    use crate::chat::{ChatCommand, Outgoing};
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
        let counted = |events: Vec<crate::chat::EventItem>| events.iter().any(|e| e.event_id == root && e.thread.as_ref().is_some_and(|t| t.reply_count == 1 && t.latest_preview.contains(&reply)));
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
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_alice_edits_her_thread_reply_in_the_threads_timeline_and_bob_reads_the_replacement() {
    use crate::chat::{ChatCommand, Content, Outgoing, TimelineId};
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
        let edited = |events: Vec<crate::chat::EventItem>| events.iter().any(|e| e.event_id == reply && matches!(&e.content, Content::Message(m) if m.body == new && m.edited));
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
fn reactions_of(events: Vec<crate::chat::EventItem>, event: &str) -> Vec<(String, usize, bool)> {
    events.into_iter().find(|e| e.event_id == event).map(|e| e.reactions.into_iter().map(|r| (r.key, r.senders.len(), r.own)).collect()).unwrap_or_default()
}

// spec: CHAT-537
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_alice_reacts_and_unreacts_and_bob_sees_the_count_change() {
    use crate::chat::ChatCommand;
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

// spec: CHAT-538, CHAT-405, CHAT-408, CHAT-410
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/matrix/env_tests.rs)"]
fn matrix_env_send_the_archive_note_has_the_reply_quote_the_thread_marker_the_reaction_count_and_the_edit_in_place() {
    use crate::chat::{ChatCommand, Outgoing};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-send-archive");
    let group = scratch_room(&tool);
    let mut duo = Duo::up(&stack, &dir);
    let id = duo.open(&group);
    let mut archive = Archive::new("matrix-env-send-archive-vault", &duo.alice, &[&group]);
    let asked = unique("Bob asks for the archive");
    let theirs = tool_says(&tool, &["scratch-send", "--room", &group, "--text", &asked], "event");
    duo.until("Bob's message in Alice's timeline", |a, _| a.events(&id).iter().any(|e| e.event_id == theirs));
    // a reply, a thread reply and a reaction of Alice's
    let (answer, in_thread) = (unique("Alice's reply for the archive"), unique("Alice's thread reply for the archive"));
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Reply { timeline: id.clone(), to: theirs.clone(), message: Outgoing { body: answer.clone(), html: None } });
    let reply_event = {
        duo.until("the reply", |a, _| sent_event(a.events(&id), &answer).is_some());
        sent_event(duo.wa.events(&id), &answer).unwrap().event_id
    };
    let thread = duo.open_thread(&group, &theirs);
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::SendThread { room: group.clone(), root: theirs.clone(), message: Outgoing { body: in_thread.clone(), html: None } });
    duo.until("the thread reply", |a, _| sent_event(a.events(&thread), &in_thread).is_some());
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::React { timeline: id.clone(), item: theirs.clone(), key: "👍".into() });
    duo.until("the reaction", |a, _| reactions_of(a.events(&id), &theirs) == [("👍".to_string(), 1, true)]);
    duo.until("the count under the root", |a, _| a.events(&id).iter().any(|e| e.event_id == theirs && e.thread.as_ref().is_some_and(|t| t.reply_count == 1)));
    // what the timelines show is written like any message (they came by the sync; a local echo has no event id and is not written)
    let words = |events: Vec<crate::chat::EventItem>| events.into_iter().filter(|e| e.send.is_none()).collect::<Vec<_>>();
    let all = |duo: &Duo| {
        let mut events = words(duo.wa.events(&id));
        events.extend(words(duo.wa.events(&thread)).into_iter().filter(|e| e.event_id != theirs));
        events
    };
    archive.timeline(&group, "Scratch", &all(&duo));
    let note = archive.text();
    assert!(note.contains(&answer) && note.contains(&in_thread) && note.contains(&asked), "{note}");
    assert!(note.contains("> ↩ **") && note.contains(&asked.chars().take(20).collect::<String>()), "the reply has its quote: {note}");
    assert!(note.contains("> ↳ in thread"), "the thread reply says it is one: {note}");
    assert!(note.contains("Reactions: 👍 1"), "the reaction is counted in the block: {note}");
    assert!(note.contains("Thread: 1 reply"), "the root counts its replies: {note}");
    // an own reaction taken back rewrites the block in place
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::React { timeline: id.clone(), item: theirs.clone(), key: "👍".into() });
    duo.until("the reaction is gone", |a, _| reactions_of(a.events(&id), &theirs).is_empty());
    archive.timeline(&group, "Scratch", &all(&duo));
    let note = archive.text();
    assert!(!note.contains("Reactions: 👍") && note.matches(&asked).count() >= 1, "{note}");
    // an edit of the reply is followed in place, whatever the age of the message
    let corrected = unique("Alice's corrected reply");
    duo.signed.chat(&duo.alice.id.clone(), ChatCommand::Edit { timeline: crate::chat::TimelineId::room(&group), item: reply_event.clone(), message: Outgoing { body: corrected.clone(), html: None } });
    duo.drive(&mut archive, "the edit in the note", |a, _| a.text().contains(&corrected));
    let note = archive.text();
    assert!(!note.contains(&answer) && note.matches(&corrected).count() == 1 && note.contains("*(edited)*"), "{note}");
    assert!(note.contains("> ↩ **"), "the quote stays when the text changes: {note}");
    let (a, b) = (duo.alice.id.clone(), duo.bob.id.clone());
    duo.signed.sign_out(&a);
    duo.signed.sign_out(&b);
}
