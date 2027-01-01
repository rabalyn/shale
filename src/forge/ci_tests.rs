//! What the window knows of CI and when it asks again (FRG-230, FRG-232, FRG-235, FRG-236, #1337): the book of states by commit, the rules that keep the requests few, the 10 s clock
//! of what is going on, and the drawn rows and details over a source that is asked and never answers. Nothing here waits: the tests count commands, and move the clock by hand (DEV-130).

use super::ci::*;
use super::state::ForgeState;
use super::testkit::{Silent, H};
use super::*;
use crate::link_pages::Rest;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ACCOUNT: &str = "a";
const REPO: &str = "o/n";

fn key(sha: &str) -> ShaKey {
    ShaKey::new(ACCOUNT, REPO, sha)
}

fn row(sha: &str, kind: ItemKind, listed: bool) -> Row {
    Row { key: key(sha), kind, listed }
}

fn sha_of(n: usize) -> String {
    format!("{n:07x}")
}

fn rows(n: usize) -> Vec<Row> {
    (0..n).map(|i| row(&sha_of(i), ItemKind::Pull, false)).collect()
}

fn check(name: &str, ci: Ci) -> Check {
    Check { name: name.into(), ci, url: String::new(), job: String::new() }
}

/// An item of a list with a state and a sha.
fn item(id: &str, sha: &str, ci: Ci) -> Item {
    Item { id: id.into(), sha: sha.into(), ci, ..Item::default() }
}

/// A book of a repository whose page of runs arrived with these runs.
fn settled(runs: &[Item]) -> CiBook {
    let mut book = CiBook::default();
    book.set_runs(ACCOUNT, REPO, runs);
    book
}

/// The commands a source was given, as the test reads them.
type Commands = Arc<Mutex<Vec<ForgeCommand>>>;

/// The updates the test hands in.
type Updates = Arc<Mutex<Vec<ForgeUpdate>>>;

/// A state with a source that never answers, the commands it was given, and the updates the test hands in.
fn silent_state() -> (ForgeState, Commands, Updates) {
    let mut st = ForgeState::new();
    let log: Arc<Mutex<Vec<ForgeCommand>>> = Arc::default();
    let extra: Arc<Mutex<Vec<ForgeUpdate>>> = Arc::default();
    st.set_source(Box::new(Silent { log: log.clone(), extra: extra.clone() }));
    (st, log, extra)
}

fn checks_sent(log: &Arc<Mutex<Vec<ForgeCommand>>>) -> Vec<String> {
    log.lock().unwrap().iter().filter_map(|c| if let ForgeCommand::Checks { sha, .. } = c { Some(sha.clone()) } else { None }).collect()
}

// spec: FRG-230
#[test]
fn frg_230_several_runs_of_one_sha_combine_failed_over_running_over_pending_over_passed() {
    assert_eq!(combine([Ci::Passed, Ci::Failed, Ci::Running]), Ci::Failed);
    assert_eq!(combine([Ci::Passed, Ci::Running, Ci::Pending]), Ci::Running);
    assert_eq!(combine([Ci::Passed, Ci::Pending]), Ci::Pending);
    assert_eq!(combine([Ci::Passed, Ci::Passed]), Ci::Passed);
    assert_eq!(combine([Ci::Passed, Ci::Skipped]), Ci::Passed, "a skipped run is no result");
    assert_eq!(combine([Ci::Cancelled, Ci::Passed]), Ci::Cancelled);
    assert_eq!(combine([Ci::Skipped]), Ci::None);
    assert_eq!(combine([]), Ci::None);
    // the page of runs puts the runs of one commit together and leaves the others alone
    let book = settled(&[item("1", "aaaaaaa", Ci::Passed), item("2", "aaaaaaa", Ci::Running), item("3", "bbbbbbb", Ci::Passed), item("4", "", Ci::Failed)]);
    assert_eq!((book.state(&key("aaaaaaa")), book.state(&key("bbbbbbb")), book.state(&key("ccccccc"))), (Some(Ci::Running), Some(Ci::Passed), None), "a run with no sha names no commit");
    assert!(book.is_from_runs(&key("aaaaaaa")) && !book.is_from_runs(&key("ccccccc")));
}

// spec: FRG-230
#[test]
fn frg_230_a_row_whose_state_is_not_known_has_no_chip_and_its_words_never_claim_there_is_no_ci() {
    let unknown = super::list::ci_hover(None);
    let none = super::list::ci_hover(Some(Ci::None));
    assert_ne!(unknown, none);
    assert!(unknown.contains("not loaded"), "{unknown}");
    assert!(!unknown.to_lowercase().contains("no checks") && !unknown.to_lowercase().contains("no ci"), "{unknown}");
    assert_eq!(none, "no checks");
    assert_eq!(super::list::ci_hover(Some(Ci::Passed)), "✓ passed");
    assert!(super::list::ci_chip(Ci::None).is_none(), "no chip for no result");
    // the row of a commit says its state when the checks, the runs or the list know it, and none otherwise
    let (mut st, _, _) = silent_state();
    let r = ForgeRef::new(ACCOUNT, REPO, ItemKind::Pull);
    assert_eq!(st.row_ci(&r, &item("7", "abcdef0", Ci::None)), None);
    assert_eq!(st.row_ci(&r, &item("7", "abcdef0", Ci::Failed)), Some(Ci::Failed), "the list's own answer");
    assert_eq!(st.row_ci(&r, &item("7", "", Ci::None)), None, "a pull request the forge gave no head for stays unknown");
    st.book.set_runs(ACCOUNT, REPO, &[item("1", "abcdef0", Ci::Passed)]);
    assert_eq!(st.row_ci(&r, &item("7", "abcdef0", Ci::None)), Some(Ci::Passed), "the page of runs");
    assert_eq!(duration_words(35), "35s");
    assert_eq!((duration_words(95).as_str(), duration_words(3600 + 5 * 60).as_str()), ("1m 35s", "1h 05m"));
}

// spec: FRG-235
#[test]
fn frg_235_rows_without_a_state_are_asked_one_at_a_time_and_at_most_30_for_each_list_and_refresh() {
    let mut book = settled(&[]);
    let all = rows(40);
    let mut asked = Vec::new();
    let first = book.pick(&all).expect("the first row is asked");
    assert_eq!(first, key(&sha_of(0)));
    assert!(book.pick(&all).is_none(), "one at a time: nothing while a request is on its way");
    book.arrived(&first, Ci::Passed, vec![check("build", Ci::Passed)]);
    asked.push(first);
    while let Some(next) = book.pick(&all) {
        book.arrived(&next, Ci::Passed, vec![check("build", Ci::Passed)]);
        asked.push(next);
    }
    assert_eq!(asked.len(), ASK_CAP, "30 for this list and nothing more");
    let mut distinct = asked.clone();
    distinct.dedup();
    assert_eq!(distinct.len(), ASK_CAP, "each row once");
    // a refresh counts again, and what was known is asked for again (it stays known meanwhile)
    book.refresh(ACCOUNT, REPO, ItemKind::Pull);
    assert_eq!(book.state(&key(&sha_of(0))), Some(Ci::Passed), "it stays on screen until the answer comes");
    assert_eq!(book.pick(&all), Some(key(&sha_of(0))));
}

// spec: FRG-235
#[test]
fn frg_235_a_row_is_not_asked_when_the_list_the_runs_or_its_checks_know_it_or_before_the_runs_arrived_or_after_a_failure() {
    // before the page of runs arrived (or failed) nothing is asked: it may say the state
    let mut book = CiBook::default();
    assert!(book.pick(&rows(3)).is_none());
    book.runs_failed(ACCOUNT, REPO);
    assert_eq!(book.pick(&rows(3)), Some(key(&sha_of(0))), "a failed page of runs does not stop the rows");
    // known: the list's own state, a run's, a check's
    let mut book = settled(&[item("1", &sha_of(1), Ci::Passed)]);
    let all = vec![row(&sha_of(0), ItemKind::Pull, true), row(&sha_of(1), ItemKind::Pull, false), row(&sha_of(2), ItemKind::Pull, false)];
    assert_eq!(book.pick(&all), Some(key(&sha_of(2))), "the first has the list's state and the second the page of runs'");
    book.arrived(&key(&sha_of(2)), Ci::Failed, vec![check("lint", Ci::Failed)]);
    assert!(book.pick(&all).is_none());
    // a failure is asked again only by the person
    let mut book = settled(&[]);
    let k = book.pick(&rows(2)).unwrap();
    book.failed(&k);
    assert_eq!(book.pick(&rows(2)), Some(key(&sha_of(1))), "the failed one is skipped");
    book.retry(&k);
    book.arrived(&key(&sha_of(1)), Ci::Passed, vec![check("b", Ci::Passed)]);
    assert_eq!(book.pick(&rows(2)), Some(k), "after Try again it is asked");
    // nothing is drawn, nothing is asked
    assert!(settled(&[]).pick(&[]).is_none());
}

// spec: FRG-235
#[test]
fn frg_235_three_answers_in_a_row_without_a_check_in_a_repository_without_runs_stop_the_asking_for_the_rest_of_the_list() {
    let mut book = settled(&[]);
    let all = rows(10);
    for _ in 0..EMPTY_LIMIT {
        let k = book.pick(&all).expect("asked");
        book.arrived(&k, Ci::None, vec![]);
    }
    assert!(book.pick(&all).is_none(), "the rest of the list is not asked");
    // another list of the same repository is its own list
    let other = book.pick(&[row(&sha_of(50), ItemKind::Commit, false)]).expect("the commits are not given up");
    book.arrived(&other, Ci::Passed, vec![check("build", Ci::Passed)]);
    // a refresh tries again
    book.refresh(ACCOUNT, REPO, ItemKind::Pull);
    assert!(book.pick(&all).is_some());
    // a repository that has a run is not given up: its commits without a check are normal
    let mut with_runs = settled(&[item("1", "ffffffff", Ci::Passed)]);
    for _ in 0..(EMPTY_LIMIT + 2) {
        let k = with_runs.pick(&all).expect("asked");
        with_runs.arrived(&k, Ci::None, vec![]);
    }
    assert!(with_runs.pick(&all).is_some(), "not given up");
    // an answer with a check resets the count
    let mut book = settled(&[]);
    let a = book.pick(&all).unwrap();
    book.arrived(&a, Ci::None, vec![]);
    let b = book.pick(&all).unwrap();
    book.arrived(&b, Ci::None, vec![]);
    let c = book.pick(&all).unwrap();
    book.arrived(&c, Ci::Passed, vec![check("x", Ci::Passed)]);
    for _ in 0..2 {
        let k = book.pick(&all).expect("asked");
        book.arrived(&k, Ci::None, vec![]);
    }
    assert!(book.pick(&all).is_some(), "two in a row after a check are not three");
}

// spec: FRG-235
#[test]
fn frg_235_a_state_is_kept_until_the_person_refreshes_or_the_source_says_it_changed_also_one_that_ended() {
    let mut book = settled(&[]);
    let (done, going) = (key(&sha_of(0)), key(&sha_of(1)));
    let all = rows(2);
    for k in [&done, &going] {
        assert_eq!(book.pick(&all).as_ref(), Some(k));
        book.arrived(k, if *k == done { Ci::Passed } else { Ci::Running }, vec![check("b", Ci::Running)]);
    }
    assert!(book.pick(&all).is_none());
    book.changed(ACCOUNT, |own| own.starts_with("a/o/n/commit/"));
    assert_eq!(book.state(&done), Some(Ci::Passed), "it stays on screen until the answer comes");
    assert_eq!(book.pick(&all), Some(done.clone()), "a run can be started again: what ended is asked again too");
    book.arrived(&done, Ci::Running, vec![]);
    assert_eq!(book.pick(&all), Some(going.clone()));
    book.arrived(&going, Ci::Passed, vec![]);
    assert!(book.pick(&all).is_none());
    book.changed("other", |_| true);
    assert!(book.pick(&all).is_none(), "another account's change is none of ours");
    book.refresh(ACCOUNT, REPO, ItemKind::Pull);
    assert_eq!(book.pick(&all), Some(done), "the person's refresh asks for what ended too");
    book.forget_account(ACCOUNT);
    assert_eq!((book.state(&going), book.runs_settled(ACCOUNT, REPO)), (None, false), "an account that is removed leaves nothing");
}

// spec: FRG-235
#[test]
fn frg_235_a_refresh_asks_again_for_checks_that_were_read_also_when_the_page_of_runs_names_the_commit_and_what_the_source_told_of_is_not_counted() {
    // the checks of a commit were read (its detail was open): they are what the row shows, so a refresh asks for them and not for the runs alone
    let mut book = settled(&[item("1", &sha_of(0), Ci::Passed)]);
    let all = rows(1);
    let k = key(&sha_of(0));
    book.started(k.clone(), None);
    book.arrived(&k, Ci::Failed, vec![check("lint", Ci::Failed)]);
    assert!(book.pick(&all).is_none());
    book.refresh(ACCOUNT, REPO, ItemKind::Pull);
    assert_eq!(book.pick(&all), Some(k.clone()));
    book.arrived(&k, Ci::Passed, vec![check("lint", Ci::Passed)]);
    assert_eq!(book.state(&k), Some(Ci::Passed));
    // what the source says it has a newer answer of is asked however often it changes, and leaves the 30 of the list to the other rows
    for n in 0..ASK_CAP + 5 {
        book.changed(ACCOUNT, |_| true);
        assert_eq!(book.pick(&all), Some(k.clone()), "change {n}");
        book.arrived(&k, Ci::Running, vec![check("lint", Ci::Running)]);
    }
    assert!(book.pick(&rows(2)).is_some(), "the next row has its turn");
}

// spec: FRG-232, FRG-236
#[test]
fn frg_232_checks_that_were_going_on_are_not_known_after_three_failed_polls_and_try_again_asks() {
    let _held = crate::ui_test_support::HeldClock::new();
    let (mut st, log, extra) = silent_state();
    let k = key("abcdef0");
    extra.lock().unwrap().push(ForgeUpdate::Checks { account: ACCOUNT.into(), repo: REPO.into(), sha: k.sha.clone(), state: Ci::Running, checks: vec![check("build", Ci::Running)], next_page: None });
    st.tick();
    for n in 1..=MAX_FAILS {
        assert!(matches!(st.checks_row(&k), DetailRow::Checks { state: Ci::Running, .. }), "before failure {n}");
        crate::scheduler::advance(POLL_EVERY);
        st.tick();
        assert_eq!(checks_sent(&log).len(), n as usize);
        extra.lock().unwrap().push(ForgeUpdate::Failed { what: Failed::Checks { account: ACCOUNT.into(), repo: REPO.into(), sha: k.sha.clone() }, why: "down".into() });
        st.tick();
    }
    assert_eq!(st.checks_row(&k), DetailRow::NotKnown, "nobody asks any more: it does not say running");
    crate::scheduler::advance(Duration::from_secs(60));
    st.tick();
    assert_eq!(checks_sent(&log).len(), MAX_FAILS as usize);
    st.retry_checks(&k);
    assert!(matches!(st.checks_row(&k), DetailRow::Checks { .. }));
    st.tick();
    assert_eq!(checks_sent(&log).len(), MAX_FAILS as usize + 1, "Try again asks at once");
}

// spec: FRG-235
#[test]
fn frg_235_another_source_is_asked_for_the_runs_again_so_the_rows_do_not_wait_for_ever() {
    let (mut st, log, extra) = silent_state();
    extra.lock().unwrap().push(ForgeUpdate::Runs { account: ACCOUNT.into(), repo: REPO.into(), items: vec![] });
    st.tick();
    st.want_runs(ACCOUNT, REPO);
    assert!(log.lock().unwrap().is_empty(), "known");
    let second: Arc<Mutex<Vec<ForgeCommand>>> = Arc::default();
    st.set_source(Box::new(Silent { log: second.clone(), extra }));
    st.want_runs(ACCOUNT, REPO);
    assert_eq!(second.lock().unwrap().len(), 1);
}

// spec: FRG-236
#[test]
fn frg_236_the_detail_asks_for_the_checks_once_and_a_failure_is_not_known_with_try_again_never_passed() {
    let mut book = CiBook::default();
    let k = key("abcdef0");
    assert!(book.wants(&k));
    assert_eq!(book.detail_row(&k), DetailRow::Loading, "about to be asked");
    book.started(k.clone(), None);
    assert!(!book.wants(&k) && book.detail_row(&k) == DetailRow::Loading, "on its way: asked once");
    book.failed(&k);
    assert_eq!(book.detail_row(&k), DetailRow::NotKnown);
    assert!(!book.wants(&k), "a failure is not asked again by itself");
    book.retry(&k);
    assert!(book.wants(&k));
    book.started(k.clone(), None);
    book.arrived(&k, Ci::Failed, vec![check("lint", Ci::Failed)]);
    assert_eq!(book.detail_row(&k), DetailRow::Checks { state: Ci::Failed, checks: vec![check("lint", Ci::Failed)] });
    assert!(!book.wants(&k), "known and fresh");
    // a state that was changed stays shown while it is asked for again
    book.refresh(ACCOUNT, REPO, ItemKind::Pull);
    assert!(book.wants(&k) && matches!(book.detail_row(&k), DetailRow::Checks { .. }));
    // no more than MAX_CHECKS are kept
    let many: Vec<Check> = (0..MAX_CHECKS + 5).map(|i| check(&format!("c{i}"), Ci::Passed)).collect();
    book.arrived(&k, Ci::Passed, many);
    assert!(matches!(book.detail_row(&k), DetailRow::Checks { checks, .. } if checks.len() == MAX_CHECKS));
}

// spec: FRG-232
#[test]
fn frg_232_a_clock_is_due_10_seconds_after_the_last_answer_one_in_flight_and_never_after_three_failures_in_a_row() {
    let t0 = Instant::now();
    let mut polls = Polls::default();
    assert_eq!(polls.due("x", t0), Due::Never, "nothing is polled before its first answer");
    polls.answered("x", t0);
    assert_eq!(polls.due("x", t0 + Duration::from_secs(3)), Due::In(Duration::from_secs(7)), "the time that is left");
    assert_eq!(polls.due("x", t0 + POLL_EVERY), Due::Now);
    polls.sent("x");
    assert_eq!(polls.due("x", t0 + Duration::from_secs(60)), Due::Never, "one in flight");
    polls.answered("x", t0 + Duration::from_secs(12));
    assert_eq!(polls.due("x", t0 + Duration::from_secs(13)), Due::In(Duration::from_secs(9)));
    for n in 1..=MAX_FAILS {
        polls.failed("x", t0 + Duration::from_secs(20 + u64::from(n)));
        let wanted = if n < MAX_FAILS { Due::Now } else { Due::Never };
        assert_eq!(polls.due("x", t0 + Duration::from_secs(100)), wanted, "after {n} failures");
    }
    polls.retry("x");
    assert_eq!(polls.due("x", t0 + Duration::from_secs(100)), Due::Now, "Try again starts it again");
    // a success in between starts the count again
    polls.failed("x", t0);
    polls.answered("x", t0);
    polls.failed("x", t0);
    polls.failed("x", t0);
    assert_eq!(polls.due("x", t0 + Duration::from_secs(100)), Due::Now, "two in a row since the answer");
}

fn running_run(id: &str) -> Item {
    Item { id: id.into(), title: "build".into(), ci: Ci::Running, ..Item::default() }
}

fn run_list_key() -> ListKey {
    ListKey { r: ForgeRef::new(ACCOUNT, REPO, ItemKind::Run), filter: Filter::default(), page: 1 }
}

fn list_update(key: &ListKey, items: Vec<Item>) -> ForgeUpdate {
    ForgeUpdate::List { key: key.clone(), items, next_page: None, total: None, approximate: false, stale: false, fetched: 0 }
}

fn lists_sent(log: &Arc<Mutex<Vec<ForgeCommand>>>) -> usize {
    log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::List(_))).count()
}

// spec: FRG-232
#[test]
fn frg_232_a_list_of_runs_that_is_going_on_is_asked_again_10_seconds_after_its_answer_with_one_in_flight_and_the_wake_is_the_time_that_is_left() {
    let _held = crate::ui_test_support::HeldClock::new();
    let (mut st, log, extra) = silent_state();
    let key = run_list_key();
    extra.lock().unwrap().push(list_update(&key, vec![running_run("1")]));
    st.tick();
    st.note_poll(ForgeCommand::List(key.clone()));
    st.tick();
    assert_eq!((lists_sent(&log), st.wake_in), (0, Some(POLL_EVERY)), "just answered: it wakes in 10 s and asks nothing");
    crate::scheduler::advance(Duration::from_secs(4));
    st.note_poll(ForgeCommand::List(key.clone()));
    st.tick();
    assert_eq!((lists_sent(&log), st.wake_in), (0, Some(Duration::from_secs(6))), "the time that is left, not a frame");
    crate::scheduler::advance(Duration::from_secs(6));
    st.note_poll(ForgeCommand::List(key.clone()));
    st.tick();
    assert_eq!((lists_sent(&log), st.wake_in), (1, None), "due: sent");
    // the answer has not come: it is not sent again, however often the view draws
    for _ in 0..3 {
        crate::scheduler::advance(Duration::from_secs(30));
        st.note_poll(ForgeCommand::List(key.clone()));
        st.tick();
    }
    assert_eq!(lists_sent(&log), 1, "one in flight");
    // the answer comes and the clock starts again from it
    extra.lock().unwrap().push(list_update(&key, vec![running_run("1")]));
    st.tick();
    st.note_poll(ForgeCommand::List(key.clone()));
    st.tick();
    assert_eq!((lists_sent(&log), st.wake_in), (1, Some(POLL_EVERY)));
}

// spec: FRG-232
#[test]
fn frg_232_nothing_is_asked_for_what_is_not_drawn_in_this_frame_or_what_ended_and_three_failures_in_a_row_stop_it_until_try_again() {
    let _held = crate::ui_test_support::HeldClock::new();
    let (mut st, log, extra) = silent_state();
    let key = run_list_key();
    extra.lock().unwrap().push(list_update(&key, vec![running_run("1")]));
    st.tick();
    // not drawn (a minimized window draws nothing): the 10 s pass and nothing is sent, nothing wakes
    crate::scheduler::advance(Duration::from_secs(25));
    st.tick();
    assert_eq!((lists_sent(&log), st.wake_in), (0, None));
    // it ended: the view notes nothing for it (it notes what is going on only), so nothing is sent
    extra.lock().unwrap().push(list_update(&key, vec![Item { ci: Ci::Passed, ..running_run("1") }]));
    st.tick();
    crate::scheduler::advance(Duration::from_secs(25));
    st.tick();
    assert_eq!(lists_sent(&log), 0);
    // three failures in a row
    extra.lock().unwrap().push(list_update(&key, vec![running_run("1")]));
    st.tick();
    for n in 1..=MAX_FAILS {
        crate::scheduler::advance(POLL_EVERY);
        st.note_poll(ForgeCommand::List(key.clone()));
        st.tick();
        assert_eq!(lists_sent(&log), n as usize, "poll {n}");
        extra.lock().unwrap().push(ForgeUpdate::Failed { what: Failed::List(key.clone()), why: "down".into() });
        st.tick();
    }
    crate::scheduler::advance(Duration::from_secs(60));
    st.note_poll(ForgeCommand::List(key.clone()));
    st.tick();
    assert_eq!((lists_sent(&log), st.wake_in), (MAX_FAILS as usize, None), "stopped after three");
    assert!(st.failure(&ForgeCommand::List(key.clone())).is_some(), "the failure is shown with Try again");
    // Try again asks, and when it is answered the clock runs again
    st.refresh_list(&key);
    assert_eq!(lists_sent(&log), MAX_FAILS as usize + 1);
    extra.lock().unwrap().push(list_update(&key, vec![running_run("1")]));
    st.tick();
    st.note_poll(ForgeCommand::List(key.clone()));
    st.tick();
    assert_eq!(st.wake_in, Some(POLL_EVERY));
}

// spec: FRG-235, FRG-232
#[test]
fn frg_235_the_drawn_rows_are_asked_one_at_a_time_after_the_runs_and_a_row_that_is_going_on_is_polled_through_its_checks() {
    let _held = crate::ui_test_support::HeldClock::new();
    let (mut st, log, extra) = silent_state();
    let r = ForgeRef::new(ACCOUNT, REPO, ItemKind::Pull);
    let draw = |st: &mut ForgeState| {
        for n in 1..=3 {
            st.row_ci(&r, &item(&n.to_string(), &sha_of(n), Ci::None));
        }
    };
    // the page of runs has not arrived: nothing is asked for the rows
    draw(&mut st);
    st.tick();
    assert!(checks_sent(&log).is_empty());
    extra.lock().unwrap().push(ForgeUpdate::Runs { account: ACCOUNT.into(), repo: REPO.into(), items: vec![] });
    st.tick();
    draw(&mut st);
    st.tick();
    assert_eq!(checks_sent(&log), [sha_of(1)], "one row");
    draw(&mut st);
    st.tick();
    assert_eq!(checks_sent(&log).len(), 1, "one at a time");
    // the answer says it is going on; the next row is asked after it
    extra.lock().unwrap().push(ForgeUpdate::Checks { account: ACCOUNT.into(), repo: REPO.into(), sha: sha_of(1), state: Ci::Running, checks: vec![check("build", Ci::Running)], next_page: None });
    st.tick();
    draw(&mut st);
    st.tick();
    assert_eq!(checks_sent(&log), [sha_of(1), sha_of(2)]);
    // the row that is going on is asked again after 10 s, while it is drawn
    crate::scheduler::advance(POLL_EVERY);
    draw(&mut st);
    st.tick();
    assert!(checks_sent(&log).iter().filter(|s| **s == sha_of(1)).count() == 2, "{:?}", checks_sent(&log));
}

// spec: FRG-236
#[test]
fn frg_236_the_detail_of_a_pull_request_asks_for_its_checks_once_says_so_while_they_come_and_says_not_known_with_try_again_when_they_fail() {
    let (mut h, log) = H::silent();
    h.r = Some(ForgeRef::new(super::fake::FORGEJO, super::fake::MAIN_REPO, ItemKind::Pull));
    let r = h.r.clone().unwrap();
    let head = "abcdef0123456789";
    let mut pull = item("101", head, Ci::None);
    pull.title = "A pull request".into();
    let detail = Detail { item: pull, body: "Body".into(), body_truncated: false, created: 1, milestone: String::new(), message: String::new(), files: None, checks: vec![], reactions: vec![] };
    let key = ItemKey { r: r.clone(), id: "101".into() };
    h.extra.lock().unwrap().push(ForgeUpdate::Item { key: key.clone(), detail: Box::new(detail), comments: vec![], next_page: None, stale: false, fetched: 0 });
    h.st.ui_of(&r).sel = Some("101".into());
    h.settle("the detail", |h| h.rect("forge:open-browser").is_some());
    for _ in 0..3 {
        h.frame(vec![]);
    }
    let asked = |log: &Arc<Mutex<Vec<ForgeCommand>>>| log.lock().unwrap().iter().filter(|c| matches!(c, ForgeCommand::Checks { sha, .. } if sha == head)).count();
    assert_eq!(asked(&log), 1, "once, however often it is drawn");
    assert!(h.has_part("loading"), "the row says the checks are on their way: {:?}", h.text);
    h.extra.lock().unwrap().push(ForgeUpdate::Failed { what: Failed::Checks { account: r.account.clone(), repo: r.repo.clone(), sha: head.into() }, why: "boom".into() });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has_part("not known") && !h.has_part("passed"), "never passed for what is not known: {:?}", h.text);
    assert_eq!(asked(&log), 1, "a failure is not asked again by itself");
    h.click("forge:ci-retry");
    h.frame(vec![]);
    assert_eq!(asked(&log), 2, "Try again asks");
    let checks = vec![check("build", Ci::Passed), check("lint", Ci::Failed)];
    h.extra.lock().unwrap().push(ForgeUpdate::Checks { account: r.account.clone(), repo: r.repo.clone(), sha: head.into(), state: Ci::Failed, checks, next_page: None });
    h.frame(vec![]);
    h.frame(vec![]);
    assert!(h.has("build · ✓ passed") && h.has("lint · × failed") && !h.has_part("not known"), "{:?}", h.text);
}

// spec: FRG-237, EXT-464
#[test]
fn frg_237_a_further_page_is_added_below_a_page_asked_again_replaces_itself_only_and_one_request_is_out_at_a_time() {
    let mut p = Paged::default();
    assert_eq!(p.set(1, vec![check("a", Ci::Passed), check("b", Ci::Running)], Some(2)), None);
    assert_eq!(p.rest(), Rest::More);
    assert_eq!(p.ask(), Some(2));
    assert_eq!((p.ask(), p.rest()), (None, Rest::Loading), "one request at a time");
    p.fail();
    assert_eq!((p.rest(), p.ask()), (Rest::Failed, Some(2)), "asked again when the person tries again");
    assert_eq!(p.set(2, vec![check("c", Ci::Passed)], None), None);
    assert_eq!((p.rest(), p.several()), (Rest::Unknown, true));
    let names = |p: &Paged| p.rows(true).into_iter().map(|c| (c.name, c.ci)).collect::<Vec<_>>();
    // the first page again (a poll): rows keep their places, and the second page is to be asked again
    assert_eq!(p.set(1, vec![check("a", Ci::Passed), check("b", Ci::Failed)], Some(2)), Some(2));
    assert_eq!(names(&p), [("a".to_string(), Ci::Passed), ("b".to_string(), Ci::Failed), ("c".to_string(), Ci::Passed)]);
    // a later attempt of a job that a later page holds replaces it at its place
    assert_eq!(p.set(2, vec![check("c", Ci::Passed), check("a", Ci::Failed)], None), None);
    assert_eq!(names(&p)[0], ("a".to_string(), Ci::Failed));
    // the forge's list got shorter: the pages after its end go
    assert_eq!(p.set(1, vec![check("a", Ci::Passed)], None), None);
    assert_eq!((names(&p).len(), p.several()), (1, false));
    // a page that brings nothing new ends the list
    assert_eq!(p.set(1, vec![check("a", Ci::Passed)], Some(2)), None);
    p.set(2, vec![check("a", Ci::Passed)], Some(3));
    assert_eq!(p.rest(), Rest::Unknown);
    // what is held is bounded, and the line says so
    let mut big = Paged::default();
    for page in 1..=(MAX_ALL_CHECKS / 100 + 1) as u32 {
        big.set(page, (0..100).map(|i| check(&format!("{page}-{i}"), Ci::Passed)).collect(), Some(page + 1));
    }
    assert_eq!((big.rows(true).len(), big.rest(), big.ask()), (MAX_ALL_CHECKS, Rest::Full, None));
}

// spec: FRG-237, EXT-464
#[test]
fn frg_237_the_state_of_a_commit_is_that_of_all_the_pages_that_are_here() {
    let mut book = settled(&[]);
    let k = key("abcdef0");
    book.arrived_paged(&k, Ci::Passed, vec![check("a", Ci::Passed)], Some(2));
    assert_eq!(book.state(&k), Some(Ci::Passed));
    assert_eq!(book.ask_page(&k), Some(2));
    book.page_arrived(&k, 2, vec![check("b", Ci::Failed)], None);
    assert_eq!(book.state(&k), Some(Ci::Failed), "a failed check on the second page is not hidden by the first");
    assert_eq!(book.ask_page(&k), None);
}
