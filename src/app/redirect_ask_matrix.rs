//! The question about a redirect, for the Matrix accounts (SEC-066, #994): whether an account's homeserver is the server that sent
//! the request on, and the move of it to "the new address of my server". The accounts are the Matrix add-on's (its own list of accounts, EXT-181).

use crate::extension::chat::{accounts_root, redirects};
use crate::http_curl::Origin;

/// The key of a sign-in that has no account yet (the question about the server its typed server named).
pub(super) fn is_login(key: &str) -> bool {
    redirects::is_login_key(key)
}

/// The key is that of a signed-in account of the Matrix add-on: it is an add-on's key, and its server can still be moved.
pub(super) fn is_account(key: &str) -> bool {
    redirects::is_account_key(key)
}

/// An account of the Matrix add-on has its homeserver on `from`.
pub(super) fn holds_server(key: &str, from: &Origin) -> bool {
    redirects::holds_server(&accounts_root(), key, from)
}

/// Move the homeserver of the account `key` names from `from` to `to`; how many accounts moved (0 or 1) and the words of a failure.
pub(super) fn move_server(key: &str, from: &Origin, to: &Origin) -> Result<usize, String> {
    redirects::move_homeserver(&accounts_root(), key, from, to).map(usize::from)
}
