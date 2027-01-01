//! The env suites `netbox_env`, `immich_env` and `kitchenowl_env` (#1585, #1586, #1794): the real helpers `shale-source-netbox`,
//! `shale-source-immich` and `shale-source-kitchenowl`, started by the real host (sandbox, broker, spool), against the servers of
//! `tests/netbox-env/`, `tests/immich-env/` and `tests/kitchenowl-env/`. No fake on either side. The tests are `#[ignore]`d and run by name
//! after the helper was built and the stack was seeded. They leave a stack as the seed made it, share the machine-wide lock and take turns (`turn`).

mod immich_env;
mod kitchenowl_env;
mod netbox_env;
mod proxy;
mod switch;

use crate::extension::accounts::form::RowState;
use crate::extension::accounts::{model, Account};
use crate::extension::app::testkit::{linux, quick, wait_for, waker};
use crate::extension::app::{AddonsApp, Env, Launchers};
use crate::extension::chat::link::AddonLink;
use crate::extension::launch::{Launcher, ProcessLauncher};
use crate::extension::link_fetch::{self, Failed, Fetched, FileJob};
use crate::extension::package::installer::{installer, shipped_manifest_name, Kind};
use crate::extension::package::store::Store;
use crate::extension::services::spool::Spool;
use crate::extension::supervise::Timing;
use crate::link_card::{Key, Why};
use crate::link_file::{Download, Request};
use crate::link_pages::Rest;
use crate::link_picture::Shown;
use crate::media::remake::Choice;
use serde_json::{json, Map, Value};
use shale_source_protocol::{AccountRecord, Capabilities, LinkCard, LinkCardAnswer};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use test_dir::TestDir;

static TURN: Mutex<()> = Mutex::new(());

/// The machine-wide lock of the podman stacks (DEV-034), and one test at a time.
fn turn() -> MutexGuard<'static, ()> {
    crate::env_lock::hold();
    TURN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The `NAME=value` lines of the file that the seed of stack `env` wrote.
fn tokens(env: &str) -> BTreeMap<String, String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(env).join(".work").join("tokens.env");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}. Seed the stack first: see tests/{env}/README.md", path.display()));
    text.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// The programs as the app starts them: the shipped helper in the sandbox of the operating system.
struct Processes {
    data_root: PathBuf,
}

impl Launchers for Processes {
    fn launcher(&self, id: &str, helper: PathBuf, caps: Capabilities) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(ProcessLauncher::new(id, helper, self.data_root.clone())?.capabilities(caps)))
    }
}

fn app_of(id: &str, data: &Path) -> AddonsApp {
    let exe = std::env::current_exe().expect("the path of the test program");
    let shipped = crate::extension::app::shipped_dir(&exe, true);
    for file in [shipped.join(linux().helper_name(id)), shipped.join(shipped_manifest_name(id))] {
        assert!(file.is_file(), "{} is not there: run `cargo build -p shale-addon-{id}` first", file.display());
    }
    let installer = installer(Kind::InApp, Store::new(data.to_path_buf()), linux(), env!("CARGO_PKG_VERSION"), shipped);
    AddonsApp::new(Env {
        installer,
        launchers: Box::new(Processes { data_root: data.to_path_buf() }),
        allow_experimental: true,
        // (a heartbeat that a fetch behind a real connection cannot trip)
        timing: Timing { heartbeat: Duration::from_secs(1), heartbeat_timeout: Duration::from_secs(60), ..quick() },
        data_root: data.to_path_buf(),
        index_save_every: Duration::ZERO,
    })
}

/// An add-on that runs with one account of a server.
struct Started {
    app: AddonsApp,
    account: String,
    /// the settings of the add-ons, with the account
    addons: Map<String, Value>,
    enabled: Vec<String>,
}

/// Starts the add-on `id` in the vault `vault`, with one account of the server at `url` whose key is `secret`.
fn started(id: &str, data: &Path, vault: &Path, url: &str, field: &str, secret: &str, values: &[(&str, bool)]) -> Started {
    let mut app = app_of(id, data);
    let schema = app.manifest(id).and_then(|m| m.account_schema).expect("the manifest has an account schema");
    let mut account = Account::new(&schema);
    account.name = "Env".to_string();
    account.url = url.to_string();
    for (key, value) in values {
        account.values.insert((*key).to_string(), json!(value));
    }
    let account_id = account.id.clone();
    let mut addons = Map::new();
    model::upsert(&mut addons, id, account);
    assert!(crate::secrets::set_addon_secret(id, &account_id, field, secret), "the secret is kept");
    let enabled = vec![id.to_string()];
    app.bind_vault(Some(vault), "addons");
    app.tick(&enabled);
    app.start(id, &enabled, &waker()).expect("the helper starts");
    app.sync_accounts(&addons, &[], &crate::vault_state::VaultSettings::default());
    Started { app, account: account_id, addons, enabled }
}

/// A row of the list after `[[`.
#[derive(Debug)]
struct Row {
    label: String,
    detail: String,
    /// the address in the link that a pick writes
    url: String,
    /// what a download starts with; `None`: the row can only be linked
    download: Option<Download>,
}

/// The window's side of one account of one add-on.
struct Rig {
    app: AddonsApp,
    link: Arc<AddonLink>,
    id: &'static str,
    account: String,
    addons: Map<String, Value>,
    enabled: Vec<String>,
    vault: PathBuf,
    data: PathBuf,
    _dir: TestDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        // (the registry after `[[` is one for the program)
        self.app.follow_link_searches(&Map::new(), &[], &[], || {});
        self.app.stop(self.id);
    }
}

impl Rig {
    fn new(id: &'static str, url: &str, field: &str, secret: &str, values: &[(&str, bool)]) -> Rig {
        let dir = TestDir::new(&format!("link-env-{id}"));
        let (data, vault) = (dir.join("data"), dir.join("vault"));
        std::fs::create_dir_all(&vault).expect("the vault folder");
        let Started { mut app, account, addons, enabled } = started(id, &data, &vault, url, field, secret, values);
        app.follow_link_searches(&addons, &[], &enabled, || {});
        Rig { app, link: Arc::new(AddonLink::new(id)), id, account, addons, enabled, vault, data, _dir: dir }
    }

    fn pump(&mut self) {
        self.app.tick(&self.enabled);
        self.app.serve_chat(&self.link, &self.enabled, &waker());
    }

    /// "Check the account" as the button of the form does it: the lines, or the refusal.
    fn check(&mut self) -> Result<String, String> {
        self.app.edit_account(&self.addons, self.id, &self.account);
        self.app.press_action("check", || {});
        let mut said = None;
        wait_for("the answer of the check", || {
            self.pump();
            let Some(form) = self.app.form_mut() else { panic!("the form of the account is gone") };
            form.poll_calls();
            match form.action_state("check") {
                RowState::Said(answer) => said = Some(answer),
                RowState::Idle => panic!("the check was not started"),
                RowState::Running => {}
            }
            said.is_some()
        });
        said.expect("waited for")
    }

    /// The list for `text` once every answer is there: the rows and the muted line.
    fn search(&mut self, text: &str) -> (Vec<Row>, Option<String>) {
        let found = crate::link_prefix::found(self.id, text).expect("the add-on is in the registry of link sources");
        let mut listing = found.source.list(text);
        wait_for("the answers of the search", || {
            let link = Arc::clone(&self.link);
            let now = unix_now();
            self.app.tick_link_searches(Instant::now(), now, |_| Arc::clone(&link));
            self.pump();
            listing = found.source.list(text);
            listing.hint != Some(crate::i18n::tr("link-search-searching"))
        });
        let rows = listing.rows.into_iter().map(|r| Row { url: address_of(&r.link), label: r.label, detail: r.detail, download: r.download }).collect();
        (rows, listing.hint)
    }

    /// The first page of the list for `text`, then one further page per step, as scrolling to the end asks for them, until the server has no more. The rows
    /// and how many pages it took.
    fn search_all(&mut self, text: &str) -> (Vec<Row>, usize) {
        let (first, _) = self.search(text);
        let found = crate::link_prefix::found(self.id, text).expect("the add-on is in the registry of link sources");
        let (mut listed, mut pages) = (first.len(), 1);
        while found.source.rest().can_ask() {
            assert!(pages < 20, "the pages do not end");
            found.source.more();
            let mut steps = 0;
            wait_for("the next page", || {
                steps += 1;
                assert!(steps <= 2000, "no next page after 2000 steps");
                let link = Arc::clone(&self.link);
                let now = unix_now();
                self.app.tick_link_searches(Instant::now(), now, |_| Arc::clone(&link));
                self.pump();
                let rows = found.source.list(text).rows.len();
                let came = rows > listed || matches!(found.source.rest(), Rest::All | Rest::Capped | Rest::Failed);
                listed = rows;
                came
            });
            pages += 1;
        }
        assert_eq!(found.source.rest(), Rest::All);
        let listing = found.source.list(text);
        (listing.rows.into_iter().map(|r| Row { url: address_of(&r.link), label: r.label, detail: r.detail, download: r.download }).collect(), pages)
    }

    /// The size of the small picture that the list for `text` shows before the row that links to `url`, once it is settled; none when the
    /// row has only words. The whole way of the window: the row wishes it and the tick asks for it.
    fn small_picture(&mut self, text: &str, url: &str) -> Option<[usize; 2]> {
        let found = crate::link_prefix::found(self.id, text).expect("the add-on is in the registry of link sources");
        let row = found.source.list(text).rows.into_iter().find(|r| address_of(&r.link) == url).unwrap_or_else(|| panic!("no row for {url}"));
        let ctx = eframe::egui::Context::default();
        let mut size = None;
        wait_for("the small picture", || match found.source.picture(&ctx, &row) {
            Shown::Here(texture) => {
                size = Some(texture.size());
                true
            }
            Shown::Nothing => true,
            Shown::Space => {
                let link = Arc::clone(&self.link);
                self.app.tick_link_searches(Instant::now() + crate::link_search::REST, unix_now(), |_| Arc::clone(&link));
                self.pump();
                false
            }
        });
        size
    }

    fn record(&self) -> AccountRecord {
        let sources = self.app.link_sources(&self.addons, &[], &self.enabled);
        sources.into_iter().find(|s| s.addon == self.id).expect("a link source").record
    }

    /// The card of the link `url`.
    fn card(&mut self, url: &str) -> Result<LinkCard, Why> {
        let key = Key { addon: self.id.to_string(), account: self.account.clone(), url: url.to_string() };
        let record = self.record();
        self.app.ask_link_card(Arc::clone(&self.link), &key, &record, unix_now());
        let mut answer = None;
        wait_for("the card", || {
            self.pump();
            answer = self.app.poll_links(unix_now()).pop().map(|(_, a)| a);
            answer.is_some()
        });
        match answer.expect("waited for")? {
            LinkCardAnswer::Card(card) => Ok(card),
            LinkCardAnswer::Reason(reason) => Err(Why::Reason(reason)),
        }
    }

    /// The fetch of a download, on a worker thread as the window runs it, from the add-on's own spool.
    fn fetch(&mut self, file: &Download, choice: Choice) -> Result<Fetched, Failed> {
        let job = FileJob {
            link: Arc::clone(&self.link),
            spool: Arc::new(Spool::existing(&self.spool_dir())),
            record: self.record(),
            request: Request { owner: self.id.to_string(), file: file.clone(), choice, placeholder: String::new() },
            vault: self.vault.clone(),
        };
        let worker = std::thread::spawn(move || link_fetch::fetch(&job, &crate::busy::Cancel::default()));
        wait_for("the download", || {
            self.pump();
            worker.is_finished()
        });
        worker.join().expect("the worker of the download")
    }

    fn spool_dir(&self) -> PathBuf {
        self.app.spool_dir(self.id)
    }

    /// Writes a fetched picture into the vault as `app/link_download.rs` does, and reads the file back.
    fn save(&self, mut fetched: Fetched, title: &str) -> (PathBuf, Vec<u8>) {
        let name = crate::link_file::file_name(&fetched.name, title, fetched.ending);
        let reuse = fetched.held.take().map(crate::media::dedup::Reuse::Held).unwrap_or_default();
        let tree = crate::git::TreeGuard::shared_test();
        let stored = crate::media::save_bytes_deduped(tree, &self.vault, &name, &fetched.made.bytes, crate::media::local_date(), &reuse).expect("the file is written");
        let path = self.vault.join(stored.rel());
        let bytes = std::fs::read(&path).expect("the saved file reads");
        assert_eq!(bytes, fetched.made.bytes, "the file has the fetched bytes");
        (path, bytes)
    }

    /// The files below the folder of the vault and of the add-on's spool.
    fn files_written(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        for dir in [self.vault.clone(), self.spool_dir()] {
            files_below(&dir, &mut out);
        }
        assert!(self.data.is_dir(), "the data folder of the add-on is there");
        out
    }
}

fn files_below(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files_below(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The address of the link `[label](address)`.
fn address_of(link: &str) -> String {
    let at = link.rfind("](").expect("a markdown link");
    link[at + 2..].trim_end_matches(')').trim_start_matches('<').trim_end_matches('>').to_string()
}

/// The texts of the card's field `label`, empty when it is not shown.
fn field<'a>(card: &'a LinkCard, label: &str) -> &'a str {
    card.fields.iter().find(|f| f.label == label).map_or("", |f| f.text.as_str())
}

/// A request of the test itself to a server of the stacks: status and body.
fn server(method: &str, url: &str, headers: &[&str], body: &str) -> (u16, Vec<u8>) {
    assert!(crate::http_curl::tests::has_curl(), "curl is needed");
    let account = crate::http_curl::Account { url: url.to_string(), username: String::new(), password: crate::secret::Secret::default() };
    let answer = crate::http_curl::request_bytes(method, url, headers, body, &account, 64 << 20).unwrap_or_else(|e| panic!("{url}: {e}"));
    (answer.status, answer.body)
}
