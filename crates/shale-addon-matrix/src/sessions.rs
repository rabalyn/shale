//! Where the secrets of an account come from and go to (CHAT-005, EXT-171): the crate has no keyring. The host reads the access and refresh
//! tokens and the store's passphrase from its keyring and hands them over in `account/open`; a session that is made or renewed goes back in the
//! request `account/session`, whose answer says whether the host kept it. [`Sessions`] is that seam: the protocol server's is [`Handover`], a program that runs the crate in process
//! may give its own (the keyring of the window).

use crate::net::BoxFuture;
use matrix_sdk::SessionTokens;
use std::collections::HashMap;
use std::sync::Mutex;

/// What an account's session is made of: its tokens and the passphrase of its store. Its `Debug` shows nothing of either.
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    pub tokens: SessionTokens,
    pub store_key: String,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Session(..)")
    }
}

/// Whether a session was kept: `Err` says why not, in words.
pub type Kept = BoxFuture<'static, Result<(), String>>;

/// The answer of a `save` that is kept at once.
pub fn kept() -> Kept {
    Box::pin(std::future::ready(Ok(())))
}

/// The session of each account, kept by whoever runs the crate.
pub trait Sessions: Send + Sync {
    /// Whether a session can be kept at all (a keyring that refuses says no: nothing is signed in then, CHAT-230).
    fn available(&self) -> bool {
        true
    }
    /// The session of an account, or why there is none (in words).
    fn load(&self, account: &str) -> Result<Session, String>;
    /// Keep the session of an account (a new sign-in, or renewed tokens); `device_id` is known after a sign-in. The saving **starts with this call**,
    /// not when the answer is first awaited, so calls are kept in the order they are made.
    fn save(&self, account: &str, device_id: Option<&str>, session: &Session) -> Kept;
    /// Forget the session of an account.
    fn clear(&self, account: &str);
}

/// What `save` tells: the account, its device and its session, for the request `account/session`; the answer says whether it was kept.
pub type Saved = Box<dyn Fn(&str, Option<&str>, &Session) -> Kept + Send + Sync>;

/// The sessions of the protocol server: those the host handed over in `account/open`, held in memory only, and every `save` is told to the host,
/// which keeps it in its keyring (EXT-171). Nothing is written to a file.
pub struct Handover {
    held: Mutex<HashMap<String, Session>>,
    saved: Saved,
}

impl Handover {
    pub fn new(saved: Saved) -> Handover {
        Handover { held: Mutex::new(HashMap::new()), saved }
    }

    /// Hold the session the host handed over for an account.
    pub fn put(&self, account: &str, session: Session) {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).insert(account.to_string(), session);
    }
}

impl Sessions for Handover {
    fn load(&self, account: &str) -> Result<Session, String> {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).get(account).cloned().ok_or_else(|| "The host gave no sign-in for this account: it is not signed in on this computer any more.".to_string())
    }

    /// The session is held here whatever the answer: a running account goes on when the host could not keep it.
    fn save(&self, account: &str, device_id: Option<&str>, session: &Session) -> Kept {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).insert(account.to_string(), session.clone());
        (self.saved)(account, device_id, session)
    }

    fn clear(&self, account: &str) {
        self.held.lock().unwrap_or_else(|e| e.into_inner()).remove(account);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn session(access: &str) -> Session {
        Session { tokens: SessionTokens { access_token: access.into(), refresh_token: Some("R".into()) }, store_key: "KEY".into() }
    }

    // spec: EXT-171
    #[test]
    fn ext_171_a_handed_over_session_is_held_in_memory_every_save_is_told_to_the_host_and_nothing_prints_a_token() {
        type Told = Vec<(String, Option<String>, Session)>;
        let told: Arc<Mutex<Told>> = Arc::default();
        let sink = told.clone();
        let sessions = Handover::new(Box::new(move |account, device, session| {
            sink.lock().unwrap().push((account.to_string(), device.map(str::to_string), session.clone()));
            kept()
        }));
        assert!(sessions.load("a1").unwrap_err().contains("no sign-in"));
        sessions.put("a1", session("ACCESS-1"));
        assert_eq!(sessions.load("a1").unwrap(), session("ACCESS-1"));
        assert!(told.lock().unwrap().is_empty(), "what the host gave is not given back");
        let answer = sessions.save("a1", Some("DEV"), &session("ACCESS-2"));
        // (the saving started with the call: nothing has awaited the answer)
        assert_eq!(told.lock().unwrap().len(), 1);
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(answer).unwrap();
        assert_eq!(sessions.load("a1").unwrap().tokens.access_token, "ACCESS-2");
        assert_eq!(told.lock().unwrap().as_slice(), [("a1".to_string(), Some("DEV".to_string()), session("ACCESS-2"))]);
        let shown = format!("{:?}", session("ACCESS-2"));
        assert!(!shown.contains("ACCESS") && !shown.contains("KEY"), "{shown}");
        sessions.clear("a1");
        assert!(sessions.load("a1").is_err());
        assert!(sessions.available());
    }
}
