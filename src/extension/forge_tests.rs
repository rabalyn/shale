//! The seam between the forge views and the add-on, against a link that records the requests and answers as each test says (FRG-130, EXT-300 to EXT-304): no
//! helper runs, and nothing waits.

use super::testing::RecordingLink;
use super::*;
use crate::extension::check::{check, Checked, Incoming};
use serde_json::json;
use shale_source_protocol::framing::Message;
use shale_source_protocol::{FORGE_CHANGED, FORGE_COMMENTS, FORGE_ITEM, FORGE_LIST, FORGE_RUNS, FORGE_VIEW};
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

// spec: FRG-137
#[test]
fn frg_137_a_commit_detail_carries_its_whole_message() {
    let (link, mut source) = rig();
    let mut commit = item_json("abc1234");
    commit["kind"] = json!("commit");
    link.answer(FORGE_ITEM, json!({"detail": {"item": commit, "commit": {"message": "Subject\n\nBody of the message", "additions": 3}}, "comments": []}));
    source.command(ForgeCommand::Item(ItemKey { r: repo(ItemKind::Commit), id: "abc1234".into() }));
    assert_eq!(link.sent(FORGE_ITEM)[0]["kind"], "commit");
    let got = polled(&mut source);
    let ForgeUpdate::Item { detail, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!(detail.message, "Subject\n\nBody of the message");
}

fn runs_answer() -> Value {
    json!({"runs": [{
        "id": "9001", "name": "build", "branch": "main", "event": "push", "status": "failure", "started": "2026-12-10T09:00:00Z", "url": "https://x.test/runs/1",
        "jobs": [{"name": "compile", "ci": "success", "url": "https://x.test/j/1"}, {"name": "test", "ci": "failure"}]
    }], "next_page": null, "fetched_at": "2026-12-10T10:00:00Z"})
}

// spec: FRG-137
#[test]
fn frg_137_runs_are_listed_by_forge_runs_and_the_detail_of_a_run_is_the_run_with_its_jobs() {
    let (link, mut source) = rig();
    link.answer(FORGE_RUNS, runs_answer());
    source.command(ForgeCommand::List(ListKey { r: repo(ItemKind::Run), filter: forge::Filter::default(), page: 1 }));
    source.command(ForgeCommand::Runs { account: "a1".into(), repo: "o/n".into() });
    assert_eq!(link.sent(FORGE_RUNS).len(), 2);
    assert_eq!(link.sent(FORGE_RUNS)[0], json!({"account": "a1", "repo": "o/n", "branch": null, "page": 1}));
    let got = polled(&mut source);
    let ForgeUpdate::List { items, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!((items[0].id.as_str(), items[0].title.as_str(), items[0].ci, items[0].author.as_str(), items[0].head.as_str()), ("9001", "build", Ci::Failed, "push", "main"), "the event stands where the author does");
    assert!(matches!(&got[1], ForgeUpdate::Runs { items, .. } if items.len() == 1));
    // the detail of a run needs no request: the run came in the list
    source.command(ForgeCommand::Item(ItemKey { r: repo(ItemKind::Run), id: "9001".into() }));
    assert!(link.sent(FORGE_ITEM).is_empty());
    let got = polled(&mut source);
    let ForgeUpdate::Item { detail, .. } = &got[0] else { panic!("{got:?}") };
    assert_eq!(detail.checks.iter().map(|c| (c.name.as_str(), c.ci)).collect::<Vec<_>>(), [("compile", Ci::Passed), ("test", Ci::Failed)]);
    source.command(ForgeCommand::Item(ItemKey { r: repo(ItemKind::Run), id: "1".into() }));
    assert!(matches!(&polled(&mut source)[0], ForgeUpdate::Failed { what: Failed::Item(_), .. }), "a run that is not held is a failure in words");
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
    assert_eq!(features("forge"), [feature::FORGE]);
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
