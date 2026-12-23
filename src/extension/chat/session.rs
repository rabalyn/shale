//! The session secret of a chat account (EXT-171, ADR-0072 decision 1, owner 2026-12-12; amends EXT-018 and EXT-094): **the one named exception** to "an
//! add-on never gets a token". matrix-sdk does the token exchange and the refresh itself and keeps its store encrypted, so the add-on must hold the access
//! token, the refresh token and the store key while an account is open. The host keeps them where it keeps every secret of an add-on, in the keyring layer
//! (`shale-addon/<id>/<account>/tokens` and `.../store-key`, EXT-049), and hands them back **only to the add-on of that name** in `account/open`:
//! never to another add-on (no other add-on has the feature `session-secret`), never into a log (`ChatSecret` and `SessionSecret` print a length), a note
//! or a file. A new or renewed session comes from the add-on in `account/session` and is stored the same way.
//!
//! **In the host nothing of a session or a recovery key is a plain `String`** (SEC-016, SEC-018): what the host holds is a [`Secret`] (locked in memory and
//! wiped when it is dropped), the JSON text of the keyring entry is a `Zeroizing<String>`, and a value becomes the wire's `ChatSecret` only at the moment the
//! message is made, which is then serialized at once. (The wire type and the JSON `Value` of a message are plain text in memory for that moment; they are never
//! stored, logged or printed.)
//!
//! The `tokens` entry is the JSON text `{"access_token": "...", "refresh_token": "..."}` that Shale kept since the first Matrix client, so an entry that was
//! moved by the migration (EXT-174) reads without conversion.

use crate::extension::accounts::credential;
use crate::secret::Secret;
use serde::{Deserialize, Serialize};
use shale_source_protocol::AccountSession;
use shale_source_protocol::{ChatSecret, SessionSecret};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;
use zeroize::Zeroizing;

/// The keyring field of the access and refresh tokens.
pub const TOKENS: &str = "tokens";
/// The keyring field of the passphrase of the account's encrypted store.
pub const STORE_KEY: &str = "store-key";

/// The stored form of the tokens.
#[derive(Serialize, Deserialize)]
struct Tokens {
    access_token: Secret,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refresh_token: Option<Secret>,
}

/// The session of an account as the host holds it: every part a [`Secret`].
#[derive(Debug)]
pub struct HostSession {
    pub access_token: Secret,
    pub refresh_token: Option<Secret>,
    pub store_key: Secret,
}

impl HostSession {
    /// The wire form for `account/open`: made when the message is, serialized at once.
    pub fn to_wire(&self) -> SessionSecret {
        SessionSecret { access_token: ChatSecret::new(self.access_token.expose()), refresh_token: self.refresh_token.as_ref().map(|r| ChatSecret::new(r.expose())), store_key: ChatSecret::new(self.store_key.expose()) }
    }
}

/// One sign-in as the keyring keeps it: the text of the tokens entry and the store key.
struct Pair {
    tokens: Zeroizing<String>,
    store_key: Secret,
}

impl Pair {
    fn of(s: &SessionSecret) -> Result<Pair, String> {
        let tokens = Tokens { access_token: Secret::new(s.access_token.expose()), refresh_token: s.refresh_token.as_ref().map(|r| Secret::new(r.expose())) };
        Ok(Pair { tokens: Zeroizing::new(serde_json::to_string(&tokens).map_err(|e| e.to_string())?), store_key: Secret::new(s.store_key.expose()) })
    }

    /// Puts the pair into the keyring. **Never one half of each of two sign-ins** (CHAT-230): a renewal writes the tokens only; a pair with another store
    /// key first takes the old tokens away, then writes the key and the tokens, and puts the old pair back when that fails.
    fn store(&self, addon: &str, account: &str) -> Result<(), String> {
        let write = |field: &str, value: &str| credential::store(addon, account, field, value);
        let read = |field: &str| {
            crate::secrets::addon_secret_answer(addon, account, field).map_err(|_| {
                if crate::secrets::keyring_available() {
                    Unread::Silent.to_string()
                } else {
                    "There is no system keyring on this computer, so the sign-in was not saved.".to_string()
                }
            })
        };
        let old_key = read(STORE_KEY)?;
        if old_key.as_ref().is_some_and(|k| k.expose() == self.store_key.expose()) {
            return write(TOKENS, &self.tokens);
        }
        let old_tokens = read(TOKENS)?;
        credential::clear(addon, account, &[TOKENS.to_string()]);
        let stored = write(STORE_KEY, self.store_key.expose()).and_then(|()| write(TOKENS, &self.tokens));
        if stored.is_err() {
            match &old_key {
                Some(key) => {
                    if write(STORE_KEY, key.expose()).is_ok() {
                        if let Some(tokens) = &old_tokens {
                            // (what cannot be put back is no sign-in: the account is asked to sign in, never opened with another one's half)
                            let _ = write(TOKENS, tokens.expose());
                        }
                    }
                }
                None => credential::clear(addon, account, &[STORE_KEY.to_string()]),
            }
        }
        stored
    }

    fn session(&self) -> Result<HostSession, Unread> {
        let tokens: Tokens = serde_json::from_str(&self.tokens).map_err(|_| Unread::Unusable("the sign-in kept for this account is damaged".to_string()))?;
        Ok(HostSession { access_token: tokens.access_token, refresh_token: tokens.refresh_token, store_key: Secret::new(self.store_key.expose()) })
    }
}

type Account = (String, String);

/// The **renewed** sessions the keyring did not take, by add-on and account: newer than what it has, so [`read`] gives them, and [`last_try`] tries them
/// once more when Shale ends. In memory only.
static UNKEPT: Mutex<BTreeMap<Account, Pair>> = Mutex::new(BTreeMap::new());

fn unkept() -> MutexGuard<'static, BTreeMap<Account, Pair>> {
    UNKEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// The sessions that are queued or being written on the keyring's thread (`jobs`), and the ends of Shale that wait for them.
struct Open {
    jobs: usize,
    ends: usize,
}

static OPEN: Mutex<Open> = Mutex::new(Open { jobs: 0, ends: 0 });
static DONE: Condvar = Condvar::new();

fn open() -> MutexGuard<'static, Open> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner())
}

/// A session on its way to the keyring: the end of Shale waits for it ([`last_try`]) until it is dropped, after its answer, on a refusal and on a panic.
pub struct OpenJob(());

impl OpenJob {
    pub fn new() -> OpenJob {
        open().jobs += 1;
        OpenJob(())
    }
}

impl Drop for OpenJob {
    fn drop(&mut self) {
        open().jobs -= 1;
        DONE.notify_all();
    }
}

/// Tests: whether an end of Shale waits for a session that is still on its way.
#[cfg(test)]
pub fn end_waits() -> bool {
    open().ends > 0
}

fn wait_for_open_jobs() {
    let mut now = open();
    now.ends += 1;
    while now.jobs > 0 {
        now = DONE.wait(now).unwrap_or_else(|e| e.into_inner());
    }
    now.ends -= 1;
}

/// The accounts of sign-ins that did not end well. Their ids are random and never used again, so nothing is kept for them from then on.
static ABANDONED: Mutex<BTreeSet<Account>> = Mutex::new(BTreeSet::new());

fn abandoned(account: &Account) -> bool {
    ABANDONED.lock().unwrap_or_else(|e| e.into_inner()).contains(account)
}

/// Takes away what the keyring has of a sign-in that did not end well, and refuses what the add-on still sends for it (#1604). Only for an account that was
/// made for that sign-in.
pub fn abandon(addon: &str, account: &str) {
    ABANDONED.lock().unwrap_or_else(|e| e.into_inner()).insert((addon.to_string(), account.to_string()));
    clear(addon, account);
}

/// Keeps the session an add-on reported in `account/session`: the tokens and the store key go into the keyring, read back by the keyring layer. `Err`
/// says why not (no keyring, an unlock that was refused), and the add-on is told. A sign-in (it names its device) that is not kept is nowhere; a renewal
/// that is not kept is held in memory, for the running program.
pub fn keep(addon: &str, session: &AccountSession) -> Result<(), String> {
    let pair = Pair::of(&session.session)?;
    let account = (addon.to_string(), session.account.clone());
    let given_up = || Err("the sign-in was given up".to_string());
    if abandoned(&account) {
        return given_up();
    }
    let kept = pair.store(addon, &session.account);
    // (given up while the keyring was writing: what it wrote goes again)
    if abandoned(&account) {
        clear(addon, &session.account);
        return given_up();
    }
    match &kept {
        Ok(()) => {
            unkept().remove(&account);
        }
        Err(_) if session.device_id.is_none() => {
            unkept().insert(account, pair);
        }
        Err(_) => {}
    }
    kept
}

/// The end of Shale: waits for the sessions that are on their way to the keyring, then stores the renewed ones it did not take, `wait` at most for all of
/// it. One that still fails is lost.
pub fn last_try(wait: Duration) {
    if open().jobs == 0 && unkept().is_empty() {
        return;
    }
    let (done, ended) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().name("chat-keyring-end".into()).spawn(move || {
        wait_for_open_jobs();
        for ((addon, account), pair) in std::mem::take(&mut *unkept()) {
            if let Err(why) = pair.store(&addon, &account) {
                tracing::warn!(extension = %addon, account = %account, "a renewed sign-in could not be kept, a new sign-in will be needed: {why}");
            }
        }
        let _ = done.send(());
    });
    if started.is_ok() && ended.recv_timeout(wait).is_err() {
        tracing::warn!("the system keyring did not answer in time: a renewed sign-in was not kept");
    }
}

/// Why the session of an account could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// The keyring did not answer: the sign-in may well be there, and it is tried again (CHAT-231).
    Silent,
    /// The entries are there and cannot be used: the account is asked to sign in again.
    Unusable(String),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unread::Silent => f.write_str("The system keyring did not answer."),
            Unread::Unusable(why) => f.write_str(why),
        }
    }
}

/// The session of `account` for its `account/open`; none when the account has not signed in (no tokens: it signs in first). `Err` when the keyring did
/// not answer, or the entries are there and cannot be used (the tokens are no JSON, the store key is gone): never opened with half a session.
pub fn read(addon: &str, account: &str) -> Result<Option<HostSession>, Unread> {
    if let Some(pair) = unkept().get(&(addon.to_string(), account.to_string())) {
        return pair.session().map(Some);
    }
    let find = |field: &str| crate::secrets::addon_secret_answer(addon, account, field).map_err(|_| Unread::Silent);
    let Some(tokens) = find(TOKENS)? else { return Ok(None) };
    let store_key = find(STORE_KEY)?.ok_or_else(|| Unread::Unusable("the key of this account's store is not in the system keyring any more".to_string()))?;
    Pair { tokens: Zeroizing::new(tokens.expose().to_string()), store_key }.session().map(Some)
}

/// Forgets the session of `account` (it was signed out or removed): the keyring entries go.
pub fn clear(addon: &str, account: &str) {
    unkept().remove(&(addon.to_string(), account.to_string()));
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

    // spec: EXT-171, CHAT-230
    #[test]
    fn ext_171_a_session_goes_into_the_keyring_of_its_add_on_and_comes_back_for_account_open() {
        let s = session("sess-1", Some("REFRESH-SECRET"));
        s.validate().unwrap();
        assert!(read("matrix", "sess-1").unwrap().is_none(), "no session before the sign-in");
        keep("matrix", &s).unwrap();
        assert_eq!(read("matrix", "sess-1").unwrap().map(|h| h.to_wire()), Some(s.session.clone()));
        // the entries are the add-on keyring layer's, as EXT-049 names them, and the text of the tokens is what the first client kept
        assert_eq!(crate::secrets::addon_secret("matrix", "sess-1", STORE_KEY).unwrap().expose(), "STORE-SECRET");
        let stored: serde_json::Value = serde_json::from_str(crate::secrets::addon_secret("matrix", "sess-1", TOKENS).unwrap().expose()).unwrap();
        assert_eq!(stored, serde_json::json!({"access_token": "ACCESS-SECRET", "refresh_token": "REFRESH-SECRET"}));
        // another add-on and another account have none
        assert!(read("mail", "sess-1").unwrap().is_none());
        assert!(read("matrix", "sess-2").unwrap().is_none());
        // a renewed session replaces the old one; a server with no refresh token has none
        keep("matrix", &session("sess-1", None)).unwrap();
        assert!(read("matrix", "sess-1").unwrap().unwrap().refresh_token.is_none());
        clear("matrix", "sess-1");
        assert!(read("matrix", "sess-1").unwrap().is_none(), "signed out");
    }

    // spec: CHAT-230, EXT-171
    #[test]
    fn chat_230_a_keyring_that_refuses_keeps_no_part_of_the_session_and_says_why() {
        crate::secrets::pretend_no_keyring(true);
        let why = keep("matrix", &session("sess-7", Some("REFRESH-SECRET"))).unwrap_err();
        crate::secrets::pretend_no_keyring(false);
        assert!(why.contains("no system keyring") && why.contains("never written to a file"), "{why}");
        assert!(read("matrix", "sess-7").unwrap().is_none(), "no tokens and no store key were kept anywhere");
        assert!(crate::secrets::addon_secret("matrix", "sess-7", STORE_KEY).is_none() && crate::secrets::addon_secret("matrix", "sess-7", TOKENS).is_none());
    }

    // spec: EXT-171
    #[test]
    fn ext_171_half_a_session_is_an_error_and_never_a_session() {
        crate::secrets::set_addon_secret("matrix", "sess-3", TOKENS, "{\"access_token\":\"A\"}");
        assert!(read("matrix", "sess-3").unwrap_err().to_string().contains("store"), "tokens without the store key");
        crate::secrets::set_addon_secret("matrix", "sess-4", TOKENS, "not json");
        crate::secrets::set_addon_secret("matrix", "sess-4", STORE_KEY, "k");
        assert!(read("matrix", "sess-4").unwrap_err().to_string().contains("damaged"));
        clear("matrix", "sess-3");
        clear("matrix", "sess-4");
    }

    // spec: EXT-171
    #[test]
    fn ext_171_what_the_host_holds_of_a_session_is_a_secret_that_prints_a_length() {
        keep("matrix", &session("sess-6", Some("REFRESH-SECRET"))).unwrap();
        let held = read("matrix", "sess-6").unwrap().unwrap();
        let shown = format!("{:?}{:?}{:?}", held.access_token, held.refresh_token, held.store_key);
        for secret in ["ACCESS-SECRET", "REFRESH-SECRET", "STORE-SECRET"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        clear("matrix", "sess-6");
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

    fn pair(account: &str, device: Option<&str>, access: &str, key: &str) -> AccountSession {
        AccountSession { account: account.into(), device_id: device.map(str::to_string), session: SessionSecret { access_token: ChatSecret::new(access), refresh_token: None, store_key: ChatSecret::new(key) } }
    }

    fn held(account: &str) -> (String, String) {
        let s = read("matrix", account).unwrap().expect("a session");
        (s.access_token.expose().to_string(), s.store_key.expose().to_string())
    }

    fn stored(account: &str) -> Option<String> {
        crate::secrets::addon_secret("matrix", account, TOKENS).map(|t| t.expose().to_string())
    }

    // spec: CHAT-231, EXT-171
    #[test]
    fn chat_231_a_keyring_that_does_not_answer_is_never_an_account_that_is_not_signed_in() {
        let account = "silent-read";
        keep("matrix", &pair(account, Some("DEV"), "A1", "K1")).unwrap();
        crate::secrets::FAULTS.set_silent(account, true);
        assert_eq!(read("matrix", account).unwrap_err(), Unread::Silent);
        // and nothing is written over what could not be read
        assert!(keep("matrix", &pair(account, Some("DEV"), "A2", "K2")).unwrap_err().contains("did not answer"));
        crate::secrets::FAULTS.set_silent(account, false);
        assert_eq!(held(account), ("A1".to_string(), "K1".to_string()));
        clear("matrix", account);
    }

    // spec: EXT-171, CHAT-230
    #[test]
    fn ext_171_a_new_pair_that_is_stored_only_in_part_never_mixes_two_sign_ins() {
        let account = "half-pair";
        keep("matrix", &pair(account, Some("DEV"), "A1", "K1")).unwrap();
        // the tokens of the new sign-in are refused after its key was stored: the old pair is put back whole
        crate::secrets::FAULTS.set_refused(account, TOKENS, true);
        assert!(keep("matrix", &pair(account, Some("DEV2"), "A2", "K2")).is_err());
        assert_eq!(crate::secrets::addon_secret("matrix", account, STORE_KEY).unwrap().expose(), "K1");
        assert!(stored(account).is_none_or(|t| !t.contains("A2")));
        crate::secrets::FAULTS.set_refused(account, TOKENS, false);
        // a renewal does not write the store key again
        keep("matrix", &pair(account, Some("DEV"), "A1", "K1")).unwrap();
        crate::secrets::FAULTS.set_refused(account, STORE_KEY, true);
        keep("matrix", &pair(account, None, "A3", "K1")).unwrap();
        assert_eq!(held(account), ("A3".to_string(), "K1".to_string()));
        // a new pair whose key is refused leaves the old one
        assert!(keep("matrix", &pair(account, Some("DEV4"), "A4", "K4")).is_err());
        assert!(stored(account).is_none_or(|t| !t.contains("A4")));
        assert_eq!(crate::secrets::addon_secret("matrix", account, STORE_KEY).unwrap().expose(), "K1");
        crate::secrets::FAULTS.set_refused(account, STORE_KEY, false);
        clear("matrix", account);
    }

    // spec: EXT-171
    #[test]
    fn ext_171_a_renewal_the_keyring_refuses_stays_the_session_of_this_run_and_is_tried_again_at_the_end() {
        let account = "unkept";
        keep("matrix", &pair(account, Some("DEV"), "A1", "K1")).unwrap();
        crate::secrets::FAULTS.set_refused(account, TOKENS, true);
        assert!(keep("matrix", &pair(account, None, "A2", "K1")).is_err());
        assert_eq!(held(account).0, "A2", "a helper that starts again gets the newest tokens");
        assert!(stored(account).unwrap().contains("A1"));
        crate::secrets::FAULTS.set_refused(account, TOKENS, false);
        last_try(Duration::from_secs(20));
        assert!(stored(account).unwrap().contains("A2"));
        clear("matrix", account);
    }
}
