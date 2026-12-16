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

// spec: FRG-201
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
    let token = token_of(&sent(&rig));
    let (batches, requests) = (sent(&rig).len(), rig.fake.count());
    follow(&rig, &[]);
    go(&rig, token).unwrap();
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

// spec: FRG-201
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

// spec: FRG-201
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

// spec: FRG-201, FRG-011
#[test]
fn frg_201_a_quota_that_is_nearly_used_up_stops_the_run_and_not_the_views() {
    let rig = rig();
    follow(&rig, &[REPO]);
    rig.fake.server(|s| s.quota = Some((10, 0)));
    let e = go(&rig, None).unwrap_err();
    assert!(e.to_string().contains("quota"), "{e}");
    assert_eq!(rig.fake.count(), 1, "one request told the quota, the next was not made");
    assert_eq!(sent(&rig).len(), 1, "the token alone");
    // a view still asks: the client blocks an account only when the quota is used up
    let page = rig.engine.list(&rig.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert!(!page.items.is_empty());
}

// spec: FRG-201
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
    assert!(!waits.is_empty() && waits.len() % YIELD_TRIES == 0, "{} waits", waits.len());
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
    let mut run = Run { engine: &rig.engine, net, cancelled: &|| false, config: &config, backend: backend.as_ref(), now: START_MS, cursors: Cursors::default(), counts: SyncCounts::default(), total: 0 };
    f(&mut run)
}

// spec: FRG-201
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
fn frg_201_a_run_stops_at_20000_items_and_says_that_the_other_repositories_follow() {
    let rig = rig();
    follow(&rig, &[REPO]);
    let (ended, notes) = with_run(&rig, |run| {
        run.total = MAX_PER_RUN;
        (run.all(), run.counts.notes.clone())
    });
    assert!(ended.is_ok() && rig.fake.count() == 0);
    assert!(notes[0].contains("20000"), "{notes:?}");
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
