//! The seam between the forge views and the add-on, against a link that records the requests and answers as each test says (FRG-130, EXT-300 to EXT-304): no
//! helper runs, and nothing waits.

use super::testing::RecordingLink;
use super::*;
use crate::extension::check::{check, Checked, Incoming};
use serde_json::json;
use shale_source_protocol::framing::Message;
use shale_source_protocol::{FORGE_ACT, FORGE_ACT_LOOKUP, FORGE_CHANGED, FORGE_COMMENTS, FORGE_ITEM, FORGE_JOB_LOG, FORGE_LIST, FORGE_REPOS, FORGE_RUN, FORGE_RUNS, FORGE_STATUSES, FORGE_VIEW};
use std::collections::HashSet;

fn rig() -> (Arc<RecordingLink>, ProtocolForgeSource) {
    let link = Arc::new(RecordingLink::default());
    let source = ProtocolForgeSource::new(link.clone(), Arc::default(), Arc::default());
    (link, source)
}

fn record(url: &str, kind: &str) -> shale_source_protocol::AccountRecord {
    shale_source_protocol::AccountRecord { name: "Home".into(), url: url.into(), folder: String::new(), values: json!({"kind": kind, "repos": [{"name": "o/n"}]}).as_object().unwrap().clone() }
}

fn repo(kind: ItemKind) -> forge::ForgeRef {
    forge::ForgeRef::new("a1", "o/n", kind)
}

fn item_json(id: &str) -> Value {
    json!({
        "account": "a1", "repo": "o/n", "kind": "issue", "id": id, "title": "A title", "state": "open",
        "labels": [{"name": "bug", "colour": "d73a4a"}], "author": {"login": "ada"}, "updated": "2026-12-10T10:00:00Z",
        "comment_count": 3, "ci": "failure", "url": "https://git.example.test/o/n/issues/12"
    })
}

fn list_key(page: u32) -> ListKey {
    ListKey { r: repo(ItemKind::Issue), filter: forge::Filter { state: StateFilter::Closed, mine: true, labels: vec!["bug".into()], query: "q".into(), ..Default::default() }, page }
}

/// The updates of the next poll, without the first "the helper runs".
fn polled(source: &mut ProtocolForgeSource) -> Vec<ForgeUpdate> {
    let mut all = source.poll();
    if all.first() == Some(&ForgeUpdate::Running(true)) {
        all.remove(0);
    }
    all
}

// spec: FRG-130
#[test]
fn frg_130_a_list_command_becomes_a_forge_list_request_and_the_answer_plain_rows() {
    let (link, mut source) = rig();
    link.answer(FORGE_LIST, json!({"items": [item_json("12")], "next_page": 3, "total": 412, "stale": true, "fetched_at": "2026-12-10T10:00:00Z"}));
    source.command(ForgeCommand::List(list_key(2)));
    assert_eq!(
        link.sent(FORGE_LIST),
        [json!({"account": "a1", "repo": "o/n", "kind": "issue", "filter": {"state": "closed", "mine": true, "assigned": false, "review_requested": false, "labels": ["bug"], "label_join": "or", "query": "q"}, "page": 2, "per_page": 30})],
        "the filter and the page are the request's"
    );
    let got = polled(&mut source);
    let [ForgeUpdate::List { key, items, next_page, total, stale, fetched, .. }] = got.as_slice() else { panic!("one list: {got:?}") };
    assert_eq!((key, *next_page, *total, *stale, *fetched), (&list_key(2), Some(3), Some(412), true, 1_796_896_800));
    let i = &items[0];
    assert_eq!((i.id.as_str(), i.title.as_str(), i.state, i.author.as_str(), i.comments, i.ci, i.updated), ("12", "A title", ItemState::Open, "ada", 3, Ci::Failed, 1_796_896_800));
    assert_eq!(i.labels, [Label { name: "bug".into(), colour: Some([0xd7, 0x3a, 0x4a]) }]);
    assert!(polled(&mut source).is_empty(), "an answer is handed out once");
}

// spec: FRG-140
#[test]
fn frg_140_the_label_join_of_the_filter_goes_out_with_the_list_request() {
    let (link, mut source) = rig();
    link.answer(FORGE_LIST, json!({"items": [], "next_page": null, "total": 0, "stale": false, "fetched_at": "2026-12-10T10:00:00Z"}));
    let mut key = list_key(1);
    key.filter.labels = vec!["bug".into(), "ui".into()];
    key.filter.label_join = LabelJoin::And;
    source.command(ForgeCommand::List(key));
    let sent = link.sent(FORGE_LIST);
    assert_eq!((sent[0]["filter"]["labels"].clone(), sent[0]["filter"]["label_join"].clone()), (json!(["bug", "ui"]), json!("and")));
}

// spec: FRG-130
#[test]
fn frg_130_an_item_command_asks_for_the_item_and_a_comments_command_for_the_next_page() {
    let (link, mut source) = rig();
    link.answer(
        FORGE_ITEM,
        json!({
            "detail": {"item": item_json("12"), "body_markdown": "Body <script>", "created": "2026-12-09T10:00:00Z", "milestone": "0.9"},
            "comments": [{"id": "c1", "author": {"login": "bo"}, "body_markdown": "hi", "created": "2026-12-09T11:00:00Z"}],
            "comments_next_page": 2, "fetched_at": "2026-12-10T10:00:00Z"
        }),
    );
    link.answer(FORGE_COMMENTS, json!({"comments": [{"id": "c2", "body_markdown": "more"}], "next_page": null}));
    let key = ItemKey { r: repo(ItemKind::Issue), id: "12".into() };
    source.command(ForgeCommand::Item(key.clone()));
    source.command(ForgeCommand::Comments { key: key.clone(), page: 2 });
    assert_eq!(link.sent(FORGE_ITEM), [json!({"account": "a1", "repo": "o/n", "kind": "issue", "id": "12"})]);
    assert_eq!(link.sent(FORGE_COMMENTS), [json!({"account": "a1", "repo": "o/n", "kind": "issue", "id": "12", "page": 2})]);
    let got = polled(&mut source);
    let ForgeUpdate::Item { detail, comments, next_page, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!(
        (detail.body.as_str(), detail.milestone.as_str(), detail.created, comments[0].author.as_str(), *next_page),
        ("Body <script>", "0.9", 1_796_810_400, "bo", Some(2)),
        "the body arrives as the forge wrote it: the views make it safe"
    );
    let ForgeUpdate::Comments { comments, next_page, .. } = &got[1] else { panic!("{got:?}") };
    assert_eq!((comments[0].id.as_str(), comments[0].author.as_str(), *next_page), ("c2", "", None));
}

// spec: FRG-137, FRG-280
#[test]
fn frg_137_a_commit_detail_carries_its_whole_message() {
    let (link, mut source) = rig();
    let mut commit = item_json("abc1234");
    commit["kind"] = json!("commit");
    link.answer(FORGE_ITEM, json!({"detail": {"item": commit, "commit": {"message": "Subject\n\nBody of the message", "additions": 3, "files_changed": 7}}, "comments": []}));
    source.command(ForgeCommand::Item(ItemKey { r: repo(ItemKind::Commit), id: "abc1234".into() }));
    assert_eq!(link.sent(FORGE_ITEM)[0]["kind"], "commit");
    let got = polled(&mut source);
    let ForgeUpdate::Item { detail, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!(detail.message, "Subject\n\nBody of the message");
    // spec: FRG-280. the break: `files: None` in `detail_in`
    assert_eq!(detail.files, Some(7));
}

fn runs_answer() -> Value {
    json!({"runs": [{
        "id": "9001", "name": "build", "branch": "main", "event": "push", "status": "failure", "started": "2026-12-10T09:00:00Z", "url": "https://x.test/runs/1",
        "jobs": [{"id": "77", "name": "compile", "ci": "success", "url": "https://x.test/j/1"}, {"name": "test", "ci": "failure"}]
    }], "next_page": null, "fetched_at": "2026-12-10T10:00:00Z"})
}

// spec: FRG-137, FRG-231
#[test]
fn frg_137_runs_are_listed_by_forge_runs_and_the_detail_of_a_run_is_asked_with_forge_run_and_its_jobs_are_the_checks() {
    let (link, mut source) = rig();
    link.answer(FORGE_RUNS, runs_answer());
    link.answer(
        FORGE_RUN,
        json!({"run": {"id": "9001", "name": "build", "branch": "main", "event": "push", "status": "failure", "started": "2026-12-10T09:00:00Z", "duration_s": 95, "sha": "abcdef0123",
            "url": "https://x.test/runs/1", "jobs": [{"id": "77", "name": "compile", "ci": "success", "url": "https://x.test/j/1"}, {"name": "test", "ci": "failure"}]}, "stale": true, "fetched_at": "2026-12-10T10:00:00Z"}),
    );
    source.command(ForgeCommand::List(ListKey { r: repo(ItemKind::Run), filter: forge::Filter::default(), page: 1 }));
    source.command(ForgeCommand::Runs { account: "a1".into(), repo: "o/n".into() });
    assert_eq!(link.sent(FORGE_RUNS).len(), 2);
    assert_eq!(link.sent(FORGE_RUNS)[0], json!({"account": "a1", "repo": "o/n", "branch": null, "page": 1}));
    let got = polled(&mut source);
    let ForgeUpdate::List { items, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!((items[0].id.as_str(), items[0].title.as_str(), items[0].ci, items[0].author.as_str(), items[0].head.as_str()), ("9001", "build", Ci::Failed, "push", "main"), "the event stands where the author does");
    assert!(matches!(&got[1], ForgeUpdate::Runs { items, .. } if items.len() == 1));
    // the detail of a run is asked for with its own request: the run, then its jobs
    source.command(ForgeCommand::Item(ItemKey { r: repo(ItemKind::Run), id: "9001".into() }));
    assert_eq!(link.sent(FORGE_RUN), [json!({"account": "a1", "repo": "o/n", "id": "9001"})]);
    assert!(link.sent(FORGE_ITEM).is_empty(), "a run is not an item of forge/item");
    let got = polled(&mut source);
    let ForgeUpdate::Item { detail, stale, comments, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!(detail.checks.iter().map(|c| (c.name.as_str(), c.ci)).collect::<Vec<_>>(), [("compile", Ci::Passed), ("test", Ci::Failed)]);
    assert_eq!(detail.checks.iter().map(|c| c.job.as_str()).collect::<Vec<_>>(), ["77", ""], "the number of a job, by which its log is asked (FRG-234)");
    assert_eq!((detail.item.id.as_str(), detail.item.ci, detail.item.duration_s, detail.item.sha.as_str(), *stale, comments.len()), ("9001", Ci::Failed, Some(95), "abcdef0123", true, 0));
    // a run the forge does not have is a failure in words, and an unreadable answer a generic one
    link.fail_with(FORGE_RUN, "The forge does not have this.");
    source.command(ForgeCommand::Item(ItemKey { r: repo(ItemKind::Run), id: "1".into() }));
    assert!(matches!(&polled(&mut source)[0], ForgeUpdate::Failed { what: Failed::Item(_), why } if why.contains("does not have")));
}

// spec: FRG-231
#[test]
fn frg_231_the_branch_typed_in_the_filter_box_of_a_list_of_runs_is_the_branch_asked_for() {
    let (link, mut source) = rig();
    link.answer(FORGE_RUNS, runs_answer());
    let filter = forge::Filter { query: "  feature/x ".into(), ..Default::default() };
    source.command(ForgeCommand::List(ListKey { r: repo(ItemKind::Run), filter, page: 2 }));
    assert_eq!(link.sent(FORGE_RUNS), [json!({"account": "a1", "repo": "o/n", "branch": "feature/x", "page": 2})]);
}

// spec: FRG-230
#[test]
fn frg_230_checks_are_asked_with_forge_statuses_and_come_back_as_a_state_with_a_check_each_and_a_pull_request_has_the_sha_of_its_head() {
    let (link, mut source) = rig();
    link.answer(FORGE_STATUSES, json!({"state": "failure", "statuses": [{"context": "lint", "ci": "failure", "url": "https://x.test/1"}, {"context": "build", "ci": "success"}], "fetched_at": "2026-12-10T10:00:00Z"}));
    source.command(ForgeCommand::Checks { account: "a1".into(), repo: "o/n".into(), sha: "abcdef0".into() });
    assert_eq!(link.sent(FORGE_STATUSES), [json!({"account": "a1", "repo": "o/n", "sha": "abcdef0"})]);
    let got = polled(&mut source);
    let [ForgeUpdate::Checks { account, repo, sha, state, checks, .. }] = got.as_slice() else { panic!("{got:?}") };
    assert_eq!((account.as_str(), repo.as_str(), sha.as_str(), *state), ("a1", "o/n", "abcdef0", Ci::Failed));
    assert_eq!(checks.iter().map(|c| (c.name.as_str(), c.ci, c.url.as_str())).collect::<Vec<_>>(), [("lint", Ci::Failed, "https://x.test/1"), ("build", Ci::Passed, "")]);
    // a failure is a failure of these checks, in words
    link.fail_with(FORGE_STATUSES, "The forge does not have this.");
    source.command(ForgeCommand::Checks { account: "a1".into(), repo: "o/n".into(), sha: "abcdef1".into() });
    assert!(matches!(&polled(&mut source)[0], ForgeUpdate::Failed { what: Failed::Checks { sha, .. }, .. } if sha == "abcdef1"));
    // a pull request carries the sha of its head, a run the sha of its commit
    let mut pull = item_json("7");
    pull["kind"] = json!("pull");
    pull["head_sha"] = json!("0123456789abcdef");
    link.answer(FORGE_LIST, json!({"items": [pull], "fetched_at": "2026-12-10T10:00:00Z"}));
    source.command(ForgeCommand::List(list_key(1)));
    let got = polled(&mut source);
    let ForgeUpdate::List { items, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!(items[0].sha, "0123456789abcdef");
    assert_eq!(items[0].duration_s, None);
    link.answer(FORGE_RUNS, json!({"runs": [{"id": "1", "name": "ci", "sha": "fedcba9876", "duration_s": 12}]}));
    source.command(ForgeCommand::Runs { account: "a1".into(), repo: "o/n".into() });
    let got = polled(&mut source);
    let ForgeUpdate::Runs { items, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!((items[0].sha.as_str(), items[0].duration_s), ("fedcba9876", Some(12)));
}

// spec: FRG-130
#[test]
fn frg_130_a_failure_is_one_line_of_words_an_unreadable_answer_a_generic_one_and_an_unanswered_request_waits_without_blocking() {
    let (link, mut source) = rig();
    link.fail_with(FORGE_LIST, "rate limited: try again in 40 s");
    link.answer(FORGE_ITEM, json!({"nonsense": 1}));
    source.command(ForgeCommand::List(list_key(1)));
    source.command(ForgeCommand::Item(ItemKey { r: repo(ItemKind::Issue), id: "12".into() }));
    source.command(ForgeCommand::Comments { key: ItemKey { r: repo(ItemKind::Issue), id: "12".into() }, page: 2 });
    let got = polled(&mut source);
    assert_eq!(got.len(), 2, "the third request has no answer: nothing waits for it: {got:?}");
    assert_eq!(got[0], ForgeUpdate::Failed { what: Failed::List(list_key(1)), why: "rate limited: try again in 40 s".into() });
    assert!(matches!(&got[1], ForgeUpdate::Failed { what: Failed::Item(_), why } if why.contains("cannot read") && !why.contains("nonsense")), "what the add-on sent is not echoed: {got:?}");
    assert!(polled(&mut source).is_empty(), "still no answer, still no wait");
}

// spec: FRG-280
#[test]
fn frg_280_the_add_on_s_too_big_is_its_own_update_and_not_a_forge_that_did_not_answer() {
    let (link, mut source) = rig();
    source.command(ForgeCommand::List(list_key(1)));
    link.complete(0, Err(RpcError::new(shale_source_protocol::ANSWER_TOO_BIG, "too big")));
    assert_eq!(polled(&mut source), [ForgeUpdate::TooBig(Failed::List(list_key(1)))]);
}

// spec: FRG-012, FRG-130
#[test]
fn frg_012_an_item_with_a_control_or_direction_character_is_refused_by_the_check_and_a_hostile_body_arrives_as_text() {
    let (link, mut source) = rig();
    let mut bad = item_json("1");
    bad["title"] = json!("Evil\u{7}title");
    link.answer(FORGE_LIST, json!({"items": [bad]}));
    source.command(ForgeCommand::List(list_key(1)));
    assert!(matches!(&polled(&mut source)[0], ForgeUpdate::Failed { what: Failed::List(_), .. }), "the host's check of EXT-301 refuses it");
    let mut bidi = item_json("1");
    bidi["title"] = json!("Evil\u{202E}gnp");
    link.answer(FORGE_LIST, json!({"items": [bidi]}));
    source.command(ForgeCommand::List(list_key(1)));
    assert!(matches!(&polled(&mut source)[0], ForgeUpdate::Failed { .. }));
}

// spec: FRG-130
#[test]
fn frg_130_the_keys_on_screen_go_out_as_forge_view_and_their_answer_is_dropped() {
    let (link, mut source) = rig();
    link.answer(FORGE_VIEW, json!({}));
    source.command(ForgeCommand::View { visible: vec!["a1/o/n/issue/".into(), "a1/o/n/issue/12".into()] });
    assert_eq!(link.sent(FORGE_VIEW), [json!({"visible": ["a1/o/n/issue/", "a1/o/n/issue/12"]})]);
    assert!(polled(&mut source).is_empty());
}

// spec: FRG-130
#[test]
fn frg_130_the_views_are_told_once_when_the_helper_cannot_run_and_once_when_it_can_again() {
    let (link, mut source) = rig();
    assert_eq!(source.poll(), [ForgeUpdate::Running(true)]);
    assert!(source.poll().is_empty());
    *link.status.lock().unwrap() = Some(Status::CrashLoop);
    assert_eq!(source.poll(), [ForgeUpdate::Running(false)]);
    assert!(source.poll().is_empty(), "said once");
    *link.status.lock().unwrap() = Some(Status::Refused("no common version".into()));
    assert!(source.poll().is_empty(), "still not running: nothing new to say");
    *link.status.lock().unwrap() = Some(Status::Stopped);
    assert_eq!(source.poll(), [ForgeUpdate::Running(true)], "a stopped helper starts with the next request: that is not a failure");
}

// spec: FRG-130
#[test]
fn frg_130_what_the_add_on_says_changed_reaches_the_views_and_the_inbox_is_capped() {
    let inbox: Inbox = Arc::default();
    let link = Arc::new(RecordingLink::default());
    let mut source = ProtocolForgeSource::new(link, Arc::clone(&inbox), Arc::default());
    put(&inbox, ForgeChanged { account: "a1".into(), keys: vec!["a1/o/n/issue/".into()] });
    assert_eq!(polled(&mut source), [ForgeUpdate::Changed { account: "a1".into(), keys: vec!["a1/o/n/issue/".into()] }]);
    for _ in 0..MAX_CHANGED + 5 {
        put(&inbox, ForgeChanged { account: "a1".into(), keys: vec![] });
    }
    assert_eq!(polled(&mut source).len(), MAX_CHANGED, "a flood is cut");
    let mine = ForgeChanged { account: "seam-test-account".into(), keys: vec!["k".into()] };
    push_changed(mine.clone());
    assert!(lock(changed_inbox()).contains(&mine), "the window's own inbox takes what the host drained");
}

// spec: FRG-130, EXT-300
#[test]
fn frg_130_forge_changed_passes_the_host_check_for_an_account_it_knows_only() {
    let known: HashSet<String> = ["a1".to_string()].into();
    let changed = ForgeChanged { account: "a1".into(), keys: vec!["a1/o/n/issue/".into()] };
    assert!(matches!(check(Message::notification(FORGE_CHANGED, &changed), &known), Ok(Checked::Incoming(Incoming::Forge(c))) if c == changed));
    let stranger = ForgeChanged { account: "other".into(), keys: vec![] };
    assert!(check(Message::notification(FORGE_CHANGED, &stranger), &known).is_err(), "an account the extension never reported");
    let flood = ForgeChanged { account: "a1".into(), keys: (0..1001).map(|i| format!("k{i}")).collect() };
    assert!(check(Message::notification(FORGE_CHANGED, &flood), &known).is_err(), "too many keys");
}

// spec: FRG-026, FRG-130
#[test]
fn frg_026_only_the_forge_add_on_is_offered_the_feature_and_the_link_starts_it_for_its_accounts() {
    assert_eq!(features("forge"), [feature::FORGE, feature::HTTP_TAIL]);
    assert!(features("matrix").is_empty() && features("zammad").is_empty());
    let link = AddonLink::new("forge-seam-link");
    let pending = ForgeLink::request(&link, FORGE_LIST, json!({}));
    assert!(pending.wait(Duration::ZERO).is_none(), "the helper is not there: the request waits and nothing blocks");
    assert!(link.take_wants().start, "the request asked for the start");
    ForgeLink::allow_account(&link, "a1");
    assert_eq!(link.take_wants().accounts, ["a1"]);
    assert_eq!(ForgeLink::status(&link), Status::Stopped);
    let (recording, _) = rig();
    ForgeLink::allow_account(&*recording, "a2");
    assert_eq!(*recording.accounts.lock().unwrap(), ["a2"]);
}

// spec: FRG-130
#[test]
fn frg_130_the_colour_of_the_protocol_becomes_plain_values() {
    assert_eq!(colour_in("0075ca"), Some([0, 0x75, 0xca]));
    assert_eq!((colour_in(""), colour_in("zzzzzz"), colour_in("fff")), (None, None, None));
}

// spec: FRG-114, FRG-130
#[test]
fn frg_114_the_helper_is_told_the_account_before_its_first_request_again_after_a_change_and_after_a_start_and_when_it_is_removed() {
    let link = Arc::new(RecordingLink::default());
    let records: Records = Arc::default();
    let mut source = ProtocolForgeSource::new(link.clone(), Arc::default(), records.clone());
    records.lock().unwrap().insert("a1".into(), record("https://git.example.test", "forgejo"));
    source.command(ForgeCommand::List(list_key(1)));
    let order: Vec<String> = link.requests.lock().unwrap().iter().map(|(m, _)| m.clone()).collect();
    assert_eq!(order, [methods::INVOKE, FORGE_LIST], "the account comes before the first request");
    let told = &link.sent(methods::INVOKE)[0];
    assert_eq!((told["account"].as_str(), told["action"].as_str(), told["record"]["url"].as_str(), told["record"]["repos"][0]["name"].as_str()), (Some("a1"), Some("account"), Some("https://git.example.test"), Some("o/n")));
    assert!(told["record"].get("token").is_none(), "the settings only");
    source.command(ForgeCommand::List(list_key(2)));
    source.poll();
    assert_eq!(link.sent(methods::INVOKE).len(), 1, "told once while nothing changed");
    records.lock().unwrap().insert("a1".into(), record("https://git2.example.test", "forgejo"));
    source.poll();
    assert_eq!(link.sent(methods::INVOKE).len(), 2, "a change sends it again");
    *link.generation.lock().unwrap() = 1;
    source.poll();
    assert_eq!(link.sent(methods::INVOKE).len(), 3, "so does a new start of the helper");
    records.lock().unwrap().clear();
    source.poll();
    let all = link.sent(methods::INVOKE);
    assert_eq!((all.len(), all[3]["action"].as_str(), all[3]["account"].as_str()), (4, Some("account_removed"), Some("a1")));
    source.poll();
    assert_eq!(link.sent(methods::INVOKE).len(), 4, "removed once");
}

// ---------------------------------------------------------------- the writes (FRG-183, FRG-184)

/// A source whose account `a1` may write (or may not).
fn writer(write: bool) -> (Arc<RecordingLink>, ProtocolForgeSource) {
    let link = Arc::new(RecordingLink::default());
    let records: Records = Arc::default();
    let mut r = record("https://git.example.test", "forgejo");
    r.values.insert("write".into(), json!(write));
    records.lock().unwrap().insert("a1".into(), r);
    let source = ProtocolForgeSource::new(link.clone(), Arc::default(), records);
    (link, source)
}

fn comment_act(body: &str) -> forge::Act {
    forge::Act::Comment { repo: "o/n".into(), kind: ItemKind::Issue, number: 12, body: body.into() }
}

fn act_cmd(send: u64, act: forge::Act) -> ForgeCommand {
    ForgeCommand::Act { send, account: "a1".into(), act }
}

/// The outcomes of the writes in the next poll.
fn outcomes(source: &mut ProtocolForgeSource) -> Vec<(u64, ActOutcome)> {
    polled(source).into_iter().filter_map(|u| if let ForgeUpdate::Acted { send, outcome } = u { Some((send, outcome)) } else { None }).collect()
}

fn comment_json() -> Value {
    json!({"id": "c9", "author": {"login": "ada"}, "body_markdown": "posted", "created": "2026-12-10T10:00:00Z"})
}

// spec: FRG-183
#[test]
fn frg_183_a_write_is_one_request_with_the_typed_action_and_nothing_else_leaves() {
    let (link, mut source) = writer(true);
    link.answer(FORGE_ACT, json!({"result": {"type": "comment", "comment": comment_json()}}));
    source.command(act_cmd(7, comment_act("hi <b>there</b>")));
    assert_eq!(link.sent(FORGE_ACT), [json!({"account": "a1", "action": {"type": "comment", "repo": "o/n", "kind": "issue", "number": 12, "body": "hi <b>there</b>"}})], "the text goes as it is");
    let got = outcomes(&mut source);
    assert!(matches!(got.as_slice(), [(7, ActOutcome::Done(Done::Comment(c)))] if c.id == "c9" && c.body == "posted"), "{got:?}");
    assert!(outcomes(&mut source).is_empty(), "an outcome is handed out once");
}

// spec: FRG-183, FRG-184
#[test]
fn frg_184_a_write_for_an_account_that_may_not_write_or_is_unknown_or_not_well_formed_is_refused_here_and_sends_nothing() {
    let (link, mut source) = writer(false);
    source.command(act_cmd(1, comment_act("text")));
    let (link2, mut source2) = writer(true);
    source2.command(ForgeCommand::Act { send: 2, account: "stranger".into(), act: comment_act("text") });
    source2.command(act_cmd(3, comment_act("")));
    source2.command(act_cmd(4, forge::Act::CreateIssue { repo: "no spaces allowed".into(), title: "t".into(), body: String::new(), labels: vec![] }));
    let first = outcomes(&mut source);
    let rest = outcomes(&mut source2);
    assert!(matches!(first.as_slice(), [(1, ActOutcome::Refused(why))] if why.contains("may not write")), "{first:?}");
    assert_eq!(rest.len(), 3);
    assert!(rest.iter().all(|(_, o)| matches!(o, ActOutcome::Refused(_))), "{rest:?}");
    assert!(link.sent(FORGE_ACT).is_empty() && link2.sent(FORGE_ACT).is_empty(), "no request left for any of them");
}

/// An answer of the add-on to a write and what the host must make of it.
type ActCase = (Value, fn(&ActOutcome) -> bool);

/// An answer to a look (or the error of the call) and what the host must make of it.
type LookCase = (Result<Value, &'static str>, fn(&Lookup) -> bool);

// spec: FRG-183
#[test]
fn frg_183_every_answer_that_is_not_a_done_write_or_a_typed_refusal_is_not_known() {
    let cases: [ActCase; 8] = [
        (json!({"result": {"type": "item", "item": item_json("13")}}), |o| matches!(o, ActOutcome::Done(Done::Item(i)) if i.id == "13")),
        (json!({"result": {"type": "reactions", "reactions": [{"content": "+1", "count": 2, "mine": true}]}}), |o| matches!(o, ActOutcome::Done(Done::Reactions(r)) if r[0].mine && r[0].count == 2)),
        (json!({"result": {"type": "refused", "message": "no permission"}}), |o| matches!(o, ActOutcome::Refused(m) if m == "no permission")),
        (json!({"result": {"type": "unsure", "message": "timed out"}}), |o| matches!(o, ActOutcome::Unsure(m) if m == "timed out")),
        (json!({"result": {"type": "a_result_of_the_future"}}), |o| matches!(o, ActOutcome::Unsure(_))),
        (json!({"nonsense": 1}), |o| matches!(o, ActOutcome::Unsure(m) if !m.contains("nonsense"))),
        (json!({"result": {"type": "refused", "message": ""}}), |o| matches!(o, ActOutcome::Unsure(_))),
        (json!(null), |o| matches!(o, ActOutcome::Unsure(_))),
    ];
    for (answer, expected) in cases {
        let (link, mut source) = writer(true);
        link.answer(FORGE_ACT, answer.clone());
        source.command(act_cmd(1, comment_act("text")));
        let got = outcomes(&mut source);
        assert!(got.len() == 1 && expected(&got[0].1), "{answer}: {got:?}");
    }
}

// spec: FRG-183
#[test]
fn frg_183_an_error_a_hung_request_and_a_helper_that_ended_are_not_known_and_are_never_lost() {
    let (link, mut source) = writer(true);
    link.fail_with(FORGE_ACT, "the add-on said no");
    source.command(act_cmd(1, comment_act("a")));
    let got = outcomes(&mut source);
    assert!(matches!(got.as_slice(), [(1, ActOutcome::Unsure(m))] if m == "the add-on said no"), "an error of the request is not known: {got:?}");
    // no answer yet: nothing is dropped and nothing is made up; the request waits (the host has no timeout of its own for it)
    let (link, mut source) = writer(true);
    source.command(act_cmd(2, comment_act("b")));
    for _ in 0..5 {
        assert!(outcomes(&mut source).is_empty());
    }
    link.hang_up();
    let got = outcomes(&mut source);
    assert!(matches!(got.as_slice(), [(2, ActOutcome::Unsure(_))]), "a helper that ended: {got:?}");
    // an error with no words of its own still says that it is not known
    let (link, mut source) = writer(true);
    source.command(act_cmd(3, comment_act("c")));
    let n = link.requests.lock().unwrap().iter().position(|(m, _)| m == FORGE_ACT).expect("the write was requested");
    link.complete(n, Err(RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "")));
    let got = outcomes(&mut source);
    assert!(matches!(got.as_slice(), [(3, ActOutcome::Unsure(m))] if !m.is_empty()), "{got:?}");
}

// spec: FRG-183, EXT-201
#[test]
fn frg_183_a_write_that_is_too_long_to_send_is_refused_and_so_its_text_can_be_sent_again() {
    let (link, mut source) = writer(true);
    source.command(act_cmd(1, comment_act("long")));
    let n = link.requests.lock().unwrap().iter().position(|(m, _)| m == FORGE_ACT).expect("the write was requested");
    link.complete(n, Err(RpcError::new(MESSAGE_TOO_LONG, "the request was not sent: it is too long")));
    let got = outcomes(&mut source);
    // the break: take the `MESSAGE_TOO_LONG` arm out of `act_done` and the person is sent to look for a write that never left
    assert!(matches!(got.as_slice(), [(1, ActOutcome::Refused(m))] if m.contains("too long")), "{got:?}");
}

// spec: FRG-183
#[test]
fn frg_183_a_write_is_never_sent_again_not_after_an_error_and_not_after_the_helper_started_again() {
    let (link, mut source) = writer(true);
    link.fail_with(FORGE_ACT, "broke");
    source.command(act_cmd(1, comment_act("only once")));
    assert_eq!(outcomes(&mut source).len(), 1);
    for generation in 1..4 {
        *link.generation.lock().unwrap() = generation;
        source.poll();
        source.command(ForgeCommand::List(list_key(1)));
        source.poll();
    }
    assert_eq!(link.sent(FORGE_ACT).len(), 1, "a restarted helper gets no replay");
    // two presses are two writes, each once
    source.command(act_cmd(2, comment_act("second press")));
    assert_eq!(link.sent(FORGE_ACT).len(), 2);
}

// spec: FRG-183
#[test]
fn frg_183_a_refusal_after_the_helper_started_again_is_not_known_but_one_of_a_request_that_waited_for_the_start_is_kept() {
    let refused = json!({"result": {"type": "refused", "message": "no"}});
    let (link, mut source) = writer(true);
    link.answer(FORGE_ACT, refused.clone());
    source.command(act_cmd(1, comment_act("a")));
    *link.generation.lock().unwrap() = 5;
    let got = outcomes(&mut source);
    assert!(matches!(got.as_slice(), [(1, ActOutcome::Unsure(_))]), "the helper restarted between the request and the answer: {got:?}");
    let (link, mut source) = writer(true);
    link.answer(FORGE_ACT, refused.clone());
    source.command(act_cmd(1, comment_act("a")));
    assert!(matches!(outcomes(&mut source).as_slice(), [(1, ActOutcome::Refused(_))]), "no restart: a typed refusal is a refusal");
    let (link, mut source) = writer(true);
    *link.status.lock().unwrap() = Some(Status::Stopped);
    link.answer(FORGE_ACT, refused);
    source.command(act_cmd(1, comment_act("a")));
    *link.generation.lock().unwrap() = 1;
    assert!(matches!(outcomes(&mut source).as_slice(), [(1, ActOutcome::Refused(_))]), "it waited for the helper to start, and the answer is from that helper");
}

// spec: FRG-189, FRG-183
#[test]
fn frg_183_a_look_sends_reads_only_needs_no_write_permission_and_says_found_not_found_or_still_unknown() {
    let cases: [LookCase; 5] = [
        (Ok(json!({"found": {"type": "comment", "comment": comment_json()}, "checked_at": "2026-12-10T10:00:00Z"})), |l| matches!(l, Lookup::Found(Done::Comment(c)) if c.id == "c9")),
        (Ok(json!({"found": null, "checked_at": "2026-12-10T10:00:00Z"})), |l| matches!(l, Lookup::NotFound)),
        (Err("looked at too many pages"), |l| matches!(l, Lookup::Failed(m) if m.contains("too many pages"))),
        (Ok(json!({"nonsense": 1})), |l| matches!(l, Lookup::Failed(_))),
        (Ok(json!({"found": {"type": "refused", "message": "no"}, "checked_at": "2026-12-10T10:00:00Z"})), |l| matches!(l, Lookup::Failed(_))),
    ];
    for (answer, expected) in cases {
        let (link, mut source) = writer(false);
        match &answer {
            Ok(v) => link.answer(FORGE_ACT_LOOKUP, v.clone()),
            Err(why) => link.fail_with(FORGE_ACT_LOOKUP, why),
        }
        source.command(ForgeCommand::ActLookup { send: 4, account: "a1".into(), act: comment_act("text"), since: 1_796_896_800 - 600 });
        assert_eq!(link.sent(FORGE_ACT_LOOKUP)[0]["since"], "2026-12-10T09:50:00Z", "ten minutes before the first press, as RFC 3339");
        assert!(link.sent(FORGE_ACT).is_empty());
        let got = polled(&mut source);
        assert!(matches!(got.as_slice(), [ForgeUpdate::Looked { send: 4, found }] if expected(found)), "{answer:?}: {got:?}");
    }
}

// spec: FRG-192
#[test]
fn frg_192_an_older_answer_of_the_same_list_never_covers_a_newer_one_in_either_order_of_arrival() {
    for older_first in [true, false] {
        let (link, mut source) = rig();
        source.command(ForgeCommand::List(list_key(1)));
        source.command(ForgeCommand::List(list_key(1)));
        let old = json!({"items": [item_json("1")], "fetched_at": "2026-12-10T10:00:00Z"});
        let new = json!({"items": [item_json("1"), item_json("2")], "fetched_at": "2026-12-10T10:00:01Z"});
        if older_first {
            link.complete(0, Ok(old));
            link.complete(1, Ok(new));
        } else {
            link.complete(1, Ok(new));
            link.complete(0, Ok(old));
        }
        let got = polled(&mut source);
        let lists: Vec<usize> = got.iter().filter_map(|u| if let ForgeUpdate::List { items, .. } = u { Some(items.len()) } else { None }).collect();
        assert_eq!(lists, [2], "older_first {older_first}: only the answer to the newest request is used: {got:?}");
    }
}

// spec: FRG-192
#[test]
fn frg_192_the_failure_of_an_older_request_and_an_older_item_do_not_replace_what_a_newer_one_gave() {
    let (link, mut source) = rig();
    let key = ItemKey { r: repo(ItemKind::Issue), id: "12".into() };
    source.command(ForgeCommand::Item(key.clone()));
    source.command(ForgeCommand::Item(key.clone()));
    let detail = |comments: Vec<Value>| json!({"detail": {"item": item_json("12"), "body_markdown": "b", "created": "2026-12-09T10:00:00Z"}, "comments": comments, "fetched_at": "2026-12-10T10:00:00Z"});
    link.complete(1, Ok(detail(vec![json!({"id": "new", "body_markdown": "the comment that was just written"})])));
    link.complete(0, Err(RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "slow and failed")));
    let got = polled(&mut source);
    assert!(matches!(got.as_slice(), [ForgeUpdate::Item { comments, .. }] if comments.len() == 1 && comments[0].id == "new"), "{got:?}");
    // a later request for the same thing is used again, and different things do not hold each other back
    source.command(ForgeCommand::Item(key));
    source.command(ForgeCommand::Item(ItemKey { r: repo(ItemKind::Issue), id: "13".into() }));
    link.complete(3, Ok(detail(vec![])));
    link.complete(2, Ok(detail(vec![])));
    assert_eq!(polled(&mut source).len(), 2, "two different items, two answers");
}

// spec: EXT-324, FRG-203
#[test]
fn ext_324_a_click_of_follow_never_makes_its_note_in_a_vault_that_was_opened_before_the_forge_answered() {
    use crate::extension::app::services::Services;
    use crate::extension::net::NetService;
    use crate::extension::services::propose::Grant;
    use crate::extension::services::spool::Spool;
    use crate::extension::services::ServiceHandler;
    use crate::vault::Vault;
    use shale_source_protocol::framing::{Id, Request};

    let manifest: shale_source_protocol::Manifest = toml::from_str(include_str!("../../crates/shale-addon-forge/manifest.toml")).expect("the manifest of the forge add-on reads");
    let (work, a, b) = (test_dir::TestDir::new("follow-spool"), test_dir::TestDir::new("follow-vault-a"), test_dir::TestDir::new("follow-vault-b"));
    let services = Services::new(ADDON, Some(&manifest), Arc::new(NetService::new()), Arc::new(Spool::new(&work.join("spool")).unwrap()));
    let link = Arc::new(RecordingLink::default());
    let clicks = Arc::new(Clicks::default());
    let mut source = ProtocolForgeSource::new(link.clone(), Arc::default(), Arc::default()).with_clicks(Arc::clone(&clicks));
    services.set_clicks(clicks);
    let (mut vault_a, mut vault_b) = (Vault::open(&a).unwrap(), Vault::open(&b).unwrap());
    // both vaults let the add-on write: only the host's memory of the click keeps the note out of the second one
    let grant = || Grant { folders: vec!["addons".into()] };
    let key = |id: &str| ItemKey { r: repo(ItemKind::Issue), id: id.into() };
    // what the helper sends when the forge has answered
    let proposes = |id: &str| {
        let text = |key: &str, value: &str| json!({"key": key, "value": {"type": "text", "value": value}});
        let keys = json!([text("forge-account", "a1"), text("forge-id", &format!("o/n#{id}")), text("forge-title", "A title")]);
        let section = json!({"id": "description", "heading": "Description", "block": ["id: description"], "body": {"kind": "markdown", "text": "Text"}});
        let params = json!({"account": "a1", "id": format!("o/n#{id}"), "layout": {"keys": keys, "title": "A title", "sections": [section], "name": format!("n {id} A title"), "month": "2026-12"}});
        let request = Request { id: Id::Number(1), method: methods::VAULT_PROPOSE.into(), params };
        services.handle(&request, &HashSet::from(["a1".to_string()]), &[feature::VAULT_LAYOUT.to_string()])
    };

    // the click is made in the first vault, the second one is opened, then the note is ready
    services.bind(Some(&a), "addons");
    source.command(ForgeCommand::Follow { key: key("1"), update: false, vault: Some(vault_a.root.clone()) });
    services.bind(Some(&b), "addons");
    let refused = proposes("1").expect_err("the click was made in another vault");
    link.complete(0, Err(refused));
    let got = polled(&mut source);
    assert!(matches!(got.as_slice(), [ForgeUpdate::Followed { update: false, result: Err(why), .. }] if *why == tr("forge-follow-other-vault")), "the person is told why: {got:?}");
    assert!(services.apply(&mut vault_b, grant()).is_empty(), "no note in the vault of nobody's click");
    assert!(!b.join("addons").exists(), "no file of it");

    // the same click in the vault that is open makes the note there
    source.command(ForgeCommand::Follow { key: key("1"), update: false, vault: Some(vault_b.root.clone()) });
    proposes("1").expect("the click was made in this vault");
    link.complete(1, Ok(json!({"forge_id": "o/n#1"})));
    let got = polled(&mut source);
    assert!(matches!(got.as_slice(), [ForgeUpdate::Followed { result: Ok(id), .. }] if id == "o/n#1"), "{got:?}");
    assert_eq!(services.apply(&mut vault_b, grant()).len(), 1, "one note");
    assert!(b.join("addons").exists());

    // back in the first vault: the request of the click is over, and nothing is made without one
    services.bind(Some(&a), "addons");
    assert!(proposes("1").is_err(), "nobody asks for it any more");
    assert!(services.apply(&mut vault_a, grant()).is_empty() && !a.join("addons").exists());
}

// spec: FRG-234, EXT-416
#[test]
fn frg_234_a_click_becomes_one_forge_job_log_request_and_a_bad_answer_says_nothing_of_its_text() {
    let (link, mut source) = rig();
    let key = ItemKey { r: repo(ItemKind::Run), id: "9001".into() };
    let ask = |job: &str| ForgeCommand::JobLog { key: key.clone(), job: job.into() };
    link.answer(FORGE_JOB_LOG, json!({"lines": ["one", "two"], "cut": true, "bytes": 70000}));
    source.command(ask("77"));
    assert_eq!(link.sent(FORGE_JOB_LOG), [json!({"account": "a1", "repo": "o/n", "job": "77"})]);
    let got = polled(&mut source);
    let [ForgeUpdate::JobLog { job, log, .. }] = got.as_slice() else { panic!("one log: {got:?}") };
    assert_eq!((job.as_str(), log.lines.as_slice(), log.cut, log.bytes), ("77", ["one".to_string(), "two".to_string()].as_slice(), true, 70000));
    assert!(polled(&mut source).is_empty() && link.sent(FORGE_JOB_LOG).len() == 1, "handed out once, asked once");

    // a line with an escape sequence is not what the add-on may send
    link.answer(FORGE_JOB_LOG, json!({"lines": ["TOKEN=hunter2\u{1b}[31m"]}));
    source.command(ask("78"));
    let got = polled(&mut source);
    assert!(matches!(&got[0], ForgeUpdate::Failed { what: Failed::JobLog { job, .. }, why } if job == "78" && !why.contains("hunter2")), "{got:?}");

    // a number that is none is never sent
    source.command(ask("1/../2"));
    assert!(matches!(&polled(&mut source)[0], ForgeUpdate::Failed { what: Failed::JobLog { .. }, .. }));
    assert_eq!(link.sent(FORGE_JOB_LOG).len(), 2);
}

// spec: FRG-292, EXT-419
#[test]
fn frg_292_favourites_go_out_as_names_and_come_back_with_the_missing_ones() {
    let (link, mut source) = rig();
    link.answer(FORGE_REPOS, json!({"repos": [{"account": "a1", "full_name": "o/n"}], "next_page": null, "missing": [{"name": "o/gone", "why": "Not Found"}]}));
    source.command(ForgeCommand::Favourites { account: "a1".into(), names: vec!["o/n".into(), "o/gone".into()] });
    assert_eq!(link.sent(FORGE_REPOS), [json!({"account": "a1", "page": 1, "names": ["o/n", "o/gone"]})]);
    let got = polled(&mut source);
    let [ForgeUpdate::Favourites { repos, missing, names, .. }] = got.as_slice() else { panic!("{got:?}") };
    assert_eq!((repos.len(), names.len()), (1, 2));
    assert_eq!(missing, &[("o/gone".to_string(), "Not Found".to_string())]);
}

// spec: EXT-419
#[test]
fn ext_419_a_page_of_the_list_goes_out_without_names_and_an_answer_without_the_new_fields_is_read() {
    let (link, mut source) = rig();
    link.answer(FORGE_REPOS, json!({"repos": [{"account": "a1", "full_name": "o/n"}], "next_page": 3}));
    source.command(ForgeCommand::Repos { account: "a1".into(), page: 2 });
    assert_eq!(link.sent(FORGE_REPOS), [json!({"account": "a1", "page": 2})], "an older add-on reads this request");
    let got = polled(&mut source);
    let [ForgeUpdate::Repos { page: 2, next_page: Some(3), .. }] = got.as_slice() else { panic!("{got:?}") };
}
