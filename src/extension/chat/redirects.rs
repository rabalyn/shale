//! The question about a server that Matrix was sent on to (SEC-065, SEC-066, #994): the words and the moves of the window's question. The Matrix client is the add-on and
//! does not follow a redirect to a host that is not on its account's list (EXT-172): it asks the host with `net/allow`, which posts the question itself, and the keys
//! of the questions are answered here:
//!
//! * `addon/matrix/<account id>` (the key of an add-on's account, the same one the host uses for the helper; the migration of EXT-174 moves the old `matrix/<account id>` approvals across): a signed-in account. "This is the new address of my server" moves the account's homeserver ([`move_homeserver`]), in the add-on's own list of accounts, and puts the new server among the account's own hosts (EXT-181);
//! * `matrix-login/<server as typed>`: a sign-in that has no account yet (its question reads differently and cannot move a server).

use super::accounts_file;
use super::hosts::{hosts_for, refresh_own};
use crate::connector_hosts;
use crate::http_curl::Origin;
use std::path::Path;

const ACCOUNT: &str = "addon/matrix/";
const LOGIN: &str = "matrix-login/";

/// Whether the key is that of a signed-in account of the Matrix add-on (its question can move the account's homeserver, though it is an add-on's key).
pub(crate) fn is_account_key(key: &str) -> bool {
    key.starts_with(ACCOUNT)
}

/// Whether the key is that of a sign-in (its question reads differently and cannot move a server).
pub(crate) fn is_login_key(key: &str) -> bool {
    key.starts_with(LOGIN)
}

/// The id and the address of the account `key` names, when its homeserver is on `server`.
fn record_on(dir: &Path, key: &str, server: &Origin) -> Option<(String, String)> {
    let id = key.strip_prefix(ACCOUNT)?;
    let homeserver = accounts_file::homeserver_of(dir, id)?;
    connector_hosts::on_server(&homeserver, server).then(|| (id.to_string(), homeserver))
}

/// Whether the account `key` names has its homeserver on `server`: the question can offer "This is the new address of my server".
pub(crate) fn holds_server(dir: &Path, key: &str, server: &Origin) -> bool {
    record_on(dir, key, server).is_some()
}

/// "This is the new address of my server": the account's homeserver is `to` from now on (the add-on's record, and the new server is among the account's own hosts,
/// which makes the helper start again with it at the next safe point, EXT-172, EXT-181). False when no account of this key has its homeserver on `from`.
pub(crate) fn move_homeserver(dir: &Path, key: &str, from: &Origin, to: &Origin) -> Result<bool, String> {
    let Some((id, homeserver)) = record_on(dir, key, from) else { return Ok(false) };
    let Some(new) = connector_hosts::rehost(&homeserver, from, to) else { return Ok(false) };
    if !accounts_file::set_homeserver(dir, &id, &new)? {
        return Ok(false);
    }
    refresh_own(&hosts_for(super::MATRIX), dir);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn origin(url: &str) -> Origin {
        Origin::parse(url).unwrap()
    }

    // spec: SEC-066, EXT-181
    #[test]
    fn sec_066_the_keys_of_the_questions_name_an_account_or_a_sign_in() {
        assert!(is_account_key("addon/matrix/a1") && !is_account_key("addon/zammad/a1") && !is_account_key("matrix-login/x.org"));
        assert!(is_login_key("matrix-login/x.org") && !is_login_key("addon/matrix/a1"));
    }

    // spec: SEC-066, EXT-181
    #[test]
    fn sec_066_the_new_address_moves_the_homeserver_in_the_list_of_the_add_on_and_the_new_server_is_an_own_host_of_the_account() {
        let dir = test_dir::TestDir::new("redirects-move");
        std::fs::write(dir.join("accounts.json"), json!({"accounts": [{"id": "redirects-move-a", "homeserver": "https://old.example/", "method": "sso"}]}).to_string()).unwrap();
        let key = "addon/matrix/redirects-move-a";
        assert!(holds_server(&dir, key, &origin("https://old.example/")));
        assert!(!holds_server(&dir, key, &origin("https://other.example/")), "a server that is no account's homeserver cannot be moved");
        assert!(!holds_server(&dir, "addon/matrix/nobody", &origin("https://old.example/")));
        assert!(!move_homeserver(&dir, key, &origin("https://other.example/"), &origin("https://new.example/")).unwrap());
        assert!(move_homeserver(&dir, key, &origin("https://old.example/"), &origin("https://new.example/")).unwrap());
        assert_eq!(accounts_file::homeserver_of(&dir, "redirects-move-a").as_deref(), Some("https://new.example/"));
        assert!(hosts_for(super::super::MATRIX).union().contains(&("new.example".to_string(), 443)), "the account's own hosts follow the record");
    }
}
