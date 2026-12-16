//! The writes of the protocol (`forge/act`, FRG-007, FRG-188) and the lookup of a write that was not answered (`forge/act_lookup`, FRG-189). The account's write permission is
//! checked first, and a request of an account that may not write is answered `Refused` in words with no request to the forge; the shape of the action is checked next
//! (FRG-184: the host checked both before, this is the second time). Then the backend writes, one request per step and never a repeat (FRG-183).
//!
//! The answer is always typed: a definite refusal is `Refused` (the forge changed nothing), a write that may have been made is `Unsure`, a done one has the forge's own item,
//! comment or reactions. The caller (the engine) drops the cache entries of what was written when the answer is not `Refused` (FRG-104).

use crate::backend::{Backend, Cx};
use crate::error::ForgeError;
use crate::write::{refused, result_of, unsure};
use shale_source_protocol::{ForgeActResult, ForgeAction};

/// The refusal of an account that may not write.
pub const NO_WRITE: &str = "This account may not write: turn on \"May write\" in the account's settings first. Shale only reads until then.";

/// A write: refused when the account may not write or the action is not well formed, else the backend's; a done answer that does not pass the protocol's own check is "not
/// sure" (the forge took the write, only its answer is no use).
pub fn act(backend: &dyn Backend, cx: &Cx, action: &ForgeAction) -> ForgeActResult {
    if !cx.account.write {
        return result_of(Err(refused(NO_WRITE)));
    }
    if let Err(e) = action.check() {
        return result_of(Err(refused(format!("This write is not well formed: {e}. Nothing was written."))));
    }
    let done = backend.act(cx, action);
    match done.check() {
        Ok(()) => done,
        Err(e) => result_of(Err(unsure(format!("The forge's answer to the write is not usable ({e}). The write may have been made.")))),
    }
}

/// `forge/act_lookup`: whether the write is on the forge. It needs no write permission (it only reads), and checks the shape of the action like a write. `since_ms` is
/// the earliest time a hit may have; the answer is a done result or `None`, or an error when the search could not be finished.
pub fn lookup(backend: &dyn Backend, cx: &Cx, action: &ForgeAction, since_ms: u64) -> Result<Option<ForgeActResult>, ForgeError> {
    action.check().map_err(|e| ForgeError::Setup(e.to_string()))?;
    let found = backend.act_lookup(cx, action, since_ms)?;
    if let Some(result) = &found {
        result.check().map_err(|e| ForgeError::Parse(format!("what was found is not usable ({e})")))?;
    }
    Ok(found)
}

#[cfg(test)]
#[path = "lookup_tests.rs"]
mod lookup_tests;
#[cfg(test)]
#[path = "act_tests.rs"]
mod tests;
