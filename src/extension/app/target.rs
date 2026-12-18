//! What a run or a retention says about the vault and the account it is for (EXT-099, EXT-103, EXT-104): the opaque vault id
//! (a hash, never the path), the computer's time zone as a POSIX TZ rule, and the account's record (the host's fields and the values
//! of the schema's fields, **never a secret**).

use super::scheduler::Target;
use crate::extension::accounts::Account;
use serde_json::{Map, Value};
use shale_source_protocol::{AccountRecord, FieldKind, Manifest};
use std::path::Path;

// spec: EXT-103
/// The opaque id of the vault at `root`, which names the add-on's own state of an account (EXT-103): the first ten hex digits of the
/// SHA-256 of the path, as the state files of the Zammad sync have always been named (`state::vault_hash`).
pub fn vault_id(root: &Path) -> String {
    crate::digest::sha256_hex(root.to_string_lossy().as_bytes())[..10].to_string()
}

/// Whether the manifest's account field `id` is of the kind `login` (EXT-194): the credential then names a login of the registry, and the field is the login's id, no secret.
fn is_login_field(m: &Manifest, id: &str) -> bool {
    m.account_schema.iter().flat_map(|s| s.fields.iter()).any(|f| f.id == id && f.kind == FieldKind::Login)
}

/// The record of `account` that travels with a request (EXT-104): `name`, `url` and `folder` and the values of the schema's fields,
/// flat. A field of the kind `secret` and the credential's field are left out whatever the file holds: the add-on gets its connection
/// from the host (EXT-094) and never a secret.
pub fn record_of(account: &Account, manifest: Option<&Manifest>) -> AccountRecord {
    let secret: Vec<&str> = manifest
        .map(|m| m.account_schema.iter().flat_map(|s| s.fields.iter()).filter(|f| f.kind == FieldKind::Secret).map(|f| f.id.as_str()).chain(m.credential.iter().map(|c| c.field.as_str()).filter(|id| !is_login_field(m, id))).collect())
        .unwrap_or_default();
    let values: Map<String, Value> = account.values.iter().filter(|(k, _)| !secret.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect();
    AccountRecord { name: account.name.clone(), url: account.url.clone(), folder: account.folder.clone(), values }
}

/// The target of a run of `account` in the vault at `root` (EXT-105): the vault id, the zone of this computer, the record and the
/// horizon of the fetch.
pub fn target_of(root: &Path, account: &Account, manifest: Option<&Manifest>, horizon_months: Option<u32>) -> Target {
    Target { vault: Some(vault_id(root)), time_zone: Some(crate::time::local_tz_rule()), record: Some(record_of(account, manifest)), horizon_months, confirmed: false, manual: false, pending: Vec::new(), index_cursor: None }
}
