use crate::framing::{Message, METHOD_NOT_FOUND};
use crate::testing::FakeSource;
use crate::transport::{pipe, Endpoint};
use crate::v1::*;
use crate::validate::Validate;
use serde_json::json;

fn hello(versions: &[ProtocolVersion], features: &[&str]) -> Hello {
    Hello::new(versions.to_vec(), features)
}

fn round_trip<T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug>(v: &T) {
    let text = serde_json::to_string(v).unwrap();
    assert_eq!(&serde_json::from_str::<T>(&text).unwrap(), v, "{text}");
}

fn host_hello() -> Hello {
    let mut features: Vec<&str> = feature::V1_1.to_vec();
    features.extend(feature::V1_2);
    features.extend(feature::V1_3);
    hello(&[ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2, ProtocolVersion::V1_3], &features)
}

fn user(login: &str) -> ForgeUser {
    ForgeUser { login: login.into(), display_name: "Ada L.".into(), avatar_url: "https://avatars.example.org/u/1".into() }
}

fn item() -> ForgeItem {
    ForgeItem {
        account: "gh".into(),
        repo: "rabalyn/shale".into(),
        kind: ForgeItemKind::Pull,
        id: "42".into(),
        title: "Add the forge feature".into(),
        state: ForgeItemState::Open,
        labels: vec![ForgeLabel { name: "enhancement".into(), colour: "a2eeef".into() }],
        author: Some(user("ada")),
        assignees: vec![user("bob")],
        updated: "2026-12-14T10:00:00Z".into(),
        comment_count: 3,
        ci: ForgeCiState::Failure,
        url: "https://github.com/rabalyn/shale/pull/42".into(),
        draft: true,
        head: Some("feature".into()),
        base: Some("main".into()),
        head_sha: Some("0123456789abcdef0123456789abcdef01234567".into()),
    }
}

fn comment() -> ForgeComment {
    ForgeComment {
        id: "9001".into(),
        author: Some(user("ada")),
        body_markdown: "Looks **good**.\n\n- one\n- two".into(),
        body_truncated: false,
        created: "2026-12-14T10:00:00Z".into(),
        updated: "2026-12-14T11:00:00+01:00".into(),
        reactions: vec![ForgeReaction { content: "+1".into(), count: 2, mine: true }],
        url: "https://github.com/rabalyn/shale/pull/42#issuecomment-9001".into(),
    }
}

fn detail() -> ForgeItemDetail {
    ForgeItemDetail {
        item: item(),
        body_markdown: "The body.".into(),
        body_truncated: false,
        created: "2026-12-13T09:00:00Z".into(),
        closed_at: None,
        merged: false,
        reactions: vec![ForgeReaction { content: "rocket".into(), count: 1, mine: false }],
        milestone: Some("0.10".into()),
        commit: Some(ForgeCommitInfo { message: "Subject\n\nBody line".into(), additions: 10, deletions: 2, files_changed: Some(3) }),
    }
}

fn run() -> ForgeRun {
    ForgeRun {
        id: "77".into(),
        name: "ci".into(),
        branch: "main".into(),
        event: "push".into(),
        status: ForgeCiState::Running,
        started: "2026-12-14T10:00:00Z".into(),
        duration_s: Some(95),
        url: "https://github.com/rabalyn/shale/actions/runs/77".into(),
        jobs: vec![ForgeJob { id: "901".into(), name: "build".into(), ci: ForgeCiState::Success, url: String::new() }],
        sha: "0123456789abcdef0123456789abcdef01234567".into(),
    }
}

fn list_params() -> ForgeListParams {
    ForgeListParams { account: "gh".into(), repo: "rabalyn/shale".into(), kind: ForgeItemKind::Issue, filter: ForgeListFilter::default(), page: 1, per_page: 30 }
}

fn refused<T: Validate>(v: &T, field: &str) {
    let e = v.validate().unwrap_err();
    assert!(e.field.contains(field), "{e}");
}

// spec: EXT-300
#[test]
fn ext_300_the_forge_feature_is_a_1_3_feature_and_a_1_3_pair_agrees_on_it() {
    assert_eq!(feature::V1_3, ["forge", "http-tail"]);
    assert!(!is_experimental(feature::FORGE));
    assert_eq!(ProtocolVersion::V1_3, ProtocolVersion::new(1, 3));
    let ours = host_hello();
    ours.validate().unwrap();
    let n = negotiate(&ours, &ours).unwrap();
    assert_eq!(n.version, ProtocolVersion::V1_3);
    assert!(ForgeSupport::of(&n).forge);
    assert!(ChatSupport::of(&n).any(), "the chat features of 1.2 stay");
}

// spec: EXT-300
#[test]
fn ext_300_a_1_2_peer_keeps_working_and_gets_no_forge_feature() {
    let ours = host_hello();
    let old = hello(&[ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2], &[feature::CHAT_TIMELINE, feature::CHAT_SEND]);
    let n = negotiate(&ours, &old).unwrap();
    assert_eq!(n.version, ProtocolVersion::V1_2);
    assert!(!n.has(feature::FORGE));
    assert_eq!(ForgeSupport::of(&n), ForgeSupport::default());
    assert!(ChatSupport::of(&n).timeline, "what 1.2 agreed on stays as it was");
    // a peer that lists the name but speaks no 1.3 gets nothing of it
    let confused = hello(&[ProtocolVersion::V1_2], &[feature::FORGE]);
    let n = negotiate(&ours, &confused).unwrap();
    assert!(n.has(feature::FORGE));
    assert!(!ForgeSupport::of(&n).forge, "the feature needs version 1.3");
    // a 1.3 peer that does not list it
    let silent = hello(&[ProtocolVersion::V1_3], &[feature::CHAT_TIMELINE]);
    assert!(!ForgeSupport::of(&negotiate(&ours, &silent).unwrap()).forge);
}

// spec: EXT-300, EXT-327
#[test]
fn ext_300_the_forge_methods_are_new_names_and_the_frozen_list_of_1_0_is_unchanged() {
    assert_eq!(FORGE_METHODS.len(), 13);
    assert!(FORGE_METHODS.contains(&FORGE_JOB_LOG) && FORGE_JOB_LOG == "forge/job_log");
    assert!(FORGE_METHODS.contains(&FORGE_RUN) && FORGE_RUN == "forge/run");
    assert!(FORGE_METHODS.contains(&FORGE_ACT_LOOKUP) && FORGE_ACT_LOOKUP == "forge/act_lookup");
    assert!(FORGE_METHODS.contains(&FORGE_BRANCHES) && FORGE_BRANCHES == "forge/branches");
    for m in FORGE_METHODS {
        assert!(m.starts_with("forge/"), "{m}");
        assert!(!methods::ALL.contains(&m));
        assert!(!CHAT_METHODS.contains(&m));
    }
    assert!(!FORGE_METHODS.contains(&FORGE_CHANGED), "a notification is not a request");
    assert_eq!(FORGE_CHANGED, "forge/changed");
    assert_eq!(methods::ALL.len(), 27);
}

// spec: EXT-301
#[test]
fn ext_301_the_model_round_trips_and_checks() {
    item().check().unwrap();
    detail().check().unwrap();
    comment().check().unwrap();
    run().check().unwrap();
    let status = ForgeCommitStatus { context: "ci/build".into(), ci: ForgeCiState::Pending, description: "waiting".into(), url: String::new() };
    status.check().unwrap();
    let repo = ForgeRepo {
        account: "gh".into(),
        full_name: "rabalyn/shale".into(),
        description: "Notes".into(),
        default_branch: "main".into(),
        private: true,
        archived: false,
        url: "https://github.com/rabalyn/shale".into(),
        open_issues: Some(5),
        open_pulls: Some(2),
        updated: "2026-12-14T10:00:00Z".into(),
    };
    repo.check().unwrap();
    round_trip(&item());
    round_trip(&detail());
    round_trip(&comment());
    round_trip(&run());
    round_trip(&status);
    round_trip(&repo);
    // a sparse object from a lean add-on reads with defaults
    let lean: ForgeItem = serde_json::from_value(json!({"account": "a", "repo": "o/n", "kind": "issue", "id": "1", "title": "t"})).unwrap();
    assert_eq!((lean.state, lean.ci, lean.comment_count, lean.draft), (ForgeItemState::Open, ForgeCiState::None, 0, false));
    lean.check().unwrap();
    assert_eq!(item().key(), "gh/rabalyn/shale/pull/42");
}

// spec: EXT-301
#[test]
fn ext_301_a_repo_count_that_is_left_out_is_not_known_and_a_zero_is_a_count() {
    let lean: ForgeRepo = serde_json::from_value(json!({"account": "gh", "full_name": "o/n"})).unwrap();
    assert_eq!((lean.open_issues, lean.open_pulls), (None, None), "a count that is not there is not known, it is not 0");
    lean.check().unwrap();
    let text = serde_json::to_string(&lean).unwrap();
    assert!(!text.contains("open_issues") && !text.contains("open_pulls"), "an unknown count is left out of what is sent: {text}");
    let zero: ForgeRepo = serde_json::from_value(json!({"account": "gh", "full_name": "o/n", "open_issues": 0, "open_pulls": 0})).unwrap();
    assert_eq!((zero.open_issues, zero.open_pulls), (Some(0), Some(0)));
    round_trip(&zero);
    round_trip(&lean);
}

// spec: EXT-301
#[test]
fn ext_301_a_check_refuses_control_and_bidi_characters_and_oversize_fields() {
    let mut i = item();
    i.title = "a".repeat(512);
    i.check().unwrap();
    i.title = "a".repeat(513);
    assert!(i.check().is_err(), "a title is at most 512 characters");
    i.title = "é".repeat(512);
    i.check().unwrap();
    for bad in ["two\nlines", "bell\u{7}", "nul\0", "rlo \u{202E}txt.exe", "isolate \u{2066}x\u{2069}", "mark\u{200F}"] {
        let mut i = item();
        i.title = bad.into();
        assert!(i.check().is_err(), "{bad:?}");
        let mut i = item();
        i.labels[0].name = bad.into();
        assert!(i.check().is_err(), "{bad:?}");
        let mut u = user("ada");
        u.display_name = bad.into();
        assert!(u.check().is_err(), "{bad:?}");
    }
    let mut i = item();
    i.labels[0].name = "l".repeat(65);
    assert!(i.check().is_err(), "a label is at most 64 characters");
    i.labels[0] = ForgeLabel { name: "ok".into(), colour: "#a2eeef".into() };
    assert!(i.check().is_err(), "a colour is six hex digits without #");
    i.labels = vec![ForgeLabel::default(); 101];
    assert!(i.check().is_err());
    let mut i = item();
    i.url = "javascript:alert(1)".into();
    assert!(i.check().is_err(), "only http and https addresses");
    i.url = "https://a.example/x y".into();
    assert!(i.check().is_err());
    let mut i = item();
    i.updated = "yesterday".into();
    assert!(i.check().is_err());
    let mut i = item();
    i.repo = "has space/x".into();
    assert!(i.check().is_err());
    i.repo = String::new();
    assert!(i.check().is_err());
    let mut i = item();
    i.head = Some("x\u{202E}".into());
    assert!(i.check().is_err());
}

// spec: EXT-301
#[test]
fn ext_301_bodies_keep_line_breaks_are_capped_and_cut_at_a_character() {
    let mut d = detail();
    d.body_markdown = "line one\r\nline two\n\ttabbed".into();
    d.check().unwrap();
    d.body_markdown = "bell\u{7}".into();
    assert!(d.check().is_err());
    d.body_markdown = "x".repeat(MAX_FORGE_BODY);
    d.check().unwrap();
    d.body_markdown.push('x');
    assert!(d.check().is_err(), "a body is at most 256 KiB");
    let mut c = comment();
    c.body_markdown = "x".repeat(MAX_FORGE_BODY + 1);
    assert!(c.check().is_err());
    // the add-on cuts a long body and says so
    let long = format!("{}{}", "x".repeat(MAX_FORGE_BODY - 1), "é");
    let (cut, truncated) = cap_forge_body(&long);
    assert!(truncated);
    assert_eq!(cut.len(), MAX_FORGE_BODY - 1, "the cut is at a character boundary");
    let (whole, truncated) = cap_forge_body("short");
    assert_eq!((whole, truncated), ("short", false));
}

// spec: EXT-301
#[test]
fn ext_301_an_older_peer_reads_a_value_it_does_not_know_as_unknown() {
    assert_eq!(serde_json::from_value::<ForgeKind>(json!("bitbucket")).unwrap(), ForgeKind::Unknown);
    assert_eq!(serde_json::from_value::<ForgeKind>(json!("gitlab")).unwrap(), ForgeKind::Gitlab);
    assert_eq!(serde_json::to_value(ForgeKind::Forgejo).unwrap(), json!("forgejo"));
    assert_eq!(serde_json::from_value::<ForgeItemKind>(json!("discussion")).unwrap(), ForgeItemKind::Unknown);
    assert_eq!(serde_json::from_value::<ForgeItemState>(json!("locked")).unwrap(), ForgeItemState::Unknown);
    assert_eq!(serde_json::from_value::<ForgeCiState>(json!("neutral")).unwrap(), ForgeCiState::Unknown);
    let i: ForgeItem = serde_json::from_value(json!({"account": "a", "repo": "o/n", "kind": "discussion", "id": "1", "title": "t", "state": "locked", "ci": "neutral", "future": 1})).unwrap();
    assert_eq!((i.kind, i.state, i.ci), (ForgeItemKind::Unknown, ForgeItemState::Unknown, ForgeCiState::Unknown));
    assert_eq!(serde_json::to_value(ForgeCiState::None).unwrap(), json!("none"));
}

// spec: EXT-301
#[test]
fn ext_301_every_ci_state_has_its_own_words_so_a_colour_is_never_alone() {
    let all = [ForgeCiState::Success, ForgeCiState::Failure, ForgeCiState::Pending, ForgeCiState::Running, ForgeCiState::Cancelled, ForgeCiState::Skipped, ForgeCiState::None, ForgeCiState::Unknown];
    let mut words: Vec<&str> = all.iter().map(ForgeCiState::text).collect();
    assert!(words.iter().all(|w| !w.is_empty()));
    words.sort_unstable();
    words.dedup();
    assert_eq!(words.len(), all.len());
    assert_eq!(ForgeCiState::default(), ForgeCiState::None);
}

// spec: EXT-302
#[test]
fn ext_302_the_read_requests_round_trip_and_leave_out_the_defaults() {
    let p = list_params();
    round_trip(&p);
    p.validate().unwrap();
    let lean: ForgeListParams = serde_json::from_value(json!({"account": "gh", "repo": "o/n", "kind": "pull"})).unwrap();
    assert_eq!((lean.page, lean.per_page, lean.filter.state), (1, 30, ForgeStateFilter::Open));
    let mut filtered = list_params();
    filtered.filter = ForgeListFilter { branch: None, state: ForgeStateFilter::All, mine: true, assigned: true, review_requested: true, labels: vec!["bug".into()], label_join: ForgeLabelJoin::And, query: "crash".into() };
    round_trip(&filtered);
    filtered.validate().unwrap();

    let answer = ForgeListAnswer { items: vec![item()], next_page: Some(2), total: Some(120), stale: true, fetched_at: "2026-12-14T10:00:00Z".into(), approximate: true };
    round_trip(&answer);
    answer.validate().unwrap();
    let repos = ForgeReposAnswer { repos: vec![ForgeRepo { account: "gh".into(), full_name: "a/b".into(), ..ForgeRepo::default() }], next_page: None, missing: Vec::new() };
    round_trip(&repos);
    repos.validate().unwrap();
    round_trip(&ForgeReposParams { account: "gh".into(), page: 3, names: Vec::new() });

    let item_params = ForgeItemParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Commit, id: "abc123".into() };
    round_trip(&item_params);
    item_params.validate().unwrap();
    let item_answer = ForgeItemAnswer { detail: detail(), comments: vec![comment()], comments_next_page: Some(2), stale: false, fetched_at: "2026-12-14T10:00:00Z".into() };
    round_trip(&item_answer);
    item_answer.validate().unwrap();
    let comments = ForgeCommentsParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Issue, id: "7".into(), page: 2 };
    round_trip(&comments);
    comments.validate().unwrap();
    let comments_answer = ForgeCommentsAnswer { comments: vec![comment()], next_page: None, stale: false, fetched_at: String::new() };
    round_trip(&comments_answer);
    comments_answer.validate().unwrap();
    let runs = ForgeRunsParams { account: "gh".into(), repo: "o/n".into(), branch: Some("main".into()), page: 1 };
    round_trip(&runs);
    runs.validate().unwrap();
    let runs_answer = ForgeRunsAnswer { runs: vec![run()], next_page: None, stale: false, fetched_at: String::new() };
    round_trip(&runs_answer);
    runs_answer.validate().unwrap();
    let statuses = ForgeStatusesParams { account: "gh".into(), repo: "o/n".into(), sha: "abc".into(), page: 0 };
    round_trip(&statuses);
    statuses.validate().unwrap();
    let statuses_answer = ForgeStatusesAnswer { state: ForgeCiState::Failure, statuses: vec![ForgeCommitStatus { context: "ci".into(), ..ForgeCommitStatus::default() }], next_page: None, stale: false, fetched_at: String::new() };
    round_trip(&statuses_answer);
    statuses_answer.validate().unwrap();
    let search = ForgeSearchParams { account: "gh".into(), query: "is:open crash".into(), kind: Some(ForgeItemKind::Issue), page: 1 };
    round_trip(&search);
    search.validate().unwrap();
    round_trip(&ForgeAck::default());
}

// spec: EXT-302
#[test]
fn ext_302_a_check_refuses_bad_read_requests_and_answers_over_the_caps() {
    let mut p = list_params();
    p.per_page = 100;
    p.validate().unwrap();
    p.per_page = 101;
    refused(&p, "per_page");
    p.per_page = 0;
    refused(&p, "per_page");
    let mut p = list_params();
    p.page = 0;
    refused(&p, "page");
    let mut p = list_params();
    p.kind = ForgeItemKind::Unknown;
    refused(&p, "kind");
    let mut p = list_params();
    p.filter.state = ForgeStateFilter::Unknown;
    refused(&p, "state");
    let mut p = list_params();
    p.filter.label_join = ForgeLabelJoin::Unknown;
    refused(&p, "label_join");
    let mut p = list_params();
    p.filter.labels = vec!["bad\nlabel".into()];
    refused(&p, "labels");
    let mut p = list_params();
    p.filter.query = "q\u{202E}".into();
    refused(&p, "query");
    let mut p = list_params();
    p.repo = "a b".into();
    refused(&p, "repo");
    p.repo = "o/n".into();
    p.account = String::new();
    refused(&p, "account");

    let full = ForgeListAnswer { items: vec![item(); 100], ..ForgeListAnswer::default() };
    full.validate().unwrap();
    let over = ForgeListAnswer { items: vec![item(); 101], ..ForgeListAnswer::default() };
    refused(&over, "items");
    let mut bad_item = item();
    bad_item.title = "x\u{7}".into();
    refused(&ForgeListAnswer { items: vec![bad_item], ..ForgeListAnswer::default() }, "title");
    refused(&ForgeListAnswer { fetched_at: "today".into(), ..ForgeListAnswer::default() }, "fetched_at");
    refused(&ForgeCommentsAnswer { comments: vec![comment(); 101], ..ForgeCommentsAnswer::default() }, "comments");
    refused(&ForgeRunsAnswer { runs: vec![run(); 101], ..ForgeRunsAnswer::default() }, "runs");
    refused(&ForgeReposAnswer { repos: vec![ForgeRepo { account: "gh".into(), ..ForgeRepo::default() }], next_page: None, missing: Vec::new() }, "full_name");
    let mut huge = detail();
    huge.body_markdown = "x".repeat(MAX_FORGE_BODY + 1);
    refused(&ForgeItemAnswer { detail: huge, comments: vec![], comments_next_page: None, stale: false, fetched_at: String::new() }, "body_markdown");
    refused(&ForgeItemParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Unknown, id: "1".into() }, "kind");
    refused(&ForgeCommentsParams { account: "gh".into(), repo: "o/n".into(), kind: ForgeItemKind::Pull, id: "1".into(), page: 0 }, "page");
    refused(&ForgeRunsParams { account: "gh".into(), repo: "o/n".into(), branch: Some("b\n".into()), page: 1 }, "branch");
    refused(&ForgeStatusesParams { account: "gh".into(), repo: "o/n".into(), sha: String::new(), page: 0 }, "sha");
    refused(&ForgeSearchParams { account: "gh".into(), query: String::new(), kind: None, page: 1 }, "query");
    refused(&ForgeSearchParams { account: "gh".into(), query: "x".into(), kind: Some(ForgeItemKind::Unknown), page: 1 }, "kind");
    let mut run_with_bad_job = run();
    run_with_bad_job.jobs[0].url = "ftp://x".into();
    refused(&ForgeRunsAnswer { runs: vec![run_with_bad_job], ..ForgeRunsAnswer::default() }, "jobs");
    refused(&ForgeStatusesAnswer { statuses: vec![ForgeCommitStatus::default()], ..ForgeStatusesAnswer::default() }, "context");
}

fn actions() -> Vec<ForgeAction> {
    vec![
        ForgeAction::Comment { repo: "o/n".into(), kind: ForgeItemKind::Issue, number: 7, body: "Thanks".into() },
        ForgeAction::React { repo: "o/n".into(), target: ForgeTarget::Item { kind: ForgeItemKind::Pull, number: 8 }, content: "heart".into(), remove: false },
        ForgeAction::React { repo: "o/n".into(), target: ForgeTarget::Comment { kind: ForgeItemKind::Issue, number: 7, id: "99".into() }, content: "+1".into(), remove: true },
        ForgeAction::CreateIssue { repo: "o/n".into(), title: "Bug".into(), body: "Steps".into(), labels: vec!["bug".into()] },
        ForgeAction::SetState { repo: "o/n".into(), kind: ForgeItemKind::Pull, number: 8, state: ForgeOpenState::Closed },
        ForgeAction::CreatePull { repo: "o/n".into(), head: "feature".into(), base: "main".into(), title: "Feature".into(), body: String::new(), draft: true },
        ForgeAction::SetLabels { repo: "o/n".into(), kind: ForgeItemKind::Issue, number: 7, labels: vec!["a".into(), "b".into()] },
    ]
}

// spec: EXT-303
#[test]
fn ext_303_every_write_round_trips_and_its_answer_carries_the_changed_item_or_comment() {
    for action in actions() {
        action.check().unwrap();
        let params = ForgeActParams { account: "gh".into(), action };
        round_trip(&params);
        params.validate().unwrap();
    }
    let v = serde_json::to_value(&actions()[0]).unwrap();
    assert_eq!(v["type"], "comment");
    assert_eq!(serde_json::to_value(&actions()[2]).unwrap()["target"]["type"], "comment");
    for result in [ForgeActResult::Item { item: item() }, ForgeActResult::Comment { comment: comment() }, ForgeActResult::Reactions { reactions: vec![ForgeReaction { content: "eyes".into(), count: 1, mine: true }] }] {
        let answer = ForgeActAnswer { result };
        round_trip(&answer);
        answer.validate().unwrap();
    }
    // the optional fields may be left out
    let lean: ForgeAction = serde_json::from_value(json!({"type": "create_pull", "repo": "o/n", "head": "h", "base": "b", "title": "t"})).unwrap();
    assert_eq!(lean, ForgeAction::CreatePull { repo: "o/n".into(), head: "h".into(), base: "b".into(), title: "t".into(), body: String::new(), draft: false });
}

// spec: EXT-303
#[test]
fn ext_303_a_check_refuses_a_bad_write_and_an_unknown_one() {
    let bad = |a: ForgeAction| assert!(ForgeActParams { account: "gh".into(), action: a }.validate().is_err());
    bad(ForgeAction::Comment { repo: "o/n".into(), kind: ForgeItemKind::Issue, number: 1, body: "  \n".into() });
    bad(ForgeAction::Comment { repo: "o/n".into(), kind: ForgeItemKind::Commit, number: 1, body: "x".into() });
    bad(ForgeAction::Comment { repo: "o/n".into(), kind: ForgeItemKind::Issue, number: 1, body: "x".repeat(MAX_FORGE_BODY + 1) });
    bad(ForgeAction::Comment { repo: "o/n".into(), kind: ForgeItemKind::Issue, number: 1, body: "bell\u{7}".into() });
    bad(ForgeAction::React { repo: "o/n".into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "tada".into(), remove: false });
    bad(ForgeAction::React { repo: "o/n".into(), target: ForgeTarget::Item { kind: ForgeItemKind::Run, number: 1 }, content: "heart".into(), remove: false });
    bad(ForgeAction::React { repo: "o/n".into(), target: ForgeTarget::Comment { kind: ForgeItemKind::Issue, number: 1, id: String::new() }, content: "heart".into(), remove: false });
    bad(ForgeAction::React { repo: "o/n".into(), target: ForgeTarget::Unknown, content: "heart".into(), remove: false });
    bad(ForgeAction::CreateIssue { repo: "o/n".into(), title: String::new(), body: String::new(), labels: vec![] });
    bad(ForgeAction::CreateIssue { repo: "o/n".into(), title: "two\nlines".into(), body: String::new(), labels: vec![] });
    bad(ForgeAction::CreateIssue { repo: "o/n".into(), title: "t".into(), body: String::new(), labels: vec!["l".repeat(65)] });
    bad(ForgeAction::SetState { repo: "o/n".into(), kind: ForgeItemKind::Issue, number: 1, state: ForgeOpenState::Unknown });
    bad(ForgeAction::CreatePull { repo: "o/n".into(), head: String::new(), base: "main".into(), title: "t".into(), body: String::new(), draft: false });
    bad(ForgeAction::SetLabels { repo: "o/n".into(), kind: ForgeItemKind::Commit, number: 1, labels: vec![] });
    bad(ForgeAction::Unknown);
    // a peer that sends an action this side does not know is read as Unknown, then refused by the check
    let unknown: ForgeActParams = serde_json::from_value(json!({"account": "gh", "action": {"type": "merge_pull", "repo": "o/n"}})).unwrap();
    assert_eq!(unknown.action, ForgeAction::Unknown);
    assert!(unknown.validate().is_err());
    // an older reader takes a result it does not know as Unknown, which has nothing to check
    let r: ForgeActAnswer = serde_json::from_value(json!({"result": {"type": "merged", "sha": "abc"}})).unwrap();
    assert_eq!(r.result, ForgeActResult::Unknown);
    r.validate().unwrap();
    let mut changed = item();
    changed.title = "x\u{202E}".into();
    assert!(ForgeActAnswer { result: ForgeActResult::Item { item: changed } }.validate().is_err());
}

// spec: EXT-326
#[test]
fn ext_326_a_write_has_three_typed_outcomes_and_a_refused_or_unsure_one_carries_one_checked_line() {
    for result in [ForgeActResult::Refused { message: "The forge answered with status 422.".into() }, ForgeActResult::Unsure { message: "The connection broke after the request went out.".into() }] {
        let answer = ForgeActAnswer { result: result.clone() };
        round_trip(&answer);
        answer.validate().unwrap();
        assert!(serde_json::to_value(&answer).unwrap()["result"]["message"].is_string());
    }
    assert_eq!(serde_json::to_value(ForgeActResult::Refused { message: "m".into() }).unwrap()["type"], "refused");
    assert_eq!(serde_json::to_value(ForgeActResult::Unsure { message: "m".into() }).unwrap()["type"], "unsure");
    let bad = |message: &str, unsure: bool| {
        let result = if unsure { ForgeActResult::Unsure { message: message.into() } } else { ForgeActResult::Refused { message: message.into() } };
        assert!(ForgeActAnswer { result }.validate().is_err(), "{message:?}");
    };
    for unsure in [false, true] {
        bad("", unsure);
        bad("two\nlines", unsure);
        bad("bell\u{7}", unsure);
        bad("bidi\u{202E}", unsure);
        bad(&"x".repeat(MAX_FORGE_MESSAGE + 1), unsure);
    }
    ForgeActAnswer { result: ForgeActResult::Refused { message: "x".repeat(MAX_FORGE_MESSAGE) } }.validate().unwrap();
    // an older reader takes a new outcome as Unknown, which the host must treat as unsure (the type says so)
    let r: ForgeActAnswer = serde_json::from_value(json!({"result": {"type": "deferred", "message": "later"}})).unwrap();
    assert_eq!(r.result, ForgeActResult::Unknown);
}

// spec: EXT-327
#[test]
fn ext_327_the_lookup_takes_the_action_and_a_time_and_answers_what_was_found_or_nothing() {
    for action in actions() {
        let params = ForgeActLookupParams { account: "gh".into(), action, since: "2026-12-16T09:50:00Z".into() };
        round_trip(&params);
        params.validate().unwrap();
    }
    for found in [None, Some(ForgeActResult::Item { item: item() }), Some(ForgeActResult::Comment { comment: comment() }), Some(ForgeActResult::Reactions { reactions: vec![ForgeReaction { content: "eyes".into(), count: 1, mine: true }] })]
    {
        let answer = ForgeActLookupAnswer { found, checked_at: "2026-12-16T10:00:00Z".into() };
        round_trip(&answer);
        answer.validate().unwrap();
    }
    // `found` may be left out: it is "not there"
    let lean: ForgeActLookupAnswer = serde_json::from_value(json!({"checked_at": "2026-12-16T10:00:00Z"})).unwrap();
    assert_eq!(lean.found, None);
    let params = |action: ForgeAction, since: &str, account: &str| ForgeActLookupParams { account: account.into(), action, since: since.into() };
    assert!(params(actions().remove(0), "", "gh").validate().is_err(), "a lookup without a time");
    assert!(params(actions().remove(0), "yesterday", "gh").validate().is_err());
    assert!(params(actions().remove(0), "2026-12-16T09:50:00Z", "").validate().is_err());
    assert!(params(ForgeAction::Unknown, "2026-12-16T09:50:00Z", "gh").validate().is_err(), "a bad action is refused as for forge/act");
    assert!(params(ForgeAction::Comment { repo: "o/n".into(), kind: ForgeItemKind::Issue, number: 1, body: " ".into() }, "2026-12-16T09:50:00Z", "gh").validate().is_err());
    // what is found is a done result: a refusal or an unsure write is no find, and the time of the check is needed
    for found in [ForgeActResult::Refused { message: "m".into() }, ForgeActResult::Unsure { message: "m".into() }] {
        assert!(ForgeActLookupAnswer { found: Some(found), checked_at: "2026-12-16T10:00:00Z".into() }.validate().is_err());
    }
    assert!(ForgeActLookupAnswer { found: None, checked_at: String::new() }.validate().is_err());
    let mut changed = item();
    changed.title = "x\u{202E}".into();
    assert!(ForgeActLookupAnswer { found: Some(ForgeActResult::Item { item: changed }), checked_at: "2026-12-16T10:00:00Z".into() }.validate().is_err());
}

// spec: EXT-304
#[test]
fn ext_304_the_cache_key_is_the_same_on_both_sides_and_view_and_changed_carry_keys() {
    assert_eq!(forge_key("gh", "rabalyn/shale", ForgeItemKind::Issue, "5"), "gh/rabalyn/shale/issue/5");
    assert_eq!(forge_key("gh", "rabalyn/shale", ForgeItemKind::Run, ""), "gh/rabalyn/shale/run/", "a list has the empty id, a prefix of its items");
    assert!(forge_key("gh", "rabalyn/shale", ForgeItemKind::Issue, "5").starts_with(&forge_key("gh", "rabalyn/shale", ForgeItemKind::Issue, "")));
    let keys = vec![item().key(), "gh/rabalyn/shale/pull/".to_string()];
    let view = ForgeViewParams { visible: keys.clone() };
    round_trip(&view);
    view.validate().unwrap();
    let changed = ForgeChanged { account: "gh".into(), keys };
    round_trip(&changed);
    changed.validate().unwrap();
    refused(&ForgeViewParams { visible: vec!["k".into(); 1001] }, "visible");
    refused(&ForgeViewParams { visible: vec!["bad\nkey".into()] }, "visible");
    refused(&ForgeChanged { account: String::new(), keys: vec![] }, "account");
    refused(&ForgeChanged { account: "gh".into(), keys: vec![String::new()] }, "keys");
}

// spec: EXT-300
#[test]
fn ext_300_the_recording_host_carries_a_forge_request_and_the_fake_source_records_it() {
    // the host's side: a hello that lists 1.3, then two forge requests; the fake source knows no forge method and refuses them, which is what a source
    // without the feature does, and records what arrived
    let (to_source, at_source) = pipe();
    let (to_host, at_host) = pipe();
    let mut host_out = Endpoint::new(std::io::empty(), to_source);
    host_out.send(&Message::request(1, methods::HELLO, host_hello())).unwrap();
    host_out.send(&Message::request(2, FORGE_LIST, list_params())).unwrap();
    host_out.send(&Message::request(3, FORGE_ACT, ForgeActParams { account: "gh".into(), action: actions().remove(0) })).unwrap();
    drop(host_out);

    let mut source_end = Endpoint::new(at_source, to_host);
    let mut source = FakeSource::new(host_hello(), vec![]);
    source.serve(&mut source_end).unwrap();
    drop(source_end);
    assert_eq!(source.seen, ["ssp/hello", "forge/list", "forge/act"]);
    assert!(ForgeSupport::of(&source.negotiated.unwrap()).forge);

    let mut rx = Endpoint::new(at_host, std::io::sink());
    let mut refusals = 0;
    while let Some(message) = rx.recv().unwrap() {
        if let Message::Response(r) = message {
            if r.outcome.as_ref().is_err_and(|e| e.code == METHOD_NOT_FOUND) {
                refusals += 1;
            }
        }
    }
    assert_eq!(refusals, 2);
}

// spec: EXT-321
#[test]
fn ext_321_head_sha_and_run_sha_are_checked_like_a_commit_id_and_may_be_left_out() {
    let mut i = item();
    i.check().unwrap();
    for ok in [None, Some(String::new()), Some("abcdef0".to_string()), Some("A".repeat(64))] {
        i.head_sha = ok;
        i.check().unwrap();
    }
    let too_long = "a".repeat(65);
    for bad in ["abc", "xyz1234", "abcdef0 ", "abcdef0\n", too_long.as_str()] {
        i.head_sha = Some(bad.to_string());
        assert!(i.check().unwrap_err().field.contains("head_sha"), "{bad:?}");
    }
    let mut r = run();
    r.check().unwrap();
    r.sha = String::new();
    r.check().unwrap();
    r.sha = "not a sha".into();
    assert!(r.check().unwrap_err().field.contains("sha"));
    // an add-on that does not know the fields sends none, and an item without one reads back without one
    let mut plain = item();
    plain.head_sha = None;
    let text = serde_json::to_string(&plain).unwrap();
    assert!(!text.contains("head_sha"), "{text}");
    assert_eq!(serde_json::from_str::<ForgeItem>(&text).unwrap().head_sha, None);
    let old_run: ForgeRun = serde_json::from_value(json!({"id": "1", "name": "ci"})).unwrap();
    assert_eq!(old_run.sha, "");
}

// spec: EXT-320
#[test]
fn ext_320_forge_run_params_and_answer_validate_and_round_trip() {
    let p = ForgeRunParams { account: "gh".into(), repo: "rabalyn/shale".into(), id: "77".into(), page: 0 };
    p.validate().unwrap();
    round_trip(&p);
    refused(&ForgeRunParams { id: String::new(), ..p.clone() }, "id");
    refused(&ForgeRunParams { repo: "a b".into(), ..p.clone() }, "repo");
    let a = ForgeRunAnswer { run: run(), stale: true, fetched_at: "2026-12-14T10:00:00Z".into(), next_page: None };
    a.validate().unwrap();
    round_trip(&a);
    let mut bad = a.clone();
    bad.run.jobs[0].url = "javascript:alert(1)".into();
    assert!(bad.validate().is_err());
    let mut late = a;
    late.fetched_at = "yesterday".into();
    refused(&late, "fetched_at");
}

// spec: FRG-140
#[test]
fn frg_140_the_label_join_is_or_when_the_host_sends_none_and_and_is_kept_and_an_unknown_one_is_refused() {
    let lean: ForgeListParams = serde_json::from_value(json!({"account": "gh", "repo": "o/n", "kind": "issue", "filter": {"labels": ["a", "b"]}})).unwrap();
    assert_eq!(lean.filter.label_join, ForgeLabelJoin::Or);
    let and: ForgeListParams = serde_json::from_value(json!({"account": "gh", "repo": "o/n", "kind": "issue", "filter": {"labels": ["a", "b"], "label_join": "and"}})).unwrap();
    assert_eq!(and.filter.label_join, ForgeLabelJoin::And);
    assert_eq!(serde_json::to_value(&and.filter).unwrap()["label_join"], "and");
    and.validate().unwrap();
    let unknown: ForgeListParams = serde_json::from_value(json!({"account": "gh", "repo": "o/n", "kind": "issue", "filter": {"label_join": "xor"}})).unwrap();
    assert_eq!(unknown.filter.label_join, ForgeLabelJoin::Unknown);
    refused(&unknown, "label_join");
}

fn job_log_params(job: &str) -> ForgeJobLogParams {
    ForgeJobLogParams { account: "gh".into(), repo: "rabalyn/shale".into(), job: job.into() }
}

// spec: EXT-416
#[test]
fn ext_416_the_log_of_a_job_is_asked_by_a_number_of_at_most_20_digits() {
    round_trip(&job_log_params("901"));
    job_log_params("901").validate().unwrap();
    job_log_params(&"9".repeat(MAX_JOB_ID_DIGITS)).validate().unwrap();
    for bad in ["", "1/../2", "12a", "-1", "1 ", &"9".repeat(MAX_JOB_ID_DIGITS + 1)] {
        refused(&job_log_params(bad), "forge.job_log.job");
    }
    // a job of a run has the number, or none
    let mut r = ForgeRunsAnswer { runs: vec![run()], ..ForgeRunsAnswer::default() };
    r.runs[0].jobs[0].id = String::new();
    r.validate().unwrap();
    r.runs[0].jobs[0].id = "../secrets".into();
    refused(&r, "jobs.id");
}

// spec: EXT-416
#[test]
fn ext_416_an_answer_is_at_most_200_clean_lines_of_at_most_500_characters() {
    let answer = |lines: Vec<String>| ForgeJobLogAnswer { lines, cut: true, bytes: 70_000 };
    let good = answer(vec!["x".repeat(MAX_JOB_LOG_LINE); MAX_JOB_LOG_LINES]);
    good.validate().unwrap();
    round_trip(&good);
    answer(vec![String::new()]).validate().unwrap();
    refused(&answer(vec![String::new(); MAX_JOB_LOG_LINES + 1]), "forge.job_log.lines");
    refused(&answer(vec!["x".repeat(MAX_JOB_LOG_LINE + 1)]), "forge.job_log.lines");
    for c in ['\u{1b}', '\t', '\r', '\n', '\0', '\u{9b}', '\u{202e}', '\u{2066}', '\u{200b}', '\u{feff}'] {
        refused(&answer(vec![format!("a{c}b")]), "forge.job_log.lines");
    }
    let secret = answer(vec!["TOKEN=hunter2\u{1b}".into()]);
    assert!(!format!("{:?}", secret.validate()).contains("hunter2"), "the error does not echo the line");
    let text = format!("{secret:?}");
    assert!(!text.contains("hunter2") && text.contains('1') && text.contains("70000"), "{text}");
}

// spec: EXT-419
#[test]
fn ext_419_repositories_are_asked_by_name_and_the_fields_are_left_out_when_empty() {
    let plain = ForgeReposParams { account: "gh".into(), page: 1, names: Vec::new() };
    assert_eq!(serde_json::to_value(&plain).unwrap(), serde_json::json!({"account": "gh", "page": 1}), "what an older add-on gets is what it knows");
    let named = ForgeReposParams { names: vec!["ada/shale".into(), "group/sub/project".into()], ..plain.clone() };
    round_trip(&named);
    named.validate().unwrap();
    refused(&ForgeReposParams { names: vec!["ada/shale".into(); MAX_FORGE_NAMED + 1], ..plain.clone() }, "names");
    refused(&ForgeReposParams { names: vec!["a b/x".into()], ..plain.clone() }, "names");

    let answer = ForgeReposAnswer { repos: Vec::new(), next_page: None, missing: vec![ForgeRepoMissing { name: "ada/gone".into(), why: "It was not found.".into() }] };
    round_trip(&answer);
    answer.validate().unwrap();
    let older: ForgeReposAnswer = serde_json::from_value(serde_json::json!({"repos": []})).unwrap();
    assert!(older.missing.is_empty() && older.next_page.is_none());
    assert!(serde_json::to_value(ForgeReposAnswer::default()).unwrap().get("missing").is_none());
    refused(&ForgeReposAnswer { missing: vec![ForgeRepoMissing { name: "ada/x".into(), why: "a\u{202E}b".into() }], ..ForgeReposAnswer::default() }, "why");
}
