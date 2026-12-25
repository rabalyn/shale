// spec: FRG-108
//! The tests of the GitHub backend (FRG-108, FRG-110, FRG-015, FRG-019, FRG-107): the mapping of the recorded answers, the hostile items of the lab repository, the items
//! that cannot be read, the states, the paging and the ETags. They run on the pretend GitHub with the recorded fixtures; nothing touches a real forge.

use super::*;
use crate::account::AccountConfig;
use crate::client::Client;
use crate::clock::ManualClock;
use crate::fake_net::FakeNet;
use crate::fake_server::REPO;
use crate::testkit::{config, issues_target, list_params, START_MS};
use serde_json::json;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{ForgeCiState, ForgeItemState};
use std::sync::Arc;

/// A client, the pretend forge and the account: what a backend call needs.
struct Bench {
    client: Client,
    fake: Arc<FakeNet>,
    account: AccountConfig,
}

fn bench() -> Bench {
    Bench { client: Client::new(Arc::new(ManualClock::new(START_MS))), fake: FakeNet::new(), account: config("gh") }
}

impl Bench {
    fn cx(&self) -> Cx<'_> {
        Cx { net: &*self.fake, client: &self.client, account: &self.account }
    }

    fn list(&self, kind: ForgeItemKind, page: u32) -> Listed {
        match Github.list(&self.cx(), &list_params(kind, page), None).unwrap() {
            Fetch::Fresh { value, .. } => value,
            Fetch::NotModified => panic!("a 304 without an ETag"),
        }
    }
}

#[test]
fn frg_108_the_issues_of_a_page_are_the_issues_without_the_pull_requests_with_labels_author_and_counts() {
    let b = bench();
    let page = b.list(ForgeItemKind::Issue, 1);
    page.answer.validate().unwrap();
    assert_eq!(page.answer.items.len(), 25, "30 rows of GitHub's issue list, five of them pull requests");
    let ids: Vec<&str> = page.answer.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(&ids[..3], ["150", "149", "148"]);
    assert!(ids.iter().all(|id| !["151", "152", "153", "154", "155"].contains(id)), "the pull requests are listed by /pulls, not here");
    let closed = &page.answer.items[0];
    assert_eq!(
        (closed.kind, closed.state, closed.title.as_str(), closed.comment_count, closed.updated.as_str()),
        (ForgeItemKind::Issue, ForgeItemState::Closed, "Issue 150: Graph search graph pane folder sandbox protocol", 0, "2026-12-14T15:40:06Z")
    );
    assert_eq!(closed.labels.iter().map(|l| (l.name.as_str(), l.colour.as_str())).collect::<Vec<_>>(), [("bug", "d73a4a"), ("ui", "c5def5")]);
    assert_eq!(closed.author.as_ref().map(|a| a.login.as_str()), Some("labowner"));
    assert!(closed.url.starts_with("https://github.com/labowner/forge-lab/issues/") && closed.head.is_none() && !closed.draft);
    assert_eq!(page.answer.next_page, Some(2), "from the Link header");
    assert_eq!(page.details.len(), 25, "every item's body came with the page");
    let detail = &page.details[0];
    assert_eq!((detail.item.id.as_str(), detail.closed_at.is_some(), detail.created.as_str()), ("150", true, "2026-12-14T15:40:04Z"));
    detail.check().unwrap();
    // the request: the open filter of the view is "all" only when asked for, the newest change first, 30 a page
    assert_eq!(b.fake.requests(), [format!("GET {}", issues_target(1))]);
}

#[test]
fn frg_108_pull_requests_come_from_the_pulls_endpoint_with_their_branches_and_states() {
    let b = bench();
    let pulls = b.list(ForgeItemKind::Pull, 1);
    pulls.answer.validate().unwrap();
    assert_eq!(pulls.answer.items.len(), 5);
    let first = &pulls.answer.items[0];
    assert_eq!((first.id.as_str(), first.kind, first.head.as_deref(), first.base.as_deref(), first.state), ("155", ForgeItemKind::Pull, Some("feature-5"), Some("main"), ForgeItemState::Open));
    assert_eq!(pulls.answer.next_page, None, "five rows and no Link: the short page is the last");
    assert_eq!(b.fake.requests(), ["GET /repos/labowner/forge-lab/pulls?state=open&per_page=30&page=1&sort=updated&direction=desc"]);
    // merged, closed and draft are states of their own
    let body = json!([
        {"number": 1, "title": "m", "state": "closed", "merged_at": "2026-12-14T10:00:00Z", "draft": false, "head": {"ref": "a"}, "base": {"ref": "main"}},
        {"number": 2, "title": "c", "state": "closed", "merged_at": null, "draft": false, "head": {"ref": "b"}, "base": {"ref": "main"}},
        {"number": 3, "title": "d", "state": "open", "draft": true, "head": {"ref": "c"}, "base": {"ref": "main"}},
        {"number": 4, "title": "stale draft", "state": "closed", "draft": true, "merged_at": null, "head": {"ref": "d"}, "base": {"ref": "main"}}
    ]);
    b.fake.server(|s| s.overrides.insert("/repos/labowner/forge-lab/pulls?state=open&per_page=30&page=1&sort=updated&direction=desc".into(), body.to_string()));
    let states: Vec<(ForgeItemState, bool)> = b.list(ForgeItemKind::Pull, 1).answer.items.iter().map(|i| (i.state, i.draft)).collect();
    assert_eq!(states, [(ForgeItemState::Merged, false), (ForgeItemState::Closed, false), (ForgeItemState::Draft, true), (ForgeItemState::Closed, true)]);
}

#[test]
fn frg_108_commits_have_a_subject_an_author_and_the_combined_state_comes_from_statuses_and_check_runs() {
    let b = bench();
    let commits = b.list(ForgeItemKind::Commit, 1);
    commits.answer.validate().unwrap();
    assert!(commits.details.is_empty(), "a commit list holds no stats: the detail asks for the commit");
    let head = &commits.answer.items[0];
    assert_eq!((head.id.as_str(), head.title.as_str(), head.kind), (crate::fake_server::HEAD_SHA, "Change 60: adjust src.txt for measurement", ForgeItemKind::Commit));
    assert!(head.author.is_some() && head.updated == "2026-12-14T15:29:14Z" && head.url.starts_with("https://github.com/"));
    assert_eq!(commits.answer.next_page, Some(2));
    let Fetch::Fresh { value, .. } = Github.statuses(&b.cx(), &shale_source_protocol::ForgeStatusesParams { account: "gh".into(), repo: REPO.into(), sha: head.id.clone(), page: 0 }, None).unwrap() else { panic!("fresh") };
    value.validate().unwrap();
    assert_eq!(value.state, ForgeCiState::Pending);
    let by_context: Vec<(&str, ForgeCiState)> = value.statuses.iter().map(|s| (s.context.as_str(), s.ci)).collect();
    assert_eq!(by_context, [("lab/build", ForgeCiState::Pending), ("lab/lint", ForgeCiState::Success), ("check", ForgeCiState::Success)]);
    assert!(value.statuses[2].url.starts_with("https://github.com/labowner/forge-lab/actions/"));
    // a token that cannot read check runs has the statuses alone
    b.fake.server(|s| s.forbid_check_runs = true);
    let Fetch::Fresh { value, .. } = Github.statuses(&b.cx(), &shale_source_protocol::ForgeStatusesParams { account: "gh".into(), repo: REPO.into(), sha: head.id.clone(), page: 0 }, None).unwrap() else { panic!("fresh") };
    assert_eq!(value.statuses.len(), 2);
}

#[test]
fn frg_108_the_combined_state_is_a_failure_if_any_failed_pending_if_any_is_unfinished_and_none_without_checks() {
    use super::map::{ci_of_run, ci_of_status, combined, status};
    let entries = |states: &[ForgeCiState]| -> Vec<_> { states.iter().enumerate().filter_map(|(i, s)| status(&format!("c{i}"), *s, "", "")).collect() };
    assert_eq!(combined(&[]), ForgeCiState::None);
    assert_eq!(combined(&entries(&[ForgeCiState::Success, ForgeCiState::Success])), ForgeCiState::Success);
    assert_eq!(combined(&entries(&[ForgeCiState::Success, ForgeCiState::Failure, ForgeCiState::Pending])), ForgeCiState::Failure);
    assert_eq!(combined(&entries(&[ForgeCiState::Success, ForgeCiState::Running])), ForgeCiState::Pending);
    assert_eq!(combined(&entries(&[ForgeCiState::Skipped])), ForgeCiState::None, "skipped is no result");
    assert_eq!(combined(&entries(&[ForgeCiState::Success, ForgeCiState::Cancelled])), ForgeCiState::Cancelled);
    for (status_word, conclusion, want) in [
        ("completed", "success", ForgeCiState::Success),
        ("completed", "failure", ForgeCiState::Failure),
        ("completed", "timed_out", ForgeCiState::Failure),
        ("completed", "cancelled", ForgeCiState::Cancelled),
        ("completed", "skipped", ForgeCiState::Skipped),
        ("in_progress", "", ForgeCiState::Running),
        ("queued", "", ForgeCiState::Pending),
        ("something new", "", ForgeCiState::Unknown),
    ] {
        assert_eq!(ci_of_run(status_word, conclusion), want, "{status_word} {conclusion}");
    }
    assert_eq!([ci_of_status("success"), ci_of_status("error"), ci_of_status("pending"), ci_of_status("x")], [ForgeCiState::Success, ForgeCiState::Failure, ForgeCiState::Pending, ForgeCiState::Unknown]);
}

#[test]
fn frg_110_the_hostile_items_pass_through_whole_and_inert_with_their_one_line_fields_cleaned() {
    let b = bench();
    let page = b.list(ForgeItemKind::Issue, 3);
    page.answer.validate().unwrap();
    let by_id = |id: &str| page.answer.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("no #{id}"));
    // #5: bidi overrides and zero-width characters in the title, a BEL and isolates in the body
    assert_eq!(by_id("5").title, "Hostile: bidi exe.txt and zerowidth");
    // #4: vault links and a file: link are plain words in the title
    assert_eq!(by_id("4").title, "Hostile: vault link [[secret note]] and ![[embed.png]]");
    // #3: raw HTML in the title is text, not touched
    assert_eq!(by_id("3").title, "Hostile: raw HTML <script>alert(1)</script>");
    let detail = |id: &str| page.details.iter().find(|d| d.item.id == id).unwrap_or_else(|| panic!("no detail of #{id}"));
    detail("5").check().unwrap();
    // GitHub itself turns the BEL of this body into the two printable characters `^G` (checked against the live API on 2026-12-15), so the recorded body ends in `text^G`;
    // that a real control character is taken out of a body is proven by `sanitize_tests` (`body` with U+0007 and U+0000) and by the BEL of the comment test below
    assert_eq!(detail("5").body_markdown, "Trojan \u{2066}source\u{2069} \u{202E} reversed \u{202C} text^G", "the body is as received: the host's remote_text handles the bidi characters (FRG-013)");
    assert_eq!(detail("4").body_markdown, "See [[Private/Diary]] and ![[../../etc/passwd]] and [x](file:///etc/passwd)", "a body is not rewritten: the host shows it as text and never as a vault link");
    assert_eq!(detail("3").body_markdown, "<script>alert(1)</script>\n<img src=x onerror=alert(1)>\n<details><summary>x</summary>y</details>");
    assert_eq!(detail("3").item.state, ForgeItemState::Closed);
    // #6: a 60 KB body passes whole
    let huge = b.list(ForgeItemKind::Issue, 2);
    let six = huge.details.iter().find(|d| d.item.id == "6").unwrap();
    assert!(six.body_markdown.len() > 60_000 && !six.body_truncated && six.check().is_ok(), "{} bytes", six.body_markdown.len());
    assert_eq!(six.item.title, "Hostile: huge body");
    huge.answer.validate().unwrap();
}

#[test]
fn frg_110_a_hostile_comment_and_a_hostile_label_user_or_branch_are_cleaned_too() {
    let b = bench();
    let hostile = "evil\u{202E}name\u{200B}\u{0007}";
    let issue = json!({
        "number": 9, "title": hostile, "state": "open", "labels": [{"name": hostile, "color": "ZZZ"}, {"name": "\u{202E}", "color": "d73a4a"}],
        "user": {"login": hostile, "name": hostile, "avatar_url": "javascript:alert(1)"}, "assignees": [{"login": ""}, {"login": hostile}],
        "html_url": "https://github.com/x\u{202E}", "milestone": {"title": hostile}, "comments": 1, "body": "b\u{0007}ody", "updated_at": "yesterday"
    });
    b.fake.server(|s| s.overrides.insert(issues_target(1), json!([issue]).to_string()));
    let page = b.list(ForgeItemKind::Issue, 1);
    page.answer.validate().unwrap();
    let item = &page.answer.items[0];
    assert_eq!(item.title, "evilname");
    assert_eq!(item.labels.len(), 1, "a label with nothing left is dropped");
    assert_eq!((item.labels[0].name.as_str(), item.labels[0].colour.as_str()), ("evilname", ""));
    assert_eq!(item.author.as_ref().map(|a| (a.login.as_str(), a.display_name.as_str(), a.avatar_url.as_str())), Some(("evilname", "evilname", "")));
    assert_eq!(item.assignees.len(), 1, "an assignee with no login is left out");
    assert_eq!((item.url.as_str(), item.updated.as_str()), ("", ""));
    assert_eq!((page.details[0].milestone.as_deref(), page.details[0].body_markdown.as_str()), (Some("evilname"), "body"));
    // a comment of a hostile person
    b.fake.server(|s| {
        s.overrides.insert(
            "/repos/labowner/forge-lab/issues/9/comments?per_page=30&page=1".into(),
            json!([{"id": 1, "user": {"login": hostile}, "body": "x\u{0000}y", "created_at": "2026-12-14T10:00:00Z", "html_url": "https://github.com/c"}]).to_string(),
        )
    });
    let Fetch::Fresh { value, .. } = Github.comments(&b.cx(), &shale_source_protocol::ForgeCommentsParams { account: "gh".into(), repo: REPO.into(), kind: ForgeItemKind::Issue, id: "9".into(), page: 1 }, None).unwrap() else {
        panic!("fresh")
    };
    value.validate().unwrap();
    assert_eq!((value.comments[0].author.as_ref().map(|a| a.login.as_str()), value.comments[0].body_markdown.as_str()), (Some("evilname"), "xy"));
}

#[test]
fn frg_015_an_item_that_cannot_be_read_is_a_row_of_its_own_and_the_page_goes_on() {
    let b = bench();
    let page = json!([{"number": 3, "title": "fine", "state": "open"}, {"title": "no number"}, "a string", {"number": "7", "title": "number is a text"}, {"number": 2, "title": 5, "state": ["open"]}]);
    b.fake.server(|s| s.overrides.insert(issues_target(1), page.to_string()));
    let answer = b.list(ForgeItemKind::Issue, 1).answer;
    answer.validate().unwrap();
    let rows: Vec<(&str, &str)> = answer.items.iter().map(|i| (i.id.as_str(), i.title.as_str())).collect();
    assert_eq!(rows, [("3", "fine"), ("unreadable-1-1", "(unreadable item)"), ("unreadable-1-2", "(unreadable item)"), ("unreadable-1-3", "(unreadable item)"), ("2", "")]);
    assert_eq!(answer.items[1].state, ForgeItemState::Unknown);
    // a list that is no list is an error for the request, not a page
    b.fake.server(|s| s.overrides.insert(issues_target(2), "{\"message\": \"odd\"}".to_string()));
    let e = Github.list(&b.cx(), &list_params(ForgeItemKind::Issue, 2), None).unwrap_err();
    assert!(matches!(e, ForgeError::Parse(_)), "{e}");
}

#[test]
fn frg_019_a_page_has_a_next_page_by_the_link_header_or_a_short_page_and_the_last_page_has_none() {
    let b = bench();
    assert_eq!(b.list(ForgeItemKind::Issue, 1).answer.next_page, Some(2));
    assert_eq!(b.list(ForgeItemKind::Issue, 2).answer.next_page, Some(3));
    assert_eq!(b.list(ForgeItemKind::Issue, 3).answer.next_page, None, "no Link and five rows: the short page");
    assert_eq!(b.list(ForgeItemKind::Issue, 4).answer.items.len(), 0, "beyond the end the forge answers an empty page");
}

#[test]
fn frg_107_a_list_asked_with_its_etag_is_not_modified_and_changed_data_has_a_new_etag() {
    let b = bench();
    let p = list_params(ForgeItemKind::Issue, 1);
    let Fetch::Fresh { etag: Some(etag), .. } = Github.list(&b.cx(), &p, None).unwrap() else { panic!("an ETag") };
    assert!(matches!(Github.list(&b.cx(), &p, Some(etag.as_str())).unwrap(), Fetch::NotModified));
    b.fake.server(|s| s.overrides.insert(issues_target(1), "[]".to_string()));
    let Fetch::Fresh { etag: Some(newer), .. } = Github.list(&b.cx(), &p, Some(etag.as_str())).unwrap() else { panic!("changed data") };
    assert_ne!(newer, etag);
    // the same for the comments and a detail
    let c = shale_source_protocol::ForgeCommentsParams { account: "gh".into(), repo: REPO.into(), kind: ForgeItemKind::Issue, id: "20".into(), page: 1 };
    let Fetch::Fresh { etag: Some(tag), value } = Github.comments(&b.cx(), &c, None).unwrap() else { panic!("an ETag") };
    assert_eq!((value.comments.len(), value.next_page), (30, Some(2)));
    assert!(matches!(Github.comments(&b.cx(), &c, Some(tag.as_str())).unwrap(), Fetch::NotModified));
}

// spec: FRG-021
#[test]
fn frg_108_repos_runs_and_a_missing_actions_endpoint_map_to_plain_answers() {
    let b = bench();
    let Fetch::Fresh { value: runs, .. } = Github.runs(&b.cx(), &shale_source_protocol::ForgeRunsParams { account: "gh".into(), repo: REPO.into(), branch: Some("main".into()), page: 1 }, None).unwrap() else { panic!("fresh") };
    assert_eq!(runs.runs.len(), 6);
    assert!(b.fake.requests()[0].ends_with("/actions/runs?per_page=30&page=1&branch=main"));
    assert!(runs.runs.iter().all(|r| r.jobs.is_empty() && r.url.starts_with("https://github.com/")));
    // a repository without Actions has no runs and no error (FRG-021)
    b.fake.server(|s| s.no_actions = true);
    let Fetch::Fresh { value, .. } = Github.runs(&b.cx(), &shale_source_protocol::ForgeRunsParams { account: "gh".into(), repo: REPO.into(), branch: None, page: 1 }, None).unwrap() else { panic!("fresh") };
    assert!(value.runs.is_empty());
}

#[test]
fn frg_108_the_check_of_the_account_and_a_write_that_is_not_known_is_refused() {
    let b = bench();
    let checked = Github.check(&b.cx()).unwrap();
    assert_eq!(checked.login, "labowner");
    let before_write = b.fake.count();
    assert!(matches!(Github.act(&b.cx(), &shale_source_protocol::ForgeAction::Unknown), ForgeActResult::Refused { .. }));
    assert_eq!(b.fake.count(), before_write, "a refusal sends nothing");
    // ids that are not numbers or shas are refused before a request
    let before = b.fake.count();
    for kind in [ForgeItemKind::Issue, ForgeItemKind::Pull] {
        assert!(Github.detail(&b.cx(), &shale_source_protocol::ForgeItemParams { account: "gh".into(), repo: REPO.into(), kind, id: "1x".into() }, None).is_err());
    }
    assert!(Github.detail(&b.cx(), &shale_source_protocol::ForgeItemParams { account: "gh".into(), repo: REPO.into(), kind: ForgeItemKind::Commit, id: "not a sha".into() }, None).is_err());
    assert_eq!(b.fake.count(), before);
}

const RUN_SHA: &str = "0123456789ABCDEF0123456789abcdef01234567";

fn run_params(id: &str) -> shale_source_protocol::ForgeRunParams {
    shale_source_protocol::ForgeRunParams { account: "gh".into(), repo: REPO.into(), id: id.into(), page: 0 }
}

fn fresh_run(b: &Bench, id: &str) -> shale_source_protocol::ForgeRunAnswer {
    match Github.run(&b.cx(), &run_params(id), None).unwrap() {
        Fetch::Fresh { value, .. } => value,
        Fetch::NotModified => panic!("a 304 without an ETag"),
    }
}

// spec: FRG-231, FRG-230
#[test]
fn frg_231_a_run_has_its_jobs_the_latest_attempt_of_each_its_sha_and_how_long_it_took() {
    let b = bench();
    // not recorded: a single run and its jobs are built from the documented field names of GitHub's REST API
    let run = json!({"id": 77, "name": "ci", "head_branch": "main", "head_sha": RUN_SHA, "event": "push", "status": "completed", "conclusion": "failure",
        "run_started_at": "2026-12-14T10:00:00Z", "updated_at": "2026-12-14T10:01:35Z", "html_url": "https://github.com/labowner/forge-lab/actions/runs/77"});
    let jobs = json!({"total_count": 5, "jobs": [
        {"name": "build", "status": "completed", "conclusion": "failure", "run_attempt": 1, "html_url": "https://github.com/labowner/forge-lab/actions/runs/77/job/1"},
        {"name": "build", "status": "completed", "conclusion": "success", "run_attempt": 2, "html_url": "https://github.com/labowner/forge-lab/actions/runs/77/job/3"},
        {"name": "test\u{202e}", "status": "in_progress", "conclusion": null, "run_attempt": 2, "html_url": "javascript:alert(1)"},
        {"name": "lint", "status": "queued", "conclusion": null},
        {"name": "", "status": "queued"}
    ]});
    b.fake.server(|s| {
        s.overrides.insert("/repos/labowner/forge-lab/actions/runs/77".into(), run.to_string());
        s.overrides.insert("/repos/labowner/forge-lab/actions/runs/77/jobs".into(), jobs.to_string());
    });
    let answer = fresh_run(&b, "77");
    answer.validate().unwrap();
    let r = &answer.run;
    assert_eq!((r.id.as_str(), r.status, r.duration_s, r.sha.as_str()), ("77", ForgeCiState::Failure, Some(95), "0123456789abcdef0123456789abcdef01234567"));
    let seen: Vec<(&str, ForgeCiState, &str)> = r.jobs.iter().map(|j| (j.name.as_str(), j.ci, j.url.as_str())).collect();
    assert_eq!(
        seen,
        [("build", ForgeCiState::Success, "https://github.com/labowner/forge-lab/actions/runs/77/job/3"), ("test", ForgeCiState::Running, ""), ("lint", ForgeCiState::Pending, "")],
        "one entry per name, the highest attempt, a hostile address and an empty name cleaned"
    );
    assert_eq!(b.fake.requests(), ["GET /repos/labowner/forge-lab/actions/runs/77", "GET /repos/labowner/forge-lab/actions/runs/77/jobs?per_page=100"]);
}

// spec: FRG-231, FRG-232
#[test]
fn frg_231_a_run_without_readable_jobs_is_the_run_alone_a_running_one_has_no_duration_and_a_bad_id_sends_nothing() {
    let b = bench();
    let running = json!({"id": 78, "name": "ci", "head_branch": "main", "event": "push", "status": "in_progress", "conclusion": null, "run_started_at": "2026-12-14T10:00:00Z", "updated_at": "2026-12-14T10:00:30Z"});
    b.fake.server(|s| s.overrides.insert("/repos/labowner/forge-lab/actions/runs/78".into(), running.to_string()));
    // the jobs address answers 404 (the fake has none): the run alone, no error of the view
    let answer = fresh_run(&b, "78");
    assert_eq!((answer.run.status, answer.run.duration_s, answer.run.jobs.len(), answer.run.sha.as_str()), (ForgeCiState::Running, None, 0, ""));
    let before = b.fake.count();
    for bad in ["7/../x", "", "abc"] {
        assert!(matches!(Github.run(&b.cx(), &run_params(bad), None), Err(ForgeError::Setup(_))), "{bad:?}");
    }
    assert_eq!(b.fake.count(), before, "a malformed id is refused before a request");
}

// spec: FRG-230
#[test]
fn frg_230_a_pull_request_has_the_sha_of_its_head_and_a_hostile_one_is_none() {
    let b = bench();
    let pulls = b.list(ForgeItemKind::Pull, 1);
    assert_eq!(pulls.answer.items[0].head_sha.as_deref(), Some("fbda933de800eb2bf58a4e5939da8c9018538ff3"), "head.sha of the recorded pull request");
    let body = json!([
        {"number": 1, "title": "a", "state": "open", "head": {"ref": "a", "sha": "../../x"}, "base": {"ref": "main"}},
        {"number": 2, "title": "b", "state": "open", "head": {"ref": "b"}, "base": {"ref": "main"}}
    ]);
    b.fake.server(|s| s.overrides.insert("/repos/labowner/forge-lab/pulls?state=open&per_page=30&page=1&sort=updated&direction=desc".into(), body.to_string()));
    let items = b.list(ForgeItemKind::Pull, 1).answer.items;
    assert_eq!((items[0].head_sha.clone(), items[1].head_sha.clone()), (None, None));
    for i in &items {
        i.check().unwrap();
    }
    // an issue has none
    assert!(b.list(ForgeItemKind::Issue, 1).answer.items.iter().all(|i| i.head_sha.is_none()));
}

// spec: FRG-115
#[test]
fn frg_115_two_labels_go_to_the_search_with_one_qualifier_for_or_and_one_each_for_and_and_one_label_stays_on_the_list_endpoint() {
    let b = bench();
    let hit =
        |n: u32, labels: &[&str]| json!({"number": n, "title": format!("Issue {n}"), "state": "open", "labels": labels.iter().map(|l| json!({"name": l, "color": "d73a4a"})).collect::<Vec<_>>(), "user": {"login": "ada"}, "comments": 0});
    let search = |q: &str| format!("/search/issues?q={}&per_page=30&page=1&sort=updated&order=desc", encode(q));
    let any = search("repo:labowner/forge-lab is:issue is:open label:\"bug\",\"ui\"");
    let all = search("repo:labowner/forge-lab is:issue is:open label:\"bug\" label:\"ui\"");
    b.fake.server(|s| {
        s.overrides.insert(any.clone(), json!({"total_count": 2, "items": [hit(1, &["bug"]), hit(2, &["ui"])]}).to_string());
        s.overrides.insert(all.clone(), json!({"total_count": 1, "items": [hit(3, &["bug", "ui"])]}).to_string());
    });
    let ids = |join: ForgeLabelJoin| {
        let mut p = list_params(ForgeItemKind::Issue, 1);
        p.filter.labels = vec!["bug".into(), "ui".into()];
        p.filter.label_join = join;
        let Fetch::Fresh { value, .. } = Github.list(&b.cx(), &p, None).unwrap() else { panic!("fresh") };
        value.answer.items.iter().map(|i| i.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(ids(ForgeLabelJoin::Or), ["1", "2"], "an item with either label");
    assert_eq!(ids(ForgeLabelJoin::And), ["3"], "an item with both labels");
    assert_eq!(b.fake.requests(), [format!("GET {any}"), format!("GET {all}")]);
    // a pull request list is always read through the search, one label too
    let mut p = list_params(ForgeItemKind::Pull, 1);
    p.filter.labels = vec!["bug".into()];
    let _ = Github.list(&b.cx(), &p, None);
    assert!(b.fake.requests()[2].contains("label%3A%22bug%22"), "{:?}", b.fake.requests());
    assert!(!b.fake.requests()[2].contains("%2C"), "one label has no join");
    // one label of issues stays on the issues endpoint
    let mut p = list_params(ForgeItemKind::Issue, 1);
    p.filter.labels = vec!["bug".into()];
    p.filter.label_join = ForgeLabelJoin::And;
    let _ = Github.list(&b.cx(), &p, None);
    assert_eq!(b.fake.requests()[3], "GET /repos/labowner/forge-lab/issues?state=open&per_page=30&page=1&sort=updated&direction=desc&labels=bug");
}

// spec: FRG-280
#[test]
fn frg_280_a_link_that_does_not_name_the_last_page_leaves_the_number_of_files_unknown_never_1() {
    let one = json!({"files": [{"filename": "a"}]});
    let link = |last: &str| format!("<https://api.github.com/x?per_page=1&page=2>; rel=\"next\", <https://api.github.com/x?per_page=1&page={last}>; rel=\"last\"");
    assert_eq!(files_of_commit(Some(&link("127")), &one), Some(127));
    assert_eq!(files_of_commit(None, &one), Some(1), "no header: the answer holds every file");
    for bad in [link("x"), link("0"), "<https://api.github.com/x?per_page=1&page=2>; rel=\"next\"".to_string(), "nonsense".to_string()] {
        assert_eq!(files_of_commit(Some(&bad), &one), None, "{bad}");
    }
    assert_eq!(files_of_commit(None, &json!({})), None, "no list of files");
}

// spec: FRG-237
#[test]
fn frg_237_the_jobs_and_checks_of_a_later_page_are_asked_by_number_and_the_answer_names_the_next() {
    let b = bench();
    let run = json!({"id": 79, "name": "ci", "status": "completed", "conclusion": "success"});
    let many: Vec<_> = (0..100).map(|i| json!({"name": format!("job {i}"), "status": "completed", "conclusion": "success"})).collect();
    b.fake.server(|s| {
        s.overrides.insert("/repos/labowner/forge-lab/actions/runs/79".into(), run.to_string());
        s.overrides.insert("/repos/labowner/forge-lab/actions/runs/79/jobs?per_page=100".into(), json!({"jobs": many}).to_string());
        s.overrides.insert("/repos/labowner/forge-lab/actions/runs/79/jobs?per_page=100&page=2".into(), json!({"jobs": [{"name": "job 100", "status": "queued"}]}).to_string());
    });
    let first = fresh_run(&b, "79");
    assert_eq!((first.run.jobs.len(), first.next_page), (100, Some(2)), "a full page: there may be more");
    let p = shale_source_protocol::ForgeRunParams { page: 2, ..run_params("79") };
    let Fetch::Fresh { value: second, .. } = Github.run(&b.cx(), &p, None).unwrap() else { panic!("fresh") };
    assert_eq!((second.run.jobs.len(), second.run.jobs[0].name.as_str(), second.next_page), (1, "job 100", None));
    // the checks: half a page of each of the two sources, the next page while either has one
    let sha = "0123456789abcdef0123456789abcdef01234567";
    let status: Vec<_> = (0..50).map(|i| json!({"context": format!("s{i}"), "state": "success"})).collect();
    let checks: Vec<_> = (0..50).map(|i| json!({"name": format!("c{i}"), "status": "completed", "conclusion": "success"})).collect();
    let base = format!("/repos/labowner/forge-lab/commits/{sha}");
    b.fake.server(|s| {
        s.overrides.insert(format!("{base}/status?per_page=50"), json!({"statuses": status}).to_string());
        s.overrides.insert(format!("{base}/check-runs?per_page=50"), json!({"check_runs": checks}).to_string());
        s.overrides.insert(format!("{base}/status?per_page=50&page=2"), json!({"statuses": []}).to_string());
        s.overrides.insert(format!("{base}/check-runs?per_page=50&page=2"), json!({"check_runs": [{"name": "late", "status": "completed", "conclusion": "failure"}]}).to_string());
    });
    let ask = |page| {
        let p = shale_source_protocol::ForgeStatusesParams { account: "gh".into(), repo: REPO.into(), sha: sha.into(), page };
        let Fetch::Fresh { value, .. } = Github.statuses(&b.cx(), &p, None).unwrap() else { panic!("fresh") };
        value
    };
    let first = ask(0);
    assert_eq!((first.statuses.len(), first.next_page), (100, Some(2)));
    let second = ask(2);
    assert_eq!((second.statuses.len(), second.statuses[0].context.as_str(), second.next_page), (1, "late", None));
}

// spec: FRG-310
#[test]
fn frg_310_github_is_sent_several_words_as_typed() {
    let b = bench();
    let mut p = list_params(ForgeItemKind::Issue, 1);
    p.filter.query = "tree \"side bar\"".into();
    // (only the request matters: the pretend forge need not know the search)
    let _ = Github.list(&b.cx(), &p, None);
    let sent = b.fake.requests();
    assert!(sent[0].contains(&encode("tree \"side bar\"")), "{sent:?}");
}
