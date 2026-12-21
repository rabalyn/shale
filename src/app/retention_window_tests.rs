//! The retention setting reaches a retention that waits in the window's own frame (EXT-412, #1514): the window hands the retentions that are on to the add-on state
//! right before it starts what waits (`addons_tick`), from the settings of that frame. The add-on is the source of `extension::app::testkit`, which keeps a `sync`
//! until the test lets it go; its requests record the months and the action they were sent with. Nothing waits for a clock: the test learns what the add-on has
//! and lets it go, and where it polls it polls a condition with a long deadline.

use super::{Options, ShaleApp};
use crate::config::testing::TestConfig;
use crate::config::{AddonRetention, RetentionAction};
use crate::extension::accounts::{model, Account};
use crate::extension::app::testkit::{wait_for, waker, with_manifest, Fixture, Script, PAPER_ACCOUNTS, RELEASE};
use crate::extension::app::Prune;
use crate::ui_test_support::Headless;
use serde_json::json;
use shale_source_protocol::{methods, AccountSchema, PruneAction};
use std::sync::Arc;
use std::time::Duration;
use test_dir::TestDir;

/// The add-on of the test (its own id: what a wired add-on registers is kept by id for the whole run, and the tests of a process run side by side).
const ID: &str = "retwindow";

/// The cache whose retention the test asks for, and the key of its table in `caches.addons`.
const CACHE: &str = "tickets";
const KEY: &str = "retwindow/tickets";

struct Win {
    app: ShaleApp,
    hl: Headless,
    script: Arc<Script>,
    _dir: TestDir,
    _fixture_dir: TestDir,
    _cfg: TestConfig,
}

/// The window's jobs end before the fields go (DEV-055).
impl Drop for Win {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.hl.settle(&mut self.app);
        }
    }
}

/// An account that syncs when Shale starts (`a1`), or one that never syncs by itself (`a2`): only the first is due.
fn account(id: &str, syncs: bool) -> Account {
    let mut a = Account::new(&AccountSchema::default());
    a.id = id.to_string();
    a.name = format!("Account {id}");
    a.url = "https://helpdesk.example.com".to_string();
    a.sync_on_start = syncs;
    if !syncs {
        a.sync_hours = 0;
    }
    a
}

impl Win {
    fn new(tag: &str) -> Win {
        let cfg = TestConfig::new(tag);
        let dir = TestDir::new(&format!("ret-window-{tag}"));
        std::fs::write(dir.join("Welcome.md"), "# Welcome\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir: fixture_dir, script, .. } = with_manifest(&format!("ret-{tag}"), ID, "", PAPER_ACCOUNTS);
        app.addons_app = addons;
        app.cfg.enabled_addons = vec![ID.to_string()];
        model::upsert(&mut app.cfg.addons, ID, account("a1", true));
        model::upsert(&mut app.cfg.addons, ID, account("a2", false));
        app.addons_app.start(ID, &app.cfg.enabled_addons, &waker()).unwrap();
        // this computer syncs the add-on in the vault (EXT-105)
        app.addons_app.claim(dir.path(), ID, &crate::git::host_name()).unwrap();
        Win { app, hl: Headless::new(), script, _dir: dir, _fixture_dir: fixture_dir, _cfg: cfg }
    }

    /// The retention of the cache is on in the settings with `months` and `action`, and the person said yes.
    fn set_retention(&mut self, months: u32, action: RetentionAction) {
        self.app.cfg.caches.addons.insert(KEY.to_string(), AddonRetention { months: Some(months), action, confirmed: true, fetch_months: None });
    }
}

// spec: EXT-412
#[test]
fn ext_412_the_window_hands_the_retention_of_its_frame_to_the_line_before_it_starts_what_waits() {
    let mut w = Win::new("hand-over");
    // the sync of `a1` is due when the window starts: it is asked for in a frame and the add-on keeps it
    w.script.hold(&[methods::SYNC]);
    wait_for("the add-on to have the sync of the first account", || {
        w.hl.frames(&mut w.app, 1);
        // (the `usage` the window asks a running add-on for is answered `busy` while the sync is kept: no run)
        w.script.events().iter().filter(|e| e.starts_with("start:")).collect::<Vec<_>>() == ["start:sync:a1"]
    });
    // the cleanup of the second account is asked for (the first one's is refused: its sync runs) and waits behind the sync; the person has no retention yet
    let root = w.app.vault.as_ref().expect("the vault is open").root.clone();
    let job = Prune { addon: ID, cache: CACHE, months: 3, action: PruneAction::Delete };
    let asked = w.app.addons_app.prune(&w.app.cfg.addons, &job, &root, &w.app.cfg.enabled_addons, &waker());
    assert!(asked[0].1.as_ref().unwrap_err().contains("running"), "{asked:?}");
    assert_eq!((asked[1].0.as_str(), &asked[1].1), ("a2", &Ok(())));
    assert!(w.app.addons_app.has_waiting());
    // the person switches the retention on: some frames hand it over while the add-on is busy
    w.set_retention(5, RetentionAction::Delete);
    w.hl.frames(&mut w.app, 3);
    assert!(w.app.addons_app.has_waiting() && w.script.seen(methods::USAGE_PRUNE).is_empty(), "nothing starts while the sync of the add-on goes");
    // the person changes it again, and the sync ends: no frame has seen either yet
    w.set_retention(7, RetentionAction::Anonymize);
    w.script.hold(&[]);
    let answer = w.app.addons_app.request(ID, RELEASE, json!({})).expect("the add-on is started").wait(Duration::from_secs(60)).expect("an answer in time");
    assert!(answer.is_ok(), "{answer:?}");
    wait_for("the sync of the first account to end", || !w.app.addons_app.poll_syncs().is_empty());
    // the one frame in which the add-on is free: it hands over the setting of this frame, before the line starts the cleanup, so the cleanup leaves with 7, not with 5
    // (break: in `addons_tick` (src/app/addons.rs) move `set_retentions` below the call of `schedule`: the line then reads the setting of the frame before)
    w.hl.frames(&mut w.app, 1);
    wait_for("the add-on to have the cleanup of the second account", || !w.script.seen(methods::USAGE_PRUNE).is_empty());
    let sent = w.script.seen(methods::USAGE_PRUNE);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!((&sent[0]["account"], &sent[0]["months"], &sent[0]["action"]), (&json!("a2"), &json!(7), &json!("anonymize")), "the setting of the frame it left in");
    assert!(!w.app.addons_app.has_waiting());
}
