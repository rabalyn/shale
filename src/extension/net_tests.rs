//! The host's answer to `net/connect` and `http/request` (EXT-062): a scripted source sends the request over the
//! in-process pipe, the host answers it through the connection service, and the script hands the answer back as the
//! result of `invoke`, so the tests see exactly what an extension would. No answer, in any test, holds a credential.

use super::check::StreamEvent;
use super::launch::{InProcessLauncher, Launcher};
use super::net::{NetAccount, NetService};
use crate::config::MailSecurity;
use crate::connect::stream::{Kind, Stream, StreamAccount, StreamLogin};
use crate::connect::stream_tests::smtp_account;
use crate::connect::{ConnectAccount, Credentials, Grant};
use crate::extension::host::{Config, Host};
use crate::http_curl::tests::{has_curl, mock_http};
use crate::mail::smtp_fake_tests::FakeSmtp;
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{methods, ExtensionInfo, Hello, NetAck, NetClose, NetData, ProtocolVersion};
use std::collections::HashSet;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A password that must never show up anywhere an extension can see.
const MARKER: &str = "pw-MARKER-4711";

/// What the source does on a stream it got: sends each line of `talk` as `net/data`, reads the answer to it (until a line
/// break ends it, acknowledging what it took), and at the end closes the stream. The answers are the transcript.
fn talk(end: &mut PipeEndpoint, stream: u64, lines: &[String]) -> Vec<String> {
    let mut transcript = Vec::new();
    for line in lines {
        let data = NetData { stream, data_base64: crate::encoding::base64_encode(line.as_bytes()) };
        let _ = end.send(&Message::notification(methods::NET_DATA, data));
        let mut got = String::new();
        while !got.ends_with("\r\n") {
            match end.recv() {
                Ok(Some(Message::Notification(n))) if n.method == methods::NET_DATA => {
                    let d: NetData = serde_json::from_value(n.params).unwrap();
                    let bytes = crate::encoding::base64_decode(d.data_base64.as_bytes());
                    got.push_str(&String::from_utf8_lossy(&bytes));
                    let _ = end.send(&Message::notification(methods::NET_ACK, NetAck { stream, bytes: bytes.len() as u64 }));
                }
                Ok(Some(Message::Request(p))) if p.method == methods::PING => {
                    let _ = end.send(&Message::ok(p.id, json!({})));
                }
                Ok(None) | Err(FrameError::Io(_)) => return transcript,
                _ => {}
            }
        }
        transcript.push(got);
    }
    let _ = end.send(&Message::notification(methods::NET_CLOSE, NetClose { stream }));
    transcript
}

/// A source that, on `invoke`, sends the service request `{"method", "params"}` it is given and answers the invoke
/// with `{"ok": result}` or `{"error": {"code", "message"}}`.
fn source(id: &'static str) -> Box<dyn Launcher> {
    Box::new(InProcessLauncher::new(move |mut end: PipeEndpoint| {
        let pong = |end: &mut PipeEndpoint, r: Request| {
            let _ = end.send(&Message::ok(r.id, json!({})));
        };
        loop {
            let r = match end.recv() {
                Ok(Some(Message::Request(r))) => r,
                Ok(None) | Err(FrameError::Io(_)) => return,
                _ => continue,
            };
            let reply = match r.method.as_str() {
                methods::HELLO => {
                    let mut hello = Hello::new(vec![ProtocolVersion::new(1, 0)], &[]);
                    hello.extension = Some(ExtensionInfo { id: id.into(), version: "1".into(), manifest_hash: String::new() });
                    Message::ok(r.id, hello)
                }
                methods::PING => {
                    pong(&mut end, r);
                    continue;
                }
                methods::INVOKE => {
                    let method = r.params["method"].as_str().unwrap_or("").to_string();
                    let _ = end.send(&Message::request(900, &method, r.params["params"].clone()));
                    let outcome = loop {
                        match end.recv() {
                            Ok(Some(Message::Response(x))) if x.id == Id::Number(900) => break x.outcome,
                            Ok(Some(Message::Request(p))) if p.method == methods::PING => pong(&mut end, p),
                            Ok(None) | Err(FrameError::Io(_)) => return,
                            _ => {}
                        }
                    };
                    let lines: Vec<String> = r.params["talk"].as_array().map(|a| a.iter().filter_map(|l| l.as_str().map(String::from)).collect()).unwrap_or_default();
                    let transcript = match (&outcome, v_stream(&outcome)) {
                        (Ok(_), Some(stream)) if !lines.is_empty() => talk(&mut end, stream, &lines),
                        _ => Vec::new(),
                    };
                    Message::ok(
                        r.id,
                        match outcome {
                            Ok(v) => json!({"ok": v, "transcript": transcript}),
                            Err(e) => json!({"error": {"code": e.code, "message": e.message}}),
                        },
                    )
                }
                other => Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
            };
            if end.send(&reply).is_err() {
                return;
            }
        }
    }))
}

fn v_stream(outcome: &Result<Value, RpcError>) -> Option<u64> {
    outcome.as_ref().ok().and_then(|v| v["stream"].as_u64())
}

fn host_with(net: Option<Arc<NetService>>) -> Host {
    let mut config = Config::new("net-test", Arc::new(|| {}));
    config.net = net;
    Host::new(config, source("net-test")).unwrap()
}

/// What the source got back for the service request `method` with `params`.
fn call(host: &Host, method: &str, params: Value) -> Value {
    call_and_talk(host, method, params, &[])
}

/// Like [`call`]; when the answer is a stream, the source then sends `talk` on it (see [`talk`]).
fn call_and_talk(host: &Host, method: &str, params: Value, talk: &[&str]) -> Value {
    host.request(methods::INVOKE, json!({"method": method, "params": params, "talk": talk})).wait(Duration::from_secs(60)).expect("an answer in time").expect("the invoke is answered")
}

fn error_of(answer: &Value) -> (i64, String) {
    let e = &answer["error"];
    assert!(e.is_object(), "an error value was expected: {answer}");
    (e["code"].as_i64().unwrap(), e["message"].as_str().unwrap().to_string())
}

fn http_account(base: &str, credentials: Credentials) -> NetAccount {
    NetAccount { connect: ConnectAccount { grant: Grant::new().own_url(base).unwrap(), credentials }, streams: None }
}

// spec: EXT-062, EXT-018, EXT-042
#[test]
fn ext_062_http_request_is_answered_with_the_credentials_added_by_the_host_and_none_in_the_answer() {
    if !has_curl() {
        return;
    }
    // not joined: the server may fail to write the whole of the big answer to a client that gave up on it
    let (base, _server) = mock_http(2, |m, path, headers, body| {
        assert!(headers.to_ascii_lowercase().contains("authorization: token token=tok-secret"), "{headers}");
        assert!(headers.contains("Depth: 1"), "{headers}");
        if path == "/big" {
            return (200, "x".repeat(600_000));
        }
        assert!(m == "PROPFIND" && body == "<q/>", "{m} {body}");
        (207, "{\"a\":1}".into())
    });
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::token("tok-secret")));
    let host = host_with(Some(net));
    let request = |path: &str, method: &str| json!({"account": "work", "method": method, "url": format!("{base}{path}"), "headers": [{"name": "Depth", "value": "1"}], "body": "<q/>"});
    let answer = call(&host, methods::HTTP_REQUEST, request("/cal", "PROPFIND"));
    let ok = &answer["ok"];
    assert_eq!(ok["status"], 207, "{answer}");
    assert_eq!(crate::encoding::base64_decode(ok["body_base64"].as_str().unwrap().as_bytes()), b"{\"a\":1}");
    assert!(ok["headers"].as_array().unwrap().iter().any(|h| h["name"] == "Content-Type" && h["value"] == "application/xml"), "{answer}");
    assert!(!answer.to_string().contains("tok-secret"), "{answer}");
    // an answer that does not fit one line of the protocol is an error in words, not a cut-off body
    let (code, why) = error_of(&call(&host, methods::HTTP_REQUEST, request("/big", "PROPFIND")));
    assert!(code == INTERNAL_ERROR && why.contains("bigger than") && !why.contains("tok-secret"), "{code} {why}");
}

// spec: EXT-062, EXT-018, SEC-070
#[test]
fn ext_062_http_request_refuses_a_login_header_an_unknown_account_and_a_server_off_the_grant() {
    let closed = crate::http_curl::tests::closed_port();
    let base = format!("http://127.0.0.1:{}", closed.port);
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::token("tok-secret")));
    let host = host_with(Some(net));
    let get = |account: &str, url: &str, headers: Value| json!({"account": account, "method": "GET", "url": url, "headers": headers});
    // the extension may not set a login
    let (code, why) = error_of(&call(&host, methods::HTTP_REQUEST, get("work", &base, json!([{"name": "Authorization", "value": "Bearer stolen"}]))));
    assert!(code == INTERNAL_ERROR && why.contains("carries a login") && !why.contains("stolen"), "{code} {why}");
    // an account the host has no connection for, and one it never heard of in any shape
    let (code, _) = error_of(&call(&host, methods::HTTP_REQUEST, get("other", &base, json!([]))));
    assert_eq!(code, INVALID_PARAMS);
    let (code, _) = error_of(&call(&host, methods::HTTP_REQUEST, json!({"account": "work"})));
    assert_eq!(code, INVALID_PARAMS, "params that are not a request");
    let (code, _) = error_of(&call(&host, methods::HTTP_REQUEST, get("", &base, json!([]))));
    assert_eq!(code, INVALID_PARAMS, "an empty account id");
    // a server the grant does not name
    let (code, why) = error_of(&call(&host, methods::HTTP_REQUEST, get("work", "https://evil.example/", json!([]))));
    assert!(code == INTERNAL_ERROR && why.contains("may not connect"), "{code} {why}");
}

// spec: EXT-062
#[test]
fn ext_062_without_a_connection_service_the_two_methods_get_an_error_value() {
    let host = host_with(None);
    for method in [methods::HTTP_REQUEST, methods::NET_CONNECT] {
        let (code, why) = error_of(&call(&host, method, json!({})));
        assert_eq!(code, METHOD_NOT_FOUND, "{method}: {why}");
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

// spec: EXT-062, EXT-061, EXT-018, SEC-070
#[test]
fn ext_062_net_connect_answers_with_a_stream_whose_bytes_travel_in_the_protocol_and_no_credential() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    server.state().password = MARKER.into();
    let port = server.port;
    let net = Arc::new(NetService::new());
    net.add_account("mail", NetAccount { connect: ConnectAccount { grant: Grant::new(), credentials: Credentials::None }, streams: Some(smtp_account(MailSecurity::ImplicitTls, port, MARKER)) });
    let host = host_with(Some(net.clone()));
    let params = json!({"account": "mail", "kind": "smtp", "host": "localhost", "port": port});
    // the source gets the handle, then speaks on the stream: the sign-in is done, so a mail can start
    let answer = call_and_talk(&host, methods::NET_CONNECT, params, &["MAIL FROM:<ada@example.com>\r\n", "QUIT\r\n"]);
    assert!(!answer.to_string().contains(MARKER), "{answer}");
    assert_eq!(answer["ok"], json!({"stream": 1}), "the answer is the handle and nothing else");
    let transcript: Vec<&str> = answer["transcript"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
    assert!(transcript.len() == 2 && transcript[0].starts_with("250") && transcript[1].starts_with("221"), "{transcript:?}");
    wait_until("the stream to end", || net.open_streams() == 0);
    let auths = server.state().auths.clone();
    assert!(auths.len() == 1 && auths[0].1, "{auths:?}");
    assert!(!server.commands().iter().any(|c| c.contains(MARKER)));
}

// spec: EXT-062, EXT-018
#[test]
fn ext_062_net_connect_refuses_an_unknown_kind_account_or_server_and_an_account_without_streams() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    let port = server.port;
    let net = Arc::new(NetService::new());
    net.add_account("mail", NetAccount { connect: ConnectAccount { grant: Grant::new(), credentials: Credentials::None }, streams: Some(smtp_account(MailSecurity::ImplicitTls, port, MARKER)) });
    net.add_account("plain", http_account("http://127.0.0.1:1", Credentials::None));
    let host = host_with(Some(net));
    let connect = |account: &str, kind: &str, host_name: &str, port: u16| json!({"account": account, "kind": kind, "host": host_name, "port": port});
    let (code, why) = error_of(&call(&host, methods::NET_CONNECT, connect("mail", "pop3", "localhost", port)));
    assert!(code == INVALID_PARAMS && why.contains("pop3"), "{code} {why}");
    let (code, _) = error_of(&call(&host, methods::NET_CONNECT, connect("nobody", "smtp", "localhost", port)));
    assert_eq!(code, INVALID_PARAMS);
    for bad_host in ["", "a\nb"] {
        let (code, _) = error_of(&call(&host, methods::NET_CONNECT, connect("mail", "smtp", bad_host, port)));
        assert_eq!(code, INVALID_PARAMS, "{bad_host:?}");
    }
    let (code, why) = error_of(&call(&host, methods::NET_CONNECT, connect("mail", "smtp", "evil.example", port)));
    assert!(code == INTERNAL_ERROR && why.contains("may not connect"), "{code} {why}");
    let (code, why) = error_of(&call(&host, methods::NET_CONNECT, connect("plain", "tls", "127.0.0.1", 1)));
    assert!(code == INTERNAL_ERROR && why.contains("no stream connections"), "{code} {why}");
    assert_eq!(server.state().connections, 0, "nothing was opened");
}

fn request_of(id: i64, method: &str, params: Value) -> Request {
    Request { id: Id::Number(id), method: method.to_string(), params }
}

// spec: EXT-062
#[test]
fn ext_062_an_extension_may_have_only_so_many_streams_open_at_once() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    let port = server.port;
    let net = Arc::new(NetService::new());
    net.add_account("mail", NetAccount { connect: ConnectAccount { grant: Grant::new(), credentials: Credentials::None }, streams: Some(smtp_account(MailSecurity::ImplicitTls, port, "secret1")) });
    let params = json!({"account": "mail", "kind": "smtp", "host": "localhost", "port": port});
    let (out, answers) = channel::<Message>();
    for n in 1..=16 {
        net.handle(&request_of(n, methods::NET_CONNECT, params.clone()), &out);
        let answer = answers.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(matches!(&answer, Message::Response(r) if r.outcome.is_ok()), "stream {n}: {answer:?}");
    }
    assert_eq!(net.open_streams(), 16);
    net.handle(&request_of(17, methods::NET_CONNECT, params), &out);
    let Message::Response(r) = answers.recv_timeout(Duration::from_secs(30)).unwrap() else { unreachable!() };
    assert!(r.outcome.unwrap_err().message.contains("too many streams"));
    assert_eq!(server.state().connections, 16, "the refused request opened nothing");
}

/// A sign-in that waits until the gate is released and then fails: it holds a request in flight.
struct Gate(Mutex<Receiver<()>>);

impl StreamLogin for Gate {
    fn offers(&self, _: Kind) -> bool {
        true
    }

    fn open(&self, _: Kind, _: &str, _: u16) -> Result<Stream, String> {
        let _ = self.0.lock().unwrap().recv();
        Err("released".into())
    }
}

// spec: EXT-062
#[test]
fn ext_062_only_so_many_requests_are_answered_at_once_and_the_rest_get_an_error_at_once() {
    let (release, gate) = channel::<()>();
    let net = Arc::new(NetService::new());
    let streams = StreamAccount { grant: Grant::new().own("localhost", &[9]), login: Arc::new(Gate(Mutex::new(gate))) };
    net.add_account("slow", NetAccount { connect: ConnectAccount { grant: Grant::new(), credentials: Credentials::None }, streams: Some(streams) });
    let (out, answers) = channel::<Message>();
    let params = json!({"account": "slow", "kind": "imap", "host": "localhost", "port": 9});
    for n in 1..=8 {
        net.spawn_answer(request_of(n, methods::NET_CONNECT, params.clone()), out.clone());
    }
    // the ninth finds eight in flight: refused without a thread
    net.spawn_answer(request_of(9, methods::NET_CONNECT, params.clone()), out.clone());
    let Message::Response(first) = answers.recv_timeout(Duration::from_secs(30)).unwrap() else { unreachable!() };
    assert_eq!(first.id, Id::Number(9));
    assert!(first.outcome.unwrap_err().message.contains("too many requests"));
    // the eight go on when the gate opens, and then there is room again
    drop(release);
    for _ in 0..8 {
        let Message::Response(r) = answers.recv_timeout(Duration::from_secs(30)).unwrap() else { unreachable!() };
        assert_eq!(r.outcome.unwrap_err().message, "released");
    }
    net.spawn_answer(request_of(10, methods::NET_CONNECT, params), out);
    let Message::Response(r) = answers.recv_timeout(Duration::from_secs(30)).unwrap() else { unreachable!() };
    assert_eq!(r.outcome.unwrap_err().message, "released");
}

/// Opens a stream to `server` through a service and returns it with the channel of what the host sends.
fn open_stream(server: &FakeSmtp) -> (Arc<NetService>, std::sync::mpsc::Receiver<Message>, std::sync::mpsc::Sender<Message>) {
    let net = Arc::new(NetService::new());
    let streams = smtp_account(MailSecurity::ImplicitTls, server.port, "secret1");
    net.add_account("mail", NetAccount { connect: ConnectAccount { grant: Grant::new(), credentials: Credentials::None }, streams: Some(streams) });
    let (out, answers) = channel::<Message>();
    let params = json!({"account": "mail", "kind": "smtp", "host": "localhost", "port": server.port});
    net.handle(&request_of(1, methods::NET_CONNECT, params), &out);
    (net, answers, out)
}

fn next_message(answers: &std::sync::mpsc::Receiver<Message>) -> Message {
    answers.recv_timeout(Duration::from_secs(30)).unwrap()
}

// spec: EXT-061, EXT-062
#[test]
fn ext_061_the_answer_to_net_connect_comes_before_the_first_byte_of_the_stream() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    let (net, answers, _out) = open_stream(&server);
    assert!(matches!(next_message(&answers), Message::Response(r) if r.outcome.is_ok()), "the answer is first");
    net.on_event(StreamEvent::Data { stream: 1, bytes: b"NOOP\r\n".to_vec() });
    // the server answers the bytes the extension sent; the host acknowledges what it wrote, then sends the answer
    let mut methods_seen = Vec::new();
    let mut text = String::new();
    while !text.contains("\r\n") {
        let Message::Notification(n) = next_message(&answers) else { panic!("a notification was expected") };
        if n.method == methods::NET_DATA {
            let d: NetData = serde_json::from_value(n.params.clone()).unwrap();
            text.push_str(&String::from_utf8_lossy(&crate::encoding::base64_decode(d.data_base64.as_bytes())));
        }
        methods_seen.push(n.method);
    }
    assert!(methods_seen.contains(&methods::NET_ACK.to_string()) && methods_seen.contains(&methods::NET_DATA.to_string()), "{methods_seen:?}");
    assert!(text.starts_with("502"), "the fake server does not know NOOP: {text}");
}

// spec: EXT-061, EXT-062, EXT-005
#[test]
fn ext_061_a_close_from_the_extension_ends_the_stream_and_the_host_says_close_back() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    let (net, answers, _out) = open_stream(&server);
    assert!(matches!(next_message(&answers), Message::Response(_)));
    assert_eq!(net.open_streams(), 1);
    net.on_event(StreamEvent::Close { stream: 1 });
    assert_eq!(net.open_streams(), 0);
    loop {
        if let Message::Notification(n) = next_message(&answers) {
            if n.method == methods::NET_CLOSE {
                assert_eq!(serde_json::from_value::<NetClose>(n.params).unwrap(), NetClose { stream: 1 });
                break;
            }
        }
    }
    // a message about a stream that is gone, or never was, is ignored
    net.on_event(StreamEvent::Data { stream: 1, bytes: b"x".to_vec() });
    net.on_event(StreamEvent::Ack { stream: 9, bytes: 1 });
    net.on_event(StreamEvent::Close { stream: 9 });
}

// spec: EXT-061, EXT-005
#[test]
fn ext_061_a_stream_message_is_checked_like_everything_an_extension_sends() {
    use super::check::{check, Checked};
    let none = HashSet::new();
    let ok = check(Message::notification(methods::NET_DATA, NetData { stream: 2, data_base64: "aGk=".into() }), &none).unwrap();
    assert_eq!(ok, Checked::Stream(StreamEvent::Data { stream: 2, bytes: b"hi".to_vec() }));
    assert_eq!(check(Message::notification(methods::NET_ACK, NetAck { stream: 2, bytes: 5 }), &none).unwrap(), Checked::Stream(StreamEvent::Ack { stream: 2, bytes: 5 }));
    assert_eq!(check(Message::notification(methods::NET_CLOSE, NetClose { stream: 2 }), &none).unwrap(), Checked::Stream(StreamEvent::Close { stream: 2 }));
    let too_long = "QUJD".repeat(shale_source_protocol::MAX_STREAM_CHUNK / 3 + 10);
    for bad in ["a", "!!!!", "aGk", too_long.as_str()] {
        assert!(check(Message::notification(methods::NET_DATA, NetData { stream: 2, data_base64: bad.chars().take(70_000).collect() }), &none).is_err(), "{bad:.20}");
    }
    assert!(check(Message::notification(methods::NET_DATA, json!({"stream": "x"})), &none).is_err());
    // the host sends these; an extension that sends a request with one of the names is not served
    assert!(check(Message::request(1, methods::NET_DATA, json!({})), &none).is_err());
}
