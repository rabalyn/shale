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
