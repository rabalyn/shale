//! A message of the host that is longer than one line fails alone and says why (EXT-201, #1523): the link, the ping and the other requests go on.

use super::host::{answer_line, Config, Host, Status};
use super::launch::InProcessLauncher;
use super::services::{Dispatch, ServiceHandler};
use super::supervise::Timing;
use serde_json::{json, Value};
use shale_source_protocol::framing::{message_line, FrameError, Id, Message, Response, RpcError, ANSWER_MISSING, INTERNAL_ERROR, MAX_LINE, MESSAGE_TOO_LONG};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{methods, ExtensionInfo, Hello, ProtocolVersion};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn timing(idle: Duration) -> Timing {
    // (no ping in the way of an id: the first request after the hello is number 2)
    Timing {
        heartbeat: Duration::from_secs(600),
        heartbeat_timeout: Duration::from_secs(600),
        handshake_timeout: Duration::from_secs(30),
        backoff_base: Duration::from_millis(20),
        backoff_max: Duration::from_millis(200),
        crash_window: Duration::from_secs(600),
        max_restarts: 3,
        idle_timeout: idle,
        stop_grace: Duration::from_secs(5),
    }
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A helper that answers the hello, `ping` and `invoke` ("done"); with `asks` it asks the host for `oauth/start` (id 5) before it answers `invoke` and keeps what the host answered.
#[derive(Clone, Default)]
struct Source {
    runs: Arc<AtomicUsize>,
    asks: bool,
    /// It answers `invoke` with an error of this code.
    fails_with: Option<i64>,
    heard: Arc<Mutex<Vec<Response>>>,
}

impl Source {
    fn run(&self, mut end: PipeEndpoint) {
        self.runs.fetch_add(1, SeqCst);
        loop {
            let r = match end.recv() {
                Ok(Some(Message::Request(r))) => r,
                Ok(None) | Err(FrameError::Io(_)) => return,
                _ => continue,
            };
            let reply = match r.method.as_str() {
                methods::HELLO => {
                    let mut hello = Hello::new(vec![ProtocolVersion::CURRENT], &[]);
                    hello.extension = Some(ExtensionInfo { id: "mail".into(), version: "1".into(), manifest_hash: String::new() });
                    Message::ok(r.id, hello)
                }
                methods::INVOKE => {
                    if self.asks {
                        let _ = end.send(&Message::request(5, methods::OAUTH_START, json!({})));
                        loop {
                            match end.recv() {
                                Ok(Some(Message::Response(answer))) => {
                                    self.heard.lock().unwrap().push(answer);
                                    break;
                                }
                                Ok(None) | Err(FrameError::Io(_)) => return,
                                _ => {}
                            }
                        }
                    }
                    match self.fails_with {
                        Some(code) => Message::err(r.id, RpcError::new(code, "an error of the add-on")),
                        None => Message::ok(r.id, json!("done")),
                    }
                }
                _ => Message::ok(r.id, json!({})),
            };
            if end.send(&reply).is_err() {
                return;
            }
        }
    }

    fn host(&self, idle: Duration, services: Option<Arc<dyn ServiceHandler>>) -> Host {
        let mut config = Config::new("mail", Arc::new(|| {}));
        config.timing = timing(idle);
        config.services = services;
        let source = self.clone();
        Host::new(config, Box::new(InProcessLauncher::new(move |end| source.run(end)))).unwrap()
    }
}

fn answer(host: &Host, params: Value) -> Result<Value, shale_source_protocol::framing::RpcError> {
    host.request(methods::INVOKE, params).wait(Duration::from_secs(60)).expect("an answer in time")
}

fn too_big() -> Value {
    json!({"pad": "x".repeat(MAX_LINE)})
}

// spec: EXT-201
#[test]
fn ext_201_a_request_over_the_limit_fails_alone_with_its_reason_also_one_queued_in_the_handshake_and_the_link_goes_on() {
    let source = Source::default();
    let host = source.host(Duration::from_secs(600), None);
    // the first two are queued while the helper starts: the big one fails, the small one is answered
    let (big, small) = (host.request(methods::INVOKE, too_big()), host.request(methods::INVOKE, json!({})));
    let refused = big.wait(Duration::from_secs(60)).expect("an answer in time").unwrap_err();
    // the break: take the `Err(LineError::TooLong { bytes }) => Err(Unsent::TooLong(bytes))` arm out of `send_request` (make it `Err(Unsent::Closed)`) and the reason is "the add-on stopped"
    assert!(refused.message.contains("invoke") && refused.message.contains(&MAX_LINE.to_string()) && refused.message.contains("bytes"), "{}", refused.message);
    assert!(!refused.message.contains("xxxx"), "no content in the reason: {}", refused.message);
    assert_eq!(small.wait(Duration::from_secs(60)).expect("an answer in time"), Ok(json!("done")));
    // on the running link too, and a request after it is answered
    assert!(answer(&host, too_big()).unwrap_err().message.contains("invoke"));
    assert_eq!(answer(&host, json!({})), Ok(json!("done")));
    // the break: send the message to the writer thread as before and the writer ends on the first one: the link closes, the helper is started again (`starts` 2)
    assert_eq!((host.starts(), source.runs.load(SeqCst), host.status()), (1, 1, Status::Running), "the helper was started once and the link stayed");
}

// spec: EXT-201
#[test]
fn ext_201_a_request_that_could_not_go_out_leaves_nothing_in_pending_so_the_helper_is_idle_again() {
    let source = Source::default();
    let host = source.host(Duration::from_millis(300), None);
    assert!(answer(&host, too_big()).is_err());
    // the break: `self.pending.insert(id, reply)` before the `match sent` of `send_request`: the request stays pending, the host is busy and is never stopped for being idle
    wait_for("the idle stop", || host.status() == Status::Stopped);
}

// spec: EXT-201
#[test]
fn ext_201_a_message_of_exactly_the_limit_goes_through_and_one_byte_more_does_not() {
    let source = Source::default();
    let host = source.host(Duration::from_secs(600), None);
    // the hello is number 1, so the first request is number 2 and the next 3
    let base = |id: i64| serde_json::to_vec(&Message::request(id, methods::INVOKE, json!({"pad": ""})).to_value()).unwrap().len();
    // the break: make `message_line` refuse with `>=` and this request fails
    assert_eq!(answer(&host, json!({"pad": "x".repeat(MAX_LINE - base(2))})), Ok(json!("done")));
    assert!(answer(&host, json!({"pad": "x".repeat(MAX_LINE - base(3) + 1)})).is_err());
}

// spec: EXT-201
#[test]
fn ext_201_an_answer_of_the_host_that_is_too_long_becomes_an_error_answer_with_the_same_id() {
    let source = Source { asks: true, ..Source::default() };
    let services: Arc<dyn ServiceHandler> = Arc::new(Dispatch::new().route(methods::OAUTH_START, |_| Ok(json!({"big": "y".repeat(MAX_LINE)}))));
    let host = source.host(Duration::from_secs(600), Some(services));
    assert_eq!(answer(&host, json!({})), Ok(json!("done")), "the helper was not left waiting, so it answered");
    let heard = source.heard.lock().unwrap().clone();
    // the break: take the `Message::Response(r) => ...` arm out of `answer_line` (return None) and the helper never gets an answer to its request 5
    assert_eq!(heard.len(), 1);
    assert_eq!(heard[0].id, Id::Number(5));
    let e = heard[0].outcome.as_ref().unwrap_err();
    assert!(e.message.contains(&MAX_LINE.to_string()) && !e.message.contains("yyyy"), "{}", e.message);
    // the break: use `MESSAGE_TOO_LONG` in `too_long_answer` again and this code is the host's own one that goes over the wire
    assert_eq!(e.code, INTERNAL_ERROR, "the code of a request the host did not send never goes over the wire");
    assert_eq!(answer(&host, json!({})), Ok(json!("done")), "and the next request on the link works");
    assert_eq!((host.starts(), host.status()), (1, Status::Running));
}

// spec: EXT-201
#[test]
fn ext_201_the_line_of_a_message_of_the_services_is_its_own_or_an_error_answer_or_none() {
    let long = json!("z".repeat(MAX_LINE));
    let small = Message::ok(Id::Number(3), json!({"a": 1}));
    assert_eq!(answer_line(&small), message_line(&small).ok(), "an ordinary answer is its own line");
    // the break: return `None` for a response in `answer_line` and the helper that waits for id 4 is never answered
    let line = answer_line(&Message::ok(Id::Number(4), long.clone())).expect("an error answer");
    let text = String::from_utf8(line).unwrap();
    assert!(text.ends_with('\n') && text.contains("\"id\":4") && text.contains("\"error\"") && !text.contains("zzzz"), "{text}");
    assert_eq!(answer_line(&Message::notification("progress", long)), None, "a notification has nobody waiting");
}

// spec: EXT-201
#[test]
fn ext_201_an_add_on_that_sends_the_hosts_own_code_is_not_believed_it_is_an_ordinary_error() {
    let source = Source { fails_with: Some(MESSAGE_TOO_LONG), ..Source::default() };
    let host = source.host(Duration::from_secs(600), None);
    let e = answer(&host, json!({})).unwrap_err();
    // the break: take the `MESSAGE_TOO_LONG` test out of the `Checked::Response` arm of `on_message` and the code comes through as the host's own
    assert_eq!((e.code, e.message.as_str()), (INTERNAL_ERROR, "an error of the add-on"));
}

// spec: EXT-325, #1541
#[test]
fn ext_325_an_add_on_that_sends_the_code_of_a_missing_answer_is_not_believed_it_cannot_make_a_refusal_look_like_a_doubt() {
    let source = Source { fails_with: Some(ANSWER_MISSING), ..Source::default() };
    let host = source.host(Duration::from_secs(600), None);
    let e = answer(&host, json!({})).unwrap_err();
    // the break: take `|| e.code == ANSWER_MISSING` out of the `Checked::Response` arm of `on_message` and the add-on's refusal reads as "stopped before it answered"
    assert_eq!((e.code, e.message.as_str()), (INTERNAL_ERROR, "an error of the add-on"));
}
