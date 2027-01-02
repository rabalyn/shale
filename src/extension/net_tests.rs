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
use crate::http_curl::tests::{has_curl, mock_http, mock_http_with};
use crate::mail::smtp_fake_tests::FakeSmtp;
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{methods, ExtensionInfo, Hello, HttpChunk, HttpResponse, NetAck, NetClose, NetData, ProtocolVersion};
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
    let _ = end.send(&Message::notification(methods::NET_CLOSE, NetClose { stream, reason: None }));
    transcript
}

/// A source that, on `invoke`, sends the service request `{"method", "params"}` it is given and answers the invoke
/// with `{"ok": result}` or `{"error": {"code", "message"}}`.
fn source(id: &'static str) -> Box<dyn Launcher> {
    source_with(id, &[])
}

/// Like [`source`], listing `features` in its `hello`.
fn source_with(id: &'static str, features: &'static [&'static str]) -> Box<dyn Launcher> {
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
                    // (`http-tail` is a feature of protocol 1.3)
                    let minor = if features.contains(&shale_source_protocol::feature::HTTP_TAIL) { 3 } else { 0 };
                    let mut hello = Hello::new(vec![ProtocolVersion::new(1, minor)], features);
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

/// A host that offers `http-read` to a source that lists it too (EXT-110).
fn host_reading(net: Arc<NetService>) -> Host {
    let mut config = Config::new("net-test", Arc::new(|| {}));
    config.net = Some(net);
    config.features = vec![shale_source_protocol::feature::HTTP_READ.to_string()];
    Host::new(config, source_with("net-test", &[shale_source_protocol::feature::HTTP_READ])).unwrap()
}

/// What the source got back for the service request `method` with `params`.
fn call(host: &Host, method: &str, params: Value) -> Value {
    call_and_talk(host, method, params, &[])
}

/// Like [`call`]; when the answer is a stream, the source then sends `talk` on it (see [`talk`]).
fn call_and_talk(host: &Host, method: &str, params: Value, talk: &[&str]) -> Value {
    host.request(methods::INVOKE, json!({"method": method, "params": params, "talk": talk})).wait(test_dir::HANG_GUARD).expect("an answer in time").expect("the invoke is answered")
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
// spec: EXT-062, EXT-018, SEC-070, ZAM-084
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

/// The headers of the answer `ok` of `http/request`, as (name, value) pairs.
fn answer_headers(ok: &Value) -> Vec<(String, String)> {
    ok["headers"].as_array().map(|a| a.iter().map(|h| (h["name"].as_str().unwrap().to_string(), h["value"].as_str().unwrap().to_string())).collect()).unwrap_or_default()
}

// spec: EXT-305
#[test]
fn ext_305_the_link_header_of_an_answer_reaches_the_add_on_and_other_x_headers_do_not() {
    if !has_curl() {
        return;
    }
    let (base, _server) = mock_http_with(1, |_, _, _, _| (200, "Link: <https://forge.example/r?page=2>; rel=\"next\"\r\nX-Internal: 1\r\n".into(), "[]".into()));
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::token("tok-secret")));
    let host = host_with(Some(net));
    let answer = call(&host, methods::HTTP_REQUEST, json!({"account": "work", "method": "GET", "url": format!("{base}/r")}));
    let headers = answer_headers(&answer["ok"]);
    assert!(headers.contains(&("Link".to_string(), "<https://forge.example/r?page=2>; rel=\"next\"".to_string())), "{answer}");
    assert!(!headers.iter().any(|(n, _)| n.eq_ignore_ascii_case("x-internal")), "an X header not named by the account stays out: {answer}");
}

// spec: FRG-113
#[test]
fn frg_113_the_rate_limit_counters_of_an_answer_reach_the_add_on_and_other_x_headers_do_not() {
    if !has_curl() {
        return;
    }
    let (base, _server) = mock_http_with(1, |_, _, _, _| (200, "X-RateLimit-Remaining: 4999\r\nX-Ratelimit-Reset: 1797270731\r\nX-Ratelimiter: 1\r\nX-Internal: 1\r\n".into(), "[]".into()));
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::token("tok-secret")));
    let host = host_with(Some(net));
    let answer = call(&host, methods::HTTP_REQUEST, json!({"account": "work", "method": "GET", "url": format!("{base}/r")}));
    let headers: Vec<(String, String)> = answer_headers(&answer["ok"]).into_iter().map(|(n, v)| (n.to_ascii_lowercase(), v)).collect();
    assert!(headers.contains(&("x-ratelimit-remaining".to_string(), "4999".to_string())) && headers.contains(&("x-ratelimit-reset".to_string(), "1797270731".to_string())), "{answer}");
    assert!(!headers.iter().any(|(n, _)| n == "x-internal" || n == "x-ratelimiter"), "no other X header: {answer}");
}

// spec: EXT-306, EXT-307
#[test]
fn ext_306_a_conditional_request_gets_a_typed_304_with_its_etag_and_no_body_and_no_error() {
    if !has_curl() {
        return;
    }
    let (base, _server) = mock_http_with(2, |_, path, headers, _| {
        let low = headers.to_ascii_lowercase();
        if path == "/same" {
            assert!(low.contains("if-none-match: \"v1\"") && low.contains("if-modified-since: wed, 21 oct 2015 07:28:00 gmt"), "{headers}");
            return (304, "ETag: \"v1\"\r\n".into(), String::new());
        }
        (200, "ETag: \"v2\"\r\n".into(), "[1]".into())
    });
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::token("tok-secret")));
    let host = host_with(Some(net));
    let conditional = json!([{"name": "If-None-Match", "value": "\"v1\""}, {"name": "If-Modified-Since", "value": "Wed, 21 Oct 2015 07:28:00 GMT"}]);
    let answer = call(&host, methods::HTTP_REQUEST, json!({"account": "work", "method": "GET", "url": format!("{base}/same"), "headers": conditional}));
    assert!(answer["error"].is_null(), "a 304 is an answer, not an error: {answer}");
    assert_eq!(answer["ok"]["status"], 304, "{answer}");
    assert_eq!(answer["ok"]["body_base64"].as_str().unwrap_or(""), "", "{answer}");
    assert!(answer_headers(&answer["ok"]).contains(&("ETag".to_string(), "\"v1\"".to_string())), "{answer}");
    // EXT-307: the ETag of a 200 reaches the add-on too, to send back next time
    let answer = call(&host, methods::HTTP_REQUEST, json!({"account": "work", "method": "GET", "url": format!("{base}/new")}));
    assert_eq!(answer["ok"]["status"], 200, "{answer}");
    assert!(answer_headers(&answer["ok"]).contains(&("ETag".to_string(), "\"v2\"".to_string())), "{answer}");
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
    let end = Instant::now() + test_dir::HANG_GUARD;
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

// spec: EXT-062, SEC-078
#[test]
fn sec_078_an_extension_may_have_only_8_streams_open_and_the_ninth_is_refused_with_the_reason() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    let port = server.port;
    let net = Arc::new(NetService::new());
    net.add_account("mail", NetAccount { connect: ConnectAccount { grant: Grant::new(), credentials: Credentials::None }, streams: Some(smtp_account(MailSecurity::ImplicitTls, port, "secret1")) });
    let params = json!({"account": "mail", "kind": "smtp", "host": "localhost", "port": port});
    let (out, answers) = channel::<Message>();
    for n in 1..=8 {
        net.handle(&request_of(n, methods::NET_CONNECT, params.clone()), &out);
        let answer = answers.recv_timeout(test_dir::HANG_GUARD).unwrap();
        assert!(matches!(&answer, Message::Response(r) if r.outcome.is_ok()), "stream {n}: {answer:?}");
    }
    assert_eq!(net.open_streams(), 8);
    net.handle(&request_of(9, methods::NET_CONNECT, params), &out);
    let Message::Response(r) = answers.recv_timeout(test_dir::HANG_GUARD).unwrap() else { unreachable!() };
    assert!(r.outcome.unwrap_err().message.contains("too many streams open (at most 8)"));
    assert_eq!(server.state().connections, 8, "the refused request opened nothing");
}

// spec: SEC-078
#[test]
fn sec_078_a_stream_past_the_byte_budget_is_closed_with_the_reason_and_no_new_stream_opens() {
    let server = FakeSmtp::start(MailSecurity::ImplicitTls);
    let (net, answers, out) = open_stream(&server);
    assert!(matches!(next_message(&answers), Message::Response(r) if r.outcome.is_ok()));
    net.set_byte_budget(3);
    net.on_event(StreamEvent::Data { stream: 1, bytes: b"NOOP\r\n".to_vec() });
    loop {
        if let Message::Notification(n) = next_message(&answers) {
            if n.method == methods::NET_CLOSE {
                let close: NetClose = serde_json::from_value(n.params).unwrap();
                assert!(close.reason.is_some_and(|why| why.contains("byte budget")));
                break;
            }
        }
    }
    wait_until("the stream to end", || net.open_streams() == 0);
    let params = json!({"account": "mail", "kind": "smtp", "host": "localhost", "port": server.port});
    net.handle(&request_of(2, methods::NET_CONNECT, params), &out);
    let Message::Response(r) = next_message(&answers) else { unreachable!() };
    assert!(r.outcome.unwrap_err().message.contains("byte budget"));
    assert_eq!(server.state().connections, 1, "the refused request opened nothing");
}

// spec: SEC-078
#[test]
fn sec_078_http_requests_count_against_the_byte_budget_and_are_refused_when_it_is_used_up() {
    if !has_curl() {
        return;
    }
    let (base, _server) = mock_http(2, |_, _, _, _| (200, "y".repeat(60)));
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::None));
    net.set_byte_budget(100);
    let (out, answers) = channel::<Message>();
    let get = json!({"account": "work", "method": "GET", "url": format!("{base}/x"), "headers": []});
    let mut errors = Vec::new();
    for n in 1..=3 {
        net.handle(&request_of(n, methods::HTTP_REQUEST, get.clone()), &out);
        let Message::Response(r) = next_message(&answers) else { unreachable!() };
        errors.push(r.outcome.err().map(|e| e.message));
    }
    assert!(errors[0].is_none(), "60 of 100 bytes");
    assert!(errors[1].as_deref().is_some_and(|m| m.contains("byte budget")), "{errors:?}: 120 passes the budget");
    assert!(errors[2].as_deref().is_some_and(|m| m.contains("byte budget")), "{errors:?}: nothing is left");
}

/// A sign-in that waits until the gate is released and then fails: it holds a request in flight.
struct Gate(Mutex<Receiver<()>>);

impl StreamLogin for Gate {
    fn offers(&self, _: Kind) -> bool {
        true
    }

    fn open(&self, _: Kind, _: &str, _: u16, _: &[std::net::IpAddr]) -> Result<Stream, String> {
        let _ = self.0.lock().unwrap().recv();
        Err("released".into())
    }
}

// spec: EXT-062
#[test]
fn ext_062_only_so_many_requests_are_answered_at_once_and_the_rest_get_an_error_at_once() {
    let (release, gate) = channel::<()>();
    let net = Arc::new(NetService::new());
    let streams = StreamAccount { grant: Grant::new().own("localhost", &[9]), login: Arc::new(Gate(Mutex::new(gate))), who: String::new() };
    net.add_account("slow", NetAccount { connect: ConnectAccount { grant: Grant::new(), credentials: Credentials::None }, streams: Some(streams) });
    let (out, answers) = channel::<Message>();
    let params = json!({"account": "slow", "kind": "imap", "host": "localhost", "port": 9});
    for n in 1..=8 {
        net.spawn_answer(request_of(n, methods::NET_CONNECT, params.clone()), out.clone());
    }
    // the ninth finds eight in flight: refused without a thread
    net.spawn_answer(request_of(9, methods::NET_CONNECT, params.clone()), out.clone());
    let Message::Response(first) = answers.recv_timeout(test_dir::HANG_GUARD).unwrap() else { unreachable!() };
    assert_eq!(first.id, Id::Number(9));
    assert!(first.outcome.unwrap_err().message.contains("too many requests"));
    // the eight go on when the gate opens, and then there is room again
    drop(release);
    for _ in 0..8 {
        let Message::Response(r) = answers.recv_timeout(test_dir::HANG_GUARD).unwrap() else { unreachable!() };
        assert_eq!(r.outcome.unwrap_err().message, "released");
    }
    net.spawn_answer(request_of(10, methods::NET_CONNECT, params), out);
    let Message::Response(r) = answers.recv_timeout(test_dir::HANG_GUARD).unwrap() else { unreachable!() };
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
    answers.recv_timeout(test_dir::HANG_GUARD).unwrap()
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
                assert_eq!(serde_json::from_value::<NetClose>(n.params).unwrap(), NetClose { stream: 1, reason: None });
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
    assert_eq!(check(Message::notification(methods::NET_CLOSE, NetClose { stream: 2, reason: None }), &none).unwrap(), Checked::Stream(StreamEvent::Close { stream: 2 }));
    let too_long = "QUJD".repeat(shale_source_protocol::MAX_STREAM_CHUNK / 3 + 10);
    for bad in ["a", "!!!!", "aGk", too_long.as_str()] {
        assert!(check(Message::notification(methods::NET_DATA, NetData { stream: 2, data_base64: bad.chars().take(70_000).collect() }), &none).is_err(), "{bad:.20}");
    }
    assert!(check(Message::notification(methods::NET_DATA, json!({"stream": "x"})), &none).is_err());
    // the host sends these; an extension that sends a request with one of the names is not served
    assert!(check(Message::request(1, methods::NET_DATA, json!({})), &none).is_err());
}

/// A body that is the same on every run and differs from place to place, so a chunk read from the wrong offset shows.
fn pattern(n: usize) -> String {
    (0..n).map(|i| (b'a' + ((i * 7 + i / 26) % 26) as u8) as char).collect()
}

/// A service with the account `work` at `base` and a spool of `limit` bytes below a new test folder.
fn reading_service(tag: &str, base: &str, limit: u64) -> (Arc<NetService>, Arc<crate::extension::services::spool::Spool>, test_dir::TestDir) {
    let dir = test_dir::TestDir::new(&format!("ext-netread-{tag}"));
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(base, Credentials::None));
    let spool = Arc::new(crate::extension::services::spool::Spool::with_limit(&dir.join("spool"), limit).unwrap());
    net.set_spool(Arc::clone(&spool), 1 << 20);
    (net, spool, dir)
}

fn get(base: &str, path: &str) -> Value {
    json!({"account": "work", "method": "GET", "url": format!("{base}{path}")})
}

fn large_of(answer: &Value) -> (u64, u64, String) {
    let l = &answer["ok"]["large"];
    (l["handle"].as_u64().unwrap(), l["size"].as_u64().unwrap(), l["sha256"].as_str().unwrap().to_string())
}

// spec: EXT-101
#[test]
fn ext_101_a_file_request_answered_with_an_error_leaves_no_blob_in_the_spool() {
    if !has_curl() {
        return;
    }
    let (base, _server) = mock_http(3, |_, path, _, _| match path {
        "/forbidden" => (403, "no".into()),
        "/broken" => (500, "no".into()),
        _ => (200, "file".into()),
    });
    let (net, spool, _dir) = reading_service("errorblob", &base, 1 << 30);
    let host = host_reading(Arc::clone(&net));
    let file = |path: &str| {
        let mut params = get(&base, path);
        params["to_blob"] = json!(true);
        call(&host, methods::HTTP_REQUEST, params)
    };
    for (path, status) in [("/forbidden", 403), ("/broken", 500)] {
        let answer = file(path);
        assert_eq!(answer["ok"]["status"], status, "{answer}");
        assert!(answer["ok"].get("blob").is_none(), "{answer}");
        assert_eq!(spool.size(), 0);
    }
    let answer = file("/file");
    assert_eq!(answer["ok"]["blob"]["size"], 4, "{answer}");
    assert_eq!(spool.size(), 4);
}

// spec: EXT-110
#[test]
fn ext_110_an_answer_over_one_line_is_read_in_chunks_of_at_most_512_kib_to_the_end_and_then_gone() {
    if !has_curl() {
        return;
    }
    let body = pattern(1_300_000);
    let served = body.clone();
    let (base, server) = mock_http(2, move |_, path, _, _| if path == "/big" { (200, served.clone()) } else { (200, "small".into()) });
    let (net, spool, _dir) = reading_service("paged", &base, 1 << 30);
    let host = host_reading(Arc::clone(&net));
    let answer = call(&host, methods::HTTP_REQUEST, get(&base, "/big"));
    let ok = &answer["ok"];
    assert_eq!(ok["status"], 200, "{answer}");
    assert!(ok.get("body_base64").is_none_or(|b| b.as_str() == Some("")) && ok.get("blob").is_none(), "no body in the message: {ok}");
    let (handle, size, sha) = large_of(&answer);
    assert_eq!((size, sha.as_str()), (1_300_000, crate::digest::sha256_hex(body.as_bytes()).as_str()));
    assert_eq!(net.large_kept(), 1);
    let mut got = Vec::new();
    let mut sizes = Vec::new();
    loop {
        let r = call(&host, methods::HTTP_READ, json!({"handle": handle, "offset": got.len()}));
        let chunk: HttpChunk = serde_json::from_value(r["ok"].clone()).unwrap_or_else(|e| panic!("{e}: {r}"));
        let bytes = crate::encoding::base64_decode(chunk.data_base64.as_bytes());
        assert!(bytes.len() <= 512 * 1024);
        sizes.push(bytes.len());
        got.extend(bytes);
        if chunk.eof {
            break;
        }
    }
    assert_eq!(sizes, [524_288, 524_288, 251_424]);
    assert_eq!(got, body.as_bytes());
    assert_eq!((net.large_kept(), spool.size()), (0, 0), "read to the end: the entry and its file are gone");
    let (code, _) = error_of(&call(&host, methods::HTTP_READ, json!({"handle": handle, "offset": 0})));
    assert_eq!(code, INVALID_PARAMS, "a finished handle is stale");
    // a small answer is unchanged: the body in the message, no handle
    let small = call(&host, methods::HTTP_REQUEST, get(&base, "/small"));
    assert!(small["ok"].get("large").is_none() && small["ok"]["body_base64"] == "c21hbGw=", "{small}");
    let answer: HttpResponse = serde_json::from_value(small["ok"].clone()).unwrap();
    assert!(answer.large.is_none());
    server.join().unwrap();
}

// spec: EXT-110, EXT-005
#[test]
fn ext_110_a_handle_of_another_add_on_an_unknown_one_a_bad_offset_and_bad_params_are_errors_and_a_retry_works() {
    if !has_curl() {
        return;
    }
    let body = pattern(700_000);
    let (base, _server) = mock_http(3, move |_, _, _, _| (200, body.clone()));
    let (net, spool, _dir) = reading_service("refuse", &base, 1 << 30);
    let (other, other_spool, _other_dir) = reading_service("other", &base, 1 << 30);
    let host = host_reading(Arc::clone(&net));
    let other_host = host_reading(Arc::clone(&other));
    let mine = large_of(&call(&host, methods::HTTP_REQUEST, get(&base, "/a"))).0;
    let theirs = large_of(&call(&other_host, methods::HTTP_REQUEST, get(&base, "/a"))).0;
    let theirs_too = large_of(&call(&other_host, methods::HTTP_REQUEST, get(&base, "/b"))).0;
    assert_eq!((mine, theirs, theirs_too), (1, 1, 2), "each add-on counts its own answers");
    // the other add-on's table is its own: its second handle is not in mine
    let read = |host: &Host, handle: u64, offset: u64| call(host, methods::HTTP_READ, json!({"handle": handle, "offset": offset}));
    for (what, handle, offset) in [("a handle of another add-on", theirs_too, 0), ("unknown handle", 999, 0), ("offset at the end", mine, 700_000), ("offset past the end", mine, 700_001)] {
        let (code, why) = error_of(&read(&host, handle, offset));
        assert_eq!(code, INVALID_PARAMS, "{what}: {why}");
    }
    for bad in [json!({}), json!({"handle": "../vault/a.md", "offset": 0}), json!({"handle": mine}), json!({"handle": mine, "offset": -1}), json!("x")] {
        let (code, _) = error_of(&call(&host, methods::HTTP_READ, bad.clone()));
        assert_eq!(code, INVALID_PARAMS, "{bad}");
    }
    // a failed read keeps the answer; the same chunk can be read again until the end was read
    let first = read(&host, mine, 0);
    assert_eq!(first, read(&host, mine, 0), "a retry gets the same chunk");
    assert_eq!(first["ok"]["eof"], false);
    assert_eq!(net.large_kept(), 1);
    // one add-on's end of link takes away only its own answers
    net.end_link();
    assert_eq!((net.large_kept(), spool.size()), (0, 0));
    assert_eq!((other.large_kept(), other_spool.size() > 0), (2, true), "the other add-on keeps its two answers");
    let (code, _) = error_of(&read(&host, mine, 0));
    assert_eq!(code, METHOD_NOT_FOUND, "the feature is off until the next hello");
    assert_eq!(read(&other_host, theirs, 0)["ok"]["eof"], false, "the other add-on still reads its own");
}

// spec: EXT-110, EXT-062
#[test]
fn ext_110_without_the_feature_a_big_answer_is_the_old_error_and_http_read_is_not_offered() {
    if !has_curl() {
        return;
    }
    let body = pattern(700_000);
    let (base, _server) = mock_http(1, move |_, _, _, _| (200, body.clone()));
    let (net, spool, _dir) = reading_service("nofeature", &base, 1 << 30);
    let host = host_with(Some(Arc::clone(&net)));
    let (code, why) = error_of(&call(&host, methods::HTTP_REQUEST, get(&base, "/big")));
    assert!(code == INTERNAL_ERROR && why.contains("bigger than"), "{code} {why}");
    let (code, _) = error_of(&call(&host, methods::HTTP_READ, json!({"handle": 1, "offset": 0})));
    assert_eq!(code, METHOD_NOT_FOUND);
    assert_eq!((net.large_kept(), spool.size()), (0, 0));
}

// spec: EXT-110, FRG-280
#[test]
fn ext_110_a_read_of_the_last_byte_alone_drops_the_answer_and_its_file() {
    // the break: in `net::NetService::read` take out `spool.remove(&blob)`
    if !has_curl() {
        return;
    }
    let body = pattern(700_000);
    let (base, server) = mock_http(1, move |_, _, _, _| (200, body.clone()));
    let (net, spool, _dir) = reading_service("last", &base, 1 << 30);
    let host = host_reading(Arc::clone(&net));
    let handle = large_of(&call(&host, methods::HTTP_REQUEST, get(&base, "/big"))).0;
    assert_eq!((net.large_kept(), spool.size()), (1, 700_000));
    let answer = call(&host, methods::HTTP_READ, json!({"handle": handle, "offset": 699_999}));
    assert_eq!(answer["ok"]["eof"], true, "{answer}");
    assert_eq!((net.large_kept(), spool.size()), (0, 0));
    server.join().unwrap();
}

// spec: EXT-110, EXT-101
#[test]
fn ext_110_a_big_answer_is_refused_when_the_spool_is_full_and_dropped_after_the_time_limit() {
    if !has_curl() {
        return;
    }
    let body = pattern(700_000);
    let (base, _server) = mock_http(2, move |_, _, _, _| (200, body.clone()));
    // the spool's limit is the add-on's: 700 000 bytes do not fit into 600 000
    let (net, spool, _dir) = reading_service("full", &base, 600_000);
    let host = host_reading(Arc::clone(&net));
    let (code, why) = error_of(&call(&host, methods::HTTP_REQUEST, get(&base, "/big")));
    assert!(code == INTERNAL_ERROR && why.contains("full"), "{code} {why}");
    assert_eq!((net.large_kept(), spool.size()), (0, 0));
    // an answer nobody finishes is dropped with its file once the time limit is over
    let (net, spool, _dir) = reading_service("expire", &base, 1 << 30);
    let host = host_reading(Arc::clone(&net));
    let handle = large_of(&call(&host, methods::HTTP_REQUEST, get(&base, "/big"))).0;
    assert_eq!((net.large_kept(), spool.size()), (1, 700_000));
    net.set_large_ttl(Duration::ZERO);
    let (code, _) = error_of(&call(&host, methods::HTTP_READ, json!({"handle": handle, "offset": 0})));
    assert_eq!(code, INVALID_PARAMS, "expired");
    assert_eq!((net.large_kept(), spool.size()), (0, 0), "and its file is gone");
}

// spec: EXT-110, EXT-005
#[test]
fn ext_110_http_read_is_a_request_an_extension_may_send_and_is_served_by_the_net_service() {
    use super::check::{check, Checked};
    let r = check(Message::request(1, methods::HTTP_READ, json!({"handle": 1, "offset": 0})), &HashSet::new()).unwrap();
    assert!(matches!(r, Checked::ServiceRequest(_)));
    assert!(NetService::handles(methods::HTTP_READ));
}

/// A host that offers `http-tail` (and `http-read`) to a source that lists them too (EXT-418).
fn host_tailing(net: Arc<NetService>) -> Host {
    use shale_source_protocol::feature::{HTTP_READ, HTTP_TAIL};
    let mut config = Config::new("net-test", Arc::new(|| {}));
    config.net = Some(net);
    config.features = vec![HTTP_READ.to_string(), HTTP_TAIL.to_string()];
    Host::new(config, source_with("net-test", &[HTTP_READ, HTTP_TAIL])).unwrap()
}

fn tail_of_path(base: &str, path: &str, tail: u32) -> Value {
    json!({"account": "work", "method": "GET", "url": format!("{base}{path}"), "tail_bytes": tail})
}

fn body_of(answer: &Value) -> Vec<u8> {
    crate::encoding::base64_decode(answer["ok"]["body_base64"].as_str().unwrap_or_default().as_bytes())
}

// spec: EXT-418
#[test]
fn ext_418_the_add_on_gets_the_end_of_the_body_and_nothing_of_it_is_kept() {
    if !has_curl() {
        return;
    }
    // (more than one protocol line, so that it would go into the spool with `http-read`)
    let body = pattern(700_000);
    let served = body.clone();
    let (base, server) = mock_http(2, move |_, path, _, _| if path == "/log" { (200, served.clone()) } else { (200, "short".into()) });
    let (net, spool, _dir) = reading_service("tail", &base, 1 << 30);
    let host = host_tailing(Arc::clone(&net));
    let answer = call(&host, methods::HTTP_REQUEST, tail_of_path(&base, "/log", 65536));
    assert_eq!((answer["ok"]["status"].as_u64(), answer["ok"]["tail_of"].as_u64()), (Some(200), Some(700_000)), "{}", answer["error"]);
    assert_eq!(body_of(&answer), &body.as_bytes()[700_000 - 65536..]);
    assert!(answer["ok"].get("large").is_none() && answer["ok"].get("blob").is_none());
    assert_eq!((net.large_kept(), spool.size()), (0, 0), "nothing of the log is in the spool");
    let short = call(&host, methods::HTTP_REQUEST, tail_of_path(&base, "/short", 100));
    assert_eq!((body_of(&short), short["ok"]["tail_of"].as_u64()), (b"short".to_vec(), Some(5)));
    server.join().unwrap();
}

// spec: EXT-418
#[test]
fn ext_418_the_read_of_the_end_needs_the_feature_and_a_plain_get() {
    let closed = crate::http_curl::tests::closed_port();
    let base = format!("http://127.0.0.1:{}", closed.port);
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::None));
    let (code, why) = error_of(&call(&host_with(Some(Arc::clone(&net))), methods::HTTP_REQUEST, tail_of_path(&base, "/log", 100)));
    assert!(code == INVALID_PARAMS && why.contains("http-tail"), "{code} {why}");
    let host = host_tailing(net);
    for (field, value) in [("method", json!("DELETE")), ("body", json!("x")), ("to_blob", json!(true)), ("tail_bytes", json!(65537)), ("tail_bytes", json!(0))] {
        let mut p = tail_of_path(&base, "/log", 100);
        p[field] = value;
        let (code, why) = error_of(&call(&host, methods::HTTP_REQUEST, p));
        assert_eq!(code, INVALID_PARAMS, "{field}: {why}");
    }
}

// spec: EXT-418, SEC-078
#[test]
fn ext_418_the_whole_body_counts_against_the_byte_budget_not_only_the_end() {
    if !has_curl() {
        return;
    }
    let (base, _server) = mock_http(1, |_, _, _, _| (200, "x".repeat(200_000)));
    let (net, _spool, _dir) = reading_service("budget", &base, 1 << 30);
    net.set_byte_budget(100_000);
    let host = host_tailing(Arc::clone(&net));
    let answer = call(&host, methods::HTTP_REQUEST, tail_of_path(&base, "/log", 100));
    assert!(answer["ok"].is_null(), "200 000 bytes were read, the budget is 100 000: {answer}");
}

// spec: EXT-418, SEC-066
#[test]
fn ext_418_a_redirect_to_another_server_carries_no_token_and_its_signed_address_is_in_no_message() {
    if !has_curl() {
        return;
    }
    const SIGNATURE: &str = "SIGNATURE-0815";
    let (storage, stored) = mock_http_with(1, |_, path, headers, _| {
        assert!(path.contains(SIGNATURE), "{path}");
        let headers = headers.to_ascii_lowercase();
        assert!(!headers.contains("authorization") && !headers.contains("tok-secret"), "{headers}");
        (200, String::new(), "the log".into())
    });
    // (another name of this computer: another server for the grant)
    let storage = storage.replace("127.0.0.1", "localhost");
    let location = format!("Location: {storage}/blob?sig={SIGNATURE}\r\n");
    let (base, _server) = mock_http_with(2, move |_, _, _, _| (302, location.clone(), String::new()));

    // the server is not granted: the person is asked, nothing is sent there
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::token("tok-secret")));
    let host = host_tailing(net);
    let (_, why) = error_of(&call(&host, methods::HTTP_REQUEST, tail_of_path(&base, "/job", 100)));
    assert!(why.contains("localhost") && why.contains("approve"), "{why}");
    assert!(!why.contains(SIGNATURE) && !why.contains("tok-secret"), "{why}");

    // granted: followed, without the login
    let port: u16 = storage.rsplit(':').next().unwrap().parse().unwrap();
    let net = Arc::new(NetService::new());
    let grant = Grant::new().own_url(&base).unwrap().extra("localhost", &[port]);
    net.add_account("work", NetAccount { connect: ConnectAccount { grant, credentials: Credentials::token("tok-secret") }, streams: None });
    let host = host_tailing(net);
    let answer = call(&host, methods::HTTP_REQUEST, tail_of_path(&base, "/job", 100));
    assert_eq!(body_of(&answer), b"the log", "{answer}");
    assert!(!answer.to_string().contains(SIGNATURE), "{answer}");
    stored.join().unwrap();
}

// spec: EXT-418
#[test]
fn ext_418_a_dropped_connection_is_not_asked_again() {
    if !has_curl() {
        return;
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    // takes one request and hangs up without a word
    let server = std::thread::spawn(move || {
        use std::io::BufRead;
        let (stream, _) = crate::test_net::accept(&listener).unwrap();
        let mut reader = std::io::BufReader::new(stream);
        let mut line = String::new();
        while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
            line.clear();
        }
        drop(reader);
        listener
    });
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::None));
    let host = host_tailing(net);
    let answer = call(&host, methods::HTTP_REQUEST, tail_of_path(&base, "/log", 100));
    assert!(answer["error"].is_object(), "{answer}");
    let listener = server.join().unwrap();
    listener.set_nonblocking(true).unwrap();
    assert!(listener.accept().is_err(), "a second connection was made");
}

// spec: EXT-442
#[test]
fn ext_442_the_broker_of_an_add_on_that_only_reads_refuses_writes_and_streams() {
    let closed = crate::http_curl::tests::closed_port();
    let base = format!("http://127.0.0.1:{}", closed.port);
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::None));
    let manifest = serde_json::from_value(json!({"id": "netbox", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "read_only": true})).unwrap();
    net.limit_to_reads(Some(&manifest));
    let host = host_with(Some(net));
    let answer = call(&host, methods::HTTP_REQUEST, json!({"account": "work", "method": "DELETE", "url": format!("{base}/a")}));
    assert!(error_of(&answer).1.contains("only reads"), "{answer}");
    let answer = call(&host, methods::NET_CONNECT, json!({"account": "work", "host": "127.0.0.1", "port": closed.port, "kind": "tls"}));
    assert!(error_of(&answer).1.contains("only reads"), "{answer}");
}

// spec: EXT-442
#[test]
fn ext_442_an_add_on_whose_manifest_is_unknown_is_held_to_get_and_head_and_gets_no_streams() {
    let closed = crate::http_curl::tests::closed_port();
    let base = format!("http://127.0.0.1:{}", closed.port);
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::None));
    net.limit_to_reads(None);
    let host = host_with(Some(net));
    for method in ["POST", "PUT", "DELETE"] {
        let answer = call(&host, methods::HTTP_REQUEST, json!({"account": "work", "method": method, "url": format!("{base}/a")}));
        assert!(error_of(&answer).1.contains("only reads"), "{method}: {answer}");
    }
    let answer = call(&host, methods::NET_CONNECT, json!({"account": "work", "host": "127.0.0.1", "port": closed.port, "kind": "tls"}));
    assert!(error_of(&answer).1.contains("only reads"), "{answer}");
}

// spec: EXT-594
#[test]
fn ext_594_the_broker_lets_a_write_out_only_while_the_permit_of_its_account_lives_and_once() {
    let closed = crate::http_curl::tests::closed_port();
    let base = format!("http://127.0.0.1:{}", closed.port);
    let net = Arc::new(NetService::new());
    net.add_account("work", http_account(&base, Credentials::None));
    net.add_account("home", http_account(&base, Credentials::None));
    let manifest =
        serde_json::from_value(json!({"id": "pinboard", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "read_only": true, "shared_lists": {"name": "Lists", "icon": "list", "write": [{"method": "PUT", "path": "/a"}]}})).unwrap();
    net.limit_to_reads(Some(&manifest));
    let host = host_with(Some(net.clone()));
    let put = |account: &str| error_of(&call(&host, methods::HTTP_REQUEST, json!({"account": account, "method": "PUT", "url": format!("{base}/a")}))).1;
    assert!(put("work").contains("only reads"), "before");
    let permit = net.permit_write("work").unwrap();
    assert!(net.permit_write("work").is_none(), "one at a time");
    assert!(put("home").contains("only reads"), "another account");
    // the server is closed: the request is refused by the network, not by the broker, and the permit is used all the same
    if has_curl() {
        assert!(!put("work").contains("only reads"));
        assert!(put("work").contains("only reads"), "a second time");
        assert!(permit.end(), "a used permit stays used when the request fails");
    } else {
        drop(permit);
    }
    assert!(put("work").contains("only reads"), "after");
    let stopped = net.permit_write("work").unwrap();
    net.end_link();
    assert!(put("work").contains("only reads"), "after the helper stopped");
    assert!(!stopped.end());
}

// spec: EXT-594
#[test]
fn ext_594_an_add_on_whose_manifest_is_unknown_or_names_no_form_gets_no_permit() {
    let net = NetService::new();
    net.limit_to_reads(None);
    assert!(net.permit_write("work").is_none());
    let manifest = serde_json::from_value(json!({"id": "netbox", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "read_only": true})).unwrap();
    net.limit_to_reads(Some(&manifest));
    assert!(net.permit_write("work").is_none());
}
