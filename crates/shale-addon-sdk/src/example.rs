//! A tiny add-on, `demo`, for the tests of the SDK (EXT-251, EXT-252): it shows what an add-on writes (its handlers and its hello) and is what the
//! conformance kit runs against.

use crate::error::{invalid, params, result};
use crate::hello::{hello, V1_1};
use crate::host::{Host, HostCalls};
use crate::retry::{Retry, RetryPolicy};
use crate::serve::{Addon, Conn};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shale_source_protocol::framing::RpcError;
use shale_source_protocol::{feature, sync_task_key, Header, Hello, HttpRequest, TaskProgress};

pub const ID: &str = "demo";
pub const VERSION: &str = "0.0.1";

#[derive(Deserialize)]
struct Fetch {
    account: String,
    urls: Vec<String>,
}

#[derive(Serialize)]
struct Fetched {
    fetched: usize,
    stopped: bool,
}

pub struct Demo;

fn get(account: &str, url: &str) -> HttpRequest {
    HttpRequest {
        account: account.into(),
        method: "GET".into(),
        url: url.into(),
        headers: vec![Header { name: "Accept".into(), value: "*/*".into() }],
        body: None,
        follow: true,
        to_blob: false,
        from_input: None,
        from_output: None,
        tail_bytes: None,
    }
}

/// One request, tried again after a 429 as the retry policy says; the number of retries made, or the error.
pub fn get_with_retry(host: &mut dyn Host, req: &HttpRequest) -> Result<u32, RpcError> {
    let mut retry = Retry::new(RetryPolicy { retries: 3, ..RetryPolicy::DEFAULT });
    loop {
        let answer = host.http_request(req)?;
        if answer.status != 429 {
            return Ok(retry.attempts());
        }
        let after = answer.headers.iter().find(|h| h.name.eq_ignore_ascii_case("retry-after")).map(|h| h.value.clone());
        if !retry.wait(host, after.as_deref()) {
            return Err(RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "the server is too busy"));
        }
    }
}

impl Addon for Demo {
    fn hello(&self) -> Hello {
        hello(ID, VERSION, "", &V1_1, &[feature::SINKS])
    }

    fn handle(&mut self, conn: &mut Conn<'_>, method: &str, p: Value) -> Option<Result<Value, RpcError>> {
        Some(match method {
            "echo" => Ok(p),
            "needs-sinks" => conn.require(&[feature::SINKS], "the host does not speak the sinks").map(|()| Value::Bool(true)),
            "fetch" => (|| {
                let req: Fetch = params(p)?;
                if req.urls.is_empty() {
                    return Err(invalid("no urls"));
                }
                let mut host = conn.session(Some(sync_task_key(&req.account)));
                let mut fetched = 0;
                for url in &req.urls {
                    if host.cancelled() {
                        return result(&Fetched { fetched, stopped: true });
                    }
                    host.http_request(&get(&req.account, url))?;
                    fetched += 1;
                    host.progress(&TaskProgress { key: sync_task_key(&req.account), label: "Fetching".into(), step: Some(url.clone()), cancellable: true });
                }
                result(&Fetched { fetched, stopped: host.cancelled() })
            })(),
            "retrying" => (|| {
                let req: Fetch = params(p)?;
                let mut host = conn.session(None);
                let retries = get_with_retry(&mut host, &get(&req.account, &req.urls[0]))?;
                Ok(Value::from(retries))
            })(),
            _ => return None,
        })
    }
}
