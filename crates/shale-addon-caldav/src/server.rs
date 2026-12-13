//! The helper's side of the protocol (EXT-197): `serve` reads the host's requests from an endpoint (stdio for the helper binary, an
//! in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `sync`, `invoke` (`check`, `collections`, `put`,
//! `delete`, `account_removed`), `usage`, `usage/clear` and `tasks/cancel`. The loop, the hello exchange, the ping, the cancelling and the
//! calls to the host are the add-on SDK's (#1269, EXT-254): while a request runs, the add-on's requests to the host (`http/request`,
//! `http/read`) go over the same endpoint, so a `tasks/cancel` or a ping that arrives meanwhile is answered at once and a cancelled run
//! stops at its next request (EXT-015). What is here is what is CalDAV's: its hello and its methods.
//!
//! The add-on keeps nothing between two requests: the tags of a calendar travel in the sync token the host stores (`sync.rs`), the
//! account in the record the host sends, the login in the host.

use crate::account::Settings;
use crate::discover::{discover, Found};
use crate::http::{same_server, Dav};
use crate::sync::{sync_calendar, Run};
use crate::write;
use serde_json::{json, Value};
use shale_addon_sdk::error::{internal, invalid, params, result};
use shale_addon_sdk::hello::{hello as sdk_hello, V1_1};
use shale_addon_sdk::serve::{Addon, Conn};
use shale_source_protocol::framing::{FrameError, RpcError, INVALID_PARAMS};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{
    feature, methods, Collection, CollectionCaps, CollectionKind, CollectionsResult, Counts, DeleteParams, Hello, InvokeParams, PutParams, SyncCounts, SyncParams, SyncResult, ACTION_COLLECTIONS, ACTION_DELETE, ACTION_PUT,
};
use std::io::{Read, Write};

/// The collection name of a run of an account's schedule, which names no calendar (EXT-105).
const ALL_COLLECTIONS: &str = "*";

/// The features the add-on needs of the host (EXT-192): the versions of items, the writes, the discovery of collections.
const NEEDED: [&str; 3] = [feature::ITEM_VERSIONS, feature::ITEM_WRITE, feature::COLLECTION_DISCOVERY];

/// Our `ssp/hello`: protocol 1.0 and 1.1, the features of the add-on (EXT-004).
pub fn hello() -> Hello {
    let features = [feature::CREDENTIAL_STORED, feature::HTTP_READ, feature::ACCOUNT_SCHEMA, feature::ITEM_VERSIONS, feature::ITEM_WRITE, feature::COLLECTION_DISCOVERY];
    sdk_hello(crate::ID, env!("CARGO_PKG_VERSION"), &manifest_hash(), &V1_1, &features)
}

/// A fingerprint of the manifest the helper is built with: the host sees when it changed (EXT-004).
fn manifest_hash() -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(crate::MANIFEST.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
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

/// Whether the host speaks what the add-on needs. A host that sent no `ssp/hello` (a test) is taken as it is.
fn check_features(conn: &Conn<'_>) -> Result<(), RpcError> {
    conn.require(&NEEDED, "this version of Shale does not speak what the CalDAV add-on needs (item versions, writes with a version, discovery of calendars)")
}

fn sync_request(conn: &mut Conn<'_>, p: Value) -> Result<Value, RpcError> {
    check_features(conn)?;
    let req: SyncParams = params(p)?;
    req.validate().map_err(invalid)?;
    // the calendars are loaded one by one by the calendar store (its own timer and its reload), each with its token: a run of the
    // account's schedule, which names no calendar, has nothing to do and answers at once, asking nothing of the server (EXT-197)
    if req.collection == ALL_COLLECTIONS {
        return result(&SyncResult { more: false, needs_confirm: None, counts: Some(SyncCounts::default()) });
    }
    let settings = Settings::of(req.record.as_ref()).map_err(invalid)?;
    if !same_server(&req.collection, &settings.entered) {
        return Err(invalid(crate::http::OTHER_SERVER));
    }
    let dav = Dav::new(&req.account);
    let mut host = conn.session(Some(shale_source_protocol::sync_task_key(&req.account)));
    let run = Run { account: &req.account, calendar: &req.collection, token: req.token.as_deref(), manual: req.manual, now: now() };
    let total = sync_calendar(&dav, &mut host, &run).map_err(internal)?;
    let counts = SyncCounts { new: total.upserts, unchanged: u32::from(total.unchanged), gone: total.deletes, failed: total.failed, too_big: total.too_big, ..SyncCounts::default() };
    result(&SyncResult { more: false, needs_confirm: None, counts: Some(counts) })
}

fn invoke_request(conn: &mut Conn<'_>, p: Value) -> Result<Value, RpcError> {
    let p: InvokeParams = params(p)?;
    // the account was removed (EXT-104): the add-on kept nothing of it
    if p.action == methods::ACCOUNT_REMOVED {
        return Ok(json!({}));
    }
    check_features(conn)?;
    let dav = Dav::new(&p.account);
    let mut host = conn.session(None);
    match p.action.as_str() {
        // the check of the account (CAL-019): the calendars the server offers, or what is wrong in words
        "check" => {
            let settings = Settings::of(p.record.as_ref()).map_err(invalid)?;
            let found = discover(&dav, &mut host, &settings.entered).map_err(internal)?;
            Ok(json!({"calendars": found.len(), "lines": check_lines(&found), "summary": check_lines(&found).join("\n")}))
        }
        ACTION_COLLECTIONS => {
            let settings = Settings::of(p.record.as_ref()).map_err(invalid)?;
            let found = discover(&dav, &mut host, &settings.entered).map_err(internal)?;
            result(&CollectionsResult { collections: collections_of(&p.account, &found) })
        }
        ACTION_PUT => {
            let put: PutParams = params(p.params)?;
            put.validate().map_err(invalid)?;
            result(&write::put(&dav, &mut host, &put).map_err(internal)?)
        }
        ACTION_DELETE => {
            let delete: DeleteParams = params(p.params)?;
            delete.validate().map_err(invalid)?;
            result(&write::delete(&dav, &mut host, &delete).map_err(internal)?)
        }
        other => Err(RpcError::new(INVALID_PARAMS, format!("no action {other:?}"))),
    }
}

/// CalDAV as the SDK's loop sees it: its hello and its methods.
struct CalDav;

impl Addon for CalDav {
    fn hello(&self) -> Hello {
        hello()
    }

    fn handle(&mut self, conn: &mut Conn<'_>, method: &str, p: Value) -> Option<Result<Value, RpcError>> {
        Some(match method {
            methods::SYNC => sync_request(conn, p),
            methods::INVOKE => invoke_request(conn, p),
            methods::USAGE_CLEAR => Ok(json!({})),
            // no cache of its own
            methods::USAGE => Ok(json!([])),
            _ => return None,
        })
    }
}

/// Serve the host over `endpoint` until it closes the connection.
pub fn serve<R: Read, W: Write>(endpoint: &mut Endpoint<R, W>) -> Result<(), FrameError> {
    shale_addon_sdk::serve::serve(endpoint, &mut CalDav)
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
