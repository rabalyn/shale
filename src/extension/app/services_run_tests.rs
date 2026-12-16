//! A run and a retention belong to the vault they were started for (EXT-410, #1505): once the services are bound to another vault, to none, or to
//! another addons folder, every request of such a run is refused, nothing is read or written in the vault that is open then, the ledger of the vault
//! that was left is not changed, and the next run in that vault is told what was accepted. The requests go through `Services::handle`, as the add-on's
//! host sends them; what the scheduler does about a run that left is `scheduler_tests.rs`, and the whole way with the Zammad add-on is `addon_zammad::switch_tests`.
//! An action of the person that was started in a vault that is left (EXT-411, #1517) is remembered by `Services::asked`, which the host calls before the request
//! leaves; its guard stands for the request until the add-on has answered it. The whole way over a real host is `action_vault_tests.rs`.

use super::*;
use crate::addons::layout_note::zammad_fixture::item;
use crate::extension::services::binding::{STALE_ACTION, STALE_REQUEST, STALE_RUN};
use crate::extension::services::ledger::Key;
use serde_json::json;
use shale_source_protocol::framing::Id;
use test_dir::TestDir;

pub(super) fn services(dir: &TestDir) -> Arc<Services> {
    let manifest: Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the Zammad add-on reads");
    Services::new("zammad", Some(&manifest), Arc::new(NetService::new()), Arc::new(Spool::new(&dir.join("spool")).unwrap()))
}

pub(super) fn grant() -> Grant {
    Grant { folders: vec!["addons".into()] }
}

/// A request as the add-on's host hands it over: the add-on negotiated every feature, and has the accounts `Work` and `Other`.
fn ask(s: &Services, method: &str, params: Value) -> Result<Value, RpcError> {
    let accounts = HashSet::from(["Work".to_string(), "Other".to_string()]);
    let features: Vec<String> = [feature::VAULT_LAYOUT, feature::VAULT_RETIRE, feature::VAULT_STATE, feature::VAULT_FAMILIES].iter().map(|f| (*f).to_string()).collect();
    s.handle(&Request { id: Id::Number(1), method: method.to_string(), params }, &accounts, &features)
}

fn propose(s: &Services, account: &str, id: u64) -> Result<Value, RpcError> {
    ask(s, methods::VAULT_PROPOSE, json!({"account": account, "id": id.to_string(), "layout": item(id, "Printer")}))
}

fn propose_whole(s: &Services, account: &str, id: &str) -> Result<Value, RpcError> {
    ask(s, methods::VAULT_PROPOSE, json!({"account": account, "id": id, "title": "A title", "text": "A text"}))
}

fn list(s: &Services, account: &str) -> Result<Value, RpcError> {
    ask(s, methods::VAULT_LIST, json!({"account": account}))
}

fn retire(s: &Services, account: &str, id: u64) -> Result<Value, RpcError> {
    ask(s, methods::VAULT_RETIRE, json!({"account": account, "id": id.to_string(), "mode": "trash"}))
}

/// `vault/state` names no account.
fn state_get(s: &Services) -> Result<Value, RpcError> {
    ask(s, methods::VAULT_STATE, json!({"op": "get", "key": "k"}))
}

/// The answer was refused with `text` and the code every refusal of the host has.
fn refused(answer: Result<Value, RpcError>, text: &str) {
    let e = answer.unwrap_err();
    assert_eq!((e.code, e.message.as_str()), (INTERNAL_ERROR, text));
}

/// The notes below the addons folder of the vault at `root`, in name order.
pub(super) fn notes_in(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "md") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(&root.join("addons"), &mut out);
    out.sort();
    out
}

fn ledger_file(root: &Path) -> PathBuf {
    crate::device_local::local_dir(root).join("addon-ledger").join("zammad.jsonl")
}

/// The ledger of the vault the services are bound to now.
fn ledger_of(s: &Services) -> Arc<Ledger> {
    lock(&s.bound).as_ref().and_then(|b| b.propose.as_ref()).and_then(|p| p.ledger()).expect("a ledger of the bound vault")
}

fn key(id: &str) -> Key {
    Key { account: "Work".into(), family: String::new(), id: id.into() }
}

/// A session of Shale that accepted proposal `id` of `Work` in the vault at `root` and ended before it was written: the ledger keeps it.
fn earlier_session(root: &TestDir, id: u64) {
    let s = services(root);
    s.bind(Some(root), "addons");
    propose(&s, "Work", id).unwrap();
}

// spec: EXT-410, EXT-289
#[test]
fn ext_410_a_run_started_in_one_vault_is_refused_everything_once_another_is_bound_changes_nothing_in_either_and_the_next_run_there_is_told_what_was_accepted() {
    let (a, b) = (TestDir::new("run-switch-a"), TestDir::new("run-switch-b"));
    earlier_session(&a, 9);
    let s = services(&a);
    s.bind(Some(&a), "addons");
    // the run is told what the host accepted and has not written (the note 9), and is served in its own vault
    let named: Vec<PendingProposal> = s.pending("Work");
    assert_eq!(named.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["9"]);
    assert!(propose(&s, "Work", 7).is_ok());
    let mut va = Vault::open(&a).unwrap();
    assert_eq!(s.apply(&mut va, grant()).len(), 1);
    assert_eq!(notes_in(&a).len(), 1);
    assert_eq!(list(&s, "Work").unwrap()["notes"].as_array().map(Vec::len), Some(1));
    assert!(state_get(&s).is_ok());
    let ledger_a = std::fs::read(ledger_file(&a)).unwrap();
    let notes_a = notes_in(&a);
    // another vault is bound while the run waits for its server: nothing it asks is read or written any more
    s.bind(Some(&b), "addons");
    assert_eq!(s.left(), ["Work"]);
    refused(propose(&s, "Work", 8), STALE_RUN);
    refused(propose_whole(&s, "Work", "w1"), STALE_RUN);
    refused(list(&s, "Work"), STALE_RUN);
    refused(retire(&s, "Work", 7), STALE_RUN);
    refused(state_get(&s), STALE_RUN);
    assert!(!b.join("addons").exists() && !ledger_file(&b).exists(), "nothing reached the other vault, nor its ledger");
    let mut vb = Vault::open(&b).unwrap();
    assert!(s.apply(&mut vb, grant()).is_empty(), "nothing was queued for the other vault");
    assert_eq!(notes_in(&a), notes_a, "the note of the first vault was not retired");
    assert_eq!(std::fs::read(ledger_file(&a)).unwrap(), ledger_a, "and its ledger is as it was");
    // the run ends the way a run that fetched everything ends: clean. It ended on the items of another vault, so it drops nothing
    s.run_ended("Work", true);
    assert!(s.left().is_empty());
    assert_eq!(std::fs::read(ledger_file(&a)).unwrap(), ledger_a, "the entry 9 of the first vault is still there");
    // the account works in the vault that is open now
    assert_eq!(list(&s, "Work").unwrap()["notes"], json!([]));
    assert!(propose(&s, "Work", 11).is_ok());
    assert_eq!(s.apply(&mut vb, grant()).len(), 1);
    assert_eq!(notes_in(&b).len(), 1);
    // the first vault again: the next run there is told what was accepted and is not written
    s.bind(Some(&a), "addons");
    let again: Vec<String> = s.pending("Work").into_iter().map(|p| p.id).collect();
    assert_eq!(again, ["9"]);
    s.run_ended("Work", false);
}

// spec: EXT-410
#[test]
fn ext_410_a_vault_that_is_left_and_the_first_taken_back_before_the_run_noticed_keeps_the_run_refused() {
    let (a, b) = (TestDir::new("run-back-a"), TestDir::new("run-back-b"));
    let s = services(&a);
    s.bind(Some(&a), "addons");
    s.pending("Work");
    s.bind(Some(&b), "addons");
    s.bind(Some(&a), "addons");
    assert_eq!(s.left(), ["Work"], "the vault is the same, the binding is not");
    refused(propose(&s, "Work", 7), STALE_RUN);
    assert!(notes_in(&a).is_empty() && s.apply(&mut Vault::open(&a).unwrap(), grant()).is_empty());
    s.run_ended("Work", false);
    assert!(propose(&s, "Work", 7).is_ok(), "the next run is served");
}

// spec: EXT-410, EXT-118
#[test]
fn ext_410_a_vault_that_was_closed_and_opened_again_is_a_new_binding_with_its_ledger_and_another_vault_gives_the_parked_one_up() {
    let (a, b) = (TestDir::new("run-closed-a"), TestDir::new("run-closed-b"));
    let s = services(&a);
    assert!(s.pending("Work").is_empty() && s.left().is_empty(), "no vault is bound: no run is begun");
    s.run_ended("Work", true);
    s.bind(Some(&a), "addons");
    s.pending("Work");
    let ledger = ledger_of(&s);
    s.bind(None, "addons");
    let closed = propose(&s, "Work", 7).unwrap_err();
    assert!(closed.message.contains("no vault is open"), "{}", closed.message);
    assert_eq!(s.left(), ["Work"], "no vault is bound: the run is of an earlier binding");
    // the parked services come back with their ledger, under a number that was never used
    s.bind(Some(&a), "addons");
    refused(propose(&s, "Work", 7), STALE_RUN);
    s.run_ended("Work", true);
    assert!(propose(&s, "Work", 7).is_ok());
    assert!(ledger.accept(&key("late")).is_ok(), "the ledger of a vault that came back is the one it had");
    // closed again, and another vault is opened: what was parked is given up and its ledger accepts nothing more
    s.bind(None, "addons");
    s.bind(Some(&b), "addons");
    let why = ledger.accept(&key("later")).unwrap_err();
    assert!(why.contains("given up"), "{why}");
}

// spec: EXT-410, EXT-289
#[test]
fn ext_410_another_addons_folder_is_another_binding_and_its_ledger_of_the_same_file_is_opened_after_the_old_one_was_closed() {
    let a = TestDir::new("run-folder-a");
    let s = services(&a);
    s.bind(Some(&a), "addons");
    s.pending("Work");
    let old = ledger_of(&s);
    s.bind(Some(&a), "notes-of-addons");
    refused(propose(&s, "Work", 7), STALE_RUN);
    assert!(old.accept(&key("late")).is_err(), "the old ledger was closed before the new one of the same file was opened");
    s.run_ended("Work", false);
    assert!(propose(&s, "Work", 7).is_ok());
    assert_eq!(Ledger::open(&ledger_file(&a)).entries(), vec![key("7")], "the entry went into the file through the new ledger only");
}

// spec: EXT-410
#[test]
fn ext_410_with_two_accounts_the_one_still_ending_from_the_earlier_vault_is_refused_and_the_one_begun_in_the_new_vault_is_served() {
    let (a, b) = (TestDir::new("run-two-a"), TestDir::new("run-two-b"));
    let s = services(&a);
    s.bind(Some(&a), "addons");
    s.pending("Work");
    s.bind(Some(&b), "addons");
    s.pending("Other");
    assert_eq!(s.left(), ["Work"]);
    assert!(propose_whole(&s, "Other", "w1").is_ok());
    assert!(list(&s, "Other").is_ok());
    refused(propose(&s, "Work", 7), STALE_RUN);
    refused(list(&s, "Work"), STALE_RUN);
    // the host cannot tell whose it is: no account is named, and the earlier run is still ending
    refused(state_get(&s), STALE_RUN);
    s.run_ended("Work", false);
    assert!(state_get(&s).is_ok(), "the earlier run has ended");
    assert!(propose(&s, "Work", 7).is_ok());
    s.run_ended("Other", true);
}

// spec: EXT-410, EXT-102
#[test]
fn ext_410_a_retire_inside_a_run_is_served_in_its_vault_and_refused_after_the_switch_and_a_retention_is_the_same() {
    let (a, b) = (TestDir::new("run-retire-a"), TestDir::new("run-retire-b"));
    let s = services(&a);
    s.bind(Some(&a), "addons");
    s.pending("Work");
    assert!(propose(&s, "Work", 7).is_ok() && propose(&s, "Work", 8).is_ok());
    assert_eq!(s.apply(&mut Vault::open(&a).unwrap(), grant()).len(), 2);
    assert_eq!(retire(&s, "Work", 7).unwrap(), json!({"found": true}), "a run retires a note of its vault");
    let kept = notes_in(&a);
    s.bind(Some(&b), "addons");
    refused(retire(&s, "Work", 8), STALE_RUN);
    assert_eq!(notes_in(&a), kept, "the note was not retired");
    s.run_ended("Work", false);
    // a retention: begun before its request leaves, ended when it has
    s.bind(Some(&a), "addons");
    s.begin_retention("Work");
    assert!(list(&s, "Work").is_ok(), "a retention is served in its vault");
    s.bind(Some(&b), "addons");
    assert_eq!(s.left(), ["Work"]);
    refused(list(&s, "Work"), STALE_RUN);
    refused(retire(&s, "Work", 8), STALE_RUN);
    assert_eq!(notes_in(&a), kept, "the retention changed nothing in the vault that was left");
    s.retention_ended("Work");
    assert!(s.left().is_empty() && list(&s, "Work").is_ok());
    // a request that was on its way at the switch reaches the services of the earlier binding: those are closed
    let old = lock(&s.bound).as_ref().map(|b| Arc::clone(&b.dispatch)).expect("a dispatch");
    s.bind(Some(&a), "addons");
    let on_its_way = old.handle(&Request { id: Id::Number(2), method: methods::VAULT_LIST.to_string(), params: json!({"account": "Work"}) }, &HashSet::from(["Work".to_string()]), &[feature::VAULT_RETIRE.to_string()]);
    refused(on_its_way, STALE_REQUEST);
}

/// What the host does before a request of the window leaves for the add-on: the services remember it. The guard stands for the open request.
fn action(s: &Services, account: &str) -> Asked {
    s.asked(methods::INVOKE, &json!({"account": account})).expect("an action is remembered")
}

/// Every file below `root` with its bytes, in name order.
pub(super) fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else {
                let bytes = std::fs::read(&p).unwrap();
                out.push((p, bytes));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, &mut out);
    out.sort();
    out
}

/// The six requests of the add-on that may belong to an action (a layout note and a whole note proposed, the list, a retirement, `vault/state` read and written)
/// are all refused with `text`.
fn refused_all(s: &Services, text: &str) {
    refused(propose(s, "Work", 8), text);
    refused(propose_whole(s, "Work", "w1"), text);
    refused(list(s, "Work"), text);
    refused(retire(s, "Work", 7), text);
    refused(state_get(s), text);
    refused(ask(s, methods::VAULT_STATE, json!({"op": "set", "key": "k", "value": "v"})), text);
}

/// An action of `Work` is begun in vault `a`, `switch` binds the services to something else (and returns the vault and the addons folder that are bound then):
/// every request is refused with [`STALE_ACTION`] whatever the person's vault is, nothing is read or written, and when the action has ended the same requests
/// are served in the vault that is open.
fn action_left(tag: &str, switch: impl Fn(&Services, &Path, &Path) -> (PathBuf, &'static str)) {
    let (a, b) = (TestDir::new(&format!("{tag}-a")), TestDir::new(&format!("{tag}-b")));
    let s = services(&a);
    s.bind(Some(&a), "addons");
    let started = action(&s, "Work");
    assert!(list(&s, "Work").is_ok() && state_get(&s).is_ok(), "in the vault it was started in the action is served");
    let (kept_a, kept_b) = (snapshot(&a), snapshot(&b));
    let (now, folder) = switch(&s, &a, &b);
    refused_all(&s, STALE_ACTION);
    assert_eq!((snapshot(&a), snapshot(&b)), (kept_a, kept_b), "nothing was written, in either vault");
    let grant = Grant { folders: vec![folder.to_string()] };
    let mut vault = Vault::open(&now).unwrap();
    assert!(s.apply(&mut vault, grant.clone()).is_empty(), "nothing was queued for the vault that is open");
    let written = snapshot(&now).len();
    // the add-on has answered the action: the same requests are served in the vault that is open now
    drop(started);
    assert!(propose(&s, "Work", 8).is_ok() && list(&s, "Work").is_ok() && state_get(&s).is_ok());
    assert_eq!(retire(&s, "Work", 7).unwrap(), json!({"found": false}));
    assert_eq!(s.apply(&mut vault, grant).len(), 1);
    assert!(snapshot(&now).len() > written, "the note was written in the vault that is open");
}

// spec: EXT-411
#[test]
fn ext_411_an_action_started_in_one_vault_refuses_the_vault_requests_once_another_is_bound_and_they_are_served_when_it_has_ended() {
    action_left("act-other", |s, _, b| {
        s.bind(Some(b), "addons");
        (b.to_path_buf(), "addons")
    });
}

// spec: EXT-411
#[test]
fn ext_411_an_action_started_in_a_vault_that_is_left_and_taken_back_is_still_refused_as_the_binding_is_another() {
    action_left("act-back", |s, a, b| {
        s.bind(Some(b), "addons");
        s.bind(Some(a), "addons");
        (a.to_path_buf(), "addons")
    });
}

// spec: EXT-411
#[test]
fn ext_411_an_action_started_in_a_vault_that_was_closed_and_opened_again_is_still_refused() {
    action_left("act-closed", |s, a, _| {
        s.bind(None, "addons");
        let closed = list(s, "Work").unwrap_err();
        assert!(closed.message.contains("no vault is open"), "{}", closed.message);
        s.bind(Some(a), "addons");
        (a.to_path_buf(), "addons")
    });
}

// spec: EXT-411
#[test]
fn ext_411_an_action_started_in_a_vault_whose_addons_folder_changed_is_still_refused() {
    action_left("act-folder", |s, a, _| {
        s.bind(Some(a), "notes-of-addons");
        (a.to_path_buf(), "notes-of-addons")
    });
}

// spec: EXT-411
#[test]
fn ext_411_an_action_of_another_account_does_not_refuse_a_run_begun_in_the_new_vault_but_an_old_action_of_the_same_account_does() {
    let (a, b) = (TestDir::new("act-two-a"), TestDir::new("act-two-b"));
    let s = services(&a);
    s.bind(Some(&a), "addons");
    let (other, work) = (action(&s, "Other"), action(&s, "Work"));
    s.bind(Some(&b), "addons");
    s.pending("Work");
    refused(list(&s, "Work"), STALE_ACTION);
    refused(propose_whole(&s, "Work", "w1"), STALE_ACTION);
    drop(work);
    assert!(list(&s, "Work").is_ok() && propose_whole(&s, "Work", "w1").is_ok(), "the old action of `Other` does not belong to the run of `Work`");
    // `vault/state` names no account: the host cannot tell whose it is while an action of the earlier vault is open
    refused(state_get(&s), STALE_ACTION);
    drop(other);
    assert!(state_get(&s).is_ok());
    s.run_ended("Work", false);
}

// spec: EXT-411
#[test]
fn ext_411_an_action_begun_with_no_vault_bound_belongs_to_no_vault_that_is_bound_later() {
    let a = TestDir::new("act-none");
    let s = services(&a);
    let started = action(&s, "Work");
    s.bind(Some(&a), "addons");
    refused_all(&s, STALE_ACTION);
    drop(started);
    assert!(list(&s, "Work").is_ok() && state_get(&s).is_ok());
}

// spec: EXT-411
#[test]
fn ext_411_a_ping_and_a_cancel_are_not_remembered_and_every_other_request_is() {
    let a = TestDir::new("act-kinds");
    let s = services(&a);
    s.bind(Some(&a), "addons");
    assert!(s.asked(methods::PING, &Value::Null).is_none());
    assert!(s.asked(methods::TASKS_CANCEL, &json!({"key": "sync:Work"})).is_none());
    let sync = s.asked(methods::SYNC, &json!({"account": "Work"})).expect("a sync is remembered, with its run");
    let usage = s.asked(methods::USAGE_PRUNE, &json!({"account": "Work"}));
    assert!(usage.is_some(), "so is a retention");
    s.bind(None, "addons");
    s.bind(Some(&a), "addons");
    refused(list(&s, "Work"), STALE_ACTION);
    drop(sync);
    refused(list(&s, "Work"), STALE_ACTION);
    drop(usage);
    assert!(list(&s, "Work").is_ok());
}
