//! The helper's side of the protocol: `serve` reads the host's requests on the SDK's threaded loop (EXT-251), so a slow Immich never
//! holds up the next request, and answers `invoke` (`account`, `check`, `account_removed`), `link/search`, `link/card`, `link/file` and
//! `link/picture`. Every answer is checked with the protocol's own `validate` before it goes out.
//!
//! The host sends `invoke` with the action `account` and the account's record (EXT-104: the settings and the address, never the key)
//! before every link request, as for the forge add-on (FRG-114). Taking a record sends no web request.

use crate::account::AccountConfig;
use crate::net::{Net, OutboxNet};
use crate::{card, check, file, search};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use shale_addon_sdk::error::{internal, invalid, params as read_params, result};
use shale_addon_sdk::hello::hello as build_hello;
use shale_addon_sdk::threaded::{self, Call, Handled, Options, Service};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, AccountRecord, Hello, InvokeParams, LinkCardParams, LinkFileParams, LinkPictureParams, LinkSearchParams, ProtocolVersion};
use shale_source_protocol::{LINK_CARD, LINK_FILE, LINK_PICTURE, LINK_SEARCH};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};

/// Our `ssp/hello`: protocol 1.0 to 1.3, the stored credential, the account's record, the link source (EXT-430) with its small pictures
/// (EXT-457) and files into the host's spool (EXT-101).
pub fn hello() -> Hello {
    let versions = [ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2, ProtocolVersion::V1_3];
    let features = [feature::CREDENTIAL_STORED, feature::ACCOUNT_SCHEMA, feature::LINK_SOURCE, feature::LINK_PICTURE, feature::LINK_MORE, feature::HTTP_BLOB];
    build_hello(crate::ID, env!("CARGO_PKG_VERSION"), "", &versions, &features)
}

/// A request of the host: its params read and checked, the work done, the answer checked and written as JSON.
fn typed<P: DeserializeOwned + Validate, A: Serialize + Validate>(params: Value, work: impl FnOnce(P) -> Result<A, RpcError>) -> Result<Value, RpcError> {
    let p: P = read_params(params)?;
    p.validate().map_err(invalid)?;
    let answer = work(p)?;
    answer.validate().map_err(internal)?;
    result(&answer)
}

fn failed(words: String) -> RpcError {
    RpcError::new(INTERNAL_ERROR, words)
}

/// An account as the host last told it: its record, and what was read from it.
struct Kept {
    record: AccountRecord,
    config: Arc<AccountConfig>,
}

/// The add-on as the SDK's threaded loop sees it: the accounts the host told it of, in memory only.
#[derive(Default)]
pub struct ImmichService {
    accounts: Mutex<HashMap<String, Kept>>,
}

impl ImmichService {
    fn accounts(&self) -> MutexGuard<'_, HashMap<String, Kept>> {
        self.accounts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn account(&self, id: &str) -> Result<Arc<AccountConfig>, RpcError> {
        self.accounts().get(id).map(|kept| kept.config.clone()).ok_or_else(|| invalid("The Immich add-on was not told of this account."))
    }

    /// Keeps the record of an account. It comes before every link request, so the one already kept is left as it is. A new one replaces
    /// it in one step, so a request beside it always finds one. A record whose address cannot be used leaves no account behind.
    fn keep(&self, id: &str, record: &AccountRecord) -> Result<Value, RpcError> {
        let mut accounts = self.accounts();
        if accounts.get(id).is_some_and(|kept| kept.record == *record) {
            return Ok(json!({}));
        }
        match AccountConfig::from_record(id, record) {
            Ok(config) => {
                accounts.insert(id.to_string(), Kept { record: record.clone(), config: Arc::new(config) });
                Ok(json!({}))
            }
            Err(why) => {
                accounts.remove(id);
                Err(failed(why))
            }
        }
    }

    fn invoke(&self, net: &dyn Net, params: Value) -> Result<Value, RpcError> {
        let p: InvokeParams = read_params(params)?;
        if p.action == methods::ACCOUNT_REMOVED {
            self.accounts().remove(&p.account);
            return Ok(json!({}));
        }
        let record = p.record.as_ref().ok_or_else(|| invalid("the request carries no `record` of the account"))?;
        match p.action.as_str() {
            "account" => self.keep(&p.account, record),
            // the values of the form, which need not be saved: they are not kept
            "check" => check::run(net, &AccountConfig::from_record(&p.account, record).map_err(failed)?).map_err(failed),
            other => Err(invalid(format!("no action {other:?}"))),
        }
    }

    /// The answer to a request, or `Unknown` when it is none of the add-on's.
    pub fn dispatch(&self, net: &dyn Net, method: &str, params: Value) -> Handled {
        Handled::Answer(match method {
            methods::INVOKE => self.invoke(net, params),
            LINK_SEARCH => typed(params, |p: LinkSearchParams| {
                let account = self.account(&p.account)?;
                search::run(net, &account, &p.query, p.limit as usize, p.cursor.as_deref()).map_err(failed)
            }),
            LINK_CARD => typed(params, |p: LinkCardParams| {
                let account = self.account(&p.account)?;
                card::run(net, &account, &p.url).map_err(failed)
            }),
            LINK_FILE => typed(params, |p: LinkFileParams| {
                let account = self.account(&p.account)?;
                file::run(net, &account, &p.url, &p.variant)
            }),
            LINK_PICTURE => typed(params, |p: LinkPictureParams| {
                let account = self.account(&p.account)?;
                file::picture(net, &account, &p.url)
            }),
            _ => return Handled::Unknown,
        })
    }
}

impl Service for ImmichService {
    fn hello(&self) -> Hello {
        hello()
    }

    fn handle(&self, call: Call) -> Handled {
        self.dispatch(&OutboxNet(&call.out), &call.method, call.params)
    }
}

/// Serves the host until it closes the connection. `reader` and `writer` are the helper's stdin and stdout, or the ends of a pipe.
pub fn serve<R: Read, W: Write + Send + 'static>(reader: R, writer: W) {
    let out = Arc::new(threaded::Outbox::new(Box::new(writer)));
    let options = Options { thread_name: "immich-request".into(), stack_size: None };
    threaded::serve(reader, &out, &Arc::new(ImmichService::default()), &options);
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
