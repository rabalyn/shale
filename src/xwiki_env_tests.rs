//! Tests against the stock XWiki of `tests/xwiki-env/` (DEV-100, #867): the XWiki version of the office, pinned, with no
//! extension, its made-up seed pages and the logins. They are ignored unless asked for, because they
//! need the containers:
//!
//! ```text
//! tests/xwiki-env/xwiki-env.sh up
//! cargo test -- --ignored xwiki_env --test-threads=1
//! ```
//!
//! The XWiki add-on (#869, #1146) puts its own tests below this file's name (`xwiki_env_tests::…`), so the
//! one filter `xwiki_env` finds them all. They drive the add-on through the host's sink pipeline ([`Rig`]: the real helper in process, the commands of the manifest's
//! alias). The tests never read or write Shale's settings or keyring (DEV-047): the keyring is the pretend one of the tests, the accounts are the test accounts the
//! helper script documents.

mod cookie;
mod editor;
mod export;
mod hidden;
mod one_version;
mod overwrite;
mod recorder;
mod video;

use crate::actions::sink::publish_with;
use crate::actions::test_support::env;
use crate::actions::{Ctx, Failure, Outcome};
use crate::addon_xwiki::kit::{addons_in, ADDON, SINK};
use crate::busy::Cancel;
use crate::cli::parse::{parse, Parsed};
use crate::extension::app::AddonsApp;
use crate::http_curl::{request_with, Account, Response};
use crate::secret::Secret;
use std::path::PathBuf;
use test_dir::TestDir;

const PORT: u16 = 18190;
const HELP: &str = "Start the environment first: tests/xwiki-env/xwiki-env.sh up";
const USER: (&str, &str) = ("shale", "shale-xwiki-env-user-1");
const ADMIN: (&str, &str) = ("superadmin", "shale-xwiki-env-admin-1");
/// the space the test writes into and removes again
const SCRATCH: &str = "ShaleEnvScratch";

fn account(who: (&str, &str)) -> Account {
    Account { url: String::new(), username: who.0.into(), password: Secret::new(who.1) }
}

fn nobody() -> Account {
    Account { url: String::new(), username: String::new(), password: Secret::default() }
}

fn call(who: &Account, method: &str, path: &str, body: &str) -> Response {
    let url = format!("http://127.0.0.1:{PORT}/rest{path}");
    request_with(method, &url, &["Accept: application/xml", "Content-Type: application/xml"], body, who).unwrap_or_else(|e| panic!("{method} {path}: {e}\n{HELP}"))
}

fn page(title: &str, content: &str) -> String {
    format!("<page xmlns=\"http://www.xwiki.org\"><title>{title}</title><syntax>xwiki/2.1</syntax><content>{content}</content></page>")
}

/// The text between `<tag>` and `</tag>` (the first one).
fn between<'a>(xml: &'a str, tag: &str) -> &'a str {
    let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
    let from = xml.find(&open).unwrap_or_else(|| panic!("no <{tag}> in {xml}")) + open.len();
    &xml[from..from + xml[from..].find(&close).unwrap_or_else(|| panic!("no </{tag}> in {xml}"))]
}

/// A vault with notes and the settings of the sink `xwiki/push` for the test server, the add-on installed, and the way to run its commands (EXT-141).
pub(crate) struct Rig {
    dir: TestDir,
    vault: PathBuf,
    data: PathBuf,
    addons: AddonsApp,
}

impl Rig {
    /// A vault `v/` below a folder of its own whose sink settings name the test server, the space `space` (the names joined with ` / `), the `login` (`basic` or
    /// `cookie`) and the home folder `home` (empty: the top of the vault).
    pub(crate) fn new(tag: &str, space: &str, login: &str, home: &str, files: &[(&str, &[u8])]) -> Rig {
        let dir = TestDir::new(&format!("xwiki-env-{tag}"));
        let (addons, data) = addons_in(&dir);
        let vault = dir.join("v");
        std::fs::create_dir_all(vault.join(".shale")).unwrap();
        let settings = serde_json::json!({"version": 1, "sinks": {ADDON: {SINK: {"enabled": true, "rules": {"all_notes": true}, "url": format!("http://127.0.0.1:{PORT}"), "user": USER.0, "login": login, "space": space, "home": home}}}});
        std::fs::write(vault.join(".shale").join("settings.json"), serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
        for (rel, bytes) in files {
            let path = vault.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, bytes).unwrap();
        }
        Rig { dir, vault, data, addons }
    }

    /// Put the secret `field` (`password` or `cookie`) of the sink into the pretend keyring, as the settings page's "Save" does.
    pub(crate) fn secret(&self, field: &str, value: &str) {
        let (decl, _, _) = self.addons.sink_target(ADDON, SINK).unwrap();
        crate::extension::sink::net::store_secret(ADDON, &decl, field, value).unwrap();
    }

    /// `publish xwiki` with `extra` arguments (`--dry-run`).
    pub(crate) fn publish(&self, extra: &[&str]) -> Result<Outcome, Failure> {
        let mut all: Vec<String> = vec!["publish".into(), "xwiki".into(), "--vault".into(), self.vault.to_string_lossy().into_owned()];
        all.extend(extra.iter().map(|s| s.to_string()));
        let Parsed::Command(inv) = parse(&all) else { panic!("not a command: {all:?}") };
        let mut world = env(&self.dir);
        world.config.enabled_addons = vec![ADDON.to_string()];
        let ctx = Ctx { env: &world, global: &inv.global, say: &|_| {}, cancel: Cancel::default(), window: None };
        publish_with(&self.addons, &self.data, &inv, &ctx)
    }

    /// "Check the connection": the line it answers, or why not.
    pub(crate) fn check(&self) -> Result<String, String> {
        let (decl, helper, caps) = self.addons.sink_target(ADDON, SINK).unwrap();
        let settings = crate::publish_rules::rules::read_settings(&self.vault).unwrap();
        let mine = crate::sinks::settings::read(&settings, ADDON, SINK);
        let launcher = self.addons.sink_launcher(ADDON, helper, caps, Vec::new(), Vec::new()).unwrap();
        let said = crate::extension::sink::run::check(launcher, ADDON, &decl, &mine.values, &self.vault, &Cancel::default())?;
        if said.ok {
            Ok(said.text)
        } else {
            Err(said.text)
        }
    }

    /// Points the sink at a recording proxy in front of the server (EXT-142, #1196): what the add-on sends from now on is listed by the returned
    /// [`recorder::Recorder`], which stops when it is dropped (keep it until the last run).
    pub(crate) fn record(&self) -> recorder::Recorder {
        let recorder = recorder::Recorder::start(PORT);
        let file = self.vault.join(".shale").join("settings.json");
        let mut settings: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        settings["sinks"][ADDON][SINK]["url"] = format!("http://127.0.0.1:{}", recorder.port()).into();
        std::fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
        recorder
    }

    /// Write the note `rel` of the vault.
    pub(crate) fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.vault.join(rel), text).unwrap();
    }

    pub(crate) fn remove(&self, rel: &str) {
        std::fs::remove_file(self.vault.join(rel)).unwrap();
    }

    /// The count `label` of the result of a run.
    pub(crate) fn count(o: &Outcome, label: &str) -> u64 {
        o.data["counts"].as_array().into_iter().flatten().find(|c| c["label"] == label).and_then(|c| c["n"].as_u64()).unwrap_or(0)
    }
}

// spec: DEV-100
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn dev_100_the_stack_is_the_pinned_stock_xwiki_and_has_its_seeded_pages() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let root = call(&account(USER), "GET", "/", "");
    assert_eq!(root.status, 200, "{}", root.body);
    assert_eq!(between(&root.body, "version"), "18.4.8", "the pinned version of the office");
    // the seed: a home page, a nested page two levels down, and an attachment
    let home = call(&account(USER), "GET", "/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome", "");
    assert_eq!((home.status, between(&home.body, "title"), between(&home.body, "syntax")), (200, "Seed home", "xwiki/2.1"));
    let nested = call(&account(USER), "GET", "/wikis/xwiki/spaces/ShaleEnvSeed/spaces/Handbook/spaces/Printers/pages/WebHome", "");
    assert_eq!(nested.status, 200, "{}", nested.body);
    assert!(between(&nested.body, "content").contains("second floor"));
    let file = request_with("GET", &format!("http://127.0.0.1:{PORT}/rest/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome/attachments/seed-note.txt"), &[], "", &account(USER)).unwrap();
    assert_eq!((file.status, file.body.trim_end()), (200, "made-up attachment of the Shale test environment"));
    // the version of a page is what the export compares (XWIKI-0xx): "<major>.<minor>", with the author
    assert!(between(&home.body, "version").contains('.') && between(&home.body, "author").starts_with("XWiki."));
}

// spec: DEV-100
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn dev_100_writing_asks_for_a_login_and_a_page_is_made_updated_and_removed_with_basic_auth() {
    crate::env_lock::hold();
    let path = format!("/wikis/xwiki/spaces/{SCRATCH}/pages/WebHome");
    // no login and a wrong password are refused; reading is open
    assert_eq!(call(&nobody(), "PUT", &path, &page("x", "x")).status, 401, "an anonymous visitor may not write");
    let wrong = Account { password: Secret::new("not-the-password"), ..account(USER) };
    assert_eq!(call(&wrong, "PUT", &path, &page("x", "x")).status, 401, "a wrong password");
    assert_eq!(call(&nobody(), "GET", "/wikis/xwiki/spaces/ShaleEnvSeed/pages/WebHome", "").status, 200, "the wiki can be read without a login");
    // the local user writes: 201 when the page is made, 202 when it is changed, and the version moves on
    let me = account(USER);
    let made = call(&me, "PUT", &path, &page("Scratch", "first"));
    assert_eq!(made.status, 201, "{}", made.body);
    let v1 = between(&made.body, "version").to_string();
    let changed = call(&me, "PUT", &path, &page("Scratch", "second"));
    assert_eq!(changed.status, 202, "{}", changed.body);
    let v2 = between(&changed.body, "version").to_string();
    assert_ne!(v1, v2, "a change is a new version");
    assert_eq!(between(&call(&me, "GET", &path, "").body, "content"), "second");
    // the administrator removes it again, so the next run starts clean
    let admin = account(ADMIN);
    assert_eq!(call(&admin, "DELETE", &path, "").status, 204);
    assert_eq!(call(&me, "GET", &path, "").status, 404);
}
