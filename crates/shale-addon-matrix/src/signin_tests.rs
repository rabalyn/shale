//! Tests of the sign-in commands against a pretend homeserver on this computer (CHAT-210 to CHAT-230): the older
//! single sign-on path, the restore, the sign-out and the cancel, all through the Matrix thread as the window drives
//! it. The real servers (OAuth 2.0 through the account service) are the `matrix_env` suite (`env_tests.rs`).

use super::accounts::{self, Layout};
use super::sessions::{kept, Handover, Kept, Sessions};
use super::tests::PretendServer;
use super::*;
use crate::fake::{redirect_of, Browse, Browser, FakeHomeserver, ACCESS, LOGIN_TOKEN};
use std::sync::atomic::Ordering;
use test_dir::TestDir;

const WAIT: Duration = Duration::from_secs(30);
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
        Window::open_sharing(dir, browser, signin_timeout, Arc::new(Handover::new(Box::new(|_, _, _| kept()))))
    }

    /// A window whose sessions are the given ones (a second run on the same folder holds what the first one had).
    pub(super) fn open_sharing(dir: &TestDir, browser: &Arc<Browser>, signin_timeout: Duration, sessions: Arc<Handover>) -> Window {
        Window::open_with_seam(dir, browser.clone(), signin_timeout, sessions)
    }

    /// A window over any browser of the crate's seam (the real stack's tests have a headless one).
    pub(super) fn open_with_seam(dir: &TestDir, browser: Arc<dyn super::browser::Browser>, signin_timeout: Duration, sessions: Arc<Handover>) -> Window {
        let services = Services { sessions: sessions.clone(), browser, net: Network::open(dir.path().to_path_buf()), records: crate::testkit::records(dir.path()) };
        let handle = MatrixHandle::spawn(Config::for_test(dir.path().join("matrix"), signin_timeout, services), || {}).unwrap();
        Window { handle, seen: Vec::new(), sessions }
    }

    pub(super) fn next(&mut self) -> Event {
        let event = self.handle.recv_timeout(test_dir::HANG_GUARD).expect("the Matrix thread said nothing");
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
    Layout::new(dir.path().join("matrix"), crate::testkit::records(dir.path()))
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
    let listed = std::fs::read_to_string(dir.path().join("records-accounts.json")).unwrap();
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
    fn save(&self, _: &str, _: Option<&str>, _: &super::sessions::Session) -> Kept {
        Box::pin(async { Err("none".into()) })
    }
    fn clear(&self, _: &str) {}
}

// spec: CHAT-230
#[test]
fn chat_230_without_a_keyring_nothing_is_signed_in() {
    let dir = TestDir::new("matrix-nokeyring");
    let (events, seen) = std::sync::mpsc::channel();
    let services = Services { sessions: Arc::new(NoKeyring), browser: Browser::new(Browse::Nothing), net: Network::open(dir.path().to_path_buf()), records: crate::testkit::records(dir.path()) };
    let hub = hub::Hub::new(Layout::new(dir.path().join("matrix"), crate::testkit::records(dir.path())), hub::Out { events, notify: Arc::new(|| {}) }, services, WAIT, true);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(hub.sign_in(None, "example.org", false));
    assert_eq!(seen.try_recv().unwrap(), Event::Failed { command: AccountCommand::SignIn, account: None, message: signin::NO_KEYRING.to_string() });
    assert!(!dir.path().join("matrix").exists());
}

// spec: EXT-171, CHAT-230
#[test]
fn ext_171_a_sign_in_whose_session_the_host_cannot_keep_fails_and_leaves_no_device_no_record_and_no_store() {
    let (dir, server, browser) = (TestDir::new("matrix-notkept"), FakeHomeserver::start(), Browser::new(Browse::Approve));
    let refusing = Arc::new(Handover::new(Box::new(|_, _, _| Box::pin(async { Err("the keyring is locked".into()) }))));
    let mut window = Window::open_sharing(&dir, &browser, WAIT, refusing.clone());
    window.handle.send(Command::SignIn { account: None, target: server.address(), legacy: false });
    assert_eq!(window.failure(), "The sign-in could not be kept: the keyring is locked");
    assert!(server.state.revoked.load(Ordering::SeqCst), "the device made on the server is ended");
    drop(window);
    assert!(root_of(&dir).accounts().unwrap().is_empty(), "no account is recorded");
    let stores: Vec<_> = std::fs::read_dir(dir.path().join("matrix")).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.path()).collect();
    assert!(stores.is_empty(), "no store folder stays: {stores:?}");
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
    let services = Services { sessions: Arc::new(NoKeyring), browser: Browser::new(Browse::Nothing), net: Network::open(dir.path().to_path_buf()), records: crate::testkit::records(dir.path()) };
    let hub = hub::Hub::new(layout.clone(), hub::Out { events: std::sync::mpsc::channel().0, notify: Arc::new(|| {}) }, services, WAIT, false);
    let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
    let message = runtime.block_on(hub.remove_store("a1")).unwrap_err();
    assert!(message.contains("tries again when it starts next"), "{message}");
    assert!(layout.store_dir("a1").is_dir() && noted(&dir), "the store stays, and the removal is noted");
    assert_eq!(layout.finish_pending_removals().len(), 1, "a start while the file is open cannot remove it either, and says so");
    drop(held);
    assert!(layout.finish_pending_removals().is_empty());
    assert!(!layout.store_dir("a1").exists() && !noted(&dir), "the next start removes it");
}

/// Hands over what a [`Handover`] holds and counts how often a session is asked for.
struct Counting {
    inner: Arc<Handover>,
    loads: std::sync::atomic::AtomicUsize,
}

impl Sessions for Counting {
    fn load(&self, account: &str) -> Result<Session, String> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load(account)
    }

    fn save(&self, account: &str, device_id: Option<&str>, session: &Session) -> Kept {
        self.inner.save(account, device_id, session)
    }

    fn clear(&self, account: &str) {
        self.inner.clear(account);
    }
}

/// A hub over the folder of `dir`, in the state a restart finds: the account is signed in on the pretend server and the host holds its session.
fn restarted_hub(dir: &TestDir, browser: &Arc<Browser>, sessions: Arc<dyn Sessions>) -> (hub::Hub, std::sync::mpsc::Receiver<Event>) {
    let (events, seen) = std::sync::mpsc::channel();
    let services = Services { sessions, browser: browser.clone(), net: Network::open(dir.path().to_path_buf()), records: crate::testkit::records(dir.path()) };
    (hub::Hub::new(root_of(dir), hub::Out { events, notify: Arc::new(|| {}) }, services, WAIT, true), seen)
}

fn current_thread() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

// spec: CHAT-156
#[test]
fn chat_156_the_restore_of_an_accounts_client_is_one_at_a_time_and_a_second_ask_finds_the_first_ones_client() {
    let (dir, _server, browser, window, account) = signed_in_fixture();
    let handed = window.sessions.clone();
    drop(window);
    let counting = Arc::new(Counting { inner: handed, loads: std::sync::atomic::AtomicUsize::new(0) });
    let (hub, _seen) = restarted_hub(&dir, &browser, counting.clone());
    let record = root_of(&dir).find(&account.id).unwrap().unwrap();
    // the chat and `Restore` both ask for the client of the account at start: two clients on one store would fight over it
    let (a, b) = current_thread().block_on(futures_util::future::join(hub.client_of(&record), hub.client_of(&record)));
    assert!(a.is_ok() && b.is_ok());
    assert_eq!(counting.loads.load(Ordering::SeqCst), 1, "the session was read once: the second ask waited and found the client of the first");
}

// spec: CHAT-156
#[test]
fn chat_156_a_command_for_a_chat_that_is_not_running_is_answered_with_an_error() {
    let dir = TestDir::new("matrix-chat-not-running");
    let (hub, seen) = restarted_hub(&dir, &Browser::new(Browse::Nothing), Arc::new(Handover::new(Box::new(|_, _, _| kept()))));
    current_thread().block_on(hub.chat_command("nobody", crate::model::ChatCommand::Typing { room: "!r:x".into(), on: true }, crate::model::Tag::default()));
    assert_eq!(seen.try_recv().unwrap(), Event::Chat { account: "nobody".into(), update: Box::new(crate::model::ChatUpdate::Error("This account's chat is not running.".into())) });
}

// spec: EXT-414
#[test]
fn ext_414_a_question_about_ids_with_no_running_chat_is_answered_at_once_with_an_error_and_not_shown() {
    // to fail: send the generic error of `chat_command` for a `Stored` command, or push it into `Slot::Starting`
    let dir = TestDir::new("matrix-chat-stored-not-running");
    let (hub, seen) = restarted_hub(&dir, &Browser::new(Browse::Nothing), Arc::new(Handover::new(Box::new(|_, _, _| kept()))));
    let ask = || crate::model::ChatCommand::Stored { request: 4, ask: vec![], forget: vec![] };
    let rt = current_thread();
    rt.block_on(hub.chat_command("nobody", ask(), crate::model::Tag::default()));
    hub.chats.lock().unwrap().insert("starting".into(), crate::chat_rt::Slot::Starting(Vec::new()));
    rt.block_on(hub.chat_command("starting", ask(), crate::model::Tag::default()));
    let answer = |account: &str| Event::Chat { account: account.into(), update: Box::new(crate::model::ChatUpdate::Stored { request: 4, answer: Err("This account's chat is not running.".into()) }) };
    assert_eq!((seen.try_recv().unwrap(), seen.try_recv().unwrap()), (answer("nobody"), answer("starting")));
    assert!(seen.try_recv().is_err(), "no error line for the window");
    assert!(matches!(hub.chats.lock().unwrap().get("starting"), Some(crate::chat_rt::Slot::Starting(w)) if w.is_empty()), "a question does not wait for the start");
}

// spec: EXT-308, EXT-165, #1532
#[test]
fn ext_165_a_command_that_waits_for_the_start_keeps_the_number_it_came_with() {
    // to fail: push only the command into `Slot::Starting` in `Hub::chat_command`
    let dir = TestDir::new("matrix-chat-waiting");
    let (hub, _seen) = restarted_hub(&dir, &Browser::new(Browse::Nothing), Arc::new(Handover::new(Box::new(|_, _, _| kept()))));
    hub.chats.lock().unwrap().insert("acct".into(), crate::chat_rt::Slot::Starting(Vec::new()));
    let send = |room: &str| crate::model::ChatCommand::Send { room: room.into(), message: crate::model::Outgoing { body: "hi".into(), html: None } };
    let rt = current_thread();
    rt.block_on(hub.chat_command("acct", send("!a:x"), crate::model::Tag { connection: Some(3), send_id: Some("0123456789abcdef0123456789abcdef".into()) }));
    rt.block_on(hub.chat_command("acct", send("!b:x"), crate::model::Tag::default()));
    let chats = hub.chats.lock().unwrap();
    let Some(crate::chat_rt::Slot::Starting(waiting)) = chats.get("acct") else { panic!("still starting") };
    assert_eq!(waiting.iter().map(|(c, t)| (matches!(c, crate::model::ChatCommand::Send { room, .. } if room == "!a:x"), t.connection, t.send_id.is_some())).collect::<Vec<_>>(), [(true, Some(3), true), (false, None, false)]);
}

// spec: CHAT-156, CHAT-226, CHAT-227
#[test]
fn chat_156_sign_out_and_forget_locally_stop_the_chat_of_the_account_first() {
    let (dir, server, browser, window, account) = signed_in_fixture();
    let handed = window.sessions.clone();
    drop(window);
    let (hub, _seen) = restarted_hub(&dir, &browser, handed);
    let record = root_of(&dir).find(&account.id).unwrap().unwrap();
    let starting = || crate::chat_rt::Slot::Starting(Vec::new());
    let rt = current_thread();
    // sign-out: the chat is stopped before the server is asked, so it is gone even when the server cannot end the session and nothing else is removed
    hub.chats.lock().unwrap().insert(account.id.clone(), starting());
    server.state.logout_fails.store(true, Ordering::Relaxed);
    assert!(rt.block_on(hub.sign_out(&record)).unwrap_err().contains("Nothing was removed"));
    assert!(!hub.chats.lock().unwrap().contains_key(&account.id), "the chat was stopped first");
    assert_eq!(root_of(&dir).accounts().unwrap().len(), 1, "and the account is still here");
    // forget locally: the chat first, then the files
    hub.chats.lock().unwrap().insert(account.id.clone(), starting());
    rt.block_on(hub.forget_with_chat(&record)).unwrap();
    assert!(!hub.chats.lock().unwrap().contains_key(&account.id));
    assert_eq!(root_of(&dir).accounts().unwrap(), vec![]);
}

/// Whether the list says that a store is still to be removed.
#[cfg(windows)]
fn noted(dir: &TestDir) -> bool {
    std::fs::read_to_string(dir.path().join("records-accounts.json")).unwrap_or_default().contains("\"remove\":true")
}

/// Sessions that note what the disk says at the moment the first thing of an account is destroyed.
struct Watching {
    dir: std::path::PathBuf,
    saw: std::sync::Mutex<Vec<bool>>,
}

impl Sessions for Watching {
    fn available(&self) -> bool {
        true
    }
    fn load(&self, _: &str) -> Result<super::sessions::Session, String> {
        Err("none".into())
    }
    fn save(&self, _: &str, _: Option<&str>, _: &super::sessions::Session) -> Kept {
        kept()
    }
    fn clear(&self, _: &str) {
        let noted = std::fs::read_to_string(self.dir.join("records-accounts.json")).unwrap_or_default().contains("\"remove\":true");
        self.saw.lock().unwrap().push(noted);
    }
}

/// A hub over the accounts of `dir`, driven by the test.
fn hub_of(dir: &TestDir, sessions: Arc<dyn Sessions>) -> (hub::Hub, tokio::runtime::Runtime) {
    let services = Services { sessions, browser: Browser::new(Browse::Nothing), net: Network::open(dir.path().to_path_buf()), records: crate::testkit::records(dir.path()) };
    let hub = hub::Hub::new(root_of(dir), hub::Out { events: std::sync::mpsc::channel().0, notify: Arc::new(|| {}) }, services, WAIT, false);
    (hub, tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap())
}

// spec: CHAT-585
#[test]
fn chat_585_a_removal_is_on_the_disk_before_anything_of_the_account_is_destroyed() {
    let (dir, _server, _browser, window, account) = signed_in_fixture();
    drop(window);
    let watching = Arc::new(Watching { dir: dir.path().to_path_buf(), saw: Default::default() });
    let (hub, runtime) = hub_of(&dir, watching.clone());
    let record = root_of(&dir).accounts().unwrap().remove(0);
    runtime.block_on(hub.forget(&record)).unwrap();
    assert_eq!(*watching.saw.lock().unwrap(), [true], "a quit from here on finds the note");
    assert_eq!(root_of(&dir).removal_of(&account.id).unwrap(), Some(true), "the entry stays for the host to finish");
}

// spec: CHAT-585
#[test]
fn chat_585_a_removal_cut_short_before_the_host_finished_it_is_finished_by_the_next_run() {
    let (dir, _server, browser, mut window, account) = signed_in_fixture();
    window.handle.send(Command::ForgetLocally { account: account.id.clone() });
    window.until(|e| matches!(e, Event::Forgotten { .. }).then_some(()));
    // the add-on ends here, before the host cleared its keyring entries
    drop(window);
    let mut window = Window::open(&dir, &browser);
    window.handle.send(Command::ListAccounts);
    assert_eq!(window.next(), Event::Accounts(vec![]), "the account does not come back");
    assert_eq!(root_of(&dir).removal_of(&account.id).unwrap(), Some(true), "and it is not forgotten that the host has to finish it");
    window.handle.send(Command::FinishRemoval { account: account.id.clone() });
    assert_eq!(window.next(), Event::RemovalFinished { account: account.id.clone() });
    assert_eq!(root_of(&dir).removal_of(&account.id).unwrap(), None, "nothing is left of it");
    assert!(!root_of(&dir).store_dir(&account.id).exists());
}

// spec: CHAT-585
#[test]
fn chat_585_a_store_that_cannot_go_is_told_and_stays_noted_and_an_account_that_stays_is_never_touched() {
    let (dir, _server, _browser, mut window, account) = signed_in_fixture();
    window.handle.send(Command::FinishRemoval { account: account.id.clone() });
    assert!(window.failure().contains("not being removed"));
    assert!(root_of(&dir).store_dir(&account.id).is_dir() && root_of(&dir).accounts().unwrap().len() == 1, "the account is as it was");
    drop(window);
    root_of(&dir).mark_store_for_removal(&account.id).unwrap();
    // a file where the store's folder was: it cannot be removed as a folder, whoever runs the test
    std::fs::remove_dir_all(root_of(&dir).store_dir(&account.id)).unwrap();
    std::fs::write(root_of(&dir).store_dir(&account.id), b"x").unwrap();
    let (hub, runtime) = hub_of(&dir, Arc::new(NoKeyring));
    let message = runtime.block_on(hub.finish_removal(&account.id)).unwrap_err();
    assert!(message.contains("tries again when it starts next"), "{message}");
    assert_eq!(root_of(&dir).removal_of(&account.id).unwrap(), Some(true));
}
