// spec: FRG-170
//! The tests of the GitLab backend (FRG-170 to FRG-176, FRG-008, FRG-015, FRG-005): the mapping of the recorded answers, the paths of the projects, the paging, the ETags, CI,
//! the notes, the hostile items and a GitLab below a path. They run on the pretend GitLab with the recorded fixtures; nothing touches a real forge.

use super::fake_server::{FakeGitlab, HEAD_SHA, HOST, REPO};
use super::*;
use crate::account::AccountConfig;
use crate::client::Client;
use crate::clock::ManualClock;
use crate::net::Net;
use crate::testkit::{record, START_MS};
use serde_json::json;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ForgeCiState, ForgeItemState, ForgeReposAnswer, Header, HttpRequest, HttpResponse};
use std::sync::Arc;

const ACCOUNT: &str = "gl";

/// A client, the pretend forge and the account: what a backend call needs.
struct Bench {
    client: Client,
    fake: Arc<FakeGitlab>,
    account: AccountConfig,
}

fn bench_below(prefix: &str) -> Bench {
    let account = AccountConfig::from_record(ACCOUNT, &record(&format!("{HOST}{prefix}"), "gitlab")).expect("a GitLab account");
    Bench { client: Client::new(Arc::new(ManualClock::new(START_MS))), fake: Arc::new(FakeGitlab::new(prefix)), account }
}

fn bench() -> Bench {
    bench_below("")
}

fn list_params(repo: &str, kind: ForgeItemKind, page: u32) -> ForgeListParams {
    ForgeListParams { account: ACCOUNT.into(), repo: repo.into(), kind, filter: ForgeListFilter::default(), page, per_page: 30 }
}

fn item_params(kind: ForgeItemKind, id: &str) -> ForgeItemParams {
    ForgeItemParams { account: ACCOUNT.into(), repo: REPO.into(), kind, id: id.into() }
}

fn fresh<T>(f: Fetch<T>) -> T {
    match f {
        Fetch::Fresh { value, .. } => value,
        Fetch::NotModified => panic!("a 304 without an ETag"),
    }
}

impl Bench {
    fn cx(&self) -> Cx<'_> {
        Cx { net: &*self.fake, client: &self.client, account: &self.account }
    }

    fn list(&self, kind: ForgeItemKind, page: u32) -> Listed {
        fresh(Gitlab.list(&self.cx(), &list_params(REPO, kind, page), None).unwrap())
    }

    fn detail(&self, kind: ForgeItemKind, id: &str) -> ForgeItemDetail {
        fresh(Gitlab.detail(&self.cx(), &item_params(kind, id), None).unwrap())
    }

    fn comments(&self, kind: ForgeItemKind, id: &str, page: u32) -> ForgeCommentsAnswer {
        let p = ForgeCommentsParams { account: ACCOUNT.into(), repo: REPO.into(), kind, id: id.into(), page };
        fresh(Gitlab.comments(&self.cx(), &p, None).unwrap())
    }
}

#[test]
fn frg_170_the_issues_of_a_page_have_labels_colours_author_counts_and_their_bodies_and_the_requests_are_plain_gets() {
    let b = bench();
    let page = b.list(ForgeItemKind::Issue, 1);
    page.answer.validate().unwrap();
    let ids: Vec<&str> = page.answer.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!((page.answer.items.len(), &ids[..3]), (30, ["149", "148", "146"].as_slice()), "the iid is the number, never the id of the database");
    let second = &page.answer.items[1];
    assert_eq!((second.kind, second.state, second.title.as_str(), second.updated.as_str()), (ForgeItemKind::Issue, ForgeItemState::Open, "Issue 148: Search index helper commit link sandbox tree", "2026-12-14T15:55:05.185Z"));
    assert_eq!(second.labels.iter().map(|l| (l.name.as_str(), l.colour.as_str())).collect::<Vec<_>>(), [("bug", "d73a4a"), ("docs", "0075ca"), ("question", "d876e3")]);
    assert_eq!(second.author.as_ref().map(|a| (a.login.as_str(), a.display_name.as_str())), Some(("labowner", "Lab Owner")));
    assert!(second.url.starts_with("https://gitlab.example/labowner/forge-lab/-/") && second.head.is_none() && !second.draft);
    assert_eq!(page.details.len(), 30, "every item's description came with the page");
    page.details[0].check().unwrap();
    // the closed ones come from state=closed
    let mut closed = list_params(REPO, ForgeItemKind::Issue, 1);
    closed.filter.state = ForgeStateFilter::Closed;
    let closed = fresh(Gitlab.list(&b.cx(), &closed, None).unwrap());
    assert!(closed.answer.items.iter().all(|i| i.state == ForgeItemState::Closed) && closed.answer.items[0].id == "150");
    // the details of one issue with its award emoji, and the commits
    let one = b.detail(ForgeItemKind::Issue, "20");
    assert_eq!((one.item.id.as_str(), one.item.comment_count, one.created.as_str()), ("20", 35, "2026-12-14T15:54:47.811Z"));
    one.check().unwrap();
    let commits = b.list(ForgeItemKind::Commit, 1);
    commits.answer.validate().unwrap();
    assert_eq!((commits.answer.items.len(), commits.answer.items[0].title.as_str(), commits.answer.items[0].author.as_ref().map(|a| a.login.as_str())), (30, "Change 60: adjust src.txt for measurement", Some("Lab Author")));
    let head = b.detail(ForgeItemKind::Commit, HEAD_SHA);
    head.check().unwrap();
    let info = head.commit.as_ref().unwrap();
    assert_eq!((info.additions, info.deletions, head.body_markdown.as_str(), head.item.ci), (1, 0, "Body of commit 60. Refs #61\n", ForgeCiState::Running));
    // what GitLab was asked: new first, 30 a page, with the label colours, below the project by its path
    assert_eq!(b.fake.requests()[0], "GET /projects/labowner%2Fforge-lab/issues?state=opened&per_page=30&page=1&order_by=updated_at&sort=desc&with_labels_details=true");
    assert!(b.fake.methods().iter().all(|m| m == "GET"), "FRG-008: a read session sends nothing but GET");
}

#[test]
fn frg_170_merge_requests_are_pulls_with_their_branches_and_merged_draft_closed_and_locked_are_states_of_their_own() {
    let b = bench();
    let pulls = b.list(ForgeItemKind::Pull, 1);
    pulls.answer.validate().unwrap();
    assert_eq!(pulls.answer.items.len(), 5);
    let first = &pulls.answer.items[0];
    assert_eq!((first.id.as_str(), first.kind, first.head.as_deref(), first.base.as_deref(), first.state), ("5", ForgeItemKind::Pull, Some("feature-5"), Some("main"), ForgeItemState::Open));
    assert!(first.url.ends_with("/-/merge_requests/5") && pulls.answer.next_page.is_none());
    assert_eq!(b.fake.requests(), ["GET /projects/labowner%2Fforge-lab/merge_requests?state=opened&per_page=30&page=1&order_by=updated_at&sort=desc&with_labels_details=true"]);
    let detail = b.detail(ForgeItemKind::Pull, "5");
    detail.check().unwrap();
    assert!(!detail.merged && detail.item.head.as_deref() == Some("feature-5"));
    let body = json!([
        {"iid": 1, "title": "m", "state": "merged", "merged_at": "2026-12-14T10:00:00Z", "source_branch": "a", "target_branch": "main"},
        {"iid": 2, "title": "c", "state": "closed", "merged_at": null, "source_branch": "b", "target_branch": "main"},
        {"iid": 3, "title": "d", "state": "opened", "draft": true, "source_branch": "c", "target_branch": "main"},
        {"iid": 4, "title": "w", "state": "opened", "work_in_progress": true, "source_branch": "c", "target_branch": "main"},
        {"iid": 5, "title": "l", "state": "locked", "source_branch": "d", "target_branch": "main"},
        {"title": "no number"}
    ]);
    b.fake.answer("/projects/labowner%2Fforge-lab/merge_requests", &body.to_string());
    let states = b.list(ForgeItemKind::Pull, 1);
    states.answer.validate().unwrap();
    let got: Vec<(ForgeItemState, bool)> = states.answer.items.iter().map(|i| (i.state, i.draft)).collect();
    assert_eq!(got, [(ForgeItemState::Merged, false), (ForgeItemState::Closed, false), (ForgeItemState::Draft, true), (ForgeItemState::Draft, true), (ForgeItemState::Closed, false), (ForgeItemState::Unknown, false)]);
    assert_eq!(states.answer.items[5].title, "(unreadable item)", "a merge request without a number is a row of its own and the page goes on (FRG-015)");
    assert!(states.details[0].merged);
}

// spec: FRG-178, FRG-020, FRG-021
#[test]
fn frg_170_repos_search_the_account_check_and_a_write_that_is_not_built_yet() {
    let b = bench();
    let repos = fresh(Gitlab.repos(&b.cx(), &ForgeReposParams { account: ACCOUNT.into(), page: 1, names: Vec::new() }, None).unwrap());
    assert_eq!((repos.repos.len(), repos.repos[0].full_name.as_str(), repos.repos[0].private, repos.repos[0].open_issues, repos.next_page), (1, REPO, true, Some(100), None));
    assert_eq!(repos.repos[0].open_pulls, None, "GitLab's project has no count of merge requests: it is asked for in the background (FRG-132)");
    assert_eq!(b.fake.requests(), ["GET /projects?membership=true&per_page=30&page=1&order_by=id&sort=asc"]);
    // a search names the project of each result by its path, found by the project's id (once for each project)
    let search = |kind| fresh(Gitlab.search(&b.cx(), &ForgeSearchParams { account: ACCOUNT.into(), query: "token\u{7}".into(), kind, page: 1 }, None).unwrap());
    let issues = search(Some(ForgeItemKind::Issue));
    issues.answer.validate().unwrap();
    assert!(issues.answer.items.len() == 30 && issues.answer.items.iter().all(|i| i.repo == REPO && i.kind == ForgeItemKind::Issue));
    assert_eq!(b.fake.requests()[1..], ["GET /search?scope=issues&search=token&per_page=30&page=1", "GET /projects/1"], "the control character is gone and the project was asked once");
    let both = search(None);
    assert!(both.answer.items.iter().any(|i| i.kind == ForgeItemKind::Pull) && both.answer.items.iter().any(|i| i.kind == ForgeItemKind::Issue));
    let commits = Gitlab.search(&b.cx(), &ForgeSearchParams { account: ACCOUNT.into(), query: "x".into(), kind: Some(ForgeItemKind::Commit), page: 1 }, None);
    assert!(matches!(commits, Err(ForgeError::Setup(_))), "only issues and merge requests are searched");
    let checked = Gitlab.check(&b.cx()).unwrap();
    assert_eq!((checked.login.as_str(), checked.name.as_str()), ("labowner", "Lab Owner"));
    assert!(checked.lines[0].contains("Lab Owner (labowner)") && checked.lines[1].contains("19.6.3") && checked.lines[1].contains("version 4") && checked.lines[2].contains("only reads"));
    b.fake.answer("/version", "{\"version\": \"15.0.1\"}");
    assert!(Gitlab.check(&b.cx()).unwrap().lines[1].contains("may differ"));
    let before_write = b.fake.requests().len();
    assert!(matches!(Gitlab.act(&b.cx(), &ForgeAction::Unknown), ForgeActResult::Refused { .. }));
    assert_eq!(b.fake.requests().len(), before_write, "a refusal sends nothing");
}

#[test]
fn frg_171_a_project_is_addressed_by_its_whole_path_in_one_encoded_part_and_the_id_is_never_the_name() {
    let b = bench();
    // nested groups: the slashes of the path are %2F, one path part
    let nested = list_params("group/sub/project", ForgeItemKind::Issue, 1);
    assert!(matches!(Gitlab.list(&b.cx(), &nested, None), Err(ForgeError::NotFound(_))), "the pretend GitLab has no such project");
    assert!(b.fake.requests()[0].starts_with("GET /projects/group%2Fsub%2Fproject/issues?"), "{:?}", b.fake.requests());
    assert_eq!(project("a.b_c~d-e/f"), "a.b_c~d-e%2Ff");
    assert_eq!(project("g/s/p"), "g%2Fs%2Fp");
    // what the views get is the path, not the number of the database
    let page = b.list(ForgeItemKind::Issue, 1);
    assert!(page.answer.items.iter().all(|i| i.repo == REPO && i.account == ACCOUNT));
    assert!(page.details.iter().all(|d| d.item.repo == REPO));
    // a favourite project is asked by its path, and a project that is gone is said to be missing
    let names = vec![REPO.to_string(), "gone/project".to_string()];
    let repos = fresh(Gitlab.repos(&b.cx(), &ForgeReposParams { account: ACCOUNT.into(), page: 1, names }, None).unwrap());
    assert_eq!(repos.repos.iter().map(|r| r.full_name.as_str()).collect::<Vec<_>>(), [REPO]);
    assert_eq!(repos.missing.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["gone/project"]);
    assert!(b.fake.requests().ends_with(&["GET /projects/labowner%2Fforge-lab".to_string(), "GET /projects/gone%2Fproject".to_string()]));
    // an item is named by digits and a commit by hex: nothing else reaches a path
    for bad in ["", "1/2", "../x", "12345678901234", "1?x"] {
        assert!(matches!(Gitlab.detail(&b.cx(), &item_params(ForgeItemKind::Issue, bad), None), Err(ForgeError::Setup(_))), "{bad:?}");
    }
    assert!(matches!(Gitlab.detail(&b.cx(), &item_params(ForgeItemKind::Commit, "zz/../"), None), Err(ForgeError::Setup(_))));
}

#[test]
fn frg_172_a_list_sends_per_page_follows_x_next_page_and_reports_x_total() {
    let b = bench();
    let mut seen = Vec::new();
    for page in 1..=4 {
        let listed = b.list(ForgeItemKind::Issue, page);
        seen.push((listed.answer.items.len(), listed.answer.next_page, listed.answer.total));
    }
    assert_eq!(seen, [(30, Some(2), Some(100)), (30, Some(3), Some(100)), (30, Some(4), Some(100)), (10, None, Some(100))], "the next page is X-Next-Page, empty on the last page");
    assert!(b.fake.requests().iter().enumerate().all(|(i, r)| r.contains("per_page=30") && r.contains(&format!("page={}", i + 1))));
    // a page of the index asks for 100
    let mut index = list_params(REPO, ForgeItemKind::Issue, 1);
    index.per_page = 100;
    fresh(Gitlab.list(&b.cx(), &index, None).unwrap());
    assert!(b.fake.requests()[4].contains("per_page=100"));
    // without X-Next-Page the Link and then the short page say it
    b.fake.answer("/projects/labowner%2Fforge-lab/repository/commits", &serde_json::to_string(&vec![json!({"id": "abcd1234"}); 30]).unwrap());
    let full = b.list(ForgeItemKind::Commit, 1);
    assert_eq!((full.answer.next_page, full.answer.total), (Some(2), None), "a full page and no header: there may be more");
    b.fake.answer("/projects/labowner%2Fforge-lab/repository/commits", "[{\"id\": \"abcd1234\"}]");
    assert_eq!(b.list(ForgeItemKind::Commit, 1).answer.next_page, None);
    // the comments are paged the same way: 35 notes are two pages
    let first = b.comments(ForgeItemKind::Issue, "20", 1);
    let last = b.comments(ForgeItemKind::Issue, "20", 2);
    assert_eq!((first.comments.len(), first.next_page, last.comments.len(), last.next_page), (30, Some(2), 5, None));
}

// spec: FRG-178
#[test]
fn frg_178_the_list_filters_go_to_gitlabs_own_parameters_and_a_merge_request_list_sends_no_review_filter() {
    let b = bench();
    let mut issues = list_params(REPO, ForgeItemKind::Issue, 1);
    issues.filter =
        ForgeListFilter { branch: None, state: ForgeStateFilter::Closed, mine: true, assigned: true, review_requested: false, labels: vec!["bug".into(), "a b".into()], label_join: ForgeLabelJoin::And, query: "tok\u{7}en ".into() };
    let _ = Gitlab.list(&b.cx(), &issues, None);
    let mut pulls = list_params(REPO, ForgeItemKind::Pull, 1);
    pulls.filter = ForgeListFilter { state: ForgeStateFilter::All, assigned: true, review_requested: true, ..ForgeListFilter::default() };
    let _ = Gitlab.list(&b.cx(), &pulls, None);
    let sent = b.fake.requests();
    assert_eq!(
        sent[0], "GET /projects/labowner%2Fforge-lab/issues?state=closed&per_page=30&page=1&order_by=updated_at&sort=desc&with_labels_details=true&labels=bug%2Ca%20b&search=token&scope=created_by_me",
        "the person's own items win over the assigned ones: GitLab has one scope"
    );
    assert_eq!(sent[1], "GET /projects/labowner%2Fforge-lab/merge_requests?state=all&per_page=30&page=1&order_by=updated_at&sort=desc&with_labels_details=true&scope=assigned_to_me", "no review filter is sent");
}

#[test]
fn frg_173_a_refresh_sends_the_etag_and_a_304_keeps_the_entry_while_changed_data_has_a_new_one() {
    let b = bench();
    let p = list_params(REPO, ForgeItemKind::Issue, 1);
    let Fetch::Fresh { etag, .. } = Gitlab.list(&b.cx(), &p, None).unwrap() else { panic!("fresh") };
    let etag = etag.expect("GitLab sends an ETag");
    assert!(etag.starts_with("W/\""), "a weak one: {etag}");
    assert_eq!(Gitlab.list(&b.cx(), &p, Some(&etag)).unwrap(), Fetch::NotModified);
    let sent = b.fake.headers();
    assert!(!sent[0].iter().any(|(n, _)| n.eq_ignore_ascii_case("if-none-match")), "the first ask has no validator");
    assert!(sent[1].iter().any(|(n, v)| n == "If-None-Match" && *v == etag), "the second sends the ETag it has");
    assert_eq!(b.fake.total(), 2, "one request each, the 304 is no extra work");
    // every kind of read takes it: an item, its notes, the runs and the statuses
    let one = Gitlab.detail(&b.cx(), &item_params(ForgeItemKind::Issue, "3"), None).unwrap();
    let Fetch::Fresh { etag: Some(e3), .. } = one else { panic!("fresh with an ETag") };
    assert_eq!(Gitlab.detail(&b.cx(), &item_params(ForgeItemKind::Issue, "3"), Some(&e3)).unwrap(), Fetch::NotModified);
    let st = ForgeStatusesParams { account: ACCOUNT.into(), repo: REPO.into(), sha: HEAD_SHA.into(), page: 0 };
    let Fetch::Fresh { etag: Some(es), .. } = Gitlab.statuses(&b.cx(), &st, None).unwrap() else { panic!("fresh with an ETag") };
    assert_eq!(Gitlab.statuses(&b.cx(), &st, Some(&es)).unwrap(), Fetch::NotModified);
    // changed data: the ETag no longer matches and the new answer comes with its own
    b.fake.answer("/projects/labowner%2Fforge-lab/issues", "[]");
    let Fetch::Fresh { value, etag: new } = Gitlab.list(&b.cx(), &p, Some(&etag)).unwrap() else { panic!("changed data is not a 304") };
    assert!(value.answer.items.is_empty() && new.is_some_and(|n| n != etag));
}

// spec: FRG-021
#[test]
fn frg_174_ci_is_the_statuses_of_a_commit_and_the_pipelines_and_a_posted_status_shows_as_a_pipeline() {
    let b = bench();
    let st = fresh(Gitlab.statuses(&b.cx(), &ForgeStatusesParams { account: ACCOUNT.into(), repo: REPO.into(), sha: HEAD_SHA.into(), page: 0 }, None).unwrap());
    st.validate().unwrap();
    assert_eq!(st.statuses.iter().map(|s| (s.context.as_str(), s.ci, s.description.as_str())).collect::<Vec<_>>(), [("lab/build", ForgeCiState::Running, "build 0"), ("lab/lint", ForgeCiState::Success, "lint")]);
    assert_eq!(st.state, ForgeCiState::Pending, "one is still running");
    assert_eq!(b.fake.requests(), [format!("GET /projects/labowner%2Fforge-lab/repository/commits/{HEAD_SHA}/statuses?per_page=100")]);
    let runs = fresh(Gitlab.runs(&b.cx(), &ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: Some("feature-1".into()), page: 1 }, None).unwrap());
    runs.validate().unwrap();
    assert_eq!(runs.runs.len(), 20);
    let (newest, failed) = (&runs.runs[0], runs.runs.iter().find(|r| r.id == "18").unwrap());
    assert_eq!((newest.id.as_str(), newest.name.as_str(), newest.branch.as_str(), newest.event.as_str(), newest.status), ("20", "Pipeline #20", "feature-1", "external", ForgeCiState::Success));
    assert_eq!(failed.status, ForgeCiState::Failure);
    assert!(newest.url.ends_with("/-/pipelines/20") && newest.started == "2026-12-14T15:55:08.784Z");
    assert!(b.fake.requests()[1].starts_with("GET /projects/labowner%2Fforge-lab/pipelines?per_page=30&page=1&order_by=updated_at&sort=desc&ref=feature-1"));
    // the list view of the runs, and the pipeline of the posted statuses with its jobs
    let rows = b.list(ForgeItemKind::Run, 1);
    rows.answer.validate().unwrap();
    assert_eq!((rows.answer.items.len(), rows.answer.items[0].ci, rows.answer.items[0].base.as_deref()), (20, ForgeCiState::Success, Some("feature-1")));
    b.fake
        .answer("/projects/labowner%2Fforge-lab/pipelines/1/jobs", &json!([{"name": "build", "status": "success", "web_url": "https://gitlab.example/labowner/forge-lab/-/jobs/7"}, {"name": "test\u{202e}", "status": "failed"}]).to_string());
    let pipeline = fresh(Gitlab.run(&b.cx(), &shale_source_protocol::ForgeRunParams { account: ACCOUNT.into(), repo: REPO.into(), id: "1".into(), page: 0 }, None).unwrap());
    pipeline.validate().unwrap();
    let (run, jobs) = (&pipeline.run, &pipeline.run.jobs);
    assert_eq!((run.id.as_str(), run.status, run.sha.as_str(), run.duration_s), ("1", ForgeCiState::Running, "81c708a5b8cee4a123da89ccea5a3cd50c1a0071", None));
    assert_eq!(jobs.iter().map(|j| (j.name.as_str(), j.ci, j.url.as_str())).collect::<Vec<_>>(), [("build", ForgeCiState::Success, "https://gitlab.example/labowner/forge-lab/-/jobs/7"), ("test", ForgeCiState::Failure, "")]);
    // the detail of a run is asked with forge/run, no longer with forge/item
    assert!(matches!(Gitlab.detail(&b.cx(), &item_params(ForgeItemKind::Run, "1"), None), Err(ForgeError::NotBuilt(_))));
    // a project without CI has no runs, not an error (FRG-021)
    b.fake.fail("/pipelines", 403);
    let none = fresh(Gitlab.runs(&b.cx(), &ForgeRunsParams { account: ACCOUNT.into(), repo: REPO.into(), branch: None, page: 1 }, None).unwrap());
    assert!(none.runs.is_empty());
    // the state of a commit as a whole
    assert_eq!(map::combined(&[]), ForgeCiState::None);
    assert_eq!(map::ci_of_status("canceled"), ForgeCiState::Cancelled);
    assert_eq!(map::ci_of_status("manual"), ForgeCiState::Pending);
    assert_eq!(map::ci_of_status("surprise"), ForgeCiState::Unknown);
}

// spec: FRG-177
#[test]
fn frg_175_notes_gitlab_wrote_itself_are_no_comments_and_the_people_s_comments_keep_their_order_and_places() {
    let b = bench();
    let first = b.comments(ForgeItemKind::Issue, "20", 1);
    first.comments.iter().for_each(|c| c.check().unwrap());
    assert_eq!((first.comments[0].id.as_str(), first.comments[0].author.as_ref().map(|a| a.login.as_str()), first.comments[0].created.as_str()), ("59", Some("labowner"), "2026-12-14T15:54:47.886Z"));
    assert_eq!(first.comments[0].url, "https://gitlab.example/labowner/forge-lab/-/issues/20#note_59");
    assert_eq!(b.fake.requests()[0], "GET /projects/labowner%2Fforge-lab/issues/20/notes?per_page=30&page=1&sort=asc&order_by=created_at");
    let notes = json!([
        {"id": 1, "body": "closed", "system": true, "created_at": "2026-12-14T10:00:00Z", "author": {"username": "a"}},
        {"id": 2, "body": "my words", "system": false, "created_at": "2026-12-14T10:01:00Z", "author": {"username": "a"}},
        {"id": 3, "body": "changed the description", "system": true},
        {"body": "a note without an id"},
        {"id": 5, "body": "after", "created_at": "2026-12-14T10:05:00Z"}
    ]);
    b.fake.answer("/projects/labowner%2Fforge-lab/merge_requests/5/notes", &notes.to_string());
    let mr = b.comments(ForgeItemKind::Pull, "5", 1);
    assert_eq!(mr.comments.iter().map(|c| (c.id.as_str(), c.body_markdown.as_str())).collect::<Vec<_>>(), [("2", "my words"), ("5", "after")]);
    assert!(mr.comments[0].url.ends_with("/-/merge_requests/5#note_2"));
    assert_eq!(mr.next_page, None, "the system notes still count for the short page");
    // the count of an item is GitLab's own `user_notes_count`, which leaves the system notes out as well
    assert_eq!(b.detail(ForgeItemKind::Issue, "20").item.comment_count, 35);
    // the reactions of an issue are its award emoji, counted per kind
    let awards = json!([{"name": "thumbsup"}, {"name": "thumbsup"}, {"name": "tada"}, {"name": "rocket"}, {"name": "smile"}, {"name": "unicorn\u{202e}"}]);
    b.fake.answer("/projects/labowner%2Fforge-lab/issues/20/award_emoji", &awards.to_string());
    let reactions = b.detail(ForgeItemKind::Issue, "20").reactions;
    assert_eq!(reactions.iter().map(|r| (r.content.as_str(), r.count)).collect::<Vec<_>>(), [("+1", 2), ("hooray", 1), ("rocket", 1), ("laugh", 1), ("unicorn", 1)]);
    b.fake.fail("/award_emoji", 404);
    assert!(b.detail(ForgeItemKind::Issue, "20").reactions.is_empty(), "an issue without a readable list of emoji has no reactions, and is still opened");
    // comments of a commit have no id: the page and the place name them
    b.fake.answer(&format!("/projects/labowner%2Fforge-lab/repository/commits/{HEAD_SHA}/comments"), &json!([{"note": "looks fine", "author": {"username": "a"}, "created_at": "2026-12-14T10:00:00Z"}]).to_string());
    let on_commit = b.comments(ForgeItemKind::Commit, HEAD_SHA, 1);
    assert_eq!((on_commit.comments[0].id.as_str(), on_commit.comments[0].body_markdown.as_str()), ("c1-0", "looks fine"));
}

#[test]
fn frg_176_a_gitlab_below_a_path_is_asked_below_that_path_and_a_certificate_that_is_not_trusted_is_said_in_words() {
    let b = bench_below("/gitlab");
    assert_eq!(b.account.api, "https://gitlab.example/gitlab/api/v4");
    let page = b.list(ForgeItemKind::Issue, 1);
    assert_eq!(page.answer.items.len(), 30);
    let notes = b.comments(ForgeItemKind::Issue, "20", 1);
    assert_eq!(notes.comments[0].url, "https://gitlab.example/gitlab/labowner/forge-lab/-/issues/20#note_59", "the links of the pages are below the path too");
    assert!(b.fake.requests().iter().all(|r| r.starts_with("GET /projects/")), "{:?}", b.fake.requests());
    // a host that is not the account's own is not reached
    let other = Bench { fake: Arc::new(FakeGitlab::new("")), ..bench_below("/gitlab") };
    assert!(matches!(Gitlab.list(&other.cx(), &list_params(REPO, ForgeItemKind::Issue, 1), None), Err(ForgeError::Network(_))));
    // the system's trust store decides: the host says why in its words, and the add-on shows them and does not try again
    struct Untrusted(std::sync::atomic::AtomicUsize);
    impl Net for Untrusted {
        fn http(&self, _: &HttpRequest) -> Result<HttpResponse, RpcError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(RpcError::new(INTERNAL_ERROR, "could not reach the server: the certificate is not trusted"))
        }
        fn notify(&self, _: &str, _: serde_json::Value) {}
        fn wait(&self, _: std::time::Duration) {}
    }
    let net = Untrusted(Default::default());
    let cx = Cx { net: &net, client: &b.client, account: &b.account };
    let e = Gitlab.list(&cx, &list_params(REPO, ForgeItemKind::Issue, 1), None).unwrap_err();
    assert!(matches!(&e, ForgeError::Network(m) if m.contains("certificate")), "{e}");
    assert_eq!(net.0.load(std::sync::atomic::Ordering::SeqCst), 1, "a certificate error is final");
}

// spec: FRG-179
#[test]
fn frg_110_the_hostile_items_of_the_lab_project_pass_through_whole_and_inert_with_their_one_line_fields_cleaned() {
    let b = bench();
    let last = b.list(ForgeItemKind::Issue, 4);
    last.answer.validate().unwrap();
    let bidi = last.answer.items.iter().find(|i| i.id == "5").unwrap();
    assert_eq!(bidi.title, "Hostile: bidi exe.txt and zerowidth", "the bidi override and the zero-width character are gone");
    let vault = last.answer.items.iter().find(|i| i.id == "4").unwrap();
    assert!(vault.title.contains("[[secret note]]") && vault.title.contains("![[embed.png]]"), "the host's neutralise handles the text, the helper keeps it");
    let script = b.detail(ForgeItemKind::Issue, "3");
    assert_eq!(script.item.title, "Hostile: raw HTML <script>alert(1)</script>");
    assert!(script.body_markdown.contains("<script>alert(1)</script>") && script.body_markdown.contains("<details>"), "raw HTML is passed as text for the host to show as text");
    let huge = b.detail(ForgeItemKind::Issue, "6");
    huge.check().unwrap();
    assert!(huge.body_markdown.len() > 60_000 && !huge.body_truncated, "the 60 KB body passes whole");
    // hostile words in the people, the labels, the branches and the notes of a page are cleaned too
    let hostile = json!([{"iid": 9, "title": "t\u{7}\u{202e}x", "state": "opened", "labels": ["l\u{200b}\u{202e}ab", {"name": "o", "color": "red\u{7}"}], "assignees": [{"username": "u\u{202e}v", "avatar_url": "javascript:alert(1)"}],
        "author": {"username": "x\u{7}y", "name": "Evil\u{202e}"}, "web_url": "file:///etc/passwd", "updated_at": "yesterday", "source_branch": "b\u{202e}c", "target_branch": "main"}]);
    b.fake.answer("/projects/labowner%2Fforge-lab/merge_requests", &hostile.to_string());
    let page = b.list(ForgeItemKind::Pull, 1);
    page.answer.validate().unwrap();
    let it = &page.answer.items[0];
    assert_eq!((it.title.as_str(), it.labels[0].name.as_str(), it.labels[1].colour.as_str(), it.head.as_deref()), ("tx", "lab", "", Some("bc")));
    assert_eq!((it.author.as_ref().map(|a| a.login.as_str()), it.assignees[0].login.as_str(), it.assignees[0].avatar_url.as_str(), it.url.as_str(), it.updated.as_str()), (Some("xy"), "uv", "", "", ""));
}

// spec: FRG-179
#[test]
fn frg_011_a_throttled_gitlab_is_asked_again_after_its_retry_after_and_never_waited_for_in_real_time() {
    let b = bench();
    b.fake.throttle(2);
    let page = b.list(ForgeItemKind::Issue, 1);
    assert_eq!(page.answer.items.len(), 30);
    assert_eq!(b.fake.total(), 3, "two refusals and the answer");
    assert_eq!(b.fake.waits().len(), 2, "the waits were recorded, not slept");
}

// spec: FRG-179
#[test]
fn frg_005_no_request_of_a_read_session_carries_a_login_and_the_session_holds_no_token_shaped_text() {
    let b = bench();
    b.list(ForgeItemKind::Issue, 1);
    b.list(ForgeItemKind::Pull, 1);
    b.list(ForgeItemKind::Commit, 1);
    b.list(ForgeItemKind::Run, 1);
    b.detail(ForgeItemKind::Issue, "20");
    b.comments(ForgeItemKind::Issue, "20", 1);
    Gitlab.check(&b.cx()).unwrap();
    let sent = b.fake.headers();
    assert!(sent.len() >= 9 && sent.iter().flatten().all(|(n, _)| !["authorization", "private-token", "cookie", "job-token", "deploy-token"].contains(&n.to_ascii_lowercase().as_str())), "the host adds the login, the add-on has none");
    let everything = format!("{:?} {:?} {:?}", b.fake.requests(), sent, b.account);
    assert!(!everything.contains("glpat-") && !everything.contains("Bearer") && !everything.contains("127.0.0.1"), "{everything:.200}");
}

/// An engine with a manual executor over the pretend GitLab, with one account `gl`.
fn gitlab_engine(fake: &Arc<FakeGitlab>) -> (Arc<crate::engine::Engine>, Arc<dyn Net>) {
    let engine = crate::engine::Engine::new(crate::engine::Config { clock: Arc::new(ManualClock::new(START_MS)), exec: crate::exec::Exec::manual(), limits: crate::cache::Limits::default() });
    engine.set_account(AccountConfig::from_record(ACCOUNT, &record(HOST, "gitlab")).expect("a GitLab account"));
    let net: Arc<dyn Net> = fake.clone();
    (engine, net)
}

fn favourite(engine: &Arc<crate::engine::Engine>) {
    let mut chosen = AccountConfig::from_record(ACCOUNT, &record(HOST, "gitlab")).expect("a GitLab account");
    chosen.repos = vec![REPO.into()];
    engine.set_account(chosen);
}

fn repos_of(engine: &Arc<crate::engine::Engine>, net: &Arc<dyn Net>) -> ForgeReposAnswer {
    engine.repos(net, ForgeReposParams { account: ACCOUNT.into(), page: 1, names: Vec::new() }).unwrap()
}

// spec: FRG-132
#[test]
fn frg_132_gitlab_merge_requests_are_counted_in_the_background_by_a_list_of_one_a_page_and_its_last_page() {
    for open in [0, 1, 137] {
        let fake = Arc::new(FakeGitlab::new(""));
        fake.open_merge_requests(open);
        let (engine, net) = gitlab_engine(&fake);
        favourite(&engine);
        let first = repos_of(&engine, &net);
        assert_eq!((first.repos[0].open_issues, first.repos[0].open_pulls), (Some(100), None), "the project's own count is issues only; the merge requests come after the list");
        assert_eq!((fake.total(), engine.exec().pending()), (1, 1));
        engine.exec().run_pending();
        assert_eq!(fake.requests()[1..], ["GET /projects/labowner%2Fforge-lab/merge_requests?state=opened&per_page=1"], "one request, and it is a plain GET");
        let counted = repos_of(&engine, &net);
        assert_eq!((counted.repos[0].open_issues, counted.repos[0].open_pulls), (Some(100), Some(u32::try_from(open).unwrap())), "{open} open merge requests");
        assert_eq!(fake.total(), 2, "the second answer is the cache's");
    }
}

// spec: FRG-132
#[test]
fn frg_132_a_gitlab_that_names_no_last_page_leaves_the_merge_requests_not_known_and_a_refusal_does_too() {
    let fake = Arc::new(FakeGitlab::new(""));
    fake.open_merge_requests(137);
    fake.hide_last_page();
    let (engine, net) = gitlab_engine(&fake);
    favourite(&engine);
    repos_of(&engine, &net);
    engine.exec().run_pending();
    let counted = repos_of(&engine, &net);
    assert_eq!((counted.repos[0].open_issues, counted.repos[0].open_pulls), (Some(100), None), "a next page and no last page: no total, so no guess");
    let fake = Arc::new(FakeGitlab::new(""));
    fake.fail("merge_requests", 403);
    let (engine, net) = gitlab_engine(&fake);
    favourite(&engine);
    repos_of(&engine, &net);
    engine.exec().run_pending();
    let refused = repos_of(&engine, &net);
    assert_eq!((refused.repos.len(), refused.repos[0].open_pulls), (1, None), "a refused count is not an error of the list");
}

// spec: FRG-231, FRG-230
#[test]
fn frg_231_a_pipeline_without_readable_jobs_is_the_pipeline_alone_a_finished_one_has_a_duration_and_a_merge_request_has_its_sha() {
    let b = bench();
    let params = |id: &str| shale_source_protocol::ForgeRunParams { account: ACCOUNT.into(), repo: REPO.into(), id: id.into(), page: 0 };
    // the jobs of a pipeline the token may not read (403): the pipeline alone
    b.fake.fail("/pipelines/1/jobs", 403);
    let alone = fresh(Gitlab.run(&b.cx(), &params("1"), None).unwrap());
    assert!(alone.run.jobs.is_empty() && alone.run.status == ForgeCiState::Running);
    // a finished pipeline: GitLab's own `duration`, else the time from its start to its last change (not recorded: built from the documented field names)
    let done = json!({"id": 5, "sha": "94b36fa8ac4479da1a77d120a7ffad24d84077ee", "ref": "main", "status": "success", "source": "push", "created_at": "2026-12-14T10:00:00.000Z", "updated_at": "2026-12-14T10:01:40.000Z", "duration": 61, "web_url": "https://gitlab.example/labowner/forge-lab/-/pipelines/5"});
    let derived = json!({"id": 6, "sha": "94b36fa8ac4479da1a77d120a7ffad24d84077ee", "ref": "main", "status": "failed", "source": "push", "created_at": "2026-12-14T10:00:00.000Z", "updated_at": "2026-12-14T10:01:40.000Z"});
    for (id, body, want) in [("5", &done, Some(61)), ("6", &derived, Some(100))] {
        b.fake.answer(&format!("/projects/labowner%2Fforge-lab/pipelines/{id}"), &body.to_string());
        assert_eq!(fresh(Gitlab.run(&b.cx(), &params(id), None).unwrap()).run.duration_s, want, "{id}");
    }
    // a malformed id is refused without a request
    let before = b.fake.total();
    assert!(matches!(Gitlab.run(&b.cx(), &params("1/../2"), None), Err(ForgeError::Setup(_))));
    assert_eq!(b.fake.total(), before);
    // a merge request has the sha of its head, and a hostile one is none
    let mrs = json!([{"iid": 1, "title": "a", "state": "opened", "sha": "ABCDEF0123456789", "source_branch": "a", "target_branch": "main"}, {"iid": 2, "title": "b", "state": "opened", "sha": "../x"}]);
    b.fake.answer("/projects/labowner%2Fforge-lab/merge_requests?state=opened&per_page=30&page=1&order_by=updated_at&sort=desc&with_labels_details=true", &mrs.to_string());
    let items = b.list(ForgeItemKind::Pull, 1).answer.items;
    assert_eq!((items[0].head_sha.as_deref(), items[1].head_sha.as_deref()), (Some("abcdef0123456789"), None));
}

#[test]
fn frg_245_commit_history_uses_the_selected_gitlab_ref_on_later_pages() {
    let b = bench();
    let mut p = list_params(REPO, ForgeItemKind::Commit, 2);
    p.filter.branch = Some("release/v2".into());
    Gitlab.list(&b.cx(), &p, None).unwrap();
    assert!(b.fake.requests()[0].ends_with("/repository/commits?per_page=30&page=2&ref_name=release%2Fv2"));
}

// spec: FRG-142
#[test]
fn frg_142_any_label_merges_sorted_queries_across_pages_without_skipping_or_repeating_matches() {
    let b = bench();
    let item = |n: u32, labels: &[&str]| json!({"iid": n, "title": format!("Issue {n}"), "state": "opened", "labels": labels, "updated_at": format!("2026-12-01T10:00:{n:02}Z"), "author": {"username": "ada"}});
    let target = |label: &str, page| format!("/projects/labowner%2Fforge-lab/issues?state=opened&per_page=2&page={page}&order_by=updated_at&sort=desc&with_labels_details=true&labels={label}");
    let both = &["bug", "ui"];
    for (label, page, rows) in [
        ("bug", 1, json!([item(9, both), item(7, both)])),
        ("bug", 2, json!([item(5, &["bug"]), item(4, &["bug"])])),
        ("bug", 3, json!([])),
        ("ui", 1, json!([item(9, both), item(8, &["ui"])])),
        ("ui", 2, json!([item(7, both), item(6, &["ui"])])),
        ("ui", 3, json!([])),
    ] {
        b.fake.answer(&target(label, page), &rows.to_string());
    }
    let mut p = list_params(REPO, ForgeItemKind::Issue, 1);
    p.per_page = 2;
    p.filter.labels = vec!["bug".into(), "ui".into()];
    for (page, ids, next_page) in [(1, ["9", "8"], Some(2)), (2, ["7", "6"], Some(3)), (3, ["5", "4"], None)] {
        p.page = page;
        let answer = fresh(Gitlab.list(&b.cx(), &p, None).unwrap()).answer;
        assert_eq!(answer.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ids);
        assert_eq!((answer.next_page, answer.total, answer.approximate), (next_page, None, true));
        answer.validate().unwrap();
        if page == 1 {
            assert_eq!(b.fake.requests(), [format!("GET {}", target("bug", 1)), format!("GET {}", target("ui", 1)), format!("GET {}", target("ui", 2))]);
        }
    }
}

// spec: FRG-142
#[test]
fn frg_142_any_label_stops_a_stream_on_a_repeated_or_empty_page() {
    let b = bench();
    let item = |n: u32, title: &str| json!({"iid": n, "title": title, "state": "opened", "labels": ["bug"], "updated_at": format!("2026-12-01T10:00:{n:02}Z")});
    let target = |label: &str, page| format!("/projects/labowner%2Fforge-lab/issues?state=opened&per_page=2&page={page}&order_by=updated_at&sort=desc&with_labels_details=true&labels={label}");
    b.fake.answer(&target("bug", 1), &json!([item(9, "First"), item(8, "Second")]).to_string());
    b.fake.answer(&target("bug", 2), &json!([item(9, "Changed title"), item(8, "Second")]).to_string());
    b.fake.answer_with_headers(&target("ui", 1), "[]", vec![Header { name: "X-Next-Page".into(), value: "2".into() }]);
    // End the fake query if the client follows either misleading next page.
    b.fake.answer(&target("bug", 3), "[]");
    b.fake.answer(&target("ui", 2), "[]");

    let mut p = list_params(REPO, ForgeItemKind::Issue, 1);
    p.per_page = 2;
    p.filter.labels = vec!["bug".into(), "ui".into()];
    let answer = fresh(Gitlab.list(&b.cx(), &p, None).unwrap()).answer;
    assert_eq!(answer.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["9", "8"]);
    assert_eq!(answer.next_page, None);
    assert_eq!(b.fake.requests(), [format!("GET {}", target("bug", 1)), format!("GET {}", target("ui", 1)), format!("GET {}", target("bug", 2))]);
}

// spec: FRG-142
#[test]
fn frg_142_all_labels_and_one_label_use_gitlabs_native_labels_parameter() {
    let b = bench();
    let base = "/projects/labowner%2Fforge-lab/issues?state=opened&per_page=30&page=1&order_by=updated_at&sort=desc&with_labels_details=true";
    let target = format!("{base}&labels=bug%2Cui");
    let row = json!({"iid": 4, "title": "Both labels", "state": "opened", "labels": ["bug", "ui"]});
    b.fake.answer(&target, &json!([row]).to_string());
    let mut p = list_params(REPO, ForgeItemKind::Issue, 1);
    p.filter.labels = vec!["bug".into(), "ui".into()];
    p.filter.label_join = ForgeLabelJoin::And;
    let answer = fresh(Gitlab.list(&b.cx(), &p, None).unwrap()).answer;
    assert_eq!(answer.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["4"]);
    assert!(!answer.approximate);
    assert_eq!(b.fake.requests(), [format!("GET {target}")]);
    p.filter.labels.pop();
    p.filter.label_join = ForgeLabelJoin::Or;
    let answer = fresh(Gitlab.list(&b.cx(), &p, None).unwrap()).answer;
    assert!(!answer.approximate);
    assert_eq!(b.fake.requests()[1], format!("GET {base}&labels=bug"));
}

// spec: FRG-291, FRG-292
#[test]
fn frg_291_a_full_page_of_projects_in_subgroups_has_a_next_one_and_a_favourite_beyond_it_is_asked_by_name() {
    let mut b = bench();
    b.account.repos = vec![REPO.to_string()];
    let rows: Vec<serde_json::Value> = (0..30).map(|n| json!({"path_with_namespace": format!("group/sub/deeper/project-{n:02}"), "visibility": "private"})).collect();
    b.fake.answer("/projects", &serde_json::to_string(&rows).unwrap());
    let ask = |page, names| fresh(Gitlab.repos(&b.cx(), &ForgeReposParams { account: ACCOUNT.into(), page, names }, None).unwrap());
    let first = ask(1, Vec::new());
    first.validate().unwrap();
    assert_eq!((first.repos.len(), first.next_page), (30, Some(2)), "the list of an account with a favourite is the whole list, page by page");
    assert_eq!(first.repos[29].full_name, "group/sub/deeper/project-29", "the subgroups are the parts of the path");
    ask(2, Vec::new());
    assert_eq!(b.fake.requests()[1], "GET /projects?membership=true&per_page=30&page=2&order_by=id&sort=asc");
    let named = ask(1, vec![REPO.to_string()]);
    assert_eq!(named.repos.iter().map(|r| r.full_name.as_str()).collect::<Vec<_>>(), [REPO], "it is on none of those pages");
}

// spec: FRG-310
#[test]
fn frg_310_gitlab_is_sent_several_words_as_typed() {
    let b = bench();
    Gitlab.search(&b.cx(), &ForgeSearchParams { account: ACCOUNT.into(), query: "tree \"side bar\"".into(), kind: Some(ForgeItemKind::Issue), page: 1 }, None).unwrap();
    assert_eq!(b.fake.requests()[0], "GET /search?scope=issues&search=tree%20%22side%20bar%22&per_page=30&page=1");
}
