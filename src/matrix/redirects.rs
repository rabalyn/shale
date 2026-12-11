//! The question about a server that Matrix was sent on to (SEC-065, SEC-066, #994). Matrix is a connector like the others: when its
//! client is sent on to a server that is not on the account's list, it posts the question of `connector_hosts` and the window asks
//! it (`app/redirect_ask.rs`). The answers are kept per connector key:
//!
//! * `matrix/<account id>`: a signed-in account. "Allow redirects" puts the host on its list (followed without the login),
//!   "This is the new address of my server" moves the account's homeserver ([`move_homeserver`]);
//! * `matrix-login/<server as typed>`: a sign-in that has no account yet. The typed server's `.well-known` named another server
//!   as the homeserver; "Allow" lets the next sign-in use it, and [`carry_over`] keeps it in the account's list once it signed in.

use super::accounts::{Layout, Record};
use crate::connector_hosts;
use crate::http_curl::Origin;
use crate::http_redirect::HttpError;
use std::sync::Mutex;

/// The connector's name in the question and in the refusal.
const CONNECTOR: &str = "Matrix";
const ACCOUNT: &str = "matrix/";
const LOGIN: &str = "matrix-login/";

/// The key of a signed-in account.
pub(super) fn account_key(id: &str) -> String {
    format!("{ACCOUNT}{id}")
}

/// The key of a sign-in of the server as the person typed it (an account has no id yet that a later try would find again).
pub(super) fn login_key(typed: &str) -> String {
    format!("{LOGIN}{}", typed.trim().to_ascii_lowercase())
}

/// Whether the key is that of a sign-in (its question reads differently and cannot move a server).
pub(crate) fn is_login_key(key: &str) -> bool {
    key.starts_with(LOGIN)
}

/// Post the question about a request that was sent on from `from` to `to` (when `key` names the connector) and return the
/// error that says what to approve.
pub(super) fn ask(key: Option<&str>, from: &Origin, to: &Origin, with_body: bool) -> HttpError {
    let error = HttpError::NeedsApproval { connector: CONNECTOR.to_string(), from: Box::new(from.clone()), to: Box::new(to.clone()), with_body };
    connector_hosts::post(key, &error);
    error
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

/// "This is the new address of my server": the account's homeserver is `to` from now on (the record, and the running client follows
/// at once; its own address is the new one at the next start). False when no account of this key has its homeserver on `from`.
pub(crate) fn move_homeserver(layout: &Layout, key: &str, from: &Origin, to: &Origin) -> Result<bool, String> {
    let Some(record) = record_on(layout, key, from) else { return Ok(false) };
    let Some(homeserver) = connector_hosts::rehost(&record.homeserver, from, to) else { return Ok(false) };
    layout.save(&Record { homeserver, ..record })?;
    MOVED.lock().unwrap_or_else(|e| e.into_inner()).push((key.to_string(), to.clone()));
    Ok(true)
}

/// A sign-in that was allowed to use the server its typed server named is through: what was allowed for the typed server is kept
/// in the account's own list.
pub(super) fn carry_over(login: &str, account: &str) {
    for entry in connector_hosts::approved(login) {
        if let Ok((host, port)) = crate::grant::Grant::entry(&entry) {
            let _ = connector_hosts::allow_redirects(account, &Origin { scheme: "https".to_string(), host, port });
        }
    }
    let _ = connector_hosts::forget(login);
}
