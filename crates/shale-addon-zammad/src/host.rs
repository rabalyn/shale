//! What the add-on needs of the host (EXT-106): the add-on never opens a connection or a file of the vault. Everything
//! it does outside its own data folder is a request to the host, so the logic is written against this trait: the helper
//! binds it to the protocol on stdio (`server.rs`), the tests to a fake host (`fake_host.rs`, EXT-109).

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use std::time::Duration;

/// The host as the add-on sees it.
pub trait Host {
    /// A request to the host (`http/request`, `vault/propose`, `vault/list`, `vault/retire`, `vault/state`) and its
    /// answer.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError>;

    /// A notification to the host (`progress`); nothing comes back.
    fn notify(&mut self, method: &str, params: Value);

    /// The person ended the running task (`tasks/cancel`, EXT-015).
    fn cancelled(&mut self) -> bool;

    /// Wait between two tries of a request (ZAM-006); the tests do not wait.
    fn wait(&mut self, duration: Duration);
}

/// A typed request: `params` as JSON, the answer read as `R`.
pub fn request<R: DeserializeOwned>(host: &mut dyn Host, method: &str, params: &impl Serialize) -> Result<R, RpcError> {
    let params = serde_json::to_value(params).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("{method}: {e}")))?;
    let answer = host.call(method, params)?;
    serde_json::from_value(answer).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("{method}: the answer is not what the protocol says ({e})")))
}

/// A typed notification.
pub fn notify(host: &mut dyn Host, method: &str, params: &impl Serialize) {
    if let Ok(params) = serde_json::to_value(params) {
        host.notify(method, params);
    }
}
