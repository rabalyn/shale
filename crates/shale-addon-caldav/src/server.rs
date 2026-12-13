//! The helper's side of the protocol (EXT-197): `serve` reads the host's requests from an endpoint (stdio for the helper binary, an
//! in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `sync`, `invoke` (`check`, `collections`, `put`,
//! `delete`, `account_removed`), `usage`, `usage/clear` and `tasks/cancel`. While a request runs, the add-on's requests to the host
//! (`http/request`, `http/read`) go over the same endpoint and their answers are read here, so a `tasks/cancel` or a ping that arrives
//! meanwhile is answered at once and a cancelled run stops at its next request (EXT-015).
//!
//! The add-on keeps nothing between two requests: the tags of a calendar travel in the sync token the host stores (`sync.rs`), the
//! account in the record the host sends, the login in the host.

use crate::account::Settings;
use crate::discover::{discover, Found};
use crate::host::Host;
use crate::http::{same_server, Dav};
use crate::sync::{sync_calendar, Done, Run};
use crate::write;
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{
    feature, methods, negotiate, Collection, CollectionCaps, CollectionKind, CollectionsResult, Counts, DeleteParams, ExtensionInfo, Hello, InvokeParams, Negotiated, ProtocolVersion, PutParams, SyncCounts, SyncParams, SyncResult,
    TaskCancel, ACTION_COLLECTIONS, ACTION_DELETE, ACTION_PUT,
};
use std::collections::BTreeSet;
use std::io::{Read, Write};

/// The features the add-on needs of the host (EXT-192): the versions of items, the writes, the discovery of collections.
const NEEDED: [&str; 3] = [feature::ITEM_VERSIONS, feature::ITEM_WRITE, feature::COLLECTION_DISCOVERY];

/// Our `ssp/hello`: protocol 1.0 and 1.1, the features of the add-on (EXT-004).
pub fn hello() -> Hello {
    let features = [feature::CREDENTIAL_STORED, feature::HTTP_READ, feature::ACCOUNT_SCHEMA, feature::ITEM_VERSIONS, feature::ITEM_WRITE, feature::COLLECTION_DISCOVERY];
    let mut h = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &features);
    h.extension = Some(ExtensionInfo { id: crate::ID.into(), version: env!("CARGO_PKG_VERSION").into(), manifest_hash: manifest_hash() });
    h
}

/// A fingerprint of the manifest the helper is built with: the host sees when it changed (EXT-004).
fn manifest_hash() -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(crate::MANIFEST.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The host as the add-on sees it while one request of the host is being answered.
struct Session<'a, R: Read, W: Write> {
    endpoint: &'a mut Endpoint<R, W>,
    next_id: &'a mut i64,
    cancelled: &'a mut BTreeSet<String>,
    /// the key of the task this request is, which a `tasks/cancel` names
    task: Option<String>,
    /// the host closed the connection: the run stops
    closed: bool,
}

fn io_error(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INTERNAL_ERROR, e.to_string())
}

fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, e.to_string())
}

impl<R: Read, W: Write> Session<'_, R, W> {
    /// What the add-on answers while it waits for the host: a ping, and the cancelling of a task. Anything else waits.
    fn answer_meanwhile(&mut self, r: Request) -> Message {
        match r.method.as_str() {
            methods::PING => Message::ok(r.id, json!({})),
            methods::TASKS_CANCEL => {
                if let Ok(c) = serde_json::from_value::<TaskCancel>(r.params) {
                    self.cancelled.insert(c.key);
                }
                Message::ok(r.id, json!({}))
            }
            _ => Message::err(r.id, RpcError::new(INTERNAL_ERROR, "busy: a request is going on")),
        }
    }
}

impl<R: Read, W: Write> Host for Session<'_, R, W> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        let id = *self.next_id;
        *self.next_id += 1;
        self.endpoint.send(&Message::request(id, method, params)).map_err(io_error)?;
        loop {
            match self.endpoint.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => {
                    let reply = self.answer_meanwhile(r);
                    self.endpoint.send(&reply).map_err(io_error)?;
                }
                Ok(Some(_)) => {}
                Ok(None) => {
                    self.closed = true;
                    return Err(RpcError::new(INTERNAL_ERROR, "the host closed the connection"));
                }
                Err(e @ FrameError::Io(_)) => {
                    self.closed = true;
                    return Err(io_error(e));
                }
                // a line that cannot be read is skipped
                Err(_) => {}
            }
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        if self.endpoint.send(&Message::notification(method, params)).is_err() {
            self.closed = true;
        }
    }

    fn cancelled(&mut self) -> bool {
        self.closed || self.task.as_ref().is_some_and(|k| self.cancelled.contains(k))
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The calendars of the account as the collections of the protocol (EXT-192): the address is the id, a calendar the server says is
/// read-only is not writable.
pub fn collections_of(account: &str, found: &[Found]) -> Vec<Collection> {
    found
        .iter()
        .map(|f| Collection {
            id: f.url.clone(),
            account: account.to_string(),
            kind: CollectionKind::Calendar,
            name: f.name.chars().take(200).collect(),
            parent: None,
            counts: Counts::default(),
            caps: CollectionCaps { read: true, write: !f.read_only, create: !f.read_only },
            sync_token: None,
            color: f.color.clone(),
            url: Some(f.url.clone()),
        })
        .filter(|c| c.validate().is_ok())
        .collect()
}

/// The words of the check of an account (CAL-019): how many calendars the server offers and their names.
fn check_lines(found: &[Found]) -> Vec<String> {
    let mut lines = vec![format!("The server offers {} calendar{}.", found.len(), if found.len() == 1 { "" } else { "s" })];
    lines.extend(found.iter().map(|f| if f.read_only { format!("{} (read-only)", f.name) } else { f.name.clone() }));
    lines
}

struct Server {
    next_id: i64,
    cancelled: BTreeSet<String>,
    negotiated: Option<Negotiated>,
}

impl Server {
    fn session<'a, R: Read, W: Write>(&'a mut self, endpoint: &'a mut Endpoint<R, W>, task: Option<String>) -> Session<'a, R, W> {
        if let Some(t) = &task {
            self.cancelled.remove(t);
        }
        Session { endpoint, next_id: &mut self.next_id, cancelled: &mut self.cancelled, task, closed: false }
    }

    /// Whether the host speaks what the add-on needs. A host that sent no `ssp/hello` (a test) is taken as it is.
    fn check_features(&self) -> Result<(), RpcError> {
        match &self.negotiated {
            Some(n) if NEEDED.iter().any(|f| !n.has(f)) => Err(RpcError::new(INTERNAL_ERROR, "this version of Shale does not speak what the CalDAV add-on needs (item versions, writes with a version, discovery of calendars)")),
            _ => Ok(()),
        }
    }

    fn hello(&mut self, params: Value) -> Result<Value, RpcError> {
        let theirs: Hello = serde_json::from_value(params).map_err(invalid)?;
        let ours = hello();
        self.negotiated = Some(negotiate(&ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))?);
        serde_json::to_value(ours).map_err(io_error)
    }

    fn sync<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, params: Value) -> Result<Value, RpcError> {
        self.check_features()?;
        let req: SyncParams = serde_json::from_value(params).map_err(invalid)?;
        req.validate().map_err(invalid)?;
        let settings = Settings::of(req.record.as_ref()).map_err(invalid)?;
        let dav = Dav::new(&req.account);
        let mut host = self.session(endpoint, Some(shale_source_protocol::sync_task_key(&req.account)));
        let calendars: Vec<(String, bool)> = if req.collection == "*" {
            // every calendar of the account, each loaded whole: the host keeps one token for this name, and a token is a calendar's
            discover(&dav, &mut host, &settings.entered).map_err(io_error)?.into_iter().map(|f| (f.url, true)).collect()
        } else if same_server(&req.collection, &settings.entered) {
            vec![(req.collection.clone(), false)]
        } else {
            return Err(invalid(crate::http::OTHER_SERVER));
        };
        let mut total = Done::default();
        for (calendar, tokenless) in &calendars {
            let run = Run { account: &req.account, calendar, token: req.token.as_deref(), manual: req.manual, tokenless: *tokenless, now: now() };
            let done = sync_calendar(&dav, &mut host, &run).map_err(io_error)?;
            total.unchanged |= done.unchanged;
            total.upserts += done.upserts;
            total.deletes += done.deletes;
            total.failed += done.failed;
            total.too_big += done.too_big;
        }
        let counts = SyncCounts { new: total.upserts, unchanged: u32::from(total.unchanged), gone: total.deletes, failed: total.failed, too_big: total.too_big, ..SyncCounts::default() };
        serde_json::to_value(SyncResult { more: false, needs_confirm: None, counts: Some(counts) }).map_err(io_error)
    }

    fn invoke<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, params: Value) -> Result<Value, RpcError> {
        let p: InvokeParams = serde_json::from_value(params).map_err(invalid)?;
        // the account was removed (EXT-104): the add-on kept nothing of it
        if p.action == methods::ACCOUNT_REMOVED {
            return Ok(json!({}));
        }
        self.check_features()?;
        let dav = Dav::new(&p.account);
        let mut host = self.session(endpoint, None);
        match p.action.as_str() {
            // the check of the account (CAL-019): the calendars the server offers, or what is wrong in words
            "check" => {
                let settings = Settings::of(p.record.as_ref()).map_err(invalid)?;
                let found = discover(&dav, &mut host, &settings.entered).map_err(io_error)?;
                Ok(json!({"calendars": found.len(), "lines": check_lines(&found), "summary": check_lines(&found).join("\n")}))
            }
            ACTION_COLLECTIONS => {
                let settings = Settings::of(p.record.as_ref()).map_err(invalid)?;
                let found = discover(&dav, &mut host, &settings.entered).map_err(io_error)?;
                serde_json::to_value(CollectionsResult { collections: collections_of(&p.account, &found) }).map_err(io_error)
            }
            ACTION_PUT => {
                let put: PutParams = serde_json::from_value(p.params).map_err(invalid)?;
                put.validate().map_err(invalid)?;
                serde_json::to_value(write::put(&dav, &mut host, &put).map_err(io_error)?).map_err(io_error)
            }
            ACTION_DELETE => {
                let delete: DeleteParams = serde_json::from_value(p.params).map_err(invalid)?;
                delete.validate().map_err(invalid)?;
                serde_json::to_value(write::delete(&dav, &mut host, &delete).map_err(io_error)?).map_err(io_error)
            }
            other => Err(RpcError::new(INVALID_PARAMS, format!("no action {other:?}"))),
        }
    }

    fn handle<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, r: Request) -> Message {
        let outcome = match r.method.as_str() {
            methods::HELLO => self.hello(r.params),
            methods::PING | methods::TASKS_CANCEL | methods::USAGE_CLEAR => Ok(json!({})),
            methods::SYNC => self.sync(endpoint, r.params),
            methods::INVOKE => self.invoke(endpoint, r.params),
            // no cache of its own
            methods::USAGE => Ok(json!([])),
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        match outcome {
            Ok(v) => Message::ok(r.id, v),
            Err(e) => Message::err(r.id, e),
        }
    }
}

/// Serve the host over `endpoint` until it closes the connection.
pub fn serve<R: Read, W: Write>(endpoint: &mut Endpoint<R, W>) -> Result<(), FrameError> {
    let mut server = Server { next_id: 1, cancelled: BTreeSet::new(), negotiated: None };
    loop {
        match endpoint.recv() {
            Ok(None) => return Ok(()),
            Ok(Some(Message::Request(r))) => {
                let reply = server.handle(endpoint, r);
                endpoint.send(&reply)?;
            }
            Ok(Some(_)) => {}
            Err(e @ FrameError::Io(_)) => return Err(e),
            // a line that cannot be read is skipped
            Err(_) => {}
        }
    }
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
