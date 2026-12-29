//! EXT-202 (#1530): a message of the add-on that is longer than one line is not lost without a word, in the plain loop and in the threaded one.

use crate::host::Host;
use crate::serve::{serve, Addon, Conn, Wire};
use crate::threaded::{self, Call, Handled, Options, Outbox, Service};
use serde_json::{json, Value};
use shale_source_protocol::framing::{message_line, FrameError, Id, LineError, Message, RpcError, INTERNAL_ERROR, MAX_LINE};
use shale_source_protocol::transport::{pipe, Endpoint, PipeReader, PipeWriter};
use shale_source_protocol::Hello;
use std::collections::VecDeque;
use std::sync::Arc;

fn huge() -> Value {
    json!({"pad": "x".repeat(MAX_LINE)})
}

/// The size of the answer `Message::ok(id, "<k letters>")` without the letters.
fn base_of_answer(id: i64) -> usize {
    serde_json::to_vec(&Message::ok(Id::Number(id), json!("")).to_value()).unwrap().len()
}

fn words(e: &RpcError) -> &str {
    &e.message
}

// ---------------------------------------------------------------- the plain loop

/// A wire that reads what it was given and keeps what the loop sent. It refuses a line that is too long as a real wire does; `broken` makes every send an I/O error.
struct Scripted {
    inbox: VecDeque<Message>,
    sent: Vec<Message>,
    broken: bool,
}

impl Scripted {
    fn new(inbox: Vec<Message>) -> Scripted {
        Scripted { inbox: inbox.into(), sent: Vec::new(), broken: false }
    }
}

impl Wire for Scripted {
    fn send(&mut self, message: &Message) -> Result<(), FrameError> {
        match message_line(message) {
            Err(LineError::TooLong { .. }) => Err(FrameError::TooLong),
            Err(LineError::Invalid(e)) => Err(FrameError::InvalidJson(e)),
            Ok(_) if self.broken => Err(FrameError::Io("the host is gone".into())),
            Ok(_) => {
                self.sent.push(message.clone());
                Ok(())
            }
        }
    }

    fn recv(&mut self) -> Result<Option<Message>, FrameError> {
        Ok(self.inbox.pop_front())
    }
}

#[derive(Default)]
struct Long {
    /// What `cancelled()` said after a notification, when a handler asked.
    cancelled_after_notify: Option<bool>,
}

impl Addon for Long {
    fn hello(&self) -> Hello {
        crate::hello::hello("long", "1", "", &crate::hello::V1_1, &[])
    }

    fn handle(&mut self, conn: &mut Conn<'_>, method: &str, p: Value) -> Option<Result<Value, RpcError>> {
        Some(match method {
            "echo" => Ok(p),
            "big" => Ok(huge()),
            "big-error" => Err(RpcError::new(INTERNAL_ERROR, "e".repeat(MAX_LINE))),
            "letters" => Ok(json!("x".repeat(p["k"].as_u64().unwrap_or(0) as usize))),
            "ask" => {
                let mut host = conn.session(None);
                let first = host.call("huge", huge());
                let second = host.call("small", json!({}));
                Ok(json!({"first": first.err().map(|e| e.message), "second": second.ok()}))
            }
            "notify" => {
                let mut host = conn.session(None);
                host.notify("progress", huge());
                self.cancelled_after_notify = Some(host.cancelled());
                Ok(json!({"cancelled": self.cancelled_after_notify}))
            }
            "notify-small" => {
                let mut host = conn.session(None);
                host.notify("progress", json!({}));
                self.cancelled_after_notify = Some(host.cancelled());
                Ok(json!({}))
            }
            _ => return None,
        })
    }
}

fn request(id: i64, method: &str, params: Value) -> Message {
    Message::request(id, method, params)
}

fn response(sent: &Message) -> (&Id, &Result<Value, RpcError>) {
    match sent {
        Message::Response(r) => (&r.id, &r.outcome),
        other => panic!("an answer was expected: {other:?}"),
    }
}

// spec: EXT-202
#[test]
fn ext_202_an_answer_that_is_too_long_becomes_an_error_answer_with_the_same_id_and_the_loop_goes_on() {
    let mut wire = Scripted::new(vec![request(1, "big", json!({})), request(2, "big-error", json!({})), request(3, "echo", json!({"a": 1}))]);
    // the break: take `long::send_answer` out of the loop in `serve.rs` (send the reply as it was): the first answer ends the loop with `TooLong` and nothing else is answered
    assert_eq!(serve(&mut wire, &mut Long::default()), Ok(()));
    assert_eq!(wire.sent.len(), 3, "{:?}", wire.sent.len());
    for (n, id) in [(0, 1), (1, 2)] {
        let (got, outcome) = response(&wire.sent[n]);
        let e = outcome.as_ref().unwrap_err();
        assert_eq!((got, e.code), (&Id::Number(id), INTERNAL_ERROR));
        assert!(words(e).contains("answer was not sent") && words(e).contains(&MAX_LINE.to_string()) && words(e).contains("what the add-on did before is done"), "{}", e.message);
        assert!(!words(e).contains("xxxx") && !words(e).contains("eeee") && e.data.as_ref().is_some_and(|d| d["bytes"].as_u64() > Some(MAX_LINE as u64)), "{e:?}");
    }
    assert_eq!(response(&wire.sent[2]), (&Id::Number(3), &Ok(json!({"a": 1}))), "the next request is answered");
}

// spec: EXT-202
#[test]
fn ext_202_an_answer_of_exactly_the_limit_goes_through_and_one_byte_more_does_not() {
    let k = MAX_LINE - base_of_answer(1);
    let mut wire = Scripted::new(vec![request(1, "letters", json!({"k": k})), request(2, "letters", json!({"k": k + 1}))]);
    serve(&mut wire, &mut Long::default()).unwrap();
    // the break: refuse in `framing::message_line` with `>=` and the first answer is the error answer
    assert!(response(&wire.sent[0]).1.is_ok());
    assert!(response(&wire.sent[1]).1.is_err());
}

// spec: EXT-202
#[test]
fn ext_202_a_request_that_is_too_long_fails_the_call_with_its_reason_and_the_run_goes_on() {
    let mut wire = Scripted::new(vec![request(10, "ask", json!({})), Message::ok(Id::Number(2), json!("fine"))]);
    serve(&mut wire, &mut Long::default()).unwrap();
    // the huge request was never sent; the next one has the next number
    assert_eq!(wire.sent.len(), 2, "{:?}", wire.sent);
    assert!(matches!(&wire.sent[0], Message::Request(r) if r.method == "small" && r.id == Id::Number(2)));
    let (id, outcome) = response(&wire.sent[1]);
    let answer = outcome.as_ref().unwrap();
    // the break: send the request as it was in `Session::call` (take the `FrameError::TooLong` arm out): the call fails as an I/O error with "a line is longer than"
    let first = answer["first"].as_str().unwrap();
    assert!(first.contains("the request huge was not sent") && first.contains(&MAX_LINE.to_string()) && !first.contains("xxxx"), "{first}");
    assert_eq!((id, &answer["second"]), (&Id::Number(10), &json!("fine")));
}

// spec: EXT-202
#[test]
fn ext_202_a_notification_that_is_too_long_is_dropped_and_does_not_cancel_the_run_but_an_io_error_does() {
    let mut wire = Scripted::new(vec![request(1, "notify", json!({}))]);
    let mut addon = Long::default();
    serve(&mut wire, &mut addon).unwrap();
    // the break: set `closed = true` for every error of the send in `Session::notify` again and the run is cancelled by one long progress line
    assert_eq!(addon.cancelled_after_notify, Some(false));
    assert_eq!(wire.sent.len(), 1, "no notification went");
    let mut broken = Scripted::new(vec![request(1, "notify-small", json!({}))]);
    broken.broken = true;
    let mut addon = Long::default();
    assert!(matches!(serve(&mut broken, &mut addon), Err(FrameError::Io(_))), "the answer cannot be sent either");
    // the break: let `Session::notify` ignore `Err(_)` and the run does not stop when the host is gone
    assert_eq!(addon.cancelled_after_notify, Some(true));
}

// ---------------------------------------------------------------- the threaded loop

struct Threads;

impl Service for Threads {
    fn hello(&self) -> Hello {
        crate::hello::hello("long", "1", "", &crate::hello::V1_1, &[])
    }

    fn handle(&self, call: Call) -> Handled {
        match call.method.as_str() {
            "echo" => Handled::Answer(Ok(call.params)),
            "big" => Handled::Answer(Ok(huge())),
            "big-error" => Handled::Answer(Err(RpcError::new(INTERNAL_ERROR, "e".repeat(MAX_LINE)))),
            "letters" => Handled::Answer(Ok(json!("x".repeat(call.params["k"].as_u64().unwrap_or(0) as usize)))),
            "early-big" => {
                call.out.reply(call.id.clone(), Ok(huge()));
                Handled::Replied
            }
            "ask-big" => Handled::Answer(call.out.request("huge", huge()).map(|v| json!({"got": v})).or_else(|e| Ok(json!({"error": e.message, "pending": call.out.pending_count()})))),
            "ask-small" => Handled::Answer(call.out.request("small", json!({}))),
            "notify-big" => {
                call.out.notify("progress", huge());
                Handled::Answer(Ok(json!("done")))
            }
            _ => Handled::Unknown,
        }
    }
}

struct Rig {
    host: Endpoint<PipeReader, PipeWriter>,
    thread: std::thread::JoinHandle<()>,
}

fn start() -> Rig {
    let (to_service, service_reads) = pipe();
    let (service_writes, from_service) = pipe();
    let out = Arc::new(Outbox::new(Box::new(service_writes)));
    let service = Arc::new(Threads);
    let thread = std::thread::spawn(move || threaded::serve(service_reads, &out, &service, &Options::default()));
    Rig { host: Endpoint::new(from_service, to_service), thread }
}

impl Rig {
    /// A request and its answer; a request of the service on the way is answered with `"small"` unless it is `huge` (which must never arrive).
    fn ask(&mut self, id: i64, method: &str, params: Value) -> Result<Value, RpcError> {
        self.host.send(&Message::request(id, method, params)).expect("send");
        loop {
            match self.host.recv().expect("recv").expect("the service is there") {
                Message::Response(r) if r.id == Id::Number(id) => return r.outcome,
                Message::Request(q) => {
                    assert_ne!(q.method, "huge", "a request that is too long is never sent");
                    self.host.send(&Message::ok(q.id, json!("fine"))).expect("send");
                }
                _ => {}
            }
        }
    }

    fn end(self) {
        drop(self.host);
        self.thread.join().expect("the loop ends");
    }
}

// spec: EXT-202
#[test]
fn ext_202_the_threaded_loop_answers_an_answer_that_is_too_long_with_an_error_answer_and_the_next_request_works() {
    let mut rig = start();
    // the break: take `long::send_answer` out of `Outbox::reply` (send the message as it was): the answer is dropped and this waits for ever
    for (id, method) in [(1, "big"), (2, "big-error"), (3, "early-big")] {
        let e = rig.ask(id, method, json!({})).unwrap_err();
        assert!(e.message.contains("answer was not sent") && e.message.contains(&MAX_LINE.to_string()) && e.data.is_some(), "{method}: {}", e.message);
    }
    assert_eq!(rig.ask(4, "echo", json!({"a": 1})), Ok(json!({"a": 1})));
    let k = MAX_LINE - base_of_answer(5);
    assert!(rig.ask(5, "letters", json!({"k": k})).is_ok(), "exactly the limit goes through");
    assert!(rig.ask(6, "letters", json!({"k": k + 1})).is_err());
    rig.end();
}

// spec: EXT-202
#[test]
fn ext_202_a_request_of_the_service_that_is_too_long_fails_its_callback_and_leaves_nothing_pending() {
    let mut rig = start();
    // the break: leave the `pending.remove` out of `Outbox::request_with` and `pending` is 1 here (and a callback is never called: `request` would wait for ever)
    let answer = rig.ask(1, "ask-big", json!({})).unwrap();
    assert!(answer["error"].as_str().is_some_and(|m| m.contains("the request huge was not sent") && m.contains(&MAX_LINE.to_string())), "{answer}");
    assert_eq!(answer["pending"], json!(0));
    assert_eq!(rig.ask(2, "ask-small", json!({})), Ok(json!("fine")), "the next request of the service works");
    rig.end();
}

// spec: EXT-202
#[test]
fn ext_202_a_notification_of_the_service_that_is_too_long_is_dropped_and_the_service_goes_on() {
    let mut rig = start();
    // the break: make `Outbox::notify` unwrap the result of `send` (a panic in the handler's thread) and the answer never comes
    assert_eq!(rig.ask(1, "notify-big", json!({})), Ok(json!("done")));
    assert_eq!(rig.ask(2, "echo", json!({})), Ok(json!({})));
    rig.end();
}
