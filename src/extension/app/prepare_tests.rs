//! The start off the window's thread (EXT-489): a gate holds the thread, so no test depends on how long anything takes.

use super::accounts_tests::account;
use super::queue::Retentions;
use super::testkit::{wait_for, waker, with_settings, Fixture, PAPER_ACCOUNTS};
use super::*;
use crate::extension::accounts::model;
use crate::extension::chat::link::AddonLink;
use crate::extension::chat::ChatLink;
use crate::extension::launch::{host_dir, work_dir};
use crate::extension::services::device_state::DeviceStore;
use crate::extension::services::spool::put_aside;
use crate::extension::takeover::{before_start, something_old};
use serde_json::{json, Map, Value};
use shale_source_protocol::PruneAction;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use test_dir::TestDir;

const ADD_ON: &str = "paper";

struct Held {
    f: Fixture,
    go: Sender<()>,
    enabled: Vec<String>,
    /// How often a thread or the window asked for a repaint.
    woken: Arc<AtomicUsize>,
    w: Waker,
}

/// The add-on `paper` with a file of an older version in its folder, so its start goes through the thread, and the thread held.
fn held(tag: &str) -> Held {
    let mut f = with_settings(tag, PAPER_ACCOUNTS);
    let old = work_dir(&f.dir.join("data"), ADD_ON);
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("accounts.json"), "{}").unwrap();
    let (go, gate) = std::sync::mpsc::channel();
    f.app.gate = Some(Arc::new(Mutex::new(gate)));
    let woken = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&woken);
    let w: Waker = Arc::new(move || {
        count.fetch_add(1, SeqCst);
    });
    Held { f, go, enabled: vec![ADD_ON.to_string()], woken, w }
}

impl Held {
    fn data(&self) -> PathBuf {
        self.f.dir.join("data")
    }

    fn start(&mut self) {
        let enabled = self.enabled.clone();
        self.f.app.start(ADD_ON, &enabled, &self.w).unwrap();
    }

    /// Lets the thread go and waits until no thread is left.
    fn finish(&mut self) -> Vec<String> {
        self.go.send(()).unwrap();
        let enabled = self.enabled.clone();
        self.f.app.settle(&enabled)
    }

    fn made(&self) -> usize {
        self.f.made.lock().unwrap().len()
    }
}

// spec: EXT-489
#[test]
fn ext_489_a_start_with_older_files_waits_for_the_thread_and_makes_one_host() {
    let mut h = held("prepare-twice");
    h.start();
    h.start();
    assert!(h.f.app.is_preparing(ADD_ON) && h.f.app.hosts.is_empty() && h.made() == 0, "nothing is started while the thread is held");
    assert_eq!(h.finish(), Vec::<String>::new());
    assert_eq!((h.f.app.hosts.len(), h.made()), (1, 1));
    h.start();
    assert!(!h.f.app.is_preparing(ADD_ON), "a running add-on is not prepared again");
    assert_eq!(h.made(), 1);
}

// spec: EXT-489
#[test]
fn ext_489_a_stop_while_preparing_drops_the_start_and_the_next_one_uses_the_same_thread() {
    let mut h = held("prepare-stop");
    h.start();
    h.f.app.stop_by_person(ADD_ON);
    assert_eq!(h.finish(), Vec::<String>::new());
    assert_eq!(h.made(), 0, "a stopped add-on is not started by the thread's end");
    h.start();
    h.f.app.stop(ADD_ON);
    h.start();
    assert_eq!(h.finish(), Vec::<String>::new());
    assert_eq!(h.made(), 1, "stop and start while preparing make one host");
}

// spec: EXT-489
#[test]
fn ext_489_a_start_for_a_vault_that_was_left_or_an_add_on_switched_off_starts_nothing() {
    for switched_off in [false, true] {
        let mut h = held("prepare-gone");
        let (a, b) = (TestDir::new("prepare-gone-a"), TestDir::new("prepare-gone-b"));
        h.f.app.bind_vault(Some(a.path()), "addons");
        h.start();
        if switched_off {
            h.enabled.clear();
        } else {
            h.f.app.bind_vault(Some(b.path()), "addons");
        }
        h.finish();
        assert_eq!(h.made(), 0, "switched off: {switched_off}");
    }
}

// spec: EXT-489
#[test]
fn ext_489_a_failed_takeover_tells_the_words_once_and_a_later_start_tries_again() {
    // the older Zammad package of the fixture declares no documents, so a start with its old folder there is refused
    let mut h = held("prepare-fails");
    h.enabled = vec!["zammad".to_string()];
    let old = work_dir(&h.data(), "zammad");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("x.json"), "{}").unwrap();
    let enabled = h.enabled.clone();
    h.f.app.start("zammad", &enabled, &h.w).unwrap();
    let said = h.finish();
    assert!(said.len() == 1 && said[0].contains("is not started"), "{said:?}");
    assert!(h.f.app.hosts.is_empty() && old.join("x.json").is_file());
    h.f.app.start("zammad", &enabled, &h.w).unwrap();
    assert_eq!(h.finish(), Vec::<String>::new(), "the same words are not repeated");
    std::fs::remove_dir_all(&old).unwrap();
    h.f.app.start("zammad", &enabled, &h.w).unwrap();
    assert!(h.f.app.hosts.contains_key("zammad"), "with nothing old there the start is at once");
}

fn documents_of(data: &Path, account: &str) -> u64 {
    let manifest: shale_source_protocol::Manifest = toml::from_str(include_str!("../../../crates/shale-addon-zammad/manifest.toml")).unwrap();
    let store = DeviceStore::new(data, ADD_ON, &manifest.state);
    let reply = store.handle(&json!({"op": "read", "account": account, "vault": "9f2c4a1b07", "document": "retired"})).unwrap();
    reply["entries"].as_object().map_or(0, |e| e.len() as u64)
}

fn write_document(data: &Path, account: &str) {
    let manifest: shale_source_protocol::Manifest = toml::from_str(include_str!("../../../crates/shale-addon-zammad/manifest.toml")).unwrap();
    let store = DeviceStore::new(data, ADD_ON, &manifest.state);
    store.handle(&json!({"op": "write", "account": account, "vault": "9f2c4a1b07", "document": "retired", "set": {"3": true}})).unwrap();
}

fn with_accounts(ids: &[&str]) -> Map<String, Value> {
    let mut addons = Map::new();
    for id in ids {
        model::upsert(&mut addons, ADD_ON, account(id));
    }
    addons
}

// spec: EXT-489, EXT-104
#[test]
fn ext_489_an_account_removed_while_preparing_leaves_nothing_and_the_add_on_is_told_after() {
    let mut h = held("prepare-removal");
    let data = h.data();
    write_document(&data, "r1");
    write_document(&data, "r2");
    let mut addons = with_accounts(&["r1", "r2"]);
    h.start();
    let enabled = h.enabled.clone();
    assert!(h.f.app.remove_account(&mut addons, ADD_ON, "r1", &enabled, &h.w));
    assert!(DeviceStore::new(&data, ADD_ON, &[]).is_removed("r1"), "the mark is on the disk at once");
    // the thread goes a second time, after whatever its first run brought back
    h.go.send(()).unwrap();
    wait_for("the first run of the thread", || h.woken.load(SeqCst) > 0);
    h.f.app.tick(&enabled);
    assert!(h.f.app.is_preparing(ADD_ON) && h.made() == 0, "one more run follows a removal");
    assert_eq!(h.finish(), Vec::<String>::new());
    assert_eq!((documents_of(&data, "r1"), documents_of(&data, "r2")), (0, 1));
    assert!(!DeviceStore::new(&data, ADD_ON, &[]).has_notes());
    wait_for("the add-on to be told", || h.f.script.seen.lock().unwrap().iter().any(|(_, p)| p["action"] == methods::ACCOUNT_REMOVED && p["account"] == "r1"));
}

// spec: EXT-489, EXT-104
#[test]
fn ext_489_a_removed_account_whose_documents_stayed_is_told_and_kept_for_later() {
    let mut h = held("prepare-stays");
    let data = h.data();
    write_document(&data, "r1");
    let folder = std::fs::read_dir(data.join("shale").join("addon-state").join(ADD_ON)).unwrap().map(|e| e.unwrap().path()).find(|p| p.is_dir()).unwrap();
    // another program holds the folder of the account
    let held_lock = crate::fsutil::try_lock_file(&folder.join(".lock")).unwrap().expect("free");
    let mut addons = with_accounts(&["r1"]);
    h.start();
    let enabled = h.enabled.clone();
    assert!(h.f.app.remove_account(&mut addons, ADD_ON, "r1", &enabled, &h.w));
    // (the gate is let go once for each of the two runs)
    h.go.send(()).unwrap();
    h.go.send(()).unwrap();
    let said = h.f.app.settle(&enabled);
    assert!(said.len() == 1 && said[0].contains("removed account"), "{said:?}");
    assert!(DeviceStore::new(&data, ADD_ON, &[]).is_removed("r1"), "it is tried again later");
    drop(held_lock);
    before_start(&data, ADD_ON, None).unwrap();
    assert_eq!(documents_of(&data, "r1"), 0);
}

// spec: EXT-489, EXT-104
#[test]
fn ext_489_a_removal_holds_after_a_quit_while_preparing() {
    let mut h = held("prepare-quit");
    let data = h.data();
    write_document(&data, "r1");
    let mut addons = with_accounts(&["r1"]);
    h.start();
    let enabled = h.enabled.clone();
    assert!(h.f.app.remove_account(&mut addons, ADD_ON, "r1", &enabled, &h.w));
    drop(h.f.app);
    assert!(something_old(&data, ADD_ON), "the next start takes the thread's way");
    before_start(&data, ADD_ON, None).unwrap();
    assert_eq!(documents_of(&data, "r1"), 0);
    assert!(!DeviceStore::new(&data, ADD_ON, &[]).has_notes());
    // the held thread is let go and waited for: it writes into the data folder, which is removed after this
    h.go.send(()).unwrap();
    crate::ui_test_support::poll_until("the held thread is over", || h.woken.load(SeqCst) > 0);
}

// spec: EXT-489, EXT-412, EXT-283
#[test]
fn ext_489_a_sync_and_a_retention_asked_while_preparing_run_after() {
    let mut h = held("prepare-sync");
    let vault = TestDir::new("prepare-sync-vault");
    let root = vault.to_path_buf();
    let addons = with_accounts(&["a1"]);
    h.f.app.claim(&root, ADD_ON, "laptop").unwrap();
    h.f.app.bind_vault(Some(&root), "addons");
    h.f.app.set_retentions(Retentions::from([((ADD_ON.to_string(), "tickets".to_string()), (3, PruneAction::Delete))]));
    let (enabled, w) = (h.enabled.clone(), h.w.clone());
    h.f.app.sync_by_hand(&addons, ADD_ON, "a1", &root, &RunEnv { enabled: &enabled, waker: &w }).unwrap();
    let job = Prune { addon: ADD_ON, cache: "tickets", months: 3, action: PruneAction::Delete };
    let asked = h.f.app.prune(&addons, &job, &root, &enabled, &w);
    assert!(asked.len() == 1 && asked[0].1.is_ok(), "the retention waits for the start too: {asked:?}");
    assert!(h.f.app.run_queue(&addons, &enabled, &root, "laptop", &w).is_empty(), "nothing runs while preparing");
    assert!(h.f.app.poll_syncs().is_empty(), "and nothing has failed");
    h.finish();
    wait_for("the sync and the retention to reach the add-on", || {
        h.f.app.tick(&enabled);
        h.f.app.poll_syncs();
        h.f.app.run_queue(&addons, &enabled, &root, "laptop", &w);
        let seen = h.f.script.seen.lock().unwrap();
        [methods::SYNC, methods::USAGE_PRUNE].iter().all(|method| seen.iter().any(|(m, _)| m == method))
    });
}

// spec: EXT-489, EXT-412
#[test]
fn ext_489_a_sync_that_waited_for_a_start_that_failed_fails_with_the_words() {
    let mut h = held("prepare-sync-fails");
    let vault = TestDir::new("prepare-sync-fails-vault");
    let root = vault.to_path_buf();
    let addons = with_accounts(&["a1"]);
    h.f.app.claim(&root, ADD_ON, "laptop").unwrap();
    h.f.app.bind_vault(Some(&root), "addons");
    let (enabled, w) = (h.enabled.clone(), h.w.clone());
    h.f.app.sync_by_hand(&addons, ADD_ON, "a1", &root, &RunEnv { enabled: &enabled, waker: &w }).unwrap();
    // the spool cannot be made: a file is in the way
    std::fs::create_dir_all(host_dir(&h.data(), ADD_ON)).unwrap();
    std::fs::write(host_dir(&h.data(), ADD_ON).join("spool"), "in the way").unwrap();
    let said = h.finish();
    assert_eq!(said, Vec::<String>::new(), "the failed sync says it");
    let done = h.f.app.poll_syncs();
    assert!(done.len() == 1 && format!("{:?}", done[0].outcome).contains("spool"), "{done:?}");
    assert!(!h.f.app.queue.has_any(ADD_ON));
}

// spec: EXT-489, EXT-092
#[test]
fn ext_489_the_start_button_gets_its_answer_after_the_thread() {
    let mut h = held("prepare-check");
    h.start();
    h.f.app.check(ADD_ON);
    assert!(matches!(h.f.app.check_of(ADD_ON), Some(Check::Waiting)));
    h.finish();
    let enabled = h.enabled.clone();
    wait_for("the answer of the ping", || {
        h.f.app.tick(&enabled);
        matches!(h.f.app.check_of(ADD_ON), Some(Check::Answered))
    });
}

// spec: EXT-489, EXT-164
#[test]
fn ext_489_a_chat_request_waits_for_the_thread_and_is_answered_after_or_refused_with_the_words() {
    for fails in [false, true] {
        let mut h = held("prepare-chat");
        let link = AddonLink::new(ADD_ON);
        let pending = link.request("example/ask", json!({}));
        let (enabled, w) = (h.enabled.clone(), h.w.clone());
        h.f.app.serve_chat(&link, &enabled, &w);
        h.f.app.serve_chat(&link, &enabled, &w);
        assert!(h.f.app.is_preparing(ADD_ON) && pending.wait(Duration::ZERO).is_none(), "the request waits");
        if fails {
            std::fs::create_dir_all(host_dir(&h.data(), ADD_ON)).unwrap();
            std::fs::write(host_dir(&h.data(), ADD_ON).join("spool"), "in the way").unwrap();
        }
        h.finish();
        let mut answer = None;
        wait_for("the request to be answered", || {
            h.f.app.serve_chat(&link, &enabled, &w);
            h.f.app.tick(&enabled);
            answer = pending.wait(Duration::ZERO);
            answer.is_some()
        });
        let said = answer.and_then(Result::err).map(|e| e.message).unwrap_or_default();
        assert_eq!(said.contains("spool"), fails, "{said}");
    }
}

// spec: EXT-489, EXT-101
#[test]
fn ext_489_the_old_spool_is_put_aside_and_removed_without_the_start_waiting() {
    let mut f = with_settings("prepare-spool", PAPER_ACCOUNTS);
    let host = host_dir(&f.dir.join("data"), ADD_ON);
    std::fs::create_dir_all(host.join("spool")).unwrap();
    std::fs::write(host.join("spool").join("left"), "x").unwrap();
    // one that an earlier run renamed and did not finish removing
    std::fs::create_dir_all(host.join("spool.old-1-2-3").join("deep")).unwrap();
    let aside = host.join("spool-cache");
    std::fs::create_dir_all(&aside).unwrap();
    assert!(put_aside(&aside) && !aside.exists(), "it is out of the way when the call returns");
    f.app.start(ADD_ON, &[ADD_ON.to_string()], &waker()).unwrap();
    assert!(f.app.hosts.contains_key(ADD_ON), "an old spool alone does not need the thread");
    assert!(!host.join("spool").join("left").exists(), "the new spool is empty");
    wait_for("the old folders to be removed", || std::fs::read_dir(&host).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().starts_with("spool.old-")));
}

// spec: EXT-489
#[test]
fn ext_489_in_doubt_the_start_takes_the_threads_way() {
    let d = TestDir::new("prepare-doubt");
    assert!(!something_old(&d, "matrix") && !something_old(&d, "zammad"), "nothing there");
    let matrix = work_dir(&d, "matrix");
    std::fs::create_dir_all(matrix.join("link1")).unwrap();
    assert!(!something_old(&d, "matrix"), "Matrix keeps its stores there");
    for name in ["accounts.json", "clients.json", "x.remove"] {
        std::fs::write(matrix.join(name), "{}").unwrap();
        assert!(something_old(&d, "matrix"), "{name}");
        std::fs::remove_file(matrix.join(name)).unwrap();
    }
    std::fs::create_dir_all(work_dir(&d, "zammad")).unwrap();
    assert!(!something_old(&d, "zammad"), "an empty folder");
    std::fs::remove_dir(work_dir(&d, "zammad")).unwrap();
    std::fs::write(work_dir(&d, "zammad"), "a file in the place of the folder").unwrap();
    assert!(something_old(&d, "zammad"), "a folder that cannot be listed");
}

// spec: EXT-489
#[cfg(unix)]
#[test]
fn ext_489_a_link_in_the_old_place_takes_the_threads_way() {
    let d = TestDir::new("prepare-link");
    let elsewhere = d.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::create_dir_all(work_dir(&d, "zammad").parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&elsewhere, work_dir(&d, "zammad")).unwrap();
    assert!(something_old(&d, "zammad"), "an empty folder behind a link is not \"nothing there\"");
}
