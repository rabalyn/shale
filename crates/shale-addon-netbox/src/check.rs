//! "Check the account" (NBX-009): the version of the NetBox, and which of the chosen types the token may view, each asked with one row; with custom fields set, where each
//! of them is searched (NBX-020).

use crate::account::AccountConfig;
use crate::clean;
use crate::net::{at_once, get, Failure, Net};
use serde_json::{json, Value};

#[path = "check_fields.rs"]
mod fields;

/// The longest version text shown.
const MAX_VERSION: usize = 40;

/// Whether a version is older than 4.1, the first with `display_url`; None for a text that is no version.
fn older(version: &str) -> Option<bool> {
    let mut parts = version.split(['.', '-']);
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    Some((major, minor) < (4, 1))
}

fn version_line(status: &Value) -> String {
    let version = clean::line(status["netbox-version"].as_str().unwrap_or_default(), MAX_VERSION);
    match older(&version) {
        Some(false) => format!("NetBox {version}."),
        Some(true) => format!("NetBox {version} (older than 4.1, not tested)."),
        None => "NetBox did not tell its version (not tested).".into(),
    }
}

pub fn run(net: &dyn Net, account: &AccountConfig) -> Result<Value, String> {
    // `status/` needs no permission on a type, so a 403 of it is about the token too
    let status = get(net, &account.id, account.base.api("status/")).map_err(|f| match f {
        Failure::Forbidden => Failure::Refused.words(""),
        other => other.words(""),
    })?;
    let asked = at_once(&account.kinds, |kind| get(net, &account.id, account.base.api(&format!("{}/?limit=1&fields=id", kind.path))));
    let (mut may, mut may_not, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
    for (kind, answer) in account.kinds.iter().zip(asked) {
        match answer {
            Ok(_) => may.push(kind.plural),
            Err(Failure::Forbidden) => may_not.push(kind.plural),
            Err(Failure::Refused) => return Err(Failure::Refused.words("")),
            Err(failure) => unknown.push(format!("Not checked, {}: {}", kind.plural, failure.words(kind.plural))),
        }
    }
    let mut lines = vec![version_line(&status)];
    if account.kinds.is_empty() {
        lines.push("No type is chosen, so nothing is searched.".into());
    }
    if !may.is_empty() {
        lines.push(format!("May view: {}.", may.join(", ")));
    }
    if !may_not.is_empty() {
        lines.push(format!("May not view: {}.", may_not.join(", ")));
    }
    lines.extend(unknown);
    lines.extend(fields::lines(net, account)?);
    Ok(json!({"lines": lines, "summary": lines.join(" ")}))
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
