//! Where the secrets of an account come from and go to (CHAT-005, EXT-171): the crate has no keyring. The host reads the access and refresh
//! tokens and the store's passphrase from its keyring and hands them over in `account/open`; a session that is made or renewed goes back in the
//! request `account/session`, whose answer says whether the host kept it. [`Sessions`] is that seam: the protocol server's is [`Handover`], a program that runs the crate in process
//! may give its own (the keyring of the window).

use crate::net::BoxFuture;
use futures_util::future::{select, Either};
use matrix_sdk::{SessionChange, SessionTokens};
use std::collections::HashMap;
use std::future::pending;
use std::pin::{pin, Pin};
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::broadcast::Receiver;
use tokio::time::{sleep, Sleep};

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

/// The pauses before a renewed session that was not kept is offered again; after the last one, the next renewal is the next try.
pub const RETRY_PAUSES: [Duration; 5] = [Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(120), Duration::from_secs(600), Duration::from_secs(1800)];

/// Keeps the session of one account as the server renews it, until `changes` ends. Every renewal is saved **at once**, so what stays unsaved after a kill is
/// only what was under way; a newer one takes the place of one that waits, so the newest is kept last (the host keeps them in the order they are sent).
/// `save` saves the tokens as they are now. One that is not kept is offered again after each of `pauses`; `told` hears it once, until a save works again.
/// `ended` hears that the server ended the session.
pub(crate) async fn keep_renewals(mut changes: Receiver<SessionChange>, mut save: impl FnMut() -> Option<Kept>, pauses: &[Duration], mut told: impl FnMut(String), mut ended: impl FnMut()) {
    enum Next {
        Change(Result<SessionChange, RecvError>),
        Answer(Result<(), String>),
        Again,
    }
    let (mut saving, mut waiting): (Option<Kept>, Option<Pin<Box<Sleep>>>) = (None, None);
    let (mut tries, mut said, mut open) = (0, false, true);
    while open || saving.is_some() || waiting.is_some() {
        let next = {
            let change = pin!(async {
                if open {
                    changes.recv().await
                } else {
                    pending().await
                }
            });
            let done = pin!(async {
                if let Some(answer) = &mut saving {
                    Next::Answer(answer.await)
                } else if let Some(pause) = &mut waiting {
                    pause.await;
                    Next::Again
                } else {
                    pending().await
                }
            });
            match select(change, done).await {
                Either::Left((change, _)) => Next::Change(change),
                Either::Right((next, _)) => next,
            }
        };
        match next {
            Next::Change(Ok(SessionChange::TokensRefreshed) | Err(RecvError::Lagged(_))) => (saving, waiting, tries) = (save(), None, 0),
            Next::Change(Ok(SessionChange::UnknownToken(_))) => ended(),
            Next::Change(Err(RecvError::Closed)) => open = false,
            Next::Answer(Ok(())) => (saving, tries, said) = (None, 0, false),
            Next::Answer(Err(why)) => {
                saving = None;
                if !said {
                    told(why);
                    said = true;
                }
                if let Some(pause) = pauses.get(tries) {
                    waiting = Some(Box::pin(sleep(*pause)));
                    tries += 1;
                }
            }
            Next::Again => (saving, waiting) = (save(), None),
        }
    }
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

    /// Runs [`keep_renewals`] over `renewals` renewals (the access token is the number of the save), with `answers` of the host in order (then yes).
    fn renew(renewals: usize, answers: &[bool], pauses: usize) -> (Vec<usize>, Vec<String>) {
        let (changes, receiver) = tokio::sync::broadcast::channel(64);
        for _ in 0..renewals {
            changes.send(SessionChange::TokensRefreshed).unwrap();
        }
        drop(changes);
        let (saved, told) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(Vec::new())));
        let (saves, tells, mut answers) = (saved.clone(), told.clone(), answers.iter().copied().collect::<std::collections::VecDeque<_>>());
        let save = move || -> Option<Kept> {
            let mut all = saves.lock().unwrap();
            let number = all.len() + 1;
            all.push(number);
            let yes = answers.pop_front().unwrap_or(true);
            Some(Box::pin(std::future::ready(if yes { Ok(()) } else { Err(format!("no {number}")) })))
        };
        let pauses = vec![Duration::from_millis(1); pauses];
        tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap().block_on(keep_renewals(receiver, save, &pauses, move |why| tells.lock().unwrap().push(why), || {}));
        let (saved, told) = (saved.lock().unwrap().clone(), told.lock().unwrap().clone());
        (saved, told)
    }

    // spec: EXT-171
    #[test]
    fn ext_171_every_renewed_session_is_saved_at_once_in_order_so_the_newest_is_kept_last() {
        let (saved, told) = renew(3, &[], 5);
        assert_eq!(saved, [1, 2, 3], "each when it came, none waited for the one before");
        assert!(told.is_empty());
    }

    // spec: EXT-171
    #[test]
    fn ext_171_a_renewed_session_the_host_cannot_keep_is_offered_again_and_the_person_is_told_once() {
        let (saved, told) = renew(1, &[false, false], 5);
        assert_eq!((saved, told), (vec![1, 2, 3], vec!["no 1".to_string()]));
        // the tries end: as many as there are pauses, after the first save
        let (saved, told) = renew(1, &[false; 9], 2);
        assert_eq!((saved.len(), told.len()), (3, 1));
    }
}
