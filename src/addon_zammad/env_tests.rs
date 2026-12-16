//! The Zammad add-on against a real Zammad 7.2.2 (`tests/zammad-env/`, ZAM-088, ZAM-089, EXT-109, DEV-005, #1020): the host-side env suite.
//! Every case runs twice, each time through the real add-on state of the window (`AddonsApp`: scheduler, services, accounts, the
//! host's merge and write) against the same seeded stack: first **in process** over the in-process transport, then, on Linux, through
//! the **real helper `shale-source-zammad` as a child process in the sandbox** (Landlock and seccomp, the launch path of the app:
//! [`ProcessLauncher`]). The tests are ignored unless asked for, because they need the containers:
//!
//! ```text
//! tests/zammad-env/zammad-env.sh up
//! cargo build -p shale-addon-zammad        # the helper and its manifest (`.forgejo/scripts/env-tests.sh` does it for the suite)
//! cargo test -- --ignored zammad::env_tests --test-threads=1
//! ```
//!
//! The sandbox half finds the helper where the host finds a shipped helper in a development build (`shipped_dir`: `target/<profile>`, found from the test binary in `deps` or, in the new layout of cargo's build folder, in `build/<package>/<hash>/out`,
//! with `shale-source-zammad.toml` beside it, which `crates/shale-addon-zammad/build.rs` puts there).
//! A missing helper is a failure that names the command to build it, never a skip.
//!
//! * `cases`: the cases of ZAM-089 as functions of a [`Mode`], and the macro that makes the two tests of each.
//! * `throttle`: the proxy that answers `429` (ZAM-006).
//!
//! The tokens are the ones `zammad-env.sh up` made for this stack (`tests/zammad-env/.work/tokens.env`, ZAM-090): the tests never read or
//! write Shale's settings or the keyring of the person who runs them (the secret goes to the keyring of the tests, DEV-047) and never
//! print a token. The tests share one server, so they take turns (`TURN`); those that change it make their own scratch ticket (its title
//! starts with `env-scratch`) and delete it again, and the next run first deletes what a failed one left.

mod cases;
mod throttle;

use super::kit::{files_below, has_id, notes, patient, InProcess};
use crate::extension::accounts::{model, Account};
use crate::extension::app::grant::WriteGrant;
use crate::extension::app::scheduler::{Done, Outcome};
use crate::extension::app::testkit::{linux, wait_for, waker};
use crate::extension::app::{AddonsApp, Env, Launchers};
use crate::extension::package::installer::{installer, shipped_manifest_name, Kind};
use crate::extension::package::store::Store;
use crate::http_curl::{self, tests::has_curl};
use crate::secret::Secret;
use crate::vault::Vault;
use serde_json::{json, Map, Value};
use shale_source_protocol::SyncCounts;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use test_dir::TestDir;

const PORT: u16 = 18095;
const SCRATCH_PREFIX: &str = "env-scratch";
/// The id and name of the account of the tests (its `zammad-account`), and its folder.
const ACCOUNT: &str = "Env";
const FOLDER: &str = "Zammad-Tickets";
/// The folder of the contacts' notes below the add-ons folder (ZAM-060).
const CONTACTS: &str = "Zammad-Kontakte";
/// Every seeded ticket the token may read (a state always matches); the scratch tickets that tests make and delete are left out, so a
/// count does not depend on which test ran before or on how far the search index is.
const ALL: &str = "state.name:* AND NOT title:env-scratch*";
/// What the agent's token reads of the seed: the tickets of 1st and 2nd Level (the four of the group Netzwerk are not its).
const READABLE: u32 = 18;
const SCRATCH_QUERY: &str = "title:env-scratch*";
const HELP: &str = "Start the environment first: tests/zammad-env/zammad-env.sh up";

static TURN: Mutex<()> = Mutex::new(());

fn server() -> String {
    format!("http://127.0.0.1:{PORT}")
}

/// How the add-on is run in a case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// On a thread of the test, over the in-process transport (EXT-008).
    InProcess,
    /// The real helper as a child process in the sandbox of the app (EXT-031, EXT-107); Linux only.
    #[cfg(target_os = "linux")]
    Sandbox,
}

/// Launches the helper as a child process through the sandbox, as `launchers::Processes` does in the app.
#[cfg(target_os = "linux")]
struct Processes {
    data_root: PathBuf,
}

#[cfg(target_os = "linux")]
impl Launchers for Processes {
    fn launcher(&self, id: &str, helper: PathBuf, caps: shale_source_protocol::Capabilities) -> std::io::Result<Box<dyn crate::extension::launch::Launcher>> {
        Ok(Box::new(crate::extension::launch::ProcessLauncher::new(id, helper, self.data_root.clone())?.capabilities(caps)))
    }
}

/// The folder of the built helper: the one the host looks in for a shipped helper in a development build.
#[cfg(target_os = "linux")]
fn helper_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("the path of the test binary");
    let dir = crate::extension::app::shipped_dir(&exe, true);
    let helper = dir.join(linux().helper_name(shale_addon_zammad::ID));
    let manifest = dir.join(shipped_manifest_name(shale_addon_zammad::ID));
    assert!(helper.is_file() && manifest.is_file(), "the helper is not built: no {} and {}. Build it first: cargo build --locked -p shale-addon-zammad", helper.display(), manifest.display());
    dir
}

/// The tokens `zammad-env.sh up` made, from the stack's own folder.
struct Tokens {
    agent: String,
    noagent: String,
    admin: String,
}

fn tokens() -> Tokens {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("zammad-env").join(".work").join("tokens.env");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("no {}: {e}. {HELP}", path.display()));
    let get = |name: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{name}=")).map(|v| v.trim().to_string())).unwrap_or_else(|| panic!("no {name} in the token file. {HELP}"));
    Tokens { agent: get("AGENT_TOKEN"), noagent: get("NOAGENT_TOKEN"), admin: get("ADMIN_TOKEN") }
}

/// Polls until `f` gives a value (the search index follows a change a few seconds later).
fn wait_until<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(90);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < end, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// One request as the administrator: the status and the JSON answer (`Null` when it is none).
fn admin_call(token: &str, method: &str, path: &str, body: Option<Value>) -> Result<(u16, Value), String> {
    let auth = format!("Authorization: Token token={token}");
    let acct = http_curl::Account { url: server(), username: String::new(), password: Secret::default() };
    let text = body.map(|b| b.to_string()).unwrap_or_default();
    let r = http_curl::request_bytes(method, &format!("{}{path}", server()), &[&auth, "Content-Type: application/json", "Accept: application/json"], &text, &acct, 50_000_000)?;
    Ok((r.status, serde_json::from_slice(&r.body).unwrap_or(Value::Null)))
}

fn admin_search(token: &str, query: &str) -> Result<Vec<u64>, String> {
    let (status, found) = admin_call(token, "GET", &format!("/api/v1/tickets/search?query={}&limit=50", shale_addon_zammad::client::encode(query)), None)?;
    if status >= 300 {
        return Err(format!("status {status}"));
    }
    let list = found.as_array().or_else(|| found["tickets"].as_array()).cloned().unwrap_or_default();
    Ok(list.iter().filter_map(|t| t.as_u64().or_else(|| t["id"].as_u64())).collect())
}

/// A seeded ticket as the administrator sees it.
struct Seeded {
    id: u64,
    number: String,
    /// `YYYY` and `MM` of its creation, the folders of its note (ZAM-050)
    month: (String, String),
}

/// One test at a time; holds the lock of the stacks; removes the scratch tickets an earlier run left.
struct Zammad {
    _turn: MutexGuard<'static, ()>,
    tokens: Tokens,
}

impl Zammad {
    fn start() -> Zammad {
        crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let z = Zammad { _turn: turn, tokens: tokens() };
        let (status, _) = admin_call(&z.tokens.admin, "GET", "/api/v1/users/me", None).unwrap_or_else(|e| panic!("Zammad does not answer: {e}. {HELP}"));
        assert!(status < 300, "Zammad refuses the administrator's token ({status}). {HELP}");
        z.remove_scratch();
        z
    }

    fn agent_token(&self) -> &str {
        &self.tokens.agent
    }

    fn noagent_token(&self) -> &str {
        &self.tokens.noagent
    }

    /// A request as the administrator (seeding and changes: the add-on never writes to Zammad).
    fn admin(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (status, answer) = admin_call(&self.tokens.admin, method, path, body).unwrap_or_else(|e| panic!("{method} {path}: {e}"));
        assert!(status < 300, "{method} {path} answered {status}");
        answer
    }

    fn admin_search(&self, query: &str) -> Vec<u64> {
        admin_search(&self.tokens.admin, query).unwrap_or_else(|e| panic!("search {query}: {e}"))
    }

    /// Deletes the scratch tickets an earlier run left (one the index still names may be gone already: no error).
    fn remove_scratch(&self) {
        for id in self.admin_search(&format!("title:{SCRATCH_PREFIX}*")) {
            let _ = admin_call(&self.tokens.admin, "DELETE", &format!("/api/v1/tickets/{id}"), None);
        }
    }

    /// A ticket of the test's own, deleted when the guard goes (also when the test fails).
    fn scratch(&self, name: &str) -> Scratch<'_> {
        let title = format!("{SCRATCH_PREFIX} {name}");
        let t = self.admin("POST", "/api/v1/tickets", Some(json!({"title": title, "group": "2nd Level", "customer": "max.mustermann@kunde.de", "article": {"subject": title, "body": "Ein Testticket.", "type": "note", "internal": true}})));
        Scratch { zammad: self, id: t["id"].as_u64().expect("the scratch ticket has an id"), number: t["number"].as_str().expect("a number").to_string(), title }
    }

    /// Two scratch tickets, found by the search index (a new ticket takes a moment to be indexed).
    fn scratch_pair(&self, name: &str) -> (Scratch<'_>, Scratch<'_>) {
        let (a, b) = (self.scratch(&format!("{name} a")), self.scratch(&format!("{name} b")));
        wait_until("the scratch tickets in the index", || (self.admin_search(SCRATCH_QUERY).len() >= 2).then_some(()));
        (a, b)
    }

    /// The seeded ticket with this title.
    fn by_title(&self, title: &str) -> Seeded {
        let ids = self.admin_search(&format!("title:\"{title}\""));
        assert_eq!(ids.len(), 1, "the seed has one ticket {title:?}, found {ids:?}. Is the stack seeded? {HELP}");
        let t = self.admin("GET", &format!("/api/v1/tickets/{}", ids[0]), None);
        let created = t["created_at"].as_str().expect("a created_at");
        Seeded { id: ids[0], number: t["number"].as_str().expect("a number").to_string(), month: (created[0..4].to_string(), created[5..7].to_string()) }
    }

    /// The id of the user with this login (the seed's agent is `j.agent@example.com`).
    fn user_id(&self, login: &str) -> u64 {
        let found = self.admin("GET", &format!("/api/v1/users/search?query={}&limit=5", shale_addon_zammad::client::encode(login)), None);
        found.as_array().and_then(|l| l.iter().find(|u| u["login"] == login)).and_then(|u| u["id"].as_u64()).unwrap_or_else(|| panic!("the seed has no user {login}. {HELP}"))
    }

    /// How many articles ticket `id` has.
    fn articles(&self, id: u64) -> usize {
        self.admin("GET", &format!("/api/v1/ticket_articles/by_ticket/{id}"), None).as_array().map_or(0, Vec::len)
    }
}

struct Scratch<'a> {
    zammad: &'a Zammad,
    id: u64,
    /// the number of the ticket: a merge names its target by it, not by its id
    number: String,
    title: String,
}

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        // already gone is fine (a test that deletes it itself); then wait until the search index has forgotten it too, or the next
        // test would count it (this must not panic: it may run while another panic unwinds)
        let token = &self.zammad.tokens.admin;
        let _ = admin_call(token, "DELETE", &format!("/api/v1/tickets/{}", self.id), None);
        let end = Instant::now() + Duration::from_secs(90);
        while Instant::now() < end && admin_search(token, &format!("title:{SCRATCH_PREFIX}*")).is_ok_and(|ids| ids.contains(&self.id)) {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

/// The add-on, its host and its vault, with an account for the stack (or for a proxy in front of it).
struct EnvRig {
    app: AddonsApp,
    vault: Vault,
    root: PathBuf,
    addons: Map<String, Value>,
    grants: BTreeMap<String, WriteGrant>,
    enabled: Vec<String>,
    _dir: TestDir,
}

impl EnvRig {
    /// The add-on of `mode` with the account `Env` (the token `token`, one query `query`, folder `Zammad-Tickets`) and a grant to write.
    fn new(mode: Mode, tag: &str, token: &str, query: &str) -> EnvRig {
        assert!(has_curl(), "the host's connection service needs curl");
        let dir = TestDir::new(&format!("addon-zammad-env-{tag}"));
        let (data, root) = (dir.join("data"), dir.join("vault"));
        for d in [&data, &root] {
            std::fs::create_dir_all(d).unwrap();
        }
        let (shipped, launchers): (PathBuf, Box<dyn Launchers>) = match mode {
            Mode::InProcess => {
                // a stand-in for the helper's file and the manifest the build puts beside it: the add-on itself runs in this process
                let shipped = dir.join("shipped");
                std::fs::create_dir_all(&shipped).unwrap();
                std::fs::write(shipped.join(linux().helper_name(shale_addon_zammad::ID)), b"#!/bin/sh\n").unwrap();
                std::fs::write(shipped.join(shipped_manifest_name(shale_addon_zammad::ID)), shale_addon_zammad::MANIFEST).unwrap();
                (shipped, Box::new(InProcess { data_root: data.clone() }))
            }
            #[cfg(target_os = "linux")]
            Mode::Sandbox => (helper_dir(), Box::new(Processes { data_root: data.clone() })),
        };
        let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), env!("CARGO_PKG_VERSION"), shipped);
        let app = AddonsApp::new(Env { installer, launchers, allow_experimental: true, timing: patient(), data_root: data, index_save_every: Duration::ZERO });
        let mut addons = Map::new();
        let schema = app.manifest(shale_addon_zammad::ID).and_then(|m| m.account_schema).expect("the manifest of the add-on has an account schema");
        let mut account = Account::new(&schema);
        account.id = ACCOUNT.to_string();
        account.name = ACCOUNT.to_string();
        account.url = server();
        account.folder = FOLDER.to_string();
        account.values.insert("queries".into(), json!([{"name": "env", "text": query, "paused": false}]));
        model::upsert(&mut addons, shale_addon_zammad::ID, account);
        let mut rig = EnvRig {
            app,
            vault: Vault::open(&root).unwrap(),
            root,
            addons,
            grants: BTreeMap::from([(shale_addon_zammad::ID.to_string(), WriteGrant { folders: vec!["addons".into()] })]),
            enabled: vec![shale_addon_zammad::ID.to_string()],
            _dir: dir,
        };
        rig.set_token(token);
        rig.app.bind_vault(Some(&rig.root), "addons");
        rig.app.start(shale_addon_zammad::ID, &rig.enabled, &waker()).unwrap();
        rig.app.sync_accounts(&rig.addons, &[], &crate::vault_state::VaultSettings::default());
        rig
    }

    /// The token of the account, in the keyring of the tests (the host adds it to every request; the add-on never sees it, EXT-094).
    fn set_token(&mut self, token: &str) {
        assert!(crate::secrets::set_addon_secret(shale_addon_zammad::ID, ACCOUNT, "token", token), "the token goes into the keyring of the tests");
    }

    /// Changes the account (its address, a value of its schema) and tells the add-on.
    fn set_account(&mut self, f: impl FnOnce(&mut Account)) {
        let mut account = model::read(&self.addons, shale_addon_zammad::ID).remove(0);
        f(&mut account);
        model::upsert(&mut self.addons, shale_addon_zammad::ID, account);
        self.app.sync_accounts(&self.addons, &[], &crate::vault_state::VaultSettings::default());
    }

    /// One sync the person has said yes to: the scheduler asks, the add-on runs, and the host writes the notes that were proposed.
    fn sync(&mut self) -> Done {
        self.app.sync_now(&self.addons, shale_addon_zammad::ID, ACCOUNT, &self.root, true, &crate::extension::app::RunEnv { enabled: &self.enabled, waker: &waker() }).unwrap();
        let mut done = None;
        wait_for("the sync to end", || {
            done = self.app.poll_syncs().pop();
            done.is_some()
        });
        self.app.settle_proposals(&mut self.vault, &self.grants);
        done.unwrap()
    }

    /// A sync that has to end well: what it counted.
    fn counts(&mut self) -> SyncCounts {
        let done = self.sync();
        assert_eq!(done.outcome, Outcome::Done, "the sync did not end well");
        done.counts.expect("a run says what it did (ZAM-035)")
    }

    /// The notes of the account with their text, by vault path.
    fn all_notes(&self) -> BTreeMap<String, String> {
        notes(&self.root, &self.folder())
    }

    /// Every file below the folder of the notes, vault-relative with `/`.
    fn files(&self) -> Vec<String> {
        files_below(&self.root, &self.folder())
    }

    /// The vault path and text of the note of ticket `id`.
    fn note_with_path(&self, id: u64) -> (String, String) {
        self.all_notes().into_iter().find(|(p, t)| !p.contains(" (my edit ") && has_id(t, id)).unwrap_or_else(|| panic!("no note for ticket {id}"))
    }

    fn note(&self, id: u64) -> String {
        self.note_with_path(id).1
    }

    /// The notes of the contacts (ZAM-061) with their text, by vault path.
    fn contacts(&self) -> BTreeMap<String, String> {
        notes(&self.root, &self.root.join("addons").join(CONTACTS))
    }

    /// The names (file stems) of the notes of the contacts.
    fn contact_names(&self) -> Vec<String> {
        self.contacts().keys().filter_map(|p| Path::new(p).file_stem().map(|s| s.to_string_lossy().into_owned())).collect()
    }

    /// The vault path (with `.md`) and text of the contact note of the person `name`.
    fn contact_with_path(&self, name: &str) -> (String, String) {
        let mut found: Vec<_> = self.contacts().into_iter().filter(|(p, _)| Path::new(p).file_stem().is_some_and(|s| s == name)).collect();
        assert_eq!(found.len(), 1, "one contact note for {name}: {:?}", self.contact_names());
        found.remove(0)
    }

    fn contact(&self, name: &str) -> String {
        self.contact_with_path(name).1
    }

    /// The link the host writes for the person `name`: `[[<path of the contact note without .md>|<name>]]` (ZAM-056, EXT-113).
    fn link_to(&self, name: &str) -> String {
        let (path, _) = self.contact_with_path(name);
        format!("[[{}|{name}]]", path.strip_suffix(".md").unwrap_or(&path))
    }

    fn folder(&self) -> PathBuf {
        self.root.join("addons").join(FOLDER)
    }
}
