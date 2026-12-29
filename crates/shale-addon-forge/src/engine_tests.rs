// spec: FRG-100
//! The tests of the engine: the answers of the reads as the protocol shapes them, what it does with an account it knows nothing of, and the drops after a write (FRG-100,
//! FRG-104, FRG-010). Each answer is checked with the protocol's own `validate`, as the host does.

use super::*;
use crate::fake_server::{HEAD_SHA, REPO};
use crate::testkit::{config, item_params, list_params, rig, Rig, ACCOUNT};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ForgeCiState, ForgeItemState, ForgeListFilter, ForgeStateFilter};

#[test]
fn frg_100_an_issue_with_comments_is_the_detail_of_its_page_and_one_request_for_the_first_page_of_comments() {
    let r = rig();
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 2)).unwrap();
    let before = r.fake.count();
    let item = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "33")).unwrap();
    item.validate().unwrap();
    assert_eq!((item.detail.item.id.as_str(), item.detail.item.kind, item.comments.len(), item.comments_next_page), ("33", ForgeItemKind::Issue, 3, None));
    assert_eq!(r.fake.count(), before + 1, "the body came with the list, the comments are the one request");
    assert!(r.fake.requests().last().unwrap().contains("/issues/33/comments?per_page=30&page=1"));
    // a thread of 35 comments: the first page of 30 and the number of the next
    let long = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "20")).unwrap();
    long.validate().unwrap();
    assert_eq!((long.comments.len(), long.comments_next_page), (30, Some(2)));
    // an issue the list says has no comments is not asked for them
    let quiet = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "34")).unwrap();
    assert!(quiet.comments.is_empty() && quiet.detail.item.comment_count == 0);
    assert!(!r.fake.requests().iter().any(|q| q.contains("/issues/34/comments")));
}

#[test]
fn frg_100_an_item_that_was_on_no_page_is_asked_for_by_itself_and_a_pull_request_always_asks_for_its_comments() {
    let r = rig();
    let pull = r.engine.item(&r.net, item_params(ForgeItemKind::Pull, "155")).unwrap();
    pull.validate().unwrap();
    assert_eq!((pull.detail.item.kind, pull.detail.item.head.as_deref(), pull.detail.item.base.as_deref(), pull.detail.item.state), (ForgeItemKind::Pull, Some("feature-5"), Some("main"), ForgeItemState::Open));
    assert_eq!(r.fake.requests(), ["GET /repos/labowner/forge-lab/pulls/155", "GET /repos/labowner/forge-lab/issues/155/comments?per_page=30&page=1"]);
    let commit = r.engine.item(&r.net, item_params(ForgeItemKind::Commit, HEAD_SHA)).unwrap();
    commit.validate().unwrap();
    let info = commit.detail.commit.as_ref().unwrap();
    assert_eq!((commit.detail.item.title.as_str(), commit.detail.body_markdown.as_str()), ("Change 60: adjust src.txt for measurement", "Body of commit 60. Refs #61"));
    assert_eq!((info.additions, info.deletions, info.files_changed), (1, 0, Some(1)));
    assert!(info.message.starts_with("Change 60") && commit.comments.is_empty());
    // a missing item is said in the forge's words, a malformed id is refused without a request
    let before = r.fake.count();
    let gone = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "9999")).unwrap_err();
    assert_eq!(gone, ForgeError::NotFound("Not Found".into()));
    let bad = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "12/../x")).unwrap_err();
    assert!(matches!(bad, ForgeError::Setup(_)), "{bad}");
    assert_eq!(r.fake.count(), before + 1, "only the missing one went out");
    let run = r.engine.item(&r.net, item_params(ForgeItemKind::Run, "1")).unwrap_err();
    assert!(matches!(run, ForgeError::NotBuilt(_)), "{run}");
}

#[test]
fn frg_100_commits_runs_statuses_repos_and_searches_answer_with_checked_typed_data() {
    let r = rig();
    let commits = r.engine.list(&r.net, list_params(ForgeItemKind::Commit, 1)).unwrap();
    commits.validate().unwrap();
    assert_eq!((commits.items.len(), commits.next_page, commits.items[0].id.as_str()), (30, Some(2), HEAD_SHA), "a page of commits with the next page from the Link header");
    let runs = r.engine.runs(&r.net, shale_source_protocol::ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: None, page: 1 }).unwrap();
    runs.validate().unwrap();
    assert_eq!((runs.runs.len(), runs.runs[0].status, runs.runs[0].branch.as_str(), runs.next_page), (6, ForgeCiState::Success, "feature-5", None));
    let as_list = r.engine.list(&r.net, list_params(ForgeItemKind::Run, 1)).unwrap();
    as_list.validate().unwrap();
    assert_eq!((as_list.items.len(), as_list.items[0].kind, as_list.items[0].ci), (6, ForgeItemKind::Run, ForgeCiState::Success));
    let statuses = r.engine.statuses(&r.net, shale_source_protocol::ForgeStatusesParams { account: ACCOUNT.into(), repo: REPO.into(), sha: HEAD_SHA.into(), page: 0 }).unwrap();
    statuses.validate().unwrap();
    let names: Vec<&str> = statuses.statuses.iter().map(|s| s.context.as_str()).collect();
    assert_eq!((names, statuses.state), (vec!["lab/build", "lab/lint", "check"], ForgeCiState::Pending), "a pending status keeps the commit pending");
    let repos = r.engine.repos(&r.net, shale_source_protocol::ForgeReposParams { account: ACCOUNT.into(), page: 1, names: Vec::new() }).unwrap();
    repos.validate().unwrap();
    assert_eq!((repos.repos.len(), repos.repos[0].full_name.as_str(), repos.repos[0].open_issues, repos.repos[0].private), (1, REPO, None, true), "GitHub's list has no honest count of issues: it is asked for in the background (FRG-132)");
    let found = r.engine.search(&r.net, shale_source_protocol::ForgeSearchParams { account: ACCOUNT.into(), query: "hostile".into(), kind: None, page: 1 }).unwrap();
    found.validate().unwrap();
    assert_eq!((found.items.len(), found.total, found.items[0].repo.as_str()), (4, Some(4), REPO));
    assert!(r.fake.requests().iter().any(|q| q.starts_with("GET /search/issues?q=hostile&per_page=30&page=1")));
}

// spec: FRG-291, FRG-292, EXT-419
#[test]
fn frg_292_favourites_are_asked_by_name_and_one_that_is_gone_is_said_to_be_missing_while_the_others_answer() {
    let r = rig();
    let mut chosen = config(ACCOUNT);
    chosen.repos = vec![REPO.to_string()];
    r.engine.set_account(chosen);
    let listed = r.engine.repos(&r.net, repos_page()).unwrap();
    assert_eq!(listed.repos.len(), 1);
    assert_eq!(r.fake.requests(), ["GET /user/repos?per_page=30&page=1&sort=full_name&direction=asc"], "the favourites do not limit the list: it is the forge's list of the account");
    let named = shale_source_protocol::ForgeReposParams { names: vec!["labowner/gone".into(), REPO.into()], ..repos_page() };
    let answer = r.engine.repos(&r.net, named.clone()).unwrap();
    answer.validate().unwrap();
    assert_eq!(answer.repos.iter().map(|x| x.full_name.as_str()).collect::<Vec<_>>(), [REPO]);
    assert_eq!(answer.missing.len(), 1);
    assert_eq!(answer.missing[0].name, "labowner/gone");
    assert!(!answer.missing[0].why.is_empty(), "why it is missing is said in words");
    assert_eq!(answer.next_page, None);
    assert_eq!(r.fake.requests()[1..], ["GET /repos/labowner/gone", "GET /repos/labowner/forge-lab"]);
    // the named ask has its own cache entry, not the page's
    assert!(r.engine.cached(&Req::Repos(named).key()) && Req::Repos(repos_page()).key() != Req::Repos(shale_source_protocol::ForgeReposParams { names: vec![REPO.into()], ..repos_page() }).key());
}

// spec: FRG-294
#[test]
fn frg_294_a_change_of_the_favourites_alone_keeps_what_is_cached_and_a_change_of_the_account_does_not() {
    let r = rig();
    r.engine.repos(&r.net, repos_page()).unwrap();
    let key = Req::Repos(repos_page()).key();
    let mut chosen = config(ACCOUNT);
    chosen.repos = vec![REPO.to_string()];
    r.engine.set_account(chosen.clone());
    assert!(r.engine.cached(&key), "a favourite changes no answer");
    chosen.poll_minutes += 1;
    r.engine.set_account(chosen);
    assert!(!r.engine.cached(&key), "new settings drop what the account had cached: its entries were of the old settings");
}

#[test]
fn frg_100_a_filter_that_the_list_endpoint_cannot_do_is_asked_of_the_search_with_the_repository_in_it() {
    let r = rig();
    let mut p = list_params(ForgeItemKind::Pull, 1);
    p.filter = ForgeListFilter { state: ForgeStateFilter::All, mine: true, review_requested: true, labels: vec!["bug".into()], query: "table".into(), ..ForgeListFilter::default() };
    let answer = r.engine.list(&r.net, p).unwrap();
    answer.validate().unwrap();
    let asked = r.fake.requests().pop().unwrap();
    let expected = format!("GET /search/issues?q={}", crate::client::encode("repo:labowner/forge-lab is:pr author:@me review-requested:@me label:\"bug\" table"));
    assert!(asked.starts_with(&expected), "{asked}");
    assert!(answer.items.is_empty(), "the search of the fixtures finds issues only, and a list of pull requests keeps pull requests");
}

#[test]
fn frg_100_a_request_for_an_account_the_host_did_not_describe_is_an_error_in_words_and_sends_nothing() {
    let r = rig();
    let mut p = list_params(ForgeItemKind::Issue, 1);
    p.account = "nobody".into();
    let e = r.engine.list(&r.net, p).unwrap_err();
    assert!(matches!(&e, ForgeError::Setup(m) if m.contains("\"nobody\"") && m.contains("`account`")), "{e}");
    assert_eq!(r.fake.count(), 0);
}

#[test]
fn frg_104_a_confirmed_write_drops_the_item_with_its_comments_and_the_list_of_its_kind_and_no_other() {
    let r = rig();
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 2)).unwrap();
    r.engine.list(&r.net, list_params(ForgeItemKind::Pull, 1)).unwrap();
    r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "33")).unwrap();
    r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "330")).unwrap_err();
    let key = |req: Req| r.engine.cached(&req.key());
    let (issues, pulls) = (Req::List(list_params(ForgeItemKind::Issue, 2)), Req::List(list_params(ForgeItemKind::Pull, 1)));
    let (detail, comments) =
        (Req::Detail(item_params(ForgeItemKind::Issue, "33")), Req::Comments(shale_source_protocol::ForgeCommentsParams { account: ACCOUNT.into(), repo: REPO.into(), kind: ForgeItemKind::Issue, id: "33".into(), page: 1 }));
    let other = Req::Detail(item_params(ForgeItemKind::Issue, "30"));
    assert!(key(issues.clone()) && key(pulls.clone()) && key(detail.clone()) && key(comments.clone()) && key(other.clone()));
    r.engine.after_write(ACCOUNT, &ForgeAction::Comment { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 33, body: "x".into() });
    assert!(!key(detail) && !key(comments) && !key(issues), "the item, its comments and the list of its kind");
    assert!(key(pulls) && key(other), "the other kind's list and another item stay");
    // a created issue drops the list of issues; a reaction only the item
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 2)).unwrap();
    r.engine.after_write(ACCOUNT, &ForgeAction::CreateIssue { repo: REPO.into(), title: "t".into(), body: String::new(), labels: vec![] });
    assert!(!key(Req::List(list_params(ForgeItemKind::Issue, 2))));
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 2)).unwrap();
    r.engine.after_write(ACCOUNT, &ForgeAction::React { repo: REPO.into(), target: shale_source_protocol::ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 30 }, content: "+1".into(), remove: false });
    assert!(key(Req::List(list_params(ForgeItemKind::Issue, 2))) && !key(Req::Detail(item_params(ForgeItemKind::Issue, "30"))));
}

fn repos_page() -> shale_source_protocol::ForgeReposParams {
    shale_source_protocol::ForgeReposParams { account: ACCOUNT.into(), page: 1, names: Vec::new() }
}

fn rig_with_favourite() -> Rig {
    let r = rig();
    let mut chosen = config(ACCOUNT);
    chosen.repos = vec![REPO.to_string()];
    r.engine.set_account(chosen);
    r
}

// spec: FRG-132, FRG-293
#[test]
fn frg_132_github_counts_come_after_the_list_by_two_requests_and_the_issues_are_the_repos_count_less_the_pull_requests() {
    let r = rig_with_favourite();
    let first = r.engine.repos(&r.net, repos_page()).unwrap();
    assert_eq!((first.repos[0].open_issues, first.repos[0].open_pulls), (None, None), "the list is answered without waiting for the counts, and a count that is not there is not 0");
    assert_eq!(r.fake.requests(), ["GET /user/repos?per_page=30&page=1&sort=full_name&direction=asc"], "nothing is asked before the job runs");
    assert_eq!(r.engine.exec().pending(), 1, "one job for the one favourite");
    // what the host is looking at changes meanwhile: the counts are for the favourites, not for a list, so the job stays
    r.engine.set_view(vec![format!("gh/{REPO}/issue/")]);
    assert_eq!(r.engine.exec().pending(), 1);
    assert_eq!(r.engine.exec().run_pending(), 1);
    assert_eq!(r.fake.requests()[1..], ["GET /repos/labowner/forge-lab/pulls?state=open&per_page=1", "GET /repos/labowner/forge-lab"]);
    assert_eq!(r.fake.notices(), [(FORGE_CHANGED.to_string(), json!({"account": ACCOUNT, "keys": [format!("{ACCOUNT}//repos")]}))], "the host is told once, for the list of repositories");
    let then = r.engine.repos(&r.net, repos_page()).unwrap();
    then.validate().unwrap();
    assert_eq!((then.repos[0].open_issues, then.repos[0].open_pulls), (Some(100), Some(5)), "the fixtures' repository says 105 and has 5 open pull requests");
    assert_eq!((r.fake.count(), r.engine.exec().pending()), (3, 0), "the second answer is the cache's: no request and no new job while the counts are fresh");
    // after their time to live the counts are asked for again, at the next request of the list
    r.clock.advance(std::time::Duration::from_secs(301));
    r.engine.repos(&r.net, repos_page()).unwrap();
    assert_eq!(r.engine.exec().pending(), 2, "the stale list is served as it is with its refresh queued, and the stale counts are asked for again");
}

// spec: FRG-132
#[test]
fn frg_132_a_repository_with_none_one_or_many_pull_requests_has_that_count_and_the_subtraction_never_goes_below_0() {
    for (open, issues) in [(0, 105), (1, 104), (137, 0)] {
        let r = rig_with_favourite();
        r.fake.server(|s| s.open_pulls = Some(open));
        r.engine.repos(&r.net, repos_page()).unwrap();
        r.engine.exec().run_pending();
        let counted = r.engine.repos(&r.net, repos_page()).unwrap();
        assert_eq!((counted.repos[0].open_pulls, counted.repos[0].open_issues), (Some(open as u32), Some(issues)), "{open} open pull requests");
        assert_eq!(r.fake.count(), 3, "the list, the pull requests asked one a page and the repository: the second answer is the cache's");
        assert_eq!(r.fake.requests()[1], "GET /repos/labowner/forge-lab/pulls?state=open&per_page=1");
    }
}

// spec: FRG-293
#[test]
fn frg_293_only_favourites_are_counted_and_a_count_that_fails_is_not_known_and_never_an_error_of_the_list() {
    // no favourite: nothing is counted, however many repositories the account lists
    let r = rig();
    let many: Vec<_> = (1..=8).map(|n| json!({"full_name": format!("labowner/r{n}"), "open_issues_count": 7})).collect();
    r.fake.server(|s| s.overrides.insert("/user/repos".into(), serde_json::Value::Array(many).to_string()));
    let list = r.engine.repos(&r.net, repos_page()).unwrap();
    assert_eq!((list.repos.len(), r.engine.exec().pending()), (8, 0), "a repository that is only looked through has no count asked");
    // two favourites among them (one spelled in another case): only those, whose counts fail here (the pretend forge knows one repository only)
    let mut chosen = config(ACCOUNT);
    chosen.repos = vec!["LabOwner/R7".to_string(), "labowner/r2".to_string()];
    r.engine.set_account(chosen);
    let list = r.engine.repos(&r.net, repos_page()).unwrap();
    list.validate().unwrap();
    assert_eq!(r.engine.exec().pending(), 2);
    assert_eq!(r.engine.exec().run_pending(), 2);
    assert!(r.fake.notices().is_empty(), "unknown stays unknown: nothing changed for the host");
    let after = r.engine.repos(&r.net, repos_page()).unwrap();
    assert!(after.repos.iter().all(|x| (x.open_issues, x.open_pulls) == (None, None)), "{after:?}");
    assert_eq!(r.engine.exec().pending(), 0, "a failed count is not asked again at once");
    r.clock.advance(std::time::Duration::from_secs(16));
    r.engine.repos(&r.net, repos_page()).unwrap();
    assert_eq!(r.engine.exec().pending(), 2, "after a while it is");
}

fn run_body(status: &str, conclusion: Option<&str>) -> String {
    serde_json::json!({"id": 77, "name": "ci", "head_branch": "main", "event": "push", "status": status, "conclusion": conclusion, "run_started_at": "2026-12-14T10:00:00Z", "updated_at": "2026-12-14T10:01:00Z"}).to_string()
}

// spec: FRG-232, FRG-231
#[test]
fn frg_232_a_run_that_is_going_on_is_asked_again_after_8_seconds_and_one_that_ended_after_a_minute() {
    let r = rig();
    let run_path = format!("/repos/{REPO}/actions/runs/77");
    // not recorded: a single run is built from the documented field names
    r.fake.server(|s| s.overrides.insert(run_path.clone(), run_body("in_progress", None)));
    let p = shale_source_protocol::ForgeRunParams { account: ACCOUNT.into(), repo: REPO.into(), id: "77".into(), page: 0 };
    let first = r.engine.run(&r.net, p.clone()).unwrap();
    first.validate().unwrap();
    assert_eq!((first.run.status, first.stale), (ForgeCiState::Running, false));
    let asked = r.fake.count();
    // 7 s later it is still fresh: no request; 2 s more and it is stale, served at once with a refresh queued
    r.clock.advance(std::time::Duration::from_secs(7));
    assert!(!r.engine.run(&r.net, p.clone()).unwrap().stale);
    assert_eq!(r.fake.count(), asked, "fresh: nothing was asked");
    r.clock.advance(std::time::Duration::from_secs(2));
    assert!(r.engine.run(&r.net, p.clone()).unwrap().stale);
    assert_eq!(r.engine.exec().pending(), 1);
    // the run ended meanwhile: the refresh stores it for a minute
    r.fake.server(|s| s.overrides.insert(run_path.clone(), run_body("completed", Some("success"))));
    assert_eq!(r.engine.exec().run_pending(), 1);
    let after_refresh = r.fake.count();
    assert!(after_refresh > asked);
    r.clock.advance(std::time::Duration::from_secs(59));
    let kept = r.engine.run(&r.net, p.clone()).unwrap();
    assert_eq!((kept.run.status, kept.stale), (ForgeCiState::Success, false));
    assert_eq!(r.fake.count(), after_refresh, "an ended run is not asked again within the minute");
    // started again on the forge: after the minute it is served stale, and the refresh finds it running
    r.fake.server(|s| s.overrides.insert(run_path.clone(), run_body("in_progress", None)));
    r.clock.advance(std::time::Duration::from_secs(2));
    assert!(r.engine.run(&r.net, p.clone()).unwrap().stale, "after the minute it is stale");
    assert_eq!(r.engine.exec().run_pending(), 1);
    assert_eq!(r.engine.run(&r.net, p).unwrap().run.status, ForgeCiState::Running);
}

// spec: FRG-232
#[test]
fn frg_232_the_runs_of_a_repository_are_fresh_for_8_seconds_while_one_is_going_on_and_for_a_minute_when_none_is() {
    let r = rig();
    let p = shale_source_protocol::ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: None, page: 1 };
    let target = format!("/repos/{REPO}/actions/runs?per_page=30&page=1");
    let list = |status: &str| serde_json::json!({"workflow_runs": [{"id": 1, "name": "ci", "head_branch": "main", "event": "push", "status": status, "conclusion": null}]}).to_string();
    r.fake.server(|s| s.overrides.insert(target.clone(), list("in_progress")));
    assert!(!r.engine.runs(&r.net, p.clone()).unwrap().stale);
    let asked = r.fake.count();
    r.clock.advance(std::time::Duration::from_secs(9));
    assert!(r.engine.runs(&r.net, p.clone()).unwrap().stale, "going on: 8 s");
    assert_eq!(r.engine.exec().pending(), 1);
    // the refresh finds every run ended (here: queued runs gone, a completed one): a minute
    r.fake.server(|s| s.overrides.insert(target.clone(), list("completed")));
    r.engine.exec().run_pending();
    assert!(r.fake.count() > asked);
    let now = r.fake.count();
    r.clock.advance(std::time::Duration::from_secs(50));
    assert!(!r.engine.runs(&r.net, p.clone()).unwrap().stale);
    assert_eq!(r.fake.count(), now);
    r.clock.advance(std::time::Duration::from_secs(11));
    assert!(r.engine.runs(&r.net, p).unwrap().stale, "ended: 60 s");
}

#[test]
fn frg_245_branch_names_and_commit_pages_are_scoped_to_the_requested_ref() {
    let r = rig();
    let path = format!("/repos/{REPO}/branches");
    r.fake.server(|s| s.overrides.insert(path, r#"[{"name":"release/v2"}]"#.into()));
    let answer = r.engine.branches(&r.net, shale_source_protocol::ForgeBranchesParams { account: ACCOUNT.into(), repo: REPO.into(), page: 2 }).unwrap();
    answer.validate().unwrap();
    assert_eq!(answer.branches, ["release/v2"]);
    assert_eq!(r.fake.requests(), [format!("GET /repos/{REPO}/branches?per_page=30&page=2")]);
    let mut list = list_params(ForgeItemKind::Commit, 2);
    r.engine.list(&r.net, list.clone()).unwrap();
    list.filter.branch = Some("release/v2".into());
    r.engine.list(&r.net, list.clone()).unwrap();
    r.engine.list(&r.net, list).unwrap();
    assert_eq!(&r.fake.requests()[1..], [format!("GET /repos/{REPO}/commits?per_page=30&page=2"), format!("GET /repos/{REPO}/commits?per_page=30&page=2&sha=release%2Fv2")]);
}
