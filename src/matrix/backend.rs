//! The window's seam to Matrix (`chat::backend::RealBackend`, CHAT-150, CHAT-151) while the backend is moving out of the program (#1021, ADR-0072).
//!
//! The Matrix client is the crate `shale-addon-matrix` now and speaks the protocol's chat types (EXT-163 to EXT-169); the window's side of that
//! (`ProtocolChatBackend`, a `RealBackend`) is lane L2's work (EXT-170). Until it replaces this, there is no source to connect: the type has no value,
//! so `start` says why and nothing else here can be called.

use crate::chat::backend::{AccountCmd, AccountEvent, RealBackend};
use crate::chat::{ChatAccountEntry, ChatSource, Waker};
use std::convert::Infallible;
use std::sync::Arc;

/// The backend that is not connected to the window yet: it cannot be made.
pub struct Backend(Infallible);

impl Backend {
    pub fn start(_wake: Waker) -> Result<Arc<Backend>, String> {
        Err("Matrix is an add-on now, and this build does not connect the chat to it yet.".to_string())
    }
}

impl RealBackend for Backend {
    fn account(&self, _cmd: AccountCmd) {
        match self.0 {}
    }

    fn poll_accounts(&self) -> Vec<AccountEvent> {
        match self.0 {}
    }

    fn connect(&self, _entry: &ChatAccountEntry) -> Box<dyn ChatSource> {
        match self.0 {}
    }
}
