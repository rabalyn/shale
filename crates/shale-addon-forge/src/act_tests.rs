// spec: FRG-007
//! The tests of the write gate and of the writes (FRG-007, FRG-104, FRG-180, FRG-183 to FRG-186, FRG-188): the account's write permission decides before any request, every
//! write of the three kinds of forge goes out as one request per step and is answered with one of the three typed outcomes, and the pretend forge records every method, path and
//! body, so a test lists exactly what was sent. The pretend forge (`fake_write`) is the one that takes writes; its bodies are written by hand, not recorded.

use super::*;
use crate::fake_write::{Fault, Flavour, Logged, EARLY, OTHER, OWN};
use crate::testkit::{config, list_params, rig, write_rig, WriteRig, ACCOUNT};
use shale_source_protocol::{ForgeItemKind, ForgeItemState, ForgeOpenState, ForgeTarget};

const REPO: &str = crate::fake_server::REPO;

const FLAVOURS: [Flavour; 3] = [Flavour::Github, Flavour::Gitea, Flavour::Gitlab];

fn actions() -> Vec<ForgeAction> {
    vec![
        ForgeAction::Comment { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, body: "hi".into() },
        ForgeAction::React { repo: REPO.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "+1".into(), remove: false },
        ForgeAction::CreateIssue { repo: REPO.into(), title: "t".into(), body: String::new(), labels: vec![] },
        ForgeAction::SetState { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, state: ForgeOpenState::Closed },
        ForgeAction::CreatePull { repo: REPO.into(), head: "a".into(), base: "b".into(), title: "t".into(), body: String::new(), draft: false },
        ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, labels: vec!["bug".into()] },
    ]
}

fn act(r: &WriteRig, action: &ForgeAction) -> ForgeActResult {
    r.engine.act(&r.net, ACCOUNT, action)
}

fn comment_on(number: u64, body: &str) -> ForgeAction {
    ForgeAction::Comment { repo: REPO.into(), kind: ForgeItemKind::Issue, number, body: body.into() }
}

/// A rig of one kind of forge whose account may write, with an issue (1) and a pull request (2) of another person that are there already.
fn seeded(flavour: Flavour) -> WriteRig {
    let r = write_rig(flavour, true);
    assert_eq!(r.fake.seed_issue("Seed issue", "Seed body", OTHER, EARLY), 1);
    assert_eq!(r.fake.seed_pull("feature", "main", "Seed pull", OTHER, EARLY), 2);
    r
}

fn message(result: &ForgeActResult) -> &str {
    match result {
        ForgeActResult::Refused { message } | ForgeActResult::Unsure { message } => message,
        other => panic!("not a refusal or an unsure write: {other:?}"),
    }
}

#[test]
fn frg_007_an_account_that_may_not_write_refuses_every_action_in_words_with_no_request_and_a_cache_that_stays() {
    let r = rig();
    r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    let before = r.fake.count();
    for action in actions() {
        let result = r.engine.act(&r.net, ACCOUNT, &action);
        assert_eq!(result, ForgeActResult::Refused { message: NO_WRITE.into() }, "{action:?}");
        assert!(message(&result).contains("May write"));
    }
    assert_eq!(r.fake.count(), before, "no request, for any action");
    assert!(r.engine.cached(&crate::req::Req::List(list_params(ForgeItemKind::Issue, 1)).key()), "nothing went through, so nothing is dropped");
    // an action the protocol does not know is refused too, and the permission is checked before the shape
    let result = r.engine.act(&r.net, ACCOUNT, &ForgeAction::Unknown);
    assert_eq!(result, ForgeActResult::Refused { message: NO_WRITE.into() });
    // an account the host never described, and a request for a kind of forge without a backend, are refusals as well: nothing was sent
    let nobody = r.engine.act(&r.net, "nobody", &actions()[0]);
    assert!(matches!(&nobody, ForgeActResult::Refused { message } if message.contains("\"nobody\"") && message.contains("Nothing was written")), "{nobody:?}");
    assert_eq!(r.fake.count(), before);
}

#[test]
fn frg_007_with_the_permission_a_malformed_action_is_refused_in_words_and_sends_no_request() {
    let r = rig();
    let mut allowed = config(ACCOUNT);
    allowed.write = true;
    r.engine.set_account(allowed);
    let empty = ForgeAction::Comment { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, body: "  ".into() };
    let mut bad = vec![empty, ForgeAction::Unknown];
    bad.push(ForgeAction::CreateIssue { repo: REPO.into(), title: "two\nlines".into(), body: String::new(), labels: vec![] });
    bad.push(ForgeAction::React { repo: REPO.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "tada".into(), remove: false });
    for action in bad {
        let result = r.engine.act(&r.net, ACCOUNT, &action);
        assert!(matches!(&result, ForgeActResult::Refused { message } if message.contains("not well formed") && message.contains("Nothing was written")), "{action:?}: {result:?}");
    }
    assert_eq!(r.fake.count(), 0, "no write is ever sent for a malformed action");
}

/// Every request of the account that is not a `GET`, as `METHOD path`.
fn writes(r: &WriteRig) -> Vec<String> {
    r.fake.writes().iter().map(Logged::line).collect()
}

/// A request without the numbers and the repository: `POST /repos/R/issues/N/comments`.
fn shape(request: &Logged) -> String {
    let (path, query) = match request.target.split_once('?') {
        Some((p, q)) => (p, format!("?{q}")),
        None => (request.target.as_str(), String::new()),
    };
    let parts: Vec<String> = path.split('/').map(|s| if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) { "N".to_string() } else { s.to_string() }).collect();
    format!("{} {}{query}", request.method, parts.join("/").replace("labowner%2Fforge-lab", "R").replace("labowner/forge-lab", "R"))
}

/// Every write of FRG-180 once (and a reaction put on and taken back, on an item and on a comment), against the seeded issue (1) and pull request (2).
fn script() -> Vec<ForgeAction> {
    let on_comment = ForgeTarget::Comment { kind: ForgeItemKind::Issue, number: 1, id: "100".into() };
    let on_item = ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 };
    let react = |target: &ForgeTarget, content: &str, remove: bool| ForgeAction::React { repo: REPO.into(), target: target.clone(), content: content.into(), remove };
    vec![
        comment_on(1, "hello"),
        ForgeAction::Comment { repo: REPO.into(), kind: ForgeItemKind::Pull, number: 2, body: "on the pull".into() },
        react(&on_item, "+1", false),
        react(&on_item, "+1", true),
        react(&on_comment, "heart", false),
        react(&on_comment, "heart", true),
        ForgeAction::CreateIssue { repo: REPO.into(), title: "New".into(), body: "text".into(), labels: vec!["bug".into()] },
        ForgeAction::SetState { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, state: ForgeOpenState::Closed },
        ForgeAction::SetState { repo: REPO.into(), kind: ForgeItemKind::Pull, number: 2, state: ForgeOpenState::Closed },
        ForgeAction::CreatePull { repo: REPO.into(), head: "feature".into(), base: "main".into(), title: "A pull".into(), body: "why".into(), draft: false },
        ForgeAction::CreatePull { repo: REPO.into(), head: "feature".into(), base: "main".into(), title: "A draft".into(), body: "why".into(), draft: true },
        ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, labels: vec!["docs".into(), "ready".into()] },
        ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Pull, number: 2, labels: vec!["bug".into()] },
    ]
}

fn sorted(shapes: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = shapes.iter().map(|s| (*s).to_string()).collect();
    v.sort();
    v
}

// spec: FRG-180
#[test]
fn frg_180_the_helper_sends_exactly_these_methods_and_paths_for_the_writes_of_each_kind_of_forge() {
    let github = sorted(&[
        "DELETE /repos/R/issues/N/reactions/N",
        "DELETE /repos/R/issues/comments/N/reactions/N",
        "GET /repos/R/issues/N",
        "GET /repos/R/issues/N/reactions?per_page=100&page=1",
        "GET /repos/R/issues/comments/N/reactions?per_page=100&page=1",
        "GET /repos/R/labels?per_page=100&page=1",
        "GET /repos/R/pulls/N",
        "GET /user",
        "PATCH /repos/R/issues/N",
        "PATCH /repos/R/pulls/N",
        "POST /repos/R/issues",
        "POST /repos/R/issues/N/comments",
        "POST /repos/R/issues/N/reactions",
        "POST /repos/R/issues/comments/N/reactions",
        "POST /repos/R/pulls",
        "PUT /repos/R/issues/N/labels",
    ]);
    let gitea = sorted(&[
        "DELETE /repos/R/issues/N/reactions",
        "DELETE /repos/R/issues/comments/N/reactions",
        "GET /repos/R/issues/N",
        "GET /repos/R/issues/N/reactions?limit=50&page=1",
        "GET /repos/R/issues/comments/N/reactions?limit=50&page=1",
        "GET /repos/R/labels?limit=50&page=1",
        "GET /repos/R/pulls/N",
        "GET /user",
        "PATCH /repos/R/issues/N",
        "PATCH /repos/R/pulls/N",
        "POST /repos/R/issues",
        "POST /repos/R/issues/N/comments",
        "POST /repos/R/issues/N/reactions",
        "POST /repos/R/issues/comments/N/reactions",
        "POST /repos/R/pulls",
        "PUT /repos/R/issues/N/labels",
    ]);
    let gitlab = sorted(&[
        "DELETE /projects/R/issues/N/award_emoji/N",
        "DELETE /projects/R/issues/N/notes/N/award_emoji/N",
        "GET /projects/R/issues/N/award_emoji?per_page=100&page=1",
        "GET /projects/R/issues/N/notes/N/award_emoji?per_page=100&page=1",
        "GET /projects/R/labels?per_page=100&page=1",
        "GET /user",
        "POST /projects/R/issues",
        "POST /projects/R/issues/N/award_emoji",
        "POST /projects/R/issues/N/notes",
        "POST /projects/R/issues/N/notes/N/award_emoji",
        "POST /projects/R/merge_requests",
        "POST /projects/R/merge_requests/N/notes",
        "PUT /projects/R/issues/N",
        "PUT /projects/R/merge_requests/N",
    ]);
    for (flavour, expected) in [(Flavour::Github, github), (Flavour::Gitea, gitea), (Flavour::Gitlab, gitlab)] {
        let r = seeded(flavour);
        for action in script() {
            act(&r, &action);
        }
        let mut seen: Vec<String> = r.fake.log().iter().map(shape).collect();
        seen.sort();
        seen.dedup();
        assert_eq!(seen, expected, "{flavour:?}");
        assert!(r.fake.writes().iter().all(|w| !w.follow), "a write never follows a redirect: {flavour:?}");
    }
}

// spec: FRG-186, FRG-185
#[test]
fn frg_186_every_backend_writes_the_same_set_and_answers_with_the_forges_own_item_comment_or_reactions() {
    for flavour in FLAVOURS {
        let r = seeded(flavour);
        let results: Vec<ForgeActResult> = script().iter().map(|a| act(&r, a)).collect();
        let which = format!("{flavour:?}");
        let ForgeActResult::Comment { comment } = &results[0] else { panic!("{which}: {:?}", results[0]) };
        assert_eq!((comment.body_markdown.as_str(), comment.author.as_ref().map(|a| a.login.as_str()), comment.id.as_str()), ("hello", Some(OWN), "100"), "{which}");
        assert!(matches!(&results[1], ForgeActResult::Comment { comment } if comment.body_markdown == "on the pull"), "{which}");
        let reactions = |i: usize| match &results[i] {
            ForgeActResult::Reactions { reactions } => reactions.iter().map(|r| (r.content.clone(), r.count, r.mine)).collect::<Vec<_>>(),
            other => panic!("{which}: {other:?}"),
        };
        assert_eq!(reactions(2), [("+1".to_string(), 1, true)], "{which}");
        assert!(reactions(3).is_empty(), "{which}: taken back");
        assert_eq!(reactions(4), [("heart".to_string(), 1, true)], "{which}");
        assert!(reactions(5).is_empty(), "{which}");
        let item = |i: usize| match &results[i] {
            ForgeActResult::Item { item } => item.clone(),
            other => panic!("{which}: {i}: {other:?}"),
        };
        let created = item(6);
        assert_eq!((created.title.as_str(), created.kind, created.id.as_str(), created.labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>()), ("New", ForgeItemKind::Issue, "3", vec!["bug"]), "{which}");
        assert_eq!((item(7).state, item(7).id), (ForgeItemState::Closed, "1".to_string()), "{which}");
        assert_eq!((item(8).state, item(8).kind), (ForgeItemState::Closed, ForgeItemKind::Pull), "{which}");
        let pull = item(9);
        assert_eq!((pull.title.as_str(), pull.head.as_deref(), pull.base.as_deref(), pull.draft, pull.kind), ("A pull", Some("feature"), Some("main"), false, ForgeItemKind::Pull), "{which}");
        if flavour == Flavour::Gitea {
            assert!(matches!(&results[10], ForgeActResult::Refused { message } if message.contains("draft") && message.contains("Nothing was written")), "{which}: {:?}", results[10]);
        } else {
            let draft = item(10);
            assert!(draft.draft && draft.state == ForgeItemState::Draft, "{which}: {draft:?}");
        }
        assert_eq!(item(11).labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["docs", "ready"], "{which}");
        assert_eq!(item(12).labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["bug"], "{which}");
        // what the forge stored is what the answers say
        assert_eq!(r.fake.stored(1).map(|s| (s.2, s.3)), Some((vec!["docs".to_string(), "ready".to_string()], false)), "{which}");
        assert_eq!(r.fake.note_bodies(1), ["hello"], "{which}");
        // every answer is one the protocol accepts
        for result in &results {
            result.check().unwrap();
        }
        let wanted_writes = if flavour == Flavour::Gitea { 12 } else { 13 };
        assert_eq!(r.fake.writes().len(), wanted_writes, "{which}: one request for each write, none for the refused draft of Gitea: {:?}", writes(&r));
    }
}

// spec: FRG-180, FRG-191
#[test]
fn frg_180_the_text_of_the_person_goes_out_byte_for_byte_in_a_json_body_for_every_kind_of_forge() {
    let typed = "  Lead\r\nCRLF and a tab\there  \n\nunicode: é 日本 \u{1F600} \"quotes\" back\\slash <b>html</b> [[link]] {\"json\": [1,2]}\n\n  ";
    for flavour in FLAVOURS {
        let r = seeded(flavour);
        let commented = act(&r, &comment_on(1, typed));
        assert!(matches!(commented, ForgeActResult::Comment { .. }), "{flavour:?}: {commented:?}");
        let issue = act(&r, &ForgeAction::CreateIssue { repo: REPO.into(), title: "Title with  spaces & ünïcode".into(), body: typed.into(), labels: vec![] });
        assert!(matches!(issue, ForgeActResult::Item { .. }), "{flavour:?}");
        let pull = act(&r, &ForgeAction::CreatePull { repo: REPO.into(), head: "feature".into(), base: "main".into(), title: "T".into(), body: typed.into(), draft: false });
        assert!(matches!(pull, ForgeActResult::Item { .. }), "{flavour:?}");
        // the body of each request is JSON that holds the text exactly
        let bodies: Vec<serde_json::Value> = r.fake.writes().iter().map(|w| serde_json::from_str(&w.body).expect("a JSON body")).collect();
        let key = |v: &serde_json::Value| ["body", "description"].iter().find_map(|k| v.get(*k).and_then(|t| t.as_str()).map(str::to_string));
        assert_eq!(bodies.iter().filter_map(key).collect::<Vec<_>>(), [typed, typed, typed], "{flavour:?}");
        assert_eq!(bodies[1]["title"], "Title with  spaces & ünïcode", "{flavour:?}");
        // and the forge stored the same bytes
        assert_eq!(r.fake.note_bodies(1), [typed], "{flavour:?}");
        assert_eq!(r.fake.stored(3).map(|s| (s.0, s.1)), Some(("Title with  spaces & ünïcode".to_string(), typed.to_string())), "{flavour:?}");
        assert!(r.fake.writes().iter().all(|w| !w.body.contains('\n') && !w.body.contains('\r')), "no raw line break in the JSON of a body: {flavour:?}");
    }
}

// spec: FRG-180
#[test]
fn frg_180_a_repository_number_or_id_that_cannot_be_a_path_part_is_refused_before_any_request() {
    let r = seeded(Flavour::Github);
    for repo in ["o/n?x=1", "o/../n", "../n", "o", "o/n#f", "o/n%2Fx", "o//n", "o/n/", "owner/na\u{e9}me"] {
        let result = act(&r, &ForgeAction::Comment { repo: repo.into(), kind: ForgeItemKind::Issue, number: 1, body: "x".into() });
        assert!(matches!(result, ForgeActResult::Refused { .. }), "{repo:?}: {result:?}");
    }
    let zero = act(&r, &comment_on(0, "x"));
    assert!(matches!(&zero, ForgeActResult::Refused { message } if message.contains("not valid")), "{zero:?}");
    for id in ["1/../2", "12a", "-1", "9999999999999999999"] {
        let target = ForgeTarget::Comment { kind: ForgeItemKind::Issue, number: 1, id: id.into() };
        let result = act(&r, &ForgeAction::React { repo: REPO.into(), target, content: "+1".into(), remove: false });
        assert!(matches!(result, ForgeActResult::Refused { .. }), "{id:?}");
    }
    assert_eq!(r.fake.count(), 0, "nothing was sent for any of them");
}

// spec: FRG-183
#[test]
fn frg_183_a_write_is_sent_once_whatever_happens_and_never_waited_for_and_tried_again() {
    use Fault::{LostAnswer, Network, Status, StoredThen};
    let refused = true;
    let table: Vec<(Fault, bool, bool)> = vec![
        (Status(301), refused, false),
        (Status(400), refused, false),
        (Status(401), refused, false),
        (Status(403), refused, false),
        (Status(404), refused, false),
        (Status(409), refused, false),
        (Status(422), refused, false),
        (Status(429), refused, false),
        (Status(500), !refused, false),
        (Status(502), !refused, false),
        (Status(503), !refused, false),
        (StoredThen(503), !refused, true),
        (LostAnswer("the connection broke while the answer was coming in"), !refused, true),
        (Fault::Garbled, !refused, true),
        (Network("the server took too long to answer"), !refused, false),
        (Network("the connection broke while the request was going out"), !refused, false),
        (Network("could not connect to the server — it is down, the address or port is wrong"), refused, false),
        (Network("the server's name forge.example could not be found — check the address and your network"), refused, false),
        (Network("this account may not connect to forge.example: it is not granted"), refused, false),
        (Network("the secure connection failed — the server's certificate is not trusted"), refused, false),
    ];
    for flavour in FLAVOURS {
        for (fault, is_refused, stored) in &table {
            let r = seeded(flavour);
            r.fake.fail_next_write(fault.clone());
            let result = act(&r, &comment_on(1, "once"));
            assert_eq!(r.fake.writes().len(), 1, "{flavour:?} {fault:?}: exactly one request");
            assert!(r.fake.waits().is_empty(), "{flavour:?} {fault:?}: no back-off, no wait for a Retry-After");
            assert_eq!(r.fake.note_count(), usize::from(*stored), "{flavour:?} {fault:?}: stored or not");
            match (&result, is_refused) {
                (ForgeActResult::Refused { message }, true) => {
                    assert!(message.contains("Nothing was written"), "{message}");
                    if matches!(fault, Fault::Status(400..=499)) {
                        assert!(message.contains("refused by the pretend forge"), "{fault:?}: the forge's words are in it: {message}");
                    }
                }
                (ForgeActResult::Unsure { message }, false) => assert!(message.contains("may have") || message.contains("not known"), "{message}"),
                _ => panic!("{flavour:?} {fault:?}: {result:?}"),
            }
        }
    }
}

// spec: FRG-188
#[test]
fn frg_188_a_read_the_write_needs_first_that_fails_refuses_it_and_one_after_it_makes_it_unsure() {
    for flavour in FLAVOURS {
        let which = format!("{flavour:?}");
        // the labels cannot be read: nothing was sent, so the write is refused
        let r = seeded(flavour);
        r.fake.fail_reads_after(0, 500);
        let result = act(&r, &ForgeAction::CreateIssue { repo: REPO.into(), title: "t".into(), body: String::new(), labels: vec!["bug".into()] });
        assert!(matches!(&result, ForgeActResult::Refused { message } if message.contains("labels") && message.contains("Nothing was written")), "{which}: {result:?}");
        assert!(r.fake.writes().is_empty() && r.fake.item_count() == 2, "{which}");
        // who the token belongs to cannot be read: a reaction is refused
        let result = act(&r, &ForgeAction::React { repo: REPO.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "+1".into(), remove: false });
        assert!(matches!(result, ForgeActResult::Refused { .. }), "{which}");
        assert!(r.fake.writes().is_empty(), "{which}");
        // the reactions cannot be read after the reaction was put on: the write is made, its result is not known
        let r = seeded(flavour);
        r.fake.fail_reads_after(1, 500);
        let result = act(&r, &ForgeAction::React { repo: REPO.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "+1".into(), remove: false });
        assert!(matches!(&result, ForgeActResult::Unsure { message } if message.contains("probably")), "{which}: {result:?}");
        assert_eq!(r.fake.writes().len(), 1, "{which}");
        // GitHub and Gitea read the item after they set its labels (GitLab answers with it)
        if flavour != Flavour::Gitlab {
            let r = seeded(flavour);
            r.fake.fail_reads_after(1, 500);
            let result = act(&r, &ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, labels: vec!["docs".into()] });
            assert!(matches!(result, ForgeActResult::Unsure { .. }), "{which}: {result:?}");
            assert_eq!(r.fake.stored(1).map(|s| s.2), Some(vec!["docs".to_string()]), "{which}: the labels were set");
        }
    }
}

// spec: FRG-188, FRG-190
#[test]
fn frg_188_a_label_the_repository_does_not_have_is_refused_and_never_created() {
    for flavour in FLAVOURS {
        let r = seeded(flavour);
        let before = r.fake.labels();
        for action in [
            ForgeAction::CreateIssue { repo: REPO.into(), title: "t".into(), body: String::new(), labels: vec!["bug".into(), "no such label".into()] },
            ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, labels: vec!["no such label".into()] },
        ] {
            let result = act(&r, &action);
            assert!(matches!(&result, ForgeActResult::Refused { message } if message.contains("no such label") && message.contains("does not create labels")), "{flavour:?}: {result:?}");
        }
        assert_eq!(r.fake.labels(), before, "{flavour:?}: no label was created");
        assert!(r.fake.writes().is_empty(), "{flavour:?}: the labels were only read");
    }
    // a name GitLab cannot carry in its comma separated text is refused as well
    let r = seeded(Flavour::Gitlab);
    let result = act(&r, &ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, labels: vec!["a,b".into()] });
    assert!(matches!(result, ForgeActResult::Refused { .. }));
    // the pretend forge itself creates a label that an issue names (GitHub and GitLab do), which is why the helper looks first
    let r = seeded(Flavour::Github);
    let client = crate::client::Client::new(std::sync::Arc::new(crate::clock::ManualClock::new(0)));
    let raw = serde_json::json!({"title": "t", "labels": ["zzz"]});
    let account = {
        let mut a = config(ACCOUNT);
        a.write = true;
        a
    };
    client.send(&*r.fake, &account, "POST", &format!("/repos/{REPO}/issues"), Some(&raw)).unwrap();
    assert!(r.fake.labels().contains(&"zzz".to_string()));
}

// spec: FRG-188
#[test]
fn frg_188_a_2xx_that_cannot_be_read_is_unsure_for_every_kind_of_write_and_the_write_was_stored() {
    for flavour in FLAVOURS {
        for (index, action) in [comment_on(1, "garbled"), ForgeAction::CreateIssue { repo: REPO.into(), title: "garbled".into(), body: String::new(), labels: vec![] }].iter().enumerate() {
            let r = seeded(flavour);
            r.fake.fail_next_write(Fault::Garbled);
            let result = act(&r, action);
            assert!(matches!(&result, ForgeActResult::Unsure { message } if message.contains("cannot be read") && message.contains("may have been made")), "{flavour:?} {index}: {result:?}");
            assert_eq!(r.fake.note_count() + r.fake.item_count(), 2 + 1, "{flavour:?} {index}: it was stored");
        }
    }
}

// spec: FRG-104
#[test]
fn frg_104_a_done_write_and_an_unsure_one_drop_the_cache_of_what_they_touched_and_a_refused_one_drops_nothing() {
    let r = seeded(Flavour::Github);
    r.fake.seed_note(1, "first", OTHER, EARLY);
    let issues = crate::req::Req::List(list_params(ForgeItemKind::Issue, 1)).key();
    let detail = crate::req::Req::Detail(crate::testkit::item_params(ForgeItemKind::Issue, "1")).key();
    let comments = crate::req::Req::Comments(shale_source_protocol::ForgeCommentsParams { account: ACCOUNT.into(), repo: REPO.into(), kind: ForgeItemKind::Issue, id: "1".into(), page: 1 }).key();
    let warm = |r: &WriteRig| {
        r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
        r.engine.item(&r.net, crate::testkit::item_params(ForgeItemKind::Issue, "1")).unwrap();
        assert!(r.engine.cached(&issues) && r.engine.cached(&detail) && r.engine.cached(&comments));
    };
    warm(&r);
    // refused: the forge changed nothing, so the cache stays
    r.fake.fail_next_write(Fault::Status(422));
    assert!(matches!(act(&r, &comment_on(1, "no")), ForgeActResult::Refused { .. }));
    assert!(r.engine.cached(&issues) && r.engine.cached(&detail) && r.engine.cached(&comments), "a refused write drops nothing");
    // done: the item, its comments and the list of its kind go
    assert!(matches!(act(&r, &comment_on(1, "yes")), ForgeActResult::Comment { .. }));
    assert!(!r.engine.cached(&issues) && !r.engine.cached(&detail) && !r.engine.cached(&comments), "a done write drops them");
    // unsure: it may have been made, so the next view must be the forge's
    warm(&r);
    r.fake.fail_next_write(Fault::LostAnswer("the connection broke while the answer was coming in"));
    assert!(matches!(act(&r, &comment_on(1, "lost")), ForgeActResult::Unsure { .. }));
    assert!(!r.engine.cached(&issues) && !r.engine.cached(&detail) && !r.engine.cached(&comments), "an unsure write drops them too");
    // and the next view shows what the forge has
    let shown = r.engine.item(&r.net, crate::testkit::item_params(ForgeItemKind::Issue, "1")).unwrap();
    assert_eq!(shown.comments.iter().map(|c| c.body_markdown.as_str()).collect::<Vec<_>>(), ["first", "yes", "lost"]);
}

// spec: FRG-184
#[test]
fn frg_184_the_helper_checks_the_permission_again_and_a_forged_request_cannot_write_to_an_account_with_the_switch_off() {
    for flavour in FLAVOURS {
        let r = write_rig(flavour, false);
        r.fake.seed_issue("Seed", "", OTHER, EARLY);
        for action in script() {
            let result = act(&r, &action);
            assert_eq!(result, ForgeActResult::Refused { message: NO_WRITE.into() }, "{flavour:?} {action:?}");
        }
        assert_eq!(r.fake.count(), 0, "{flavour:?}: the gate sends nothing, not even a read");
        // turning the switch on (the host sends the record again) lets the same request through
        let (url, kind) = flavour.site();
        let mut allowed = crate::account::AccountConfig::from_record(ACCOUNT, &crate::testkit::record(url, kind)).unwrap();
        allowed.write = true;
        r.engine.set_account(allowed);
        assert!(matches!(act(&r, &comment_on(1, "now")), ForgeActResult::Comment { .. }), "{flavour:?}");
    }
}

// spec: FRG-183, FRG-188
#[test]
fn frg_183_a_404_to_taking_a_reaction_back_is_read_again_because_the_host_may_have_sent_the_delete_twice() {
    // the host repeats a DELETE whose connection was lost (EXT-084): if the first worked, the second gets a 404, which is no "nothing was written"
    let remove = ForgeAction::React { repo: REPO.into(), target: ForgeTarget::Item { kind: ForgeItemKind::Issue, number: 1 }, content: "+1".into(), remove: true };
    for flavour in FLAVOURS {
        let which = format!("{flavour:?}");
        // the 404 and the reaction is gone: done, with the reactions as they are now
        let r = seeded(flavour);
        r.fake.seed_reaction(1, "+1", OWN);
        r.fake.fail_next_write(Fault::StoredThen(404));
        let result = act(&r, &remove);
        assert!(matches!(&result, ForgeActResult::Reactions { reactions } if reactions.is_empty()), "{which}: {result:?}");
        assert_eq!(r.fake.writes().len(), 1, "{which}: the helper made one request");
        // the 404 and the reaction is still there: refused, with the forge's words
        let r = seeded(flavour);
        r.fake.seed_reaction(1, "+1", OWN);
        r.fake.fail_next_write(Fault::Status(404));
        let result = act(&r, &remove);
        assert!(matches!(&result, ForgeActResult::Refused { message } if message.contains("refused by the pretend forge") && message.contains("Nothing was written")), "{which}: {result:?}");
        // the 404 and the reactions cannot be read again: not known
        let r = seeded(flavour);
        r.fake.seed_reaction(1, "+1", OWN);
        r.fake.fail_next_write(Fault::StoredThen(404));
        r.fake.fail_reads_after(2, 500);
        let result = act(&r, &remove);
        assert!(matches!(&result, ForgeActResult::Unsure { message } if message.contains("may have been taken back")), "{which}: {result:?}");
        assert_eq!(r.fake.writes().len(), 1, "{which}");
    }
}

/// A rig of Gitea (or Forgejo) whose owner of the repository is an organisation with these labels.
fn org_rig(names: &[&str]) -> WriteRig {
    let r = seeded(Flavour::Gitea);
    r.fake.set_org_labels(names);
    r
}

/// The requests for the labels of an organisation.
fn org_reads(r: &WriteRig) -> Vec<String> {
    r.fake.log().iter().filter(|l| l.target.starts_with("/orgs/")).map(Logged::line).collect()
}

/// The id the organisation's label of this name has.
fn org_id(r: &WriteRig, name: &str) -> u64 {
    r.fake.org_label_ids().into_iter().find(|(_, n)| n == name).map(|(id, _)| id).expect("an organisation label")
}

/// The id the repository's label of this name has.
fn repo_id(r: &WriteRig, name: &str) -> u64 {
    r.fake.repo_label_ids().into_iter().find(|(_, n)| n == name).map(|(id, _)| id).expect("a repository label")
}

/// The `labels` of the body of the only write that was sent.
fn sent_labels(r: &WriteRig) -> Vec<u64> {
    let sent = r.fake.writes();
    assert_eq!(sent.len(), 1, "one write: {:?}", writes(r));
    let body: serde_json::Value = serde_json::from_str(&sent[0].body).expect("a JSON body");
    body["labels"].as_array().expect("labels").iter().map(|v| v.as_u64().expect("an id")).collect()
}

fn item_labels(result: &ForgeActResult) -> Vec<String> {
    match result {
        ForgeActResult::Item { item } => item.labels.iter().map(|l| l.name.clone()).collect(),
        other => panic!("not an item: {other:?}"),
    }
}

fn set_labels_of(names: &[&str]) -> ForgeAction {
    ForgeAction::SetLabels { repo: REPO.into(), kind: ForgeItemKind::Issue, number: 1, labels: names.iter().map(|n| (*n).to_string()).collect() }
}

fn create_with(names: &[&str]) -> ForgeAction {
    ForgeAction::CreateIssue { repo: REPO.into(), title: "t".into(), body: String::new(), labels: names.iter().map(|n| (*n).to_string()).collect() }
}

// spec: FRG-193
#[test]
fn frg_193_a_label_of_the_organisation_is_sent_by_its_id_next_to_one_of_the_repository_on_gitea_and_forgejo() {
    for action in [set_labels_of(&["bug", "org-wide"]), create_with(&["bug", "org-wide"])] {
        let r = org_rig(&["org-wide", "org-other"]);
        let result = act(&r, &action);
        assert_eq!(item_labels(&result), ["bug", "org-wide"], "{action:?}: {result:?}");
        assert_eq!(sent_labels(&r), [repo_id(&r, "bug"), org_id(&r, "org-wide")], "the ids, in the order of the names: {action:?}");
        assert_eq!(org_reads(&r), ["GET /orgs/labowner/labels?limit=50&page=1"], "one read of the organisation's list: {action:?}");
    }
}

// spec: FRG-193
#[test]
fn frg_193_the_list_of_the_organisation_is_read_over_every_page_and_only_once_for_a_write() {
    let r = org_rig(&["first", "second", "org-wide"]);
    r.fake.set_page_cap(1);
    let result = act(&r, &set_labels_of(&["first", "org-wide"]));
    assert_eq!(item_labels(&result), ["first", "org-wide"], "{result:?}");
    assert_eq!(sent_labels(&r), [org_id(&r, "first"), org_id(&r, "org-wide")]);
    assert_eq!(org_reads(&r), ["GET /orgs/labowner/labels?limit=50&page=1", "GET /orgs/labowner/labels?limit=50&page=2", "GET /orgs/labowner/labels?limit=50&page=3"]);
}

// spec: FRG-193
#[test]
fn frg_193_a_name_that_both_lists_have_is_the_repositorys_when_it_is_asked_with_a_label_of_the_organisation_only() {
    let r = org_rig(&["bug", "org-wide"]);
    assert_ne!(org_id(&r, "bug"), repo_id(&r, "bug"), "the ids differ for the same name");
    let result = act(&r, &set_labels_of(&["bug", "org-wide"]));
    assert_eq!(item_labels(&result), ["bug", "org-wide"], "{result:?}");
    assert_eq!(sent_labels(&r), [repo_id(&r, "bug"), org_id(&r, "org-wide")], "the repository's id for the shared name");
}

// spec: FRG-193
#[test]
fn frg_193_labels_that_are_all_the_repositorys_never_ask_for_the_organisation_whatever_it_answers() {
    let rigs = [seeded(Flavour::Gitea), org_rig(&["org-wide"]), org_rig(&["org-wide"]), org_rig(&["org-wide"])];
    rigs[2].fake.fail_org_labels(403);
    rigs[3].fake.fail_org_labels(500);
    for (i, r) in rigs.iter().enumerate() {
        let result = act(r, &set_labels_of(&["docs", "ready"]));
        assert_eq!(item_labels(&result), ["docs", "ready"], "rig {i}: {result:?}");
        assert_eq!(sent_labels(r), [repo_id(r, "docs"), repo_id(r, "ready")], "rig {i}");
        assert!(org_reads(r).is_empty(), "rig {i}: no request to /orgs/: {:?}", org_reads(r));
    }
}

// spec: FRG-193
#[test]
fn frg_193_for_a_person_or_a_name_that_no_list_has_the_refusal_is_the_old_one_and_nothing_is_written_or_created() {
    // the owner is a person (404 for the list), or an organisation that has no label of this name
    for r in [seeded(Flavour::Gitea), org_rig(&["org-wide"])] {
        let before = r.fake.labels();
        for action in [create_with(&["bug", "no such label"]), set_labels_of(&["no such label"])] {
            let result = act(&r, &action);
            assert!(matches!(&result, ForgeActResult::Refused { message } if message.contains("no such label") && message.contains("does not create labels") && message.contains("Nothing was written")), "{action:?}: {result:?}");
        }
        assert_eq!(r.fake.labels(), before, "no label was created");
        assert!(r.fake.writes().is_empty(), "the labels were only read");
        assert_eq!(org_reads(&r).len(), 2, "one read of the organisation's list for each refused write");
    }
}

// spec: FRG-193
#[test]
fn frg_193_a_list_of_the_organisation_that_cannot_be_read_refuses_the_write_and_names_the_scope_for_a_403() {
    let words = |status: u16| {
        let r = org_rig(&["org-wide"]);
        r.fake.fail_org_labels(status);
        let result = act(&r, &create_with(&["bug", "org-wide"]));
        assert!(r.fake.writes().is_empty(), "{status}: nothing was written");
        assert_eq!(r.fake.item_count(), 2, "{status}: no issue was made");
        message(&result).to_string()
    };
    let forbidden = words(403);
    assert!(forbidden.contains("org-wide") && forbidden.contains("organisation") && forbidden.contains("read:organization") && forbidden.contains("Nothing was written"), "{forbidden}");
    assert!(!forbidden.contains("does not create labels"), "{forbidden}");
    let broken = words(500);
    assert!(broken.contains("org-wide") && broken.contains("organisation") && broken.contains("Nothing was written") && broken.contains("500"), "{broken}");
    assert!(!broken.contains("read:organization") && !broken.contains("does not create labels"), "{broken}");
}

// spec: FRG-193
#[test]
fn frg_193_github_never_asks_for_an_organisation_because_it_has_no_such_labels() {
    let r = seeded(Flavour::Github);
    for action in [create_with(&["bug", "org-wide"]), set_labels_of(&["org-wide"])] {
        let result = act(&r, &action);
        assert!(matches!(&result, ForgeActResult::Refused { message } if message.contains("org-wide") && message.contains("does not create labels")), "{action:?}: {result:?}");
    }
    assert!(org_reads(&r).is_empty(), "no request to /orgs/");
    assert!(r.fake.writes().is_empty());
}
