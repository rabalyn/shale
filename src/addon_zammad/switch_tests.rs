//! The Zammad add-on when another vault is opened while it works (EXT-410, #1505): a sync that waits for Zammad, or a retention that waits for the vault's
//! lock, belongs to the vault it was started for. The host refuses what it asks of the vault that is open then, asks it to stop, and ends it as cancelled; the
//! next run in its vault fetches again what was not accepted. The request of the pretend server is held (`Rig::hold`) and the vault's lock is held by the test, so
//! the add-on really waits while the vault changes. Nothing waits for a clock: the test learns that the request arrived and lets it go.

use super::kit::{files_below, notes, seed, Rig, ACCOUNT, FOLDER};
use crate::extension::app::scheduler::{Done, Outcome as Ran};
use crate::extension::app::testkit::{wait_for, waker};
use crate::extension::app::{Prune, RunEnv};
use crate::git::TreeLock;
use crate::vault::Vault;
use serde_json::json;
use shale_addon_zammad::retention::CACHE_ID;
use shale_source_protocol::PruneAction;
use std::path::Path;

/// The request that reaches the pretend server first for a ticket that is fetched: its articles.
const ARTICLES: &str = "/ticket_articles/by_ticket/1";

/// A run of `account` in the vault at `root`, the way "Sync now" starts it.
fn start(rig: &mut Rig, account: &str, root: &Path) {
    rig.app.sync_now(&rig.addons, "zammad", account, root, true, &RunEnv { enabled: &rig.enabled, waker: &waker() }).unwrap();
}

/// Waits until `n` runs have ended; they are returned in the order they ended.
fn ended(rig: &mut Rig, n: usize) -> Vec<Done> {
    let mut done = Vec::new();
    wait_for("the runs to end", || {
        done.extend(rig.app.poll_syncs());
        done.len() >= n
    });
    done
}

/// Ticket 2 of the rig is last updated in 2001, far older than the longest retention; ticket 1 is young.
fn old_ticket(rig: &Rig) {
    rig.server(|z| {
        seed(z, 2);
        z.tickets.iter_mut().find(|t| t["id"] == 2).unwrap()["updated_at"] = json!("2001-01-01T00:00:00.000Z");
    });
}

fn prune(rig: &mut Rig, action: PruneAction) -> Vec<(String, Result<(), String>)> {
    let job = Prune { addon: "zammad", cache: CACHE_ID, months: 120, action };
    rig.app.prune(&rig.addons, &job, &rig.root, &rig.enabled, &waker())
}

fn pruned(rig: &mut Rig) -> Result<u64, String> {
    let mut got = None;
    wait_for("the retention to end", || {
        got = rig.app.poll_prunes().pop();
        got.is_some()
    });
    got.unwrap().result
}

// spec: EXT-410, EXT-289, EXT-105
#[test]
fn ext_410_a_sync_that_waits_for_zammad_while_another_vault_is_opened_writes_nothing_there_ends_cancelled_and_the_next_run_in_its_vault_fetches_the_ticket_again() {
    let Some(mut rig) = Rig::new("switch-sync") else { return };
    rig.server(|z| seed(z, 1));
    let (first, b) = (rig.root.clone(), rig.other_vault("vault-b"));
    let hold = rig.hold(ARTICLES);
    start(&mut rig, ACCOUNT, &first);
    hold.arrived();
    // another vault is opened while the add-on waits for Zammad
    rig.app.bind_vault(Some(&b), "addons");
    hold.release();
    let done = ended(&mut rig, 1).remove(0);
    assert_eq!(done.outcome, Ran::Cancelled, "a run of a vault that was left is cancelled, whatever the add-on answered");
    assert!(files_below(&b, &b.join("addons")).is_empty(), "the other vault has no note of it");
    assert!(rig.files().is_empty(), "and the first has none: the add-on had proposed nothing that was accepted");
    // the first vault is opened again: the next run fetches the ticket again, as no run had been there
    rig.app.bind_vault(Some(&first), "addons");
    assert_eq!(rig.run(true).outcome, Ran::Done);
    assert_eq!(rig.all_notes().len(), 1);
    assert!(rig.note(1).contains("Ticket 1 about printers"));
}

// spec: EXT-410
#[test]
fn ext_410_with_two_accounts_the_run_of_the_vault_that_was_left_writes_nothing_and_the_run_begun_in_the_new_vault_is_served() {
    let Some(mut rig) = Rig::new("switch-two") else { return };
    rig.add_account("Other", "Zammad-Other");
    rig.server(|z| seed(z, 1));
    let (first, b) = (rig.root.clone(), rig.other_vault("vault-b"));
    let hold = rig.hold(ARTICLES);
    start(&mut rig, ACCOUNT, &first);
    hold.arrived();
    rig.app.bind_vault(Some(&b), "addons");
    // the other account begins its run in the vault that is open now, while the first is still waiting for Zammad
    start(&mut rig, "Other", &b);
    hold.release();
    let done = ended(&mut rig, 2);
    let outcome = |account: &str| done.iter().find(|d| d.account == account).map(|d| d.outcome.clone());
    assert_eq!(outcome(ACCOUNT), Some(Ran::Cancelled));
    assert_eq!(outcome("Other"), Some(Ran::Done));
    let mut vb = Vault::open(&b).unwrap();
    rig.app.settle_proposals(&mut vb, &rig.grants);
    assert!(notes(&b, &b.join("addons").join(FOLDER)).is_empty(), "nothing of the run that was started for the other vault");
    assert_eq!(notes(&b, &b.join("addons").join("Zammad-Other")).len(), 1, "the run begun in this vault is served");
    assert!(rig.files().is_empty(), "and nothing was written into the first vault, which is not open");
}

/// The retention of the account in the first vault waits for the vault's lock, held by the test, while the second vault, which holds notes of the same
/// tickets, is opened. Neither vault's notes change; the next cleanup in the first vault goes on and retires the old ticket.
fn retention_while_the_vault_changes(tag: &str, action: PruneAction) {
    let Some(mut rig) = Rig::new(tag) else { return };
    old_ticket(&rig);
    let (first, b) = (rig.root.clone(), rig.other_vault("vault-b"));
    assert_eq!(rig.sync().outcome, Ran::Done);
    // the same tickets in the second vault
    rig.app.bind_vault(Some(&b), "addons");
    start(&mut rig, ACCOUNT, &b);
    ended(&mut rig, 1);
    let mut vb = Vault::open(&b).unwrap();
    rig.app.settle_proposals(&mut vb, &rig.grants);
    let in_b = notes(&b, &b.join("addons").join(FOLDER));
    assert_eq!(in_b.len(), 2);
    let in_a = rig.all_notes();
    assert_eq!(in_a.len(), 2);
    // back in the first vault: the retention starts, and its first retirement waits for the lock of the vault
    let tree = TreeLock::default();
    rig.app.set_tree(&tree);
    rig.app.bind_vault(Some(&first), "addons");
    let held = tree.hold();
    assert_eq!(prune(&mut rig, action.clone()), [(ACCOUNT.to_string(), Ok(()))]);
    rig.app.bind_vault(Some(&b), "addons");
    drop(held);
    let why = pruned(&mut rig).unwrap_err();
    assert!(why.contains("another vault was opened"), "{why}");
    assert_eq!(notes(&b, &b.join("addons").join(FOLDER)), in_b, "the notes of the vault that was opened meanwhile are as they were");
    assert!(files_below(&b, &b.join(".trash")).is_empty(), "nothing of it was trashed");
    assert_eq!(rig.all_notes(), in_a, "and the first vault's notes were not touched either: the retirement did not run");
    // the next cleanup in the first vault goes on
    rig.app.bind_vault(Some(&first), "addons");
    assert_eq!(prune(&mut rig, action), [(ACCOUNT.to_string(), Ok(()))]);
    assert_eq!(pruned(&mut rig), Ok(1));
    assert_ne!(rig.all_notes(), in_a, "the old ticket is retired in the vault the cleanup was started for");
    assert_eq!(notes(&b, &b.join("addons").join(FOLDER)), in_b, "and still nothing in the other one");
}

// spec: EXT-410, ZAM-048, EXT-102
#[test]
fn ext_410_an_anonymizing_retention_that_waits_while_another_vault_is_opened_changes_no_note_in_either_vault_and_the_next_cleanup_goes_on() {
    retention_while_the_vault_changes("switch-anonymize", PruneAction::Anonymize);
}

// spec: EXT-410, ZAM-047, EXT-102
#[test]
fn ext_410_a_deleting_retention_that_waits_while_another_vault_is_opened_trashes_no_note_in_either_vault_and_the_next_cleanup_goes_on() {
    retention_while_the_vault_changes("switch-delete", PruneAction::Delete);
}

// spec: EXT-410
#[test]
fn ext_410_a_vault_that_is_closed_and_opened_again_while_the_sync_waits_keeps_that_run_cancelled_and_refused() {
    let Some(mut rig) = Rig::new("switch-closed") else { return };
    rig.server(|z| seed(z, 1));
    let first = rig.root.clone();
    let hold = rig.hold(ARTICLES);
    start(&mut rig, ACCOUNT, &first);
    hold.arrived();
    rig.app.bind_vault(None, "addons");
    rig.app.bind_vault(Some(&first), "addons");
    hold.release();
    assert_eq!(ended(&mut rig, 1).remove(0).outcome, Ran::Cancelled, "the vault is the same, the binding is not");
    assert!(rig.files().is_empty(), "the run of the earlier binding wrote nothing into the vault that is open again");
    assert_eq!(rig.run(true).outcome, Ran::Done);
    assert_eq!(rig.all_notes().len(), 1, "the next run writes the ticket");
}

// spec: EXT-410, ADDON-006
#[test]
fn ext_410_a_changed_addons_folder_is_another_binding_and_the_run_that_waits_writes_into_neither_folder() {
    let Some(mut rig) = Rig::new("switch-folder") else { return };
    rig.server(|z| seed(z, 1));
    let first = rig.root.clone();
    let hold = rig.hold(ARTICLES);
    start(&mut rig, ACCOUNT, &first);
    hold.arrived();
    rig.app.bind_vault(Some(&first), "elsewhere");
    hold.release();
    assert_eq!(ended(&mut rig, 1).remove(0).outcome, Ran::Cancelled);
    assert!(files_below(&first, &first.join("elsewhere")).is_empty() && rig.files().is_empty(), "no note in the old addons folder, none in the new one");
    rig.app.bind_vault(Some(&first), "addons");
    assert_eq!(rig.run(true).outcome, Ran::Done);
    assert_eq!(rig.all_notes().len(), 1);
}
