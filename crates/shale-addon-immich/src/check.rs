//! "Check the account" (IMM-010): the version of the Immich, what the key may do and whether the search by content works.

use crate::account::AccountConfig;
use crate::clean;
use crate::net::{get, search, Failure, Net};
use serde_json::{json, Value};

/// The longest name of a permission read.
const MAX_PERMISSION: usize = 60;

/// The permissions the add-on uses, and what is missing without each.
const NEEDED: [(&str, &str); 3] =
    [("asset.read", "pictures cannot be searched and cards cannot be shown"), ("asset.view", "the reduced copies that the server makes cannot be downloaded"), ("asset.download", "originals cannot be downloaded")];

/// The endings of the permissions that change something.
const WRITES: [&str; 4] = [".create", ".update", ".delete", ".upload"];

fn version_line(version: &Value) -> String {
    match ["major", "minor", "patch"].map(|part| version[part].as_u64()) {
        [Some(major), Some(minor), Some(patch)] => format!("Immich {major}.{minor}.{patch}."),
        _ => "Immich did not tell its version.".into(),
    }
}

/// The lines about the permissions of the key.
fn permission_lines(permissions: &[String]) -> Vec<String> {
    let all = permissions.iter().any(|p| p == "all");
    let has = |name: &str| all || permissions.iter().any(|p| p == name);
    let mut lines = Vec::new();
    let may: Vec<&str> = NEEDED.iter().filter(|(name, _)| has(name)).map(|(name, _)| *name).collect();
    if !may.is_empty() {
        lines.push(format!("The key has {}.", may.join(", ")));
    }
    lines.extend(NEEDED.iter().filter(|(name, _)| !has(name)).map(|(name, without)| format!("Missing {name}: {without}.")));
    if !has("album.read") {
        lines.push("Without album.read the card names no albums.".into());
    }
    if all || permissions.iter().any(|p| WRITES.iter().any(|w| p.ends_with(w))) {
        lines.push("The key may do more than read. A key with only asset.read, asset.view and asset.download is enough.".into());
    }
    lines
}

fn permissions(net: &dyn Net, account: &AccountConfig) -> Result<Vec<String>, Failure> {
    let answer = get(net, &account.id, account.base.api("api-keys/me")).map_err(Failure::off_asset)?;
    let list = answer["permissions"].as_array().ok_or(Failure::NotImmich)?;
    Ok(list.iter().filter_map(Value::as_str).map(|p| clean::line(p, MAX_PERMISSION)).collect())
}

fn content_line(net: &dyn Net, account: &AccountConfig) -> Result<String, Failure> {
    let question = json!({"query": "a", "size": 1});
    match search(net, &account.id, account.base.api("search/smart"), &question) {
        Ok(_) => Ok("Search by what is in the picture works.".into()),
        Err(Failure::SmartOff) => Ok("Immich has smart search switched off, so only file names and descriptions are searched.".into()),
        Err(Failure::Refused) => Err(Failure::Refused),
        Err(failure) => Ok(format!("Not checked, search by what is in the picture: {}", failure.off_asset().words())),
    }
}

pub fn run(net: &dyn Net, account: &AccountConfig) -> Result<Value, String> {
    // the version needs no key, so it says that an Immich is there
    let version = get(net, &account.id, account.base.api("server/version")).map_err(|f| f.off_asset().words())?;
    let mut lines = vec![version_line(&version)];
    match permissions(net, account) {
        Ok(permissions) => lines.extend(permission_lines(&permissions)),
        Err(Failure::Refused) => return Err(Failure::Refused.words()),
        Err(failure) => lines.push(format!("Not checked, the permissions of the key: {}", failure.words())),
    }
    if account.search_content {
        lines.push(content_line(net, account).map_err(|f| f.words())?);
    } else {
        lines.push("Search by what is in the picture is off for this account.".into());
    }
    Ok(json!({"lines": lines, "summary": lines.join(" ")}))
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
