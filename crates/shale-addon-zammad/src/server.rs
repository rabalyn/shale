//! The helper's side of the protocol (EXT-106): `serve` reads the host's requests from an endpoint (stdio for the helper binary,
//! an in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `sync`, `invoke` (`check`,
//! `examples`, `preview`), `usage`, `usage/clear`, `usage/prune` and `tasks/cancel`. While a `sync` or a `usage/prune` runs, the
//! add-on's requests to the host (`http/request`, `vault/*`) go over the same endpoint and their answers are read here, so a
//! `tasks/cancel` or a ping that arrives meanwhile is answered at once and a cancelled run stops at its next step (EXT-015).

use crate::account::{check, failure_text, AccountConfig};
use crate::client::Client;
use crate::clock::{now, Zone};
use crate::host::Host;
use crate::state;
use crate::sync::{self, Run, RunResult};
use crate::{query, retention};
use serde_json::{json, Value};
use shale_source_protocol::framing::{FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, negotiate, AccountRecord, ExtensionInfo, Hello, InvokeParams, NeedsConfirm, Negotiated, ProtocolVersion, SyncCounts, SyncParams, SyncResult, TaskCancel, UsageClear, UsagePrune, UsagePruned};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The features the sync needs of the host: the layout proposal, the retirement, the state, the confirmation (EXT-094 to EXT-105).
/// `credential-stored` and `account-schema` are the host's own business; the add-on lists them with the others.
const NEEDED: [&str; 4] = [feature::VAULT_LAYOUT, feature::VAULT_RETIRE, feature::VAULT_STATE, feature::SYNC_CONFIRM];

/// Our `ssp/hello`: protocol 1.0 and 1.1, the features of 1.1 (EXT-004).
pub fn hello() -> Hello {
    let mut h = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &feature::V1_1);
    h.extension = Some(ExtensionInfo { id: crate::ID.into(), version: env!("CARGO_PKG_VERSION").into(), manifest_hash: state::sha256_hex(crate::MANIFEST) });
    h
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
            _ => Message::err(r.id, RpcError::new(INTERNAL_ERROR, "busy: a run is going on")),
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

    fn wait(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// The settings the host sent in the account's record (EXT-104), or the reason there are none. The record holds no secret.
fn settings_of(record: Option<&AccountRecord>) -> Result<AccountConfig, RpcError> {
    let record = record.ok_or_else(|| RpcError::new(INVALID_PARAMS, "the request carries no `record` of the account"))?;
    Ok(AccountConfig::from_json(&serde_json::to_value(record).unwrap_or(Value::Null)))
}

/// What a run did, for the host to show as before (ZAM-035): counts and the rights the token lacked; no title and no name.
fn counts_of(r: &RunResult) -> SyncCounts {
    SyncCounts { new: r.new, changed: r.changed, unchanged: r.unchanged, gone: r.vanished, failed: r.failed, files: r.files, too_big: r.too_big, skipped: r.skipped, conflicts: r.conflicts, lacked: r.lacked.clone() }
}

/// A whole number of the params of an action.
fn number_of(params: &Value, key: &str) -> Option<u32> {
    params.get(key)?.as_u64().and_then(|n| u32::try_from(n).ok())
}

fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, e.to_string())
}

struct Server {
    data_dir: PathBuf,
    next_id: i64,
    cancelled: BTreeSet<String>,
    negotiated: Option<Negotiated>,
}

impl Server {
    fn session<'a, R: Read, W: Write>(&'a mut self, endpoint: &'a mut Endpoint<R, W>, task: Option<String>) -> (Session<'a, R, W>, &'a Path) {
        if let Some(t) = &task {
            self.cancelled.remove(t);
        }
        (Session { endpoint, next_id: &mut self.next_id, cancelled: &mut self.cancelled, task, closed: false }, self.data_dir.as_path())
    }

    /// Whether the host speaks what the sync needs. A host that sent no `ssp/hello` (a test) is taken as it is.
    fn check_features(&self) -> Result<(), RpcError> {
        match &self.negotiated {
            Some(n) if NEEDED.iter().any(|f| !n.has(f)) => Err(RpcError::new(INTERNAL_ERROR, "this version of Shale does not speak what the Zammad add-on needs (protocol 1.1: layout notes, retirement, state, confirmation)")),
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
        let mut settings = settings_of(req.record.as_ref())?;
        settings.horizon_months = req.horizon_months;
        let vault = req.vault.clone().ok_or_else(|| RpcError::new(INVALID_PARAMS, "the request carries no vault id"))?;
        // (the collection is the add-on's own: Zammad has no collections, so the scheduler's `*` and any other name run every query of the
        // account, EXT-105)
        let account = req.account.clone();
        let zone = Zone::of(req.time_zone.as_deref());
        // a host that did not negotiate the families and the retirement gets no contact notes (ZAM-062, EXT-111)
        let contacts = self.negotiated.as_ref().is_some_and(|n| n.has(feature::VAULT_FAMILIES) && n.has(feature::VAULT_RETIRE));
        let (mut host, dir) = self.session(endpoint, Some(shale_source_protocol::sync_task_key(&account)));
        let state_path = state::path_for_run(dir, &account, &vault);
        let result = sync::run(&mut host, &Run { account: &account, settings: &settings, state_path: &state_path, zone: &zone, confirmed: req.confirmed, manual: req.manual, now: now(), contacts });
        if let Some(count) = result.ask {
            return serde_json::to_value(SyncResult { more: false, needs_confirm: Some(NeedsConfirm { count, what: Some("tickets".into()) }), counts: None }).map_err(io_error);
        }
        // a run that failed still says what it did: the counts travel in the error's data
        let counts = serde_json::to_value(counts_of(&result)).ok();
        let failure = result.stopped.clone().or_else(|| result.failed_run().then(|| result.errors.join(" ")));
        if let Some(why) = failure {
            return Err(RpcError { code: INTERNAL_ERROR, message: why, data: counts });
        }
        serde_json::to_value(SyncResult { more: false, needs_confirm: None, counts: Some(counts_of(&result)) }).map_err(io_error)
    }

    fn invoke<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, params: Value) -> Result<Value, RpcError> {
        let p: InvokeParams = serde_json::from_value(params).map_err(invalid)?;
        // the account was removed (ZAM-010, EXT-104): what the add-on kept of it goes; the notes are the host's and stay
        if p.action == methods::ACCOUNT_REMOVED {
            state::forget(&self.data_dir, &p.account).map_err(io_error)?;
            return Ok(json!({}));
        }
        let mut settings = settings_of(p.record.as_ref())?;
        // (the preview carries the global fetch window with it: the host sends it as a parameter of a row action, EXT-104)
        settings.horizon_months = number_of(&p.params, "horizon_months").filter(|m| (1..=shale_source_protocol::MAX_RETENTION_MONTHS).contains(m));
        let client = Client::new(&p.account, &settings.url).map_err(|e| RpcError::new(INTERNAL_ERROR, failure_text(&e)))?;
        let (mut host, _) = self.session(endpoint, None);
        let failed = |e: crate::client::Error| RpcError::new(INTERNAL_ERROR, failure_text(&e));
        match p.action.as_str() {
            // the check of the account: who the token is, whether it may read tickets (ZAM-002)
            "check" => {
                let got = check(&client, &mut host).map_err(failed)?;
                let mut v = serde_json::to_value(&got).map_err(io_error)?;
                v["lines"] = json!(got.lines());
                Ok(v)
            }
            // the example queries, with the login of the token's user (ZAM-014)
            "examples" => {
                let me = client.me(&mut host).map_err(failed)?;
                Ok(json!({"examples": query::examples(&me.login).into_iter().map(|(name, text)| json!({"name": name, "text": text})).collect::<Vec<_>>()}))
            }
            // the count and the first titles of a query as a sync would fetch it: narrowed by the age limit and the fetch window (ZAM-015, ZAM-124)
            "preview" => {
                let text = p.params["text"].as_str().filter(|t| !t.trim().is_empty()).ok_or_else(|| RpcError::new(INVALID_PARAMS, "Type the search of the query first."))?;
                let asked = query::limited(text, settings.cutoff(now()));
                let got = query::preview(&client, &mut host, &asked).map_err(failed)?;
                Ok(json!({"total": got.total, "titles": got.titles, "summary": got.summary()}))
            }
            other => Err(RpcError::new(INVALID_PARAMS, format!("no action {other:?}"))),
        }
    }

    fn usage_clear(&self, params: Value) -> Result<Value, RpcError> {
        let p: UsageClear = serde_json::from_value(params).map_err(invalid)?;
        if p.id != retention::CACHE_ID {
            return Err(RpcError::new(INVALID_PARAMS, format!("{:?} is not a cache of this add-on", p.id)));
        }
        // the cache is the cursors: the next run of every account is a seed; what the add-on keeps as data stays
        state::clear_cache(&self.data_dir).map_err(io_error)?;
        Ok(json!({}))
    }

    fn usage_prune<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, params: Value) -> Result<Value, RpcError> {
        self.check_features()?;
        let p: UsagePrune = serde_json::from_value(params).map_err(invalid)?;
        p.validate().map_err(invalid)?;
        if p.id != retention::CACHE_ID {
            return Err(RpcError::new(INVALID_PARAMS, format!("{:?} is not a cache of this add-on", p.id)));
        }
        let account = p.account.as_deref().ok_or_else(|| RpcError::new(INVALID_PARAMS, "the request names no account"))?;
        let vault = p.vault.as_deref().ok_or_else(|| RpcError::new(INVALID_PARAMS, "the request names no vault id"))?;
        let settings = p.record.as_ref().map(|r| settings_of(Some(r))).transpose()?.unwrap_or_default();
        let contacts = self.negotiated.as_ref().is_some_and(|n| n.has(feature::VAULT_FAMILIES));
        let (mut host, dir) = self.session(endpoint, None);
        let job = retention::Prune { account, vault, settings: &settings, months: p.months, action: &p.action, now: now(), contacts };
        let done = retention::prune(&mut host, dir, &job).map_err(io_error)?;
        match done.first_error {
            Some(e) => Err(RpcError::new(INTERNAL_ERROR, format!("{} retired; {e}", done.retired))),
            None => serde_json::to_value(UsagePruned { retired: done.retired }).map_err(io_error),
        }
    }

    fn handle<R: Read, W: Write>(&mut self, endpoint: &mut Endpoint<R, W>, r: Request) -> Message {
        let outcome = match r.method.as_str() {
            methods::HELLO => self.hello(r.params),
            methods::PING | methods::TASKS_CANCEL => Ok(json!({})),
            methods::SYNC => self.sync(endpoint, r.params),
            methods::INVOKE => self.invoke(endpoint, r.params),
            methods::USAGE => serde_json::to_value(retention::usage(&self.data_dir)).map_err(io_error),
            methods::USAGE_CLEAR => self.usage_clear(r.params),
            methods::USAGE_PRUNE => self.usage_prune(endpoint, r.params),
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        match outcome {
            Ok(v) => Message::ok(r.id, v),
            Err(e) => Message::err(r.id, e),
        }
    }
}

/// Serve the host over `endpoint` until it closes the connection. `data_dir` is the add-on's own folder (the helper's working
/// directory, EXT-022): the only place this add-on writes (EXT-102).
pub fn serve<R: Read, W: Write>(endpoint: &mut Endpoint<R, W>, data_dir: &Path) -> Result<(), FrameError> {
    let mut server = Server { data_dir: data_dir.to_path_buf(), next_id: 1, cancelled: BTreeSet::new(), negotiated: None };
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
