//! The Zammad add-on with two accounts (EXT-412, #1514): the add-on does one request at a time and answers a second one `busy`, so the host runs the syncs and
//! the retentions of its accounts one after the other. The real add-on runs behind the real [`AddonsApp`] with the pretend server, whose request is held (`Rig::hold`)
//! while the second account's sync is asked for, so the add-on really is in a run when it is. Nothing waits for a clock: the test learns that the request arrived
//! and lets it go.

use super::kit::{files_below, notes, seed, Rig, ACCOUNT};
use crate::extension::app::scheduler::{Done, Outcome as Ran};
use crate::extension::app::testkit::{wait_for, waker};
use crate::extension::app::{Prune, RunEnv};
use crate::git::TreeLock;
use serde_json::json;
use shale_addon_zammad::retention::CACHE_ID;
use shale_source_protocol::PruneAction;
use std::time::Instant;

/// The request that reaches the pretend server first for a ticket that is fetched: its articles.
const ARTICLES: &str = "/ticket_articles/by_ticket/1";

/// The second account and its folder below the addons folder.
const OTHER: &str = "Other";
const OTHER_FOLDER: &str = "Zammad-Other";

/// A rig with two accounts and this computer as the one that syncs the vault.
fn two_accounts(tag: &str) -> Option<Rig> {
    let mut rig = Rig::new(tag)?;
    rig.add_account(OTHER, OTHER_FOLDER);
    rig.app.claim(&rig.root, "zammad", "me").unwrap();
    Some(rig)
}

/// One frame of the window: the line and the due syncs, then the syncs that ended.
fn frame(rig: &mut Rig) -> Vec<Done> {
    rig.app.schedule(&rig.addons, &rig.enabled, Some(&rig.root), "me", &waker(), Instant::now());
    rig.app.poll_syncs()
}

/// Frames until `n` syncs have ended.
fn until(rig: &mut Rig, n: usize) -> Vec<Done> {
    let mut done = Vec::new();
    wait_for("the syncs to end", || {
        done.extend(frame(rig));
        done.len() >= n
    });
    done
}

/// The syncs that ended, without a frame that starts anything.
fn ended(rig: &mut Rig, n: usize) -> Vec<Done> {
    let mut done = Vec::new();
    wait_for("the runs to end", || {
        done.extend(rig.app.poll_syncs());
        done.len() >= n
    });
    done
}

/// What the rows of Settings → Add-ons say of each account: `Work:syncing`, `Other:waiting`.
fn states(rig: &mut Rig) -> Vec<String> {
    let view = rig.app.accounts_view(&rig.addons, Some(&rig.root), "me");
    let rows = view.into_iter().find(|v| v.id == "zammad").map(|v| v.rows).unwrap_or_default();
    rows.into_iter()
        .map(|r| {
            format!(
                "{}:{}",
                r.account.id,
                if r.syncing {
                    "syncing"
                } else if r.waiting {
                    "waiting"
                } else {
                    "idle"
                }
            )
        })
        .collect()
}

/// Both accounts have synced into the vault, and the second ticket of the server is last updated in 2001.
fn synced_with_an_old_ticket(rig: &mut Rig) {
    rig.server(|z| {
        seed(z, 2);
        z.tickets.iter_mut().find(|t| t["id"] == 2).unwrap()["updated_at"] = json!("2001-01-01T00:00:00.000Z");
    });
    assert_eq!(rig.sync().outcome, Ran::Done);
    rig.app.sync_now(&rig.addons, "zammad", OTHER, &rig.root, true, &RunEnv { enabled: &rig.enabled, waker: &waker() }).unwrap();
    assert_eq!(rig.finish().outcome, Ran::Done);
}

/// The retention of the tickets is on (120 months, delete) in the settings of this frame, as the window hands it over before the line starts something (EXT-412);
/// none: it is off.
fn retention(rig: &mut Rig, on: bool) {
    let job = on.then(|| (("zammad".to_string(), CACHE_ID.to_string()), (120, PruneAction::Delete)));
    rig.app.set_retentions(job.into_iter().collect());
}

fn prune(rig: &mut Rig) -> Vec<(String, Result<(), String>)> {
    let job = Prune { addon: "zammad", cache: CACHE_ID, months: 120, action: PruneAction::Delete };
    rig.app.prune(&rig.addons, &job, &rig.root, &rig.enabled, &waker())
}

fn other_notes(rig: &Rig, root: &std::path::Path) -> usize {
    notes(root, &root.join("addons").join(OTHER_FOLDER)).len()
}

// spec: EXT-412, EXT-105
#[test]
fn ext_412_two_accounts_due_at_once_both_sync_one_after_the_other_and_both_write_their_notes_in_the_vault_they_were_asked_for() {
    let Some(mut rig) = two_accounts("queue-due") else { return };
    rig.server(|z| seed(z, 1));
    let hold = rig.hold(ARTICLES);
    // both are due in the same frame: the first one's request leaves and waits for the server
    frame(&mut rig);
    hold.arrived();
    assert_eq!(states(&mut rig), ["Work:syncing", "Other:waiting"], "the second account is not refused as busy, it waits and the row says so");
    assert!(frame(&mut rig).is_empty());
    hold.release();
    let done = until(&mut rig, 2);
    assert!(done.iter().all(|d| d.outcome == Ran::Done), "neither sync was refused as busy: {done:?}");
    rig.app.settle_proposals(&mut rig.vault, &rig.grants);
    assert_eq!(rig.all_notes().len(), 1, "the notes of the first account");
    assert_eq!(other_notes(&rig, &rig.root), 1, "and the notes of the second one, written in the vault it was asked for");
    assert_eq!(states(&mut rig), ["Work:idle", "Other:idle"]);
    assert!(rig.app.schedule(&rig.addons, &rig.enabled, Some(&rig.root), "me", &waker(), Instant::now()).is_empty(), "both have started in their time: neither is due again");
}

// spec: EXT-412, ZAM-049, EXT-102
#[test]
fn ext_412_the_retention_of_two_accounts_runs_one_after_the_other_and_both_are_answered() {
    let Some(mut rig) = two_accounts("queue-retention") else { return };
    synced_with_an_old_ticket(&mut rig);
    assert_eq!(rig.all_notes().len(), 2);
    retention(&mut rig, true);
    assert_eq!(prune(&mut rig), [(ACCOUNT.to_string(), Ok(())), (OTHER.to_string(), Ok(()))], "the second account's retention waits and is no refusal");
    let mut got = Vec::new();
    wait_for("both retentions to end", || {
        rig.app.schedule(&rig.addons, &rig.enabled, Some(&rig.root), "me", &waker(), Instant::now());
        got.extend(rig.app.poll_prunes());
        got.len() >= 2
    });
    assert_eq!(got.iter().map(|p| (p.account.as_str(), p.result.clone())).collect::<Vec<_>>(), [(ACCOUNT, Ok(1)), (OTHER, Ok(1))]);
    assert_eq!(rig.all_notes().len(), 1, "the old ticket of the first account is retired");
    assert_eq!(other_notes(&rig, &rig.root), 1, "and the one of the second account");
}

// spec: EXT-412, EXT-410
#[test]
fn ext_412_a_sync_that_waits_while_another_vault_is_opened_is_never_sent_there_and_is_due_again_in_its_own_vault() {
    let Some(mut rig) = two_accounts("queue-switch-sync") else { return };
    rig.server(|z| seed(z, 1));
    let (a, b) = (rig.root.clone(), rig.other_vault("vault-b"));
    let hold = rig.hold(ARTICLES);
    frame(&mut rig);
    hold.arrived();
    assert_eq!(states(&mut rig), ["Work:syncing", "Other:waiting"]);
    rig.app.bind_vault(Some(&b), "addons");
    assert!(!rig.app.has_waiting(), "what waited for the vault that was left is gone");
    hold.release();
    let done = ended(&mut rig, 1);
    assert_eq!((done[0].account.as_str(), &done[0].outcome), (ACCOUNT, &Ran::Cancelled), "the run that was going is left and cancelled, as before");
    assert!(files_below(&b, &b.join("addons")).is_empty(), "nothing was written in the vault that was opened");
    assert!(rig.files().is_empty() && other_notes(&rig, &a) == 0, "and nothing in the first one");
    assert!(rig.app.poll_syncs().is_empty(), "nothing of the sync that waited came out as a run");
    // the first vault is open again: both accounts are due as if none had run there, one after the other
    rig.app.bind_vault(Some(&a), "addons");
    let done = until(&mut rig, 2);
    assert!(done.iter().all(|d| d.outcome == Ran::Done), "{done:?}");
    rig.app.settle_proposals(&mut rig.vault, &rig.grants);
    assert_eq!((rig.all_notes().len(), other_notes(&rig, &a)), (1, 1));
    assert!(files_below(&b, &b.join("addons")).is_empty(), "and still nothing in the vault that was opened");
}

// spec: EXT-412, EXT-410
#[test]
fn ext_412_a_retention_that_waits_while_another_vault_is_opened_is_answered_with_words_and_changes_no_note_in_either_vault() {
    let Some(mut rig) = two_accounts("queue-switch-retention") else { return };
    synced_with_an_old_ticket(&mut rig);
    let (a, b) = (rig.root.clone(), rig.other_vault("vault-b"));
    let (in_a, in_other) = (rig.all_notes(), other_notes(&rig, &a));
    let tree = TreeLock::default();
    rig.app.set_tree(&tree);
    let held = tree.hold();
    assert_eq!(prune(&mut rig), [(ACCOUNT.to_string(), Ok(())), (OTHER.to_string(), Ok(()))]);
    rig.app.bind_vault(Some(&b), "addons");
    drop(held);
    let mut got = Vec::new();
    wait_for("both retentions to be answered", || {
        got.extend(rig.app.poll_prunes());
        got.len() >= 2
    });
    got.sort_by(|x, y| x.account.cmp(&y.account));
    assert_eq!(got.iter().map(|p| p.account.as_str()).collect::<Vec<_>>(), [OTHER, ACCOUNT]);
    for p in &got {
        assert!(p.result.as_ref().unwrap_err().contains("another vault was opened"), "{p:?}");
    }
    assert!(!rig.app.has_waiting());
    assert_eq!(rig.all_notes(), in_a, "no note of the first vault was touched: the retirement did not run");
    assert_eq!(other_notes(&rig, &a), in_other);
    assert!(files_below(&b, &b.join("addons")).is_empty() && files_below(&b, &b.join(".trash")).is_empty());
}

// spec: EXT-412, ZAM-046, EXT-102
#[test]
fn ext_412_a_retention_that_waits_and_is_switched_off_meanwhile_retires_nothing_of_its_account() {
    let Some(mut rig) = two_accounts("queue-retention-off") else { return };
    synced_with_an_old_ticket(&mut rig);
    let root = rig.root.clone();
    let (in_first, in_other) = (rig.all_notes(), notes(&root, &root.join("addons").join(OTHER_FOLDER)));
    assert!(!in_other.is_empty(), "the second account has its notes, the old ticket's too");
    retention(&mut rig, true);
    assert_eq!(prune(&mut rig), [(ACCOUNT.to_string(), Ok(())), (OTHER.to_string(), Ok(()))], "the second account's retention waits");
    // the person switches the retention off (or takes the yes back) before its turn: the frame hands over no retention
    retention(&mut rig, false);
    let mut got = Vec::new();
    wait_for("both retentions to be answered", || {
        rig.app.schedule(&rig.addons, &rig.enabled, Some(&rig.root), "me", &waker(), Instant::now());
        got.extend(rig.app.poll_prunes());
        got.len() >= 2
    });
    assert_eq!((got[0].account.as_str(), &got[0].result), (ACCOUNT, &Ok(1)), "the retention that had begun runs to its end with the setting it began with");
    assert_eq!(got[1].account, OTHER);
    assert!(got[1].result.as_ref().unwrap_err().contains("switched off"), "{got:?}");
    assert_ne!(rig.all_notes(), in_first, "the old ticket of the first account is retired");
    assert_eq!(notes(&root, &root.join("addons").join(OTHER_FOLDER)), in_other, "the notes of the second account, its old ticket's note too, are as they were");
    assert!(!rig.app.has_waiting());
}
