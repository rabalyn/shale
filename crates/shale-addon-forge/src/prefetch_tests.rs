// spec: FRG-105
//! The tests of the prefetch (FRG-105, FRG-106): what is fetched ahead, the rule of what is on screen, and the scripted browsing session of the research counted in requests
//! (the numbers of the real forge are in ADR-0081; here the fixtures' pages stand for the pages).

use super::*;
use crate::testkit::{item_params, list_params, rig, ACCOUNT};
use serde_json::Value;
use shale_source_protocol::{ForgeCommentsParams, ForgeItem, ForgeItemState};
use std::time::Duration;

fn row(kind: ForgeItemKind, id: &str, comments: u32) -> ForgeItem {
    ForgeItem {
        account: "gh".into(),
        repo: "o/n".into(),
        kind,
        id: id.into(),
        title: "t".into(),
        state: ForgeItemState::Open,
        labels: vec![],
        author: None,
        assignees: vec![],
        updated: String::new(),
        comment_count: comments,
        ci: Default::default(),
        url: String::new(),
        draft: false,
        head: None,
        base: None,
        head_sha: None,
    }
}

fn params(kind: ForgeItemKind) -> ForgeListParams {
    ForgeListParams { account: "gh".into(), repo: "o/n".into(), kind, filter: Default::default(), page: 2, per_page: 30 }
}

#[test]
fn frg_105_the_plan_is_the_next_page_and_the_comments_of_every_item_that_has_comments_not_only_the_first_eight() {
    let items: Vec<ForgeItem> = (1..=20).map(|n| row(ForgeItemKind::Issue, &n.to_string(), n % 2)).collect();
    let answer = ForgeListAnswer { items, next_page: Some(3), ..ForgeListAnswer::default() };
    let plan = plan(&params(ForgeItemKind::Issue), &answer);
    assert_eq!(plan.len(), 1 + 10, "the next page and the ten items with comments, the ones past the eighth too");
    assert_eq!(plan[0], Req::List(ForgeListParams { page: 3, ..params(ForgeItemKind::Issue) }));
    assert_eq!(plan[1], Req::Comments(ForgeCommentsParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Issue, id: "1".into(), page: 1 }));
    assert!(plan[1..].iter().all(|r| matches!(r, Req::Comments(c) if c.page == 1)));
    // the last page has no next page; a commit and a run have no comments to fetch ahead; an item without comments has none
    let last = ForgeListAnswer { items: vec![row(ForgeItemKind::Commit, "abc", 4), row(ForgeItemKind::Run, "9", 4), row(ForgeItemKind::Issue, "5", 0)], next_page: None, ..ForgeListAnswer::default() };
    assert!(super::plan(&params(ForgeItemKind::Commit), &last).is_empty());
    assert!(super::plan(&params(ForgeItemKind::Issue), &ForgeListAnswer::default()).is_empty());
}

#[test]
fn frg_106_what_is_on_screen_is_a_visible_key_or_below_it_and_never_another_item_that_starts_the_same() {
    let list = vec!["gh/o/n/issue/".to_string(), "gh/o/n/pull/7".to_string()];
    for key in ["gh/o/n/issue/", "gh/o/n/issue/?f=Open&p=2&n=30", "gh/o/n/issue/5", "gh/o/n/issue/5/comments?p=1", "gh/o/n/pull/7", "gh/o/n/pull/7/comments?p=1", "gh/o/n/pull/7/statuses"] {
        assert!(visible(&list, key), "{key}");
    }
    for key in ["gh/o/n/pull/", "gh/o/n/pull/71", "gh/o/n/pull/71/comments?p=1", "gh/o/n/commit/abc", "gh2/o/n/issue/", "gh/o/n/run/"] {
        assert!(!visible(&list, key), "{key}");
    }
    assert!(!visible(&[], "gh/o/n/issue/"), "nothing is visible while the host shows no forge view");
}

/// The comments of the pages of the issues of the fixtures that have comments: what the prefetch must fetch, counted from the data.
fn commented(page: &str) -> usize {
    let v: Vec<Value> = serde_json::from_str(page).unwrap();
    v.iter().filter(|i| i.get("pull_request").is_none() && i["comments"].as_u64().unwrap_or(0) > 0).count()
}

#[test]
fn frg_105_a_scripted_browsing_session_is_served_from_the_cache_after_the_first_pages_and_the_requests_are_counted() {
    let r = rig();
    let pages = [include_str!("../tests/fixtures/github/issues_p1.json"), include_str!("../tests/fixtures/github/issues_p2.json"), include_str!("../tests/fixtures/github/issues_p3.json")];
    let commented_on = [commented(pages[0]), commented(pages[1]), commented(pages[2])];
    assert_eq!(commented_on, [0, 18, 3], "the data the session runs on");
    // each step: the foreground requests it made (what the person waits for), and the think time in which the prefetch runs
    let mut waited = Vec::new();
    let mut step = |what: &str, run: &dyn Fn()| {
        let before = r.fake.count();
        run();
        waited.push((what.to_string(), r.fake.count() - before));
        r.clock.advance(Duration::from_secs(1));
        r.engine.exec().run_pending();
    };
    let issues = |page: u32| {
        let r = &r;
        move || {
            r.engine.list(&r.net, list_params(ForgeItemKind::Issue, page)).unwrap();
        }
    };
    let open = |id: &'static str| {
        let r = &r;
        move || {
            r.engine.item(&r.net, item_params(ForgeItemKind::Issue, id)).unwrap();
        }
    };
    step("list p1", &issues(1));
    step("next page p2", &issues(2));
    step("next page p3", &issues(3));
    step("open #33 (3 comments, p2)", &open("33"));
    step("open #30 (2 comments, p2)", &open("30"));
    step("back to the list p2", &issues(2));
    step("open #20 (35 comments, p2)", &open("20"));
    step("open #3 (hostile, 3 comments, p3)", &open("3"));
    step("open pull request #155 (cold)", &|| {
        r.engine.item(&r.net, item_params(ForgeItemKind::Pull, "155")).unwrap();
    });
    step("open the newest commit (cold)", &|| {
        r.engine.item(&r.net, item_params(ForgeItemKind::Commit, crate::fake_server::HEAD_SHA)).unwrap();
    });
    step("the second page of the comments of #20", &|| {
        let asked = ForgeCommentsParams { account: ACCOUNT.into(), repo: crate::fake_server::REPO.into(), kind: ForgeItemKind::Issue, id: "20".into(), page: 2 };
        r.engine.comments(&r.net, asked).unwrap();
    });
    let missed: Vec<(&str, usize)> = waited.iter().filter(|(_, n)| *n > 0).map(|(w, n)| (w.as_str(), *n)).collect();
    assert_eq!(waited.len(), 11);
    assert_eq!(
        missed,
        [("list p1", 1), ("open pull request #155 (cold)", 2), ("open the newest commit (cold)", 1), ("the second page of the comments of #20", 1)],
        "7 of 11 steps wait for no request: only the first page, what was never on a page and the second page of a long thread"
    );
    // the requests of the whole session: 5 of the person's, and the prefetch: pages 2 and 3, and the comments of every commented issue of the pages served
    let prefetched = 2 + commented_on[1] + commented_on[2];
    assert_eq!(r.fake.count(), 5 + prefetched, "{:?}", r.fake.requests());
    assert_eq!(r.fake.count(), 5 + 2 + 18 + 3);
    assert_eq!(r.fake.requests().iter().filter(|q| q.contains("/comments?")).count(), 18 + 3 + 1 + 1, "the comments of #155 and of #20's second page are the person's");
    assert!(r.fake.server(|s| s.requests.iter().all(|q| q.starts_with("GET "))));
}

#[test]
fn frg_106_a_prefetch_for_keys_that_are_not_on_screen_any_more_is_not_started_and_nothing_is_prefetched_while_no_view_is_visible() {
    let r = rig();
    let list_key = "gh/labowner/forge-lab/issue/".to_string();
    // the person is on the list, the host says so; a page is served and the next page and the comments are queued
    r.engine.set_view(vec![list_key.clone()]);
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 2)).unwrap();
    let queued = r.engine.exec().pending();
    assert_eq!(queued, 1 + 18, "page 3 and the comments of the 18 commented issues of page 2");
    // the person opens an item: the list is not on screen any more, only the item is
    let dropped = r.engine.set_view(vec!["gh/labowner/forge-lab/issue/33".to_string()]);
    assert_eq!(dropped, queued - 1, "everything queued is dropped but the comments of #33");
    assert_eq!(r.engine.exec().run_pending(), 1);
    assert_eq!(r.fake.requests().iter().filter(|q| q.contains("/comments?")).count(), 1);
    assert!(r.fake.requests().iter().any(|q| q.contains("/issues/33/comments")));
    // the person leaves the forge views: nothing is visible, the queued jobs go and none runs
    // page 2 was served above and is fresh: no prefetch is queued for what is cached, so it has to be stale again for page 1 to queue it (a list's time to live has run out)
    r.clock.advance(Duration::from_millis(crate::req::LIST_TTL_MS + 1));
    r.engine.set_view(vec![list_key]);
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert_eq!(r.engine.exec().pending(), 1, "the next page of page 1");
    let before = r.fake.count();
    assert_eq!(r.engine.set_view(vec![]), 1);
    assert_eq!((r.engine.exec().pending(), r.engine.exec().run_pending(), r.fake.count()), (0, 0, before), "nothing is prefetched while no forge view is visible");
    // the view comes back with a request: it is on screen again and its prefetch runs
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert_eq!(r.engine.exec().run_pending(), 1);
    assert_eq!(r.fake.count(), before + 1);
}
