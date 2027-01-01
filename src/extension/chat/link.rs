//! The link between the window's chat and the helper of a chat add-on (EXT-170, EXT-172, EXT-180, ADR-0072 fixed part 2): [`AddonLink`] is the [`ChatLink`] that a
//! [`ProtocolChatSource`](super::source::ProtocolChatSource) and the [`ProtocolChatBackend`](super::backend::ProtocolChatBackend) talk through, and [`start`] makes the
//! backend of the Matrix add-on for the window.
//!
//! **The helper belongs to `AddonsApp`, which lives on the window's thread; the source and the backend are used from the window's thread and from worker threads.** So the
//! link is a small shared state that both sides use without waiting for each other:
//!
//! * the **callers** (any thread) send a request, ask for the helper to start, ask for it to start again with a new grant ([`ChatLink::restart`]) and name the accounts the
//!   window made ([`ChatLink::allow_account`]). A request that cannot be sent now (no helper yet, or one that is about to be stopped) waits in a queue and goes out when the
//!   helper is there; nothing here ever waits for the helper (CHAT-101).
//! * the **window** serves the link once a frame (`AddonsApp::serve_chat`): it does what was asked (start, stop), tells the helper's host the accounts, and publishes what
//!   it sees ([`Seen`]: the handle to send requests to, the status, how many times the helper was started, what the two agreed on). A helper that was stopped by the window
//!   for any reason (a new grant, being switched off) is started again while there are accounts to serve, so the account opens again by itself.
//!
//! The number [`ChatLink::generation`] counts every start of the helper over the whole run, however many `Host`s there were: a new `Host` begins at one again, so the
//! starts of the hosts that ended are added (a restart is a new number, however quick it was, EXT-170).

use super::accounts_file::FileBook;
use super::backend::{BackendEnv, ProtocolChatBackend, BROWSER_WAIT};
use super::inbox::inbox_for;
use super::migrate;
use super::source::ChatLink;
use crate::chat::backend::RealBackend;
use crate::chat::Waker;
use crate::extension::host::{Pending, Requester, Status};
use crate::extension::net::NetService;
use crate::extension::services::spool::Spool;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::ChatSupport;
use std::collections::{BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The most requests that wait for a helper that is not there yet; more are refused at once (a flood does not fill the memory).
pub const MAX_QUEUED: usize = 1000;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A request that waits for the helper, with where its answer goes.
struct Queued {
    method: String,
    params: Value,
    reply: Sender<Result<Value, RpcError>>,
}

/// What the window sees of the helper's host, published every frame.
pub struct Seen {
    pub requester: Requester,
    pub status: Status,
    /// How many times this host started the helper.
    pub starts: u64,
    pub support: ChatSupport,
    /// The broker of the helper when it can change shared lists (EXT-593); none otherwise.
    pub writer: Option<Arc<NetService>>,
}

/// What the callers asked for since the last frame.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Wants {
    /// The helper is to be started (a source was made, or a request waits for it).
    pub start: bool,
    /// The helper is to be stopped now and started again, so that its broker has a new grant (EXT-172).
    pub stop: bool,
    /// The accounts the window made, which the host takes the helper's messages about (EXT-005).
    pub accounts: Vec<String>,
}

#[derive(Default)]
struct State {
    requester: Option<Requester>,
    /// None: there is no host (the helper was never started, or the window stopped it).
    status: Option<Status>,
    support: ChatSupport,
    writer: Option<Arc<NetService>>,
    /// The starts of the host that is there.
    starts: u64,
    /// The starts of the hosts that ended.
    ended: u64,
    /// Why the helper cannot be started (not installed, switched off), and whether it was switched on when that was found.
    down: Option<(String, bool)>,
    start: bool,
    stop: bool,
    accounts: BTreeSet<String>,
    queue: Vec<Queued>,
    wake: Option<Waker>,
}

/// The link of one chat add-on (see the module).
pub struct AddonLink {
    addon: String,
    state: Mutex<State>,
}

/// An answer that is an error at once.
fn failed(why: &str) -> Pending {
    let (reply, pending) = Pending::channel();
    let _ = reply.send(Err(RpcError::new(INTERNAL_ERROR, why)));
    pending
}

impl AddonLink {
    pub fn new(addon: &str) -> AddonLink {
        AddonLink { addon: addon.to_string(), state: Mutex::new(State::default()) }
    }

    /// The id of the add-on.
    pub fn addon(&self) -> &str {
        &self.addon
    }

    /// The call that makes the window serve the link soon (a repaint): given by whoever starts the backend.
    pub fn set_waker(&self, wake: Waker) {
        lock(&self.state).wake = Some(wake);
    }

    fn wake(state: MutexGuard<'_, State>) {
        let wake = state.wake.clone();
        drop(state);
        if let Some(wake) = wake {
            wake();
        }
    }

    /// The broker of a running helper that can change shared lists; none while there is no such helper.
    pub fn writer(&self) -> Option<Arc<NetService>> {
        let s = lock(&self.state);
        s.writer.clone().filter(|_| s.requester.is_some() && !s.stop)
    }

    // ---------------------------------------------------------------- the window's side

    /// What was asked for since the last call (the start is taken; a stop stays asked for until the helper's host is gone, [`AddonLink::publish`] with none, so that a request made
    /// meanwhile waits for the new helper and is not sent to the one that is being stopped), and the accounts the window made.
    pub fn take_wants(&self) -> Wants {
        let mut s = lock(&self.state);
        Wants { start: std::mem::take(&mut s.start), stop: s.stop, accounts: s.accounts.iter().cloned().collect() }
    }

    /// Whether the helper is to be started on the window's own: while there are accounts to serve, unless it was found that it cannot be (and nothing changed since:
    /// `enabled` says whether the add-on is switched on now).
    pub fn serving(&self, enabled: bool) -> bool {
        let s = lock(&self.state);
        !s.accounts.is_empty() && s.down.as_ref().is_none_or(|(_, was)| *was != enabled)
    }

    /// Publishes what the window sees: the host of the helper, or none. A request that waited goes to the helper now.
    pub fn publish(&self, seen: Option<Seen>) {
        let mut s = lock(&self.state);
        match seen {
            Some(seen) => {
                s.down = None;
                s.status = Some(seen.status);
                s.starts = seen.starts;
                s.support = seen.support;
                s.writer = seen.writer;
                // (a stop that is asked for and not done yet keeps the requests back for the helper that starts after it)
                if !s.stop {
                    for q in std::mem::take(&mut s.queue) {
                        seen.requester.request_into(&q.method, q.params, q.reply);
                    }
                }
                s.requester = Some(seen.requester);
            }
            None => {
                s.stop = false;
                s.requester = None;
                s.status = None;
                s.support = ChatSupport::default();
                s.writer = None;
                s.ended += std::mem::take(&mut s.starts);
            }
        }
    }

    /// The person stopped the helper (EXT-283): the requests that wait are answered with the reason. Unlike [`AddonLink::fail`] nothing is remembered, so the helper
    /// starts again as soon as the window may start it.
    pub fn refuse(&self, why: &str) {
        let mut s = lock(&self.state);
        for q in std::mem::take(&mut s.queue) {
            let _ = q.reply.send(Err(RpcError::new(INTERNAL_ERROR, why)));
        }
    }

    /// The helper cannot be started: the requests that wait are answered with the reason, and no start is tried again until something changed (`enabled` is whether the
    /// add-on was switched on when it was found).
    pub fn fail(&self, why: &str, enabled: bool) {
        let mut s = lock(&self.state);
        s.down = Some((why.to_string(), enabled));
        for q in std::mem::take(&mut s.queue) {
            let _ = q.reply.send(Err(RpcError::new(INTERNAL_ERROR, why)));
        }
    }
}

impl ChatLink for AddonLink {
    fn request(&self, method: &str, params: Value) -> Pending {
        let mut s = lock(&self.state);
        if let (Some(requester), false) = (&s.requester, s.stop) {
            return requester.request(method, params);
        }
        if s.queue.len() >= MAX_QUEUED {
            return failed("too many requests wait for the chat add-on");
        }
        let (reply, pending) = Pending::channel();
        s.queue.push(Queued { method: method.to_string(), params, reply });
        s.start = true;
        AddonLink::wake(s);
        pending
    }

    fn start(&self) {
        let mut s = lock(&self.state);
        s.start = true;
        AddonLink::wake(s);
    }

    fn status(&self) -> Status {
        lock(&self.state).status.clone().unwrap_or(Status::Stopped)
    }

    /// The window stops the helper at its next frame (`AddonsApp::stop`) and starts it again at once, so that the broker of the new run has the grant that now has the
    /// new host (EXT-172): the caller holds its own flow open and nothing else is cut off that the person started. A request made after this waits for the new helper.
    fn restart(&self) {
        let mut s = lock(&self.state);
        s.stop = true;
        s.start = true;
        AddonLink::wake(s);
    }

    fn generation(&self) -> u64 {
        let s = lock(&self.state);
        s.ended + s.starts
    }

    fn support(&self) -> ChatSupport {
        lock(&self.state).support
    }

    fn allow_account(&self, id: &str) {
        let mut s = lock(&self.state);
        if s.accounts.insert(id.to_string()) {
            AddonLink::wake(s);
        }
    }
}

/// The links of the add-ons, one per add-on id for the whole run: the backend that is made for the window and the window's frame that serves it share one.
fn registry() -> &'static Mutex<HashMap<String, Arc<AddonLink>>> {
    static LINKS: OnceLock<Mutex<HashMap<String, Arc<AddonLink>>>> = OnceLock::new();
    LINKS.get_or_init(Default::default)
}

/// The link of add-on `addon`.
pub fn link_for(addon: &str) -> Arc<AddonLink> {
    #[cfg(test)]
    MINE.with_borrow_mut(|mine| mine.claim(addon));
    Arc::clone(lock(registry()).entry(addon.to_string()).or_insert_with(|| Arc::new(AddonLink::new(addon))))
}

/// Every link that was made, for the window to serve.
#[cfg(not(test))]
pub fn links() -> Vec<Arc<AddonLink>> {
    lock(registry()).values().cloned().collect()
}

#[cfg(test)]
thread_local! {
    /// The add-ons whose link this test asked for.
    static MINE: std::cell::RefCell<Claims> = const { std::cell::RefCell::new(Claims(std::collections::BTreeSet::new())) };
}

/// The links the thread of a test asked for, claimed until the thread ends.
#[cfg(test)]
struct Claims(std::collections::BTreeSet<String>);

/// How many threads that still run claimed each add-on's link.
#[cfg(test)]
static CLAIMED: Mutex<std::collections::BTreeMap<String, usize>> = Mutex::new(std::collections::BTreeMap::new());

#[cfg(test)]
impl Claims {
    fn claim(&mut self, addon: &str) {
        if self.0.insert(addon.to_string()) {
            *lock(&CLAIMED).entry(addon.to_string()).or_default() += 1;
        }
    }
}

#[cfg(test)]
impl Drop for Claims {
    fn drop(&mut self) {
        let mut claimed = lock(&CLAIMED);
        for addon in &self.0 {
            if let Some(n) = claimed.get_mut(addon) {
                *n -= 1;
            }
        }
    }
}

/// The program has one window, `cargo test` has one per test in the same process: each serves the links its own test asked for and those
/// that no running test asked for (a test that ended left it, and the window has to serve it before the first request, as the program
/// does), but not another test's, whose requests it would take and refuse.
#[cfg(test)]
pub fn links() -> Vec<Arc<AddonLink>> {
    let taken: Vec<String> = lock(&CLAIMED).iter().filter(|(_, n)| **n > 0).map(|(addon, _)| addon.clone()).collect();
    MINE.with_borrow(|mine| lock(registry()).iter().filter(|(addon, _)| mine.0.contains(*addon) || !taken.contains(addon)).map(|(_, link)| Arc::clone(link)).collect())
}

fn spools() -> &'static Mutex<HashMap<String, Arc<Spool>>> {
    static SPOOLS: OnceLock<Mutex<HashMap<String, Arc<Spool>>>> = OnceLock::new();
    SPOOLS.get_or_init(Default::default)
}

/// Whether the run has its exchange spool of `addon` already.
pub fn has_spool(addon: &str) -> bool {
    lock(spools()).contains_key(addon)
}

/// The exchange spool of add-on `addon` (`<data>/shale/addon-run/<id>/`, EXT-481), one for the whole run: the host's services of the add-on put the files it sends into it and the chat
/// source reads them from it, so both hold the same one (making another over the folder would clean away what the first one holds). `home` is the folder the first
/// call names.
pub fn spool_for(addon: &str, home: &Path) -> io::Result<Arc<Spool>> {
    let mut all = lock(spools());
    if let Some(spool) = all.get(addon) {
        return Ok(Arc::clone(spool));
    }
    let spool = Arc::new(Spool::exchange(home)?);
    all.insert(addon.to_string(), Arc::clone(&spool));
    Ok(spool)
}

/// `<data>/shale/addons/matrix/`: the Matrix add-on's own folder, with its list of accounts and their stores (EXT-179).
pub fn accounts_root() -> PathBuf {
    crate::extension::launch::work_dir(&crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir), super::MATRIX)
}

/// Moves an install made before the add-on (EXT-174) to the add-on's folder and keyring layer, **before the helper first starts** (no client is open, the helper
/// is not running): the stores by rename, the list of accounts, the keyring entries and the answers about redirects. It does nothing when there is nothing to move,
/// so it is run at every start and a second run changes nothing. What could not be moved is told in the log and tried again at the next start.
pub fn prepare_install(data: &Path) -> migrate::Report {
    match migrate::run(data, &|_| false, &migrate::Stored) {
        Ok(report) => {
            for (account, why) in &report.left {
                tracing::warn!("the Matrix account {account} was not moved to the add-on yet: {why}");
            }
            for problem in &report.problems {
                tracing::warn!("an answer about a redirect was not moved: {problem}");
            }
            report
        }
        Err(why) => {
            tracing::warn!("the Matrix accounts were not moved to the add-on: {why}");
            migrate::Report::default()
        }
    }
}

/// The backend of the Matrix add-on for the window: the sign-in, the accounts and the source of each account go through the add-on's helper, which the window starts
/// (`AddonsApp::serve_chat`) when an account or a request needs it and the add-on is installed and switched on. Nothing is started here.
pub fn start(wake: Waker) -> Result<Arc<dyn RealBackend>, String> {
    let data = crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir);
    prepare_install(&data);
    let dir = accounts_root();
    let spool = spool_for(super::MATRIX, &crate::extension::launch::exchange_dir(&data, super::MATRIX)).map_err(|e| format!("The folder for the files of the Matrix add-on cannot be made: {e}"))?;
    let link = link_for(super::MATRIX);
    link.set_waker(Arc::clone(&wake));
    let inbox = inbox_for(super::MATRIX);
    inbox.set_waker(Arc::clone(&wake));
    let env = BackendEnv {
        addon: super::MATRIX.to_string(),
        link,
        inbox,
        spool,
        book: Arc::new(FileBook::new(dir.clone())),
        open_url: Arc::new(|url: &str| crate::opener::open_signin_url(url, false).map_err(|e| format!("The browser could not be opened: {e}"))),
        wake,
        browser_wait: BROWSER_WAIT,
        dir,
    };
    Ok(Arc::new(ProtocolChatBackend::new(env)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn wait(pending: &Pending) -> Option<Result<Value, RpcError>> {
        pending.wait(Duration::from_millis(1))
    }

    // spec: EXT-170, EXT-180
    #[test]
    fn ext_180_a_request_made_before_the_helper_is_there_waits_asks_for_the_start_and_wakes_the_window() {
        let link = AddonLink::new("link-wait");
        let woken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = Arc::clone(&woken);
        link.set_waker(Arc::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        assert_eq!((link.status(), link.generation(), link.support()), (Status::Stopped, 0, ChatSupport::default()), "no host, nothing agreed");
        let pending = link.request("ping", serde_json::json!({}));
        assert!(wait(&pending).is_none(), "no answer: nothing waited for the helper");
        assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 1, "the window is told");
        assert_eq!(link.take_wants(), Wants { start: true, stop: false, accounts: vec![] });
        assert_eq!(link.take_wants(), Wants::default(), "what was asked is taken once");
    }

    // spec: EXT-180
    #[test]
    fn ext_180_a_helper_that_cannot_be_started_answers_what_waits_with_the_reason_and_is_not_tried_again_until_the_switch_changes() {
        let link = AddonLink::new("link-down");
        let pending = link.request("ping", serde_json::json!({}));
        link.allow_account("a1");
        assert!(link.serving(false), "an account to serve and nothing found yet");
        link.fail("Matrix is switched off", false);
        let answer = wait(&pending).expect("answered").unwrap_err();
        assert_eq!(answer.message, "Matrix is switched off");
        assert!(!link.serving(false), "not tried again while the switch is as it was");
        assert!(link.serving(true), "switched on: tried again");
        assert_eq!(link.take_wants().accounts, ["a1"]);
    }

    // spec: EXT-170, EXT-172
    #[test]
    fn ext_172_a_restart_asks_for_a_stop_and_a_start_and_the_requests_after_it_wait_for_the_new_helper() {
        let link = AddonLink::new("link-restart");
        link.restart();
        let pending = link.request("ping", serde_json::json!({}));
        assert!(wait(&pending).is_none());
        assert_eq!(link.take_wants(), Wants { start: true, stop: true, accounts: vec![] });
    }

    // spec: EXT-172, EXT-170
    #[test]
    fn ext_172_a_stop_stays_asked_for_until_the_helper_is_gone_so_that_a_request_meanwhile_waits_for_the_new_one() {
        let link = AddonLink::new("link-stop-held");
        link.restart();
        assert!(link.take_wants().stop, "the window takes the stop and stops the helper");
        // the window has not told the link that the helper is gone yet: a request made now is held back, not sent to the one that is being stopped
        assert!(link.take_wants().stop, "still asked for");
        let pending = link.request("ping", serde_json::json!({}));
        assert!(wait(&pending).is_none(), "waiting for the new helper");
        link.publish(None);
        assert!(!link.take_wants().stop, "the helper is gone: the stop is done");
    }

    // spec: EXT-170
    #[test]
    fn ext_170_requests_beyond_the_queue_are_refused_at_once() {
        let link = AddonLink::new("link-flood");
        for _ in 0..MAX_QUEUED {
            let _ = link.request("ping", serde_json::json!({}));
        }
        let refused = link.request("ping", serde_json::json!({}));
        assert!(wait(&refused).expect("an answer at once").is_err());
    }

    // spec: EXT-180
    #[test]
    fn ext_180_the_backend_the_window_starts_is_the_one_of_the_add_on_and_no_helper_is_started_by_making_it() {
        let backend = start(Arc::new(|| {})).expect("a backend");
        assert!(backend.poll_accounts().is_empty(), "nothing has happened yet");
        assert!(links().iter().any(|l| l.addon() == super::super::MATRIX), "the window serves the link of the Matrix add-on");
    }

    // spec: EXT-174, EXT-180
    #[test]
    fn ext_174_the_start_moves_an_install_of_before_the_add_on_once_and_a_second_start_changes_nothing() {
        let data = test_dir::TestDir::new("link-migrate");
        let old = data.join("shale").join("matrix");
        std::fs::create_dir_all(old.join("linkmig1")).unwrap();
        std::fs::write(old.join("linkmig1").join("store.sqlite3"), b"keys").unwrap();
        std::fs::write(old.join("accounts.json"), serde_json::json!({"accounts": [{"id": "linkmig1", "user_id": "@a:x.org", "device_id": "D", "homeserver": "https://x.org", "method": "oauth"}]}).to_string()).unwrap();
        let first = prepare_install(&data);
        assert_eq!(first.moved, ["linkmig1"]);
        let new = data.join("shale").join("addons").join(super::super::MATRIX);
        assert_eq!(std::fs::read(new.join("linkmig1").join("store.sqlite3")).unwrap(), b"keys", "the store moved by rename");
        assert!(!old.join("linkmig1").exists() && !old.join("accounts.json").exists(), "nothing is left to move");
        assert_eq!(super::super::accounts_file::records(&new).unwrap().iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["linkmig1"], "the add-on's list has the account");
        assert_eq!(prepare_install(&data), migrate::Report::default(), "a second start moves nothing");
        assert_eq!(super::super::accounts_file::records(&new).unwrap().len(), 1);
    }

    // spec: EXT-170
    #[test]
    fn ext_170_the_registry_gives_one_link_and_one_spool_per_add_on() {
        assert!(Arc::ptr_eq(&link_for("link-reg-a"), &link_for("link-reg-a")) && !Arc::ptr_eq(&link_for("link-reg-a"), &link_for("link-reg-b")));
        assert!(links().iter().any(|l| l.addon() == "link-reg-a"));
        // (`cargo test` runs the tests in one process: the window of a test does not serve what another test asked for)
        let served = || links().iter().any(|l| l.addon() == "link-reg-other");
        let ((asked, was_asked), (end, may_end)) = (std::sync::mpsc::channel(), std::sync::mpsc::channel::<()>());
        let other = std::thread::spawn(move || {
            link_for("link-reg-other");
            asked.send(()).unwrap();
            let _ = may_end.recv();
        });
        was_asked.recv().unwrap();
        assert!(!served(), "the test that asked for it runs");
        drop(end);
        other.join().unwrap();
        assert!(served(), "the test that asked for it ended, the next window serves its link from the first frame on");
        let dir = test_dir::TestDir::new("link-spool");
        let first = spool_for("link-spool-a", &dir.join("a")).unwrap();
        assert!(Arc::ptr_eq(&first, &spool_for("link-spool-a", &dir.join("elsewhere")).unwrap()), "the first folder is the add-on's");
    }
}
