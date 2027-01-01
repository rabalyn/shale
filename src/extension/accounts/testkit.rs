//! A recording in-process add-on for the tests of the accounts, the sign-in and the scheduler: it lists the features it is told
//! to, writes down every request the host sends it (what the add-on receives is what the test looks at), answers `sync` from a
//! script (or holds it until `tasks/cancel`), and on `invoke` with a `send` forwards that service request to the host (the way
//! an add-on asks for `http/request`) and answers with what the host said.

use crate::extension::accounts::FEATURES;
use crate::extension::host::{Config, Host};
use crate::extension::launch::InProcessLauncher;
use crate::extension::net::NetService;
use crate::extension::supervise::Timing;
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Id, Message, Request, RpcError, METHOD_NOT_FOUND};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{methods, ExtensionInfo, Hello, ProtocolVersion};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the add-on does.
#[derive(Default)]
pub(crate) struct Script {
    /// The features the add-on lists in its `hello` (the host's are [`FEATURES`]).
    pub features: Vec<&'static str>,
    /// The results of `sync`, one for each call; the last one repeats. None: `{}`.
    pub sync_results: Mutex<VecDeque<Value>>,
    /// `sync` is not answered until `tasks/cancel` comes, and then with the next result of `sync_results`.
    pub hold_sync: bool,
    /// The `changes` notifications sent before each answer of `sync`, one list for each call; the last one repeats (EXT-011).
    pub changes: Mutex<VecDeque<Vec<Value>>>,
    /// The answer of `invoke` for an action (the others get `{"step": "done"}`).
    pub invoke_answers: Mutex<std::collections::HashMap<String, Value>>,
    /// Every request the host sent, but the `hello` and the pings: its method and params.
    pub seen: Mutex<Vec<(String, Value)>>,
}

impl Script {
    pub(crate) fn new(features: &[&'static str]) -> Arc<Script> {
        Arc::new(Script { features: features.to_vec(), ..Script::default() })
    }

    pub(crate) fn with_sync(features: &[&'static str], results: Vec<Value>, hold: bool) -> Arc<Script> {
        Arc::new(Script { features: features.to_vec(), sync_results: Mutex::new(results.into()), hold_sync: hold, changes: Mutex::default(), invoke_answers: Mutex::default(), seen: Mutex::default() })
    }

    /// The params of the requests of `method` the add-on got, in order.
    pub(crate) fn seen(&self, method: &str) -> Vec<Value> {
        self.seen.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, p)| p.clone()).collect()
    }

    /// Everything the add-on got, as one text (to look for a secret in it).
    pub(crate) fn everything(&self) -> String {
        self.seen.lock().unwrap().iter().map(|(m, p)| format!("{m} {p}")).collect::<Vec<_>>().join("\n")
    }

    fn next_changes(&self) -> Vec<Value> {
        let mut q = self.changes.lock().unwrap();
        if q.len() > 1 { q.pop_front() } else { q.front().cloned() }.unwrap_or_default()
    }

    fn next_sync(&self) -> Value {
        let mut q = self.sync_results.lock().unwrap();
        if q.len() > 1 { q.pop_front() } else { q.front().cloned() }.unwrap_or_else(|| json!({}))
    }
}

fn pong(end: &mut PipeEndpoint, id: Id) {
    let _ = end.send(&Message::ok(id, json!({})));
}

/// The add-on `id`, until its input closes.
pub(crate) fn source(id: &str, script: &Script, mut end: PipeEndpoint) {
    let mut hello = Hello::new(vec![ProtocolVersion::CURRENT], &script.features);
    hello.extension = Some(ExtensionInfo { id: id.into(), version: "1".into(), manifest_hash: String::new() });
    let mut held: Option<Id> = None;
    loop {
        let r: Request = match end.recv() {
            Ok(Some(Message::Request(r))) => r,
            Ok(None) | Err(FrameError::Io(_)) => return,
            _ => continue,
        };
        match r.method.as_str() {
            methods::HELLO => {
                let _ = end.send(&Message::ok(r.id, &hello));
                continue;
            }
            methods::PING => {
                pong(&mut end, r.id);
                continue;
            }
            _ => {}
        }
        script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
        let reply = match r.method.as_str() {
            methods::SYNC if script.hold_sync => {
                held = Some(r.id);
                continue;
            }
            methods::SYNC => {
                for c in script.next_changes() {
                    let _ = end.send(&Message::notification(methods::CHANGES, c));
                }
                Message::ok(r.id, script.next_sync())
            }
            methods::TASKS_CANCEL => {
                let _ = end.send(&Message::ok(r.id, json!({})));
                // (the held `sync` is answered with the next result of the script: `{}` when it has none)
                match held.take() {
                    Some(h) => Message::ok(h, script.next_sync()),
                    None => continue,
                }
            }
            methods::INVOKE => match r.params.get("send") {
                Some(send) => {
                    let method = send["method"].as_str().unwrap_or("").to_string();
                    let _ = end.send(&Message::request(900, &method, send["params"].clone()));
                    let outcome = loop {
                        match end.recv() {
                            Ok(Some(Message::Response(x))) if x.id == Id::Number(900) => break x.outcome,
                            Ok(Some(Message::Request(p))) if p.method == methods::PING => pong(&mut end, p.id),
                            Ok(None) | Err(FrameError::Io(_)) => return,
                            _ => {}
                        }
                    };
                    Message::ok(
                        r.id,
                        match outcome {
                            Ok(v) => json!({"ok": v}),
                            Err(e) => json!({"error": {"code": e.code, "message": e.message}}),
                        },
                    )
                }
                None => Message::ok(r.id, r.params.get("action").and_then(Value::as_str).and_then(|a| script.invoke_answers.lock().unwrap().get(a).cloned()).unwrap_or_else(|| json!({"step": "done"}))),
            },
            other => Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        if end.send(&reply).is_err() {
            return;
        }
    }
}

/// A host over the scripted add-on `id`, offering the accounts' features (and `net`, when given).
pub(crate) fn host(id: &'static str, script: &Arc<Script>, net: Option<Arc<NetService>>) -> Host {
    let mut config = Config::new(id, Arc::new(|| {}));
    config.features = FEATURES.iter().map(|f| (*f).to_string()).collect();
    config.net = net;
    config.timing = Timing { heartbeat: Duration::from_secs(600), ..Timing::default() };
    let script = Arc::clone(script);
    Host::new(config, Box::new(InProcessLauncher::new(move |end| source(id, &script, end)))).expect("the host starts its thread")
}

/// Waits until `done` holds, at most the guard against a hang.
pub(crate) fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + test_dir::HANG_GUARD;
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `invoke` with `params`, waiting for the answer.
pub(crate) fn invoke(host: &Host, params: Value) -> Value {
    host.request(methods::INVOKE, params).wait(test_dir::HANG_GUARD).expect("an answer in time").expect("the invoke is answered")
}
