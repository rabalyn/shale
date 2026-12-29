//! What the add-on needs of the host (FRG-002): one request to a forge, one notification, one wait. The helper binds it to the protocol ([`OutboxNet`], on the threaded
//! loop of the SDK, so several requests can be on their way at once); the tests bind it to a pretend forge (`fake_net`), which answers from the fixtures, counts the
//! requests and records the waits, so no test waits (DEV-130).

use serde_json::Value;
use shale_addon_sdk::threaded::Outbox;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{methods, HttpChunk, HttpRead, HttpRequest, HttpResponse, VaultPropose, VaultProposed};
use std::sync::Arc;
use std::time::Duration;

pub trait Net: Send + Sync {
    /// `http/request`: the host sends it with the credentials of the account and answers.
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError>;

    /// `http/read` (EXT-110): a chunk of a big answer the host kept. A pretend host that keeps none says so.
    fn read(&self, _read: &HttpRead) -> Result<HttpChunk, RpcError> {
        Err(RpcError::new(INTERNAL_ERROR, "this host keeps no big answers"))
    }

    /// A notification to the host (`forge/changed`).
    fn notify(&self, method: &str, params: Value);

    /// `vault/propose` (FRG-203): a note the person asked for with a click. The host checks the proposal, holds it for the grant and writes it through its layout merge; the
    /// answer says that it was taken, not that it was written. A pretend host that takes none says so.
    fn propose(&self, _proposal: &VaultPropose) -> Result<VaultProposed, RpcError> {
        Err(RpcError::new(INTERNAL_ERROR, "this host takes no proposal of a note"))
    }

    /// Waits between two tries of a request. The real one sleeps; a fake one records the wait.
    fn wait(&self, duration: Duration);
}

/// The host as the helper's threads see it: requests and notifications through the shared [`Outbox`].
pub struct OutboxNet(pub Arc<Outbox>);

impl Net for OutboxNet {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let answer = self.0.request(methods::HTTP_REQUEST, request)?;
        serde_json::from_value(answer).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("the host's answer is not an HTTP answer ({e})")))
    }

    fn read(&self, read: &HttpRead) -> Result<HttpChunk, RpcError> {
        let answer = self.0.request(methods::HTTP_READ, read)?;
        serde_json::from_value(answer).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("the host's answer is not a chunk ({e})")))
    }

    fn notify(&self, method: &str, params: Value) {
        self.0.notify(method, params);
    }

    fn propose(&self, proposal: &VaultPropose) -> Result<VaultProposed, RpcError> {
        let answer = self.0.request(methods::VAULT_PROPOSE, proposal)?;
        serde_json::from_value(answer).map_err(|e| RpcError::new(INTERNAL_ERROR, format!("the host's answer to a proposal is not one ({e})")))
    }

    fn wait(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}
