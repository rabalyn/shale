//! The index sync on the pretend GitHub (FRG-200, FRG-201, FRG-010): the requests are counted, the clock is the manual one and nothing waits (DEV-130).

use super::*;
use crate::fake_server::{HEAD_SHA, REPO};
use crate::server::ForgeService;
use crate::testkit::{config, list_params, rig, Rig, ACCOUNT, START_MS};
use serde_json::{json, Value};
use shale_addon_sdk::threaded::Handled;
use shale_source_protocol::framing::INVALID_PARAMS;
use shale_source_protocol::validate::MAX_TOKEN;
use shale_source_protocol::{Family, Payload};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn follow(rig: &Rig, repos: &[&str]) {
    let mut c = config(ACCOUNT);
    c.repos = repos.iter().map(|r| (*r).to_string()).collect();
    rig.engine.set_account(c);
}

fn params(token: Option<String>) -> SyncParams {
    SyncParams { account: ACCOUNT.into(), collection: ALL.into(), token, ..SyncParams::default() }
}

fn go(rig: &Rig, token: Option<String>) -> Result<SyncResult, ForgeError> {
    run(&rig.engine, &*rig.net, &params(token), &|| false)
}

/// Every `changes` the helper sent so far.
fn sent(rig: &Rig) -> Vec<Changes> {
    rig.fake.notices().into_iter().filter(|(m, _)| m == methods::CHANGES).map(|(_, v)| serde_json::from_value(v).expect("a changes notification")).collect()
}

/// The token of the last batch for `*`.
fn token_of(all: &[Changes]) -> Option<String> {
    all.iter().rev().find(|c| c.collection == ALL).and_then(|c| c.new_token.clone())
}

fn ids(c: &Changes) -> Vec<&str> {
    c.upserts.iter().map(|i| i.id.as_str()).collect()
}

fn raw(n: usize) -> ForgeItem {
    serde_json::from_value(json!({"account": ACCOUNT, "repo": REPO, "kind": "issue", "id": n.to_string(), "title": "t", "updated": "2026-12-14T15:40:17Z"})).expect("an item")
}

fn newest_ms() -> u64 {
    parse_rfc3339("2026-12-14T15:40:17Z").expect("a time")
}

// spec: FRG-200, FRG-201
#[test]
fn frg_201_a_first_run_reads_the_followed_repository_whole_and_sends_it_once_with_a_reset_and_then_the_token() {
    let rig = rig();
    follow(&rig, &[REPO]);
    let result = go(&rig, None).unwrap();
    // three pages of issues, one of pull requests, two of commits, and the two requests of the CI state of HEAD
    assert_eq!(rig.fake.count(), 8, "{:?}", rig.fake.requests());
    assert!(rig.fake.requests()[0].starts_with(&format!("GET /repos/{REPO}/issues?state=all&per_page=100&page=1")), "{:?}", rig.fake.requests());
    let all = sent(&rig);
    assert_eq!(all.len(), 2, "the repository in one batch with a reset, then the token");
    let repo = &all[0];
    assert_eq!((repo.account.as_str(), repo.collection.as_str(), repo.reset, repo.new_token.is_none()), (ACCOUNT, REPO, true, true));
    let head = format!("commit/{HEAD_SHA}");
    for want in ["repo", "issue/20", "pull/155", head.as_str()] {
        assert!(ids(repo).contains(&want), "{want} is in the index: {:?}", ids(repo));
    }
    assert!(repo.upserts.iter().all(|i| i.collection == REPO && i.family == Family::Generic && matches!(i.payload, Some(Payload::Other(_)))));
    let counts = result.counts.expect("counts");
    assert_eq!((counts.new as usize, counts.failed, counts.changed), (repo.upserts.len(), 0, 0));
    let head_item = repo.upserts.iter().find(|i| i.id == head).unwrap();
    let Some(Payload::Other(v)) = &head_item.payload else { panic!("a payload") };
    assert_ne!(v["ci"], "none", "the CI state of HEAD is on the newest commit");
    // the token is the cursor: the forge's newest time minus two minutes, and when this was done
    let tok = &all[1];
    assert_eq!((tok.collection.as_str(), tok.reset, tok.upserts.len()), (ALL, false, 0));
    let cursor = Cursors::read(tok.new_token.as_deref()).get(REPO).expect("a cursor");
    assert_eq!(cursor, RepoCursor { since_ms: newest_ms() - OVERLAP_MS, full_ms: START_MS, commits_ms: START_MS });
}

// spec: FRG-201
#[test]
fn frg_201_without_a_list_of_repositories_nothing_is_indexed_and_no_request_is_made() {
    let rig = rig();
    follow(&rig, &[]);
    let result = go(&rig, None).unwrap();
    assert_eq!(rig.fake.count(), 0);
    let all = sent(&rig);
    assert_eq!(all.len(), 1, "the token alone");
    assert_eq!((all[0].collection.as_str(), all[0].upserts.len()), (ALL, 0));
    assert_eq!(result.counts.unwrap().new, 0);
}

// spec: FRG-201
#[test]
fn frg_201_the_next_run_asks_only_for_what_changed_the_commits_now_and_then_and_everything_again_after_a_week() {
    let rig = rig();
    follow(&rig, &[REPO]);
    go(&rig, None).unwrap();
    let token = token_of(&sent(&rig));
    assert!(token.is_some());
    // an incremental run: the first page of the issues (and the second, which holds only older ones), the pull requests; no commits yet
    let (batches, requests) = (sent(&rig).len(), rig.fake.count());
    let result = go(&rig, token).unwrap();
    assert_eq!(rig.fake.count() - requests, 3, "{:?}", &rig.fake.requests()[requests..]);
    let second = sent(&rig);
    let repo = &second[batches];
    assert!(!repo.reset && repo.new_token.is_none(), "no reset for an incremental run");
    assert_eq!(repo.upserts.len(), 30, "the 25 issues and the 5 pull requests of the first pages: {:?}", ids(repo));
    assert!(!ids(repo).contains(&"repo") && !ids(repo).iter().any(|i| i.starts_with("commit/")));
    assert_eq!(result.counts.unwrap().changed, 30);
    // half an hour later the commits and the CI state of HEAD are fetched again, and the items are sent again as upserts (harmless)
    rig.clock.advance(Duration::from_secs(31 * 60));
    let token = token_of(&sent(&rig));
    let (batches, requests) = (sent(&rig).len(), rig.fake.count());
    go(&rig, token).unwrap();
    assert_eq!(rig.fake.count() - requests, 7, "{:?}", &rig.fake.requests()[requests..]);
    let third = sent(&rig);
    assert!(ids(&third[batches]).contains(&format!("commit/{HEAD_SHA}").as_str()) && !third[batches].reset);
    // a week later it reads everything again, with a reset: the forge's deletes and the twelve months are taken into account
    rig.clock.advance(Duration::from_secs(8 * 24 * 3600));
    let token = token_of(&sent(&rig));
    let (batches, requests) = (sent(&rig).len(), rig.fake.count());
    go(&rig, token).unwrap();
    assert_eq!(rig.fake.count() - requests, 8);
    let fourth = sent(&rig);
    assert!(fourth[batches].reset && ids(&fourth[batches]).contains(&"repo"));
}

// spec: FRG-201, FRG-208
#[test]
fn frg_201_a_lost_damaged_or_newer_token_is_a_full_run_so_cursor_and_data_cannot_disagree() {
    let too_long = "x".repeat(MAX_TOKEN + 1);
    let newer = "{\"v\":2,\"r\":{}}".to_string();
    for token in [None, Some("not json".to_string()), Some(newer), Some(too_long)] {
        let rig = rig();
        follow(&rig, &[REPO]);
        go(&rig, token.clone()).unwrap();
        assert_eq!(rig.fake.count(), 8, "{token:?}");
        assert!(sent(&rig)[0].reset, "{token:?}");
    }
}

// spec: FRG-201
#[test]
fn frg_201_a_repository_that_is_taken_out_of_the_list_is_dropped_with_a_reset_and_no_upserts() {
    let rig = rig();
    follow(&rig, &[REPO]);
    go(&rig, None).unwrap();
    let mut cursors = Cursors::read(token_of(&sent(&rig)).as_deref());
    cursors.set_resume_at(Some(REPO));
    let (batches, requests) = (sent(&rig).len(), rig.fake.count());
    follow(&rig, &[]);
    go(&rig, cursors.token()).unwrap();
    assert_eq!(rig.fake.count(), requests, "nothing is asked");
    let after = &sent(&rig)[batches..];
    assert_eq!(after.len(), 2);
    assert_eq!((after[0].collection.as_str(), after[0].reset, after[0].upserts.len(), after[0].deletes.len()), (REPO, true, 0, 0));
    let token = after[1].new_token.as_deref();
    assert_eq!(Cursors::read(token), Cursors::default(), "its cursor is gone with it");
}

// spec: FRG-201
#[test]
fn frg_201_a_repository_that_is_not_there_keeps_its_items_says_so_and_the_run_goes_on_with_the_next() {
    let rig = rig();
    follow(&rig, &["labowner/gone", REPO]);
    let result = go(&rig, None).unwrap();
    let counts = result.counts.unwrap();
    assert_eq!(counts.failed, 0);
    assert_eq!(counts.notes.len(), 1, "{:?}", counts.notes);
    assert!(counts.notes[0].starts_with("labowner/gone was not found") && counts.notes[0].contains("its items stay as they are"), "{:?}", counts.notes);
    let all = sent(&rig);
    assert_eq!(all.iter().filter(|c| c.collection == "labowner/gone").count(), 0, "nothing at all for it: its items stay in the index");
    assert_eq!(all[0].collection, REPO);
    assert_eq!(Cursors::read(token_of(&all).as_deref()).names(), [REPO], "and it has no cursor");
    assert_eq!(rig.fake.count(), 9, "one request for the missing repository, eight for the other");
}

// spec: FRG-201, FRG-209
#[test]
fn frg_201_a_failure_half_way_sends_nothing_for_that_repository_and_keeps_its_cursor() {
    let rig = rig();
    follow(&rig, &[REPO]);
    go(&rig, None).unwrap();
    let first_token = token_of(&sent(&rig));
    let batches = sent(&rig).len();
    rig.fake.server(|s| s.unreachable = true);
    let result = go(&rig, first_token.clone()).unwrap();
    let counts = result.counts.unwrap();
    assert_eq!(counts.failed, 1);
    assert!(counts.notes[0].starts_with(&format!("{REPO} could not be read")), "{:?}", counts.notes);
    let after = &sent(&rig)[batches..];
    assert_eq!(after.len(), 1, "only the token: nothing for the repository");
    assert_eq!(after[0].collection, ALL);
    assert_eq!(Cursors::read(after[0].new_token.as_deref()), Cursors::read(first_token.as_deref()), "the cursor stays where it was");
}

// spec: FRG-201
#[test]
fn frg_201_a_refusal_of_the_account_ends_the_run_after_the_token_was_sent_and_the_other_repositories_are_not_asked() {
    let rig = rig();
    follow(&rig, &[REPO, "labowner/other"]);
    rig.fake.server(|s| s.failure = Some((401, json!({"message": "Bad credentials"}).to_string())));
    let e = go(&rig, None).unwrap_err();
    assert!(matches!(e, ForgeError::Unauthorized(_)), "{e}");
    assert_eq!(rig.fake.count(), 1, "the second repository is not asked");
    let all = sent(&rig);
    assert_eq!((all.len(), all[0].collection.as_str()), (1, ALL), "the token of what was done, which is nothing");
}

// spec: FRG-201, FRG-209
#[test]
fn frg_201_a_cancel_stops_before_the_next_request_and_sends_nothing_for_the_repository_but_the_token() {
    let rig = rig();
    follow(&rig, &[REPO]);
    let asked = AtomicUsize::new(0);
    let e = run(&rig.engine, &*rig.net, &params(None), &|| asked.fetch_add(1, Ordering::SeqCst) >= 1).unwrap_err();
    assert!(e.to_string().contains("cancelled"), "{e}");
    assert_eq!(rig.fake.count(), 1, "the first page, then the cancel is seen before the second request");
    let all = sent(&rig);
    assert_eq!((all.len(), all[0].collection.as_str(), all[0].upserts.len()), (1, ALL, 0));
}

// spec: FRG-201, FRG-011, FRG-210
#[test]
fn frg_201_a_quota_that_is_nearly_used_up_stops_the_run_and_not_the_views() {
    let rig = rig();
    follow(&rig, &[REPO]);
    let reset = START_MS / 1000 + 60;
    rig.fake.server(|s| s.quota = Some((10, reset)));
    let e = go(&rig, None).unwrap_err();
    assert!(e.to_string().contains("quota"), "{e}");
    assert_eq!(rig.fake.count(), 1, "one request told the quota, the next was not made");
    assert_eq!(sent(&rig).len(), 1, "the token alone");
    // a view still asks: the client blocks an account only when the quota is used up
    let page = rig.engine.list(&rig.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert!(!page.items.is_empty());
    let requests = rig.fake.count();
    go(&rig, None).unwrap_err();
    assert_eq!(rig.fake.count(), requests, "a run before the reset sends no requests");
    rig.clock.advance(Duration::from_secs(60));
    rig.fake.server(|s| s.quota = Some((500, reset + 60)));
    assert!(go(&rig, None).unwrap().counts.unwrap().new > 0, "sync recovers after quota resets without another view request");
}

// spec: FRG-201, FRG-210
#[test]
fn frg_201_the_run_waits_behind_what_the_person_opened_and_never_for_ever() {
    let rig = rig();
    follow(&rig, &[REPO]);
    go(&rig, None).unwrap();
    assert!(rig.fake.waits().is_empty(), "nobody is looking: no wait");
    let rig = crate::testkit::rig();
    follow(&rig, &[REPO]);
    let _open = rig.engine.hold_view();
    go(&rig, None).unwrap();
    let waits = rig.fake.waits();
    assert!(!waits.is_empty() && waits.len().is_multiple_of(YIELD_TRIES), "{} waits", waits.len());
    assert!(waits.iter().all(|w| *w == YIELD_WAIT));
    assert_eq!(rig.fake.count(), 8, "the run finished all the same");
}

// spec: FRG-201
#[test]
fn frg_201_an_unreadable_row_is_no_item_of_the_index_and_is_counted() {
    let rig = rig();
    follow(&rig, &[REPO]);
    rig.fake.server(|s| {
        s.overrides.insert(format!("/repos/{REPO}/issues?state=all&per_page=100&page=1&sort=updated&direction=desc"), r#"[{"title": "no number"}]"#.to_string());
    });
    let result = go(&rig, None).unwrap();
    assert_eq!(result.counts.unwrap().failed, 1);
    let repo = &sent(&rig)[0];
    assert!(ids(repo).iter().all(|i| !i.contains("unreadable")), "{:?}", ids(repo));
    assert!(ids(repo).contains(&"pull/155"), "the rest is there");
}

// spec: FRG-201
#[test]
fn frg_201_at_most_5000_items_of_a_repository_stay_and_the_newest_are_the_ones() {
    let mut f = Fetched::default();
    for n in 0..MAX_PER_REPO {
        assert!(f.add(raw(n)));
    }
    assert!(!f.cut && f.rows.len() == MAX_PER_REPO);
    assert!(f.add(raw(0)) && f.rows.len() == MAX_PER_REPO, "an item seen twice is one item");
    assert!(!f.add(raw(MAX_PER_REPO)) && f.cut, "the 5001st is not taken and the run says so");
    assert_eq!(f.rows[0].id, "0", "the newest come first, so the newest stay");
    assert_eq!(f.newest_ms, Some(newest_ms()));
}

fn with_run<R>(rig: &Rig, f: impl FnOnce(&mut Run) -> R) -> R {
    let config = rig.engine.account(ACCOUNT).unwrap();
    let backend = backend_for(config.kind).unwrap();
    let net: &dyn Net = &*rig.net;
    let mut run = Run { engine: &rig.engine, net, cancelled: &|| false, config: &config, backend: backend.as_ref(), now: START_MS, cursors: Cursors::default(), counts: SyncCounts::default(), total: 0, told: None };
    f(&mut run)
}

// spec: FRG-201, FRG-209
#[test]
fn frg_201_a_repository_is_sent_in_batches_within_the_limits_and_only_the_first_carries_the_reset() {
    let rig = rig();
    follow(&rig, &[REPO]);
    let items: Vec<Item> = (0..450).map(|n| item_of(ForgeKind::Github, &raw(n)).unwrap()).collect();
    with_run(&rig, |run| run.send(REPO, true, items));
    let all = sent(&rig);
    assert_eq!(all.iter().map(|c| (c.upserts.len(), c.reset)).collect::<Vec<_>>(), [(200, true), (200, false), (50, false)]);
    // a full run of a repository that has nothing is a reset and nothing else
    let before = all.len();
    with_run(&rig, |run| run.send(REPO, true, vec![]));
    let after = &sent(&rig)[before..];
    assert_eq!(after.iter().map(|c| (c.upserts.len(), c.reset)).collect::<Vec<_>>(), [(0, true)]);
    // an incremental run with nothing sends nothing
    with_run(&rig, |run| run.send(REPO, false, vec![]));
    assert_eq!(sent(&rig).len(), before + 1);
    // a batch that would be bigger than half a megabyte is cut by its bytes, not only by its count
    let mut fat = item_of(ForgeKind::Github, &raw(1)).unwrap();
    fat.envelope.snippet = "s".repeat(16 * 1024);
    let many: Vec<Item> = (0..100).map(|n| Item { id: format!("issue/{n}"), ..fat.clone() }).collect();
    let before = sent(&rig).len();
    with_run(&rig, |run| run.send(REPO, false, many));
    let cut = &sent(&rig)[before..];
    assert!(cut.len() >= 3 && cut.iter().all(|c| c.upserts.len() <= 40), "{:?}", cut.iter().map(|c| c.upserts.len()).collect::<Vec<_>>());
    assert_eq!(cut.iter().map(|c| c.upserts.len()).sum::<usize>(), 100);
}

// spec: FRG-201
#[test]
fn frg_201_a_run_at_20000_items_records_the_next_repository_without_fetching_it() {
    let rig = rig();
    follow(&rig, &[REPO]);
    let notes = with_run(&rig, |run| {
        run.total = MAX_PER_RUN;
        run.all().unwrap();
        run.counts.notes.clone()
    });
    assert_eq!(rig.fake.count(), 0);
    assert!(notes[0].contains("20000") && notes[0].contains(REPO), "{notes:?}");
    let all = sent(&rig);
    assert_eq!(all.len(), 1);
    let cursors = Cursors::read(token_of(&all).as_deref());
    assert_eq!(cursors.resume_at(), Some(REPO));
    assert_eq!(cursors.get(REPO), None);
}

// spec: FRG-201
#[test]
fn frg_201_a_full_repository_that_does_not_fit_is_deferred_without_a_reset_or_a_new_cursor() {
    let rig = rig();
    follow(&rig, &[REPO]);
    with_run(&rig, |run| {
        run.total = MAX_PER_RUN - 1;
        run.all().unwrap();
        assert_eq!(run.total, MAX_PER_RUN - 1);
        assert_eq!(run.counts.new, 0);
    });
    assert!(rig.fake.count() > 0, "the repository was fetched");
    let all = sent(&rig);
    assert_eq!(all.len(), 1, "only the resume token was sent");
    assert_eq!(all[0].collection, ALL);
    let cursors = Cursors::read(token_of(&all).as_deref());
    assert_eq!(cursors.resume_at(), Some(REPO));
    assert_eq!(cursors.get(REPO), None);
    go(&rig, token_of(&all)).unwrap();
    let next = sent(&rig);
    assert_eq!(next[1].collection, REPO);
    assert!(next[1].reset, "the next run sends the complete full sync");
    assert_eq!(Cursors::read(token_of(&next).as_deref()).resume_at(), None);
}

// spec: FRG-201
#[test]
fn frg_201_an_incremental_repository_deferred_by_the_budget_keeps_its_cursor_and_resumes_first() {
    let rig = rig();
    let earlier = "labowner/earlier";
    let later = "labowner/later";
    follow(&rig, &[earlier, REPO, later]);
    let old = RepoCursor { since_ms: newest_ms() - 2 * OVERLAP_MS, full_ms: START_MS, commits_ms: START_MS };
    with_run(&rig, |run| {
        for repo in [earlier, REPO, later] {
            run.cursors.set(repo, old);
        }
        run.total = MAX_PER_RUN - 29;
        run.all().unwrap();
        assert_eq!(run.total, MAX_PER_RUN - 29);
        assert_eq!(run.counts.changed, 0);
        assert_eq!(run.cursors.get(REPO), Some(old));
    });
    let all = sent(&rig);
    assert_eq!(all.len(), 1, "the 30-item incremental repository was deferred whole");
    assert_eq!(all[0].collection, ALL);
    let token = token_of(&all);
    let cursors = Cursors::read(token.as_deref());
    assert_eq!(cursors.resume_at(), Some(REPO));
    assert_eq!(cursors.get(REPO), Some(old));
    let requests = rig.fake.count();
    assert!(rig.fake.requests()[0].starts_with(&format!("GET /repos/{earlier}/")));
    assert!(!rig.fake.requests().iter().any(|r| r.starts_with(&format!("GET /repos/{later}/"))));
    go(&rig, token).unwrap();
    let next = sent(&rig);
    assert_eq!(next[1].collection, REPO);
    assert!(!next[1].reset && next[1].upserts.len() == 30);
    let cursors = Cursors::read(token_of(&next).as_deref());
    assert_eq!(cursors.resume_at(), None);
    assert_eq!(cursors.get(REPO), Some(RepoCursor { since_ms: newest_ms() - OVERLAP_MS, ..old }));
    let requests = &rig.fake.requests()[requests..];
    assert!(requests[0].starts_with(&format!("GET /repos/{REPO}/")));
    assert!(requests[requests.len() - 2].starts_with(&format!("GET /repos/{later}/")));
    assert!(requests[requests.len() - 1].starts_with(&format!("GET /repos/{earlier}/")));
}

// spec: FRG-201
#[test]
fn frg_201_a_repository_that_exactly_fits_the_remaining_budget_is_sent_whole() {
    let rig = rig();
    let later = "labowner/later";
    follow(&rig, &[REPO, later]);
    with_run(&rig, |run| {
        let old = RepoCursor { since_ms: newest_ms() - 2 * OVERLAP_MS, full_ms: START_MS, commits_ms: START_MS };
        run.cursors.set(REPO, old);
        run.cursors.set(later, old);
        run.total = MAX_PER_RUN - 30;
        run.all().unwrap();
        assert_eq!(run.total, MAX_PER_RUN);
        assert_eq!(run.counts.changed, 30);
    });
    let all = sent(&rig);
    assert_eq!(all[0].collection, REPO);
    assert!(!all[0].reset);
    assert_eq!(all[0].upserts.len(), 30);
    assert_eq!(Cursors::read(token_of(&all).as_deref()).resume_at(), Some(later));
    assert!(!rig.fake.requests().iter().any(|r| r.starts_with(&format!("GET /repos/{later}/"))));
}

// spec: FRG-201, EXT-021
#[test]
fn frg_201_the_protocol_request_sync_answers_for_the_collection_star_only_and_the_helper_says_it_takes_layout_notes() {
    let rig = rig();
    follow(&rig, &[REPO]);
    let service = ForgeService::new(Arc::clone(&rig.engine));
    let Handled::Answer(answer) = service.dispatch(&rig.net, methods::SYNC, json!({"account": ACCOUNT, "collection": "*"})) else { panic!("an answer") };
    let value: Value = answer.expect("a result");
    assert_eq!((value["more"].clone(), value["counts"]["failed"].clone()), (json!(false), json!(0)));
    assert!(value["counts"]["new"].as_u64().unwrap_or(0) > 100, "{value}");
    let Handled::Answer(refused) = service.dispatch(&rig.net, methods::SYNC, json!({"account": ACCOUNT, "collection": "inbox"})) else { panic!("an answer") };
    assert_eq!(refused.unwrap_err().code, INVALID_PARAMS);
    let features = crate::server::hello().features;
    assert!(features.iter().any(|f| f == shale_source_protocol::feature::VAULT_LAYOUT), "{features:?}");
}

fn dated(kind: &str, n: usize, updated: &str) -> ForgeItem {
    serde_json::from_value(json!({"account": ACCOUNT, "repo": REPO, "kind": kind, "id": n.to_string(), "title": "t", "updated": updated})).expect("an item")
}

// spec: FRG-201, FRG-209
#[test]
fn frg_201_a_403_for_one_repository_is_said_in_the_notes_keeps_its_items_and_cursor_and_the_next_repository_is_asked() {
    let rig = rig();
    follow(&rig, &[REPO]);
    go(&rig, None).unwrap();
    let first = token_of(&sent(&rig));
    let (batches, requests) = (sent(&rig).len(), rig.fake.count());
    // the token may not read the first repository of the list any more; the second one is asked all the same
    follow(&rig, &[REPO, "labowner/other"]);
    rig.fake.server(|s| s.forbid_repo = Some(REPO.to_string()));
    let counts = go(&rig, first.clone()).unwrap().counts.unwrap();
    assert_eq!(counts.failed, 1);
    assert!(counts.notes.iter().any(|n| n.starts_with(&format!("The token may not read {REPO}")) && n.contains("its items stay as they are")), "{:?}", counts.notes);
    assert!(counts.notes.iter().any(|n| n.starts_with("labowner/other was not found")), "the next one was asked: {:?}", counts.notes);
    assert!(rig.fake.requests()[requests..].iter().any(|r| r.contains("/repos/labowner/other")), "{:?}", &rig.fake.requests()[requests..]);
    let after = &sent(&rig)[batches..];
    assert!(after.iter().all(|c| c.collection == ALL), "nothing for either repository: their items stay");
    assert_eq!(Cursors::read(token_of(&sent(&rig)).as_deref()), Cursors::read(first.as_deref()), "and the cursor stays where it was");
}

// spec: FRG-201
#[test]
fn frg_201_the_issues_and_the_pull_requests_together_are_cut_to_the_newest_5000_and_the_pull_requests_are_not_crowded_out() {
    let mut f = Fetched::default();
    // 5000 old issues came first, then ten newer pull requests
    for n in 0..MAX_PER_REPO {
        assert!(f.add(dated("issue", n, "2026-01-01T00:00:00Z")));
    }
    for n in 0..10 {
        assert!(f.add(dated("pull", n, "2026-12-01T00:00:00Z")), "a pull request has its own place while it is read");
    }
    assert!(!f.cut && f.rows.len() == MAX_PER_REPO + 10);
    f.finish();
    assert!(f.cut && f.rows.len() == MAX_PER_REPO, "the run says so");
    assert_eq!(f.rows.iter().filter(|i| i.kind == ForgeItemKind::Pull).count(), 10, "all ten pull requests stay");
    assert_eq!(f.rows.iter().filter(|i| i.kind == ForgeItemKind::Issue).count(), MAX_PER_REPO - 10, "the ten oldest issues are the ones that go");
    assert!(f.rows.windows(2).all(|w| parse_rfc3339(&w[0].updated) >= parse_rfc3339(&w[1].updated)), "newest first");
    // a kind alone never takes more than the repository holds
    let mut g = Fetched::default();
    for n in 0..MAX_PER_REPO {
        assert!(g.add(dated("pull", n, "2026-12-01T00:00:00Z")));
    }
    assert!(!g.add(dated("pull", MAX_PER_REPO, "2026-12-01T00:00:00Z")) && g.cut);
    assert!(g.add(dated("issue", 1, "2026-12-01T00:00:00Z")), "the other kind is still read");
}

// spec: FRG-201
#[test]
fn frg_201_the_repositories_that_waited_longest_are_read_first_so_a_run_that_stops_at_its_limit_does_not_starve_the_later_ones() {
    let rig = rig();
    follow(&rig, &["labowner/a", "labowner/b", "labowner/c"]);
    let order = with_run(&rig, |run| {
        run.cursors.set("labowner/a", RepoCursor { since_ms: 1, full_ms: START_MS, commits_ms: 0 });
        run.cursors.set("labowner/c", RepoCursor { since_ms: 1, full_ms: START_MS - 5000, commits_ms: 0 });
        run.in_order()
    });
    assert_eq!(order, ["labowner/b", "labowner/c", "labowner/a"], "none first, then the oldest full read; the list order breaks a tie");
    // and the run asks them in that order
    let rig = crate::testkit::rig();
    follow(&rig, &[REPO, "labowner/new"]);
    let mut cursors = Cursors::default();
    cursors.set(REPO, RepoCursor { since_ms: newest_ms(), full_ms: START_MS, commits_ms: START_MS });
    go(&rig, cursors.token()).unwrap();
    assert!(rig.fake.requests()[0].starts_with("GET /repos/labowner/new"), "the repository without a cursor first: {:?}", rig.fake.requests());
}

fn bad_account(rig: &Rig) -> crate::account::AccountConfig {
    let mut bad = (*rig.engine.account(ACCOUNT).unwrap()).clone();
    bad.id = "bad\nid".into();
    bad
}

// spec: FRG-201, FRG-209
#[test]
fn frg_201_a_batch_the_host_refuses_leaves_the_cursor_where_it_was_and_a_full_run_that_failed_has_none_so_the_next_is_full_again() {
    let rig = rig();
    follow(&rig, &[REPO]);
    go(&rig, None).unwrap();
    let old = Cursors::read(token_of(&sent(&rig)).as_deref()).get(REPO).expect("a cursor");
    rig.clock.advance(Duration::from_secs(31 * 60));
    // (an account id the protocol does not take: every `changes` of the run is refused)
    let bad = bad_account(&rig);
    let backend = backend_for(bad.kind).unwrap();
    let net: &dyn Net = &*rig.net;
    let mut run = Run { engine: &rig.engine, net, cancelled: &|| false, config: &bad, backend: backend.as_ref(), now: rig.engine.now_ms(), cursors: Cursors::default(), counts: SyncCounts::default(), total: 0, told: None };
    run.cursors.set(REPO, old);
    run.repo(REPO).unwrap();
    assert_eq!(run.cursors.get(REPO), Some(old), "an incremental batch that is refused: the cursor stays and the next run asks again");
    assert!(run.counts.failed >= 1 && run.counts.notes.iter().any(|n| n.contains("did not take the items") && n.contains(REPO)), "{:?}", run.counts);
    assert_eq!(run.total, 0, "nothing counts as taken in");
    // a full run that failed: no cursor at all, so the next run reads the repository in full again (the index may hold only a part)
    run.cursors.set(REPO, RepoCursor { full_ms: 0, ..old });
    run.repo(REPO).unwrap();
    assert_eq!(run.cursors.get(REPO), None, "the next run is a full one");
}

// spec: FRG-201, FRG-209
#[test]
fn frg_201_an_item_the_protocol_refuses_on_its_own_is_left_out_and_counted_and_the_others_go_with_the_reset() {
    let rig = rig();
    follow(&rig, &[REPO]);
    let mut fat = item_of(ForgeKind::Github, &raw(2)).unwrap();
    fat.envelope.snippet = "s".repeat(shale_source_protocol::validate::MAX_SNIPPET + 1);
    let items = vec![item_of(ForgeKind::Github, &raw(1)).unwrap(), fat, item_of(ForgeKind::Github, &raw(3)).unwrap()];
    let (sent_all, counts) = with_run(&rig, |run| (run.send(REPO, true, items), run.counts.clone()));
    assert!(sent_all, "the rest was sent");
    let all = sent(&rig);
    assert_eq!(all.len(), 1);
    assert!(all[0].reset && ids(&all[0]) == ["issue/1", "issue/3"], "{:?}", ids(&all[0]));
    assert_eq!(counts.failed, 1);
    assert!(counts.notes[0].starts_with(&format!("1 items of {REPO} are not taken by the protocol")), "{:?}", counts.notes);
}

// spec: FRG-201, FRG-209
#[test]
fn frg_201_the_token_is_sent_after_every_repository_and_not_twice_when_nothing_changed_after_it() {
    let rig = rig();
    follow(&rig, &[REPO, "labowner/gone", "labowner/next"]);
    go(&rig, None).unwrap();
    let all = sent(&rig);
    // the first repository, its token at once, and nothing more: the two others have no answer and the end of the run has the same token
    assert_eq!(all.iter().map(|c| c.collection.as_str()).collect::<Vec<_>>(), [REPO, ALL]);
    assert_eq!(Cursors::read(all[1].new_token.as_deref()).names(), [REPO]);
    // a helper that ends after the first repository of two (`all` alone: the token at the end of a run is not sent) has told what it did: the first repository asks seven
    // times whether the run is cancelled
    let rig = crate::testkit::rig();
    follow(&rig, &[REPO, "labowner/second"]);
    let asked = AtomicUsize::new(0);
    let cancelled = || asked.fetch_add(1, Ordering::SeqCst) >= 7;
    let config = rig.engine.account(ACCOUNT).unwrap();
    let backend = backend_for(config.kind).unwrap();
    let net: &dyn Net = &*rig.net;
    let mut cut = Run { engine: &rig.engine, net, cancelled: &cancelled, config: &config, backend: backend.as_ref(), now: START_MS, cursors: Cursors::default(), counts: SyncCounts::default(), total: 0, told: None };
    assert!(cut.all().unwrap_err().to_string().contains("cancelled"));
    let tokens: Vec<Option<String>> = sent(&rig).iter().filter(|c| c.collection == ALL).map(|c| c.new_token.clone()).collect();
    assert_eq!(tokens.len(), 1, "one token for the repository that was done, sent before the run went on");
    assert_eq!(Cursors::read(tokens[0].as_deref()).names(), [REPO]);
}

/// A pretend host that answers from another one and keeps the `changes` the run sent.
struct Capture {
    inner: Arc<dyn Net>,
    sent: std::sync::Mutex<Vec<Changes>>,
}

impl Net for Capture {
    fn http(&self, request: &shale_source_protocol::HttpRequest) -> Result<shale_source_protocol::HttpResponse, shale_source_protocol::framing::RpcError> {
        self.inner.http(request)
    }

    fn notify(&self, method: &str, params: Value) {
        if method == methods::CHANGES {
            self.sent.lock().unwrap().push(serde_json::from_value(params).expect("a changes notification"));
        }
    }

    fn wait(&self, _duration: Duration) {}
}

/// One full run of the index of `repo` on an account of another kind of forge: what it sent and counted, and the requests it made.
fn sync_on(mut config: crate::account::AccountConfig, repo: &str, inner: Arc<dyn Net>) -> (Vec<Changes>, SyncCounts) {
    let clock = crate::clock::ManualClock::new(START_MS);
    let engine = Engine::new(crate::engine::Config { clock: Arc::new(clock), exec: crate::exec::Exec::manual(), limits: crate::cache::Limits::default() });
    config.repos = vec![repo.to_string()];
    let id = config.id.clone();
    engine.set_account(config);
    let net = Capture { inner, sent: std::sync::Mutex::new(vec![]) };
    let params = SyncParams { account: id, collection: ALL.into(), ..SyncParams::default() };
    let counts = run(&engine, &net, &params, &|| false).expect("a run").counts.expect("counts");
    (net.sent.into_inner().unwrap(), counts)
}

/// What every kind of forge gives the index alike: one batch with a reset for the repository, then the token; the repository, issues, pull requests and commits as items of the
/// shape the window reads, the issues and pull requests newest first, and the labels as tags.
fn assert_shape(sent: &[Changes], counts: &SyncCounts, account: &str, repo: &str) -> Vec<Item> {
    assert_eq!(counts.failed, 0, "{:?}", counts.notes);
    assert_eq!(sent.iter().map(|c| c.collection.as_str()).collect::<Vec<_>>(), [repo, ALL]);
    assert!(sent[0].reset && sent[0].account == account && sent[1].new_token.is_some());
    let items = sent[0].upserts.clone();
    assert_eq!(counts.new as usize, items.len());
    assert!(items.iter().all(|i| i.collection == repo && i.family == Family::Generic && matches!(i.payload, Some(Payload::Other(_)))));
    assert!(items.iter().any(|i| i.id == "repo") && items.iter().any(|i| i.id.starts_with("issue/")) && items.iter().any(|i| i.id.starts_with("pull/")) && items.iter().any(|i| i.id.starts_with("commit/")));
    let rows: Vec<Option<i64>> = items.iter().filter(|i| i.id.starts_with("issue/") || i.id.starts_with("pull/")).map(|i| i.envelope.times.updated).collect();
    assert!(rows.iter().all(Option::is_some) && rows.windows(2).all(|w| w[0] >= w[1]), "newest first over issues and pull requests together: {rows:?}");
    assert!(items.iter().any(|i| i.id.starts_with("issue/") && !i.envelope.tags.is_empty()), "the labels are the tags");
    items
}

// spec: FRG-201
#[test]
fn frg_201_a_run_on_forgejo_and_gitea_asks_fifty_a_page_newest_first_and_the_ci_of_head_and_indexes_what_the_gitea_backend_reads() {
    use crate::fake_gitea::{FakeGiteaNet, Flavour, SITE};
    for flavour in [Flavour::Forgejo17, Flavour::Forgejo15, Flavour::Gitea127] {
        let fake = FakeGiteaNet::new(flavour);
        let kind = if flavour == Flavour::Gitea127 { "gitea" } else { "forgejo" };
        let config = crate::account::AccountConfig::from_record("gt", &crate::testkit::record(SITE, kind)).unwrap();
        let (sent, counts) = sync_on(config, REPO, fake.clone());
        let items = assert_shape(&sent, &counts, "gt", REPO);
        let asked = fake.requests();
        let lists: Vec<&String> = asked.iter().filter(|r| r.contains("/issues?") || r.contains("/pulls?") || r.contains("/commits?")).collect();
        assert!(!lists.is_empty() && lists.iter().all(|r| r.contains("limit=50") && !r.contains("limit=100")), "{flavour:?}: {lists:?}");
        assert!(asked.iter().any(|r| r.contains("sort=recentupdate")), "{flavour:?}: {asked:?}");
        assert!(asked.iter().any(|r| r.contains(&format!("/commits/{}/status", crate::fake_gitea::HEAD_SHA))), "{flavour:?}: the CI state of HEAD is one request");
        let issue = items.iter().find(|i| i.id.starts_with("issue/")).unwrap();
        assert!(issue.envelope.title.starts_with(&format!("{REPO}#")), "{flavour:?}: {}", issue.envelope.title);
        let head = items.iter().find(|i| i.id == format!("commit/{}", crate::fake_gitea::HEAD_SHA)).expect("the commit of HEAD");
        assert!(head.envelope.title.starts_with(&format!("{REPO}@81c708a ")), "{}", head.envelope.title);
    }
}

// spec: FRG-201
#[test]
fn frg_201_a_run_on_gitlab_asks_a_hundred_a_page_newest_first_names_merge_requests_with_a_bang_and_indexes_what_the_gitlab_backend_reads() {
    use crate::gitlab::fake_server::{FakeGitlab, HOST};
    let prefix = "/gitlab";
    let fake = Arc::new(FakeGitlab::new(prefix));
    let config = crate::account::AccountConfig::from_record("gl", &crate::testkit::record(&format!("{HOST}{prefix}"), "gitlab")).unwrap();
    let (sent, counts) = sync_on(config, REPO, fake.clone());
    let items = assert_shape(&sent, &counts, "gl", REPO);
    let Some(Payload::Other(repo)) = &items.iter().find(|i| i.id == crate::index::REPO_ID).unwrap().payload else { panic!("a repository payload") };
    assert_eq!(repo["url"], format!("{HOST}{prefix}/{REPO}"));
    let lists: Vec<String> = fake.requests().into_iter().filter(|r| r.contains("/issues?") || r.contains("/merge_requests?") || r.contains("/commits?")).collect();
    assert!(!lists.is_empty() && lists.iter().all(|r| r.contains("per_page=100")), "{lists:?}");
    assert!(fake.requests().iter().any(|r| r.contains("order_by=updated_at") && r.contains("sort=desc")), "newest first");
    assert!(fake.requests().iter().any(|r| r.contains("/repository/commits/") && r.contains("/statuses")), "the CI state of HEAD");
    let pulls: Vec<&Item> = items.iter().filter(|i| i.id.starts_with("pull/")).collect();
    assert!(pulls.iter().all(|i| i.envelope.title.starts_with(&format!("{REPO}!"))), "a merge request is `!`: {:?}", pulls.iter().map(|i| &i.envelope.title).collect::<Vec<_>>());
    assert!(items.iter().filter(|i| i.id.starts_with("issue/")).all(|i| i.envelope.title.starts_with(&format!("{REPO}#"))));
}
