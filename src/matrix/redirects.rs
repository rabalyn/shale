//! The question about a server that Matrix was sent on to (SEC-065, SEC-066, #994): the words and the moves of the window's question. The Matrix client is
//! the add-on crate now and does not follow a redirect to a host that is not on its account's list (EXT-172), so it posts no question itself; the keys
//! of the questions that were posted earlier are still answered here:
//!
//! * `addon/matrix/<account id>` (the key of an add-on's account, the same one the host uses for the helper; the migration of EXT-174 moves the old `matrix/<account id>` approvals across): a signed-in account. "This is the new address of my server" moves the account's homeserver ([`move_homeserver`]);
//! * `matrix-login/<server as typed>`: a sign-in that has no account yet (its question reads differently and cannot move a server).

use crate::connector_hosts;
use crate::http_curl::Origin;
use shale_addon_matrix::accounts::{Layout, Record};
use std::sync::Mutex;

const ACCOUNT: &str = "addon/matrix/";
const LOGIN: &str = "matrix-login/";

/// The key of a signed-in account: the question about a redirect of its client is posted under it.
pub(super) fn account_key(id: &str) -> String {
    format!("{ACCOUNT}{id}")
}

/// Whether the key is that of a signed-in account of the Matrix add-on (its question can move the account's homeserver, though it is an add-on's key).
pub(crate) fn is_account_key(key: &str) -> bool {
    key.starts_with(ACCOUNT)
}

/// Whether the key is that of a sign-in (its question reads differently and cannot move a server).
pub(crate) fn is_login_key(key: &str) -> bool {
    key.starts_with(LOGIN)
}

/// The new addresses the person gave this run, by account key: the live client follows them at once (the record says the same at the next start).
static MOVED: Mutex<Vec<(String, Origin)>> = Mutex::new(Vec::new());

/// Whether `host` (and `port`, when it is known) is a new address the person gave for the account.
pub(super) fn moved(key: &str, host: &str, port: Option<u16>) -> bool {
    MOVED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|(k, o)| k == key && o.host == host && port.is_none_or(|p| p == o.port))
}

/// The record of the account `key` names, when its homeserver is on `server`.
fn record_on(layout: &Layout, key: &str, server: &Origin) -> Option<Record> {
    let id = key.strip_prefix(ACCOUNT)?;
    layout.find(id).ok().flatten().filter(|r| connector_hosts::on_server(&r.homeserver, server))
}

/// Whether the account `key` names has its homeserver on `server`: the question can offer "This is the new address of my server".
pub(crate) fn holds_server(layout: &Layout, key: &str, server: &Origin) -> bool {
    record_on(layout, key, server).is_some()
}

/// "This is the new address of my server": the account's homeserver is `to` from now on (the record, and the running client follows at once; its own address is the new one at the next start). False when no account of this key has its homeserver on `from`.
pub(crate) fn move_homeserver(layout: &Layout, key: &str, from: &Origin, to: &Origin) -> Result<bool, String> {
    let Some(record) = record_on(layout, key, from) else { return Ok(false) };
    let Some(homeserver) = connector_hosts::rehost(&record.homeserver, from, to) else { return Ok(false) };
    layout.save(&Record { homeserver, ..record })?;
    MOVED.lock().unwrap_or_else(|e| e.into_inner()).push((key.to_string(), to.clone()));
    Ok(true)
}
