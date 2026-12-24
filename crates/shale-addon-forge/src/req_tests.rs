// spec: FRG-111
//! The tests of the keys of a request (EXT-304, FRG-111).

use super::*;
use shale_source_protocol::{ForgeListFilter, ForgeStateFilter};

fn list(account: &str, page: u32) -> ForgeListParams {
    ForgeListParams { account: account.into(), repo: "o/n".into(), kind: ForgeItemKind::Issue, filter: ForgeListFilter::default(), page, per_page: 30 }
}

#[test]
fn frg_111_the_key_starts_with_the_account_and_a_list_key_is_the_prefix_of_its_pages_and_the_hosts_list_key() {
    let a = Req::List(list("gh", 1));
    let b = Req::List(list("gh", 2));
    assert_ne!(a.key(), b.key());
    assert_eq!(a.public_key(), "gh/o/n/issue/");
    assert!(a.key().starts_with(&a.public_key()) && b.key().starts_with(&a.public_key()), "the host's list key is a prefix of every page");
    assert!(Req::List(list("gh2", 1)).key().starts_with("gh2/") && !Req::List(list("gh2", 1)).key().starts_with("gh/"));
    // another filter is another entry of the same list
    let mut closed = list("gh", 1);
    closed.filter.state = ForgeStateFilter::Closed;
    assert_ne!(a.key(), Req::List(closed).key());
    let mut small = list("gh", 1);
    small.per_page = 10;
    assert_ne!(a.key(), Req::List(small).key());
}

#[test]
fn frg_111_items_comments_statuses_runs_repos_and_searches_have_their_keys_and_the_hosts_key_of_them() {
    let item = ForgeItemParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Pull, id: "7".into() };
    let comments = ForgeCommentsParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Pull, id: "7".into(), page: 2 };
    assert_eq!(Req::Detail(item.clone()).key(), "gh/o/n/pull/7");
    assert_eq!(Req::Comments(comments.clone()).key(), "gh/o/n/pull/7/comments?p=2");
    assert_eq!(Req::Comments(comments).public_key(), "gh/o/n/pull/7", "the host knows the comments by their item");
    let statuses = ForgeStatusesParams { account: "gh".into(), repo: "o/n".into(), sha: "abc".into(), page: 0 };
    assert_eq!((Req::Statuses(statuses.clone()).key().as_str(), Req::Statuses(statuses).public_key().as_str()), ("gh/o/n/commit/abc/statuses", "gh/o/n/commit/abc"));
    let runs = ForgeRunsParams { account: "gh".into(), repo: "o/n".into(), branch: Some("main".into()), page: 1 };
    assert_eq!((Req::Runs(runs.clone()).key().as_str(), Req::Runs(runs).public_key().as_str()), ("gh/o/n/run/?branch=main&p=1", "gh/o/n/run/"));
    let repos = ForgeReposParams { account: "gh".into(), page: 3, names: Vec::new() };
    assert_eq!((Req::Repos(repos.clone()).key().as_str(), Req::Repos(repos).public_key().as_str()), ("gh//repos?p=3&n=", "gh//repos"));
    let search = ForgeSearchParams { account: "gh".into(), query: "a b&c".into(), kind: None, page: 1 };
    assert!(Req::Search(search.clone()).key().starts_with("gh//search?q=a%20b%26c") && Req::Search(search).public_key() == "gh//search");
    let counts = CountsParams { account: "gh".into(), repo: "o/n".into() };
    assert_eq!((Req::Counts(counts.clone()).key().as_str(), Req::Counts(counts.clone()).public_key().as_str()), ("gh//repos/counts/o/n", "gh//repos"), "the host knows the counts by the list of repositories");
    assert!(is_counts_key(&Req::Counts(counts).key()) && !is_counts_key("gh//repos?p=1") && !is_counts_key("gh/o/n/issue/"));
}

#[test]
fn frg_101_lists_runs_statuses_and_searches_are_fresh_for_60_s_and_details_comments_and_repos_for_5_minutes() {
    assert_eq!((LIST_TTL_MS, DETAIL_TTL_MS), (60_000, 300_000));
    let item = ForgeItemParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Issue, id: "1".into() };
    assert_eq!(Req::List(list("gh", 1)).ttl_ms(), 60_000);
    assert_eq!(Req::Detail(item).ttl_ms(), 300_000);
    assert_eq!(Req::Repos(ForgeReposParams { account: "gh".into(), page: 1, names: Vec::new() }).ttl_ms(), 300_000);
    assert_eq!(Req::Statuses(ForgeStatusesParams { account: "gh".into(), repo: "o/n".into(), sha: "a".into(), page: 0 }).ttl_ms(), 60_000);
}

// spec: FRG-232
#[test]
fn frg_232_how_long_a_run_the_runs_and_the_checks_stay_fresh_depends_on_their_state() {
    use shale_source_protocol::{ForgeRun, ForgeRunAnswer, ForgeRunsAnswer, ForgeStatusesAnswer};
    assert_eq!((LIST_TTL_MS, LIVE_TTL_MS), (60_000, 8_000));
    let run_req = Req::Run(ForgeRunParams { account: "gh".into(), repo: "o/n".into(), id: "77".into(), page: 0 });
    assert_eq!((run_req.key().as_str(), run_req.public_key().as_str()), ("gh/o/n/run/77/jobs", "gh/o/n/run/77"), "the host knows a run by its item key");
    let run = |status| Payload::Run(ForgeRunAnswer { run: ForgeRun { status, ..ForgeRun::default() }, ..ForgeRunAnswer::default() });
    for ended in [ForgeCiState::Success, ForgeCiState::Failure, ForgeCiState::Cancelled, ForgeCiState::Skipped] {
        assert_eq!(run_req.ttl_for(&run(ended)), 60_000, "{ended:?}: it can be started again");
    }
    for live in [ForgeCiState::Pending, ForgeCiState::Running] {
        assert_eq!(run_req.ttl_for(&run(live)), 8_000, "{live:?}");
    }
    assert_eq!((run_req.ttl_for(&run(ForgeCiState::None)), run_req.ttl_for(&run(ForgeCiState::Unknown))), (60_000, 60_000));
    // the runs of a repository: 8 s while one of them is going on, else the 60 s of every list
    let runs_req = Req::Runs(ForgeRunsParams { account: "gh".into(), repo: "o/n".into(), branch: None, page: 1 });
    let runs = |states: &[ForgeCiState]| Payload::Runs(ForgeRunsAnswer { runs: states.iter().map(|s| ForgeRun { status: *s, ..ForgeRun::default() }).collect(), ..ForgeRunsAnswer::default() });
    assert_eq!(runs_req.ttl_for(&runs(&[ForgeCiState::Success, ForgeCiState::Failure])), 60_000);
    assert_eq!(runs_req.ttl_for(&runs(&[ForgeCiState::Success, ForgeCiState::Running])), 8_000);
    assert_eq!(runs_req.ttl_for(&runs(&[ForgeCiState::Pending])), 8_000);
    assert_eq!(runs_req.ttl_for(&runs(&[])), 60_000);
    // the checks of a commit: 8 s while running, else 60 s
    let statuses_req = Req::Statuses(ForgeStatusesParams { account: "gh".into(), repo: "o/n".into(), sha: "abcdef0".into(), page: 0 });
    let statuses = |state| Payload::Statuses(ForgeStatusesAnswer { state, ..ForgeStatusesAnswer::default() });
    assert_eq!(statuses_req.ttl_for(&statuses(ForgeCiState::Success)), 60_000);
    assert_eq!(statuses_req.ttl_for(&statuses(ForgeCiState::Failure)), 60_000);
    assert_eq!(statuses_req.ttl_for(&statuses(ForgeCiState::Running)), 8_000);
    assert_eq!(statuses_req.ttl_for(&statuses(ForgeCiState::Pending)), 8_000);
    assert_eq!(statuses_req.ttl_for(&statuses(ForgeCiState::None)), 60_000);
    // every other answer keeps the time of its request
    let item = ForgeItemParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Issue, id: "1".into() };
    assert_eq!(Req::Detail(item).ttl_for(&Payload::Repos(Default::default())), 300_000);
}
