//! The version of the server (KOW-016), from KitchenOwl's health address. The host adds the account's token to every request, so this
//! one carries it too, to the account's own server only.

use crate::account::AccountConfig;
use crate::net::{get, Failure, Net};

/// The address below `/api/` where KitchenOwl says its version.
pub const HEALTH: &str = "health/8M4F88S8ooi4sMbLBfkkV7ctWwgibW6V";

/// The oldest version of the server that is read.
pub const MIN_API: u64 = 125;

/// The newest version of the server the add-on was tried with.
pub const KNOWN_API: u64 = 128;

/// The newest `min_frontend_version` the add-on knows.
pub const KNOWN_CLIENT: u64 = 71;

/// A server that is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    pub version: u64,
    /// Newer than the add-on knows, but not asking for a newer client.
    pub newer: bool,
}

fn judge(version: u64, client: u64) -> Result<Standing, Failure> {
    if version < MIN_API {
        Err(Failure::TooOld(version))
    } else if client > KNOWN_CLIENT {
        Err(Failure::TooNew)
    } else {
        Ok(Standing { version, newer: version > KNOWN_API })
    }
}

/// Asks the server, and remembers a server that is read.
pub fn ask(net: &dyn Net, account: &AccountConfig) -> Result<Standing, Failure> {
    let answer = get(net, &account.id, account.base.api(HEALTH)).map_err(|f| match f {
        Failure::Gone(_) => Failure::NotKitchenOwl,
        other => other,
    });
    let judged = answer.and_then(|body| {
        let version = body["version"].as_u64().filter(|_| body["msg"] == "OK").ok_or(Failure::NotKitchenOwl)?;
        judge(version, body["min_frontend_version"].as_u64().unwrap_or(0))
    });
    *account.standing() = judged.as_ref().ok().copied();
    judged
}

/// What was last said, else asks.
pub fn known(net: &dyn Net, account: &AccountConfig) -> Result<Standing, Failure> {
    let last = *account.standing();
    match last {
        Some(standing) => Ok(standing),
        None => ask(net, account),
    }
}

#[cfg(test)]
#[path = "version_tests.rs"]
mod tests;
