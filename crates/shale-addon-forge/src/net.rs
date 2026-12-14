//! What the add-on needs of the host (FRG-002): one request to a forge, one notification, one wait. The helper binds it to the protocol ([`OutboxNet`], on the threaded
//! loop of the SDK, so several requests can be on their way at once); the tests bind it to a pretend forge (`fake_net`), which answers from the fixtures, counts the
//! requests and records the waits, so no test waits (DEV-130).

use serde_json::Value;
use shale_addon_sdk::threaded::Outbox;
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::{methods, HttpRequest, HttpResponse};
use std::sync::Arc;
use std::time::Duration;

pub trait Net: Send + Sync {
    /// `http/request`: the host sends it with the credentials of the account and answers.
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError>;

    /// A notification to the host (`forge/changed`).
    fn notify(&self, method: &str, params: Value);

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

    fn notify(&self, method: &str, params: Value) {
        self.0.notify(method, params);
    }

    fn wait(&self, duration: Duration) {
        std::thread::sleep(duration);
    }
}
