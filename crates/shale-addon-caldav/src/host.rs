//! What the add-on needs of the host (EXT-197): the add-on never opens a connection or a file. Everything it does outside its own
//! process is a request to the host, so the logic is written against this trait: the helper binds it to the protocol on stdio
//! (`server.rs`), the tests to a fake host (`fake_host.rs`, EXT-198).

use serde_json::Value;
use shale_source_protocol::framing::RpcError;

/// The host as the add-on sees it.
pub trait Host {
    /// A request to the host (`http/request`, `http/read`) and its answer.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError>;

    /// A notification to the host (`changes`, `progress`); nothing comes back.
    fn notify(&mut self, method: &str, params: Value);

    /// The person ended the running task (`tasks/cancel`, EXT-015).
    fn cancelled(&mut self) -> bool;
}
