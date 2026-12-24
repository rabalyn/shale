//! The helper's side of the protocol (EXT-106): `serve` reads the host's requests from an endpoint (stdio for the helper binary,
//! an in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `sync`, `invoke` (`check`,
//! `examples`, `preview`), `usage`, `usage/clear`, `usage/prune` and `tasks/cancel`. The loop, the hello, the ping and the cancel
//! are the SDK's (`shale_addon_sdk::serve`, EXT-251, EXT-254); this file answers the add-on's own methods. While a `sync` or a
//! `usage/prune` runs, the add-on's requests to the host (`http/request`, `vault/*`) go over the same endpoint through the SDK's
//! `Session`, so a `tasks/cancel` or a ping that arrives meanwhile is answered at once and a cancelled run stops at its next step (EXT-015).

use crate::account::{check, failure_text, AccountConfig};
use crate::client::Client;
use crate::clock::{now, Zone};
use crate::state;
use crate::sync::{self, Run, RunResult};
use crate::{query, retention};
use serde_json::{json, Value};
use shale_addon_sdk::error::{internal, invalid, result};
use shale_addon_sdk::hello::{hello as build_hello, V1_1};
use shale_addon_sdk::serve::{Addon, Conn};
use shale_addon_sdk::HostCalls;
use shale_source_protocol::framing::{FrameError, RpcError, INTERNAL_ERROR, INVALID_PARAMS};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, AccountRecord, DeviceState, Hello, InvokeParams, NeedsConfirm, PendingProposal, SyncCounts, SyncParams, SyncResult, UsageClear, UsagePrune, UsagePruned};
use std::io::{Read, Write};

/// The features the sync needs of the host: the layout proposal, the retirement, the state, the confirmation (EXT-094 to EXT-105).
/// `credential-stored` and `account-schema` are the host's own business; the add-on lists them with the others.
const NEEDED: [&str; 5] = [feature::VAULT_LAYOUT, feature::VAULT_RETIRE, feature::VAULT_STATE, feature::SYNC_CONFIRM, feature::DEVICE_STATE];

/// Our `ssp/hello`: protocol 1.0 and 1.1, the features of 1.1 (EXT-004).
pub fn hello() -> Hello {
    // the features of 1.1, and `sync-pending`: the proposals the host accepted and did not write are named in the sync params and proposed again (EXT-289)
    let mut features = feature::V1_1.to_vec();
    features.push(feature::SYNC_PENDING);
    // the state is kept by Shale (EXT-485)
    features.push(feature::DEVICE_STATE);
    build_hello(crate::ID, env!("CARGO_PKG_VERSION"), &state::sha256_hex(crate::MANIFEST), &V1_1, &features)
}

/// Whether the host speaks what the sync needs. A host that sent no `ssp/hello` (a test) is taken as it is.
fn check_features(conn: &Conn<'_>) -> Result<(), RpcError> {
    conn.require(&NEEDED, "this version of Shale does not speak what the Zammad add-on needs (protocol 1.1: layout notes, retirement, state, confirmation, device state)")
}

/// The settings the host sent in the account's record (EXT-104), or the reason there are none. The record holds no secret.
fn settings_of(record: Option<&AccountRecord>) -> Result<AccountConfig, RpcError> {
    let record = record.ok_or_else(|| RpcError::new(INVALID_PARAMS, "the request carries no `record` of the account"))?;
    Ok(AccountConfig::from_json(&serde_json::to_value(record).unwrap_or(Value::Null)))
}

/// What a run did, for the host to show as before (ZAM-035): counts and the rights the token lacked; no title and no name.
fn counts_of(r: &RunResult) -> SyncCounts {
    SyncCounts { new: r.new, changed: r.changed, unchanged: r.unchanged, gone: r.vanished, failed: r.failed, files: r.files, too_big: r.too_big, skipped: r.skipped, conflicts: r.conflicts, lacked: r.lacked.clone(), notes: vec![] }
}

/// A whole number of the params of an action.
fn number_of(params: &Value, key: &str) -> Option<u32> {
    params.get(key)?.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// The add-on as the SDK's loop sees it (EXT-251): its own folder and the methods it answers.
struct Zammad;

impl Addon for Zammad {
    fn hello(&self) -> Hello {
        hello()
    }

    fn handle(&mut self, conn: &mut Conn<'_>, method: &str, params: Value) -> Option<Result<Value, RpcError>> {
        Some(match method {
            methods::SYNC => self.sync(conn, params),
            methods::INVOKE => self.invoke(conn, params),
            methods::USAGE => self.usage(conn),
            methods::USAGE_CLEAR => self.usage_clear(conn, params),
            methods::USAGE_PRUNE => self.usage_prune(conn, params),
            _ => return None,
        })
    }
}

impl Zammad {
    fn sync(&self, conn: &mut Conn<'_>, params: Value) -> Result<Value, RpcError> {
        check_features(conn)?;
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
        let contacts = conn.has(feature::VAULT_FAMILIES) && conn.has(feature::VAULT_RETIRE);
        // the proposals the host accepted and did not write are proposed again, when the host speaks the feature that names them (EXT-289)
        let pending: &[PendingProposal] = if conn.has(feature::SYNC_PENDING) { &req.pending } else { &[] };
        let mut host = conn.session(Some(shale_source_protocol::sync_task_key(&account)));
        let done = sync::run(&mut host, &Run { account: &account, settings: &settings, vault: &vault, zone: &zone, confirmed: req.confirmed, manual: req.manual, now: now(), contacts, pending });
        if let Some(count) = done.ask {
            return result(&SyncResult { more: false, needs_confirm: Some(NeedsConfirm { count, what: Some("tickets".into()) }), counts: None });
        }
        // a run that failed still says what it did: the counts travel in the error's data
        let counts = serde_json::to_value(counts_of(&done)).ok();
        let failure = done.stopped.clone().or_else(|| done.failed_run().then(|| done.errors.join(" ")));
        if let Some(why) = failure {
            return Err(RpcError { code: INTERNAL_ERROR, message: why, data: counts });
        }
        result(&SyncResult { more: false, needs_confirm: None, counts: Some(counts_of(&done)) })
    }

    fn invoke(&self, conn: &mut Conn<'_>, params: Value) -> Result<Value, RpcError> {
        let p: InvokeParams = serde_json::from_value(params).map_err(invalid)?;
        // the account was removed (ZAM-010, EXT-104): what the add-on kept of it goes; the notes are the host's and stay
        if p.action == methods::ACCOUNT_REMOVED {
            check_features(conn)?;
            conn.session(None).device_state(&DeviceState::Forget { account: p.account })?;
            return Ok(json!({}));
        }
        let mut settings = settings_of(p.record.as_ref())?;
        // (the preview carries the global fetch window with it: the host sends it as a parameter of a row action, EXT-104)
        settings.horizon_months = number_of(&p.params, "horizon_months").filter(|m| (1..=shale_source_protocol::MAX_RETENTION_MONTHS).contains(m));
        let client = Client::new(&p.account, &settings.url).map_err(|e| RpcError::new(INTERNAL_ERROR, failure_text(&e)))?;
        let mut host = conn.session(None);
        let failed = |e: crate::client::Error| RpcError::new(INTERNAL_ERROR, failure_text(&e));
        match p.action.as_str() {
            // the check of the account: who the token is, whether it may read tickets (ZAM-002)
            "check" => {
                let got = check(&client, &mut host).map_err(failed)?;
                let mut v = serde_json::to_value(&got).map_err(internal)?;
                v["lines"] = json!(got.lines());
                Ok(v)
            }
            // the example queries, with the login of the token's user (ZAM-014)
            "examples" => {
                let me = client.me(&mut host).map_err(failed)?;
                let items: Vec<Value> = query::examples(&me.login).into_iter().map(|(name, text)| json!({"name": name, "text": text})).collect();
                // (`records` is what the host's button "Add an example" puts into the list of queries, one at a time, EXT-104)
                Ok(json!({"examples": items, "records": {"list": "queries", "items": items}}))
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

    fn usage(&self, conn: &mut Conn<'_>) -> Result<Value, RpcError> {
        check_features(conn)?;
        let mut host = conn.session(None);
        result(&retention::usage(&mut host).map_err(internal)?)
    }

    fn usage_clear(&self, conn: &mut Conn<'_>, params: Value) -> Result<Value, RpcError> {
        let p: UsageClear = serde_json::from_value(params).map_err(invalid)?;
        if p.id != retention::CACHE_ID {
            return Err(RpcError::new(INVALID_PARAMS, format!("{:?} is not a cache of this add-on", p.id)));
        }
        // the cache is the cursors: the next run of every account is a seed; what the add-on keeps as data stays
        check_features(conn)?;
        conn.session(None).device_state(&DeviceState::ClearCache)?;
        Ok(json!({}))
    }

    fn usage_prune(&self, conn: &mut Conn<'_>, params: Value) -> Result<Value, RpcError> {
        check_features(conn)?;
        let p: UsagePrune = serde_json::from_value(params).map_err(invalid)?;
        p.validate().map_err(invalid)?;
        if p.id != retention::CACHE_ID {
            return Err(RpcError::new(INVALID_PARAMS, format!("{:?} is not a cache of this add-on", p.id)));
        }
        let account = p.account.as_deref().ok_or_else(|| RpcError::new(INVALID_PARAMS, "the request names no account"))?;
        let vault = p.vault.as_deref().ok_or_else(|| RpcError::new(INVALID_PARAMS, "the request names no vault id"))?;
        let settings = p.record.as_ref().map(|r| settings_of(Some(r))).transpose()?.unwrap_or_default();
        let contacts = conn.has(feature::VAULT_FAMILIES);
        // (the key of the account's sync: a run and a retention of one account never overlap, and the host stops either with `tasks/cancel` when it leaves the vault, EXT-410)
        let mut host = conn.session(Some(shale_source_protocol::sync_task_key(account)));
        let job = retention::Prune { account, vault, settings: &settings, months: p.months, action: &p.action, now: now(), contacts };
        let done = retention::prune(&mut host, &job).map_err(internal)?;
        match done.first_error {
            Some(e) => Err(RpcError::new(INTERNAL_ERROR, format!("{} retired; {e}", done.retired))),
            None => result(&UsagePruned { retired: done.retired }),
        }
    }
}

/// Serve the host over `endpoint` until it closes the connection. `data_dir` is the add-on's own folder (the helper's working
/// directory, EXT-022): the only place this add-on writes (EXT-102).
pub fn serve<R: Read, W: Write>(endpoint: &mut Endpoint<R, W>) -> Result<(), FrameError> {
    shale_addon_sdk::serve::serve(endpoint, &mut Zammad)
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
