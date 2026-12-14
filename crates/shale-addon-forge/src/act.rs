//! The writes of the protocol (`forge/act`, FRG-007): the account's write permission is checked first, and a request of an account that may not write is refused in words
//! with no request to the forge. The shape of the action is checked next; the backends' writes are the lane of #1335 and say so until then (FRG-027).

use crate::account::AccountConfig;
use crate::backend::{Backend, Cx};
use crate::error::ForgeError;
use shale_source_protocol::{ForgeActResult, ForgeAction};

/// The refusal of an account that may not write.
pub const NO_WRITE: &str = "This account may not write: turn on \"May write\" in the account's settings first. Shale only reads until then.";

/// A write: refused when the account may not write or the action is not well formed, else the backend's.
pub fn act(backend: &dyn Backend, cx: &Cx, action: &ForgeAction) -> Result<ForgeActResult, ForgeError> {
    check_allowed(cx.account)?;
    action.check().map_err(|e| ForgeError::Setup(e.to_string()))?;
    backend.act(cx, action)
}

fn check_allowed(account: &AccountConfig) -> Result<(), ForgeError> {
    if account.write {
        Ok(())
    } else {
        Err(ForgeError::Refused(NO_WRITE.into()))
    }
}

#[cfg(test)]
#[path = "act_tests.rs"]
mod tests;
