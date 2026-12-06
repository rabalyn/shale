//! A scripted in-process extension for the tests of the services: it answers `ssp/hello` and `ssp/ping`, sends the
//! messages it is given when it is invoked and then answers the invoke, and hands every answer the host gives to its
//! own requests back to the test.

use crate::extension::host::{Config, Host};
use crate::extension::launch::InProcessLauncher;
use crate::extension::services::ServiceHandler;
use crate::extension::supervise::Timing;
use serde_json::{json, Value};
use shale_source_protocol::framing::{Message, RpcError, METHOD_NOT_FOUND};
use shale_source_protocol::{methods, ExtensionInfo, Hello, ProtocolVersion};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A host over a scripted extension called `id`. `on_invoke` is what the extension sends when the test calls
/// `invoke`; the receiver gets what the host answers to the extension's requests.
pub fn host(id: &str, services: Option<Arc<dyn ServiceHandler>>, on_invoke: Vec<Message>) -> (Host, Receiver<Message>) {
    host_answering(id, services, on_invoke, json!("done"))
}

/// [`host`] where `invoke` is answered with `result`.
pub fn host_answering(id: &str, services: Option<Arc<dyn ServiceHandler>>, on_invoke: Vec<Message>, result: Value) -> (Host, Receiver<Message>) {
    host_featured(id, services, on_invoke, result, &[])
}

/// [`host_answering`] where both sides list `features` in their `hello`, so the host negotiates them (EXT-004).
pub fn host_featured(id: &str, services: Option<Arc<dyn ServiceHandler>>, on_invoke: Vec<Message>, result: Value, features: &[&str]) -> (Host, Receiver<Message>) {
    let (tx, rx) = channel::<Message>();
    let tx = Mutex::new(tx);
    let mut hello = Hello::new(vec![ProtocolVersion::CURRENT], features);
    hello.extension = Some(ExtensionInfo { id: id.into(), version: "1".into(), manifest_hash: String::new() });
    let launcher = InProcessLauncher::new(move |mut end| loop {
        match end.recv() {
            Ok(Some(Message::Request(r))) => {
                let reply = match r.method.as_str() {
                    methods::HELLO => Message::ok(r.id, &hello),
                    methods::PING => Message::ok(r.id, json!({})),
                    methods::INVOKE => {
                        for m in &on_invoke {
                            let _ = end.send(m);
                        }
                        Message::ok(r.id, &result)
                    }
                    other => Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
                };
                if end.send(&reply).is_err() {
                    return;
                }
            }
            Ok(Some(answer @ Message::Response(_))) => {
                let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(answer);
            }
            Ok(None) | Err(shale_source_protocol::framing::FrameError::Io(_)) => return,
            _ => {}
        }
    });
    let mut config = Config::new(id, Arc::new(|| {}));
    config.timing = Timing { heartbeat: Duration::from_secs(600), ..Timing::default() };
    config.services = services;
    config.features = features.iter().map(|f| (*f).to_string()).collect();
    (Host::new(config, Box::new(launcher)).expect("the host starts its thread"), rx)
}

/// Calls `invoke` and waits for the answer, so everything the extension sent before it has been handled.
pub fn invoke(host: &Host) -> Value {
    invoke_with(host, Value::Null)
}

/// [`invoke`] with params.
pub fn invoke_with(host: &Host, params: Value) -> Value {
    host.request(methods::INVOKE, params).wait(Duration::from_secs(60)).expect("an answer in time").expect("an answer that is not an error")
}

/// The next answer the host gave the extension.
pub fn answer(rx: &Receiver<Message>) -> Result<Value, RpcError> {
    match rx.recv_timeout(Duration::from_secs(60)).expect("an answer to the extension's request") {
        Message::Response(r) => r.outcome,
        other => panic!("not an answer: {other:?}"),
    }
}
