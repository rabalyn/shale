//! The host side of the `matrix_env` suite (CHAT-240, EXT-183, DEV-005): the window's chat state (the archive, the vault, the composer, the day dividers, the
//! notification rules) drives a real [`ProtocolChatBackend`] and [`ProtocolChatSource`](super::source::ProtocolChatSource)s, which talk to the **built helper
//! `shale-source-matrix`** as a child process, started the way the app starts it: `AddonsApp`, the installer that finds the shipped helper, and on Linux the
//! launcher behind the connection broker and the sandbox (`BrokeredLauncher`, EXT-173, EXT-031). The servers are the real test stack of the homelab and the accounts
//! are the ones of `matrix-env.env`, as in the crate's own part of the suite (`crates/shale-addon-matrix/src/env_tests.rs`, which drives the helper's library in
//! process). Run both with `.forgejo/scripts/env-tests.sh run` (`SHALE_ENV_TESTS_SUITES=matrix_env`), which builds the helper first (`cargo build -p
//! shale-addon-matrix`); by hand:
//!
//! ```text
//! . ~/.config/shale-test/matrix-env.env
//! cargo build -p shale-addon-matrix        # the helper and its manifest
//! cargo test -- --ignored matrix_env --test-threads=1
//! ```
//!
//! A missing helper is a failure that names the command to build it, never a skip; without the test accounts the tests say SKIPPED, as the crate's part does. Every
//! test signs out the devices it made, also when it fails (`Signed`'s drop). The tests share one data folder for the run (the spool of an add-on is one for the run,
//! `spool_for`), and run on one test thread. DEV-130: they count rounds of the window's frame and never assert a time; the two minutes are only a guard against a hang.

#![cfg(test)]
#![cfg(target_os = "linux")]

use super::accounts_file::FileBook;
use super::backend::{BackendEnv, ProtocolChatBackend};
use super::broker::BrokeredLauncher;
use super::inbox::inbox_for;
use super::link::{spool_for, AddonLink};
use crate::chat::backend::{AccountCmd, AccountEvent, AccountRow, RealBackend};
use crate::chat::{ChatAccountEntry, ChatSource, ChatUpdate};
use crate::extension::app::testkit::linux;
use crate::extension::app::{shipped_dir, AddonsApp, Env as AppEnv, Launchers};
use crate::extension::launch::{work_dir, Launcher};
use crate::extension::package::installer::{installer, shipped_manifest_name, Kind};
use crate::extension::package::store::Store;
use crate::extension::supervise::Timing;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use test_dir::TestDir;
use url::Url;

// the headless browser of the crate's suite: the same file, with this module's `Url`
#[path = "../../../crates/shale-addon-matrix/src/headless.rs"]
mod headless;
use headless::HeadlessBrowser;

/// How long a sign-in through the real pages may take (a guard against a hang).
const SIGN_IN: Duration = Duration::from_secs(120);
/// The rounds of the window's frame that `listen` counts for a second: each waits for the next event for a tenth of a second at most (a bound for a round in which
/// nothing comes, which is what a test that looks at what did not happen is about, never a measure).
const ROUNDS_A_SECOND: u64 = 10;
const QUIET: Duration = Duration::from_millis(100);
/// How long a round waits for the next event when the test waits for something: the guard against a hang, the same two minutes as the tests'.
const GUARD: Duration = Duration::from_secs(120);

/// Starts the helper the way the app does on Linux: a child process behind the broker, in the sandbox.
struct Brokered {
    data_root: PathBuf,
}

impl Launchers for Brokered {
    fn launcher(&self, id: &str, helper: PathBuf, caps: shale_source_protocol::Capabilities) -> std::io::Result<Box<dyn Launcher>> {
        Ok(Box::new(BrokeredLauncher::new(id, helper, self.data_root.clone()).storage(caps.storage)))
    }
}

/// The data folder of the run: one for every test, since the spool of the add-on is one for the run (a folder with a short path, for the sockets of the broker).
fn data_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    static KEEP: Mutex<Option<TestDir>> = Mutex::new(None);
    ROOT.get_or_init(|| {
        let dir = TestDir::for_sockets("matrix-host-env");
        let path = dir.path().to_path_buf();
        *KEEP.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
        path
    })
}

/// The folder of the built helper: the one the host looks in for a shipped helper in a development build.
fn helper_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("the path of the test binary");
    let dir = shipped_dir(&exe, true);
    let helper = dir.join(linux().helper_name(super::MATRIX));
    let manifest = dir.join(shipped_manifest_name(super::MATRIX));
    assert!(helper.is_file() && manifest.is_file(), "the helper is not built: no {} and {}. Build it first: cargo build --locked -p shale-addon-matrix", helper.display(), manifest.display());
    dir
}

/// The timing of a run behind real connections: a heartbeat that a slow server cannot trip.
fn patient() -> Timing {
    Timing { heartbeat: Duration::from_secs(1), heartbeat_timeout: Duration::from_secs(60), ..super::testkit::quick() }
}

/// What the window's waker does here: counts the wake-ups of the helper's host, of the link, of the inbox and of the backend's workers, and lets a round that waits
/// for the next event go on at once. A round takes the count before it looks and waits for a change of it, so a wake-up between the look and the wait is not lost.
#[derive(Default)]
struct Wake {
    count: Mutex<u64>,
    changed: std::sync::Condvar,
}

impl Wake {
    fn count(&self) -> u64 {
        *self.count.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn waker(self: &Arc<Self>) -> crate::chat::Waker {
        let wake = Arc::clone(self);
        Arc::new(move || {
            *wake.count.lock().unwrap_or_else(|e| e.into_inner()) += 1;
            wake.changed.notify_all();
        })
    }

    /// Waits until the count is not `seen` any more, or `within` is over.
    fn wait_past(&self, seen: u64, within: Duration) {
        let guard = self.count.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self.changed.wait_timeout_while(guard, within, |c| *c == seen);
    }
}

/// Whom the next page of the account service signs in, and where the headless browser reports what went wrong.
struct People {
    person: Mutex<(String, String)>,
    problem: Mutex<Option<std::sync::mpsc::Sender<String>>>,
}

fn people() -> &'static People {
    static PEOPLE: OnceLock<People> = OnceLock::new();
    PEOPLE.get_or_init(|| People { person: Mutex::new((String::new(), String::new())), problem: Mutex::new(None) })
}

/// The test stack's names and the accounts, from the environment.
struct Env {
    server_name: String,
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

/// The stack of this run with the headless browser at work, or None (and a message) where the suite cannot run.
struct Stack {
    env: Env,
    problems: std::sync::mpsc::Receiver<String>,
}

impl Stack {
    fn up() -> Option<Stack> {
        let (Some(server_name), Some(_homeserver)) = (var("SHALE_MATRIX_TEST_SERVER_NAME"), var("SHALE_MATRIX_TEST_HOMESERVER")) else {
            eprintln!("SKIPPED: matrix_env needs SHALE_MATRIX_TEST_SERVER_NAME and SHALE_MATRIX_TEST_HOMESERVER (source ~/.config/shale-test/matrix-env.env): the chat was NOT tested against a real server");
            return None;
        };
        let account = |who: &str| var(&format!("SHALE_MATRIX_TEST_{who}_USER")).zip(var(&format!("SHALE_MATRIX_TEST_{who}_PASSWORD")));
        let (Some(alice), Some(bob)) = (account("ALICE"), account("BOB")) else {
            eprintln!("SKIPPED: matrix_env needs the test accounts of alice and bob in SHALE_MATRIX_TEST_*_USER and _PASSWORD: the chat was NOT tested against a real server");
            return None;
        };
        if !HeadlessBrowser::available() {
            eprintln!("SKIPPED: matrix_env needs curl for its headless browser: the chat was NOT tested against a real server");
            return None;
        }
        let (problem, problems) = std::sync::mpsc::channel();
        *people().problem.lock().unwrap() = Some(problem);
        *people().person.lock().unwrap() = alice.clone();
        Some(Stack { env: Env { server_name, alice, bob }, problems })
    }

    fn as_user(&self, user: &(String, String)) {
        *people().person.lock().unwrap() = user.clone();
    }

    /// Sign `user` in (their ID is the target unless `target` says otherwise) and wait for the end. Panics with the
    /// reason when it fails, and with the headless browser's own message when that failed first.
    fn sign_in(&self, signed: &mut Signed, user: &(String, String), target: Option<&str>, legacy: bool) -> AccountRow {
        self.as_user(user);
        let target = target.map(str::to_string).unwrap_or_else(|| self.env.user_id(user));
        signed.backend.account(AccountCmd::SignIn { target, legacy });
        let deadline = Instant::now() + SIGN_IN;
        while Instant::now() < deadline {
            if let Ok(problem) = self.problems.try_recv() {
                panic!("the headless browser: {problem}");
            }
            signed.round();
            while let Some(event) = signed.events.pop_front() {
                match event {
                    AccountEvent::SignedIn { account, restored: false } => {
                        signed.accounts.push(account.id.clone());
                        return account;
                    }
                    AccountEvent::Failed { message, .. } => panic!("the sign-in failed: {message}"),
                    _ => {}
                }
            }
        }
        panic!("the sign-in did not end in {SIGN_IN:?}");
    }
}

/// The window's side of a test: the add-on's host and helper (`AddonsApp`), the backend and the sources of the accounts signed in through it. Dropping it signs
/// the accounts out on the server (a failed test too).
struct Signed {
    app: AddonsApp,
    link: Arc<AddonLink>,
    enabled: Vec<String>,
    wake: Arc<Wake>,
    backend: ProtocolChatBackend,
    sources: HashMap<String, Box<dyn ChatSource>>,
    accounts: Vec<String>,
    events: VecDeque<AccountEvent>,
}

impl Signed {
    fn open(_dir: &TestDir) -> Signed {
        let data = data_root().to_path_buf();
        let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), env!("CARGO_PKG_VERSION"), helper_dir());
        let app = AddonsApp::new(AppEnv { installer, launchers: Box::new(Brokered { data_root: data.clone() }), allow_experimental: true, timing: patient(), data_root: data.clone(), index_save_every: Duration::ZERO });
        let dir = work_dir(&data, super::MATRIX);
        let wake = Arc::new(Wake::default());
        let link = Arc::new(AddonLink::new(super::MATRIX));
        link.set_waker(wake.waker());
        let inbox = inbox_for(super::MATRIX);
        inbox.set_waker(wake.waker());
        let env = BackendEnv {
            addon: super::MATRIX.to_string(),
            link: link.clone(),
            inbox,
            spool: spool_for(super::MATRIX, &crate::extension::launch::exchange_dir(&data, super::MATRIX)).expect("the spool"),
            book: Arc::new(FileBook::new(dir.clone())),
            // what a person does with the address of the sign-in: the headless browser, on a thread of its own, since the listener waits in the backend's worker
            open_url: Arc::new(|url: &str| {
                let ((user, password), problem) = (people().person.lock().unwrap().clone(), people().problem.lock().unwrap().clone());
                let url = url.to_string();
                std::thread::spawn(move || {
                    if let Err(message) = HeadlessBrowser::new(&user, &password).visit(&url) {
                        if let Some(problem) = problem {
                            let _ = problem.send(message);
                        }
                    }
                });
                Ok(())
            }),
            wake: wake.waker(),
            browser_wait: SIGN_IN,
            dir,
        };
        let backend = ProtocolChatBackend::new(env);
        Signed { app, link, enabled: vec![super::MATRIX.to_string()], wake, backend, sources: HashMap::new(), accounts: Vec::new(), events: VecDeque::new() }
    }

    /// One frame of the window: what the add-on's host sends goes to the inbox, the helper is started or stopped as the link asked.
    fn pump(&mut self) {
        let waker = self.wake.waker();
        self.app.pump(&self.enabled);
        let _ = self.app.tick(&self.enabled);
        self.app.serve_chat(&self.link, &self.enabled, &waker);
    }

    /// One round: a frame, the events of the accounts, and the updates of every source. A round that brings nothing waits for the next wake-up (`within` at most).
    fn round_for(&mut self, within: Duration) -> Vec<(String, ChatUpdate)> {
        let seen = self.wake.count();
        self.pump();
        self.events.extend(self.backend.poll_accounts());
        let mut got = Vec::new();
        for (account, source) in &mut self.sources {
            for update in source.poll() {
                got.push((account.clone(), update));
            }
        }
        if got.is_empty() && self.events.is_empty() {
            self.wake.wait_past(seen, within);
        }
        got
    }

    fn round(&mut self) -> Vec<(String, ChatUpdate)> {
        self.round_for(GUARD)
    }

    /// A command of the account that failed is a failure of the test, with its words.
    fn assert_no_failure(&mut self) {
        while let Some(event) = self.events.pop_front() {
            if let AccountEvent::Failed { message, .. } = event {
                panic!("a command failed: {message}");
            }
        }
    }

    /// The chat of the account comes up: its source (the helper opens the account when the first command comes).
    fn chat_start(&mut self, account: &str) {
        let entry = self.entry_of(account);
        let source = self.backend.connect(&entry);
        self.sources.insert(account.to_string(), source);
    }

    fn entry_of(&self, account: &str) -> ChatAccountEntry {
        let row = crate::extension::chat::accounts_file::records(&work_dir(data_root(), super::MATRIX))
            .expect("the add-on's list of accounts")
            .into_iter()
            .find(|r| r.id == account)
            .unwrap_or_else(|| panic!("no account {account} in the add-on's list"));
        ChatAccountEntry { id: row.id, user_id: row.user_id, homeserver: row.homeserver, display_name: "env".into(), ..Default::default() }
    }

    /// Sign an account out (as the test's subject) and wait for the answer.
    fn sign_out(&mut self, account: &str) {
        // the watcher of the folder has nothing against what a real library keeps there (EXT-493)
        let manifest: shale_source_protocol::Manifest = toml::from_str(include_str!("../../../crates/shale-addon-matrix/manifest.toml")).expect("the manifest");
        let found = crate::extension::watch::findings(&work_dir(data_root(), super::MATRIX), &manifest.storage.expect("[storage]"));
        assert_eq!(found, (None, Vec::new()), "what the watcher finds in the folder of a signed-in account");
        self.backend.account(AccountCmd::SignOut { account: account.to_string() });
        let deadline = Instant::now() + SIGN_IN;
        while Instant::now() < deadline {
            self.round();
            while let Some(event) = self.events.pop_front() {
                match event {
                    AccountEvent::SignedOut(_) => {
                        self.sources.remove(account);
                        self.accounts.retain(|a| a != account);
                        return;
                    }
                    AccountEvent::Failed { message, .. } => panic!("the sign-out failed: {message}"),
                    _ => {}
                }
            }
        }
        panic!("the sign-out did not end in {SIGN_IN:?}");
    }

    /// Take in the chat's updates until `done` says so (panics after two minutes, with what the chat said).
    fn watch(&mut self, w: &mut Watch, what: &str, mut done: impl FnMut(&Watch) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !done(w) {
            assert!(Instant::now() < deadline, "waited two minutes for {what}; errors: {:?}; info: {:?}", w.errors, w.info);
            self.step(w);
        }
    }

    /// Take in the next updates of the chat.
    fn step(&mut self, w: &mut Watch) {
        for (_, update) in self.round() {
            w.take(update);
        }
        self.assert_no_failure();
    }

    fn chat(&mut self, account: &str, command: crate::chat::ChatCommand) {
        self.sources.get_mut(account).unwrap_or_else(|| panic!("no chat of {account} is started")).command(command);
    }
}

impl Drop for Signed {
    fn drop(&mut self) {
        for account in std::mem::take(&mut self.accounts) {
            self.backend.account(AccountCmd::SignOut { account });
            // the answer decides nothing here: the test's own result is the one that counts
            let deadline = Instant::now() + SIGN_IN;
            while Instant::now() < deadline {
                self.round();
                if self.events.drain(..).any(|e| matches!(e, AccountEvent::SignedOut(_) | AccountEvent::Failed { .. })) {
                    break;
                }
            }
        }
    }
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
            ChatUpdate::Identified { update, .. } => self.take(*update),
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
            ChatUpdate::Queued { .. } => self.queued += 1,
            ChatUpdate::FileQueued { name, .. } => self.files_queued.push(name),
            ChatUpdate::FileNotSent { name, why, .. } => self.files_refused.push((name, why)),
            ChatUpdate::UploadLimit(limit) => self.upload_limit = Some(limit),
            ChatUpdate::Held { .. } => {}
            // a notice of an earlier connection, and a command the add-on stopped before it answered: what the inside says
            ChatUpdate::Earlier(inner) | ChatUpdate::Unanswered(inner) => self.take(*inner),
            // the end of a connection says nothing of what the account holds; the tests that restart the add-on look at the notices that follow it
            ChatUpdate::ConnectionOver { .. } | ChatUpdate::StoredIds { .. } => {}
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

    fn trust(&mut self, account: &str, cmd: crate::chat::trust::TrustCmd) {
        self.chat(account, crate::chat::ChatCommand::Trust(cmd));
    }
}

/// What the seeder says a message of a room said.
fn said(seed: &serde_json::Value, room: &str, key: &str) -> String {
    seed["rooms"][room]["events"][key]["body"].as_str().unwrap_or_else(|| panic!("the manifest has no {room}/{key}")).to_string()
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
                    // (the stderr reader may still be draining the pipe: what it has is told)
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
    fn new(tag: &str, alice: &AccountRow, rooms: &[&str]) -> Archive {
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
    fn pump(&mut self, signed: &mut Signed, w: &Watch) {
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
    alice: AccountRow,
    bob: AccountRow,
    wa: Watch,
    wb: Watch,
}

impl Duo {
    fn up(stack: &Stack, dir: &TestDir) -> Duo {
        let mut signed = Signed::open(dir);
        let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
        let bob = stack.sign_in(&mut signed, &stack.env.bob, None, false);
        for id in [&alice.id, &bob.id] {
            signed.chat_start(id);
        }
        let mut duo = Duo { signed, alice, bob, wa: Watch::default(), wb: Watch::default() };
        duo.until("both connections", |a, b| a.syncing() && b.syncing());
        duo
    }

    /// Take in the next updates of either account's chat.
    fn step(&mut self) {
        self.step_for(GUARD);
    }

    fn step_for(&mut self, within: Duration) {
        let (a, b) = (self.alice.id.clone(), self.bob.id.clone());
        for (account, update) in self.signed.round_for(within) {
            if account == a {
                self.wa.take(update);
            } else if account == b {
                self.wb.take(update);
            }
        }
        self.signed.assert_no_failure();
    }

    /// Updates until `done` says so (two minutes at most).
    fn until(&mut self, what: &str, mut done: impl FnMut(&Watch, &Watch) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        while !done(&self.wa, &self.wb) {
            assert!(Instant::now() < deadline, "waited two minutes for {what}; alice: {:?} {:?}; bob: {:?} {:?}", self.wa.errors, self.wa.info, self.wb.errors, self.wb.info);
            self.step();
        }
    }

    /// Take in updates for a number of rounds (ten for each of `seconds`; a round ends at the next event, or after a tenth of a second when nothing comes: nothing is expected, the test looks at what did not happen).
    fn listen(&mut self, seconds: u64) {
        for _ in 0..seconds * ROUNDS_A_SECOND {
            self.step_for(QUIET);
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

impl Duo {
    /// Run the archive's rounds of Alice's account, taking in the updates of both accounts between them, until `done` says so.
    fn drive(&mut self, a: &mut Archive, what: &str, mut done: impl FnMut(&Archive, &Watch) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            a.pump(&mut self.signed, &self.wa);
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
    let prepared = attach::prepare(&vault.root, cand, &CheckEnv { private_folders: vec![], archive_folder: "Chat".into() }, crate::personal_data::KnownSource::empty(), attach::FALLBACK_CAP, &no).unwrap();
    let bytes = attach::read_confirmed(&vault.root, cand, &prepared, attach::FALLBACK_CAP, &no).unwrap_or_else(|e: ReadError| panic!("{e:?}"));
    let file = crate::chat::FileOut { name: cand.name.clone(), mime: cand.mime.clone(), bytes: std::sync::Arc::new(bytes) };
    (crate::chat::ChatCommand::SendFile { room: room.to_string(), file }, prepared)
}

/// The event of a timeline that carries a file of this name.
fn file_event(events: Vec<crate::chat::EventItem>, name: &str) -> Option<crate::chat::EventItem> {
    events.into_iter().find(|e| matches!(&e.content, crate::chat::Content::Message(m) if m.attachment.as_ref().is_some_and(|a| a.name == name)))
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

/// The reactions of a message in a timeline: key and how many.
fn reactions_of(events: Vec<crate::chat::EventItem>, event: &str) -> Vec<(String, usize, bool)> {
    events.into_iter().find(|e| e.event_id == event).map(|e| e.reactions.into_iter().map(|r| (r.key, r.senders.len(), r.own)).collect()).unwrap_or_default()
}

// spec: CHAT-439, CHAT-322
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
fn matrix_env_archive_the_messages_a_new_device_could_not_read_get_their_text_when_the_recovery_key_unlocks_the_history() {
    use crate::chat::trust::{Recover, TrustCmd};
    use crate::chat::{ChatCommand, Content};
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let Some(key) = alice_recovery_key() else { return };
    let dir = TestDir::new("matrix-env-archive-keys");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.chat_start(&alice.id);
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

// spec: CHAT-438, CHAT-440, CHAT-441
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
fn matrix_env_archive_an_edit_and_a_deletion_of_a_message_no_timeline_holds_reach_its_note() {
    use crate::chat::{ChatCommand, Content};
    let Some(stack) = Stack::up() else { return };
    let Some(tool) = seed_tool() else { return };
    let dir = TestDir::new("matrix-env-archive-follow");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.chat_start(&alice.id);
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

// spec: CHAT-509, CHAT-510, CHAT-515, CHAT-503
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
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
// spec: CHAT-511, EXT-183
// spec: CHAT-511
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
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

// spec: CHAT-533, CHAT-538
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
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
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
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

// spec: CHAT-524, CHAT-527, CHAT-528
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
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
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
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
        (c.clone(), attach::prepare(&vault.root, c, &env, crate::personal_data::KnownSource::empty(), attach::FALLBACK_CAP, &no).unwrap())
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
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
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

// spec: CHAT-538, CHAT-405, CHAT-408, CHAT-410
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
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

// spec: CHAT-163, CHAT-154
#[test]
#[ignore = "needs the Matrix test stack on the homelab (src/extension/chat/env_tests.rs)"]
fn matrix_env_chat_alice_sees_a_day_divider_before_every_day_of_the_group_room_and_its_thread() {
    use crate::chat::{ChatCommand, Pagination, TimelineId, TimelineItem};
    use crate::time as t;
    let Some(stack) = Stack::up() else { return };
    let Some(seed) = seed_manifest() else { return };
    let dir = TestDir::new("matrix-env-chat-days");
    let mut signed = Signed::open(&dir);
    let alice = stack.sign_in(&mut signed, &stack.env.alice, None, false);
    signed.chat_start(&alice.id);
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
