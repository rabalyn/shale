//! `g:` offline from the snapshot and the server search's timing (FRG-202): the matcher, the number typed exactly, the ranking, the work it does, and the state machine that
//! asks the server after a pause with a clock the test gives.

use super::index::*;
use super::index_tests::{account, raw};
use super::search::*;
use super::{Ci, Item, ItemKind, ItemState, Kind};
use std::time::{Duration, Instant};

fn snap(raws: &[Raw]) -> Snapshot {
    Snapshot::build(raws, &[account("home", "https://git.example.test", Kind::Forgejo, &["ada/shale"])], 1)
}

fn entry(repo: &str, thing: Thing, id: &str, title: &str) -> Raw {
    raw("home", repo, thing, id, title, "")
}

fn titles(s: &Snapshot, found: &[Found]) -> Vec<String> {
    found.iter().map(|f| format!("{}:{}", s.entries()[f.at].tag(), s.entries()[f.at].title)).collect()
}

// spec: FRG-214, FRG-202
#[test]
fn frg_202_the_text_finds_by_title_label_author_and_repository_and_a_number_typed_exactly_comes_first() {
    let mut labelled = entry("ada/shale", Thing::Issue, "30", "Unrelated words");
    labelled.item.labels = vec![super::Label { name: "crashes".into(), colour: None }];
    let mut by_bo = entry("ada/shale", Thing::Issue, "31", "Nothing here");
    by_bo.item.author = "bo".into();
    let raws = vec![
        entry("ada/shale", Thing::Issue, "12", "Search crashes on empty text"),
        entry("ada/shale", Thing::Pull, "7", "Add search to the add-ons"),
        entry("ada/docs", Thing::Issue, "12", "Typo in the guide"),
        labelled,
        by_bo,
        entry("ada/shale", Thing::Repo, "", "ada/shale"),
    ];
    let s = snap(&raws);
    let crashes = titles(&s, &local(&s, "crashes", 10));
    assert!(crashes.contains(&"shale#12:Search crashes on empty text".to_string()) && crashes.contains(&"shale#30:Unrelated words".to_string()), "the title and the label are found: {crashes:?}");
    assert!(!crashes.contains(&"docs#12:Typo in the guide".to_string()));
    assert!(titles(&s, &local(&s, "bo", 10)).contains(&"shale#31:Nothing here".to_string()), "the author is found");
    assert!(titles(&s, &local(&s, "ada/docs", 10)).contains(&"docs#12:Typo in the guide".to_string()), "the repository is found");
    // a number typed exactly: bare, with a hash, and with the repository
    for typed in ["7", "#7", "shale#7", "ada/shale#7", "shale!7"] {
        let found = local(&s, typed, 10);
        assert_eq!(titles(&s, &found)[0], "shale#7:Add search to the add-ons", "{typed}");
        assert_eq!(found[0].score, 10_000, "{typed}: above every score of the matcher");
    }
    let twelve = titles(&s, &local(&s, "#12", 10));
    assert_eq!(twelve[..2], ["shale#12:Search crashes on empty text", "docs#12:Typo in the guide"], "both repositories have a 12, the followed one first");
    assert_eq!(titles(&s, &local(&s, "docs#12", 10))[0], "docs#12:Typo in the guide");
    assert!(local(&s, "   ", 10).is_empty() && local(&s, "search", 0).is_empty());
    assert!(local(&s, "zzzzqq", 10).is_empty(), "a text that is nowhere finds nothing");
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_an_equal_match_is_ranked_by_followed_repository_then_open_then_newest() {
    let mut closed = entry("ada/shale", Thing::Issue, "1", "same words");
    closed.item.state = ItemState::Closed;
    closed.item.updated = 900;
    let mut old = entry("ada/shale", Thing::Issue, "2", "same words");
    old.item.updated = 100;
    let mut new = entry("ada/shale", Thing::Issue, "3", "same words");
    new.item.updated = 500;
    let mut elsewhere = entry("ada/other", Thing::Issue, "4", "same words");
    elsewhere.item.updated = 999;
    let s = snap(&[closed, old, new, elsewhere]);
    let ids: Vec<String> = local(&s, "same words", 10).iter().map(|f| s.entries()[f.at].id.clone()).collect();
    assert_eq!(ids, ["3", "2", "1", "4"], "followed and open and newest, then followed and open, then closed, then the repository nobody follows");
    assert_eq!(local(&s, "same words", 2).len(), 2, "the limit holds");
}

// spec: FRG-207, FRG-202
#[test]
fn frg_202_the_work_of_a_search_is_one_pass_of_the_matcher_over_the_entries_and_grows_with_them() {
    let work = |n: usize| {
        let raws: Vec<Raw> = (0..n).map(|i| entry("ada/shale", Thing::Issue, &(i + 1).to_string(), &format!("title number {i}"))).collect();
        let s = snap(&raws);
        let before = crate::name_match::scored();
        let found = local(&s, "title", 5);
        assert_eq!(found.len(), 5);
        crate::name_match::scored() - before
    };
    let (small, double) = (work(100), work(200));
    assert!(small > 0 && small <= 4 * 100, "at most one look at each of four names per entry: {small}");
    assert_eq!(double, 2 * small, "twice the entries, twice the looks, and nothing else is scanned");
}

fn t0() -> Instant {
    Instant::now()
}

fn remote_row(id: &str) -> RemoteRow {
    let item = Item {
        id: id.into(),
        title: format!("From the server {id}"),
        state: ItemState::Open,
        labels: vec![],
        author: "ada".into(),
        assignees: vec![],
        updated: 1,
        comments: 0,
        ci: Ci::None,
        url: String::new(),
        head: String::new(),
        sha: String::new(),
        duration_s: None,
    };
    RemoteRow::of("home", "ada/shale", ItemKind::Issue, item).expect("an issue row")
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_the_server_is_asked_only_after_a_pause_in_typing_one_request_at_a_time_and_the_same_text_once() {
    let mut r = Remote::default();
    let now = t0();
    r.typed("sea", now);
    assert_eq!(r.due(now + PAUSE - Duration::from_millis(1)), None, "the pause is not over");
    assert_eq!(r.wake_in(now), Some(PAUSE), "the window is asked to draw again when it is");
    r.typed("sear", now + Duration::from_millis(500));
    assert_eq!(r.due(now + PAUSE), None, "another key starts the wait again");
    let at = now + Duration::from_millis(500) + PAUSE;
    let (generation, text) = r.due(at).expect("due");
    assert_eq!(text, "sear");
    assert!(r.in_flight());
    assert_eq!(r.due(at + PAUSE), None, "at most one request in flight");
    assert_eq!(r.wake_in(at), None, "nothing waits while one is in flight");
    assert!(r.answered(generation, vec![remote_row("1")]));
    assert_eq!(r.due(at + PAUSE * 2), None, "the same text is not asked twice");
    assert_eq!(r.rows_for("sear").len(), 1);
    assert!(r.rows_for("seat").is_empty() && r.rows_for("se").is_empty(), "an answer is for the text it was asked for");
    assert_eq!(r.rows_for("  sear ").len(), 1, "blanks around the text do not matter");
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_an_answer_to_older_text_is_dropped_a_short_text_or_a_number_is_not_asked_and_a_failure_is_not_retried() {
    let mut r = Remote::default();
    let now = t0();
    r.typed("searching", now);
    let (old, _) = r.due(now + PAUSE).expect("due");
    r.typed("searching more", now + PAUSE);
    assert!(!r.is_current(old));
    assert!(!r.answered(old, vec![remote_row("1")]), "the person typed on");
    assert!(r.rows_for("searching").is_empty() && r.rows_for("searching more").is_empty());
    assert!(!r.in_flight(), "the answer of the old request ends it");
    let (new, text) = r.due(now + PAUSE * 3).expect("the new text is due");
    assert_eq!(text, "searching more");
    r.failed(new);
    assert!(!r.in_flight());
    assert_eq!(r.due(now + PAUSE * 9), None, "a failing server is not asked in every frame");
    r.typed("se", now + PAUSE * 9);
    assert_eq!(r.due(now + PAUSE * 12), None, "two characters are too few");
    r.typed("1062", now + PAUSE * 12);
    assert_eq!(r.due(now + PAUSE * 15), None, "a number is found by the index, not asked");
    r.typed("a long text", now + PAUSE * 15);
    assert!(r.due(now + PAUSE * 18).is_some());
    assert_eq!(r.current_text(), "a long text");
    r.clear();
    assert!(r.rows_for("a long text").is_empty() && !r.in_flight() && r.wake_in(now).is_none());
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_the_rows_of_the_server_are_capped_and_a_run_or_a_row_without_a_repository_is_no_row() {
    let mut r = Remote::default();
    let now = t0();
    r.typed("many", now);
    let (g, _) = r.due(now + PAUSE).expect("due");
    assert!(r.answered(g, (0..MAX_REMOTE + 20).map(|i| remote_row(&i.to_string())).collect()));
    assert_eq!(r.rows_for("many").len(), MAX_REMOTE);
    let item = remote_row("1").item;
    assert!(RemoteRow::of("home", "ada/shale", ItemKind::Run, item.clone()).is_none());
    assert!(RemoteRow::of("home", "", ItemKind::Issue, item).is_none());
    let hostile = Item { title: "ev\u{202e}il\u{7}".into(), author: "a\u{200b}da".into(), ..remote_row("1").item };
    let row = RemoteRow::of("home", "ada/shale", ItemKind::Pull, hostile).unwrap();
    assert_eq!((row.item.title.as_str(), row.item.author.as_str(), row.thing), ("evil", "ada", Thing::Pull), "what the server says is cleaned like the index");
}

// spec: FRG-202, FRG-214
#[test]
fn frg_202_a_number_typed_never_wakes_the_window_and_a_cancel_drops_what_waits() {
    let t = Instant::now();
    let mut r = Remote::default();
    r.typed("1062", t);
    assert!(r.wake_in(t).is_none() && r.wake_in(t + PAUSE * 9).is_none(), "a number is never asked, so it never asks for a repaint (it was Some(0) for ever)");
    assert!(r.due(t + PAUSE * 9).is_none());
    r.typed("shale crash", t);
    assert_eq!(r.wake_in(t), Some(PAUSE));
    let after_pause = t + PAUSE;
    assert_eq!(r.wake_in(after_pause), Some(Duration::ZERO), "due now: the same rule as `due`");
    assert!(r.due(after_pause).is_some(), "and `due` agrees");
    assert!(r.wake_in(after_pause).is_none(), "asked: nothing waits");
    // a text that waits is dropped by a cancel, and a request in flight stays counted until its answer comes
    r.typed("shale crash again", t);
    assert!(r.wake_in(t + PAUSE).is_none(), "one request is out: nothing waits");
    r.cancel();
    assert!(r.wake_in(t + PAUSE * 9).is_none() && r.due(t + PAUSE * 9).is_none(), "nothing waits after a cancel");
    assert!(r.in_flight());
    assert!(!r.answered(2, vec![]), "the answer of the request that was out is stale after a cancel");
    assert!(!r.in_flight() && r.rows_for("shale crash again").is_empty());
}
