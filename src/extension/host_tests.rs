//! Tests of the host: the pure checks, the timing rules, the Host over the in-process transport (a scripted source on
//! a thread), and the Host over a real child process (the test binary started again as the helper).

use super::check::{admit_features, check, check_build, check_hello, Checked, Incoming};
use super::host::{for_negotiated, slow_answer, Config, Host, Status, SLOW_ANSWER};
use super::launch::{work_dir, InProcessLauncher, Launcher, ProcessLauncher};
use super::supervise::{idle_expired, Next, Restarts, Timing};
use serde_json::{json, Value};
use shale_source_protocol::framing::{Id, Message, RpcError, ANSWER_MISSING, INTERNAL_ERROR, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{Endpoint, PipeEndpoint};
use shale_source_protocol::validate::MAX_TEXT;
use shale_source_protocol::{feature, methods, Changes, Envelope, ExtensionInfo, Family, Hello, Item, Negotiated, Notify, ProtocolVersion, SyncParams, TaskProgress, Urgency};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- helpers

fn quick() -> Timing {
    Timing {
        heartbeat: Duration::from_millis(40),
        // an answer to a ping is not late for any load of the machine; the test of a hung extension makes its own timing (DEV-130)
        heartbeat_timeout: Duration::from_secs(60),
        handshake_timeout: Duration::from_secs(30),
        backoff_base: Duration::from_millis(20),
        backoff_max: Duration::from_millis(200),
        crash_window: Duration::from_secs(600),
        max_restarts: 3,
        idle_timeout: Duration::from_secs(600),
        stop_grace: Duration::from_secs(5),
    }
}

fn config(id: &str, timing: Timing) -> Config {
    let mut c = Config::new(id, Arc::new(|| {}));
    c.timing = timing;
    c
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ask(host: &Host, method: &str) -> Value {
    host.request(method, Value::Null).wait(Duration::from_secs(60)).expect("an answer in time").expect("an answer that is not an error")
}

fn hello_of(id: &str, versions: &[(u32, u32)], features: &[&str]) -> Hello {
    let mut h = Hello::new(versions.iter().map(|(a, b)| ProtocolVersion::new(*a, *b)).collect(), features);
    h.extension = Some(ExtensionInfo { id: id.into(), version: "1".into(), manifest_hash: String::new() });
    h
}

fn item(id: &str, collection: &str) -> Item {
    Item { id: id.into(), collection: collection.into(), family: Family::Post, envelope: Envelope::default(), body: None, attachments: vec![], payload: None }
}

fn changes(account: &str, collection: &str, upserts: Vec<Item>) -> Changes {
    Changes { account: account.into(), collection: collection.into(), upserts, new_token: Some("t".into()), ..Changes::default() }
}

fn notification(method: &str, params: impl serde::Serialize) -> Message {
    Message::notification(method, params)
}

/// What a scripted source does; it runs on a thread of its own and talks the protocol over the in-process pipe.
#[derive(Clone)]
struct Script {
    hello: Hello,
    /// How many times the host started it.
    runs: Arc<AtomicUsize>,
    /// The first this many runs end at once, without a `hello`.
    die_first: usize,
    pings: Arc<AtomicUsize>,
    answer_pings: Arc<AtomicBool>,
    /// Sent before the answer to `invoke`.
    on_invoke: Vec<Message>,
    /// `invoke` ends the source without an answer.
    die_on_invoke: bool,
    /// The answers the host sent to the source's own requests.
    heard: Arc<std::sync::Mutex<Vec<shale_source_protocol::framing::Response>>>,
}

impl Script {
    fn new(id: &str) -> Script {
        Script {
            hello: hello_of(id, &[(1, 0)], &[]),
            runs: Arc::new(AtomicUsize::new(0)),
            die_first: 0,
            pings: Arc::new(AtomicUsize::new(0)),
            answer_pings: Arc::new(AtomicBool::new(true)),
            on_invoke: vec![],
            die_on_invoke: false,
            heard: Arc::default(),
        }
    }

    fn run(&self, mut end: PipeEndpoint) {
        if self.runs.fetch_add(1, SeqCst) < self.die_first {
            return;
        }
        loop {
            let r = match end.recv() {
                Ok(Some(Message::Request(r))) => r,
                Ok(Some(Message::Response(r))) => {
                    self.heard.lock().unwrap().push(r);
                    continue;
                }
                Ok(None) | Err(shale_source_protocol::framing::FrameError::Io(_)) => return,
                _ => continue,
            };
            let reply = match r.method.as_str() {
                methods::HELLO => Some(Message::ok(r.id, &self.hello)),
                methods::PING => {
                    self.pings.fetch_add(1, SeqCst);
                    self.answer_pings.load(SeqCst).then(|| Message::ok(r.id, json!({})))
                }
                methods::INVOKE => {
                    for m in &self.on_invoke {
                        let _ = end.send(m);
                    }
                    if self.die_on_invoke {
                        return;
                    }
                    Some(Message::ok(r.id, json!("done")))
                }
                methods::SYNC => {
                    let p: SyncParams = serde_json::from_value(r.params).unwrap();
                    let _ = end.send(&notification(methods::CHANGES, changes(&p.account, &p.collection, vec![item("1", &p.collection)])));
                    Some(Message::ok(r.id, json!({"more": false})))
                }
                other => Some(Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}")))),
            };
            if let Some(m) = reply {
                if end.send(&m).is_err() {
                    return;
                }
            }
        }
    }

    fn launcher(&self) -> Box<dyn Launcher> {
        let script = self.clone();
        Box::new(InProcessLauncher::new(move |end| script.run(end)))
    }

    fn host(&self, timing: Timing) -> Host {
        Host::new(config(&self.hello.extension.as_ref().unwrap().id.clone(), timing), self.launcher()).unwrap()
    }
}

// ---------------------------------------------------------------- EXT-005: the checks

fn accounts(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn ext_005_a_valid_message_of_a_known_account_passes() {
    let known = accounts(&["a"]);
    let c = changes("a", "inbox", vec![item("1", "inbox")]);
    assert_eq!(check(notification(methods::CHANGES, &c), &known).unwrap(), Checked::Incoming(Incoming::Changes(c)));
    let n = Notify { account: "a".into(), item: "i".into(), urgency: Urgency::Low, group: None };
    assert_eq!(check(notification(methods::NOTIFY, &n), &known).unwrap(), Checked::Incoming(Incoming::Notify(n)));
    let p = TaskProgress { key: "k".into(), label: "l".into(), step: None, cancellable: false };
    assert_eq!(check(notification(methods::PROGRESS, &p), &known).unwrap(), Checked::Incoming(Incoming::Progress(p)));
    assert!(matches!(check(Message::ok(Id::Number(1), json!(null)), &known).unwrap(), Checked::Response(_)));
    let service = Message::request(4, methods::HTTP_REQUEST, json!({}));
    assert!(matches!(check(service, &known).unwrap(), Checked::ServiceRequest(_)));
    // (EXT-102, EXT-103: the services of the notes and the state; a request that is refused is never answered)
    for method in [methods::VAULT_LIST, methods::VAULT_RETIRE, methods::VAULT_STATE, methods::VAULT_PROPOSE] {
        assert!(matches!(check(Message::request(5, method, json!({})), &known).unwrap(), Checked::ServiceRequest(_)), "{method}");
    }
}

#[test]
fn ext_005_a_message_that_fails_a_check_is_refused_with_the_field() {
    let known = accounts(&["a"]);
    let refused = |m: Message| check(m, &known).unwrap_err().field;
    assert_eq!(refused(notification(methods::CHANGES, changes("other", "c", vec![]))), "changes.account", "an account the host never saw");
    assert_eq!(refused(notification(methods::NOTIFY, Notify { account: "other".into(), item: "i".into(), urgency: Urgency::Low, group: None })), "notify.account");
    assert_eq!(refused(notification(methods::CHANGES, changes("a", "c", vec![item("1", "elsewhere")]))), "changes.upserts.collection");
    let mut long = item("1", "c");
    long.envelope.title = "t".repeat(MAX_TEXT + 1);
    assert_eq!(refused(notification(methods::CHANGES, changes("a", "c", vec![long]))), "item.envelope.title", "a size limit");
    assert_eq!(refused(notification(methods::CHANGES, "nonsense")), "params", "the wrong shape");
    assert_eq!(refused(notification(methods::SYNC, json!({}))), "method", "a method of the host sent by the extension");
    assert_eq!(refused(Message::request(1, "secret/get", json!({}))), "method");
    assert_eq!(refused(Message::request(1, methods::HELLO, json!({}))), "method");
}

#[test]
fn ext_005_a_hello_must_be_valid_and_name_the_expected_extension() {
    assert!(check_hello(&hello_of("mail", &[(1, 0)], &[]), "mail").is_ok());
    assert!(check_hello(&hello_of("other", &[(1, 0)], &[]), "mail").unwrap_err().contains("not \"mail\""));
    assert!(check_hello(&Hello::new(vec![ProtocolVersion::CURRENT], &[]), "mail").is_err(), "no extension info");
    assert!(check_hello(&hello_of("mail", &[], &[]), "mail").is_err(), "no protocol version");
}

// spec: EXT-281
#[test]
fn ext_281_check_build_names_the_helper_and_only_a_dev_build_checks() {
    let mut ours = hello_of("mail", &[(1, 0)], &[]);
    let mut theirs = hello_of("mail", &[(1, 0)], &[]);
    ours.build_id = Some("aaaa".into());
    theirs.build_id = Some("bbbb".into());
    let why = check_build(&ours, &theirs, "mail", true).unwrap_err();
    assert!(why.contains("shale-source-mail") && why.contains("built from other sources than Shale") && why.contains("rebuild"), "{why}");
    assert!(check_build(&ours, &theirs, "mail", false).is_ok(), "a release build ignores the id");
    theirs.build_id = Some("aaaa".into());
    assert!(check_build(&ours, &theirs, "mail", true).is_ok());
}

// spec: EXT-281
#[test]
fn ext_281_a_helper_of_another_build_is_refused_at_the_handshake_and_does_not_hang() {
    let mut hello = hello_of("mail", &[(1, 0)], &[]);
    hello.build_id = Some("not-this-build".into());
    let host = Script { hello, ..Script::new("mail") }.host(quick());
    host.ensure_started();
    if cfg!(debug_assertions) {
        wait_for("refused", || matches!(host.status(), Status::Refused(_)));
        let Status::Refused(why) = host.status() else { unreachable!() };
        assert!(why.contains("built from other sources than Shale"), "{why}");
        assert!(host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap().is_err(), "a request gets an error, not a wait");
    } else {
        wait_for("running", || host.status() == Status::Running);
    }
}

// ---------------------------------------------------------------- EXT-007: x- features

#[test]
fn ext_007_experimental_features_are_dropped_unless_a_development_build_allows_them() {
    let all = || vec!["threads".to_string(), "x-new".to_string()];
    assert_eq!(admit_features(all(), true), all(), "a development build");
    assert_eq!(admit_features(all(), false), ["threads".to_string()], "an installed package");
}

#[test]
fn ext_007_the_host_negotiates_x_features_only_when_allowed() {
    for (allow, expected) in [(true, vec!["threads", "x-new"]), (false, vec!["threads"])] {
        let mut script = Script::new("mail");
        script.hello = hello_of("mail", &[(1, 0)], &["threads", "x-new"]);
        let mut c = config("mail", quick());
        c.features = vec!["threads".into(), "x-new".into()];
        c.allow_experimental = allow;
        let host = Host::new(c, script.launcher()).unwrap();
        ask(&host, methods::INVOKE);
        assert_eq!(host.negotiated().unwrap().features, expected, "allow_experimental {allow}");
    }
}

#[test]
fn ext_007_a_new_config_refuses_experimental_features() {
    assert!(!config("mail", quick()).allow_experimental);
}

// ---------------------------------------------------------------- EXT-002: the timing rules

#[test]
fn ext_002_the_backoff_doubles_up_to_its_maximum_and_a_crash_loop_follows_the_limit() {
    let t = quick();
    let (mut r, start) = (Restarts::default(), Instant::now());
    let mut waits = vec![];
    for _ in 0..t.max_restarts {
        match r.record_failure(start, &t) {
            Next::RetryAt { at, .. } => waits.push(at - start),
            Next::CrashLoop => panic!("too early"),
        }
    }
    assert_eq!(waits, [Duration::from_millis(20), Duration::from_millis(40), Duration::from_millis(80)]);
    assert_eq!(r.record_failure(start, &t), Next::CrashLoop);
    r.clear();
    assert_eq!(r.record_failure(start, &t), Next::RetryAt { at: start + Duration::from_millis(20), attempt: 1 });
    let mut long = Restarts::default();
    let t = Timing { max_restarts: 100, ..t };
    let last = (0..40).map(|_| long.record_failure(start, &t)).last().unwrap();
    assert_eq!(last, Next::RetryAt { at: start + t.backoff_max, attempt: 40 }, "capped, and no overflow");
}

#[test]
fn ext_002_failures_outside_the_window_do_not_count() {
    let t = Timing { crash_window: Duration::from_secs(10), ..quick() };
    let (mut r, start) = (Restarts::default(), Instant::now());
    for i in 0..10 {
        let at = start + Duration::from_secs(11 * i);
        assert_eq!(r.record_failure(at, &t), Next::RetryAt { at: at + t.backoff_base, attempt: 1 }, "each failure is alone in its window");
    }
}

#[test]
fn ext_002_an_extension_is_idle_only_when_quiet_and_not_busy() {
    let t = Timing { idle_timeout: Duration::from_secs(60), ..quick() };
    let start = Instant::now();
    assert!(!idle_expired(start, start + Duration::from_secs(59), false, &t));
    assert!(idle_expired(start, start + Duration::from_secs(60), false, &t));
    assert!(!idle_expired(start, start + Duration::from_secs(600), true, &t), "a request in flight or a long-lived connection");
}

// spec: EXT-289, EXT-004
#[test]
fn ext_289_the_pending_field_of_a_sync_goes_only_to_an_add_on_that_negotiated_sync_pending() {
    let with = json!({"account": "a", "collection": "*", "pending": [{"id": "7"}], "vault": "v"});
    let without = json!({"account": "a", "collection": "*", "vault": "v"});
    let yes = Negotiated { version: ProtocolVersion::CURRENT, features: vec![feature::SYNC_CONFIRM.into(), feature::SYNC_PENDING.into()] };
    let no = Negotiated { version: ProtocolVersion::CURRENT, features: vec![feature::SYNC_CONFIRM.into()] };
    assert_eq!(for_negotiated(methods::SYNC, with.clone(), Some(&yes)), with, "an add-on that listed the feature is told");
    assert_eq!(for_negotiated(methods::SYNC, with.clone(), Some(&no)), without, "an add-on that did not list it gets the call it always got");
    assert_eq!(for_negotiated(methods::SYNC, with.clone(), None), without, "nor does one that has not agreed on anything");
    assert_eq!(for_negotiated(methods::SYNC, without.clone(), Some(&no)), without);
    assert_eq!(for_negotiated(methods::INVOKE, with.clone(), Some(&no)), with, "only the params of `sync` are looked at");
    assert_eq!(for_negotiated(methods::SYNC, json!("not an object"), None), json!("not an object"));
}

// ---------------------------------------------------------------- EXT-001, EXT-002, EXT-005 over the in-process transport

#[test]
fn ext_002_an_extension_starts_lazily_and_the_host_wakes_the_ui() {
    let script = Script::new("mail");
    let woken = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&woken);
    let mut c = config("mail", quick());
    c.waker = Arc::new(move || {
        w.fetch_add(1, SeqCst);
    });
    let host = Host::new(c, script.launcher()).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!((host.status(), host.starts(), script.runs.load(SeqCst)), (Status::Stopped, 0, 0), "a new host starts nothing");
    host.ensure_started();
    wait_for("running", || host.status() == Status::Running);
    assert_eq!((host.starts(), script.runs.load(SeqCst)), (1, 1));
    assert_eq!(host.negotiated().unwrap().version, ProtocolVersion::CURRENT);
    assert!(woken.load(SeqCst) > 0);
}

#[test]
fn ext_002_the_first_request_starts_the_extension_and_its_answer_comes_through() {
    let script = Script::new("mail");
    let host = script.host(quick());
    host.allow_account("a");
    let answer = host.request(methods::SYNC, serde_json::to_value(SyncParams { account: "a".into(), collection: "inbox".into(), token: None, ..SyncParams::default() }).unwrap());
    assert_eq!(answer.wait(Duration::from_secs(60)).unwrap().unwrap(), json!({"more": false}));
    wait_for("the changes", || !host.drain().is_empty() || host.dropped() > 0);
    assert_eq!(host.dropped(), 0);
}

#[test]
fn ext_001_a_notification_of_a_known_account_arrives_and_one_of_another_account_is_dropped() {
    let mut script = Script::new("mail");
    script.on_invoke = vec![notification(methods::CHANGES, changes("stranger", "c", vec![])), notification(methods::CHANGES, changes("a", "c", vec![item("1", "c")]))];
    let host = script.host(quick());
    host.allow_account("a");
    ask(&host, methods::INVOKE);
    assert_eq!(host.drain(), [Incoming::Changes(changes("a", "c", vec![item("1", "c")]))]);
    assert_eq!(host.dropped(), 1);
}

// spec: EXT-309
#[test]
fn ext_309_a_refused_room_list_of_a_known_account_wakes_the_window_and_one_of_an_unknown_account_does_not() {
    // take out the `(self.shared.wake)()` of `Supervisor::lose_rooms`: the two counts are equal
    let refused = |account: &str| {
        let summary = shale_source_protocol::ChatRoomSummary { topic: "x".repeat(MAX_TEXT + 1), ..shale_source_protocol::ChatRoomSummary::default() };
        let room = shale_source_protocol::ChatRoom::new(account, "!r:x", "R", None, 0, summary);
        notification(shale_source_protocol::CHAT_ROOMS, shale_source_protocol::ChatRooms { account: account.into(), reset: true, rooms: vec![room], part: None })
    };
    // the same script and the same answer in both; what differs is only the account of the refused message. Everything else that wakes the window
    // (the start, the answer) is the same in both, so the counts are compared and none is asserted alone.
    let run = |account: &str| {
        let mut script = Script::new("chat");
        script.on_invoke = vec![refused(account)];
        let woken = Arc::new(AtomicUsize::new(0));
        let w = Arc::clone(&woken);
        let mut c = config("chat", quick());
        c.waker = Arc::new(move || {
            w.fetch_add(1, SeqCst);
        });
        let host = Host::new(c, script.launcher()).unwrap();
        host.allow_account("known");
        ask(&host, methods::INVOKE);
        let lost = host.take_dropped_rooms();
        // (the supervisor answers first and wakes after: dropping the host joins its thread, so the count is read when nothing can add to it; the stop wakes once, as the status changes, in both runs)
        drop(host);
        (woken.load(SeqCst), lost)
    };
    let (known_wakes, known_lost) = run("known");
    let (stranger_wakes, stranger_lost) = run("stranger");
    assert_eq!(known_lost, accounts(&["known"]));
    assert!(stranger_lost.is_empty());
    assert_eq!(known_wakes, stranger_wakes + 1, "one wake more for the account that is remembered");
}

#[test]
fn ext_005_every_invalid_message_is_dropped_and_counted_and_the_host_goes_on() {
    let mut script = Script::new("mail");
    let mut long = item("1", "c");
    long.envelope.title = "t".repeat(MAX_TEXT + 1);
    script.on_invoke = vec![
        notification(methods::CHANGES, changes("stranger", "c", vec![])),
        notification(methods::CHANGES, changes("a", "c", vec![long])),
        notification(methods::CHANGES, changes("a", "c", vec![item("1", "elsewhere")])),
        notification(methods::SYNC, json!({})),
        notification(methods::CHANGES, "nonsense"),
        Message::request(77, "secret/get", json!({})),
        Message::ok(Id::Number(999), json!(1)),
        Message::ok(Id::Text("x".into()), json!(1)),
        notification(methods::NOTIFY, Notify { account: "stranger".into(), item: "i".into(), urgency: Urgency::High, group: None }),
        notification(methods::PROGRESS, TaskProgress { key: "k".into(), label: "l".into(), step: None, cancellable: true }),
    ];
    let host = script.host(quick());
    host.allow_account("a");
    ask(&host, methods::INVOKE);
    assert_eq!(host.dropped(), 9);
    assert_eq!(host.drain(), [Incoming::Progress(TaskProgress { key: "k".into(), label: "l".into(), step: None, cancellable: true })], "only the valid one was acted on");
    assert_eq!(host.status(), Status::Running);
    assert_eq!(ask(&host, methods::INVOKE), json!("done"), "and it still works");
}

// spec: EXT-005, EXT-055
#[test]
fn ext_055_a_request_the_check_refuses_is_answered_with_an_error_value_and_still_counted() {
    let mut script = Script::new("mail");
    script.on_invoke = vec![Message::request(77, "secret/get", json!({})), Message::request(78, methods::HELLO, json!({}))];
    let host = script.host(quick());
    ask(&host, methods::INVOKE);
    wait_for("both answered", || script.heard.lock().unwrap().len() == 2);
    let heard = script.heard.lock().unwrap().clone();
    for (r, id) in heard.iter().zip([77, 78]) {
        assert_eq!(r.id, Id::Number(id));
        let e = r.outcome.as_ref().unwrap_err();
        assert_eq!(e.code, METHOD_NOT_FOUND, "a method an extension may not send");
        assert!(e.message.contains("method"), "{}", e.message);
    }
    assert_eq!(host.dropped(), 2, "refused, so counted as before");
    assert_eq!(ask(&host, methods::INVOKE), json!("done"), "and the source goes on");
}

// spec: EXT-005, EXT-055
#[test]
fn ext_055_the_error_value_of_a_refused_request_is_a_method_error_or_an_invalid_params_error() {
    use shale_source_protocol::framing::INVALID_PARAMS;
    use shale_source_protocol::validate::ValidationError;
    let why = |field: &str| ValidationError { field: field.into(), reason: "nope".into() };
    assert_eq!(crate::extension::check::refusal(&why("method")).code, METHOD_NOT_FOUND);
    assert_eq!(crate::extension::check::refusal(&why("params")).code, INVALID_PARAMS);
    assert!(crate::extension::check::refusal(&why("vault.family")).message.contains("vault.family"));
}

#[test]
fn ext_005_a_request_for_a_service_gets_an_error_value_not_a_drop() {
    let mut script = Script::new("mail");
    script.on_invoke = vec![Message::request(5, methods::OAUTH_START, json!({}))];
    let host = script.host(quick());
    ask(&host, methods::INVOKE);
    assert_eq!(host.dropped(), 0);
}

#[test]
fn ext_001_an_extension_with_another_id_is_refused_and_not_started_again() {
    let script = Script { hello: hello_of("intruder", &[(1, 0)], &[]), ..Script::new("mail") };
    let host = Host::new(config("mail", quick()), script.launcher()).unwrap();
    assert!(host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap().is_err());
    wait_for("refused", || matches!(host.status(), Status::Refused(_)));
    assert!(matches!(host.status(), Status::Refused(ref why) if why.contains("intruder")));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(host.starts(), 1, "a refused extension is not restarted");
    assert!(host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap().is_err());
}

#[test]
fn ext_001_an_extension_with_no_common_major_is_refused() {
    let host = Script { hello: hello_of("mail", &[(2, 0)], &[]), ..Script::new("mail") }.host(quick());
    host.ensure_started();
    wait_for("refused", || matches!(host.status(), Status::Refused(_)));
    let Status::Refused(why) = host.status() else { unreachable!() };
    assert!(why.contains(&NO_COMMON_VERSION.to_string()) || why.contains("major"), "{why}");
    assert_eq!(host.starts(), 1);
    assert!(host.negotiated().is_none());
}

#[test]
fn ext_002_a_request_in_flight_when_the_extension_dies_gets_an_error_value() {
    let mut script = Script::new("mail");
    script.die_on_invoke = true;
    let host = script.host(quick());
    let answer = host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap();
    assert!(answer.is_err());
    wait_for("the restart", || host.starts() >= 2);
}

// spec: EXT-325, #1541
#[test]
fn ext_325_a_request_that_was_handed_to_the_link_and_has_no_answer_at_the_stop_is_in_doubt_and_the_others_are_certain() {
    // To fail: answer the open requests of `stop_link` with `stopped()` instead of `unanswered()` (the doubt becomes a certainty).
    let mut script = Script::new("mail");
    script.die_on_invoke = true;
    let host = script.host(quick());
    let e = host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap().unwrap_err();
    assert_eq!(e.code, ANSWER_MISSING, "the add-on took the line and stopped: not known whether it did anything");
    wait_for("the restart", || host.starts() >= 2);
    // a request that waits for a helper that never comes up was never given to it: certain
    let mut dead = Script::new("mail");
    dead.die_first = usize::MAX;
    let host = dead.host(quick());
    // To fail: answer `queued` in `stop_link` with `unanswered()`.
    let e = host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap().unwrap_err();
    assert_eq!(e.code, INTERNAL_ERROR, "a request that was queued and never sent is certain: {}", e.message);
    wait_for("the crash loop", || host.status() == Status::CrashLoop);
    // To fail: use `unanswered()` for the refusals of `on_request` (crash loop, refused, restarting).
    let e = host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap().unwrap_err();
    assert_eq!(e.code, INTERNAL_ERROR, "no link: certain: {}", e.message);
}

#[test]
fn ext_002_a_dead_extension_is_restarted_with_a_backoff() {
    let mut script = Script::new("mail");
    script.die_first = 2;
    let host = script.host(quick());
    let begun = Instant::now();
    host.ensure_started();
    wait_for("the third start to run", || host.status() == Status::Running);
    assert_eq!(host.starts(), 3);
    assert!(begun.elapsed() >= Duration::from_millis(20 + 40), "the waits before the restarts were 20 and 40 ms");
    assert_eq!(ask(&host, methods::INVOKE), json!("done"));
}

#[test]
fn ext_002_a_crash_loop_stops_the_restarts_until_the_person_retries() {
    let mut script = Script::new("mail");
    script.die_first = usize::MAX;
    let host = script.host(quick());
    host.ensure_started();
    wait_for("the crash loop", || host.status() == Status::CrashLoop);
    assert_eq!(host.starts(), 4, "the first start and three restarts");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((host.status(), host.starts()), (Status::CrashLoop, 4), "no more restarts");
    let e = host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap().unwrap_err();
    assert!(e.message.contains("crashing"), "{e}");
    host.retry();
    wait_for("a start after the retry", || host.starts() > 4);
    wait_for("the next crash loop", || host.status() == Status::CrashLoop && host.starts() == 8);
}

#[test]
fn ext_002_a_hung_extension_that_ignores_the_heartbeat_is_restarted() {
    let script = Script::new("mail");
    // the time is what is under test: the limit is long enough for an answer on a loaded machine (DEV-130)
    let host = script.host(Timing { heartbeat_timeout: Duration::from_secs(3), ..quick() });
    host.ensure_started();
    wait_for("three pings", || script.pings.load(SeqCst) >= 3);
    assert_eq!((host.status(), host.starts()), (Status::Running, 1), "a heartbeat that is answered changes nothing");
    script.answer_pings.store(false, SeqCst);
    wait_for("the restart of the hung extension", || host.starts() >= 2);
}

#[test]
fn ext_002_an_idle_extension_is_stopped_and_started_again_by_the_next_request() {
    let script = Script::new("mail");
    let host = script.host(Timing { idle_timeout: Duration::from_millis(150), ..quick() });
    assert_eq!(ask(&host, methods::INVOKE), json!("done"));
    wait_for("the idle stop", || host.status() == Status::Stopped);
    assert_eq!(host.starts(), 1, "an idle stop is not a failure");
    assert_eq!(ask(&host, methods::INVOKE), json!("done"));
    assert_eq!(host.starts(), 2);
}

#[test]
fn ext_002_an_extension_with_a_long_lived_connection_is_not_stopped_for_being_idle() {
    let script = Script::new("mail");
    let host = script.host(Timing { idle_timeout: Duration::from_millis(100), ..quick() });
    host.set_long_lived(true);
    ask(&host, methods::INVOKE);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(host.status(), Status::Running);
    host.set_long_lived(false);
    wait_for("the idle stop", || host.status() == Status::Stopped);
}

#[test]
fn ext_002_a_helper_that_cannot_be_started_ends_in_a_crash_loop_and_never_panics() {
    let dir = test_dir::TestDir::new("ext-missing");
    let launcher = ProcessLauncher::new("mail", dir.join("no-such-helper"), dir.to_path_buf()).unwrap();
    let host = Host::new(config("mail", quick()), Box::new(launcher)).unwrap();
    host.ensure_started();
    // a helper that is not there can never be confined, so on Windows (where the system looks at the file before the start) the extension
    // is refused with the reason and not started again; elsewhere the start fails and the host starts it again until the crash loop
    #[cfg(windows)]
    {
        wait_for("the refusal", || matches!(host.status(), Status::Refused(_)));
        let Status::Refused(why) = host.status() else { unreachable!() };
        assert!(why.contains("not found"), "{why}");
        assert_eq!(host.starts(), 1, "it is not started again");
    }
    #[cfg(not(windows))]
    {
        wait_for("the crash loop", || host.status() == Status::CrashLoop);
        assert_eq!(host.starts(), 4);
    }
}

// ---------------------------------------------------------------- EXT-001, EXT-022 over a real child process

const CHILD_MODE: &str = "SHALE_EXT_CHILD";
const CHILD_ID: &str = "SHALE_EXT_ID";
const MARKER: &str = "SHALE_EXT_TEST_MARKER";
const OUTSIDE: &str = "SHALE_EXT_OUTSIDE";
const PORT: &str = "SHALE_EXT_PORT";
const HOST_PID: &str = "SHALE_EXT_HOST_PID";
const LOGS: &str = "SHALE_EXT_LOG_DIR";

/// Whether this process may send a signal to the process `pid` (signal 0: only the check, nothing is sent). A process of the same
/// person may, unless a sandbox says no.
#[cfg(unix)]
fn signals(pid: i32) -> bool {
    // SAFETY: `kill` with signal 0 sends nothing; it only reports whether a signal to `pid` would be allowed
    pid > 0 && unsafe { libc::kill(pid, 0) } == 0
}

#[cfg(not(unix))]
fn signals(_: i32) -> bool {
    false
}

/// The helper of the process tests: this test binary, started again with `CHILD_MODE` set, speaks the protocol on its
/// stdio and ends the process (so the harness prints nothing more). Without the variable it is a test that passes.
/// Modes: `ok` (answers `hello`, `ssp/ping`; `invoke` reports its environment and working directory), `garbage`
/// (like `ok`, but `invoke` first writes lines that are no messages), `noisy` (like `ok`, after a line with a token on its stderr), `wrong_id` (says it is `intruder`), `die`, `spawn` (Unix: `invoke` starts a program that runs for
/// minutes and answers its process id, and the helper does not end when its input is closed: only a kill ends it, EXT-270).
/// The test harness prints "running 1 test" and "test <name> ... " on stdout before the test runs; the host drops those
/// lines as lines that are no message, so the tests below count what is dropped after the handshake.
#[test]
fn ext_001_child_source_of_the_host_tests() {
    let Ok(mode) = std::env::var(CHILD_MODE) else { return };
    if mode == "die" {
        std::process::exit(3);
    }
    let id = if mode == "wrong_id" { "intruder".to_string() } else { std::env::var(CHILD_ID).unwrap_or_default() };
    // the harness has printed "test <name> ... " without a newline: end that line, so our lines start clean
    println!();
    if mode == "noisy" {
        eprintln!("helper says: GET https://hs.example.org/sync?access_token=syt_hunter2 failed");
    }
    let mut end = Endpoint::new(std::io::stdin(), std::io::stdout());
    loop {
        let r = match end.recv() {
            Ok(Some(Message::Request(r))) => r,
            Ok(None) | Err(shale_source_protocol::framing::FrameError::Io(_)) if mode == "spawn" => loop {
                std::thread::sleep(Duration::from_secs(3600));
            },
            Ok(None) | Err(shale_source_protocol::framing::FrameError::Io(_)) => std::process::exit(0),
            _ => continue,
        };
        let reply = match r.method.as_str() {
            methods::HELLO => Message::ok(r.id, hello_of(&id, &[(1, 0)], &[])),
            #[cfg(unix)]
            methods::INVOKE if mode == "spawn" => {
                // (the helper's environment has no PATH: the program is looked for where Shale looks, and in `/bin`, its only place on macOS)
                let sleep = crate::program::find_in("sleep", &crate::program::search_dirs(&[std::path::PathBuf::from("/bin")])).expect("sleep is installed");
                let mut cmd = crate::program::unconfined(sleep, crate::program::Why::TestOnly);
                let child = crate::program::spawn(cmd.arg("300")).expect("sleep starts");
                let id = child.id();
                // the host kills it with the helper's process group: this process never waits for it
                std::mem::forget(child);
                Message::ok(r.id, json!({ "child": id }))
            }
            methods::INVOKE => {
                if mode == "garbage" {
                    use std::io::Write;
                    let mut out = std::io::stdout().lock();
                    let _ = writeln!(out, "this is not json");
                    let _ = writeln!(out, "{{\"jsonrpc\":\"2.0\"}}");
                    let _ = writeln!(out, "{}", "x".repeat(shale_source_protocol::framing::MAX_LINE + 10));
                    let _ = out.flush();
                }
                if mode == "confine" {
                    let var = |name: &str| std::env::var(name).unwrap_or_default();
                    let (vault, inside) = (std::path::PathBuf::from(var(OUTSIDE)), std::env::current_dir().unwrap().join("note.txt"));
                    let port: u16 = var(PORT).parse().unwrap_or(1);
                    let tried = json!({
                        "read_outside": std::fs::read(vault.join("secret.txt")).is_ok(),
                        "list_outside": std::fs::read_dir(&vault).is_ok(),
                        "write_outside": std::fs::write(vault.join("new.txt"), b"x").is_ok(),
                        "overwrite_outside": std::fs::write(vault.join("secret.txt"), b"x").is_ok(),
                        "write_inside": std::fs::write(&inside, b"mine").is_ok(),
                        "read_inside": std::fs::read(&inside).is_ok_and(|b| b == b"mine"),
                        "connect": std::net::TcpStream::connect(("127.0.0.1", port)).is_ok(),
                        "signal_host": signals(var(HOST_PID).parse().unwrap_or(0)),
                        // EXT-286: the folder of the logs, which the host writes, is neither read nor written by the helper
                        "write_log": std::fs::write(std::path::PathBuf::from(var(LOGS)).join("helper.log"), b"x").is_ok(),
                        "make_in_log_dir": std::fs::write(std::path::PathBuf::from(var(LOGS)).join("planted.txt"), b"x").is_ok(),
                        "list_log_dir": std::fs::read_dir(var(LOGS)).is_ok(),
                    });
                    let _ = end.send(&Message::ok(r.id, tried));
                    continue;
                }
                let names: Vec<String> = std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
                let cwd = std::env::current_dir().map(|p| p.display().to_string()).unwrap_or_default();
                Message::ok(r.id, json!({"env": names, "cwd": cwd}))
            }
            _ => Message::ok(r.id, json!({})),
        };
        let _ = end.send(&reply);
    }
}

/// The program of the helper: this test program. On Windows a copy of it in a folder of its own (made once for the process): the
/// container may read the whole folder of the helper's program, and `target\debug\deps` holds more files than a permission is
/// given to one by one (`appcontainer::MAX_TREE_ENTRIES`).
fn helper_program() -> std::path::PathBuf {
    let exe = std::env::current_exe().unwrap();
    if !cfg!(windows) {
        return exe;
    }
    static COPY: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    COPY.get_or_init(|| {
        let dir = test_dir::TestDir::for_process("ext-helper-bin").join("bin");
        std::fs::create_dir_all(&dir).unwrap();
        let copy = dir.join("shale-source-mail.exe");
        std::fs::copy(&exe, &copy).unwrap();
        copy
    })
    .clone()
}

fn helper(dir: &test_dir::TestDir, mode: &str) -> ProcessLauncher {
    let exe = helper_program();
    let launcher = ProcessLauncher::new("mail", exe, dir.to_path_buf()).unwrap();
    // a test machine that cannot confine (no Landlock) still runs the protocol tests: the helper then runs as it is, and
    // the confinement tests skip themselves there
    let launcher = if crate::sandbox::support().files { launcher } else { launcher.with_support(crate::sandbox::Support { files: true, network: true, how: "test".into(), missing: None }) };
    launcher.args(["--exact", "extension::host_tests::ext_001_child_source_of_the_host_tests", "--nocapture", "--test-threads=1"]).env(CHILD_MODE, mode).env(CHILD_ID, "mail")
}

// spec: EXT-001, SEC-060
#[test]
fn ext_001_a_helper_process_is_started_with_stdio_pipes_and_answers_the_hello() {
    let dir = test_dir::TestDir::new("ext-process");
    let host = Host::new(config("mail", quick()), Box::new(helper(&dir, "ok"))).unwrap();
    assert_eq!(host.starts(), 0);
    let answer = ask(&host, methods::INVOKE);
    assert!(answer["env"].is_array());
    assert_eq!(host.status(), Status::Running);
    assert_eq!(host.negotiated().unwrap().version, ProtocolVersion::CURRENT);
}

#[test]
fn ext_022_the_helper_has_a_cleaned_environment_and_its_data_folder_as_working_directory() {
    let dir = test_dir::TestDir::new("ext-env");
    std::env::set_var(MARKER, "secret");
    let expected = work_dir(dir.as_ref(), "mail");
    assert!(!expected.exists(), "the folder is made by the start");
    let host = Host::new(config("mail", quick()), Box::new(helper(&dir, "ok"))).unwrap();
    let answer = ask(&host, methods::INVOKE);
    let names: Vec<&str> = answer["env"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    assert!(!names.contains(&MARKER), "the helper sees no variable of Shale's environment: {names:?}");
    assert!(names.contains(&CHILD_MODE) && names.contains(&CHILD_ID), "only the added ones: {names:?}");
    #[cfg(unix)]
    assert!(!names.contains(&"HOME") && !names.contains(&"PATH"), "{names:?}");
    assert_eq!(std::path::Path::new(answer["cwd"].as_str().unwrap()).canonicalize().unwrap(), expected.canonicalize().unwrap());
    assert!(expected.starts_with(dir.join("shale").join("addons")));
}

// spec: EXT-286
#[test]
fn ext_286_the_stderr_of_a_helper_is_kept_by_the_host_in_its_data_folder_with_the_token_scrubbed() {
    let dir = test_dir::TestDir::new("ext-stderr");
    let host = Host::new(config("mail", quick()), Box::new(helper(&dir, "noisy"))).unwrap();
    ask(&host, methods::INVOKE);
    let log = super::helper_log::path_in(&super::helper_log::log_dir(dir.as_ref(), "mail"));
    assert!(!super::helper_log::path_in(&work_dir(dir.as_ref(), "mail")).exists(), "nothing is written in the helper's own folder");
    wait_for("the helper's line in its log", || std::fs::read_to_string(&log).is_ok_and(|t| t.contains("helper says:")));
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("helper says: GET https://hs.example.org/sync?[hidden] failed"), "{text}");
    assert!(!text.contains("hunter2"), "{text}");
}

#[test]
fn ext_022_an_id_that_is_not_a_plain_name_is_not_accepted_as_a_folder() {
    let dir = test_dir::TestDir::new("ext-id");
    for bad in ["", "..", "a/b", "a\\b", "Mail", "a b"] {
        assert!(ProcessLauncher::new(bad, "x".into(), dir.to_path_buf()).is_err(), "{bad:?}");
    }
    assert!(ProcessLauncher::new("my-mail_2", "x".into(), dir.to_path_buf()).is_ok());
}

#[test]
fn ext_001_a_helper_that_says_it_is_another_extension_is_refused() {
    let dir = test_dir::TestDir::new("ext-wrong");
    let host = Host::new(config("mail", quick()), Box::new(helper(&dir, "wrong_id"))).unwrap();
    host.ensure_started();
    wait_for("refused", || matches!(host.status(), Status::Refused(_)));
    assert_eq!(host.starts(), 1);
}

#[test]
fn ext_005_lines_that_are_no_messages_from_a_helper_are_dropped_and_counted() {
    let dir = test_dir::TestDir::new("ext-garbage");
    let host = Host::new(config("mail", quick()), Box::new(helper(&dir, "garbage"))).unwrap();
    host.ensure_started();
    wait_for("running", || host.status() == Status::Running);
    let before = host.dropped();
    ask(&host, methods::INVOKE);
    // not JSON, not JSON-RPC, longer than a line may be
    assert_eq!(host.dropped() - before, 3);
    assert_eq!(host.status(), Status::Running);
}

#[test]
fn ext_002_a_helper_process_that_dies_is_restarted_and_ends_in_a_crash_loop() {
    let dir = test_dir::TestDir::new("ext-die");
    let host = Host::new(config("mail", quick()), Box::new(helper(&dir, "die"))).unwrap();
    host.ensure_started();
    wait_for("the crash loop", || host.status() == Status::CrashLoop);
    assert_eq!(host.starts(), 4);
}

/// Whether the process `pid` runs: a program that was killed and not yet reaped (a zombie) is gone.
#[cfg(unix)]
fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process exists
    if unsafe { libc::kill(pid, 0) } != 0 {
        return false;
    }
    std::fs::read_to_string(format!("/proc/{pid}/stat")).map_or(true, |stat| !stat.rsplit(") ").next().unwrap_or("").starts_with('Z'))
}

// spec: EXT-270
// Unix only: the helper leads a process group (`process_group`) and the host kills the group (`kill(-pgid)`); Windows ends the tree with `taskkill /T` and the job of the sandbox,
// and Windows runs the first add-ons in process (EXT-107, #1046). Run on macOS 27.2 arm64 (#1046): the helper there runs under its Seatbelt profile.
#[cfg(unix)]
#[test]
fn ext_270_a_helper_that_is_killed_takes_the_programs_it_started_with_it() {
    let dir = test_dir::TestDir::new("ext-group-kill");
    let timing = Timing { stop_grace: Duration::from_millis(200), ..quick() };
    let host = Host::new(config("mail", timing), Box::new(helper(&dir, "spawn"))).unwrap();
    let pid = i32::try_from(ask(&host, methods::INVOKE)["child"].as_u64().unwrap()).unwrap();
    assert!(alive(pid), "the program the helper started runs");
    // the helper does not end when its input is closed, so the host kills it after the grace
    drop(host);
    wait_for("the program the helper started to end with it", || !alive(pid));
}

// ---------------------------------------------------------------- EXT-031: the helper runs confined, or not at all

/// What the confined helper (mode `confine`) could do: a folder that stands in for the vault (with a file in it), the
/// helper's own data folder, and a TCP port on this computer. Linux (Landlock, seccomp) and macOS (the Seatbelt profile of EXT-069,
/// EXT-079, run by `sandbox-exec`).
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn confined_probe(caps: shale_source_protocol::Capabilities) -> Option<Value> {
    let can = crate::sandbox::support();
    if !can.files || !can.network {
        eprintln!("skipping: this system cannot confine a program (no Landlock or sandbox-exec, or no way to stop the network)");
        return None;
    }
    let dir = test_dir::TestDir::new("ext-confined");
    let vault = dir.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(vault.join("secret.txt"), "the vault").unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    // the folder of the logs is there before the helper starts, so that a refused write is the sandbox's answer, not a missing folder
    let logs = super::helper_log::log_dir(dir.as_ref(), "mail");
    crate::fsutil::ensure_private_dir(&logs).unwrap();
    let storage = caps.storage;
    let launcher = helper(&dir, "confine").env(LOGS, logs.as_os_str()).env(OUTSIDE, vault.as_os_str()).env(PORT, port.to_string()).env(HOST_PID, std::process::id().to_string()).capabilities(caps);
    let host = Host::new(config("mail", quick()), Box::new(launcher)).unwrap();
    let answer = ask(&host, methods::INVOKE);
    assert_eq!(host.status(), Status::Running);
    assert_eq!(std::fs::read_to_string(vault.join("secret.txt")).unwrap(), "the vault", "the vault file is untouched");
    assert!(!vault.join("new.txt").exists(), "nothing was made in the vault");
    assert!(!logs.join("planted.txt").exists(), "nothing was made in the log folder");
    let kept = std::fs::read_to_string(work_dir(dir.as_ref(), "mail").join("note.txt")).ok();
    assert_eq!(kept.as_deref(), storage.then_some("mine"), "what it wrote in its folder is there only with `[storage]`");
    Some(answer)
}

// spec: EXT-031, EXT-069, EXT-079
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn ext_031_a_helper_reads_and_writes_only_its_own_folder_and_has_no_network_unless_the_manifest_says() {
    let Some(a) = confined_probe(shale_source_protocol::Capabilities::default()) else { return };
    // the hello worked (ask returned), and inside its folder it can write nothing without `[storage]` (EXT-490)
    assert_eq!(a["write_inside"], false, "{a}");
    for what in ["read_outside", "list_outside", "write_outside", "overwrite_outside", "connect"] {
        assert_eq!(a[what], false, "{what} is refused: {a}");
    }
    // the Seatbelt profile lets a helper signal itself only, not Shale or another process of the person (on Linux that is Landlock ABI 6's
    // scoping, and ptrace is `sandbox_tests::ext_031_ptrace_and_reading_another_process_are_refused`)
    #[cfg(target_os = "macos")]
    assert_eq!(a["signal_host"], false, "no signal to another process: {a}");
}

// spec: EXT-490, EXT-031
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn ext_490_a_helper_with_storage_writes_and_reads_its_own_folder() {
    let Some(a) = confined_probe(shale_source_protocol::Capabilities { storage: true, ..Default::default() }) else { return };
    assert_eq!((&a["write_inside"], &a["read_inside"]), (&json!(true), &json!(true)), "{a}");
    for what in ["write_outside", "overwrite_outside", "write_log", "make_in_log_dir", "connect"] {
        assert_eq!(a[what], false, "{what} is refused: {a}");
    }
}

// spec: EXT-491
#[test]
fn ext_491_a_helper_with_storage_gets_ten_seconds_to_stop_and_never_less_than_it_had() {
    let base = |secs| Timing { stop_grace: Duration::from_secs(secs), ..Timing::default() };
    assert_eq!(base(2).allowing_storage(false).stop_grace, Duration::from_secs(2));
    assert_eq!(base(2).allowing_storage(true).stop_grace, Duration::from_secs(10));
    assert_eq!(base(30).allowing_storage(true).stop_grace, Duration::from_secs(30));
}

// spec: EXT-286, EXT-031
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn ext_286_a_confined_helper_cannot_write_or_read_the_folder_of_the_logs() {
    let Some(a) = confined_probe(shale_source_protocol::Capabilities::default()) else { return };
    for what in ["write_log", "make_in_log_dir", "list_log_dir"] {
        assert_eq!(a[what], false, "{what} is refused: {a}");
    }
}

// spec: EXT-031, EXT-009, EXT-069, EXT-079
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn ext_031_the_network_capability_of_the_manifest_opens_the_network_and_nothing_else() {
    let caps = shale_source_protocol::Capabilities { network: true, ..Default::default() };
    let Some(a) = confined_probe(caps) else { return };
    assert_eq!(a["connect"], true, "the manifest asked for the network: {a}");
    for what in ["read_outside", "list_outside", "write_outside", "overwrite_outside"] {
        assert_eq!(a[what], false, "{what} is refused: {a}");
    }
}

fn nothing_confines() -> crate::sandbox::Support {
    crate::sandbox::Support { files: false, network: false, how: "none".into(), missing: Some("no sandbox here".into()) }
}

// spec: EXT-031
#[test]
fn ext_031_a_system_that_cannot_confine_refuses_to_start_the_extension() {
    let dir = test_dir::TestDir::new("ext-unsupported");
    let err = helper(&dir, "ok").capabilities(shale_source_protocol::Capabilities { network: true, ..Default::default() }).with_support(nothing_confines()).command().expect_err("no command without a sandbox");
    assert_eq!(err.kind(), std::io::ErrorKind::Unsupported);
    assert!(err.to_string().contains("no sandbox here"), "{err}");
    let host = Host::new(config("mail", quick()), Box::new(helper(&dir, "ok").with_support(nothing_confines()))).unwrap();
    host.ensure_started();
    wait_for("the refusal", || matches!(host.status(), Status::Refused(_)));
    let Status::Refused(why) = host.status() else { unreachable!() };
    assert!(why.contains("no sandbox here"), "{why}");
    assert_eq!(host.starts(), 1, "it is not started again");
    assert!(matches!(host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(5)), Some(Err(_))), "a request is answered with an error");
}

// spec: EXT-031, EXT-069
#[cfg(target_os = "macos")]
#[test]
fn ext_031_a_helper_whose_folder_the_macos_profile_cannot_name_is_refused_and_never_runs_unconfined() {
    let dir = test_dir::TestDir::new("ext-unnamed");
    // a data folder with a line break in its name: `sbpl::literal` cannot write it, so `sandbox-exec` would not wrap the start
    let root = dir.join("data\nroot");
    let launcher = || ProcessLauncher::new("mail", helper_program(), root.clone()).unwrap();
    let err = launcher().command().expect_err("no command without a profile");
    assert_eq!(err.kind(), std::io::ErrorKind::Unsupported);
    assert!(err.to_string().contains("profile"), "{err}");
    let host = Host::new(config("mail", quick()), Box::new(launcher())).unwrap();
    host.ensure_started();
    wait_for("the refusal", || matches!(host.status(), Status::Refused(_)));
    assert_eq!(host.starts(), 1, "it is not started again");
}

// spec: EXT-031
#[test]
fn ext_031_the_refusal_names_what_the_system_cannot_keep() {
    use super::sandbox::refusal;
    use crate::sandbox::{Policy, Support};
    let all = Support { files: true, network: true, how: "x".into(), missing: None };
    let files_only = Support { network: false, missing: Some("net".into()), ..all.clone() };
    let nothing = Support { files: false, network: false, ..all.clone() };
    let closed = Policy::default();
    let open = Policy { network: true, ..Policy::default() };
    assert_eq!(refusal(&all, &closed, None), None);
    assert_eq!(refusal(&all, &open, None), None);
    assert!(refusal(&files_only, &closed, None).unwrap().contains("off the network"), "a helper without the network capability must be kept off it");
    assert_eq!(refusal(&files_only, &open, None), None, "with the capability the network need not be stopped");
    assert!(refusal(&nothing, &open, None).unwrap().contains("cannot confine"));
    assert!(refusal(&all, &closed, Some("the folder".into())).unwrap().contains("the folder"), "what the start itself says wins");
}

// spec: EXT-031, EXT-490
#[test]
fn ext_031_the_policy_of_a_helper_is_its_folder_and_the_system_and_no_vault_and_no_config() {
    let dir = test_dir::TestDir::new("ext-policy");
    let data = work_dir(dir.as_ref(), "mail");
    let exe = dir.join("bin").join("shale-source-mail");
    let p = super::sandbox::policy(&exe, &data, &shale_source_protocol::Capabilities::default());
    assert!(p.read.contains(&data), "its own folder is read");
    #[cfg(not(windows))]
    assert!(!p.write.contains(&data) && !p.kept.contains(&data), "without `[storage]` it writes no folder (EXT-490): {p:?}");
    let storage = shale_source_protocol::Capabilities { storage: true, ..Default::default() };
    let s = super::sandbox::policy(&exe, &data, &storage);
    assert!(s.write.contains(&data) && s.read.contains(&data), "with `[storage]` its folder is read and written");
    // a folder that another test's stand-in is allowed to write (registered process-wide) is not the helper's
    #[cfg(unix)]
    {
        let other = test_dir::TestDir::new("ext-policy-other");
        let _allowed = crate::sandbox::policies::allow_writes_in_tests(other.as_ref());
        let q = super::sandbox::policy(&exe, &data, &shale_source_protocol::Capabilities::default());
        assert!(!q.write.contains(&other.to_path_buf()), "a process-wide test folder is not writable by a helper: {:?}", q.write);
    }
    assert!(p.write.iter().all(|w| w == &data || w == std::path::Path::new("/dev/null")), "no other folder is written: {:?}", p.write);
    assert!(p.read.contains(&dir.join("bin")), "its own install folder is read");
    assert!(!p.network && p.ports.is_empty() && p.unix_sockets.is_empty());
    assert_eq!(p.env, crate::sandbox::Env::Clean(vec![]));
    let net = super::sandbox::policy(&exe, &data, &shale_source_protocol::Capabilities { network: true, ..Default::default() });
    assert!(net.network);
}

// spec: EXT-002
#[test]
fn ext_002_a_crash_loop_shows_a_banner_with_retry_until_the_extension_runs_again() {
    use super::services::banner::banner;
    let mut script = Script::new("mail");
    script.die_first = 4;
    let host = script.host(quick());
    host.ensure_started();
    wait_for("the crash loop", || host.status() == Status::CrashLoop);
    let b = banner("Mail", &host.status()).expect("a banner for a crash loop");
    assert!(b.can_retry);
    // the editor goes on: the host answers at once, with an error value
    assert!(host.request(methods::INVOKE, Value::Null).wait(Duration::from_secs(60)).unwrap().is_err());
    host.retry();
    wait_for("running again", || host.status() == Status::Running);
    assert_eq!(banner("Mail", &host.status()), None, "the banner goes when the extension runs");
}

// spec: EXT-055
#[test]
fn ext_055_an_answer_that_took_long_is_logged_with_its_method_and_nothing_else() {
    assert_eq!(slow_answer(methods::VAULT_LIST, SLOW_ANSWER - Duration::from_millis(1)), None);
    let line = slow_answer(methods::HTTP_REQUEST, Duration::from_secs(61)).unwrap();
    assert!(line.contains("61 s") && line.contains("http/request"), "{line}");
}
