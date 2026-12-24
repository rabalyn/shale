//! What an add-on needs of the host (EXT-251): the add-on never opens a connection or a file of the vault; everything it does outside its own
//! data folder is a request to the host. The add-on's logic is written against [`Host`]: the helper binds it to the protocol on one wire
//! ([`crate::serve::Session`]), the tests to the fake host (`testing`, feature `testing`).

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{
    methods, AccountSession, Changes, ChatAck, DeviceState, DeviceStateReply, HttpChunk, HttpRead, HttpRequest, HttpResponse, NetAllow, NetAllowAnswer, NetConnect, NetConnected, Notify, TaskProgress, VaultList, VaultListed, VaultPropose,
    VaultProposed, VaultRetire, VaultRetired, VaultState, VaultStateValue, ACCOUNT_SESSION, NET_ALLOW,
};
use std::time::Duration;

/// The host as the add-on sees it.
pub trait Host {
    /// A request to the host (`http/request`, `http/read`, `vault/*`, `net/*`, ...) and its answer.
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError>;

    /// A notification to the host (`changes`, `progress`, `notify`); nothing comes back.
    fn notify(&mut self, method: &str, params: Value);

    /// The person ended the running task (`tasks/cancel`, EXT-015). A run checks it between two requests and stops.
    fn cancelled(&mut self) -> bool;

    /// Wait between two tries of a request (see [`crate::retry`]). The real host waits; a fake host records the wait and does not.
    fn wait(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
}

/// A typed request: `params` as JSON, the answer read as `R`.
pub fn request<R: DeserializeOwned>(host: &mut (impl Host + ?Sized), method: &str, params: &impl Serialize) -> Result<R, RpcError> {
    let params = serde_json::to_value(params).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("{method}: {e}")))?;
    let answer = host.call(method, params)?;
    serde_json::from_value(answer).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("{method}: the answer is not what the protocol says ({e})")))
}

/// A typed notification.
pub fn notify(host: &mut (impl Host + ?Sized), method: &str, params: &impl Serialize) {
    if let Ok(params) = serde_json::to_value(params) {
        host.notify(method, params);
    }
}

/// The methods an add-on calls, typed: the params are the protocol's types, the answer is read as the protocol's result type. There is no
/// `secret/get` and no log method in protocol 1 (EXT-018): the host adds credentials itself, and what an add-on has to say it says in an
/// error or in `progress`. Implemented for every [`Host`], also for `dyn Host`.
pub trait HostCalls: Host {
    /// `http/request`: the host opens the connection of the account and adds its credentials (EXT-018, EXT-042).
    fn http_request(&mut self, req: &HttpRequest) -> Result<HttpResponse, RpcError> {
        request(self, methods::HTTP_REQUEST, req)
    }

    /// `http/read` (feature `http-read`, EXT-110): a chunk of the add-on's own big answer.
    fn http_read(&mut self, read: &HttpRead) -> Result<HttpChunk, RpcError> {
        request(self, methods::HTTP_READ, read)
    }

    /// `net/connect` (EXT-018): a stream the host opened and signed in; its bytes travel as `net/data` (EXT-061).
    fn net_connect(&mut self, connect: &NetConnect) -> Result<NetConnected, RpcError> {
        request(self, methods::NET_CONNECT, connect)
    }

    /// `net/allow` (feature `net-allow`, EXT-172): a host that appeared at run time asks to go on the account's list.
    fn net_allow(&mut self, allow: &NetAllow) -> Result<NetAllowAnswer, RpcError> {
        request(self, NET_ALLOW, allow)
    }

    /// `account/session` (feature `session-secret`, EXT-171): a new or changed session for the host to keep in its keyring. The add-on gets it back
    /// in `account/open`; it never asks the keyring for anything else.
    fn account_session(&mut self, session: &AccountSession) -> Result<ChatAck, RpcError> {
        request(self, ACCOUNT_SESSION, session)
    }

    /// `vault/propose` (EXT-095): a note for the host to place in the vault, if the person agrees.
    fn vault_propose(&mut self, propose: &VaultPropose) -> Result<VaultProposed, RpcError> {
        request(self, methods::VAULT_PROPOSE, propose)
    }

    /// `vault/list` (feature `vault-retire`, EXT-102).
    fn vault_list(&mut self, list: &VaultList) -> Result<VaultListed, RpcError> {
        request(self, methods::VAULT_LIST, list)
    }

    /// `vault/retire` (feature `vault-retire`, EXT-102).
    fn vault_retire(&mut self, retire: &VaultRetire) -> Result<VaultRetired, RpcError> {
        request(self, methods::VAULT_RETIRE, retire)
    }

    /// `vault/state` (feature `vault-state`, EXT-103): `get` and `set` of small per-vault values.
    fn vault_state(&mut self, state: &VaultState) -> Result<VaultStateValue, RpcError> {
        request(self, methods::VAULT_STATE, state)
    }

    /// `device/state` (feature `device-state`, EXT-485): documents the host keeps on this computer.
    fn device_state(&mut self, state: &DeviceState) -> Result<DeviceStateReply, RpcError> {
        request(self, methods::DEVICE_STATE, state)
    }

    /// The `progress` notification (EXT-015): the host lists the task as a busy job.
    fn progress(&mut self, progress: &TaskProgress) {
        notify(self, methods::PROGRESS, progress);
    }

    /// The `changes` notification (EXT-011): a batch for one collection.
    fn changes(&mut self, changes: &Changes) {
        notify(self, methods::CHANGES, changes);
    }

    /// The `notify` notification (EXT-014): which item is worth the person's attention.
    fn notify_item(&mut self, item: &Notify) {
        notify(self, methods::NOTIFY, item);
    }
}

impl<H: Host + ?Sized> HostCalls for H {}
