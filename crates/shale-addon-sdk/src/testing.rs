//! The one fake host (EXT-251, feature `testing`): the union of what the add-ons' own fake hosts did apart from their pretend servers. It records every
//! request and notification, the waits and the cancellation; answers a method from a handler the test installs (the pretend server of the add-on goes
//! in there as a closure); keeps `vault/state` values and `device/state` documents; refuses what the test wants refused; and cancels a run after a number of calls or at a progress step.
//! It is a [`Host`] for the add-on's logic, and with [`FakeHost::request_over`] it is the host's side of a real wire to a helper, answering what the helper
//! asks meanwhile, as the add-ons' fake hosts did.

use crate::host::Host;
use crate::serve::Wire;
use base64::Engine as _;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use shale_source_protocol::framing::{Id, Message, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::{methods, negotiate, wrong_kind, Changes, DeviceState, DeviceStateReply, Hello, HttpChunk, HttpRead, HttpResponse, Kind, LargeBody, Negotiated, Notify, TaskProgress, VaultState, VaultStateValue, MAX_READ_CHUNK};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

/// Which document: account, vault and name.
pub type DocumentKey = (Option<String>, Option<String>, String);

/// An answer for one method, installed by a test.
pub type Handler = Box<dyn FnMut(Value) -> Result<Value, RpcError> + Send>;

/// The first id of the requests the fake host makes of its own over a wire (`tasks/cancel`), far from the ids of a test's requests.
const OWN_ID_BASE: i64 = 1_000_000;

/// The host as an add-on's tests see it.
#[derive(Default)]
pub struct FakeHost {
    /// Every request and notification the add-on made, in order: `(method, params)`.
    pub calls: Vec<(String, Value)>,
    /// The `changes` batches, in order.
    pub changes: Vec<Changes>,
    /// The `progress` notifications, in order.
    pub progress: Vec<TaskProgress>,
    /// The `notify` notifications, in order.
    pub notified: Vec<Notify>,
    /// Every wait the add-on asked for, in order; the fake host never waits (DEV-130).
    pub waits: Vec<Duration>,
    /// A method the host answers with this error (a host that does not know it, a failure); it wins over a handler.
    pub refuse: HashMap<String, RpcError>,
    /// The running task is cancelled (a `tasks/cancel` arrived).
    pub cancelled: bool,
    /// The task is cancelled once the add-on made this many calls and notifications of the method: `("http/request", 3)`.
    pub cancel_after: Option<(String, usize)>,
    /// The task is cancelled when a `progress` carries this step.
    pub cancel_at_step: Option<String>,
    /// Over a wire: the key of the task to send a `tasks/cancel` for, once `cancelled` is set. It is sent once.
    pub cancel_task: Option<String>,
    /// The values of `vault/state` (feature `vault-state`, EXT-103).
    pub state: HashMap<String, Value>,
    /// The documents of `device/state` (EXT-485), by account, vault and document. No sizes or declarations: that is the host's.
    pub documents: HashMap<DocumentKey, BTreeMap<String, Value>>,
    /// The documents that are a cache, as the manifest would say: what `clear_cache` empties.
    pub caches: Vec<String>,
    /// The documents whose writes fail, as on a full disk.
    pub refused_documents: Vec<String>,
    handlers: HashMap<String, Handler>,
    own_ids: i64,
}

fn bad(method: &str, e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, format!("{method}: {e}"))
}

impl FakeHost {
    pub fn new() -> FakeHost {
        FakeHost::default()
    }

    /// Answers `method` with `handler` (the pretend server of an add-on: it gets the params, gives the result).
    pub fn on(&mut self, method: &str, handler: impl FnMut(Value) -> Result<Value, RpcError> + Send + 'static) -> &mut Self {
        self.handlers.insert(method.to_string(), Box::new(handler));
        self
    }

    /// Answers `method` with `value` every time.
    pub fn answer(&mut self, method: &str, value: Value) -> &mut Self {
        self.on(method, move |_| Ok(value.clone()))
    }

    /// How many requests and notifications of `method` the add-on made.
    pub fn count(&self, method: &str) -> usize {
        self.calls.iter().filter(|(m, _)| m == method).count()
    }

    /// The params of every call of `method`, in order.
    pub fn params_of(&self, method: &str) -> Vec<&Value> {
        self.calls.iter().filter(|(m, _)| m == method).map(|(_, p)| p).collect()
    }

    fn check_cancel(&mut self) {
        if let Some((method, n)) = &self.cancel_after {
            if self.count(method) >= *n {
                self.cancelled = true;
            }
        }
    }

    fn answer_call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        if let Some(e) = self.refuse.get(method) {
            return Err(e.clone());
        }
        if let Some(handler) = self.handlers.get_mut(method) {
            return handler(params);
        }
        match method {
            methods::VAULT_STATE => match serde_json::from_value::<VaultState>(params).map_err(|e| bad(method, e))? {
                VaultState::Get { key } => serde_json::to_value(VaultStateValue { value: self.state.get(&key).cloned() }).map_err(|e| bad(method, e)),
                VaultState::Set { key, value } => {
                    self.state.insert(key, value);
                    Ok(json!({}))
                }
                VaultState::Unknown => Err(bad(method, "no such op")),
            },
            methods::DEVICE_STATE => serde_json::to_value(self.device_state_call(serde_json::from_value(params).map_err(|e| bad(method, e))?)?).map_err(|e| bad(method, e)),
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("the fake host has no {other}"))),
        }
    }

    /// One page is the whole document.
    fn device_state_call(&mut self, call: DeviceState) -> Result<DeviceStateReply, RpcError> {
        let mut reply = DeviceStateReply::default();
        match call {
            DeviceState::Read { account, vault, document, after } => {
                let held = self.documents.get(&(account, vault, document));
                reply.entries = held.into_iter().flatten().filter(|(k, _)| after.as_ref().is_none_or(|a| *k > a)).map(|(k, v)| (k.clone(), v.clone())).collect();
            }
            DeviceState::Write { document, .. } if self.refused_documents.contains(&document) => return Err(RpcError::new(INTERNAL_ERROR, format!("{document}: the disk is full"))),
            DeviceState::Write { account, vault, document, set, remove } => {
                let held = self.documents.entry((account, vault, document)).or_default();
                remove.iter().for_each(|k| drop(held.remove(k)));
                held.extend(set);
            }
            DeviceState::Forget { account } => self.documents.retain(|(a, _, _), _| a.as_deref() != Some(account.as_str())),
            DeviceState::ClearCache => self.documents.retain(|(_, _, d), _| !self.caches.contains(d)),
            DeviceState::Size => reply.bytes = Some(self.documents.values().flatten().map(|(k, v)| (k.len() + v.to_string().len()) as u64).sum()),
            DeviceState::Unknown => return Err(bad(methods::DEVICE_STATE, "no such op")),
        }
        Ok(reply)
    }

    fn take_notification(&mut self, method: &str, params: Value) {
        self.calls.push((method.to_string(), params.clone()));
        match method {
            methods::CHANGES => self.changes.extend(serde_json::from_value::<Changes>(params)),
            methods::NOTIFY => self.notified.extend(serde_json::from_value::<Notify>(params)),
            methods::PROGRESS => {
                if let Ok(p) = serde_json::from_value::<TaskProgress>(params) {
                    if self.cancel_at_step.is_some() && p.step == self.cancel_at_step {
                        self.cancelled = true;
                    }
                    self.progress.push(p);
                }
            }
            _ => {}
        }
        self.check_cancel();
    }

    /// The host's side of a real wire to a helper: sends `method` as request `id` and answers what the helper asks meanwhile, until its answer comes.
    /// When `cancelled` is set and `cancel_task` names a task, a `tasks/cancel` goes to the helper, once, as the real host does.
    pub fn request_over(&mut self, wire: &mut impl Wire, id: i64, method: &str, params: Value) -> Result<Value, RpcError> {
        wire.send(&Message::request(id, method, params)).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
        loop {
            match wire.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => {
                    self.calls.push((r.method.clone(), r.params.clone()));
                    self.check_cancel();
                    let reply = match self.answer_call(&r.method, r.params) {
                        Ok(v) => Message::ok(r.id, v),
                        Err(e) => Message::err(r.id, e),
                    };
                    wire.send(&reply).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
                }
                Ok(Some(Message::Notification(n))) => self.take_notification(&n.method, n.params),
                Ok(Some(Message::Response(_))) => {}
                Ok(None) => return Err(RpcError::new(INTERNAL_ERROR, "the helper closed the connection")),
                // a line that cannot be read is skipped, as on the helper's side
                Err(_) => {}
            }
            if self.cancelled {
                if let Some(key) = self.cancel_task.take() {
                    self.own_ids += 1;
                    wire.send(&Message::request(OWN_ID_BASE + self.own_ids, methods::TASKS_CANCEL, json!({"key": key}))).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
                }
            }
        }
    }

    /// Sends the host's `ssp/hello` over the wire and negotiates it with the helper's answer.
    pub fn hello_over(&mut self, wire: &mut impl Wire, ours: &Hello) -> Result<Negotiated, RpcError> {
        let answer = self.request_over(wire, 1, methods::HELLO, serde_json::to_value(ours).map_err(|e| bad(methods::HELLO, e))?)?;
        let theirs: Hello = serde_json::from_value(answer).map_err(|e| bad(methods::HELLO, e))?;
        negotiate(ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))
    }
}

impl Host for FakeHost {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        // the pretend host refuses what the real one would (EXT-455)
        assert_eq!(wrong_kind(method, Kind::Request), None);
        self.calls.push((method.to_string(), params.clone()));
        self.check_cancel();
        self.answer_call(method, params)
    }

    fn notify(&mut self, method: &str, params: Value) {
        assert_eq!(wrong_kind(method, Kind::Notification), None);
        self.take_notification(method, params);
    }

    fn cancelled(&mut self) -> bool {
        self.check_cancel();
        self.cancelled
    }

    fn wait(&mut self, duration: Duration) {
        self.waits.push(duration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::HostCalls;
    use shale_source_protocol::{HttpRequest, NetAllow};

    fn get(url: &str) -> HttpRequest {
        serde_json::from_value(json!({"account": "a", "method": "GET", "url": url})).expect("a request")
    }

    // spec: EXT-251
    #[test]
    fn ext_251_the_fake_host_records_calls_and_answers_from_its_handlers() {
        let mut host = FakeHost::new();
        host.answer("http/request", json!({"status": 200, "headers": [], "body_base64": ""}));
        let answer = host.http_request(&get("https://x.test/")).expect("an answer");
        assert_eq!(answer.status, 200);
        assert_eq!(host.count("http/request"), 1);
        assert_eq!(host.params_of("http/request")[0]["url"], "https://x.test/");
        let e = host.net_allow(&NetAllow::grant("a", "h.test", 443)).unwrap_err();
        assert_eq!(e.code, METHOD_NOT_FOUND);
        host.refuse.insert("http/request".into(), RpcError::new(-5, "no"));
        assert_eq!(host.http_request(&get("https://x.test/")).unwrap_err().code, -5);
    }

    // spec: EXT-251
    #[test]
    fn ext_485_the_fake_host_keeps_documents() {
        let mut host = FakeHost::new();
        let write = DeviceState::Write { account: Some("a".into()), vault: None, document: "d".into(), set: [("k".to_string(), json!(1))].into(), remove: vec![] };
        host.device_state(&write).expect("write");
        let read = DeviceState::Read { account: Some("a".into()), vault: None, document: "d".into(), after: None };
        assert_eq!(host.device_state(&read).expect("read").entries.len(), 1);
        assert!(host.device_state(&DeviceState::Size).expect("size").bytes.is_some_and(|b| b > 0));
        host.device_state(&DeviceState::ClearCache).expect("clear");
        assert_eq!(host.device_state(&read).expect("read").entries.len(), 1, "not a cache");
        host.caches.push("d".into());
        host.device_state(&DeviceState::ClearCache).expect("clear");
        assert!(host.device_state(&read).expect("read").entries.is_empty());
        host.refused_documents.push("d".into());
        assert!(host.device_state(&write).is_err());
        host.refused_documents.clear();
        host.device_state(&write).expect("write");
        host.device_state(&DeviceState::Forget { account: "a".into() }).expect("forget");
        assert!(host.device_state(&read).expect("read").entries.is_empty());
    }

    #[test]
    fn ext_251_the_fake_host_keeps_vault_state_and_notifications() {
        let mut host = FakeHost::new();
        host.vault_state(&VaultState::Set { key: "k".into(), value: json!(7) }).expect("set");
        assert_eq!(host.vault_state(&VaultState::Get { key: "k".into() }).expect("get").value, Some(json!(7)));
        assert_eq!(host.vault_state(&VaultState::Get { key: "none".into() }).expect("get").value, None);
        host.progress(&TaskProgress { key: "t".into(), label: "L".into(), step: Some("one".into()), cancellable: true });
        host.changes(&Changes { account: "a".into(), collection: "c".into(), ..Changes::default() });
        assert_eq!((host.progress.len(), host.changes.len(), host.count("progress"), host.count("changes")), (1, 1, 1, 1));
    }

    // spec: EXT-251
    #[test]
    fn ext_251_the_fake_host_cancels_after_a_count_or_at_a_step_and_records_waits() {
        let mut host = FakeHost::new();
        host.cancel_after = Some(("http/request".into(), 2));
        host.answer("http/request", json!({"status": 200, "headers": [], "body_base64": ""}));
        assert!(!host.cancelled());
        let _ = host.http_request(&get("https://x.test/1"));
        assert!(!host.cancelled());
        let _ = host.http_request(&get("https://x.test/2"));
        assert!(host.cancelled());
        let mut by_step = FakeHost::new();
        by_step.cancel_at_step = Some("two".into());
        by_step.progress(&TaskProgress { key: "t".into(), label: "L".into(), step: Some("one".into()), cancellable: true });
        assert!(!by_step.cancelled());
        by_step.progress(&TaskProgress { key: "t".into(), label: "L".into(), step: Some("two".into()), cancellable: true });
        assert!(by_step.cancelled());
        by_step.wait(Duration::from_secs(3));
        assert_eq!(by_step.waits, [Duration::from_secs(3)]);
    }
}

/// What a host that agreed `http-read` does with big answers (EXT-110), for an add-on's pretend host: keeps a body over one line and
/// serves it in chunks.
#[derive(Debug, Default)]
pub struct KeptAnswers {
    bodies: Vec<Vec<u8>>,
}

impl KeptAnswers {
    /// The answer as the host hands it on: whole up to 512 KiB, else kept, with its handle, size and SHA-256.
    pub fn keep(&mut self, mut answer: HttpResponse) -> HttpResponse {
        let body = base64::engine::general_purpose::STANDARD.decode(answer.body_base64.as_bytes()).unwrap_or_default();
        if body.len() <= MAX_READ_CHUNK {
            return answer;
        }
        let sha256 = Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
        answer.large = Some(LargeBody { handle: self.bodies.len() as u64 + 1, size: body.len() as u64, sha256 });
        answer.body_base64 = String::new();
        self.bodies.push(body);
        answer
    }

    /// `http/read`: the chunk at the offset.
    pub fn read(&self, read: &HttpRead) -> Result<HttpChunk, RpcError> {
        let body = usize::try_from(read.handle).ok().and_then(|h| h.checked_sub(1)).and_then(|h| self.bodies.get(h)).ok_or_else(|| RpcError::new(INVALID_PARAMS, "no such answer"))?;
        let from = usize::try_from(read.offset).unwrap_or(usize::MAX).min(body.len());
        let to = from.saturating_add(MAX_READ_CHUNK).min(body.len());
        Ok(HttpChunk { data_base64: base64::engine::general_purpose::STANDARD.encode(&body[from..to]), eof: to == body.len() })
    }
}
