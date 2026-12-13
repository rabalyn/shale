//! The question about a redirect, for the Matrix accounts (SEC-066, #994): whether an account's homeserver is the server that sent
//! the request on, and the move of it to "the new address of my server". Without the Matrix client (the feature is off) no
//! account holds a server.

use crate::http_curl::Origin;

/// The key of a sign-in that has no account yet (the question about the server its typed server named).
pub(super) fn is_login(key: &str) -> bool {
    #[cfg(feature = "matrix")]
    {
        crate::matrix::redirects::is_login_key(key)
    }
    #[cfg(not(feature = "matrix"))]
    {
        let _ = key;
        false
    }
}

/// The key is that of a signed-in account of the Matrix client: it is an add-on's key, and its server can still be moved.
pub(super) fn is_account(key: &str) -> bool {
    #[cfg(feature = "matrix")]
    {
        crate::matrix::redirects::is_account_key(key)
    }
    #[cfg(not(feature = "matrix"))]
    {
        let _ = key;
        false
    }
}

/// An account of the Matrix client has its homeserver on `from`.
pub(super) fn holds_server(key: &str, from: &Origin) -> bool {
    #[cfg(feature = "matrix")]
    {
        use crate::matrix::accounts::Layout;
        crate::matrix::redirects::holds_server(&Layout::new(crate::matrix::default_root()), key, from)
    }
    #[cfg(not(feature = "matrix"))]
    {
        let _ = (key, from);
        false
    }
}

/// Move the homeserver of the account `key` names from `from` to `to`; how many accounts moved (0 or 1) and the words of a failure.
pub(super) fn move_server(key: &str, from: &Origin, to: &Origin) -> Result<usize, String> {
    #[cfg(feature = "matrix")]
    {
        use crate::matrix::accounts::Layout;
        crate::matrix::redirects::move_homeserver(&Layout::new(crate::matrix::default_root()), key, from, to).map(usize::from)
    }
    #[cfg(not(feature = "matrix"))]
    {
        let _ = (key, from, to);
        Ok(0)
    }
}
