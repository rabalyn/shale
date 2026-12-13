//! The session secret of a chat account (EXT-171, ADR-0072 decision 1, owner 2026-12-12; amends EXT-018 and EXT-094): **the one named exception** to "an
//! add-on never gets a token". matrix-sdk does the token exchange and the refresh itself and keeps its store encrypted, so the add-on must hold the access
//! token, the refresh token and the store key while an account is open. The host keeps them where it keeps every secret of an add-on, in the keyring layer
//! (`shale-addon/<id>/<account>/tokens` and `.../store-key`, EXT-049), and hands them back **only to the add-on of that name** in `account/open`:
//! never to another add-on (no other add-on has the feature `session-secret`), never into a log (`ChatSecret` and `SessionSecret` print a length), a note
//! or a file. A new or renewed session comes from the add-on in `account/session` and is stored the same way.
//!
//! The `tokens` entry is the JSON text `{"access_token": "...", "refresh_token": "..."}` that Shale kept since the first Matrix client, so an entry that was
//! moved by the migration (EXT-174) reads without conversion.

use crate::extension::accounts::credential;
use serde::{Deserialize, Serialize};
use shale_source_protocol::AccountSession;
#[cfg(test)]
use shale_source_protocol::{ChatSecret, SessionSecret};

/// The keyring field of the access and refresh tokens.
pub const TOKENS: &str = "tokens";
/// The keyring field of the passphrase of the account's encrypted store.
pub const STORE_KEY: &str = "store-key";

/// The stored form of the tokens.
#[derive(Serialize, Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token: Option<String>,
}

/// Keeps the session an add-on reported in `account/session`: the tokens and the store key go into the keyring, read back by the keyring layer. `Err`
/// says why not (no keyring, an unlock that was refused); nothing is then kept anywhere, and the add-on is told.
pub fn keep(addon: &str, session: &AccountSession) -> Result<(), String> {
    let s = &session.session;
    let tokens = Tokens { access_token: s.access_token.expose().to_string(), refresh_token: s.refresh_token.as_ref().map(|r| r.expose().to_string()) };
    let text = serde_json::to_string(&tokens).map_err(|e| e.to_string())?;
    credential::store(addon, &session.account, TOKENS, &text)?;
    credential::store(addon, &session.account, STORE_KEY, s.store_key.expose())
}

/// The session of `account` for its `account/open`; none when the account has not signed in (no tokens: it signs in first). `Err` when the entries are
/// there and cannot be used (the tokens are no JSON, the store key is gone): the account is then asked to sign in again, never opened with half a session.
/// Built for tests only until the window opens the accounts of an add-on (EXT-170, L4).
#[cfg(test)]
pub fn read(addon: &str, account: &str) -> Result<Option<SessionSecret>, String> {
    let Some(tokens) = crate::secrets::addon_secret(addon, account, TOKENS) else { return Ok(None) };
    let tokens: Tokens = serde_json::from_str(tokens.expose()).map_err(|_| "the sign-in kept for this account is damaged".to_string())?;
    let key = crate::secrets::addon_secret(addon, account, STORE_KEY).ok_or_else(|| "the key of this account's store is not in the system keyring any more".to_string())?;
    Ok(Some(SessionSecret { access_token: ChatSecret::new(&tokens.access_token), refresh_token: tokens.refresh_token.as_deref().map(ChatSecret::new), store_key: ChatSecret::new(key.expose()) }))
}

/// Forgets the session of `account` (it was signed out or removed): the keyring entries go.
/// Built for tests only until the window opens the accounts of an add-on (EXT-170, L4).
#[cfg(test)]
pub fn clear(addon: &str, account: &str) {
    credential::clear(addon, account, &[TOKENS.to_string(), STORE_KEY.to_string()]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use shale_source_protocol::validate::Validate;

    fn session(account: &str, refresh: Option<&str>) -> AccountSession {
        AccountSession {
            account: account.into(),
            device_id: Some("DEV1".into()),
            session: SessionSecret { access_token: ChatSecret::new("ACCESS-SECRET"), refresh_token: refresh.map(ChatSecret::new), store_key: ChatSecret::new("STORE-SECRET") },
        }
    }

    // spec: EXT-171
    #[test]
    fn ext_171_a_session_goes_into_the_keyring_of_its_add_on_and_comes_back_for_account_open() {
        let s = session("sess-1", Some("REFRESH-SECRET"));
        s.validate().unwrap();
        assert_eq!(read("matrix", "sess-1").unwrap(), None, "no session before the sign-in");
        keep("matrix", &s).unwrap();
        assert_eq!(read("matrix", "sess-1").unwrap(), Some(s.session.clone()));
        // the entries are the add-on keyring layer's, as EXT-049 names them, and the text of the tokens is what the first client kept
        assert_eq!(crate::secrets::addon_secret("matrix", "sess-1", STORE_KEY).unwrap().expose(), "STORE-SECRET");
        let stored: serde_json::Value = serde_json::from_str(crate::secrets::addon_secret("matrix", "sess-1", TOKENS).unwrap().expose()).unwrap();
        assert_eq!(stored, serde_json::json!({"access_token": "ACCESS-SECRET", "refresh_token": "REFRESH-SECRET"}));
        // another add-on and another account have none
        assert_eq!(read("mail", "sess-1").unwrap(), None);
        assert_eq!(read("matrix", "sess-2").unwrap(), None);
        // a renewed session replaces the old one; a server with no refresh token has none
        keep("matrix", &session("sess-1", None)).unwrap();
        assert_eq!(read("matrix", "sess-1").unwrap().unwrap().refresh_token, None);
        clear("matrix", "sess-1");
        assert_eq!(read("matrix", "sess-1").unwrap(), None, "signed out");
    }

    // spec: EXT-171
    #[test]
    fn ext_171_half_a_session_is_an_error_and_never_a_session() {
        crate::secrets::set_addon_secret("matrix", "sess-3", TOKENS, "{\"access_token\":\"A\"}");
        assert!(read("matrix", "sess-3").unwrap_err().contains("store"), "tokens without the store key");
        crate::secrets::set_addon_secret("matrix", "sess-4", TOKENS, "not json");
        crate::secrets::set_addon_secret("matrix", "sess-4", STORE_KEY, "k");
        assert!(read("matrix", "sess-4").unwrap_err().contains("damaged"));
        clear("matrix", "sess-3");
        clear("matrix", "sess-4");
    }

    // spec: EXT-171
    #[test]
    fn ext_171_nothing_of_a_session_is_printed() {
        let s = session("sess-5", Some("REFRESH-SECRET"));
        let shown = format!("{s:?}");
        for secret in ["ACCESS-SECRET", "REFRESH-SECRET", "STORE-SECRET"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("bytes"), "a length is shown: {shown}");
    }
}
