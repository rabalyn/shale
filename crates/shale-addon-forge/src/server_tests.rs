// spec: FRG-100
//! The helper over the in-process pipe (EXT-008, FRG-100): the handshake, the account's record, every forge request answered with data the protocol accepts, the errors in
//! words, and the SDK's conformance kit. The host's side is a loop that answers `http/request` from the pretend GitHub, as the real host does with the token added.

use super::*;
use crate::cache::Limits;
use crate::clock::ManualClock;
use crate::exec::Exec;
use crate::fake_net::FakeNet;
use crate::fake_server::{HEAD_SHA, REPO};
use crate::testkit::{record, START_MS};
use serde_json::json;
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_source_protocol::framing::{Id, Message, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::transport::{pipe, Endpoint, PipeEndpoint};
use shale_source_protocol::{
    negotiate, ForgeActAnswer, ForgeActLookupAnswer, ForgeActResult, ForgeCommentsAnswer, ForgeItemAnswer, ForgeListAnswer, ForgeReposAnswer, ForgeRunsAnswer, ForgeStatusesAnswer, ForgeSupport, HttpRequest, Manifest,
};
use std::sync::Arc;

/// The helper on a thread with a manual executor (its prefetch waits for the tests), the host's end of its pipes, and the pretend forge that answers for the host.
struct Wire {
    host: PipeEndpoint,
    fake: Arc<FakeNet>,
    engine: Arc<Engine>,
    thread: Option<std::thread::JoinHandle<()>>,
    next: i64,
    /// Every message of the helper to the host, as text: the requests with their params, the notifications.
    heard: Vec<String>,
}

fn wire() -> Wire {
    let engine = Engine::new(Config { clock: Arc::new(ManualClock::new(START_MS)), exec: Exec::manual(), limits: Limits::default() });
    let (host_writes, helper_reads) = pipe();
    let (helper_writes, host_reads) = pipe();
    let served = Arc::clone(&engine);
    let thread = std::thread::spawn(move || serve_with(helper_reads, helper_writes, served));
    Wire { host: Endpoint::new(host_reads, host_writes), fake: FakeNet::new(), engine, thread: Some(thread), next: 1, heard: vec![] }
}

impl Wire {
    /// The answer to a request; the helper's own requests meanwhile (`http/request`) are answered from the pretend forge.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, shale_source_protocol::framing::RpcError> {
        let id = self.next;
        self.next += 1;
        self.host.send(&Message::request(id, method, params)).unwrap();
        loop {
            match self.host.recv().unwrap().expect("the helper answers") {
                Message::Response(r) if r.id == Id::Number(id) => return r.outcome,
                Message::Request(r) => {
                    self.heard.push(format!("{} {}", r.method, r.params));
                    let reply = match serde_json::from_value::<HttpRequest>(r.params) {
                        Ok(req) if r.method == "http/request" => match crate::net::Net::http(&*self.fake, &req) {
                            Ok(answer) => Message::ok(r.id, serde_json::to_value(answer).unwrap()),
                            Err(e) => Message::err(r.id, e),
                        },
                        _ => Message::err(r.id, shale_source_protocol::framing::RpcError::new(METHOD_NOT_FOUND, "the pretend host has no such method")),
                    };
                    self.host.send(&reply).unwrap();
                }
                Message::Notification(n) => self.heard.push(format!("{} {}", n.method, n.params)),
                Message::Response(_) => {}
            }
        }
    }

    fn open(&mut self) {
        let record = record("https://github.com", "github");
        self.call("invoke", json!({"account": "gh", "action": "account", "record": record})).unwrap();
    }

    fn finish(mut self) {
        drop(self.host);
        self.thread.take().unwrap().join().unwrap();
    }
}

fn list_params(page: u32) -> Value {
    json!({"account": "gh", "repo": REPO, "kind": "issue", "page": page, "per_page": 30})
}

#[test]
fn frg_100_the_helper_says_hello_with_the_forge_feature_and_answers_every_read_with_data_the_protocol_accepts() {
    let mut w = wire();
    let host_hello = shale_source_protocol::Hello::new(vec![shale_source_protocol::ProtocolVersion::CURRENT, shale_source_protocol::ProtocolVersion::V1_3], &[feature::FORGE, feature::CREDENTIAL_STORED, feature::ACCOUNT_SCHEMA]);
    let theirs: shale_source_protocol::Hello = serde_json::from_value(w.call(methods::HELLO, serde_json::to_value(&host_hello).unwrap()).unwrap()).unwrap();
    let agreed = negotiate(&host_hello, &theirs).unwrap();
    assert!(ForgeSupport::of(&agreed).forge, "1.3 and the feature: the host may send forge requests");
    w.open();

    let list: ForgeListAnswer = serde_json::from_value(w.call("forge/list", list_params(2)).unwrap()).unwrap();
    list.validate().unwrap();
    assert_eq!((list.items.len(), list.next_page, list.stale), (30, Some(3), false));
    assert_eq!(list.fetched_at, "2027-01-15T08:00:00Z");

    let item: ForgeItemAnswer = serde_json::from_value(w.call("forge/item", json!({"account": "gh", "repo": REPO, "kind": "issue", "id": "33"})).unwrap()).unwrap();
    item.validate().unwrap();
    assert_eq!((item.detail.item.id.as_str(), item.comments.len()), ("33", 3));
    let comments: ForgeCommentsAnswer = serde_json::from_value(w.call("forge/comments", json!({"account": "gh", "repo": REPO, "kind": "issue", "id": "20", "page": 2})).unwrap()).unwrap();
    comments.validate().unwrap();
    assert_eq!((comments.comments.len(), comments.next_page), (5, None));

    let runs: ForgeRunsAnswer = serde_json::from_value(w.call("forge/runs", json!({"account": "gh", "repo": REPO})).unwrap()).unwrap();
    runs.validate().unwrap();
    assert_eq!(runs.runs.len(), 6);
    let statuses: ForgeStatusesAnswer = serde_json::from_value(w.call("forge/statuses", json!({"account": "gh", "repo": REPO, "sha": HEAD_SHA})).unwrap()).unwrap();
    statuses.validate().unwrap();
    assert_eq!(statuses.statuses.len(), 3);
    let found: ForgeListAnswer = serde_json::from_value(w.call("forge/search", json!({"account": "gh", "query": "hostile"})).unwrap()).unwrap();
    found.validate().unwrap();
    assert_eq!(found.items.len(), 4);
    let repos: ForgeReposAnswer = serde_json::from_value(w.call("forge/repos", json!({"account": "gh"})).unwrap()).unwrap();
    repos.validate().unwrap();
    assert_eq!(repos.repos.len(), 1);
    // a second ask of the same page is the cache's: no request reaches the forge
    let before = w.fake.count();
    w.call("forge/list", list_params(2)).unwrap();
    assert_eq!(w.fake.count(), before);
    assert_eq!(w.call("forge/view", json!({"visible": [format!("gh/{REPO}/issue/")]})).unwrap(), json!({}));
    assert!(w.engine.exec().pending() > 0, "the prefetch is queued, and waits for the tests to run it");
    w.finish();
}

#[test]
fn frg_100_a_request_the_helper_cannot_serve_is_an_error_in_words_with_the_right_code() {
    let mut w = wire();
    // an account the host did not describe: a bad request that names the way out
    let e = w.call("forge/list", list_params(1)).unwrap_err();
    assert!(e.code == INVALID_PARAMS && e.message.contains("`account`"), "{e:?}");
    assert_eq!(w.fake.count(), 0);
    w.open();
    // params the protocol refuses (page 0, an unknown kind, a missing field) are refused before any request
    for bad in [json!({"account": "gh", "repo": REPO, "kind": "issue", "page": 0}), json!({"account": "gh", "repo": REPO, "kind": "weird"}), json!({"account": "gh"}), json!({"account": "gh", "repo": "no space allowed", "kind": "issue"})] {
        assert_eq!(w.call("forge/list", bad).unwrap_err().code, INVALID_PARAMS);
    }
    assert_eq!(w.call("forge/nothing", json!({})).unwrap_err().code, METHOD_NOT_FOUND);
    assert_eq!(w.call("forge/view", json!({"visible": ["bad\nkey"]})).unwrap_err().code, INVALID_PARAMS);
    // a forge that does not have the thing: the forge's words
    let gone = w.call("forge/item", json!({"account": "gh", "repo": REPO, "kind": "issue", "id": "9999"})).unwrap_err();
    assert!(gone.message.contains("does not have this") && gone.message.contains("Not Found"), "{gone:?}");
    // a lookup for a bad time is refused as bad params, with no request
    let before = w.fake.count();
    let bad = json!({"account": "gh", "action": {"type": "comment", "repo": REPO, "kind": "issue", "number": 1, "body": "hi"}, "since": ""});
    assert_eq!(w.call("forge/act_lookup", bad).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(w.fake.count(), before);
    w.finish();
}

// spec: FRG-188
#[test]
fn frg_188_forge_act_answers_every_certain_refusal_as_a_typed_result_and_never_as_an_error() {
    let mut w = wire();
    w.open();
    let before = w.fake.count();
    let comment = json!({"type": "comment", "repo": REPO, "kind": "issue", "number": 1, "body": "hi"});
    // the write gate: an account that may not write is refused in words and nothing is sent
    let gate: ForgeActAnswer = serde_json::from_value(w.call("forge/act", json!({"account": "gh", "action": comment})).unwrap()).unwrap();
    assert!(matches!(&gate.result, ForgeActResult::Refused { message } if message.contains("May write")), "{gate:?}");
    // so is everything else that is certain to have sent nothing: params that do not read, an action the protocol refuses or does not know, an account that is not described
    let bad = [
        json!({"account": "gh"}),
        json!("text"),
        json!({"account": "gh", "action": {"type": "comment", "repo": REPO, "kind": "issue", "number": 1, "body": "  "}}),
        json!({"account": "gh", "action": {"type": "merge_pull", "repo": REPO}}),
        json!({"account": "nobody", "action": comment}),
    ];
    for params in bad {
        let answer: ForgeActAnswer = serde_json::from_value(w.call("forge/act", params.clone()).unwrap_or_else(|e| panic!("{params}: an error of the request is read as unsure: {e:?}"))).unwrap();
        assert!(matches!(&answer.result, ForgeActResult::Refused { message } if message.contains("Nothing was written") || message.contains("May write")), "{params}: {answer:?}");
        answer.validate().unwrap();
    }
    assert_eq!(w.fake.count(), before, "no request for any of them");
    // the lookup answers with the time it looked (the pretend GitHub of the fixtures is asked for the issue only)
    let looked: ForgeActLookupAnswer =
        serde_json::from_value(w.call("forge/act_lookup", json!({"account": "gh", "action": {"type": "set_state", "repo": REPO, "kind": "issue", "number": 3, "state": "open"}, "since": "2027-01-15T07:50:00Z"})).unwrap()).unwrap();
    looked.validate().unwrap();
    assert_eq!(looked.checked_at, "2027-01-15T08:00:00Z");
    assert!(w.fake.requests().iter().skip(before).all(|r| r.starts_with("GET ")), "the lookup reads only");
    w.finish();
}

// spec: FRG-010, FRG-114
#[test]
fn frg_006_the_invoke_actions_set_the_account_check_it_and_forget_it() {
    let mut w = wire();
    // a record is needed
    let e = w.call("invoke", json!({"account": "gh", "action": "account"})).unwrap_err();
    assert_eq!(e.code, INVALID_PARAMS);
    let e = w.call("invoke", json!({"account": "gh", "action": "nothing", "record": record("https://github.com", "github")})).unwrap_err();
    assert!(e.code == INVALID_PARAMS && e.message.contains("no action"), "{e:?}");
    // a bad address or kind is said in words
    let e = w.call("invoke", json!({"account": "gh", "action": "account", "record": record("http://github.com", "github")})).unwrap_err();
    assert!(e.message.contains("must be https"), "{e:?}");
    // the check of the form's values: who the token is; an account that is saved afterwards has its settings already
    let checked = w.call("invoke", json!({"account": "new", "action": "check", "record": record("https://github.com", "github")})).unwrap();
    assert_eq!((checked["login"].as_str(), checked["name"].as_str()), (Some("labowner"), Some("Lab Owner")));
    assert!(checked["summary"].as_str().unwrap().starts_with("Signed in to GitHub as Lab Owner (labowner)."), "{checked}");
    assert_eq!(checked["lines"].as_array().unwrap().len(), 3);
    // the account is removed: what the helper kept of it goes (FRG-010)
    w.open();
    w.call("forge/list", list_params(1)).unwrap();
    assert!(w.engine.cached(&crate::req::Req::List(crate::testkit::list_params(shale_source_protocol::ForgeItemKind::Issue, 1)).key()));
    w.call("invoke", json!({"account": "gh", "action": "account_removed"})).unwrap();
    assert!(!w.engine.cached(&crate::req::Req::List(crate::testkit::list_params(shale_source_protocol::ForgeItemKind::Issue, 1)).key()));
    assert!(w.call("forge/list", list_params(1)).unwrap_err().message.contains("has not sent the settings"));
    w.finish();
}

#[test]
fn frg_005_nothing_the_helper_says_to_the_host_holds_a_credential() {
    let mut w = wire();
    w.open();
    w.call("forge/list", list_params(1)).unwrap();
    w.call("forge/item", json!({"account": "gh", "repo": REPO, "kind": "issue", "id": "150"})).unwrap();
    let said = w.heard.join("\n");
    assert!(said.contains("http/request") && said.contains("api.github.com"), "{said:.200}");
    let lower = said.to_ascii_lowercase();
    assert!(!lower.contains("authorization") && !lower.contains("bearer") && !lower.contains("token"), "the host adds the login, the helper names none: {said:.300}");
    w.finish();
}

// spec: EXT-252
#[test]
fn ext_252_the_forge_helper_conforms_to_the_protocol() {
    let mut manifest: Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    // the shipped file names no target: the build adds it for each platform
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    let subject = Subject {
        id: crate::ID.into(),
        start: Box::new(|| {
            Helper::in_process(|reader, writer| {
                let _ = serve(reader, writer);
            })
        }),
        manifest,
        retry: RetryPolicy::DEFAULT,
    };
    assert_conforms(&subject);
}

// spec: EXT-320, FRG-231
#[test]
fn ext_320_forge_run_answers_one_run_with_its_jobs_and_a_bad_id_is_an_error_in_words() {
    let mut w = wire();
    w.open();
    // not recorded: a single run and its jobs are built from the documented field names
    let run = json!({"id": 77, "name": "ci", "head_branch": "main", "head_sha": "abcdef0123456789", "event": "push", "status": "in_progress", "run_started_at": "2026-12-14T10:00:00Z"});
    let jobs = json!({"jobs": [{"name": "build", "status": "in_progress", "html_url": "https://github.com/labowner/forge-lab/actions/runs/77/job/1"}]});
    w.fake.server(|s| {
        s.overrides.insert(format!("/repos/{REPO}/actions/runs/77"), run.to_string());
        s.overrides.insert(format!("/repos/{REPO}/actions/runs/77/jobs"), jobs.to_string());
    });
    let answer: shale_source_protocol::ForgeRunAnswer = serde_json::from_value(w.call("forge/run", json!({"account": "gh", "repo": REPO, "id": "77"})).unwrap()).unwrap();
    answer.validate().unwrap();
    assert_eq!((answer.run.sha.as_str(), answer.run.jobs.len(), answer.stale), ("abcdef0123456789", 1, false));
    let bad = w.call("forge/run", json!({"account": "gh", "repo": REPO, "id": "7/../x"})).unwrap_err();
    assert!(!bad.message.is_empty(), "{bad:?}");
    let missing = w.call("forge/run", json!({"account": "gh", "repo": REPO})).unwrap_err();
    assert_eq!(missing.code, INVALID_PARAMS);
    w.finish();
}
