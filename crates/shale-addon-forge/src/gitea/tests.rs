// spec: FRG-160
//! The tests of the Gitea backend (FRG-160 to FRG-165, FRG-008): the same plain types as GitHub's from Forgejo 17, Forgejo 15 (LTS) and Gitea 1.27, the paging by `Link` and
//! `X-Total-Count`, the `since` poll in place of an `ETag`, issues kept apart from pull requests, the commit state and the runs, the kind and the version from `/version`.
//! They run on the pretend Gitea family server with the recorded fixtures and a manual clock; nothing touches a real forge and nothing waits (DEV-130).

use super::*;
use crate::account::AccountConfig;
use crate::client::Client;
use crate::clock::ManualClock;
use crate::engine::{Config, Engine};
use crate::exec::Exec;
use crate::fake_gitea::{FakeGiteaNet, Flavour, HEAD_SHA, REPO, SITE};
use crate::net::Net;
use crate::testkit::{record, START_MS};
use serde_json::json;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ForgeCiState, ForgeItemState, ForgeListFilter, ForgeStateFilter};
use std::sync::Arc;
use std::time::Duration;

const ACCOUNT: &str = "gt";
const FLAVOURS: [Flavour; 3] = [Flavour::Forgejo17, Flavour::Forgejo15, Flavour::Gitea127];

fn account(kind: &str) -> AccountConfig {
    AccountConfig::from_record(ACCOUNT, &record(SITE, kind)).expect("a Gitea family account")
}

/// A client, the pretend forge and the account: what a backend call needs.
struct Bench {
    client: Client,
    fake: Arc<FakeGiteaNet>,
    account: AccountConfig,
}

fn bench(flavour: Flavour) -> Bench {
    Bench { client: Client::new(Arc::new(ManualClock::new(START_MS))), fake: FakeGiteaNet::new(flavour), account: account(if flavour == Flavour::Gitea127 { "gitea" } else { "forgejo" }) }
}

fn params(kind: ForgeItemKind, page: u32) -> ForgeListParams {
    ForgeListParams { account: ACCOUNT.into(), repo: REPO.into(), kind, filter: ForgeListFilter::default(), page, per_page: 30 }
}

fn item_params(kind: ForgeItemKind, id: &str) -> ForgeItemParams {
    ForgeItemParams { account: ACCOUNT.into(), repo: REPO.into(), kind, id: id.into() }
}

/// The request the backend sends for a page of the open issues of the fixtures' repository.
fn issues_target(page: u32) -> String {
    format!("/repos/{REPO}/issues?state=open&type=issues&sort=recentupdate&limit=30&page={page}")
}

impl Bench {
    fn cx(&self) -> Cx<'_> {
        Cx { net: &*self.fake, client: &self.client, account: &self.account }
    }

    fn list_with(&self, p: &ForgeListParams) -> (Listed, Option<String>) {
        match Gitea.list(&self.cx(), p, None).unwrap() {
            Fetch::Fresh { value, etag } => (value, etag),
            Fetch::NotModified => panic!("a 304 without an ETag"),
        }
    }

    fn list(&self, kind: ForgeItemKind, page: u32) -> Listed {
        self.list_with(&params(kind, page)).0
    }

    fn detail(&self, kind: ForgeItemKind, id: &str) -> ForgeItemDetail {
        match Gitea.detail(&self.cx(), &item_params(kind, id), None).unwrap() {
            Fetch::Fresh { value, .. } => value,
            Fetch::NotModified => panic!("a 304 without an ETag"),
        }
    }
}

/// An engine on a manual executor and a manual clock with one Gitea family account `gt`, and the pretend forge behind it.
struct Rig {
    engine: Arc<Engine>,
    fake: Arc<FakeGiteaNet>,
    net: Arc<dyn Net>,
    clock: ManualClock,
}

fn rig(flavour: Flavour) -> Rig {
    let clock = ManualClock::new(START_MS);
    let engine = Engine::new(Config { clock: Arc::new(clock.clone()), exec: Exec::manual(), limits: crate::cache::Limits::default() });
    engine.set_account(account("forgejo"));
    let fake = FakeGiteaNet::new(flavour);
    let net: Arc<dyn Net> = fake.clone();
    Rig { engine, fake, net, clock }
}

#[test]
fn frg_160_the_open_issues_of_forgejo_and_gitea_are_the_same_plain_rows_with_their_bodies() {
    let mut seen = Vec::new();
    for flavour in FLAVOURS {
        let b = bench(flavour);
        let page = b.list(ForgeItemKind::Issue, 1);
        page.answer.validate().unwrap();
        assert_eq!(page.answer.items.len(), 30, "{flavour:?}");
        let ids: Vec<&str> = page.answer.items.iter().take(3).map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["149", "148", "146"], "{flavour:?}");
        let first = &page.answer.items[0];
        assert_eq!((first.kind, first.state, first.title.as_str(), first.comment_count), (ForgeItemKind::Issue, ForgeItemState::Open, "Issue 149: Sidebar vault commit comment pane", 0), "{flavour:?}");
        assert_eq!(first.author.as_ref().map(|a| a.login.as_str()), Some("labowner"));
        assert!(first.url.starts_with("https://forge.example/labowner/forge-lab/issues/") && first.head.is_none() && !first.draft && first.ci == ForgeCiState::None, "{first:?}");
        assert_eq!(page.details.len(), 30, "every item's body came with the page");
        page.details[0].check().unwrap();
        assert_eq!(b.fake.requests(), [format!("GET {}", issues_target(1))], "{flavour:?}");
        seen.push(page.answer.items.iter().map(|i| (i.id.clone(), i.title.clone(), i.state, i.labels.clone())).collect::<Vec<_>>());
    }
    assert_eq!(seen[0], seen[1], "Forgejo 17 and Forgejo 15 read the same");
    assert_eq!(seen[0], seen[2], "and Gitea reads the same as Forgejo (the lab seeds the same data)");
    // an issue with labels, a milestone-free body and 35 comments in the one answer Gitea gives
    let b = bench(Flavour::Gitea127);
    let detail = b.detail(ForgeItemKind::Issue, "20");
    detail.check().unwrap();
    assert_eq!(detail.item.labels.iter().map(|l| (l.name.as_str(), l.colour.as_str())).collect::<Vec<_>>(), [("feature", "a2eeef"), ("perf", "fbca04")]);
    assert_eq!(detail.item.comment_count, 35);
    assert_eq!(b.fake.requests(), [format!("GET /repos/{REPO}/issues/20")]);
}

#[test]
fn frg_160_repositories_come_from_the_users_repositories_and_the_favourites_are_asked_by_name() {
    let b = bench(Flavour::Forgejo17);
    let Fetch::Fresh { value, .. } = Gitea.repos(&b.cx(), &ForgeReposParams { account: ACCOUNT.into(), page: 1, names: Vec::new() }, None).unwrap() else { panic!("fresh") };
    value.validate().unwrap();
    assert_eq!(value.repos.len(), 1);
    let repo = &value.repos[0];
    assert_eq!((repo.full_name.as_str(), repo.default_branch.as_str(), repo.private, repo.open_issues, repo.open_pulls), (REPO, "main", true, Some(100), Some(5)));
    assert_eq!(repo.url, "https://forge.example/labowner/forge-lab");
    assert_eq!(b.fake.requests(), ["GET /user/repos?limit=30&page=1&order_by=alphabetically"], "Forgejo sorts by owner and name");
    // favourites do not limit the list; asked by name, one request each, and one that is gone (a plain-text 404) is said to be missing
    let mut chosen = bench(Flavour::Gitea127);
    chosen.account.repos = vec![REPO.to_string()];
    let names = vec![REPO.to_string(), "labowner/gone".to_string()];
    let Fetch::Fresh { value, .. } = Gitea.repos(&chosen.cx(), &ForgeReposParams { account: ACCOUNT.into(), page: 1, names }, None).unwrap() else { panic!("fresh") };
    value.validate().unwrap();
    assert_eq!(value.repos.iter().map(|r| r.full_name.as_str()).collect::<Vec<_>>(), [REPO]);
    assert_eq!(value.missing.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["labowner/gone"]);
    assert_eq!(chosen.fake.requests(), [format!("GET /repos/{REPO}"), "GET /repos/labowner/gone".to_string()]);
}

// spec: FRG-291
#[test]
fn frg_291_a_forgejo_too_old_for_the_order_by_full_name_is_asked_by_name_and_gitea_takes_no_order() {
    let old = bench(Flavour::Forgejo15);
    old.fake.server(|s| s.old_repo_order = true);
    let Fetch::Fresh { value, .. } = Gitea.repos(&old.cx(), &ForgeReposParams { account: ACCOUNT.into(), page: 2, names: Vec::new() }, None).unwrap() else { panic!("fresh") };
    value.validate().unwrap();
    assert_eq!(old.fake.requests(), ["GET /user/repos?limit=30&page=2&order_by=alphabetically", "GET /user/repos?limit=30&page=2&order_by=name"]);
    let gitea = bench(Flavour::Gitea127);
    Gitea.repos(&gitea.cx(), &ForgeReposParams { account: ACCOUNT.into(), page: 1, names: Vec::new() }, None).unwrap();
    assert_eq!(gitea.fake.requests(), ["GET /user/repos?limit=30&page=1"]);
}

// spec: FRG-160, FRG-168
#[test]
fn frg_160_an_item_has_its_pull_request_or_commit_detail_and_the_comments_of_an_issue_come_in_one_answer() {
    for flavour in [Flavour::Forgejo17, Flavour::Gitea127] {
        let b = bench(flavour);
        let pull = b.detail(ForgeItemKind::Pull, "155");
        pull.check().unwrap();
        assert_eq!((pull.item.head.as_deref(), pull.item.base.as_deref(), pull.item.state, pull.merged), (Some("feature-5"), Some("main"), ForgeItemState::Open, false), "{flavour:?}");
        let commit = b.detail(ForgeItemKind::Commit, HEAD_SHA);
        commit.check().unwrap();
        let info = commit.commit.as_ref().unwrap();
        assert_eq!((info.additions, info.deletions, info.files_changed), (1, 0, Some(1)), "{flavour:?}");
        assert_eq!(commit.item.title, "Change 60: adjust src.txt for measurement");
        assert_eq!(b.fake.requests(), [format!("GET /repos/{REPO}/pulls/155"), format!("GET /repos/{REPO}/git/commits/{HEAD_SHA}?stat=true&files=true&verification=false")]);
        let c = ForgeCommentsParams { account: ACCOUNT.into(), repo: REPO.into(), kind: ForgeItemKind::Issue, id: "20".into(), page: 1 };
        let Fetch::Fresh { value, .. } = Gitea.comments(&b.cx(), &c, None).unwrap() else { panic!("fresh") };
        value.validate().unwrap();
        assert_eq!((value.comments.len(), value.next_page), (35, None), "{flavour:?}: the forge ignores `limit` and `page` here, so only a Link names a next page");
        assert!(value.comments[0].author.as_ref().is_some_and(|a| a.login == "labowner") && value.comments[0].url.starts_with("https://forge.example/"));
        // a commit has no comments on these forges, and asking sends nothing
        let before = b.fake.count();
        let none = Gitea.comments(&b.cx(), &ForgeCommentsParams { kind: ForgeItemKind::Commit, id: HEAD_SHA.into(), ..c.clone() }, None).unwrap();
        assert!(matches!(none, Fetch::Fresh { value, .. } if value.comments.is_empty()));
        assert_eq!(b.fake.count(), before);
    }
    // ids that are no numbers or shas are refused before a request
    let b = bench(Flavour::Gitea127);
    for kind in [ForgeItemKind::Issue, ForgeItemKind::Pull, ForgeItemKind::Commit] {
        assert!(Gitea.detail(&b.cx(), &item_params(kind, "1 x"), None).is_err());
    }
    assert!(matches!(Gitea.detail(&b.cx(), &item_params(ForgeItemKind::Run, "1"), None), Err(ForgeError::NotBuilt(_))));
    assert_eq!(b.fake.count(), 0);
}

#[test]
fn frg_160_the_search_reads_the_repository_of_each_item_and_a_filter_the_list_cannot_do_is_asked_of_it() {
    let b = bench(Flavour::Forgejo17);
    let found = match Gitea.search(&b.cx(), &ForgeSearchParams { account: ACCOUNT.into(), query: "side\u{0007}bar ".into(), kind: Some(ForgeItemKind::Issue), page: 1 }, None).unwrap() {
        Fetch::Fresh { value, .. } => value,
        Fetch::NotModified => panic!("fresh"),
    };
    found.answer.validate().unwrap();
    assert_eq!(b.fake.requests(), ["GET /repos/issues/search?q=sidebar&state=all&limit=30&page=1&type=issues"]);
    assert_eq!(found.answer.items.len(), 6);
    assert!(found.answer.items.iter().all(|i| i.repo == REPO && i.kind == ForgeItemKind::Issue), "the repository is the item's own");
    assert_eq!((found.answer.total, found.answer.next_page), (Some(93), Some(2)));
    // a review request cannot be asked of one repository: the search finds the pull requests, and the items of other repositories are left out
    let other = json!([
        {"number": 1, "title": "mine", "state": "open", "pull_request": {"merged_at": null, "draft": false}, "repository": {"full_name": REPO}},
        {"number": 2, "title": "somewhere else", "state": "open", "pull_request": {"merged_at": null, "draft": false}, "repository": {"full_name": "other/repo"}},
        {"number": 3, "title": "an issue", "state": "open", "pull_request": null, "repository": {"full_name": REPO}}
    ]);
    b.fake.server(|s| s.overrides.insert("/repos/issues/search".into(), other.to_string()));
    let mut p = params(ForgeItemKind::Pull, 1);
    p.filter.review_requested = true;
    let rows: Vec<(String, ForgeItemKind)> = b.list_with(&p).0.answer.items.iter().map(|i| (i.title.clone(), i.kind)).collect();
    assert_eq!(rows, [("mine".to_string(), ForgeItemKind::Pull)]);
    assert!(b.fake.requests().last().is_some_and(|r| r.contains("review_requested=true") && r.contains("type=pulls")), "{:?}", b.fake.requests());
}

#[test]
fn frg_161_a_page_asks_30_for_views_and_at_most_50_and_the_next_page_comes_from_link_or_the_total() {
    let b = bench(Flavour::Forgejo17);
    let first = b.list(ForgeItemKind::Issue, 1);
    assert_eq!((first.answer.next_page, first.answer.total), (Some(2), Some(40)), "from the Link header");
    let second = b.list(ForgeItemKind::Issue, 2);
    assert_eq!((second.answer.items.len(), second.answer.next_page), (10, None), "the last page has no Link and the page is the last of the total");
    assert_eq!(b.fake.requests(), [format!("GET {}", issues_target(1)), format!("GET {}", issues_target(2))]);
    // the index asks 100 and gets the cap: `limit` is 50, never more
    let mut index = params(ForgeItemKind::Issue, 1);
    index.per_page = 100;
    b.list_with(&index);
    assert!(b.fake.requests().last().is_some_and(|r| r.contains("&limit=50&page=1")), "{:?}", b.fake.requests());
    // commits: limit and page, the stats off, and a third page after the second (61 commits)
    let commits = b.list(ForgeItemKind::Commit, 2);
    assert_eq!((commits.answer.items.len(), commits.answer.next_page, commits.answer.total), (30, Some(3), Some(61)));
    assert!(commits.details.is_empty(), "a commit list holds no stats: the detail asks for the commit");
    assert!(b.fake.requests().last().is_some_and(|r| r.ends_with(&format!("/repos/{REPO}/commits?limit=30&page=2&stat=false&verification=false&files=false"))), "{:?}", b.fake.requests());
    // a proxy that drops the Link header: the total names the next page
    b.fake.server(|s| s.strip_link = true);
    assert_eq!(b.list(ForgeItemKind::Issue, 1).answer.next_page, Some(2));
    assert_eq!(b.list(ForgeItemKind::Issue, 2).answer.next_page, None);
    // neither Link nor total: a full page has a next one, a short page is the last
    let page_one: String = crate::fake_gitea::issues_page_one(Flavour::Forgejo17);
    b.fake.server(|s| {
        s.overrides.insert(issues_target(1), page_one);
        s.overrides.insert(issues_target(2), "[]".to_string());
    });
    assert_eq!(b.list(ForgeItemKind::Issue, 1).answer.next_page, Some(2));
    assert_eq!(b.list(ForgeItemKind::Issue, 2).answer.next_page, None);
}

#[test]
fn frg_162_the_first_page_of_issues_has_a_validator_and_a_poll_with_since_costs_one_request() {
    for flavour in [Flavour::Forgejo17, Flavour::Gitea127] {
        let b = bench(flavour);
        let p = params(ForgeItemKind::Issue, 1);
        let (_, etag) = b.list_with(&p);
        let etag = etag.expect("the first page of issues has a validator in place of an ETag");
        assert!(etag.starts_with("since:20") && etag.len() < 64, "{etag}");
        assert!(b.fake.server(|s| s.headers_seen.iter().flatten().all(|(n, _)| !n.eq_ignore_ascii_case("if-none-match"))));
        // nothing changed since: one request, no page, "as before"
        let before = b.fake.count();
        assert!(matches!(Gitea.list(&b.cx(), &p, Some(&etag)).unwrap(), Fetch::NotModified), "{flavour:?}");
        assert_eq!(b.fake.count(), before + 1, "a poll is one request");
        let since = etag.strip_prefix("since:").unwrap().rsplit_once(':').unwrap().0.replace(':', "%3A");
        assert_eq!(b.fake.requests().last().unwrap(), &format!("GET /repos/{REPO}/issues?state=open&type=issues&sort=recentupdate&limit=1&page=1&since={since}"));
        // an item changed: the page is read again (the poll and the page), with a validator
        b.fake.server(|s| s.since_extra = 1);
        let before = b.fake.count();
        let Fetch::Fresh { value, etag: newer } = Gitea.list(&b.cx(), &p, Some(&etag)).unwrap() else { panic!("changed") };
        assert_eq!((b.fake.count(), value.answer.items.len(), newer.is_some()), (before + 2, 30, true), "{flavour:?}");
        // a validator that is not ours, or another page, is a plain read; page 2 has none
        b.fake.server(|s| s.since_extra = 0);
        let before = b.fake.count();
        assert!(matches!(Gitea.list(&b.cx(), &p, Some("W/\"abc\"")).unwrap(), Fetch::Fresh { .. }));
        assert_eq!(b.fake.count(), before + 1);
        assert!(b.list_with(&params(ForgeItemKind::Issue, 2)).1.is_none());
    }
}

#[test]
fn frg_162_a_stale_first_page_is_renewed_by_the_poll_and_a_change_is_told_to_the_host() {
    let r = rig(Flavour::Forgejo17);
    let p = params(ForgeItemKind::Issue, 1);
    r.engine.list(&r.net, p.clone()).unwrap();
    r.engine.exec().run_pending();
    let polls = || r.fake.requests().iter().filter(|q| q.contains("since=")).count();
    assert_eq!(polls(), 0);
    r.clock.advance(Duration::from_secs(61));
    assert!(r.engine.list(&r.net, p.clone()).unwrap().stale, "older than its time to live, shown at once");
    r.engine.exec().run_pending();
    assert_eq!(polls(), 1, "the refresh of page 1 is the one poll");
    assert!(r.fake.notices().is_empty(), "nothing changed, nobody is told");
    assert!(!r.engine.list(&r.net, p.clone()).unwrap().stale, "the poll renewed the age");
    // an item changes: the next refresh reads the page and tells the host which key changed
    r.fake.server(|s| {
        s.since_extra = 1;
        let mut rows: Vec<serde_json::Value> = serde_json::from_str(&crate::fake_gitea::issues_page_one(Flavour::Forgejo17)).unwrap();
        rows[5]["title"] = json!("Renamed in the forge");
        s.overrides.insert(issues_target(1), serde_json::to_string(&rows).unwrap());
    });
    r.clock.advance(Duration::from_secs(61));
    r.engine.list(&r.net, p.clone()).unwrap();
    r.engine.exec().run_pending();
    assert_eq!(r.fake.notices().len(), 1);
    assert_eq!(r.fake.notices()[0].1["keys"], json!([format!("{ACCOUNT}/{REPO}/issue/")]));
    assert!(r.engine.list(&r.net, p).unwrap().items.iter().any(|i| i.title == "Renamed in the forge"));
}

#[test]
fn frg_163_issues_and_pull_requests_are_kept_apart_and_a_pull_request_never_shows_twice() {
    let b = bench(Flavour::Gitea127);
    let pulls = b.list(ForgeItemKind::Pull, 1);
    pulls.answer.validate().unwrap();
    assert_eq!(pulls.answer.items.len(), 5);
    let first = &pulls.answer.items[0];
    assert_eq!((first.id.as_str(), first.kind, first.head.as_deref(), first.base.as_deref(), first.state), ("155", ForgeItemKind::Pull, Some("feature-5"), Some("main"), ForgeItemState::Open));
    assert_eq!(b.fake.requests(), [format!("GET /repos/{REPO}/pulls?state=open&limit=30&page=1&sort=recentupdate")]);
    let issues = b.list(ForgeItemKind::Issue, 1);
    assert!(issues.answer.items.iter().all(|i| !["151", "152", "153", "154", "155"].contains(&i.id.as_str())));
    // a pull request that the issues endpoint lets through (a forge that ignores `type`) is dropped; `"pull_request": null` is an issue, GitHub-style absence too
    let mixed = json!([
        {"number": 7, "title": "plain", "state": "open", "pull_request": null},
        {"number": 8, "title": "no key", "state": "open"},
        {"number": 9, "title": "a pull request", "state": "open", "pull_request": {"merged": false, "merged_at": null, "draft": false}}
    ]);
    b.fake.server(|s| s.overrides.insert(issues_target(1), mixed.to_string()));
    let ids: Vec<String> = b.list(ForgeItemKind::Issue, 1).answer.items.iter().map(|i| i.id.clone()).collect();
    assert_eq!(ids, ["7", "8"]);
    // merged, closed and draft are states of their own
    let states = json!([
        {"number": 1, "title": "m", "state": "closed", "merged": true, "merged_at": "2026-12-14T10:00:00Z", "draft": false, "head": {"ref": "a"}, "base": {"ref": "main"}},
        {"number": 2, "title": "c", "state": "closed", "merged": false, "merged_at": null, "draft": false, "head": {"ref": "b"}, "base": {"ref": "main"}},
        {"number": 3, "title": "d", "state": "open", "merged": false, "merged_at": null, "draft": true, "head": {"ref": "c"}, "base": {"ref": "main"}}
    ]);
    b.fake.server(|s| s.overrides.insert(format!("/repos/{REPO}/pulls?state=open&limit=30&page=1&sort=recentupdate"), states.to_string()));
    let seen: Vec<(ForgeItemState, bool)> = b.list(ForgeItemKind::Pull, 1).answer.items.iter().map(|i| (i.state, i.draft)).collect();
    assert_eq!(seen, [(ForgeItemState::Merged, false), (ForgeItemState::Closed, false), (ForgeItemState::Draft, true)]);
}

#[test]
fn frg_167_a_narrowed_list_asks_the_issues_endpoint_and_a_pull_request_there_keeps_its_merged_state() {
    let b = bench(Flavour::Forgejo17);
    let mut p = params(ForgeItemKind::Issue, 1);
    p.filter = ForgeListFilter { state: ForgeStateFilter::Closed, mine: true, assigned: true, labels: vec!["bug".into(), "a b".into()], query: "tree\u{7}  view".into(), ..ForgeListFilter::default() };
    b.list_with(&p);
    assert_eq!(b.fake.requests()[0], "GET /user", "the account's login is asked once");
    assert_eq!(b.fake.requests()[1], format!("GET /repos/{REPO}/issues?state=closed&type=issues&sort=recentupdate&labels=bug%2Ca%20b&q=tree%20%20view&created_by=labowner&assigned_by=labowner&limit=30&page=1"));
    // pull requests narrowed by a label are read from the issues endpoint (type=pulls), where `merged_at` sits in `pull_request`
    let rows = json!([
        {"number": 4, "title": "merged", "state": "closed", "pull_request": {"merged": true, "merged_at": "2026-12-14T10:00:00Z", "draft": false}},
        {"number": 5, "title": "draft", "state": "open", "pull_request": {"merged": false, "merged_at": null, "draft": true}}
    ]);
    b.fake.server(|s| s.overrides.insert(format!("/repos/{REPO}/issues?state=open&type=pulls&sort=recentupdate&labels=bug&limit=30&page=1"), rows.to_string()));
    let mut q = params(ForgeItemKind::Pull, 1);
    q.filter.labels = vec!["bug".into()];
    let seen: Vec<(String, ForgeItemKind, ForgeItemState)> = b.list_with(&q).0.answer.items.iter().map(|i| (i.id.clone(), i.kind, i.state)).collect();
    assert_eq!(seen, [("4".to_string(), ForgeItemKind::Pull, ForgeItemState::Merged), ("5".to_string(), ForgeItemKind::Pull, ForgeItemState::Draft)]);
}

// spec: FRG-164, FRG-169
#[test]
fn frg_164_the_state_of_a_commit_is_its_combined_status_and_a_relative_job_address_is_made_whole() {
    for flavour in FLAVOURS {
        let b = bench(flavour);
        let Fetch::Fresh { value, .. } = Gitea.statuses(&b.cx(), &ForgeStatusesParams { account: ACCOUNT.into(), repo: REPO.into(), sha: HEAD_SHA.into(), page: 0 }, None).unwrap() else { panic!("fresh") };
        value.validate().unwrap();
        assert_eq!(value.state, ForgeCiState::Pending, "{flavour:?}");
        let by_context: Vec<(&str, ForgeCiState)> = value.statuses.iter().map(|s| (s.context.as_str(), s.ci)).collect();
        assert_eq!(by_context, [("ci / check (push)", ForgeCiState::Pending), ("lab/build", ForgeCiState::Pending), ("lab/lint", ForgeCiState::Success)], "{flavour:?}");
        assert!(value.statuses[0].url.starts_with("https://forge.example/labowner/forge-lab/actions/runs/1/jobs/"), "{}", value.statuses[0].url);
        assert_eq!(value.statuses[1].url, "", "a status with no address has none");
        assert_eq!(b.fake.requests(), [format!("GET /repos/{REPO}/commits/{HEAD_SHA}/status?limit=50")]);
    }
    let b = bench(Flavour::Gitea127);
    assert!(Gitea.statuses(&b.cx(), &ForgeStatusesParams { account: ACCOUNT.into(), repo: REPO.into(), sha: "not a sha".into(), page: 0 }, None).is_err());
    assert_eq!(b.fake.count(), 0);
    // the words of both forges for a state, and an address that is neither a path nor https is no address
    for (status, conclusion, want) in [
        ("success", "", ForgeCiState::Success),
        ("failure", "", ForgeCiState::Failure),
        ("cancelled", "", ForgeCiState::Cancelled),
        ("skipped", "", ForgeCiState::Skipped),
        ("waiting", "", ForgeCiState::Pending),
        ("blocked", "", ForgeCiState::Pending),
        ("queued", "", ForgeCiState::Pending),
        ("running", "", ForgeCiState::Running),
        ("in_progress", "", ForgeCiState::Running),
        ("completed", "success", ForgeCiState::Success),
        ("completed", "failure", ForgeCiState::Failure),
        ("completed", "cancelled", ForgeCiState::Cancelled),
        ("completed", "", ForgeCiState::Unknown),
        ("warning", "", ForgeCiState::Unknown),
        ("", "", ForgeCiState::Unknown),
    ] {
        assert_eq!(map::ci_of_status(status, conclusion), want, "{status} {conclusion}");
    }
    assert_eq!(map::status_url(SITE, "/a/b"), "https://forge.example/a/b");
    assert_eq!((map::status_url(SITE, "//evil.example/x"), map::status_url(SITE, "javascript:alert(1)"), map::status_url(SITE, "https://ci.example/1")), (String::new(), String::new(), "https://ci.example/1".to_string()));
}

// spec: FRG-164, FRG-169, FRG-021
#[test]
fn frg_164_the_runs_of_forgejo_15_forgejo_17_and_gitea_are_listed_and_a_forge_without_actions_has_none() {
    for flavour in FLAVOURS {
        let b = bench(flavour);
        let Fetch::Fresh { value, .. } = Gitea.runs(&b.cx(), &ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: Some("main".into()), page: 1 }, None).unwrap() else { panic!("fresh") };
        value.validate().unwrap();
        assert_eq!(value.runs.len(), 11, "{flavour:?}");
        assert!(b.fake.requests()[0].ends_with("/actions/runs?limit=30&page=1&branch=main"));
        assert!(value.runs.iter().all(|r| r.status == ForgeCiState::Pending && r.jobs.is_empty() && r.url.starts_with("https://forge.example/labowner/forge-lab/actions/runs/")), "{flavour:?}");
        let by_event: Vec<(&str, &str, &str)> = [0, 5, 10].iter().map(|i| (value.runs[*i].name.as_str(), value.runs[*i].event.as_str(), value.runs[*i].branch.as_str())).collect();
        // a pull request run has no branch of its own; a push run has the branch (Forgejo says it in `prettyref`, Gitea in `path`)
        assert_eq!(by_event[0].0, "feature-5 step 2", "{flavour:?}");
        assert_eq!((by_event[0].1, by_event[0].2, by_event[1].1, by_event[1].2, by_event[2].2), ("pull_request", "", "push", "feature-5", "main"), "{flavour:?}");
        assert_eq!(value.next_page, None);
        // the run as a row of a list
        let rows = b.list(ForgeItemKind::Run, 1).answer;
        assert!(rows.items.iter().all(|i| i.kind == ForgeItemKind::Run && i.ci == ForgeCiState::Pending) && rows.items.len() == 11);
    }
    // Forgejo 15 answers the zero time for a run that did not start, Forgejo 17 null, Gitea the zero time and no `created`: none of them is a start
    let started = |flavour| match Gitea.runs(&bench(flavour).cx(), &ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: None, page: 1 }, None).unwrap() {
        Fetch::Fresh { value, .. } => value.runs[0].started.clone(),
        Fetch::NotModified => String::new(),
    };
    assert_eq!((started(Flavour::Forgejo17), started(Flavour::Forgejo15), started(Flavour::Gitea127)), ("2026-12-14T15:31:22Z".to_string(), "2026-12-14T15:31:22Z".to_string(), String::new()));
    // no Actions (a plain-text 404): no runs and no error (FRG-021)
    let b = bench(Flavour::Forgejo15);
    b.fake.server(|s| s.no_actions = true);
    let Fetch::Fresh { value, .. } = Gitea.runs(&b.cx(), &ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: None, page: 1 }, None).unwrap() else { panic!("fresh") };
    assert!(value.runs.is_empty());
    // any other failure is one
    b.fake.server(|s| s.failure = Some((500, "{\"message\": \"boom\"}".into())));
    assert!(matches!(Gitea.runs(&b.cx(), &ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: None, page: 1 }, None), Err(ForgeError::Status { code: 500, .. })));
}

// spec: FRG-165, FRG-020, FRG-021
#[test]
fn frg_165_the_version_tells_gitea_and_forgejo_apart_and_whether_shale_supports_it() {
    let table = [
        ("17.0.3+gitea-1.22.0", ForgeKind::Forgejo, "17.0.3", true),
        ("15.0.13+gitea-1.22.0", ForgeKind::Forgejo, "15.0.13", true),
        ("1.27.3", ForgeKind::Gitea, "1.27.3", true),
        ("1.27.0+dev-123-gabcdef0", ForgeKind::Gitea, "1.27.0", true),
        ("16.0.0+gitea-1.22.0", ForgeKind::Forgejo, "16.0.0", false),
        ("1.26.1", ForgeKind::Gitea, "1.26.1", false),
        ("12.0.1+forgejo", ForgeKind::Forgejo, "12.0.1", false),
    ];
    for (raw, kind, number, supported) in table {
        let v = map::parse_version(raw).unwrap_or_else(|| panic!("{raw}"));
        assert_eq!((v.kind, v.number.as_str(), v.supported(), v.warning().is_none()), (kind, number, supported, supported), "{raw}");
    }
    for raw in ["", "garbage", "v1", "1", "a.b.c", "\u{7}"] {
        assert!(map::parse_version(raw).is_none(), "{raw:?}");
    }
    let warning = map::parse_version("1.26.1").unwrap().warning().unwrap();
    assert!(warning.contains("Gitea 1.27") && warning.contains("1.26.1"), "{warning}");
    assert!(map::parse_version("16.0.0+gitea-1.22.0").unwrap().warning().unwrap().contains("Forgejo 17 and the long-term release 15"));
}

// spec: FRG-165, FRG-006, FRG-020, FRG-021
#[test]
fn frg_165_the_check_of_the_account_names_the_forge_its_version_and_the_user_and_keeps_the_persons_choice() {
    for (flavour, kind, name, number) in [(Flavour::Forgejo17, "forgejo", "Forgejo", "17.0.3"), (Flavour::Forgejo15, "forgejo", "Forgejo", "15.0.13"), (Flavour::Gitea127, "gitea", "Gitea", "1.27.3")] {
        let b = Bench { account: account(kind), ..bench(flavour) };
        let checked = Gitea.check(&b.cx()).unwrap();
        assert_eq!(checked.login, "labowner");
        assert_eq!(checked.lines[0], format!("Signed in to {name} {number} as labowner."));
        assert_eq!(checked.lines.len(), 3, "{:?}", checked.lines);
        assert_eq!(checked.lines[1], format!("Shale is tested with {name} {number}."));
        assert!(checked.lines[2].contains("only reads"));
        assert_eq!(b.fake.requests(), ["GET /version", "GET /user"]);
    }
    // an account that says gitea on a Forgejo (or the other way round) keeps its kind, and the person is told what answers
    let b = Bench { account: account("gitea"), ..bench(Flavour::Forgejo17) };
    let lines = Gitea.check(&b.cx()).unwrap().lines;
    assert!(lines[1].contains("answers as Forgejo") && lines[1].contains("keeps your choice"), "{lines:?}");
    assert_eq!(b.account.kind, ForgeKind::Gitea);
    // a version outside the matrix is a warning line and no failure (FRG-021)
    b.fake.server(|s| s.overrides.insert("/version".into(), json!({"version": "1.26.1"}).to_string()));
    let lines = Gitea.check(&b.cx()).unwrap().lines;
    assert!(lines.iter().any(|l| l.contains("tested with Gitea 1.27, not with Gitea 1.26.1")), "{lines:?}");
    // an address that is no Gitea or Forgejo, a version that is none, and a refused token each say so
    b.fake.server(|s| s.overrides.insert("/version".into(), "{\"version\": \"soon\"}".into()));
    assert!(matches!(Gitea.check(&b.cx()), Err(ForgeError::Parse(m)) if m.contains("no version of Gitea or Forgejo")));
    let b = bench(Flavour::Gitea127);
    b.fake.server(|s| s.overrides.remove("/version"));
    b.fake.server(|s| s.failure = Some((404, "404 page not found".into())));
    assert!(matches!(Gitea.check(&b.cx()), Err(ForgeError::Parse(m)) if m.contains("no /api/v1/version")));
    b.fake.server(|s| s.failure = Some((401, "{\"message\": \"token is required\"}".into())));
    assert!(matches!(Gitea.check(&b.cx()), Err(ForgeError::Unauthorized(_))));
    b.fake.server(|s| s.unreachable = true);
    b.fake.server(|s| s.failure = None);
    assert!(matches!(Gitea.check(&b.cx()), Err(ForgeError::Network(_))));
    // the engine reaches the backend through the kind of the account
    let r = rig(Flavour::Forgejo17);
    assert_eq!(r.engine.check(&*r.net, ACCOUNT).unwrap().lines[0], "Signed in to Forgejo 17.0.3 as labowner.");
}

#[test]
fn frg_015_an_item_that_cannot_be_read_is_a_row_of_its_own_and_a_write_that_is_not_known_is_refused() {
    let b = bench(Flavour::Gitea127);
    let page = json!([{"number": 3, "title": "fine", "state": "open", "pull_request": null}, {"title": "no number"}, "a string", {"number": 2, "title": 5, "state": ["open"]}]);
    b.fake.server(|s| s.overrides.insert(issues_target(1), page.to_string()));
    let answer = b.list(ForgeItemKind::Issue, 1).answer;
    answer.validate().unwrap();
    let rows: Vec<(&str, &str)> = answer.items.iter().map(|i| (i.id.as_str(), i.title.as_str())).collect();
    assert_eq!(rows, [("3", "fine"), ("unreadable-1-1", "(unreadable item)"), ("unreadable-1-2", "(unreadable item)"), ("2", "")]);
    // a list that is no list is an error for the request, not a page
    b.fake.server(|s| s.overrides.insert(issues_target(2), "{\"message\": \"odd\"}".to_string()));
    assert!(matches!(Gitea.list(&b.cx(), &params(ForgeItemKind::Issue, 2), None), Err(ForgeError::Parse(_))));
    let before_write = b.fake.count();
    assert!(matches!(Gitea.act(&b.cx(), &ForgeAction::Unknown), ForgeActResult::Refused { .. }));
    assert_eq!(b.fake.count(), before_write, "a refusal sends nothing");
}

#[test]
fn frg_008_a_full_read_session_of_every_forge_sends_only_get_and_no_login_and_the_token_is_nowhere() {
    let canary = "glpat-CANARY0123456789abcdef";
    for (flavour, kind) in [(Flavour::Forgejo17, "forgejo"), (Flavour::Forgejo15, "forgejo"), (Flavour::Gitea127, "gitea")] {
        let r = rig(flavour);
        let record: shale_source_protocol::AccountRecord = serde_json::from_value(json!({"name": "Work", "url": SITE, "folder": "", "kind": kind, "token": canary, "write": false})).unwrap();
        let account = AccountConfig::from_record(ACCOUNT, &record).unwrap();
        assert!(!format!("{account:?}").contains(canary));
        r.engine.set_account(account);
        let net = &r.net;
        let mut out = Vec::new();
        out.push(format!("{:?}", r.engine.repos(net, ForgeReposParams { account: ACCOUNT.into(), page: 1, names: Vec::new() })));
        for kind in [ForgeItemKind::Issue, ForgeItemKind::Pull, ForgeItemKind::Commit, ForgeItemKind::Run] {
            out.push(format!("{:?}", r.engine.list(net, params(kind, 1))));
        }
        out.push(format!("{:?}", r.engine.item(net, item_params(ForgeItemKind::Issue, "20"))));
        out.push(format!("{:?}", r.engine.item(net, item_params(ForgeItemKind::Issue, "5"))));
        out.push(format!("{:?}", r.engine.item(net, item_params(ForgeItemKind::Pull, "155"))));
        out.push(format!("{:?}", r.engine.statuses(net, ForgeStatusesParams { account: ACCOUNT.into(), repo: REPO.into(), sha: HEAD_SHA.into(), page: 0 })));
        out.push(format!("{:?}", r.engine.search(net, ForgeSearchParams { account: ACCOUNT.into(), query: "sidebar".into(), kind: None, page: 1 })));
        out.push(format!("{:?}", r.engine.runs(net, ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: None, page: 1 })));
        out.push(format!("{:?}", r.engine.check(&**net, ACCOUNT)));
        r.engine.exec().run_pending();
        let requests = r.fake.requests();
        assert!(requests.len() > 12 && requests.iter().all(|q| q.starts_with("GET ")), "{flavour:?}: {requests:?}");
        let headers = r.fake.server(|s| s.headers_seen.clone());
        for names in &headers {
            assert!(names.iter().all(|(n, v)| !["authorization", "cookie", "private-token", "x-gitea-token"].contains(&n.to_ascii_lowercase().as_str()) && !v.contains(canary)), "{names:?}");
        }
        let everything = format!("{requests:?} {headers:?} {:?} {out:?}", r.fake.notices());
        assert!(!everything.contains(canary) && !everything.contains("glpat-") && !everything.contains("127.0.0.1"), "{everything:.200}");
        assert!(everything.contains(REPO), "the session did run");
    }
}

#[test]
fn frg_011_a_forge_that_fails_is_tried_three_more_times_and_the_waits_are_recorded_never_slept() {
    let b = bench(Flavour::Gitea127);
    b.fake.server(|s| s.failure = Some((503, "{\"message\": \"maintenance\"}".into())));
    let e = Gitea.list(&b.cx(), &params(ForgeItemKind::Commit, 1), None).unwrap_err();
    assert!(matches!(e, ForgeError::Status { code: 503, .. }), "{e}");
    assert_eq!(b.fake.count(), 4, "the first try and three more");
    assert_eq!(b.fake.waits().len(), 3);
}

#[test]
fn frg_166_the_hostile_items_pass_through_whole_and_inert_on_every_forge() {
    for flavour in FLAVOURS {
        let b = bench(flavour);
        let page = b.list(ForgeItemKind::Issue, 2);
        page.answer.validate().unwrap();
        let by_id = |id: &str| page.answer.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no #{id}"));
        // #5: bidi overrides and zero-width characters in the title leave the title readable and in its place
        assert_eq!(by_id("5").title, "Hostile: bidi exe.txt and zerowidth", "{flavour:?}");
        // #4: vault links are plain words in the title
        assert_eq!(by_id("4").title, "Hostile: vault link [[secret note]] and ![[embed.png]]");
        let detail = |id: &str| page.details.iter().find(|d| d.item.id == id).unwrap_or_else(|| panic!("no detail of #{id}"));
        detail("5").check().unwrap();
        assert_eq!(detail("5").body_markdown, "Trojan \u{2066}source\u{2069} \u{202E} reversed \u{202C} text", "the BEL goes, the bidi characters are the host's to handle (FRG-013)");
        assert_eq!(detail("4").body_markdown, "See [[Private/Diary]] and ![[../../etc/passwd]] and [x](file:///etc/passwd)", "a body is not rewritten: the host shows it as text and never as a vault link");
        // #3 and #6 are closed, so they are asked for by themselves
        let three = b.detail(ForgeItemKind::Issue, "3");
        three.check().unwrap();
        assert_eq!(
            (three.item.title.as_str(), three.item.state, three.body_markdown.as_str()),
            ("Hostile: raw HTML <script>alert(1)</script>", ForgeItemState::Closed, "<script>alert(1)</script>\n<img src=x onerror=alert(1)>\n<details><summary>x</summary>y</details>")
        );
        let six = b.detail(ForgeItemKind::Issue, "6");
        assert!(six.body_markdown.len() > 60_000 && !six.body_truncated && six.check().is_ok(), "{} bytes", six.body_markdown.len());
        assert_eq!(six.item.title, "Hostile: huge body");
    }
    // a hostile person, label, branch and address are cleaned too
    let b = bench(Flavour::Gitea127);
    let hostile = "evil\u{202E}name\u{200B}\u{0007}";
    let issue = json!({
        "number": 9, "title": hostile, "state": "open", "pull_request": null, "labels": [{"name": hostile, "color": "ZZZ"}, {"name": "\u{202E}", "color": "d73a4a"}],
        "user": {"login": hostile, "full_name": hostile, "avatar_url": "javascript:alert(1)"}, "assignees": [{"login": ""}, {"login": hostile}],
        "html_url": "https://forge.example/x\u{202E}", "milestone": {"title": hostile}, "comments": 1, "body": "b\u{0007}ody", "updated_at": "yesterday"
    });
    b.fake.server(|s| s.overrides.insert(issues_target(1), json!([issue]).to_string()));
    let page = b.list(ForgeItemKind::Issue, 1);
    page.answer.validate().unwrap();
    let item = &page.answer.items[0];
    assert_eq!((item.title.as_str(), item.labels.len(), item.assignees.len(), item.url.as_str(), item.updated.as_str()), ("evilname", 1, 1, "", ""));
    assert_eq!(item.author.as_ref().map(|a| (a.login.as_str(), a.avatar_url.as_str())), Some(("evilname", "")));
    assert_eq!(page.details[0].body_markdown, "body");
    assert!(validator(&[json!({"updated_at": "yesterday"})], 30).is_none(), "a time that is none gives no validator");
}

fn run_of(b: &Bench, id: &str) -> shale_source_protocol::ForgeRun {
    let p = shale_source_protocol::ForgeRunParams { account: ACCOUNT.into(), repo: REPO.into(), id: id.into(), page: 0 };
    match Gitea.run(&b.cx(), &p, None).unwrap() {
        Fetch::Fresh { value, .. } => {
            value.validate().unwrap();
            value.run
        }
        Fetch::NotModified => panic!("a 304 without an ETag"),
    }
}

// spec: FRG-231, FRG-169, FRG-234
#[test]
fn frg_231_forgejo_17_and_gitea_give_the_jobs_of_a_run_by_their_own_words_and_the_latest_attempt_counts() {
    // not recorded: a single run and its jobs are built from the documented field names (Forgejo 17 answers an array of ActionRunJob with `attempt` and no `conclusion`,
    // Gitea 1.27 an object with `jobs` and `run_attempt`, `status` and `conclusion`)
    let b = bench(Flavour::Forgejo17);
    let run = json!({"id": 11, "title": "ci run", "workflow_id": "ci.yml", "commit_sha": HEAD_SHA, "event": "push", "prettyref": "main", "status": "success",
        "started": "2026-12-14T10:00:00Z", "stopped": "2026-12-14T10:02:00Z", "html_url": format!("{SITE}/labowner/forge-lab/actions/runs/11")});
    let jobs = json!([
        {"id": 1, "run_id": 11, "name": "build", "status": "failure", "attempt": 1, "html_url": "/labowner/forge-lab/actions/runs/11/jobs/0"},
        {"id": 3, "run_id": 11, "name": "build", "status": "success", "attempt": 2, "html_url": "/labowner/forge-lab/actions/runs/11/jobs/1"},
        {"id": 2, "run_id": 11, "name": "test", "status": "running", "attempt": 1, "html_url": "//evil.example/x"}
    ]);
    b.fake.server(|s| {
        s.overrides.insert(format!("/repos/{REPO}/actions/runs/11"), run.to_string());
        s.overrides.insert(format!("/repos/{REPO}/actions/runs/11/jobs"), jobs.to_string());
    });
    let r = run_of(&b, "11");
    assert_eq!((r.status, r.duration_s, r.sha.as_str(), r.branch.as_str()), (ForgeCiState::Success, Some(120), HEAD_SHA, "main"));
    let seen: Vec<(&str, ForgeCiState, &str)> = r.jobs.iter().map(|j| (j.name.as_str(), j.ci, j.url.as_str())).collect();
    assert_eq!(seen, [("build", ForgeCiState::Success, format!("{SITE}/labowner/forge-lab/actions/runs/11/jobs/1").as_str()), ("test", ForgeCiState::Running, "")]);
    assert_eq!(b.fake.requests(), [format!("GET /repos/{REPO}/actions/runs/11"), format!("GET /repos/{REPO}/actions/runs/11/jobs?limit=50")]);
    // (the number of each job, which the log is asked by: FRG-234)
    assert_eq!(r.jobs.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(), ["3", "2"]);
    // Gitea 1.27
    let g = bench(Flavour::Gitea127);
    let run = json!({"id": 11, "display_title": "ci run", "head_sha": HEAD_SHA, "path": "ci.yml@refs/heads/main", "event": "push", "status": "completed", "conclusion": "failure",
        "started_at": "2026-12-14T10:00:00Z", "completed_at": "2026-12-14T10:00:45Z", "html_url": format!("{SITE}/labowner/forge-lab/actions/runs/11")});
    let jobs = json!({"total_count": 2, "jobs": [
        {"name": "build", "status": "completed", "conclusion": "success", "run_attempt": 1, "html_url": format!("{SITE}/labowner/forge-lab/actions/runs/11/jobs/0")},
        {"name": "test", "status": "completed", "conclusion": "failure", "run_attempt": 1}
    ]});
    g.fake.server(|s| {
        s.overrides.insert(format!("/repos/{REPO}/actions/runs/11"), run.to_string());
        s.overrides.insert(format!("/repos/{REPO}/actions/runs/11/jobs"), jobs.to_string());
    });
    let r = run_of(&g, "11");
    assert_eq!((r.status, r.duration_s, r.jobs.iter().map(|j| (j.name.as_str(), j.ci)).collect::<Vec<_>>()), (ForgeCiState::Failure, Some(45), vec![("build", ForgeCiState::Success), ("test", ForgeCiState::Failure)]));
}

// spec: FRG-231, FRG-021, FRG-234
#[test]
fn frg_231_forgejo_15_has_no_jobs_address_so_the_jobs_are_the_statuses_of_the_commit_and_a_run_without_a_sha_has_none() {
    let b = bench(Flavour::Forgejo15);
    let run = json!({"id": 11, "title": "ci run", "workflow_id": "ci.yml", "commit_sha": HEAD_SHA, "event": "push", "prettyref": "main", "status": "running",
        "started": "2026-12-14T10:00:00Z", "stopped": "1970-01-01T00:00:00Z", "html_url": format!("{SITE}/labowner/forge-lab/actions/runs/11")});
    b.fake.server(|s| s.overrides.insert(format!("/repos/{REPO}/actions/runs/11"), run.to_string()));
    let r = run_of(&b, "11");
    assert_eq!((r.status, r.duration_s), (ForgeCiState::Running, None), "a run that is going on has no duration");
    assert!(!r.jobs.is_empty() && r.jobs.len() <= shale_source_protocol::MAX_FORGE_JOBS, "the recorded statuses of the commit stand for the jobs");
    assert!(r.jobs.iter().all(|j| !j.name.is_empty()));
    // (the statuses give no number of a job, so that the window has no button for a log: FRG-234)
    assert!(r.jobs.iter().all(|j| j.id.is_empty()));
    let requests = b.fake.requests();
    assert!(requests[1].ends_with("/actions/runs/11/jobs?limit=50") && requests[2].contains(&format!("/commits/{HEAD_SHA}/status")), "{requests:?}");
    // no sha: no jobs, and a 404 of the jobs address is never an error of the view
    let bare = bench(Flavour::Forgejo15);
    let run = json!({"id": 12, "title": "no sha", "event": "push", "status": "waiting", "html_url": format!("{SITE}/labowner/forge-lab/actions/runs/12")});
    bare.fake.server(|s| s.overrides.insert(format!("/repos/{REPO}/actions/runs/12"), run.to_string()));
    assert!(run_of(&bare, "12").jobs.is_empty());
    // a malformed id is refused before a request
    let before = bare.fake.count();
    let p = shale_source_protocol::ForgeRunParams { account: ACCOUNT.into(), repo: REPO.into(), id: "1/../2".into(), page: 0 };
    assert!(matches!(Gitea.run(&bare.cx(), &p, None), Err(ForgeError::Setup(_))));
    assert_eq!(bare.fake.count(), before);
}

#[test]
fn frg_245_commit_history_uses_the_selected_forgejo_and_gitea_ref_on_later_pages() {
    for flavour in FLAVOURS {
        let b = bench(flavour);
        let mut p = params(ForgeItemKind::Commit, 2);
        p.filter.branch = Some("release/v2".into());
        b.list_with(&p);
        assert!(b.fake.requests()[0].ends_with("/commits?limit=30&page=2&stat=false&verification=false&files=false&sha=release%2Fv2"));
    }
}

// spec: FRG-141
#[test]
fn frg_141_any_of_two_labels_is_the_labels_parameter_and_all_of_two_is_the_same_request_with_the_items_that_lack_a_label_dropped() {
    let b = bench(Flavour::Forgejo17);
    let mut p = params(ForgeItemKind::Issue, 1);
    p.filter.labels = vec!["bug".into(), "ui".into()];
    let target = format!("/repos/{REPO}/issues?state=open&type=issues&sort=recentupdate&labels=bug%2Cui&limit=30&page=1");
    let row = |n: u32, labels: &[&str]| json!({"number": n, "title": format!("Issue {n}"), "state": "open", "pull_request": null, "labels": labels.iter().map(|l| json!({"name": l, "color": "d73a4a"})).collect::<Vec<_>>()});
    let rows = json!([row(7, &["bug"]), row(8, &["Bug", "UI"]), row(9, &["ui"])]);
    b.fake.server(|s| s.overrides.insert(target.clone(), rows.to_string()));
    fn ids(l: &Listed) -> Vec<&str> {
        l.answer.items.iter().map(|i| i.id.as_str()).collect()
    }
    let any = b.list_with(&p).0;
    assert_eq!((ids(&any), any.answer.approximate), (["7", "8", "9"].to_vec(), false), "labels is Gitea's any-of: an item with either label comes back");
    p.filter.label_join = ForgeLabelJoin::And;
    let all = b.list_with(&p).0;
    assert_eq!(ids(&all), ["8"], "only the item that carries every checked label stays (names compared without case)");
    assert_eq!((all.answer.approximate, all.answer.total, all.details.iter().map(|d| d.item.id.as_str()).collect::<Vec<_>>()), (true, None, ["8"].to_vec()), "the count is not exact, the details follow the items");
    assert_eq!(b.fake.requests(), [format!("GET {target}"), format!("GET {target}")], "AND asks the forge for the same any-of list, no extra page");
    all.answer.validate().unwrap();
    // pull requests narrowed by labels go through the same filter
    let ptarget = format!("/repos/{REPO}/issues?state=open&type=pulls&sort=recentupdate&labels=bug%2Cui&limit=30&page=1");
    let prow = |n: u32, labels: &[&str]| json!({"number": n, "title": format!("PR {n}"), "state": "open", "pull_request": {"merged": false, "merged_at": null, "draft": false}, "labels": labels.iter().map(|l| json!({"name": l, "color": "d73a4a"})).collect::<Vec<_>>()});
    b.fake.server(|s| s.overrides.insert(ptarget.clone(), json!([prow(4, &["bug"]), prow(5, &["bug", "ui"])]).to_string()));
    let mut q = params(ForgeItemKind::Pull, 1);
    q.filter.labels = vec!["bug".into(), "ui".into()];
    q.filter.label_join = ForgeLabelJoin::And;
    assert_eq!(ids(&b.list_with(&q).0), ["5"]);
    // one label has no join: nothing is dropped and the count stays the forge's
    p.filter.labels = vec!["bug".into()];
    b.fake.server(|s| s.overrides.insert(format!("/repos/{REPO}/issues?state=open&type=issues&sort=recentupdate&labels=bug&limit=30&page=1"), json!([row(7, &["bug"])]).to_string()));
    assert!(!b.list_with(&p).0.answer.approximate);
}

// spec: FRG-291, FRG-292
#[test]
fn frg_291_a_forge_that_cannot_be_reached_fails_the_list_and_the_favourites_alike() {
    let b = bench(Flavour::Forgejo17);
    b.fake.server(|s| s.unreachable = true);
    for names in [Vec::new(), vec![REPO.to_string()]] {
        let e = Gitea.repos(&b.cx(), &ForgeReposParams { account: ACCOUNT.into(), page: 1, names }, None).map(|_| ()).expect_err("a failure");
        assert!(e.to_string().contains("could not reach"), "{e}");
    }
}

#[path = "words_tests.rs"]
mod words;
