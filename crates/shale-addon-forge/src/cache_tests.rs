// spec: FRG-103
//! The tests of the cache and of what the engine does with it: warm answers, stale-while-revalidate, conditional refreshes, the limits, the drops of own writes and the
//! separation of accounts (FRG-101 to FRG-104, FRG-107, FRG-111). They count requests and move a manual clock; nothing waits (DEV-130).

use super::*;
use crate::clock::rfc3339;
use crate::fake_server::REPO;
use crate::req::Req;
use crate::testkit::{config, issues_target, list_params, rig, ACCOUNT, START_MS};
use serde_json::{json, Value};
use shale_source_protocol::{ForgeComment, ForgeItemKind};
use std::time::Duration;

fn entry(body_bytes: usize) -> Entry {
    let comment = ForgeComment { id: "1".into(), body_markdown: "x".repeat(body_bytes), ..ForgeComment::default() };
    Entry::new(Payload::Comments(ForgeCommentsAnswer { comments: vec![comment], ..ForgeCommentsAnswer::default() }), None, 0, 1000, "k".into())
}

#[test]
fn frg_103_the_cache_is_an_lru_of_at_most_2000_entries_and_32_mb_and_an_answer_over_the_cap_is_not_kept() {
    assert_eq!((MAX_ENTRIES, MAX_BYTES), (2_000, 32 * 1024 * 1024));
    let d = Limits::default();
    assert_eq!((d.entries, d.bytes), (2_000, 32 * 1024 * 1024));
    // by entries: the one that was used least goes first, and getting an entry counts as using it
    let mut c = Cache::new(Limits { entries: 3, bytes: usize::MAX });
    for i in 0..3 {
        assert!(c.put(&format!("k{i}"), entry(10)));
    }
    assert!(c.get("k0").is_some());
    c.put("k3", entry(10));
    assert_eq!((c.contains("k0"), c.contains("k1"), c.contains("k2"), c.contains("k3"), c.len()), (true, false, true, true, 3));
    // peek does not count as use
    assert!(c.peek("k2").is_some());
    c.put("k4", entry(10));
    assert!(!c.contains("k2") && c.contains("k0"), "k2 was only peeked at");
    // by bytes: counted by the size of the stored answers
    let one = entry(1000).size;
    assert!(one > 1000 && one < 1300, "{one}");
    let mut c = Cache::new(Limits { entries: 100, bytes: 2 * one + 10 });
    c.put("a", entry(1000));
    c.put("b", entry(1000));
    assert_eq!((c.len(), c.bytes()), (2, 2 * one));
    c.put("c", entry(1000));
    assert_eq!((c.contains("a"), c.contains("b"), c.contains("c"), c.bytes()), (false, true, true, 2 * one), "the oldest went");
    // an answer bigger than the whole cache is served by the engine but not kept; an older entry of its key goes too
    assert!(!c.put("big", entry(5000)) && !c.contains("big"));
    assert!(!c.put("b", entry(5000)) && !c.contains("b"), "the old b is not served for the new one");
    assert_eq!(c.bytes(), one);
    // replacing an entry takes the old one's bytes away
    c.put("c", entry(10));
    assert!(c.bytes() < one);
    assert!(Cache::new(Limits::default()).is_empty());
}

#[test]
fn frg_104_a_drop_takes_an_item_and_what_belongs_to_it_and_not_another_item_that_starts_the_same() {
    let mut c = Cache::new(Limits::default());
    for key in
        ["gh/o/n/issue/5", "gh/o/n/issue/5/comments?p=1", "gh/o/n/issue/5/comments?p=2", "gh/o/n/issue/51", "gh/o/n/issue/51/comments?p=1", "gh/o/n/issue/?f=x&p=1&n=30", "gh/o/n/pull/", "gh2/o/n/issue/5", "gh/o/n/commit/abc/statuses"]
    {
        c.put(key, entry(5));
    }
    assert_eq!(c.drop_item("gh/o/n/issue/5"), 3);
    assert!(c.contains("gh/o/n/issue/51") && c.contains("gh/o/n/issue/51/comments?p=1") && c.contains("gh2/o/n/issue/5"));
    assert_eq!(c.drop_prefix("gh/o/n/issue/"), 3, "the list and every item of it");
    assert!(c.contains("gh/o/n/pull/") && c.contains("gh/o/n/commit/abc/statuses"));
    // an account's id does not hold another's: gh is not gh2
    assert_eq!(c.drop_account("gh"), 2);
    assert!(c.contains("gh2/o/n/issue/5") && c.len() == 1);
}

#[test]
fn frg_101_a_warm_cache_answers_at_once_with_no_request_while_the_entry_is_fresh() {
    let r = rig();
    let first = r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert_eq!((r.fake.count(), first.stale, first.fetched_at.as_str()), (1, false, rfc3339(START_MS).as_str()));
    assert_eq!(first.items.len(), 25, "the pull requests GitHub lists among the issues are left out");
    // a minute less a second later: the same answer, no request
    r.clock.advance(Duration::from_secs(59));
    let again = r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert_eq!((r.fake.count(), again.stale, again.items == first.items, again.fetched_at == first.fetched_at), (1, false, true, true));
    // a detail and its comments stay fresh for 5 minutes: the details came with the list page, so no request for them either
    let item = r.engine.item(&r.net, crate::testkit::item_params(ForgeItemKind::Issue, "150")).unwrap();
    assert_eq!((item.detail.item.id.as_str(), r.fake.count()), ("150", 1));
    r.clock.advance(Duration::from_secs(200));
    r.engine.item(&r.net, crate::testkit::item_params(ForgeItemKind::Issue, "150")).unwrap();
    assert_eq!(r.fake.count(), 1, "the detail is 259 s old: fresh for 300");
    r.clock.advance(Duration::from_secs(50));
    let stale = r.engine.item(&r.net, crate::testkit::item_params(ForgeItemKind::Issue, "150")).unwrap();
    assert!(stale.stale, "301 s old: stale, and still answered at once");
    assert_eq!(r.fake.count(), 1, "the refresh is queued, not sent in the request");
}

#[test]
fn frg_102_a_stale_entry_is_answered_at_once_and_refreshed_in_the_background_and_a_change_is_told_for_that_key_alone() {
    let r = rig();
    let page = |r: &crate::testkit::Rig| r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    page(&r);
    r.engine.exec().run_pending();
    let after_first = r.fake.count();
    assert_eq!(after_first, 2, "the page and the prefetched next one");
    // the forge changes the title of #150 and a minute passes
    let mut v: Vec<Value> = serde_json::from_str(include_str!("../tests/fixtures/github/issues_p1.json")).unwrap();
    v[5]["title"] = json!("Renamed in the forge");
    assert_eq!(v[5]["number"], 150);
    r.fake.server(|s| s.overrides.insert(issues_target(1), serde_json::to_string(&v).unwrap()));
    r.clock.advance(Duration::from_secs(61));
    let stale = page(&r);
    assert!(stale.stale, "older than its time to live");
    assert!(stale.items.iter().all(|i| i.title != "Renamed in the forge"), "the old data, at once");
    assert_eq!(r.fake.count(), after_first, "no request in the request");
    assert!(r.fake.notices().is_empty());
    // the background refresh: page 1 changed, page 2 did not (a 304)
    r.engine.exec().run_pending();
    let notices = r.fake.notices();
    assert_eq!(notices, [("forge/changed".to_string(), json!({"account": ACCOUNT, "keys": [format!("{ACCOUNT}/{REPO}/issue/")]}))], "one notice, for the list's key, and none for the page that did not change");
    let fresh = page(&r);
    assert!(!fresh.stale && fresh.items.iter().any(|i| i.title == "Renamed in the forge"));
    // the refreshed page's details are fresh too
    let detail = r.engine.item(&r.net, crate::testkit::item_params(ForgeItemKind::Issue, "150")).unwrap();
    assert_eq!(detail.detail.item.title, "Renamed in the forge");
}

#[test]
fn frg_107_a_refresh_sends_the_etag_and_a_304_keeps_the_entry_and_renews_its_age() {
    let r = rig();
    let p = list_params(ForgeItemKind::Issue, 1);
    r.engine.list(&r.net, p.clone()).unwrap();
    r.engine.exec().run_pending();
    r.clock.advance(Duration::from_secs(61));
    assert!(r.engine.list(&r.net, p.clone()).unwrap().stale);
    r.engine.exec().run_pending();
    let seen = r.fake.server(|s| s.headers_seen.clone());
    let requests = r.fake.requests();
    let conditional: Vec<&String> = requests.iter().zip(&seen).filter(|(_, h)| h.iter().any(|(n, _)| n.eq_ignore_ascii_case("if-none-match"))).map(|(r, _)| r).collect();
    assert_eq!(conditional.len(), 2, "both pages were asked with their ETags: {requests:?}");
    assert!(r.fake.notices().is_empty(), "nothing changed, nobody is told");
    let again = r.engine.list(&r.net, p).unwrap();
    assert!(!again.stale, "the 304 renewed the age");
    assert_eq!(again.fetched_at, rfc3339(START_MS + 61_000));
}

#[test]
fn frg_107_a_failed_refresh_keeps_the_stale_entry_and_asks_again_only_after_a_while() {
    let r = rig();
    let p = list_params(ForgeItemKind::Issue, 1);
    r.engine.list(&r.net, p.clone()).unwrap();
    r.engine.exec().run_pending();
    r.clock.advance(Duration::from_secs(61));
    r.fake.server(|s| s.fail_503 = 100);
    assert!(r.engine.list(&r.net, p.clone()).unwrap().stale);
    r.engine.exec().run_pending();
    let after = r.fake.count();
    let waits = r.fake.waits().len();
    assert!(waits > 0 && after > 2);
    // the entry stays, as stale as before, and is not refreshed at every request for the next 15 seconds
    assert!(!r.engine.list(&r.net, p.clone()).unwrap().stale, "deferred: fresh for another 15 s");
    r.clock.advance(Duration::from_secs(16));
    assert!(r.engine.list(&r.net, p).unwrap().stale);
}

#[test]
fn frg_111_the_same_repository_on_two_accounts_has_two_cache_keys_and_a_refresh_of_one_never_changes_the_other() {
    let r = rig();
    r.engine.set_account(config("gh2"));
    let mine = list_params(ForgeItemKind::Issue, 1);
    let theirs = shale_source_protocol::ForgeListParams { account: "gh2".into(), ..mine.clone() };
    assert_ne!(Req::List(mine.clone()).key(), Req::List(theirs.clone()).key());
    assert!(Req::List(mine.clone()).key().starts_with("gh/") && Req::List(theirs.clone()).key().starts_with("gh2/"));
    r.engine.list(&r.net, mine.clone()).unwrap();
    r.engine.list(&r.net, theirs.clone()).unwrap();
    assert_eq!(r.fake.count(), 2, "no entry is shared: each account asked for itself");
    r.engine.exec().run_pending();
    // the forge changes; only the first account is served and refreshed
    let mut v: Vec<Value> = serde_json::from_str(include_str!("../tests/fixtures/github/issues_p1.json")).unwrap();
    v[5]["title"] = json!("Only gh sees this");
    r.fake.server(|s| s.overrides.insert(issues_target(1), serde_json::to_string(&v).unwrap()));
    r.clock.advance(Duration::from_secs(61));
    assert!(r.engine.list(&r.net, mine.clone()).unwrap().stale);
    r.fake.server(|s| s.overrides.insert(issues_target(1), serde_json::to_string(&v).unwrap()));
    r.engine.exec().run_pending();
    let notices = r.fake.notices();
    assert!(notices.iter().all(|(_, p)| p["account"] == "gh"), "{notices:?}");
    assert!(!notices.is_empty());
    let other = r.engine.list(&r.net, theirs.clone()).unwrap();
    assert!(other.items.iter().all(|i| i.title != "Only gh sees this" && i.account == "gh2"), "the other account's entry is its own");
    // removing an account takes its entries and no other's (FRG-010)
    r.engine.forget_account("gh");
    assert!(!r.engine.cached(&Req::List(mine).key()) && r.engine.cached(&Req::List(theirs).key()));
}
