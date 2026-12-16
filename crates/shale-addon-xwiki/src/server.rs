//! The helper's side of the protocol (EXT-106, EXT-133, EXT-139): the add-on SDK's request loop (EXT-250) reads the host's requests from an endpoint (stdio for
//! the helper binary, an in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping` and `tasks/cancel`; this file answers `sink/check`,
//! `sink/describe` and `sink/push`. While a push runs, the add-on's requests to the host (`sink/entries`, `sink/open`, `http/request`) go over the same
//! endpoint through the SDK's session, which answers a `tasks/cancel` or a ping that arrives meanwhile at once, so a cancelled run stops at its next page (EXT-015).

use crate::{review, sink};
use serde_json::Value;
use sha2::{Digest, Sha256};
use shale_addon_sdk::error::{params, result};
use shale_addon_sdk::hello::{self, V1_1};
use shale_addon_sdk::serve::{Addon, Conn};
use shale_source_protocol::framing::{FrameError, RpcError};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{check_task_key, feature, push_task_key, Hello, SinkCheck, SinkDescribe, SinkPush, SinkReview, SINK_CHECK, SINK_DESCRIBE, SINK_PUSH, SINK_REVIEW};
use std::io::{Read, Write};

/// Our `ssp/hello`: protocol 1.0 and 1.1 and the features `sinks` and `http-read` (EXT-004, EXT-139).
pub fn hello() -> Hello {
    let hash: String = Sha256::digest(crate::MANIFEST.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    hello::hello(crate::ID, env!("CARGO_PKG_VERSION"), &hash, &V1_1, &[feature::SINKS, feature::SINK_HELD_BACK, feature::SINK_REVIEW, feature::HTTP_READ])
}

/// The XWiki add-on as the SDK's loop sees it: the three methods of a sink.
struct Xwiki;

/// Whether the host speaks the sinks (EXT-139). A host that sent no `ssp/hello` (a test) is taken as it is.
fn check_features(conn: &Conn<'_>) -> Result<(), RpcError> {
    conn.require(&[feature::SINKS], "this version of Shale does not speak the sinks: update the add-on and Shale together")
}

fn push(conn: &mut Conn<'_>, p: Value) -> Result<Value, RpcError> {
    check_features(conn)?;
    let p: SinkPush = params(p)?;
    p.validate().map_err(shale_addon_sdk::error::invalid)?;
    let mut host = conn.session(Some(push_task_key(crate::ID, &p.sink)));
    result(&sink::push(&mut host, &p))
}

/// `sink/review` (EXT-320): read-only, the same session and the same sandbox as a push; the answer carries texts of the XWiki, which the host checks (EXT-322).
fn review(conn: &mut Conn<'_>, p: Value) -> Result<Value, RpcError> {
    conn.require(&[feature::SINKS, feature::SINK_REVIEW], "this version of Shale does not ask for a review: update the add-on and Shale together")?;
    let p: SinkReview = params(p)?;
    p.validate().map_err(shale_addon_sdk::error::invalid)?;
    let mut host = conn.session(Some(push_task_key(crate::ID, &p.sink)));
    result(&review::review(&mut host, &p))
}

fn check(conn: &mut Conn<'_>, p: Value) -> Result<Value, RpcError> {
    check_features(conn)?;
    let c: SinkCheck = params(p)?;
    let mut host = conn.session(Some(check_task_key(crate::ID, &c.sink)));
    result(&sink::check(&mut host, &c))
}

/// `sink/describe` (EXT-150): answered from the settings alone, with no request to the host.
fn describe(conn: &Conn<'_>, p: Value) -> Result<Value, RpcError> {
    check_features(conn)?;
    let d: SinkDescribe = params(p)?;
    result(&sink::describe(&d))
}

impl Addon for Xwiki {
    fn hello(&self) -> Hello {
        hello()
    }

    fn handle(&mut self, conn: &mut Conn<'_>, method: &str, p: Value) -> Option<Result<Value, RpcError>> {
        Some(match method {
            SINK_PUSH => push(conn, p),
            SINK_REVIEW => review(conn, p),
            SINK_CHECK => check(conn, p),
            SINK_DESCRIBE => describe(conn, p),
            _ => return None,
        })
    }
}

/// Serve the host over `endpoint` until it closes the connection.
pub fn serve<R: Read, W: Write>(endpoint: &mut Endpoint<R, W>) -> Result<(), FrameError> {
    shale_addon_sdk::serve::serve(endpoint, &mut Xwiki)
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
