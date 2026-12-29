//! The helper's side of the protocol (FRG-100, EXT-300 to EXT-304): `serve` reads the host's requests from a pipe (stdio for the helper binary, an in-process pipe for tests,
//! EXT-008) on the SDK's threaded loop, so a read that waits for a forge never holds up the next request, and answers `ssp/hello`, `ssp/ping` and `tasks/cancel` (the SDK's),
//! `sync` (the index of the followed repositories, `sync.rs`), `invoke` (`account`, `check`, `follow`, `account_removed`) and the forge requests `forge/repos`, `forge/list`, `forge/item`, `forge/comments`, `forge/runs`, `forge/statuses`,
//! `forge/search`, `forge/view`, `forge/act` and `forge/act_lookup`. Every answer is checked with the protocol's own `validate` before it goes out, so a forge's odd data is an error here, not a
//! refused message at the host.
//!
//! The host sends `invoke` with the action `account` and the account's record (EXT-104: the settings, never the token) when it starts and whenever the account changes,
//! before the first forge request of that account; "Check the account" sends the record of the form with `check`.

use crate::account::AccountConfig;
use crate::cache::Limits;
use crate::clock::SystemClock;
use crate::engine::{Config, Engine};
use crate::error::ForgeError;
use crate::exec::{Exec, MAX_IN_FLIGHT};
use crate::follow::FollowRequest;
use crate::net::{Net, OutboxNet};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use shale_addon_sdk::error::{internal, invalid, params as read_params, result};
use shale_addon_sdk::hello::hello as build_hello;
use shale_addon_sdk::threaded::{self, Call, Handled, Options, Service};
use shale_source_protocol::framing::RpcError;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{
    feature, methods, sync_task_key, ForgeAck, ForgeActAnswer, ForgeActLookupParams, ForgeActParams, ForgeActResult, ForgeCommentsParams, ForgeItemParams, ForgeJobLogParams, ForgeListParams, ForgeReposParams, ForgeRunParams,
    ForgeRunsParams, ForgeSearchParams, ForgeStatusesParams, ForgeViewParams, Hello, InvokeParams, ProtocolVersion, SyncParams, FORGE_ACT, FORGE_ACT_LOOKUP, FORGE_COMMENTS, FORGE_ITEM, FORGE_JOB_LOG, FORGE_LIST, FORGE_REPOS, FORGE_RUN,
    FORGE_RUNS, FORGE_SEARCH, FORGE_STATUSES, FORGE_VIEW,
};
use std::io::{Read, Write};
use std::sync::Arc;

/// Our `ssp/hello`: protocol 1.0 to 1.3 and the features the add-on needs of the host: the stored credential, the account's record, the forge itself, the layout notes of Follow and the counts of a sync (EXT-004).
pub fn hello() -> Hello {
    let versions = [ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2, ProtocolVersion::V1_3];
    build_hello(crate::ID, env!("CARGO_PKG_VERSION"), "", &versions, &[feature::CREDENTIAL_STORED, feature::ACCOUNT_SCHEMA, feature::FORGE, feature::HTTP_READ, feature::HTTP_TAIL, feature::VAULT_LAYOUT, feature::SYNC_CONFIRM])
}

/// A request of the host: its params read and checked, the work done, the answer checked and written as JSON.
fn typed<P: DeserializeOwned + Validate, A: Serialize + Validate>(params: Value, work: impl FnOnce(P) -> Result<A, ForgeError>) -> Result<Value, RpcError> {
    let p: P = read_params(params)?;
    p.validate().map_err(invalid)?;
    let answer = work(p)?;
    answer.validate().map_err(internal)?;
    result(&answer)
}

/// The add-on as the SDK's threaded loop sees it.
pub struct ForgeService {
    engine: Arc<Engine>,
}

impl ForgeService {
    pub fn new(engine: Arc<Engine>) -> ForgeService {
        ForgeService { engine }
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    /// The account of an `invoke` that carries a record: its settings are kept for the requests that follow.
    fn open(&self, p: &InvokeParams) -> Result<(), RpcError> {
        let record = p.record.as_ref().ok_or_else(|| invalid("the request carries no `record` of the account"))?;
        self.engine.set_account(AccountConfig::from_record(&p.account, record)?);
        Ok(())
    }

    /// `forge/view`: what is on screen now (FRG-106).
    fn view(&self, params: Value) -> Result<Value, RpcError> {
        let p: ForgeViewParams = read_params(params)?;
        p.validate().map_err(invalid)?;
        self.engine.set_view(p.visible);
        result(&ForgeAck {})
    }

    /// `forge/act` (FRG-188): the host treats every error of the request as "not sure", so everything that is certain to have sent nothing is a typed `Refused` answer and not
    /// an error: params that do not parse, an action the protocol's check refuses, the write gate, an account that is not described.
    fn act(&self, net: &Arc<dyn Net>, params: Value) -> Result<Value, RpcError> {
        let refused = |why: String| ForgeActResult::Refused { message: crate::sanitize::line(&format!("The write was not understood: {why}. Nothing was written."), shale_source_protocol::MAX_FORGE_MESSAGE) };
        let outcome = match read_params::<ForgeActParams>(params) {
            Err(e) => refused(e.message),
            Ok(p) => match p.validate() {
                Err(e) => refused(e.to_string()),
                Ok(()) => self.engine.act(net, &p.account, &p.action),
            },
        };
        let answer = ForgeActAnswer { result: outcome };
        answer.validate().map_err(internal)?;
        result(&answer)
    }

    /// `sync` of the collection `*` (FRG-201): the index of the followed repositories. `cancelled` says whether the task `sync:<account>` was cancelled (`tasks/cancel`).
    fn sync(&self, net: &Arc<dyn Net>, params: Value, cancelled: &dyn Fn(&str) -> bool) -> Result<Value, RpcError> {
        let p: SyncParams = read_params(params)?;
        p.validate().map_err(invalid)?;
        if p.collection != crate::index::ALL {
            return Err(invalid(format!("the forge add-on syncs the collection {:?} only", crate::index::ALL)));
        }
        let key = sync_task_key(&p.account);
        let answer = crate::sync::run(&self.engine, &**net, &p, &|| cancelled(&key))?;
        answer.validate().map_err(internal)?;
        result(&answer)
    }

    fn invoke(&self, net: &Arc<dyn Net>, params: Value) -> Result<Value, RpcError> {
        let p: InvokeParams = read_params(params)?;
        match p.action.as_str() {
            "account" => {
                self.open(&p)?;
                Ok(json!({}))
            }
            // the account was removed (FRG-010): what the add-on kept of it goes
            methods::ACCOUNT_REMOVED => {
                self.engine.forget_account(&p.account);
                Ok(json!({}))
            }
            "check" => {
                self.open(&p)?;
                let checked = self.engine.check(&**net, &p.account)?;
                Ok(json!({"login": checked.login, "name": checked.name, "lines": checked.lines, "summary": checked.lines.join(" ")}))
            }
            // Follow (FRG-203): the note of one item, after a click; the host's layout merge writes it
            "follow" => {
                let request: FollowRequest = serde_json::from_value(p.params.clone()).map_err(|e| invalid(format!("the params of `follow` are not an item: {e}")))?;
                if p.record.is_some() {
                    self.open(&p)?;
                }
                let done = crate::follow::run(&self.engine, &**net, &p.account, &request)?;
                Ok(json!({"forge_id": done.forge_id, "status": done.status.as_str()}))
            }
            other => Err(invalid(format!("no action {other:?}"))),
        }
    }

    /// The answer to a request, or `Unknown` when it is none of the add-on's.
    pub fn dispatch(&self, net: &Arc<dyn Net>, method: &str, params: Value) -> Handled {
        let e = &self.engine;
        Handled::Answer(match method {
            methods::INVOKE => self.invoke(net, params),
            shale_source_protocol::FORGE_BRANCHES => typed(params, |p| e.branches(net, p)),
            FORGE_REPOS => typed(params, |p: ForgeReposParams| e.repos(net, p)),
            FORGE_LIST => typed(params, |p: ForgeListParams| e.list(net, p)),
            FORGE_ITEM => typed(params, |p: ForgeItemParams| e.item(net, p)),
            FORGE_COMMENTS => typed(params, |p: ForgeCommentsParams| e.comments(net, p)),
            FORGE_RUNS => typed(params, |p: ForgeRunsParams| e.runs(net, p)),
            FORGE_RUN => typed(params, |p: ForgeRunParams| e.run(net, p)),
            FORGE_STATUSES => typed(params, |p: ForgeStatusesParams| e.statuses(net, p)),
            FORGE_SEARCH => typed(params, |p: ForgeSearchParams| e.search(net, p)),
            FORGE_VIEW => self.view(params),
            FORGE_ACT => self.act(net, params),
            FORGE_ACT_LOOKUP => typed(params, |p: ForgeActLookupParams| e.act_lookup(net, &p.account, &p.action, &p.since)),
            FORGE_JOB_LOG => typed(params, |p: ForgeJobLogParams| e.job_log(net, &p)),
            methods::SYNC => self.sync(net, params, &|_| false),
            _ => return Handled::Unknown,
        })
    }
}

impl Service for ForgeService {
    fn hello(&self) -> Hello {
        hello()
    }

    fn handle(&self, call: Call) -> Handled {
        let net: Arc<dyn Net> = Arc::new(OutboxNet(Arc::clone(&call.out)));
        // a sync can be cancelled: it asks the outbox before each of its requests
        if call.method == methods::SYNC {
            let out = Arc::clone(&call.out);
            if let Some(account) = call.params.get("account").and_then(Value::as_str) {
                // (a cancel from before this run does not stop it)
                out.clear_cancel(&sync_task_key(account));
            }
            return Handled::Answer(self.sync(&net, call.params, &|key| out.is_cancelled(key)));
        }
        self.dispatch(&net, &call.method, call.params)
    }
}

/// Serves the host over `reader` and `writer` with the engine given, until the host closes the connection (tests give a manual executor and a clock of their own).
pub fn serve_with<R: Read + Send + 'static, W: Write + Send + 'static>(reader: R, writer: W, engine: Arc<Engine>) {
    let out = Arc::new(threaded::Outbox::new(Box::new(writer)));
    let service = Arc::new(ForgeService::new(engine));
    let options = Options { thread_name: "forge-request".into(), stack_size: None };
    threaded::serve(reader, &out, &service, &options);
}

/// Serves the host until it closes the connection. `reader` and `writer` are the helper's stdin and stdout, or the ends of an in-process pipe. The helper keeps nothing
/// on disk: its cache is in memory.
pub fn serve<R: Read + Send + 'static, W: Write + Send + 'static>(reader: R, writer: W) -> Result<(), String> {
    let engine = Engine::new(Config { clock: Arc::new(SystemClock), exec: Exec::threads(MAX_IN_FLIGHT), limits: Limits::default() });
    serve_with(reader, writer, engine);
    Ok(())
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
