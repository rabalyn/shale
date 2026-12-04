//! The retention of the Zammad add-on end to end (ZAM-046 to ZAM-049, ZAM-119, EXT-102, EXT-105): the host's cleanup sends
//! `usage/prune` for each account with its record and the opaque vault id, the add-on decides which tickets are old and asks the
//! host to carry it out through `vault/retire`, and it never needs Zammad to do it.

use super::kit::{seed, Rig, ACCOUNT};
use crate::extension::app::scheduler::Outcome as Ran;
use crate::extension::app::testkit::{wait_for, waker};
use crate::extension::app::Prune;
use serde_json::json;
use shale_addon_zammad::retention::CACHE_ID;
use shale_source_protocol::PruneAction;

/// Ticket 2 of the rig is last updated in 2001, far older than the longest retention of 10 years; ticket 1 is from the same month as
/// the pretend server's clock.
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

// spec: ZAM-047, ZAM-048, ZAM-049, EXT-102, EXT-105
#[test]
fn zam_047_the_retention_trashes_an_old_ticket_through_the_host_without_asking_zammad_and_no_run_fetches_it_again() {
    let Some(mut rig) = Rig::new("retire-delete") else { return };
    old_ticket(&rig);
    assert_eq!(rig.sync().outcome, Ran::Done);
    assert_eq!(rig.all_notes().len(), 2);
    // offline: the add-on needs no Zammad to retire (ZAM-048)
    let mark = rig.server(|z| {
        z.unreachable = true;
        z.requests.len()
    });
    assert_eq!(prune(&mut rig, PruneAction::Delete), [(ACCOUNT.to_string(), Ok(()))]);
    assert_eq!(pruned(&mut rig), Ok(1));
    assert!(rig.server(|z| z.requests.len()) == mark, "the retention asked Zammad nothing");
    let left = rig.all_notes();
    assert_eq!(left.len(), 1, "{:?}", left.keys());
    assert!(left.values().next().unwrap().contains("zammad-id: 1\n"), "the young ticket stays");
    let trash = crate::addon_zammad::kit::files_below(&rig.root, &rig.root.join(".trash"));
    assert!(trash.iter().any(|f| f.ends_with("Ticket 2 about printers.md")), "the note is in the vault's trash (VAULT-019): {trash:?}");
    // a later run does not write the retired ticket again (ZAM-049)
    rig.server(|z| z.unreachable = false);
    let r = rig.sync().counts.unwrap();
    assert_eq!((r.new, r.failed), (0, 0), "{r:?}");
    assert_eq!(rig.all_notes().len(), 1, "the retired ticket is not written again");
}

// spec: ZAM-048, EXT-102
#[test]
fn zam_048_anonymize_works_offline_from_the_names_the_sync_kept_and_leaves_a_young_ticket_alone() {
    let Some(mut rig) = Rig::new("retire-anonymize") else { return };
    old_ticket(&rig);
    assert_eq!(rig.sync().outcome, Ran::Done);
    rig.server(|z| z.unreachable = true);
    assert_eq!(prune(&mut rig, PruneAction::Anonymize), [(ACCOUNT.to_string(), Ok(()))]);
    assert_eq!(pruned(&mut rig), Ok(1));
    let note = rig.note(2);
    assert!(note.contains("zammad-anonymized: "), "the note is frozen: {note}");
    assert!(!note.contains("zammad-hash"), "the fingerprint is dropped: {note}");
    assert!(!note.contains("Mustermann") && !note.contains("kunde.example"), "the pairs of the add-on are applied to the whole note: {note}");
    assert!(note.contains("Ticket 2 about printers") || note.contains("# "), "the ticket is still a note");
    let young = rig.note(1);
    assert!(young.contains("Mustermann") && !young.contains("zammad-anonymized"), "{young}");
    // a later run leaves the anonymized note alone (ZAM-048)
    rig.server(|z| z.unreachable = false);
    rig.sync();
    assert_eq!(rig.note(2), note);
}

// spec: ZAM-049, EXT-102, EXT-105
#[test]
fn zam_049_a_retention_never_runs_together_with_a_sync_of_the_account_and_a_sync_waits_for_it() {
    let Some(mut rig) = Rig::new("retire-overlap") else { return };
    old_ticket(&rig);
    assert_eq!(rig.sync().outcome, Ran::Done);
    // a sync is going: the retention of the account is told so and starts nothing
    rig.app.sync_now(&rig.addons, "zammad", ACCOUNT, &rig.root, true, &crate::extension::app::RunEnv { enabled: &rig.enabled, waker: &waker() }).unwrap();
    let started = prune(&mut rig, PruneAction::Delete);
    assert!(started[0].1.as_ref().unwrap_err().contains("running"), "{started:?}");
    rig.finish();
    // the retention is going: a sync is told so
    assert_eq!(prune(&mut rig, PruneAction::Delete)[0].1, Ok(()));
    let again = rig.try_start();
    assert!(again.unwrap_err().contains("retention"), "a sync waits for the retention of the account");
    let _ = pruned(&mut rig);
}
