//! The helper's side of the protocol: `serve` reads the host's requests on the SDK's threaded loop (EXT-251), so a slow server never
//! holds up the next request, and answers `invoke` (`account`, `check`, `account_removed`), `lists/overview`, `lists/read`,
//! `lists/look` and `lists/write`. Every answer is checked with the protocol's own `validate` before it goes out.
//!
//! The host sends `invoke` with the action `account` and the account's record (EXT-104: the settings and the address, never the token)
//! before the requests for the lists. Taking a record sends no web request.

use crate::account::AccountConfig;
use crate::net::{Net, OutboxNet};
use crate::{check, lists, read, write};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use shale_addon_sdk::error::{internal, invalid, params as read_params, result};
use shale_addon_sdk::hello::hello as build_hello;
use shale_addon_sdk::texts::key;
use shale_addon_sdk::threaded::{self, Call, Handled, Options, Service};
use shale_source_protocol::framing::RpcError;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, AccountRecord, Hello, InvokeParams, ListsChangeParams, ListsOverviewParams, ListsReadParams, ProtocolVersion, Text};
use shale_source_protocol::{LISTS_LOOK, LISTS_OVERVIEW, LISTS_READ, LISTS_WRITE};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};

/// Our `ssp/hello`: protocol 1.0 to 1.3, the stored credential, the account's record, the shared lists, changing them, texts as keys
/// and big answers in chunks (KOW-006, KOW-012, KOW-024).
pub fn hello() -> Hello {
    let versions = [ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2, ProtocolVersion::V1_3];
    let features = [feature::CREDENTIAL_STORED, feature::ACCOUNT_SCHEMA, feature::SHARED_LISTS, feature::SHARED_LISTS_WRITE, feature::TEXTS, feature::HTTP_READ];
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

/// An account as the host last told it: its record, and what was read from it.
struct Kept {
    record: AccountRecord,
    config: Arc<AccountConfig>,
}

/// The add-on as the SDK's threaded loop sees it: the accounts the host told it of, in memory only.
#[derive(Default)]
pub struct KitchenOwlService {
    accounts: Mutex<HashMap<String, Kept>>,
}

impl KitchenOwlService {
    fn accounts(&self) -> MutexGuard<'_, HashMap<String, Kept>> {
        self.accounts.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn account(&self, id: &str) -> Result<Arc<AccountConfig>, RpcError> {
        self.accounts().get(id).map(|kept| kept.config.clone()).ok_or_else(|| invalid("the add-on was not told of this account"))
    }

    /// Keeps the record of an account. It comes before every request, so the one already kept is left as it is. A new one replaces it
    /// in one step. A record whose address cannot be used leaves no account behind.
    fn keep(&self, id: &str, record: &AccountRecord) -> Result<Value, RpcError> {
        let mut accounts = self.accounts();
        if accounts.get(id).is_some_and(|kept| kept.record == *record) {
            return Ok(json!({}));
        }
        match AccountConfig::from_record(id, record) {
            Some(config) => {
                accounts.insert(id.to_string(), Kept { record: record.clone(), config: Arc::new(config) });
                Ok(json!({}))
            }
            None => {
                accounts.remove(id);
                Err(invalid("the address of the account cannot be used"))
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
            "check" => {
                let lines: Vec<Text> = match AccountConfig::from_record(&p.account, record) {
                    Some(account) => check::run(net, &account),
                    None => vec![key("check-address").into()],
                };
                Ok(json!({ "lines": lines }))
            }
            other => Err(invalid(format!("no action {other:?}"))),
        }
    }

    /// The answer to a request, or `Unknown` when it is none of the add-on's.
    pub fn dispatch(&self, net: &dyn Net, method: &str, params: Value) -> Handled {
        Handled::Answer(match method {
            methods::INVOKE => self.invoke(net, params),
            LISTS_OVERVIEW => typed(params, |p: ListsOverviewParams| Ok(lists::overview(net, &*self.account(&p.account)?))),
            LISTS_READ => typed(params, |p: ListsReadParams| Ok(read::read(net, &*self.account(&p.account)?, &p.lists))),
            LISTS_LOOK => typed(params, |p: ListsChangeParams| Ok(write::look(net, &*self.account(&p.account)?, &p.change))),
            LISTS_WRITE => typed(params, |p: ListsChangeParams| Ok(write::write(net, &*self.account(&p.account)?, &p.change))),
            _ => return Handled::Unknown,
        })
    }
}

impl Service for KitchenOwlService {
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
    let options = Options { thread_name: "kitchenowl-request".into(), stack_size: None };
    threaded::serve(reader, &out, &Arc::new(KitchenOwlService::default()), &options);
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
