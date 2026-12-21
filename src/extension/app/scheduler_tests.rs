//! The host's scheduler (EXT-105): what a run sends, one run per account, the question of a big first sync, Cancel, a result that
//! is not a result, and the rules of when an account is due. The add-on is the recording one of `accounts::testkit`.

use super::*;
use crate::extension::accounts::testkit::{self, wait_for, Script};
use serde_json::json;
use shale_source_protocol::{feature, AccountSchema, PendingProposal};
use std::path::Path;

const FEATURES: [&str; 1] = [feature::SYNC_CONFIRM];

fn account(id: &str, on_start: bool, hours: u32) -> Account {
    let mut a = Account::new(&AccountSchema::default());
    a.id = id.to_string();
    a.sync_on_start = on_start;
    a.sync_hours = hours;
    a
}

fn finished(s: &mut Scheduler) -> Done {
    let mut got = None;
    wait_for("the run to end", || {
        got = s.poll().pop();
        got.is_some()
    });
    got.unwrap()
}

fn big() -> serde_json::Value {
    json!({"needs_confirm": {"count": 2500, "what": "tickets"}})
}

// spec: EXT-105
#[test]
fn ext_105_a_run_asks_for_everything_of_the_account_until_there_is_no_more_and_one_run_goes_at_a_time() {
    let script = Script::with_sync(&FEATURES, vec![json!({"more": true}), json!({})], false);
    let host = testkit::host("ext105run", &script, None);
    let mut s = Scheduler::default();
    let vault = Path::new("vault-a");
    s.start(host.requester(), "ext105run", "a1", vault, &Target::default(), || {}).unwrap();
    assert!(s.is_running("ext105run", "a1") && !s.is_running("ext105run", "a2"));
    let again = s.start(host.requester(), "ext105run", "a1", vault, &Target::default(), || {});
    assert!(again.unwrap_err().contains("running already"), "a second start of the same account is told so");
    let done = finished(&mut s);
    assert_eq!(done, Done { addon: "ext105run".into(), account: "a1".into(), outcome: Outcome::Done, counts: None });
    assert!(!s.is_running("ext105run", "a1") && s.last("ext105run", "a1") == Some(&Outcome::Done));
    assert_eq!(s.last("ext105run", "a1").unwrap().text(), "The last sync finished.");
    // `more` made a second call, both for everything of the account and with no token and nothing else
    let calls = script.seen(methods::SYNC);
    assert_eq!(calls, vec![json!({"account": "a1", "collection": "*"}); 2]);
    // the vault, the time zone, the account's record and the horizon are sent when the caller has them (EXT-099, EXT-103, EXT-104)
    let record = AccountRecord { name: "Work".into(), url: "https://zammad.example".into(), folder: "Tickets".into(), values: serde_json::Map::from_iter([("max_file_mb".to_string(), json!(25))]) };
    let target = Target { vault: Some("v1".into()), time_zone: Some("UTC0".into()), record: Some(record), horizon_months: Some(6), confirmed: false, manual: false, pending: Vec::new(), index_token: None };
    s.start(host.requester(), "ext105run", "a2", vault, &target, || {}).unwrap();
    finished(&mut s);
    assert_eq!(
        script.seen(methods::SYNC).last().unwrap(),
        &json!({"account": "a2", "collection": "*", "vault": "v1", "time_zone": "UTC0", "horizon_months": 6, "record": {"name": "Work", "url": "https://zammad.example", "folder": "Tickets", "max_file_mb": 25}})
    );
}

// spec: EXT-105
#[test]
fn ext_105_a_big_first_sync_waits_for_a_yes_and_only_a_yes_calls_sync_again_with_confirmed() {
    let script = Script::with_sync(&FEATURES, vec![big(), json!({})], false);
    let host = testkit::host("ext105ask", &script, None);
    let mut s = Scheduler::default();
    let vault = Path::new("vault-a");
    s.start(host.requester(), "ext105ask", "a1", vault, &Target::default(), || {}).unwrap();
    let done = finished(&mut s);
    let Outcome::NeedsConfirm(n) = &done.outcome else { panic!("{done:?}") };
    assert_eq!((n.count, n.what.as_deref()), (2500, Some("tickets")));
    assert_eq!(s.ask("ext105ask", "a1"), Some(n), "the question waits for the person");
    assert!(!s.due("ext105ask", &account("a1", true, 1), vault, Instant::now()), "an account that waits for a yes is not started again by itself");
    assert_eq!(script.seen(methods::SYNC).len(), 1, "nothing more was asked of the add-on");
    assert!(done.outcome.text().contains("2500 tickets"));
    // a yes: the question is gone, the run starts again with `confirmed`
    assert!(s.answer("ext105ask", "a1"));
    assert!(!s.answer("ext105ask", "a1") && s.ask("ext105ask", "a1").is_none());
    s.start(host.requester(), "ext105ask", "a1", vault, &Target { confirmed: true, ..Target::default() }, || {}).unwrap();
    assert_eq!(finished(&mut s).outcome, Outcome::Done);
    let calls = script.seen(methods::SYNC);
    assert_eq!((calls.len(), calls[0].get("confirmed"), &calls[1]["confirmed"]), (2, None, &json!(true)));
    // a no: it ends and writes nothing, and the add-on is not called again
    let script = Script::with_sync(&FEATURES, vec![big()], false);
    let host = testkit::host("ext105no", &script, None);
    s.start(host.requester(), "ext105no", "a1", vault, &Target::default(), || {}).unwrap();
    finished(&mut s);
    assert!(s.answer("ext105no", "a1"));
    assert!(!s.is_running("ext105no", "a1") && s.ask("ext105no", "a1").is_none());
    assert_eq!(script.seen(methods::SYNC).len(), 1);
}

// spec: EXT-105, EXT-015, EXT-058
#[test]
fn ext_105_cancel_sends_tasks_cancel_with_the_key_of_the_run_and_the_run_ends_cancelled() {
    let script = Script::with_sync(&FEATURES, vec![], true);
    let host = testkit::host("ext105cancel", &script, None);
    let mut s = Scheduler::default();
    s.start(host.requester(), "ext105cancel", "a1", Path::new("v"), &Target::default(), || {}).unwrap();
    wait_for("the sync request", || !script.seen(methods::SYNC).is_empty());
    assert!(s.poll().is_empty(), "the add-on holds the answer");
    s.cancel("ext105cancel", "a1");
    assert_eq!(finished(&mut s).outcome, Outcome::Cancelled);
    assert_eq!(script.seen(methods::TASKS_CANCEL), vec![json!({"key": "sync:a1"})], "once, with the key the add-on reports its progress under");
    assert_eq!(cancel_key("a1"), "sync:a1");
    assert_eq!(s.last("ext105cancel", "a1").unwrap().text(), "The last sync was cancelled.");
    s.cancel("ext105cancel", "nobody");
}

// spec: EXT-105
#[test]
fn ext_105_an_answer_that_is_not_a_result_and_a_stopped_add_on_end_the_run_as_failed() {
    let script = Script::with_sync(&FEATURES, vec![json!("nonsense")], false);
    let host = testkit::host("ext105bad", &script, None);
    let mut s = Scheduler::default();
    s.start(host.requester(), "ext105bad", "a1", Path::new("v"), &Target::default(), || {}).unwrap();
    let Outcome::Failed(why) = finished(&mut s).outcome else { panic!("a failure") };
    assert!(why.contains("not a result"), "{why}");
    assert!(s.last("ext105bad", "a1").unwrap().text().starts_with("The last sync failed: "));
    // an add-on that is gone answers every request with an error
    let requester = host.requester();
    drop(host);
    s.start(requester, "ext105bad", "a1", Path::new("v"), &Target::default(), || {}).unwrap();
    assert!(matches!(finished(&mut s).outcome, Outcome::Failed(_)));
}

// spec: EXT-105
#[test]
fn ext_105_an_account_is_due_at_the_start_and_every_so_many_hours_in_each_vault() {
    let (mut s, now) = (Scheduler::default(), Instant::now());
    let hour = |n: u64| now + Duration::from_secs(n * 3600);
    let (a, vault) = (account("a1", true, 2), Path::new("vault-a"));
    assert!(s.due("x", &a, vault, now), "never run in this vault: at the start");
    assert!(s.due("x", &a, vault, hour(5)), "and still, until a run has started");
    // a run starts (the interval counts from its start)
    s.started.insert((vault.to_path_buf(), ("x".into(), "a1".into())), now);
    assert!(!s.due("x", &a, vault, hour(1)) && s.due("x", &a, vault, hour(2)), "every 2 hours");
    assert!(s.due("x", &a, Path::new("vault-b"), now), "another vault is another start");
    // no run at the start: the interval counts from the first look
    let b = account("b1", false, 2);
    assert!(!s.due("x", &b, vault, now) && !s.due("x", &b, vault, hour(1)) && s.due("x", &b, vault, hour(2)));
    // no regular run: once at the start, never again
    let c = account("c1", true, 0);
    assert!(s.due("x", &c, vault, now));
    s.started.insert((vault.to_path_buf(), ("x".into(), "c1".into())), now);
    assert!(!s.due("x", &c, vault, hour(10_000)));
    let d = account("d1", false, 0);
    assert!(!s.due("x", &d, vault, now) && !s.due("x", &d, vault, hour(10_000)), "no start and no interval: only by hand");
    // an account that runs or waits for a yes is not due, and forgetting an account forgets its times
    s.asks.insert(("x".into(), "a1".into()), NeedsConfirm { count: 1, what: None });
    assert!(!s.due("x", &a, vault, hour(100)));
    s.forget("x", "a1");
    assert!(s.ask("x", "a1").is_none() && s.due("x", &a, vault, hour(100)), "forgotten: never run in this vault again");
}

// spec: ZAM-035, EXT-105, EXT-098
#[test]
fn zam_035_the_counts_of_a_run_are_the_line_of_the_account_that_the_sync_of_today_wrote() {
    let c = SyncCounts { new: 7, changed: 2, unchanged: 1, gone: 1, failed: 1, files: 3, too_big: 1, skipped: 4, conflicts: 1, lacked: vec!["users".into(), "tags".into()], notes: vec![] };
    // (the line that `RunResult::line` of the sync of today wrote for these counts, before `src/zammad/` was deleted)
    let today = "7 new, 2 changed, 1 unchanged, 3 files, 1 files too big, 5 repeated logos left out, 1 gone, 4 skipped (older than the limit, or removed by the retention), 3 conflict copies, 1 failed. The token could not read: users, tags";
    // the conflict copies and the repeated logos are what the host counted when it wrote the notes
    assert_eq!(counts_line(&c, 2, 5), today, "the same words in the same order");
    assert_eq!(counts_line(&SyncCounts::default(), 0, 0), "0 new, 0 changed, 0 unchanged");
}

// spec: ZAM-035, EXT-105, OWN-003
#[test]
fn zam_035_the_last_result_of_an_account_says_what_the_run_counted_and_what_the_host_wrote() {
    let mut s = Scheduler::default();
    let k = ("x".to_string(), "a1".to_string());
    s.last.insert(k.clone(), (Outcome::Done, Some(SyncCounts { new: 1, ..SyncCounts::default() })));
    assert_eq!(s.last_text("x", "a1").unwrap(), "The last sync finished. 1 new, 0 changed, 0 unchanged");
    s.wrote("x", "a1", 2, 1, 0);
    assert_eq!(s.last_text("x", "a1").unwrap(), "The last sync finished. 1 new, 0 changed, 0 unchanged, 1 repeated logos left out, 2 conflict copies");
    s.last.insert(k.clone(), (Outcome::Failed("no network".into()), Some(SyncCounts { failed: 1, ..SyncCounts::default() })));
    assert_eq!(s.last_text("x", "a1").unwrap(), "The last sync failed: no network. 0 new, 0 changed, 0 unchanged, 1 repeated logos left out, 2 conflict copies, 1 failed");
    // notes that a newer Shale wrote are left as they are, and that is said once for the run with their number (OWN-003)
    s.last.insert(k.clone(), (Outcome::Done, Some(SyncCounts { new: 1, ..SyncCounts::default() })));
    s.wrote("x", "a1", 0, 0, 2);
    s.wrote("x", "a1", 0, 0, 1);
    let said = s.last_text("x", "a1").unwrap();
    assert!(said.ends_with("3 notes were left as they are: a newer Shale wrote their check line. Update Shale.") && said.matches("Update Shale").count() == 1, "{said}");
    s.written.clear();
    // a run that said nothing has the sentence only, and an account that never ran has none
    s.last.insert(k, (Outcome::Cancelled, None));
    assert_eq!(s.last_text("x", "a1").unwrap(), "The last sync was cancelled.");
    assert!(s.last_text("x", "other").is_none());
    // forgetting the account forgets what was counted
    s.forget("x", "a1");
    assert!(s.last_text("x", "a1").is_none() && !s.written.contains_key(&("x".to_string(), "a1".to_string())));
}

// spec: EXT-115
#[test]
fn ext_115_a_run_or_a_retention_of_an_add_on_makes_the_add_on_busy_for_the_matching_of_its_contacts() {
    let script = Script::with_sync(&FEATURES, vec![], true);
    let host = testkit::host("ext115busy", &script, None);
    let mut s = Scheduler::default();
    assert!(!s.busy_for("ext115busy"));
    // a run of any account of the add-on, and only of that add-on
    s.start(host.requester(), "ext115busy", "a1", Path::new("v"), &Target::default(), || {}).unwrap();
    assert!(s.busy_for("ext115busy") && !s.busy_for("other"));
    s.cancel("ext115busy", "a1");
    finished(&mut s);
    assert!(!s.busy_for("ext115busy"), "the run ended");
    // a retention, until its end was taken in
    let params = UsagePrune { id: "zammad/tickets".into(), months: 3, action: shale_source_protocol::PruneAction::Anonymize, account: Some("a1".into()), vault: None, record: None };
    s.prune(host.requester(), "ext115busy", params, || {}).unwrap();
    assert!(s.busy_for("ext115busy") && !s.busy_for("other"));
    wait_for("the retention to end", || !s.poll_prunes().is_empty());
    assert!(!s.busy_for("ext115busy"));
}

// spec: EXT-410, EXT-105
#[test]
fn ext_410_a_run_that_left_its_vault_is_asked_once_to_stop_ends_cancelled_whatever_it_answers_keeps_its_counts_puts_no_question_and_is_due_again_there() {
    let vault = Path::new("vault-a");
    // the add-on answers a result when the cancel comes, and then a question of a big first sync
    for (id, answer) in [("ext410done", json!({"counts": {"new": 3}})), ("ext410ask", big())] {
        let script = Script::with_sync(&FEATURES, vec![answer], true);
        let host = testkit::host(id, &script, None);
        let mut s = Scheduler::default();
        let a1 = account("a1", true, 0);
        s.start(host.requester(), id, "a1", vault, &Target::default(), || {}).unwrap();
        assert!(!s.due(id, &a1, vault, Instant::now()), "a run that goes on is not due");
        wait_for("the sync request", || !script.seen(methods::SYNC).is_empty());
        // the window says it at every frame until the run has ended
        s.leave(id, "a1");
        s.leave(id, "a1");
        let done = finished(&mut s);
        assert_eq!(done.outcome, Outcome::Cancelled, "{id}: whatever the add-on answered");
        assert_eq!(done.counts.map(|c| c.new), if id == "ext410done" { Some(3) } else { None }, "{id}: the counts it had are kept");
        assert!(s.ask(id, "a1").is_none(), "{id}: no question is put to the person in another vault");
        assert_eq!(script.seen(methods::TASKS_CANCEL), vec![json!({"key": "sync:a1"})], "{id}: one cancel with the key of the run");
        assert_eq!(s.last(id, "a1"), Some(&Outcome::Cancelled));
        assert!(s.due(id, &a1, vault, Instant::now()), "{id}: due again in that vault with sync_on_start, as if none had run there");
    }
    // a work that is not there is left alone, and a run that did not leave ends as it came
    let script = Script::with_sync(&FEATURES, vec![big()], false);
    let host = testkit::host("ext410stay", &script, None);
    let mut s = Scheduler::default();
    s.leave("ext410stay", "nobody");
    s.start(host.requester(), "ext410stay", "a1", vault, &Target::default(), || {}).unwrap();
    assert!(matches!(finished(&mut s).outcome, Outcome::NeedsConfirm(_)));
    assert!(s.ask("ext410stay", "a1").is_some());
}

// spec: EXT-410
#[test]
fn ext_410_the_questions_of_a_vault_that_was_left_go_with_it_and_the_account_is_due_there_again() {
    let (mut s, now) = (Scheduler::default(), Instant::now());
    let (a, b) = (Path::new("vault-a"), Path::new("vault-b"));
    let one = account("a1", true, 0);
    for vault in [a, b] {
        s.started.insert((vault.to_path_buf(), ("x".into(), "a1".into())), now);
    }
    s.asks.insert(("x".into(), "a1".into()), NeedsConfirm { count: 9, what: None });
    assert!(!s.due("x", &one, a, now), "it ran in the vault, and a question waits");
    s.leave_asks(a);
    assert!(s.ask("x", "a1").is_none(), "the question is withdrawn");
    assert!(s.due("x", &one, a, now), "as if none had run in that vault");
    assert!(!s.due("x", &one, b, now), "the other vault keeps its time");
}

// spec: ZAM-059, EXT-105
#[test]
fn zam_059_a_run_the_person_started_says_so_and_a_scheduled_one_does_not() {
    let script = Script::with_sync(&FEATURES, vec![json!({}), json!({})], false);
    let host = testkit::host("zam059manual", &script, None);
    let mut s = Scheduler::default();
    let vault = Path::new("vault-a");
    s.start(host.requester(), "zam059manual", "a1", vault, &Target::default(), || {}).unwrap();
    finished(&mut s);
    s.start(host.requester(), "zam059manual", "a1", vault, &Target { manual: true, ..Target::default() }, || {}).unwrap();
    finished(&mut s);
    let calls = script.seen(methods::SYNC);
    assert_eq!(calls, vec![json!({"account": "a1", "collection": "*"}), json!({"account": "a1", "collection": "*", "manual": true})]);
}

// spec: EXT-289, EXT-004
#[test]
fn ext_289_a_run_names_the_pending_proposals_to_an_add_on_that_listed_the_feature_and_to_no_other() {
    let target = Target { pending: vec![PendingProposal { family: None, id: "7".into() }, PendingProposal { family: Some("contact".into()), id: "9".into() }], ..Target::default() };
    let named = json!([{"id": "7"}, {"family": "contact", "id": "9"}]);
    let mut s = Scheduler::default();
    // the add-on lists `sync-pending`: every call of the run carries the entries, and nothing about them is a text
    let script = Script::with_sync(&[feature::SYNC_CONFIRM, feature::SYNC_PENDING], vec![json!({"more": true}), json!({})], false);
    let host = testkit::host("ext289yes", &script, None);
    s.start(host.requester(), "ext289yes", "a1", Path::new("v"), &target, || {}).unwrap();
    assert_eq!(finished(&mut s).outcome, Outcome::Done);
    assert_eq!(script.seen(methods::SYNC), vec![json!({"account": "a1", "collection": "*", "pending": named}); 2]);
    // an add-on of before the feature: the call is the one it always got
    let script = Script::with_sync(&FEATURES, vec![json!({})], false);
    let host = testkit::host("ext289no", &script, None);
    s.start(host.requester(), "ext289no", "a1", Path::new("v"), &target, || {}).unwrap();
    assert_eq!(finished(&mut s).outcome, Outcome::Done);
    assert_eq!(script.seen(methods::SYNC), vec![json!({"account": "a1", "collection": "*"})], "no `pending` for an add-on that did not negotiate it");
    // nothing pending: no field at all, as before
    let script = Script::with_sync(&[feature::SYNC_CONFIRM, feature::SYNC_PENDING], vec![json!({})], false);
    let host = testkit::host("ext289none", &script, None);
    s.start(host.requester(), "ext289none", "a1", Path::new("v"), &Target::default(), || {}).unwrap();
    finished(&mut s);
    assert_eq!(script.seen(methods::SYNC), vec![json!({"account": "a1", "collection": "*"})]);
}

// spec: EXT-310, FRG-201
#[test]
fn ext_310_the_reserved_field_poll_minutes_sets_the_interval_in_minutes_from_the_time_the_caller_gives() {
    let vault = Path::new("vault-poll");
    let t0 = Instant::now();
    let minutes = |m: u64| Duration::from_secs(m * 60);
    // (the value of the field, the shortest time after which the account is due again; none: never)
    let cases: [(serde_json::Value, Option<Duration>); 6] =
        [(json!(5), Some(minutes(5))), (json!(1), Some(minutes(2))), (json!(0), None), (json!(99_999), Some(minutes(1440))), (json!(2.5), Some(minutes(2))), (json!("soon"), Some(minutes(60)))];
    for (value, every) in cases {
        let mut s = Scheduler::default();
        let mut a = account("p1", true, 1);
        a.values.insert(POLL_FIELD.into(), value.clone());
        assert!(s.due("x", &a, vault, t0), "at the start of Shale: {value}");
        s.started.insert((vault.to_path_buf(), key("x", "p1")), t0);
        match every {
            Some(every) => {
                assert!(!s.due("x", &a, vault, t0 + every - Duration::from_secs(1)), "not yet: {value}");
                assert!(s.due("x", &a, vault, t0 + every), "now: {value}");
            }
            None => assert!(!s.due("x", &a, vault, t0 + Duration::from_secs(10 * 24 * 3600)), "only at the start and by hand: {value}"),
        }
    }
    // an account without the field keeps its hours; 0 hours and no field is no regular run
    let mut s = Scheduler::default();
    let a = account("p2", true, 2);
    s.started.insert((vault.to_path_buf(), key("x", "p2")), t0);
    assert!(!s.due("x", &a, vault, t0 + Duration::from_secs(2 * 3600 - 1)) && s.due("x", &a, vault, t0 + Duration::from_secs(2 * 3600)));
    let a = account("p3", true, 0);
    s.started.insert((vault.to_path_buf(), key("x", "p3")), t0);
    assert!(!s.due("x", &a, vault, t0 + Duration::from_secs(30 * 24 * 3600)));
}

// spec: EXT-310, FRG-201
#[test]
fn ext_310_a_run_that_starts_is_counted_from_the_time_the_scheduler_was_given_and_a_view_asks_when_the_last_run_is_a_minute_old() {
    let script = Script::with_sync(&FEATURES, vec![json!({})], false);
    let host = testkit::host("ext310now", &script, None);
    let vault = Path::new("vault-now");
    let mut s = Scheduler::default();
    let a = account("p1", true, 1);
    let t0 = Instant::now() + Duration::from_secs(10_000);
    let minute = Duration::from_secs(60);
    assert!(s.stale("ext310now", "p1", vault, t0, minute), "never run in this session");
    assert!(s.due("ext310now", &a, vault, t0));
    s.start(host.requester(), "ext310now", "p1", vault, &Target::default(), || {}).unwrap();
    assert!(!s.stale("ext310now", "p1", vault, t0 + minute, minute), "one run per account: not while it goes");
    finished(&mut s);
    assert_eq!(s.started[&(vault.to_path_buf(), key("ext310now", "p1"))], t0, "counted from the time the caller gave, never from the machine's clock (DEV-130)");
    assert!(!s.stale("ext310now", "p1", vault, t0 + minute - Duration::from_secs(1), minute));
    assert!(s.stale("ext310now", "p1", vault, t0 + minute, minute), "the last run is a minute old");
    assert!(s.stale("ext310now", "p1", Path::new("another-vault"), t0, minute), "a run in another vault is another run");
    s.asks.insert(key("ext310now", "p1"), NeedsConfirm { count: 1, what: None });
    assert!(!s.stale("ext310now", "p1", vault, t0 + minute * 10, minute), "a run that waits for a yes is not asked again");
}

// spec: FRG-208, EXT-310, FRG-201
#[test]
fn ext_310_the_token_of_the_index_goes_with_the_first_sync_of_a_run_and_a_run_without_one_sends_none() {
    let script = Script::with_sync(&FEATURES, vec![json!({"more": true}), json!({})], false);
    let host = testkit::host("ext310token", &script, None);
    let mut s = Scheduler::default();
    let vault = Path::new("vault-token");
    s.start(host.requester(), "ext310token", "a1", vault, &Target { index_token: Some("cursors".into()), ..Target::default() }, || {}).unwrap();
    finished(&mut s);
    // the second call of a run that says `more` carries no token, as before
    assert_eq!(script.seen(methods::SYNC), vec![json!({"account": "a1", "collection": "*", "token": "cursors"}), json!({"account": "a1", "collection": "*"})]);
    s.start(host.requester(), "ext310token", "a2", vault, &Target::default(), || {}).unwrap();
    finished(&mut s);
    assert_eq!(script.seen(methods::SYNC).last().unwrap(), &json!({"account": "a2", "collection": "*"}), "no token for an add-on that keeps none: nothing changes for it");
}

// spec: EXT-310, FRG-201
#[test]
fn ext_310_a_try_that_failed_before_the_run_began_is_not_made_again_for_a_minute_by_the_scheduler_or_by_a_view() {
    let mut s = Scheduler::default();
    let (vault, t0) = (Path::new("vault-try"), Instant::now());
    let a = account("p1", true, 1);
    let mut tries = Vec::new();
    // a caller that asks every second for ten minutes, both ways, and whose start always fails before `start` (a refused folder, an add-on that does not start)
    for second in 0..600 {
        let now = t0 + Duration::from_secs(second);
        if s.due("x", &a, vault, now) || s.stale("x", "p1", vault, now, TRY_GAP) {
            s.tried("x", "p1", vault, now);
            tries.push(second);
        }
    }
    assert_eq!(tries, (0..10).map(|n| n * 60).collect::<Vec<_>>(), "one try a minute, not one a frame");
    // another account and another vault have their own tries, and forgetting the account forgets them
    assert!(s.due("x", &account("p2", true, 1), vault, t0 + Duration::from_secs(1)) && s.due("x", &a, Path::new("vault-other"), t0 + Duration::from_secs(1)));
    s.forget("x", "p1");
    assert!(s.due("x", &a, vault, t0 + Duration::from_secs(1)), "forgotten");
}

// spec: EXT-310, FRG-201
#[test]
fn ext_310_an_account_saved_before_the_field_existed_has_the_default_of_the_manifest_and_an_add_on_without_the_field_is_counted_as_before() {
    let schema: AccountSchema = serde_json::from_value(json!({"fields": [{"id": "poll_minutes", "label": "Every", "kind": "number", "default": 5}]})).unwrap();
    let (vault, t0) = (Path::new("vault-default"), Instant::now());
    let minutes = |m: u64| Duration::from_secs(m * 60);
    // the record has no value: five minutes count (it did not say 1 hour)
    let old = account("o1", true, 1);
    assert!(!old.values.contains_key(POLL_FIELD));
    let counted = with_poll_default(old.clone(), Some(&schema));
    assert_eq!(counted.values[POLL_FIELD], json!(5));
    let mut s = Scheduler::default();
    s.started.insert((vault.to_path_buf(), key("x", "o1")), t0);
    assert!(!s.due("x", &counted, vault, t0 + minutes(5) - Duration::from_secs(1)) && s.due("x", &counted, vault, t0 + minutes(5)));
    // a value the person set (also 0) wins, and a null is no value
    let mut zero = old.clone();
    zero.values.insert(POLL_FIELD.into(), json!(0));
    assert_eq!(with_poll_default(zero, Some(&schema)).values[POLL_FIELD], json!(0));
    let mut null = old.clone();
    null.values.insert(POLL_FIELD.into(), serde_json::Value::Null);
    assert_eq!(with_poll_default(null, Some(&schema)).values[POLL_FIELD], json!(5));
    // an add-on that does not declare the field, or has no manifest: as before, its hours
    let other: AccountSchema = serde_json::from_value(json!({"fields": [{"id": "folder_x", "label": "X", "kind": "text"}]})).unwrap();
    for schema in [Some(&other), None] {
        let same = with_poll_default(old.clone(), schema);
        assert_eq!(same.values, old.values);
        let mut s = Scheduler::default();
        s.started.insert((vault.to_path_buf(), key("x", "o1")), t0);
        assert!(!s.due("x", &same, vault, t0 + minutes(59)) && s.due("x", &same, vault, t0 + minutes(60)), "one hour, as before");
    }
}

// spec: EXT-313
#[test]
fn ext_313_the_notes_of_a_run_follow_its_counts_in_words() {
    let c = SyncCounts { new: 3, notes: vec!["o/gone was not found on the forge.".into(), "o/big has more than 5000 items: the newest are in the index.".into()], ..SyncCounts::default() };
    assert_eq!(counts_line(&c, 0, 0), "3 new, 0 changed, 0 unchanged. o/gone was not found on the forge. o/big has more than 5000 items: the newest are in the index");
    assert_eq!(counts_line(&SyncCounts::default(), 0, 0), "0 new, 0 changed, 0 unchanged");
}
