//! What the end-to-end tests of the Zammad add-on share (EXT-109): the add-on of the `shale-addon-zammad` crate runs **in process**
//! over the in-process transport (EXT-008) behind a real [`AddonsApp`], with the account in the host's settings, its token in the
//! keyring, a temporary vault and the pretend Zammad of the crate answering on a socket of this computer. The host's own
//! `http/request` (the real connection service of EXT-062, with the credentials it adds) is what reaches that socket, so the
//! whole way is the one of the app: scheduler, `sync` request, the add-on's requests, `vault/propose`, the host's merge and write.

#![cfg(test)]

use crate::extension::accounts::{model, Account};
use crate::extension::app::grant::WriteGrant;
use crate::extension::app::scheduler::Done;
use crate::extension::app::testkit::{linux, quick, wait_for, waker, VERSION};
use crate::extension::app::{AddonsApp, Env, Launchers};
use crate::extension::launch::{work_dir, InProcessLauncher, Launcher};
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::store::Store;
use crate::extension::services::propose::Outcome;
use crate::extension::supervise::Timing;
use crate::http_curl::tests::{has_curl, mock_http_with};
use crate::vault::Vault;
use serde_json::{json, Map, Value};
use shale_addon_zammad::fake_server::FakeZammad;
use shale_source_protocol::{Capabilities, Header, HttpRequest};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use test_dir::TestDir;

/// The token the pretend Zammad accepts.
pub(crate) use shale_addon_zammad::fake_server::TOKEN;

/// The id and name of the account of the tests: the `zammad-account` of its notes, as the accounts of today are named.
pub(crate) const ACCOUNT: &str = "Work";

/// The folder of the account's notes below the addons folder, as today's accounts have it (ZAM-045).
pub(crate) const FOLDER: &str = "Zammad-Tickets";

/// The folder of the contacts below the addons folder, as today's contacts book has it (ZAM-060).
pub(crate) const CONTACTS: &str = "Zammad-Kontakte";

/// The timing of the tests of the units, with a heartbeat that a run behind a real connection cannot trip.
pub(crate) fn patient() -> Timing {
    Timing { heartbeat: Duration::from_secs(1), heartbeat_timeout: Duration::from_secs(60), ..quick() }
}

/// The part of the name of a conflict copy (EXT-098): it is never the note of a ticket.
pub(crate) const MY_EDIT: &str = " (my edit ";

/// Launches the add-on of the crate inside this process.
pub(crate) struct InProcess {
    pub(crate) data_root: PathBuf,
}

impl Launchers for InProcess {
    fn launcher(&self, id: &str, _helper: PathBuf, _caps: Capabilities) -> io::Result<Box<dyn Launcher>> {
        let dir = work_dir(&self.data_root, id);
        Ok(Box::new(InProcessLauncher::new(move |mut end| {
            let _ = std::fs::create_dir_all(&dir);
            let _ = shale_addon_zammad::server::serve(&mut end, &dir);
        })))
    }
}

fn unbase64(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0u32);
    for v in text.bytes().filter_map(value) {
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

/// One request that reached the socket, answered by the pretend Zammad as the real server would: the status, the extra header lines
/// and the body (as text: the files of the tests are plain text).
fn answer(zammad: &Mutex<FakeZammad>, method: &str, path: &str, headers: &str) -> (u16, String, String) {
    let headers: Vec<Header> = headers.lines().filter_map(|l| l.split_once(':')).map(|(n, v)| Header { name: n.trim().to_string(), value: v.trim().to_string() }).collect();
    let request = HttpRequest { account: ACCOUNT.into(), method: method.into(), url: format!("http://zammad.test{path}"), headers, body: None, follow: true, to_blob: false, from_input: None, from_output: None, tail_bytes: None };
    let reply = zammad.lock().unwrap_or_else(|e| e.into_inner()).handle(&request);
    match reply {
        Ok(r) => {
            let extra: String = r.headers.iter().filter(|h| !h.name.eq_ignore_ascii_case("content-type")).map(|h| format!("{}: {}\r\n", h.name, h.value)).collect();
            (r.status, extra, String::from_utf8_lossy(&unbase64(&r.body_base64)).into_owned())
        }
        Err(e) => (502, String::new(), e),
    }
}

/// The request of the pretend server that a test holds (`Rig::hold`): the text its path holds, and how it tells the test it arrived and is let go.
type Slot = Option<(String, Sender<()>, Receiver<()>)>;

/// The slot of the hold, shared with the thread of the pretend server.
type Held = Arc<Mutex<Slot>>;

/// The first request whose path holds the text of the hold waits here, after it told the test that it arrived, until the test lets it go (or drops its
/// [`Hold`]). The pretend server answers one request at a time, so everything behind it waits too.
fn wait_if_held(held: &Mutex<Slot>, path: &str) {
    let taken = {
        let mut slot = held.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(text, _, _)| path.contains(text.as_str())) {
            slot.take()
        } else {
            None
        }
    };
    if let Some((_, arrived, release)) = taken {
        let _ = arrived.send(());
        let _ = release.recv();
    }
}

/// A request of the pretend server that is held until the test lets it go (EXT-410): the add-on waits for Zammad while the test changes the vault.
pub(crate) struct Hold {
    arrived: Receiver<()>,
    release: Sender<()>,
}

impl Hold {
    /// Waits until the request is at the server: the add-on is waiting for the answer.
    pub(crate) fn arrived(&self) {
        self.arrived.recv_timeout(Duration::from_secs(60)).expect("the held request reached the server");
    }

    /// Lets the request go: the server answers it.
    pub(crate) fn release(self) {
        let _ = self.release.send(());
    }
}

/// The keyring is one for the whole process and every rig names its token `zammad/Work/token`: a test that removes its account clears
/// the entry of the account of every other rig that runs at that moment (its sync then finds no token and writes nothing). So the rigs
/// take turns, one test at a time for as long as a rig lives.
static TURN: Mutex<()> = Mutex::new(());

thread_local! {
    /// How many rigs this thread (one test) holds: a test with two rigs takes the turn once.
    static HELD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A turn of a rig: the lock for the first rig of a test, nothing for the others of the same test.
struct Turn {
    _guard: Option<MutexGuard<'static, ()>>,
}

impl Turn {
    fn take() -> Turn {
        let first = HELD.with(|h| h.replace(h.get() + 1)) == 0;
        Turn { _guard: first.then(|| TURN.lock().unwrap_or_else(|e| e.into_inner())) }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        HELD.with(|h| h.set(h.get() - 1));
    }
}

/// The add-on, its host and its vault.
pub(crate) struct Rig {
    _turn: Turn,
    pub(crate) app: AddonsApp,
    pub(crate) vault: Vault,
    pub(crate) root: PathBuf,
    pub(crate) data: PathBuf,
    pub(crate) zammad: Arc<Mutex<FakeZammad>>,
    pub(crate) base: String,
    /// `[addons]` of the settings: the account lives here
    pub(crate) addons: Map<String, Value>,
    pub(crate) grants: BTreeMap<String, WriteGrant>,
    pub(crate) enabled: Vec<String>,
    /// the settings of the vault: the address books of the person (EXT-114), which name the folder of the contacts
    pub(crate) settings: crate::vault_state::VaultSettings,
    /// what the host wrote at the last `sync`
    pub(crate) written: Vec<Outcome>,
    /// the request of the pretend server that a test holds, if any
    held: Held,
    dir: TestDir,
}

impl Rig {
    /// The add-on installed from the manifest of the crate, started, with the account `Work` (one query for everything, folder
    /// `Zammad-Tickets`) and a grant to write; `None` when this computer has no `curl`, which the host's connection service needs.
    pub(crate) fn new(tag: &str) -> Option<Rig> {
        if !has_curl() {
            return None;
        }
        let turn = Turn::take();
        let dir = TestDir::new(&format!("addon-zammad-{tag}"));
        let (data, shipped, root) = (dir.join("data"), dir.join("shipped"), dir.join("vault"));
        for d in [&shipped, &root] {
            std::fs::create_dir_all(d).unwrap();
        }
        let program = data.join("shale").join("addon-programs").join("zammad").join(shale_addon_zammad_version());
        std::fs::create_dir_all(&program).unwrap();
        std::fs::write(program.join(linux().helper_name("zammad")), b"#!/bin/sh\n").unwrap();
        std::fs::write(program.join("manifest.toml"), shale_addon_zammad::MANIFEST).unwrap();
        std::fs::write(data.join("shale").join("addons-state.json"), format!("{{\"index_version\": 3, \"installed\": {{\"zammad\": \"{}\"}}}}", shale_addon_zammad_version())).unwrap();
        let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
        let app = AddonsApp::new(Env { installer, launchers: Box::new(InProcess { data_root: data.clone() }), allow_experimental: true, timing: patient(), data_root: data.clone(), index_save_every: Duration::ZERO });

        let zammad = Arc::new(Mutex::new(FakeZammad::new()));
        let served = Arc::clone(&zammad);
        let held: Held = Arc::new(Mutex::new(None));
        let gate = Arc::clone(&held);
        let (base, _server) = mock_http_with(usize::MAX, move |method, path, headers, _body| {
            wait_if_held(&gate, path);
            answer(&served, method, path, headers)
        });

        let mut addons = Map::new();
        let schema = app.manifest("zammad").and_then(|m| m.account_schema).expect("the manifest of the add-on has an account schema");
        let mut account = Account::new(&schema);
        account.id = ACCOUNT.to_string();
        account.name = ACCOUNT.to_string();
        account.url = base.clone();
        account.folder = FOLDER.to_string();
        account.values.insert("queries".into(), json!([{"name": "all", "text": "*", "paused": false}]));
        model::upsert(&mut addons, "zammad", account);
        assert!(crate::secrets::set_addon_secret("zammad", ACCOUNT, "token", TOKEN), "the token goes into the keyring of the tests");

        let mut rig = Rig {
            _turn: turn,
            app,
            vault: Vault::open(&root).unwrap(),
            root,
            data,
            zammad,
            base,
            addons,
            grants: BTreeMap::from([("zammad".to_string(), WriteGrant { folders: vec!["addons".into()] })]),
            enabled: vec!["zammad".to_string()],
            settings: crate::vault_state::VaultSettings::default(),
            written: Vec::new(),
            held,
            dir,
        };
        rig.app.bind_vault(Some(&rig.root), "addons");
        rig.app.start("zammad", &rig.enabled, &waker()).unwrap();
        rig.app.sync_accounts(&rig.addons, &[], &rig.settings);
        Some(rig)
    }

    /// Changes the account's values (the queries, the cap of a file, the threshold of the question) and tells the add-on.
    pub(crate) fn set_account(&mut self, f: impl FnOnce(&mut Account)) {
        let mut account = model::read(&self.addons, "zammad").remove(0);
        f(&mut account);
        model::upsert(&mut self.addons, "zammad", account);
        self.app.sync_accounts(&self.addons, &[], &self.settings);
    }

    /// The address books of the vault (the person's own and the contacts' book) and tells the add-on, which writes its contacts in the
    /// folder of the book of its kind (EXT-114).
    pub(crate) fn set_books(&mut self, books: Vec<crate::vault_state::AddressBook>) {
        self.settings.address_books = books;
        self.app.sync_accounts(&self.addons, &[], &self.settings);
    }

    /// The first request of the pretend server whose path holds `path` is held until the returned [`Hold`] lets it go (EXT-410).
    pub(crate) fn hold(&self, path: &str) -> Hold {
        let ((arrived_tx, arrived), (release, release_rx)) = (channel(), channel());
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = Some((path.to_string(), arrived_tx, release_rx));
        Hold { arrived, release }
    }

    /// A folder for a second vault, in the folder of the rig (removed with it).
    pub(crate) fn other_vault(&self, name: &str) -> PathBuf {
        let root = self.dir.join(name);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    /// A second account `id` of the add-on on the same pretend server, with its own folder and its token in the keyring.
    pub(crate) fn add_account(&mut self, id: &str, folder: &str) {
        let schema = self.app.manifest("zammad").and_then(|m| m.account_schema).expect("the manifest of the add-on has an account schema");
        let mut account = Account::new(&schema);
        account.id = id.to_string();
        account.name = id.to_string();
        account.url = self.base.clone();
        account.folder = folder.to_string();
        account.values.insert("queries".into(), json!([{"name": "all", "text": "*", "paused": false}]));
        model::upsert(&mut self.addons, "zammad", account);
        assert!(crate::secrets::set_addon_secret("zammad", id, "token", TOKEN), "the token goes into the keyring of the tests");
        self.app.sync_accounts(&self.addons, &[], &self.settings);
    }

    /// Runs `f` on the pretend server.
    pub(crate) fn server<T>(&self, f: impl FnOnce(&mut FakeZammad) -> T) -> T {
        f(&mut self.zammad.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// One sync of the account by hand: the scheduler asks, the add-on runs, and the host writes the notes that were proposed.
    pub(crate) fn run(&mut self, confirmed: bool) -> Done {
        self.app.sync_now(&self.addons, "zammad", ACCOUNT, &self.root, confirmed, &crate::extension::app::RunEnv { enabled: &self.enabled, waker: &waker() }).unwrap();
        self.finish()
    }

    /// Waits for the run that is going to end and writes the notes it proposed (on this thread, which owns the vault, EXT-057).
    pub(crate) fn finish(&mut self) -> Done {
        let mut done = None;
        wait_for("the sync to end", || {
            done = self.app.poll_syncs().pop();
            done.is_some()
        });
        self.written = self.app.settle_proposals(&mut self.vault, &self.grants).into_iter().map(|(_, o)| o).collect();
        done.unwrap()
    }

    /// The person's answer to the question of a big first sync.
    pub(crate) fn answer(&mut self, yes: bool) {
        self.app.answer_sync(&self.addons, "zammad", ACCOUNT, yes, Some(&self.root), &crate::extension::app::RunEnv { enabled: &self.enabled, waker: &waker() }).unwrap();
    }

    /// The last result of the account as its row in Settings → Add-ons shows it (ZAM-035).
    pub(crate) fn result_line(&mut self) -> Option<String> {
        let view = self.app.accounts_view(&self.addons, Some(&self.root), "test-computer");
        view.into_iter().find(|a| a.id == "zammad").and_then(|a| a.rows.into_iter().next()).and_then(|r| r.result)
    }

    /// Starts a sync and says why it did not start (the folder of the account is checked first, ZAM-045).
    pub(crate) fn try_start(&mut self) -> Result<(), String> {
        self.app.sync_now(&self.addons, "zammad", ACCOUNT, &self.root, true, &crate::extension::app::RunEnv { enabled: &self.enabled, waker: &waker() })
    }

    /// The notes of the account with their text, by vault path.
    pub(crate) fn all_notes(&self) -> BTreeMap<String, String> {
        notes(&self.root, &self.folder())
    }

    /// The contact notes of the account with their text, by vault path (ZAM-061).
    pub(crate) fn contacts(&self) -> BTreeMap<String, String> {
        notes(&self.root, &self.root.join("addons").join(CONTACTS))
    }

    /// The contact notes below the folder `folder` of the addons folder (a book that has another folder than the default), by vault path.
    pub(crate) fn contacts_below(&self, folder: &str) -> BTreeMap<String, String> {
        notes(&self.root, &self.root.join("addons").join(folder))
    }

    /// Replaces the note at vault path `rel` by `text`, as the person does in an editor.
    pub(crate) fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.root.join(rel), text).unwrap();
    }

    /// Makes a note of the person's own at vault path `rel`, with its folder.
    pub(crate) fn write_new(&self, rel: &str, text: &str) {
        let path = self.root.join(rel);
        std::fs::create_dir_all(path.parent().expect("a note has a folder")).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A sync the person has said yes to.
    pub(crate) fn sync(&mut self) -> Done {
        self.run(true)
    }

    /// The folder of the account's notes.
    pub(crate) fn folder(&self) -> PathBuf {
        self.root.join("addons").join(FOLDER)
    }

    /// Every file below the folder of the notes, vault-relative with `/`, in order (the notes in their month folders and the files of
    /// the tickets in `data/`).
    pub(crate) fn files(&self) -> Vec<String> {
        files_below(&self.root, &self.folder())
    }

    /// The text of the note of ticket `id`.
    pub(crate) fn note(&self, id: u64) -> String {
        notes(&self.root, &self.folder()).into_iter().find(|(p, t)| !p.contains(MY_EDIT) && has_id(t, id)).unwrap_or_else(|| panic!("no note for ticket {id}")).1
    }
}

/// The version the manifest of the crate declares.
fn shale_addon_zammad_version() -> String {
    toml::from_str::<shale_source_protocol::Manifest>(shale_addon_zammad::MANIFEST).expect("the manifest of the add-on reads").version
}

pub(crate) fn has_id(text: &str, id: u64) -> bool {
    text.lines().take(40).any(|l| l == format!("zammad-id: {id}"))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            walk(&e.path(), out);
        } else {
            out.push(e.path());
        }
    }
}

/// Every file below `dir`, as a vault path (`/` on every system, DEV-049), in name order.
pub(crate) fn files_below(root: &Path, dir: &Path) -> Vec<String> {
    let mut all = Vec::new();
    walk(dir, &mut all);
    let mut names: Vec<String> = all.iter().map(|p| crate::vault::rel_to_string(p.strip_prefix(root).unwrap())).collect();
    names.sort();
    names
}

/// The notes below `dir` (the `data/` folder of the files left out) with their text, by vault path.
pub(crate) fn notes(root: &Path, dir: &Path) -> BTreeMap<String, String> {
    let mut all = Vec::new();
    walk(dir, &mut all);
    all.into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "md") && !p.strip_prefix(dir).unwrap().starts_with(crate::addons::layout::DATA_DIR))
        .map(|p| (crate::vault::rel_to_string(p.strip_prefix(root).unwrap()), std::fs::read_to_string(&p).unwrap()))
        .collect()
}

/// The tickets of the tests: `n` tickets with one customer article each, every third tagged `vpn`, as the tests of the built-in sync had
/// them (the golden files were made from the same data).
pub(crate) trait Seed {
    fn ticket(&mut self, id: u64, title: &str, state: &str, updated_at: &str, tags: &[&str]);
    fn article(&mut self, ticket: u64, article: Value);
    fn user(&mut self, id: u64, user: Value);
    fn patch(&mut self, id: u64, f: &mut dyn FnMut(&mut Value));
}

impl Seed for FakeZammad {
    fn ticket(&mut self, id: u64, title: &str, state: &str, updated_at: &str, tags: &[&str]) {
        self.add_ticket(id, title, state, updated_at, tags);
    }
    fn article(&mut self, ticket: u64, article: Value) {
        self.add_article(ticket, article);
    }
    fn user(&mut self, id: u64, user: Value) {
        self.users.insert(id, user);
    }
    fn patch(&mut self, id: u64, f: &mut dyn FnMut(&mut Value)) {
        f(self.tickets.iter_mut().find(|t| t["id"] == id).expect("a ticket of that id"));
    }
}

/// Tickets `1..=n`, each with one article of a customer, owner 7 (Julia Agent) and customer 5 (Max Mustermann). The users have a creation time:
/// without one a contact note goes to the month it is first written in, which would put the golden files at the month they were made in.
pub(crate) fn seed(s: &mut dyn Seed, n: u64) {
    for id in 1..=n {
        s.ticket(id, &format!("Ticket {id} about printers"), if id % 2 == 0 { "closed" } else { "open" }, "2026-11-28T08:00:00.000Z", if id % 3 == 0 { &["vpn"] } else { &[] });
        s.patch(id, &mut |t| {
            t["owner_id"] = json!(7);
            t["customer_id"] = json!(5);
            t["created_at"] = json!("2026-11-01T10:00:00.000Z");
        });
        s.article(
            id,
            json!({"id": id * 100, "ticket_id": id, "type": "email", "sender": "Customer", "internal": false, "from": "Max Mustermann <max@kunde.example>", "to": "support@example.com",
            "subject": format!("Ticket {id}"), "content_type": "text/plain", "body": format!("Hello from ticket {id}"), "created_at": "2026-11-01T10:00:00.000Z", "created_by": "max", "attachments": []}),
        );
    }
    s.user(7, json!({"id": 7, "firstname": "Julia", "lastname": "Agent", "login": "julia", "created_at": "2026-09-15T08:00:00.000Z"}));
    s.user(5, json!({"id": 5, "firstname": "Max", "lastname": "Mustermann", "login": "max@kunde.example", "created_at": "2026-09-15T09:00:00.000Z"}));
}

/// Gives ticket `id` a new state and a time of its own (`tick` makes each change later than the one before).
pub(crate) fn touch(s: &mut dyn Seed, id: u64, tick: u32, state: &str) {
    s.patch(id, &mut |t| {
        t["state"] = json!(state);
        t["updated_at"] = json!(format!("2026-11-28T09:{tick:02}:00.000Z"));
    });
}

/// The notes with the address of the server that made them replaced and the time of day of the headings (which is in the zone of the computer
/// that ran the sync) left out, so that notes of two servers or of two computers can be compared (`zammad-url` is the only place the
/// address is written to, but `zammad-hash` is the fingerprint of the owned text that holds it and the headings, so the fingerprint is
/// made again from the text with the common address: it is still the fingerprint of the owned text, and a different one for a text that differs).
pub(crate) fn same_server(notes: BTreeMap<String, String>, base: &str) -> BTreeMap<String, String> {
    notes.into_iter().map(|(path, text)| (path, rehash(&without_host_dates(&without_clock(&text.replace(base, "http://zammad.test")))))).collect()
}

/// The text without the dates the host stamps on a note an add-on makes (VAULT-069, VAULT-070): the `modified:` line of the front matter, and the
/// `created:` of a person, which the host takes from the month folder. The built-in Zammad, whose notes the golden files hold, wrote neither. A
/// ticket's own `created:` and `updated:` stay in the comparison.
fn without_host_dates(text: &str) -> String {
    // (and without the check line that the host writes last, OWN-003: the golden files are the notes of the built-in renderer, which had none)
    // (and without the callouts of the articles, ZAM-134, which the built-in renderer did not write)
    let text = without_callouts(&crate::own::line::without_line(text));
    let text = text.as_str();
    let front = crate::markdown::front_matter_lines(text);
    let person = text.starts_with("---\ntype: person\n");
    text.split_inclusive('\n').enumerate().filter(|(i, line)| !(*i < front && (line.starts_with("modified:") || (person && line.starts_with("created:"))))).map(|(_, l)| l).collect()
}

/// The text with every article written as before ZAM-134: without the `callout:` line of its block, the head of the callout and its quote marks.
fn without_callouts(text: &str) -> String {
    let (mut out, mut inside) = (Vec::new(), false);
    for line in text.split('\n') {
        if inside {
            if let Some(rest) = line.strip_prefix("> ").or_else(|| (line == ">").then_some("")) {
                out.push(rest);
                continue;
            }
            inside = false;
        }
        if line.starts_with("callout: zammad-") {
        } else if line.starts_with("> [!zammad-") {
            inside = true;
            // the blank line before the head stays only when something stands below it
            if out.last() == Some(&"") {
                out.pop();
            }
            out.push("\u{2}");
        } else {
            out.push(line);
        }
    }
    let joined = out.join("\n");
    joined.replace("\u{2}\n\n", "\n\n").replace("\n\u{2}\n", "\n\n").replace("\n\u{2}", "")
}

/// `notes` as [`same_server`] compares them but for the address: without the dates the host stamps (see [`without_host_dates`]).
pub(crate) fn without_dates(notes: BTreeMap<String, String>) -> BTreeMap<String, String> {
    notes.into_iter().map(|(path, text)| (path, without_host_dates(&text))).collect()
}

/// The text with the date and time of each article heading (`## 1. Max, 2026-11-01 10:00, mail`) replaced by `<time>`.
fn without_clock(text: &str) -> String {
    let is_stamp = |b: &[u8]| {
        b.iter().enumerate().all(|(i, c)| match i {
            4 | 7 => *c == b'-',
            10 => *c == b' ',
            13 => *c == b':',
            _ => c.is_ascii_digit(),
        })
    };
    text.split_inclusive('\n')
        .map(|line| match line.as_bytes().windows(16).position(is_stamp) {
            Some(at) if line.starts_with("## ") && !line.starts_with("## My notes") => format!("{}<time>{}", &line[..at], &line[at + 16..]),
            _ => line.to_string(),
        })
        .collect()
}

/// A ticket note with its `zammad-hash` made again from its owned text; any other note as it is.
fn rehash(text: &str) -> String {
    use crate::addons::layout_note::hash::{fingerprint, owned_text};
    use crate::addons::layout_note::{parse::Existing, zammad_layout};
    let layout = zammad_layout();
    match Existing::parse(&layout, text).and_then(|e| e.hash.clone().map(|old| (fingerprint(&owned_text(&layout, &e)), old))) {
        Some((fresh, old)) => text.replacen(&old, &fresh, 1),
        None => text.to_string(),
    }
}

/// The vault path and the text of the note of ticket `id` among `notes`.
pub(crate) fn note_of(notes: &BTreeMap<String, String>, id: u64) -> (String, String) {
    notes.iter().find(|(p, t)| !p.contains(MY_EDIT) && has_id(t, id)).map(|(p, t)| (p.clone(), t.clone())).unwrap_or_else(|| panic!("no note for ticket {id}"))
}
