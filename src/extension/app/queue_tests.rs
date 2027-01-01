//! The line of an add-on's syncs and retentions in the add-on state (EXT-412, #1514): an add-on does one request at a time, so what is asked for while it has a run or
//! a retention going waits and starts when the add-on is free. The add-on is the scripted one of `testkit` (`paper`), which can keep a `sync` or a `usage/prune` until
//! the test lets it go and then answers every other request `busy`, as the SDK does; `Script::events` is the order in which it saw its runs. Nothing waits for a
//! clock: the test learns that the add-on has the request, and where it polls it polls a condition with a long deadline.

use super::accounts::AccountRow;
use super::accounts_tests::account;
use super::queue::RETENTION_OFF;
use super::scheduler::{Done, Outcome, PruneDone};
use super::testkit::{wait_for, waker, with_settings, Fixture, CRASH, PAPER_ACCOUNTS, RELEASE};
use super::{AddonsApp, Prune, RunEnv};
use crate::chat::Waker;
use crate::extension::accounts::model;
use crate::extension::host::{Pending, Status};
use serde_json::{json, Map, Value};
use shale_source_protocol::{methods, PruneAction};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use test_dir::TestDir;

const ADD_ON: &str = "paper";

/// The cache whose retention the tests ask for.
const CACHE: &str = "tickets";

/// The add-on with its accounts, a vault and a second vault; this computer syncs the vault.
struct Rig {
    f: Fixture,
    addons: Map<String, Value>,
    enabled: Vec<String>,
    _vault: TestDir,
    root: PathBuf,
    other: TestDir,
    w: Waker,
}

impl Rig {
    fn new(tag: &str, accounts: &[&str]) -> Rig {
        let mut f = with_settings(tag, PAPER_ACCOUNTS);
        let vault = TestDir::new(&format!("{tag}-vault"));
        let root = vault.to_path_buf();
        let mut addons = Map::new();
        for id in accounts {
            model::upsert(&mut addons, ADD_ON, account(id));
        }
        f.app.claim(&root, ADD_ON, "laptop").unwrap();
        f.app.bind_vault(Some(&root), "addons");
        Rig { f, addons, enabled: vec![ADD_ON.to_string()], _vault: vault, root, other: TestDir::new(&format!("{tag}-other")), w: waker() }
    }

    /// A sync of `id` that nobody asked for by hand and that nobody said yes to.
    fn sync(&mut self, id: &str) -> Result<(), String> {
        self.f.app.sync_now(&self.addons, ADD_ON, id, &self.root, false, &RunEnv { enabled: &self.enabled, waker: &self.w })
    }

    /// "Sync now" on `id`.
    fn by_hand(&mut self, id: &str) -> Result<(), String> {
        self.f.app.sync_by_hand(&self.addons, ADD_ON, id, &self.root, &RunEnv { enabled: &self.enabled, waker: &self.w })
    }

    /// The person's yes to the question of `id`.
    fn confirmed(&mut self, id: &str) -> Result<(), String> {
        self.f.app.sync_now(&self.addons, ADD_ON, id, &self.root, true, &RunEnv { enabled: &self.enabled, waker: &self.w })
    }

    /// The cleanup of the cache for every account, with the months and the action of the job that is asked for (3 months, delete).
    fn prune(&mut self) -> Vec<(String, Result<(), String>)> {
        let root = self.root.clone();
        self.prune_in(&root)
    }

    /// The cleanup of the cache for every account in the vault `vault`.
    fn prune_in(&mut self, vault: &Path) -> Vec<(String, Result<(), String>)> {
        let job = Prune { addon: ADD_ON, cache: CACHE, months: 3, action: PruneAction::Delete };
        self.f.app.prune(&self.addons, &job, vault, &self.enabled, &self.w)
    }

    /// The retention of the cache is on with `job` (months and action) in the settings of this frame, as the window hands it over before the line starts something;
    /// none: it is off, or waits for the person's yes again (EXT-412).
    fn retention(&mut self, job: Option<(u32, PruneAction)>) {
        let on = job.map(|j| ((ADD_ON.to_string(), CACHE.to_string()), j));
        self.f.app.set_retentions(on.into_iter().collect());
    }

    /// "Sync now" on `id` in the vault `vault`.
    fn by_hand_in(&mut self, vault: &Path, id: &str) -> Result<(), String> {
        self.f.app.sync_by_hand(&self.addons, ADD_ON, id, vault, &RunEnv { enabled: &self.enabled, waker: &self.w })
    }

    /// One frame of the window with `vault` as the open one: the line, then the syncs that ended.
    fn frame_in(&mut self, vault: &Path) -> Vec<Done> {
        self.f.app.schedule(&self.addons, &self.enabled, Some(vault), "laptop", &self.w, Instant::now());
        self.f.app.poll_syncs()
    }

    /// Whether the scheduler would ask for a sync of `id` in `vault` now.
    fn due_in(&mut self, vault: &Path, id: &str) -> bool {
        self.f.app.scheduler.due(ADD_ON, &account(id), vault, Instant::now())
    }

    /// The person starts an action of `a1` in the vault that is bound now, and the add-on keeps it without an answer, as it does while it waits for its server: every
    /// other request but a ping is answered `busy` meanwhile. Returns when the add-on has it.
    fn hold_action(&mut self) -> Pending {
        self.f.script.hold(&[methods::INVOKE]);
        // (an action is started in a running add-on: the window starts it when the person opens its page)
        self.f.app.start(ADD_ON, &self.enabled, &self.w).expect("the add-on starts");
        let pending = self.f.app.request(ADD_ON, methods::INVOKE, json!({"action": "open", "account": "a1"})).expect("the add-on is started");
        wait_for("the add-on to have the action", || !self.f.script.seen(methods::INVOKE).is_empty());
        self.f.script.hold(&[]);
        pending
    }

    /// The add-on answers the action it keeps; when this returns the host has forgotten the request.
    fn end_action(&mut self, action: Pending) {
        self.release();
        let answer = action.wait(test_dir::HANG_GUARD).expect("an answer in time");
        assert!(answer.is_ok(), "{answer:?}");
    }

    /// One frame of the window: the line and the due syncs, then the syncs that ended.
    fn frame(&mut self) -> Vec<Done> {
        self.f.app.schedule(&self.addons, &self.enabled, Some(&self.root), "laptop", &self.w, Instant::now());
        self.f.app.poll_syncs()
    }

    /// Frames until `syncs` syncs and `prunes` retentions have ended; what ended, in order.
    fn until(&mut self, syncs: usize, prunes: usize) -> (Vec<Done>, Vec<PruneDone>) {
        let (mut done, mut pruned) = (Vec::new(), Vec::new());
        wait_for("the syncs and the retentions to end", || {
            done.extend(self.frame());
            pruned.extend(self.f.app.poll_prunes());
            done.len() >= syncs && pruned.len() >= prunes
        });
        (done, pruned)
    }

    /// The syncs that ended, without a frame that starts anything: for a test that bound another vault than the one the frames are for.
    fn ended(&mut self, n: usize) -> Vec<Done> {
        let mut done = Vec::new();
        wait_for("the runs to end", || {
            done.extend(self.f.app.poll_syncs());
            done.len() >= n
        });
        done
    }

    /// Waits until the add-on has had `n` requests for a run (a sync or a retention).
    fn started(&self, n: usize) {
        wait_for("the add-on to have the requests", || self.f.script.events().iter().filter(|e| e.starts_with("start:")).count() >= n);
    }

    /// How many runs the add-on was asked for.
    fn asked(&self) -> usize {
        self.f.script.events().iter().filter(|e| e.starts_with("start:")).count()
    }

    /// The add-on answers the request it keeps.
    fn release(&mut self) {
        let answer = self.f.app.request(ADD_ON, RELEASE, json!({})).expect("the add-on is started").wait(test_dir::HANG_GUARD).expect("an answer in time");
        assert!(answer.is_ok(), "{answer:?}");
    }

    /// The row of account `id` as Settings → Add-ons lists it.
    fn row(&mut self, id: &str) -> AccountRow {
        let view = self.f.app.accounts_view(&self.addons, Some(&self.root), "laptop");
        view.into_iter().find(|v| v.id == ADD_ON).expect("the add-on has accounts to show").rows.into_iter().find(|r| r.account.id == id).expect("the account is listed")
    }

    /// Whether the scheduler would ask for a sync of `id` at `at` (it never ran, or its interval has passed).
    fn due(&mut self, id: &str, at: Instant) -> bool {
        self.f.app.scheduler.due(ADD_ON, &account(id), &self.root, at)
    }
}

fn hold_sync(r: &Rig) {
    r.f.script.hold(&[methods::SYNC]);
}

// spec: EXT-412
#[test]
fn ext_412_two_accounts_due_at_once_are_asked_one_after_the_other_and_the_interval_of_the_second_counts_from_its_real_start() {
    let mut r = Rig::new("q-due", &["a1", "a2"]);
    hold_sync(&r);
    assert_eq!(r.f.app.schedule(&r.addons, &r.enabled, Some(&r.root), "laptop", &r.w, Instant::now()), [ADD_ON]);
    r.started(1);
    assert_eq!(r.f.script.events(), ["start:sync:a1"], "the second request does not leave while the first one is going");
    let (first, second) = (r.row("a1"), r.row("a2"));
    assert!(first.syncing && !first.waiting, "{first:?}");
    assert!(second.waiting && !second.syncing, "the row of the account that waits says so: {second:?}");
    assert!(r.due("a2", Instant::now()), "a sync that waits has not started: its interval has not begun");
    for _ in 0..3 {
        assert!(r.frame().is_empty(), "nothing else starts or ends while the add-on holds the first run");
    }
    assert_eq!(r.asked(), 1);
    r.f.script.hold(&[]);
    r.release();
    let (done, _) = r.until(2, 0);
    assert!(done.iter().all(|d| d.outcome == Outcome::Done), "{done:?}");
    assert_eq!(r.f.script.events(), ["start:sync:a1", "end:sync:a1", "start:sync:a2", "end:sync:a2"], "no request was refused as busy: the second left after the first had ended");
    assert!(!r.due("a2", Instant::now()), "the interval of the second sync counts from the start it really had");
    assert!(r.due("a2", Instant::now() + Duration::from_secs(3601)));
    assert!(!r.row("a2").waiting);
}

// spec: EXT-412
#[test]
fn ext_412_sync_now_on_a_second_account_waits_and_runs_as_the_person_asked_and_a_second_ask_for_it_is_merged() {
    let mut r = Rig::new("q-manual", &["a1", "a2"]);
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    r.by_hand("a2").unwrap();
    assert!(r.row("a2").waiting && !r.row("a2").syncing);
    // the person's yes (or a scheduled ask) for the account that waits is the same entry, with both things it is for
    r.confirmed("a2").unwrap();
    r.f.script.hold(&[]);
    r.release();
    let (done, _) = r.until(2, 0);
    assert_eq!(done.len(), 2);
    let sent = r.f.script.seen(methods::SYNC);
    assert_eq!(sent.len(), 2, "one request for the account, not two: {sent:?}");
    assert_eq!(sent[1]["account"], json!("a2"));
    let flag = |i: usize, name: &str| sent[i][name].as_bool().unwrap_or(false);
    assert!(!flag(0, "manual") && !flag(0, "confirmed"));
    assert!(flag(1, "manual") && flag(1, "confirmed"), "the run says it was asked for by hand and after a yes: {:?}", sent[1]);
}

// spec: EXT-412
#[test]
fn ext_412_the_retentions_of_two_accounts_and_a_sync_of_one_of_them_run_one_after_the_other_and_every_retention_is_answered() {
    let mut r = Rig::new("q-prune", &["a1", "a2"]);
    r.f.script.hold(&[methods::USAGE_PRUNE]);
    r.retention(Some((3, PruneAction::Delete)));
    assert_eq!(r.prune(), [("a1".to_string(), Ok(())), ("a2".to_string(), Ok(()))], "the second account's retention waits and is no refusal");
    r.started(1);
    // a sync of the account whose retention waits is asked for too: it waits behind it
    r.by_hand("a2").unwrap();
    assert!(r.row("a2").waiting);
    r.release();
    let (_, first) = r.until(0, 1);
    assert_eq!((first[0].account.as_str(), first[0].cache.as_str(), &first[0].result), ("a1", CACHE, &Ok(0)));
    // the frame in which the add-on is free starts what waits first
    r.frame();
    r.started(2);
    assert_eq!(r.f.script.events(), ["start:usage/prune:a1", "end:usage/prune:a1", "start:usage/prune:a2"], "the retention of the second account left after the first had ended");
    r.release();
    let (done, second) = r.until(1, 1);
    assert_eq!((second[0].account.as_str(), &second[0].result), ("a2", &Ok(0)));
    assert_eq!((done[0].account.as_str(), &done[0].outcome), ("a2", &Outcome::Done));
    assert_eq!(r.f.script.events()[3..], ["end:usage/prune:a2", "start:sync:a2", "end:sync:a2"]);
}

/// A sync of `a2` waits behind the held run of `a1`, then `switch` changes what the services are bound to: what waited never starts, `a2` is due again as if it had
/// not run in the vault, and nothing of what waited was remembered by the services.
fn left_waiting(tag: &str, switch: impl FnOnce(&mut AddonsApp, &Path, &Path)) {
    let mut r = Rig::new(tag, &["a1", "a2"]);
    // a2 ran in this vault before: its interval is going (no frame meanwhile: one would put the due sync of a1 in the line)
    r.sync("a2").unwrap();
    r.ended(1);
    assert!(!r.due("a2", Instant::now()));
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(2);
    r.by_hand("a2").unwrap();
    assert!(r.row("a2").waiting);
    // nothing is bound or remembered for what waits (EXT-410): only the run that goes has a work of its own
    let services = r.f.app.services_of(ADD_ON).expect("the add-on is started");
    assert!(services.left().is_empty());
    switch(&mut r.f.app, r.root.as_path(), r.other.path());
    assert!(!r.f.app.has_waiting(), "what waited for the vault that was left never starts, in the new one or in this one");
    assert_eq!(services.left(), ["a1"], "the run that was going is asked to stop; what waited had no work to leave");
    r.f.script.hold(&[]);
    r.release();
    let done = r.ended(1);
    assert_eq!((done[0].account.as_str(), &done[0].outcome), ("a1", &Outcome::Cancelled));
    assert_eq!(r.f.script.events(), ["start:sync:a2", "end:sync:a2", "start:sync:a1", "end:sync:a1"], "the sync of a2 that waited was never sent");
    // the vault is the open one again: the account is due as if no run of it had been there, and nothing was shown of the dropped sync
    r.f.app.bind_vault(Some(&r.root), "addons");
    assert!(r.due("a2", Instant::now()));
    assert!(!r.row("a2").waiting && r.row("a2").result.as_deref().is_some_and(|text| text.contains("finished")), "the last result is the one of its earlier run");
}

// spec: EXT-412, EXT-410
#[test]
fn ext_412_a_sync_that_waits_is_dropped_when_another_vault_is_opened() {
    left_waiting("q-left-b", |app, _, b| app.bind_vault(Some(b), "addons"));
}

// spec: EXT-412, EXT-410
#[test]
fn ext_412_a_sync_that_waits_is_dropped_when_another_vault_is_opened_and_the_first_one_taken_back() {
    left_waiting("q-left-aba", |app, a, b| {
        app.bind_vault(Some(b), "addons");
        app.bind_vault(Some(a), "addons");
    });
}

// spec: EXT-412, EXT-410
#[test]
fn ext_412_a_sync_that_waits_is_dropped_when_the_vault_is_closed_and_opened_again() {
    left_waiting("q-left-closed", |app, a, _| {
        app.bind_vault(None, "addons");
        app.bind_vault(Some(a), "addons");
    });
}

// spec: EXT-412, EXT-410
#[test]
fn ext_412_a_sync_that_waits_is_dropped_when_the_addons_folder_of_the_vault_changes() {
    left_waiting("q-left-folder", |app, a, _| app.bind_vault(Some(a), "elsewhere"));
}

// spec: EXT-412
#[test]
fn ext_412_an_entry_asked_for_the_vault_that_is_bound_in_the_same_frame_stays_and_goes_when_that_vault_is_left() {
    let mut r = Rig::new("q-same-frame", &["a1", "a2"]);
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    // the window asks for a sync in vault B and binds B afterwards, in the same frame: the entry is for the vault that is bound then, so it stays
    let other = r.other.to_path_buf();
    r.f.app.sync_by_hand(&r.addons, ADD_ON, "a2", &other, &RunEnv { enabled: &r.enabled, waker: &r.w }).unwrap();
    assert!(r.f.app.has_waiting());
    r.f.app.bind_vault(Some(&other), "addons");
    assert!(r.f.app.has_waiting(), "it is for the vault that was just bound");
    // vault A is opened again: B was left, and the entry goes
    r.f.app.bind_vault(Some(&r.root), "addons");
    assert!(!r.f.app.has_waiting());
    r.f.script.hold(&[]);
    r.release();
    r.ended(1);
    assert_eq!(r.asked(), 1);
}

// spec: EXT-412
#[test]
fn ext_412_an_add_on_that_crashes_during_the_first_run_ends_it_and_the_next_one_starts_in_the_restarted_add_on() {
    let mut r = Rig::new("q-crash", &["a1", "a2"]);
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    r.by_hand("a2").unwrap();
    r.f.script.hold(&[]);
    // the add-on ends without an answer; the host answers what was open with an error, and starts the add-on again
    let _ = r.f.app.request(ADD_ON, CRASH, json!({}));
    let (done, _) = r.until(2, 0);
    assert_eq!((done[0].account.as_str(), matches!(done[0].outcome, Outcome::Failed(_))), ("a1", true), "{done:?}");
    assert_eq!((done[1].account.as_str(), &done[1].outcome), ("a2", &Outcome::Done), "the sync that waited ran and ended in the add-on that was started again");
    assert_eq!(r.f.script.events(), ["start:sync:a1", "start:sync:a2", "end:sync:a2"]);
}

// spec: EXT-412, EXT-002
#[test]
fn ext_412_what_waits_keeps_its_place_in_the_pause_after_a_crash_and_loses_no_interval() {
    let mut r = Rig::new("q-pause", &["a1", "a2"]);
    // a pause that does not end during the test: the host refuses every request in it
    (r.f.app.env.timing.backoff_base, r.f.app.env.timing.backoff_max) = (Duration::from_secs(3600), Duration::from_secs(3600));
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    // a2 is due: the scheduler asks for it and it waits
    r.frame();
    assert!(r.row("a2").waiting);
    let _ = r.f.app.request(ADD_ON, CRASH, json!({}));
    let (done, _) = r.until(1, 0);
    assert!(done.len() == 1 && done[0].account == "a1" && matches!(done[0].outcome, Outcome::Failed(_)), "{done:?}");
    assert!(matches!(r.f.app.status(ADD_ON), Some(Status::Restarting { .. })), "who sees the run fail sees the pause too");
    for _ in 0..3 {
        assert!(r.frame().is_empty(), "nothing is sent into the pause to be refused there");
    }
    assert!(r.row("a2").waiting && !r.row("a2").syncing);
    assert!(r.due("a2", Instant::now()), "its interval has not begun");
    assert_eq!(r.f.script.events(), ["start:sync:a1"]);
}

// spec: EXT-412, EXT-283
#[test]
fn ext_412_an_add_on_the_person_stopped_is_started_for_nothing_and_what_waited_is_dropped_and_answered() {
    let mut r = Rig::new("q-stop", &["a1", "a2"]);
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    r.by_hand("a2").unwrap();
    let asked = r.prune();
    assert!(asked[0].1.is_err() && asked[1].1 == Ok(()), "{asked:?}");
    r.f.app.stop_by_person(ADD_ON);
    let (done, pruned) = r.until(1, 1);
    assert!(matches!(done[0].outcome, Outcome::Failed(_)) && done[0].account == "a1", "the run that was going ended with the add-on: {done:?}");
    assert_eq!((pruned[0].account.as_str(), pruned[0].cache.as_str()), ("a2", CACHE));
    assert!(pruned[0].result.as_ref().unwrap_err().contains("stopped"), "{pruned:?}");
    assert!(!r.f.app.has_waiting() && r.f.app.status(ADD_ON).is_none(), "nothing started the add-on again");
    assert_eq!(r.f.script.events(), ["start:sync:a1"], "nothing was sent to it");
}

// spec: EXT-412
#[test]
fn ext_412_cancel_takes_a_sync_that_waits_out_of_the_line_and_it_is_not_asked_for_again_at_once() {
    let mut r = Rig::new("q-cancel", &["a1", "a2"]);
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    // a2 is due: the scheduler asks for it and it waits
    r.frame();
    assert!(r.row("a2").waiting);
    r.f.app.cancel_sync(&r.addons, ADD_ON, "a2");
    assert!(!r.row("a2").waiting && !r.f.app.has_waiting());
    for _ in 0..3 {
        r.frame();
    }
    assert!(!r.row("a2").waiting, "a sync that was cancelled does not come back in the next frames");
    assert!(!r.due("a2", Instant::now()), "it counts as started now");
    // Cancel on the account that runs still stops its run
    r.f.app.cancel_sync(&r.addons, ADD_ON, "a1");
    let done = r.ended(1);
    assert_eq!((done[0].account.as_str(), &done[0].outcome), ("a1", &Outcome::Cancelled));
    assert_eq!(r.asked(), 1, "a2 never left");
}

// spec: EXT-412
#[test]
fn ext_412_removing_an_account_drops_what_waits_for_it_and_answers_its_retention() {
    let mut r = Rig::new("q-remove", &["a1", "a2"]);
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    r.by_hand("a2").unwrap();
    let asked = r.prune();
    assert!(asked[0].1.is_err() && asked[1].1 == Ok(()), "{asked:?}");
    assert!(r.f.app.remove_account(&mut r.addons, ADD_ON, "a2", &r.enabled, &r.w));
    assert!(!r.f.app.has_waiting(), "neither the sync nor the retention of the account that is gone waits any more");
    let answers = r.f.app.poll_prunes();
    assert_eq!(answers.len(), 1);
    assert_eq!(answers[0].account, "a2");
    assert!(answers[0].result.as_ref().unwrap_err().contains("removed"), "{answers:?}");
    r.f.script.hold(&[]);
    r.release();
    let (done, _) = r.until(1, 0);
    assert_eq!(done[0].account, "a1");
    assert_eq!(r.asked(), 1, "nothing was asked of the add-on for a2");
}

// spec: EXT-412, EXT-410
#[test]
fn ext_412_a_retention_that_waits_and_is_dropped_leaves_the_remembered_work_of_a_sync_of_the_same_account() {
    let mut r = Rig::new("q-trap", &["a1", "a2"]);
    hold_sync(&r);
    r.sync("a2").unwrap();
    r.started(1);
    // the sync of a1 waits first, its retention behind it
    r.by_hand("a1").unwrap();
    let asked = r.prune();
    assert!(asked[0].1 == Ok(()) && asked[1].1.is_err(), "{asked:?}");
    r.release();
    // a2 ends; a1's sync starts (the add-on keeps it) and its retention waits behind it
    wait_for("the sync of a1 to start", || {
        r.frame();
        r.asked() >= 2
    });
    let services = r.f.app.services_of(ADD_ON).expect("the add-on is started");
    assert!(services.left().is_empty());
    r.f.app.bind_vault(Some(r.other.path()), "addons");
    let answers = r.f.app.poll_prunes();
    assert_eq!(answers.len(), 1);
    assert!(answers[0].result.as_ref().unwrap_err().contains("another vault was opened"), "{answers:?}");
    assert_eq!(services.left(), ["a1"], "the work of the sync that runs is still remembered, so its requests of the old vault are refused");
    r.f.script.hold(&[]);
    r.release();
    let done = r.ended(1);
    assert_eq!((done[0].account.as_str(), &done[0].outcome), ("a1", &Outcome::Cancelled));
}

// spec: EXT-412
#[test]
fn ext_412_what_is_refused_at_asking_stays_refused_and_a_retention_that_waits_cannot_wait_twice_and_nothing_starts_while_paused() {
    let mut r = Rig::new("q-refuse", &["a1", "a2"]);
    hold_sync(&r);
    r.retention(Some((3, PruneAction::Delete)));
    r.sync("a1").unwrap();
    r.started(1);
    assert!(r.sync("a1").unwrap_err().contains("running already"));
    assert!(r.by_hand("ghost").unwrap_err().contains("no such account"));
    let first = r.prune();
    assert!(first[0].1.as_ref().unwrap_err().contains("running"), "{first:?}");
    assert_eq!(first[1].1, Ok(()));
    let second = r.prune();
    assert!(second[1].1.as_ref().unwrap_err().contains("waiting already"), "{second:?}");
    // a sync of the account whose retention waits waits behind it
    r.by_hand("a2").unwrap();
    r.f.app.set_paused(true);
    assert!(r.by_hand("a2").unwrap_err().contains("source folders"));
    r.f.script.hold(&[]);
    r.release();
    r.ended(1);
    for _ in 0..3 {
        r.frame();
    }
    assert_eq!(r.asked(), 1, "nothing of the line starts while the source folders move");
    assert!(r.f.app.has_waiting());
    r.f.app.set_paused(false);
    let (done, pruned) = r.until(1, 1);
    assert_eq!((done[0].account.as_str(), &done[0].outcome, pruned[0].account.as_str()), ("a2", &Outcome::Done, "a2"));
    assert_eq!(r.f.script.events()[2..], ["start:usage/prune:a2", "end:usage/prune:a2", "start:sync:a2", "end:sync:a2"], "in the order they were asked for");
}

// spec: EXT-412
#[test]
fn ext_412_a_scheduled_sync_that_waits_is_dropped_when_another_computer_syncs_and_one_the_person_asked_for_that_cannot_start_is_told() {
    let mut r = Rig::new("q-fail", &["a1", "a2", "a3"]);
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    r.by_hand("a2").unwrap();
    // a3 is due and waits behind it
    r.frame();
    assert!(r.row("a2").waiting && r.row("a3").waiting);
    // by the time its turn comes the folder of a2 leaves the addons folder, and another computer syncs the vault
    let mut bad = account("a2");
    bad.folder = "../escape".to_string();
    model::upsert(&mut r.addons, ADD_ON, bad);
    r.f.app.claim(&r.root, ADD_ON, "desktop").unwrap();
    r.f.script.hold(&[]);
    r.release();
    let (done, _) = r.until(2, 0);
    assert_eq!((done[0].account.as_str(), &done[0].outcome), ("a1", &Outcome::Done));
    assert!(done[1].account == "a2" && matches!(done[1].outcome, Outcome::Failed(_)), "the sync the person asked for is told like a run that failed: {done:?}");
    assert!(!r.f.app.has_waiting(), "the one after it was tried in the same frame: a scheduled sync is for the computer that syncs, which is not this one");
    assert_eq!(r.f.script.events(), ["start:sync:a1", "end:sync:a1"]);
}

// spec: EXT-412, DEV-130
#[test]
fn ext_412_the_interval_of_a_sync_that_waited_counts_from_the_frame_in_which_it_started() {
    let mut r = Rig::new("q-clock", &["a1", "a2"]);
    hold_sync(&r);
    let t0 = Instant::now();
    let frame = |r: &mut Rig, now: Instant| r.f.app.schedule(&r.addons, &r.enabled, Some(&r.root), "laptop", &r.w, now);
    assert_eq!(frame(&mut r, t0), [ADD_ON]);
    r.started(1);
    r.f.script.hold(&[]);
    r.release();
    assert_eq!(r.ended(1)[0].account, "a1");
    // a2 starts ten minutes after it was asked for
    let late = t0 + Duration::from_secs(600);
    // the break: take `tell_time` out of `schedule` and the run counts from the frame before, t0
    assert_eq!(frame(&mut r, late), [ADD_ON]);
    assert_eq!(r.ended(1)[0].account, "a2");
    assert!(!r.due("a2", t0 + Duration::from_secs(3601)), "an hour after it was asked for it is not due");
    assert!(r.due("a2", late + Duration::from_secs(3600)), "an hour after it started it is");
}

// spec: EXT-412, EXT-310
#[test]
fn ext_412_a_cancelled_sync_that_waits_of_an_account_with_poll_minutes_comes_back_after_its_interval_and_not_at_once() {
    let mut r = Rig::new("q-cancel-poll", &["a1", "a2"]);
    let mut polled = account("a2");
    polled.sync_hours = 0;
    polled.values.insert("poll_minutes".into(), json!(2));
    model::upsert(&mut r.addons, ADD_ON, polled);
    let frame = |r: &mut Rig, now: Instant| r.f.app.schedule(&r.addons, &r.enabled, Some(&r.root), "laptop", &r.w, now);
    // both have run once
    r.until(2, 0);
    hold_sync(&r);
    r.by_hand("a1").unwrap();
    r.started(3);
    // its two minutes have passed: a2 waits behind a1
    let later = Instant::now() + Duration::from_secs(130);
    frame(&mut r, later);
    assert!(r.row("a2").waiting);
    r.f.app.cancel_sync(&r.addons, ADD_ON, "a2");
    assert!(!r.row("a2").waiting);
    // the break: count with `sync_hours` in `counts_as_started` and the next frame asks for it again
    for second in 0..3 {
        frame(&mut r, later + Duration::from_secs(second));
        assert!(!r.row("a2").waiting, "{second} s after the cancel");
    }
    frame(&mut r, later + Duration::from_secs(120));
    assert!(r.row("a2").waiting, "two minutes after the cancel it is due again");
    assert_eq!(r.asked(), 3);
}

// spec: EXT-412, FRG-201
#[test]
fn ext_412_a_view_that_asks_for_a_fresh_index_puts_one_sync_in_the_line_and_starts_nothing_past_it() {
    let mut r = Rig::new("q-view", &["a1", "a2"]);
    hold_sync(&r);
    r.sync("a1").unwrap();
    r.started(1);
    let t0 = Instant::now();
    // the view is drawn for ten minutes while the add-on is at the first run
    for minute in 0..10 {
        r.f.app.refresh_when_stale(&r.addons, &r.enabled, Some(&r.root), "laptop", &r.w, (t0 + Duration::from_secs(minute * 60), ADD_ON));
        assert!(r.row("a2").waiting && !r.row("a2").syncing, "minute {minute}");
    }
    assert_eq!(r.f.script.events(), ["start:sync:a1"], "nothing left for the add-on while it has a run");
    r.f.script.hold(&[]);
    r.release();
    r.until(2, 0);
    assert!(!r.f.app.has_waiting());
    assert_eq!(r.f.script.events(), ["start:sync:a1", "end:sync:a1", "start:sync:a2", "end:sync:a2"], "one sync of a2, in its turn");
}

// spec: EXT-412
#[test]
fn ext_412_a_retention_that_waits_does_not_begin_when_it_was_switched_off_meanwhile_and_is_answered_with_the_words() {
    let mut r = Rig::new("q-ret-off", &["a1", "a2"]);
    r.f.script.hold(&[methods::USAGE_PRUNE]);
    r.retention(Some((3, PruneAction::Delete)));
    assert_eq!(r.prune(), [("a1".to_string(), Ok(())), ("a2".to_string(), Ok(()))]);
    r.started(1);
    // the person switched the retention off (or took the yes back) while the second account waited: the frame hands over no retention
    r.retention(None);
    r.f.script.hold(&[]);
    r.release();
    // the sync queued behind the retention starts in the frame that takes the retention away: wait for its end too
    let (done, answers) = r.until(1, 2);
    let said: Vec<_> = answers.iter().map(|a| (a.account.as_str(), a.result.clone())).collect();
    assert_eq!(said, [("a1", Ok(0)), ("a2", Err(RETENTION_OFF.to_string()))], "the one that began is answered by the add-on, the one that waited with the words");
    assert!(RETENTION_OFF.contains("switched off") && RETENTION_OFF.contains("yes") && RETENTION_OFF.contains("nothing was retired"), "{RETENTION_OFF}");
    assert_eq!(r.f.script.seen(methods::USAGE_PRUNE).len(), 1, "the add-on was never asked to retire anything for the second account");
    assert_eq!(done.len(), 1, "the sync of a2");
    assert_eq!(r.f.script.events(), ["start:usage/prune:a1", "end:usage/prune:a1", "start:sync:a2", "end:sync:a2"]);
    assert!(!r.f.app.has_waiting());
}

// spec: EXT-412
#[test]
fn ext_412_a_retention_that_waits_begins_with_the_months_and_the_action_of_the_setting_of_its_turn_and_one_that_did_not_wait_with_its_job() {
    let mut r = Rig::new("q-ret-changed", &["a1", "a2"]);
    r.f.script.hold(&[methods::USAGE_PRUNE]);
    r.retention(Some((3, PruneAction::Delete)));
    assert_eq!(r.prune(), [("a1".to_string(), Ok(())), ("a2".to_string(), Ok(()))]);
    r.started(1);
    // the person changed the months and the action while the second account waited
    r.retention(Some((9, PruneAction::Anonymize)));
    r.f.script.hold(&[]);
    r.release();
    r.until(0, 2);
    let sent = r.f.script.seen(methods::USAGE_PRUNE);
    let params: Vec<_> = sent.iter().map(|p| (p["account"].clone(), p["months"].clone(), p["action"].clone())).collect();
    assert_eq!(params, [(json!("a1"), json!(3), json!("delete")), (json!("a2"), json!(9), json!("anonymize"))], "the first account's retention left with the job it was asked with, the second one's with the setting of its turn");
}

// spec: EXT-412, EXT-411
#[test]
fn ext_412_a_sync_in_a_new_vault_waits_while_an_action_of_the_vault_before_is_open_and_starts_when_it_has_ended() {
    let mut r = Rig::new("q-action-sync", &["a1", "a2"]);
    let action = r.hold_action();
    // another vault is opened while the add-on waits for its server, and a sync is asked for there
    let b = r.other.to_path_buf();
    r.f.app.bind_vault(Some(&b), "addons");
    r.by_hand_in(&b, "a2").expect("a sync that has to wait is no refusal");
    assert!(r.row("a2").waiting && !r.row("a2").syncing);
    assert!(r.due_in(&b, "a2"), "a sync that waits has not started: its interval has not begun");
    for _ in 0..3 {
        assert!(r.frame_in(&b).is_empty(), "nothing starts or ends while the action is open");
    }
    assert!(r.row("a2").waiting && r.f.app.has_waiting());
    // (a request would have been answered `busy` and recorded)
    assert!(r.f.script.events().is_empty(), "no request left for the sync: {:?}", r.f.script.events());
    assert!(r.due_in(&b, "a2"), "and the interval is still not used up");
    r.end_action(action);
    let mut done = Vec::new();
    wait_for("the sync in the new vault to end", || {
        done.extend(r.frame_in(&b));
        !done.is_empty()
    });
    assert_eq!((done[0].account.as_str(), &done[0].outcome), ("a2", &Outcome::Done), "{done:?}");
    assert_eq!(r.f.script.events(), ["end:invoke:a1", "start:sync:a2", "end:sync:a2"], "the sync left after the action had ended and was not refused");
    assert!(!r.row("a2").waiting && !r.f.app.has_waiting());
    assert!(!r.due_in(&b, "a2"), "its interval counts from the start it really had");
}

// spec: EXT-412, EXT-411
#[test]
fn ext_412_a_retention_in_a_new_vault_waits_while_an_action_of_the_vault_before_is_open_and_begins_when_it_has_ended() {
    let mut r = Rig::new("q-action-prune", &["a1", "a2"]);
    r.retention(Some((3, PruneAction::Delete)));
    let action = r.hold_action();
    let b = r.other.to_path_buf();
    r.f.app.bind_vault(Some(&b), "addons");
    assert_eq!(r.prune_in(&b), [("a1".to_string(), Ok(())), ("a2".to_string(), Ok(()))], "both wait, none is refused");
    for _ in 0..3 {
        r.frame_in(&b);
        assert!(r.f.app.poll_prunes().is_empty());
    }
    assert!(r.f.app.has_waiting());
    assert!(r.f.script.events().is_empty(), "no request left for a retention: {:?}", r.f.script.events());
    r.end_action(action);
    let mut got = Vec::new();
    wait_for("both retentions to end", || {
        r.frame_in(&b);
        got.extend(r.f.app.poll_prunes());
        got.len() >= 2
    });
    assert_eq!(got.iter().map(|p| (p.account.as_str(), p.result.clone())).collect::<Vec<_>>(), [("a1", Ok(0)), ("a2", Ok(0))]);
    assert_eq!(r.f.script.events(), ["end:invoke:a1", "start:usage/prune:a1", "end:usage/prune:a1", "start:usage/prune:a2", "end:usage/prune:a2"], "the retentions left after the action had ended, one after the other");
}

// spec: EXT-412, EXT-411
#[test]
fn ext_412_an_action_of_the_vault_that_is_bound_makes_nothing_wait() {
    let mut r = Rig::new("q-action-current", &["a1", "a2"]);
    let action = r.hold_action();
    // the action was started in this vault: the sync is sent at once (and the add-on, which is busy with the action, answers `busy`, as before; that is #1539)
    r.by_hand("a2").unwrap();
    assert!(!r.row("a2").waiting && !r.f.app.has_waiting(), "a request of the bound binding is no reason to wait");
    wait_for("the add-on to refuse the sync as busy", || r.f.script.events() == ["busy:sync"]);
    let done = r.ended(1);
    assert!(matches!(done[0].outcome, Outcome::Failed(_)), "{done:?}");
    r.end_action(action);
}

// spec: EXT-412
#[test]
fn ext_412_what_is_asked_for_while_the_add_on_answers_for_its_caches_waits_and_is_not_refused_as_busy() {
    let mut r = Rig::new("q-usage", &["a1", "a2"]);
    r.retention(Some((3, PruneAction::Delete)));
    for asked in ["sync", "usage/prune"] {
        // the window asks the running add-on for its caches (the add-on was started, or the data usage was opened), and it has not answered yet
        r.f.script.hold(&[methods::USAGE]);
        r.f.app.start(ADD_ON, &r.enabled, &r.w).expect("the add-on starts");
        let had = r.f.script.seen(methods::USAGE).len();
        let caches = r.f.app.request(ADD_ON, methods::USAGE, json!({})).expect("the add-on is started");
        wait_for("the add-on to be asked for its caches", || r.f.script.seen(methods::USAGE).len() > had);
        r.f.script.hold(&[]);
        let before = r.f.script.events().len();
        // (break: in `request_in_the_way` (accounts.rs) take out `caches_open`: the add-on answers `busy`, the run has failed and its interval is lost)
        if asked == "sync" {
            r.by_hand("a1").expect("a sync that has to wait is no refusal");
            assert!(r.row("a1").waiting && !r.row("a1").syncing);
        } else {
            assert_eq!(r.prune(), [("a1".to_string(), Ok(())), ("a2".to_string(), Ok(()))], "both wait, none is refused");
        }
        for _ in 0..3 {
            assert!(r.frame().is_empty() && r.f.app.poll_prunes().is_empty(), "nothing starts or ends while the add-on has not answered");
        }
        assert!(r.f.app.has_waiting());
        assert_eq!(r.f.script.events().len(), before, "no request left for a run: {:?}", r.f.script.events());
        r.end_action(caches);
        if asked == "sync" {
            // (the frames start the second account, which is due like any other, behind the first)
            let (done, _) = r.until(2, 0);
            assert!(done.iter().all(|d| d.outcome == Outcome::Done), "{done:?}");
        } else {
            let (_, pruned) = r.until(0, 2);
            assert!(pruned.iter().all(|p| p.result == Ok(0)), "{pruned:?}");
        }
    }
    let events = r.f.script.events();
    assert!(events.iter().all(|e| !e.starts_with("busy:")), "{events:?}");
}

// spec: EXT-412, EXT-411
#[test]
fn ext_412_an_add_on_that_ends_while_it_holds_the_action_ends_the_request_and_the_sync_that_waited_starts_in_the_restarted_add_on() {
    let mut r = Rig::new("q-action-crash", &["a1", "a2"]);
    let action = r.hold_action();
    let b = r.other.to_path_buf();
    r.f.app.bind_vault(Some(&b), "addons");
    r.by_hand_in(&b, "a2").unwrap();
    assert!(r.f.app.has_waiting());
    // the add-on ends without an answer: the host answers what was open and starts it again
    let _ = r.f.app.request(ADD_ON, CRASH, json!({}));
    assert!(action.wait(test_dir::HANG_GUARD).expect("an answer in time").is_err(), "the add-on stopped");
    let mut done = Vec::new();
    wait_for("the sync in the new vault to end", || {
        done.extend(r.frame_in(&b));
        !done.is_empty()
    });
    assert_eq!((done[0].account.as_str(), &done[0].outcome), ("a2", &Outcome::Done), "{done:?}");
    assert_eq!(r.f.script.events(), ["start:sync:a2", "end:sync:a2"], "it was sent once, to the add-on that was started again");
}
