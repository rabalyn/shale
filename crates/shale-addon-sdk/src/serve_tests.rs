//! Tests of the request loop, the Session, the threaded loop and the conformance kit on the example add-on (EXT-251, EXT-252).

use crate::conformance::{assert_conforms, run, Helper, Subject};
use crate::example::{Demo, ID, VERSION};
use crate::hello::{hello, known_features, V1_1};
use crate::manifest::ManifestBuilder;
use crate::retry::RetryPolicy;
use crate::serve::serve;
use crate::testing::FakeHost;
use crate::threaded::{self, Call, Handled, Options, Outbox, Service};
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Id, Message, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::{in_process, pipe, Endpoint, PipeEndpoint, PipeReader, PipeWriter};
use shale_source_protocol::{feature, methods, sync_task_key, Family, Hello, ProtocolVersion};
use std::sync::Arc;
use std::time::Duration;

fn subject(start: impl Fn() -> Helper + 'static) -> Subject {
    let manifest = ManifestBuilder::new(ID, VERSION).name("Demo").family(&Family::Generic).target("x86_64-unknown-linux-gnu").field("sinks", json!([{"id": "s", "name": "S", "push_label": "Push"}])).build().expect("a manifest");
    Subject { id: ID.into(), start: Box::new(start), manifest, retry: RetryPolicy::DEFAULT }
}

/// The host's end of a loop on a thread: runs `body` with a connected endpoint, then closes it and waits for the loop to end.
fn with_demo<T>(body: impl FnOnce(&mut PipeEndpoint) -> T) -> T {
    let (mut host_end, mut helper_end) = in_process();
    let thread = std::thread::spawn(move || serve(&mut helper_end, &mut Demo));
    let out = body(&mut host_end);
    drop(host_end);
    assert_eq!(thread.join().expect("the loop ends"), Ok(()));
    out
}

fn host_hello(features: &[&str]) -> Value {
    serde_json::to_value(Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], features)).expect("a hello")
}

// spec: EXT-252
#[test]
fn ext_252_the_conformance_kit_passes_the_example_add_on() {
    assert_conforms(&subject(|| Helper::serving(Demo)));
}

// spec: EXT-252
#[test]
fn ext_252_the_kit_names_what_a_helper_gets_wrong() {
    // a helper that answers every request with an empty result: no hello, an unknown method that is accepted
    let lax = || {
        Helper::in_process(|reader, writer| {
            let mut wire = Endpoint::new(reader, writer);
            loop {
                match wire.recv() {
                    Ok(Some(Message::Request(r))) => {
                        if wire.send(&Message::ok(r.id, json!({}))).is_err() {
                            break;
                        }
                    }
                    Ok(None) | Err(FrameError::Io(_)) => break,
                    Ok(Some(_)) | Err(_) => {}
                }
            }
        })
    };
    let failures = run(&subject(lax));
    assert!(failures.iter().any(|f| f.starts_with("hello:")), "{failures:?}");
    assert!(failures.iter().any(|f| f.starts_with("unknown method:")), "{failures:?}");
    assert!(failures.iter().any(|f| f.starts_with("manifest:")), "{failures:?}");
}

// spec: EXT-252
#[test]
fn ext_252_the_kit_refuses_a_manifest_that_does_not_fit_the_hello() {
    let mut s = subject(|| Helper::serving(Demo));
    s.manifest = ManifestBuilder::new(ID, "9.9.9").target("x86_64-unknown-linux-gnu").build().expect("a manifest");
    let failures = run(&s);
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].starts_with("manifest:") && failures[0].contains("9.9.9"), "{failures:?}");
}

// spec: EXT-251, EXT-004
#[test]
fn ext_251_the_loop_negotiates_the_hello_and_the_add_on_can_require_a_feature() {
    let features = known_features();
    with_demo(|wire| {
        let mut host = FakeHost::new();
        // no hello yet: a test host is taken as it is
        assert_eq!(host.request_over(wire, 1, "needs-sinks", Value::Null), Ok(json!(true)));
        let n = host.hello_over(wire, &serde_json::from_value(host_hello(&[])).expect("hello")).expect("negotiated");
        assert!(n.features.is_empty());
        let refused = host.request_over(wire, 2, "needs-sinks", Value::Null).unwrap_err();
        assert_eq!(refused.code, INTERNAL_ERROR);
        let n = host.hello_over(wire, &serde_json::from_value(host_hello(&features)).expect("hello")).expect("negotiated");
        assert!(n.has(feature::SINKS));
        assert_eq!(host.request_over(wire, 3, "needs-sinks", Value::Null), Ok(json!(true)));
        let none = Hello::new(vec![ProtocolVersion::new(2, 0)], &[]);
        assert_eq!(host.hello_over(wire, &none).unwrap_err().code, NO_COMMON_VERSION);
        let bad = host.request_over(wire, 4, methods::HELLO, json!({"protocol": "one"})).unwrap_err();
        assert_eq!(bad.code, INVALID_PARAMS);
    });
}

// spec: EXT-281
#[test]
fn ext_281_the_loop_refuses_a_host_of_another_build_with_a_text_and_answers_at_once() {
    with_demo(|wire| {
        let mut host = FakeHost::new();
        let mut other: Hello = serde_json::from_value(host_hello(&[])).expect("hello");
        other.build_id = Some("not-this-build".into());
        let answer = host.hello_over(wire, &other);
        if cfg!(debug_assertions) {
            let e = answer.unwrap_err();
            assert_eq!(e.code, NO_COMMON_VERSION);
            assert!(e.message.contains("built from other sources than Shale"), "{}", e.message);
        } else {
            assert!(answer.is_ok(), "a release build checks no id");
        }
        let same: Hello = serde_json::from_value(host_hello(&[])).expect("hello");
        assert!(host.hello_over(wire, &same).is_ok(), "an equal id passes (host_hello is built by Hello::new)");
    });
}

// spec: EXT-251
#[test]
fn ext_251_an_unknown_method_and_bad_params_are_errors_and_the_loop_goes_on() {
    with_demo(|wire| {
        let mut host = FakeHost::new();
        let e = host.request_over(wire, 1, "no/such", json!({})).unwrap_err();
        assert_eq!((e.code, e.message.as_str()), (METHOD_NOT_FOUND, "no method no/such"));
        assert_eq!(host.request_over(wire, 2, "fetch", json!({"account": 5})).unwrap_err().code, INVALID_PARAMS);
        assert_eq!(host.request_over(wire, 3, "echo", json!({"a": 1})), Ok(json!({"a": 1})));
        assert_eq!(host.request_over(wire, 4, methods::PING, Value::Null), Ok(json!({})));
    });
}

// spec: EXT-251
#[test]
fn ext_251_a_run_asks_the_host_and_stops_at_its_next_step_after_a_cancel() {
    with_demo(|wire| {
        let mut host = FakeHost::new();
        host.answer("http/request", json!({"status": 200}));
        let urls: Vec<String> = (1..=6).map(|n| format!("https://x.test/{n}")).collect();
        let all = host.request_over(wire, 1, "fetch", json!({"account": "a", "urls": urls})).expect("a run");
        assert_eq!(all, json!({"fetched": 6, "stopped": false}));
        assert_eq!(host.progress.len(), 6);
        // the host cancels after the second request: the cancel is read while the third request waits, so the run stops after it
        host.calls.clear();
        host.progress.clear();
        host.cancel_after = Some(("http/request".into(), 2));
        host.cancel_task = Some(sync_task_key("a"));
        let stopped = host.request_over(wire, 2, "fetch", json!({"account": "a", "urls": urls})).expect("a run");
        assert_eq!(stopped, json!({"fetched": 3, "stopped": true}));
        assert_eq!(host.count("http/request"), 3);
        // the next run of the same task starts afresh: the old cancel is forgotten
        host.cancel_after = None;
        host.cancelled = false;
        host.cancel_task = None;
        let again = host.request_over(wire, 3, "fetch", json!({"account": "a", "urls": urls})).expect("a run");
        assert_eq!(again, json!({"fetched": 6, "stopped": false}));
    });
}

// spec: EXT-251
#[test]
fn ext_251_a_request_that_arrives_while_a_run_waits_for_the_host_is_answered_at_once() {
    with_demo(|wire| {
        wire.send(&Message::request(1, "fetch", json!({"account": "a", "urls": ["https://x.test/"]}))).expect("send");
        let Some(Message::Request(ask)) = wire.recv().expect("recv") else { panic!("the run asks the host first") };
        assert_eq!(ask.method, "http/request");
        // meanwhile: a ping is answered, a cancel is taken, anything else is told the add-on is busy
        for (id, method, params) in [(10, methods::PING, Value::Null), (11, methods::TASKS_CANCEL, json!({"key": "other"})), (12, "echo", json!({}))] {
            wire.send(&Message::request(id, method, params)).expect("send");
            let Some(Message::Response(r)) = wire.recv().expect("recv") else { panic!("an answer at once") };
            assert_eq!(r.id, Id::Number(id));
            assert_eq!(r.outcome.is_err(), id == 12, "{r:?}");
        }
        wire.send(&Message::ok(ask.id, json!({"status": 200}))).expect("send");
        let mut last = None;
        while last.is_none() {
            if let Message::Response(r) = wire.recv().expect("recv").expect("the helper is there") {
                last = Some(r);
            }
        }
        assert_eq!(last.expect("the run's answer").outcome, Ok(json!({"fetched": 1, "stopped": false})));
    });
}

// spec: EXT-251
#[test]
fn ext_251_a_429_is_retried_with_the_wait_the_server_names_and_the_attempts_are_counted() {
    with_demo(|wire| {
        let mut host = FakeHost::new();
        let mut busy = 2;
        host.on("http/request", move |_| {
            if busy > 0 {
                busy -= 1;
                Ok(json!({"status": 429, "headers": [{"name": "Retry-After", "value": "0"}]}))
            } else {
                Ok(json!({"status": 200}))
            }
        });
        let retries = host.request_over(wire, 1, "retrying", json!({"account": "a", "urls": ["https://x.test/"]}));
        assert_eq!(retries, Ok(json!(2)));
        assert_eq!(host.count("http/request"), 3);
        // the waits of the policy, recorded by the fake host, which never waits
        let mut fake = FakeHost::new();
        fake.answer("http/request", json!({"status": 429}));
        let e = crate::example::get_with_retry(&mut fake, &serde_json::from_value(json!({"account": "a", "method": "GET", "url": "https://x.test/"})).expect("req")).unwrap_err();
        assert_eq!(e.code, INTERNAL_ERROR);
        assert_eq!(fake.waits, [Duration::from_secs(1), Duration::from_secs(2), Duration::from_secs(4)]);
        assert_eq!(fake.count("http/request"), 4, "the first try and three retries");
    });
}

/// A service for the threaded loop.
struct Threads;

impl Service for Threads {
    fn hello(&self) -> Hello {
        hello(ID, VERSION, "", &V1_1, &[])
    }

    fn handle(&self, call: Call) -> Handled {
        match call.method.as_str() {
            "ask" => Handled::Answer(call.out.request("question", json!({"n": 1})).map(|a| json!({"asked": a}))),
            "early" => {
                call.out.reply(call.id.clone(), Ok(json!("early")));
                Handled::Replied
            }
            "cancelled" => Handled::Answer(Ok(json!(call.out.is_cancelled("k")))),
            "boom" => panic!("a handler that fails"),
            _ => Handled::Unknown,
        }
    }
}

// spec: EXT-251
#[test]
fn ext_251_the_threaded_loop_answers_on_threads_routes_answers_back_and_survives_a_panic() {
    let (to_service, service_reads) = pipe();
    let (service_writes, from_service) = pipe();
    let out = Arc::new(Outbox::new(Box::new(service_writes)));
    let service = Arc::new(Threads);
    let (loop_out, loop_service) = (out.clone(), service.clone());
    let thread = std::thread::spawn(move || threaded::serve(service_reads, &loop_out, &loop_service, &Options::default()));
    let mut host = Endpoint::new(from_service, to_service);
    let hello_answer = ask(&mut host, 1, methods::HELLO, host_hello(&[])).expect("hello");
    assert!(serde_json::from_value::<Hello>(hello_answer).is_ok());
    assert!(out.negotiated().is_some());
    assert_eq!(ask(&mut host, 2, methods::PING, Value::Null), Ok(json!({})));
    assert_eq!(ask(&mut host, 3, "ask", Value::Null), Ok(json!({"asked": {"answer": 42}})));
    assert_eq!(ask(&mut host, 4, "early", Value::Null), Ok(json!("early")));
    assert_eq!(ask(&mut host, 5, "cancelled", Value::Null), Ok(json!(false)));
    assert_eq!(ask(&mut host, 6, methods::TASKS_CANCEL, json!({"key": "k"})), Ok(json!({})));
    assert_eq!(ask(&mut host, 7, "cancelled", Value::Null), Ok(json!(true)));
    out.clear_cancel("k");
    assert!(!out.is_cancelled("k"));
    assert_eq!(ask(&mut host, 8, "nope", Value::Null).unwrap_err().code, METHOD_NOT_FOUND);
    assert_eq!(ask(&mut host, 9, "boom", Value::Null).unwrap_err().code, INTERNAL_ERROR);
    assert_eq!(ask(&mut host, 10, methods::HELLO, serde_json::to_value(Hello::new(vec![ProtocolVersion::new(3, 0)], &[])).expect("hello")).unwrap_err().code, NO_COMMON_VERSION);
    drop(host);
    thread.join().expect("the loop ends");
}

// spec: EXT-281
#[test]
fn ext_281_the_threaded_loop_refuses_a_host_of_another_build_with_a_text_and_answers_at_once() {
    let (to_service, service_reads) = pipe();
    let (service_writes, from_service) = pipe();
    let out = Arc::new(Outbox::new(Box::new(service_writes)));
    let service = Arc::new(Threads);
    let (loop_out, loop_service) = (out.clone(), service.clone());
    let thread = std::thread::spawn(move || threaded::serve(service_reads, &loop_out, &loop_service, &Options::default()));
    let mut host = Endpoint::new(from_service, to_service);
    let mut other: Hello = serde_json::from_value(host_hello(&[])).expect("hello");
    other.build_id = Some("not-this-build".into());
    let answer = ask(&mut host, 1, methods::HELLO, serde_json::to_value(&other).expect("hello"));
    if cfg!(debug_assertions) {
        let e = answer.unwrap_err();
        assert_eq!(e.code, NO_COMMON_VERSION);
        assert!(e.message.contains("built from other sources than Shale") && e.message.contains("rebuild"), "{}", e.message);
        assert!(out.negotiated().is_none(), "a refused hello agrees on nothing");
    } else {
        assert!(answer.is_ok(), "a release build checks no id");
    }
    assert!(ask(&mut host, 2, methods::HELLO, host_hello(&[])).is_ok(), "an equal id passes (host_hello is built by Hello::new)");
    assert!(out.negotiated().is_some());
    drop(host);
    thread.join().expect("the loop ends");
}

/// The host's side of the threaded test: a request and its answer; a question of the service on the way is answered.
fn ask(host: &mut Endpoint<PipeReader, PipeWriter>, id: i64, method: &str, params: Value) -> Result<Value, shale_source_protocol::framing::RpcError> {
    host.send(&Message::request(id, method, params)).expect("send");
    loop {
        match host.recv().expect("recv").expect("the service is there") {
            Message::Response(r) if r.id == Id::Number(id) => return r.outcome,
            Message::Request(q) => host.send(&Message::ok(q.id, json!({"answer": 42}))).expect("send"),
            _ => {}
        }
    }
}

/// A service that records the order of `accept` and `cancel`.
#[derive(Default)]
struct Ordered(std::sync::Mutex<Vec<String>>);

impl Service for Ordered {
    fn hello(&self) -> Hello {
        hello(ID, VERSION, "", &V1_1, &[])
    }

    fn accept(&self, call: &Call) {
        self.0.lock().expect("lock").push(format!("accept {}", call.method));
    }

    fn handle(&self, _call: Call) -> Handled {
        Handled::Answer(Ok(json!({})))
    }

    fn cancel(&self, key: &str) {
        self.0.lock().expect("lock").push(format!("cancel {key}"));
    }
}

// spec: EXT-251
#[test]
fn ext_251_a_request_is_accepted_before_a_cancel_that_follows_it_on_the_wire() {
    let (to_service, service_reads) = pipe();
    let (service_writes, from_service) = pipe();
    let out = Arc::new(Outbox::new(Box::new(service_writes)));
    let service = Arc::new(Ordered::default());
    let (loop_out, loop_service) = (out.clone(), service.clone());
    let thread = std::thread::spawn(move || threaded::serve(service_reads, &loop_out, &loop_service, &Options::default()));
    let mut host = Endpoint::new(from_service, to_service);
    // the request and the cancel are sent back to back; both answers are read afterwards
    host.send(&Message::request(1, "work", json!({}))).expect("send");
    host.send(&Message::request(2, methods::TASKS_CANCEL, json!({"key": "k"}))).expect("send");
    let mut answered = 0;
    while answered < 2 {
        if let Message::Response(_) = host.recv().expect("recv").expect("the service is there") {
            answered += 1;
        }
    }
    assert_eq!(*service.0.lock().expect("lock"), ["accept work", "cancel k"]);
    drop(host);
    thread.join().expect("the loop ends");
}
