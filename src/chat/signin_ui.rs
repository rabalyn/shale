//! The sign-in of Settings → Add-ons → Matrix (CHAT-010, CHAT-151, #759): what the person types, how far the sign-in is,
//! the accounts on this computer and the ones that need a new sign-in. A state machine over the plain
//! [`AccountEvent`]s of the client (`backend`), so it is tested with events that a test makes up.

use super::backend::{AccountCmd, AccountCommand, AccountEvent, AccountRow, SignInStep};
use super::ChatAccountEntry;
use crate::job_failure::Job;
use std::collections::{HashMap, HashSet};

/// Whether a sign-in is going on.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// asked for; no step has been reported yet
    Starting,
    Step(SignInStep),
}

/// What the settings file has to do after an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// the account is on this computer: it is in the list
    Add(ChatAccountEntry),
    /// the account is gone (signed out, or forgotten). `by_person`: the person asked to end it (Sign out, Forget locally); then what could not be sent goes with it
    /// (CHAT-575). "Sign in again" forgets the old session and is no removal by the person, and neither is an end the person did not ask for: nothing is deleted.
    Remove { account: String, by_person: bool },
    /// a sentence for the person (a toast)
    Notice(String),
    /// the client emptied (or could not empty) the media cache of an account: Data usage tells the person (CHAT-426)
    MediaCleared { account: String, result: Result<u64, String> },
}

#[derive(Clone, Debug, Default)]
pub struct SignInState {
    /// the user ID, server name or address that is typed
    pub target: String,
    /// the older single sign-on instead of the account service
    pub legacy: bool,
    pub phase: Phase,
    /// the last sign-in or sign-out problem, in words
    pub error: Option<String>,
    /// the accounts the client has on this computer (after `Restore`)
    rows: Vec<AccountRow>,
    /// the client has told which accounts it has
    pub listed: bool,
    /// account id → why it needs a new sign-in
    broken: HashMap<String, String>,
    /// accounts whose sign-out or forgetting is under way
    ending: HashSet<String>,
    /// the accounts whose forgetting is the first step of "Sign in again": no act of the person to end the account (CHAT-575)
    again: HashSet<String>,
}

/// "Looks like a user ID, a server or an address": nothing but a non-empty line.
fn clean(target: &str) -> String {
    target.trim().to_string()
}

impl SignInState {
    pub fn running(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// The command of the Sign in button, if there is something typed and no sign-in going on.
    pub fn start(&mut self) -> Option<AccountCmd> {
        let target = clean(&self.target);
        if target.is_empty() || self.running() {
            return None;
        }
        self.error = None;
        self.phase = Phase::Starting;
        Some(AccountCmd::SignIn { target, legacy: self.legacy })
    }

    /// "Sign in again" of an account: the user ID is the target, the old session is forgotten first.
    pub fn start_again(&mut self, user_id: &str, account: &str) -> Vec<AccountCmd> {
        if self.running() {
            return vec![];
        }
        self.error = None;
        self.phase = Phase::Starting;
        self.ending.insert(account.to_string());
        self.again.insert(account.to_string());
        vec![AccountCmd::ForgetLocally { account: account.to_string() }, AccountCmd::SignIn { target: user_id.to_string(), legacy: self.legacy }]
    }

    pub fn cancel(&mut self) -> Option<AccountCmd> {
        self.running().then_some(AccountCmd::CancelSignIn)
    }

    pub fn end(&mut self, account: &str, forget_only: bool) -> AccountCmd {
        self.error = None;
        self.ending.insert(account.to_string());
        // (a sign-out that the person asks for now is theirs, whatever an earlier "Sign in again" left)
        self.again.remove(account);
        if forget_only {
            AccountCmd::ForgetLocally { account: account.to_string() }
        } else {
            AccountCmd::SignOut { account: account.to_string() }
        }
    }

    pub fn busy(&self, account: &str) -> bool {
        self.ending.contains(account)
    }

    /// Why an account has to sign in again, if it does.
    pub fn broken(&self, account: &str) -> Option<&str> {
        self.broken.get(account).map(String::as_str)
    }

    /// Does the client have this account on this computer? (Unknown until it said.)
    pub fn known(&self, account: &str) -> bool {
        !self.listed || self.rows.iter().any(|r| r.id == account)
    }

    fn upsert(&mut self, row: &AccountRow) {
        match self.rows.iter_mut().find(|r| r.id == row.id) {
            Some(r) => *r = row.clone(),
            None => self.rows.push(row.clone()),
        }
    }

    /// Take in what the client said. The result is what the settings file and the person must hear.
    pub fn handle(&mut self, event: AccountEvent) -> Vec<Change> {
        match event {
            AccountEvent::Progress(step) => {
                // a late step of a sign-in that was cancelled is not a new sign-in
                if self.running() {
                    self.phase = Phase::Step(step);
                }
                vec![]
            }
            AccountEvent::SignedIn { account, restored } => {
                self.upsert(&account);
                self.broken.remove(&account.id);
                let mut out = vec![Change::Add(account.entry())];
                if !restored {
                    self.phase = Phase::Idle;
                    self.error = None;
                    self.target.clear();
                    out.push(Change::Notice(format!("Signed in as {}", account.user_id)));
                }
                out
            }
            // the account is there and not signed out: its source tells the state and tries the keyring again (CHAT-231)
            AccountEvent::KeyringSilent { account } => {
                self.upsert(&account);
                self.broken.remove(&account.id);
                vec![Change::Add(account.entry())]
            }
            AccountEvent::RestoreFailed { account, message } => {
                self.upsert(&account);
                self.broken.insert(account.id.clone(), message);
                vec![Change::Add(account.entry())]
            }
            AccountEvent::Accounts(rows) => {
                self.listed = true;
                self.rows = rows.clone();
                rows.iter().map(|r| Change::Add(r.entry())).collect()
            }
            AccountEvent::SignedOut(row) | AccountEvent::Forgotten(row) => {
                self.rows.retain(|r| r.id != row.id);
                self.broken.remove(&row.id);
                // the person's act: one that they asked for with Sign out or Forget locally, and not as a step of "Sign in again"
                let asked = self.ending.remove(&row.id);
                let again = self.again.remove(&row.id);
                vec![Change::Remove { account: row.id.clone(), by_person: asked && !again }]
            }
            AccountEvent::SessionEnded { account, message } => {
                self.broken.insert(account, message);
                vec![]
            }
            AccountEvent::MediaCacheCleared { account, result } => vec![Change::MediaCleared { account, result }],
            AccountEvent::Panicked { command, account } => {
                let message = Job::ChatAccounts.sentence();
                match (command, account) {
                    (AccountCommand::ClearMedia, Some(account)) => vec![Change::MediaCleared { account, result: Err(message) }],
                    (command, _) => self.handle(AccountEvent::Failed { command, message }),
                }
            }
            AccountEvent::Failed { command, message } => {
                match command {
                    AccountCommand::SignIn => {
                        self.phase = Phase::Idle;
                        // "cancelled" is the person's own doing
                        if message.to_lowercase().contains("cancel") {
                            return vec![Change::Notice("Sign-in cancelled".into())];
                        }
                        self.error = Some(message);
                    }
                    // (a failed sign-out or forgetting ends the wait of its buttons, whoever sent the name: `ForgetLocally` is the only name of the second)
                    AccountCommand::SignOut | AccountCommand::ForgetLocally => {
                        self.ending.clear();
                        self.again.clear();
                        self.error = Some(message);
                    }
                    // (any other command, and a name of a newer add-on: the problem is told, no wait of ours depends on it)
                    _ => self.error = Some(message),
                }
                vec![]
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: &str) -> AccountRow {
        AccountRow { id: format!("id-{n}"), user_id: format!("@{n}:x.org"), device_id: "D".into(), homeserver: "https://x.org".into(), oauth: true }
    }

    // spec: CHAT-151
    #[test]
    fn sign_in_needs_something_typed_runs_once_and_reports_each_step() {
        let mut s = SignInState::default();
        assert_eq!(s.start(), None, "nothing typed");
        s.target = "  @ada:x.org ".into();
        s.legacy = true;
        assert_eq!(s.start(), Some(AccountCmd::SignIn { target: "@ada:x.org".into(), legacy: true }));
        assert_eq!(s.phase, Phase::Starting);
        assert_eq!(s.start(), None, "one at a time");
        s.handle(AccountEvent::Progress(SignInStep::Discovering));
        s.handle(AccountEvent::Progress(SignInStep::WaitingForBrowser { url: "https://auth.x.org/a".into() }));
        assert_eq!(s.phase, Phase::Step(SignInStep::WaitingForBrowser { url: "https://auth.x.org/a".into() }));
        assert_eq!(s.cancel(), Some(AccountCmd::CancelSignIn));
        let out = s.handle(AccountEvent::SignedIn { account: row("ada"), restored: false });
        assert_eq!(out, [Change::Add(row("ada").entry()), Change::Notice("Signed in as @ada:x.org".into())]);
        assert!(!s.running() && s.target.is_empty() && s.error.is_none());
        assert_eq!(s.cancel(), None, "nothing to cancel");
    }

    // spec: CHAT-151
    #[test]
    fn a_failed_sign_in_says_why_and_a_cancelled_one_is_only_a_notice() {
        let mut s = SignInState { target: "x.org".into(), ..Default::default() };
        s.start();
        let out = s.handle(AccountEvent::Failed { command: AccountCommand::SignIn, message: "Could not reach a Matrix server at “x.org”".into() });
        assert!(out.is_empty() && !s.running());
        assert_eq!(s.error.as_deref(), Some("Could not reach a Matrix server at “x.org”"));
        s.start();
        assert!(s.error.is_none(), "a new try clears the old problem");
        let out = s.handle(AccountEvent::Failed { command: AccountCommand::SignIn, message: "The sign-in was cancelled.".into() });
        assert_eq!(out, [Change::Notice("Sign-in cancelled".into())]);
        assert!(s.error.is_none() && !s.running());
        // a step that arrives after the end does not start a sign-in
        s.handle(AccountEvent::Progress(SignInStep::Finishing));
        assert!(!s.running());
    }

    // spec: CHAT-151
    #[test]
    fn accounts_come_back_from_the_client_and_a_broken_one_offers_to_sign_in_again() {
        let mut s = SignInState::default();
        assert!(s.known("id-ada"), "unknown until the client said");
        let out = s.handle(AccountEvent::SignedIn { account: row("ada"), restored: true });
        assert_eq!(out, [Change::Add(row("ada").entry())], "a restore is not a new sign-in");
        let out = s.handle(AccountEvent::RestoreFailed { account: row("ben"), message: "the keyring entry is gone".into() });
        assert_eq!(out, [Change::Add(row("ben").entry())]);
        assert_eq!(s.broken("id-ben"), Some("the keyring entry is gone"));
        s.handle(AccountEvent::Accounts(vec![row("ada"), row("ben")]));
        assert!(s.listed && s.known("id-ada") && !s.known("id-zed"));
        s.handle(AccountEvent::SessionEnded { account: "id-ada".into(), message: "ended".into() });
        assert_eq!(s.broken("id-ada"), Some("ended"));
        // sign in again: forget the old session, then sign in with the user ID
        let cmds = s.start_again("@ben:x.org", "id-ben");
        assert_eq!(cmds, [AccountCmd::ForgetLocally { account: "id-ben".into() }, AccountCmd::SignIn { target: "@ben:x.org".into(), legacy: false }]);
        assert!(s.running() && s.busy("id-ben"));
        assert!(s.start_again("@ben:x.org", "id-ben").is_empty(), "one sign-in at a time");
        let out = s.handle(AccountEvent::Forgotten(row("ben")));
        assert_eq!(out, [Change::Remove { account: "id-ben".into(), by_person: false }], "sign in again forgets the old session and is no removal by the person (CHAT-575)");
        assert!(!s.busy("id-ben") && s.broken("id-ben").is_none());
        let out = s.handle(AccountEvent::SignedIn { account: AccountRow { id: "id-ben2".into(), ..row("ben") }, restored: false });
        assert_eq!(out.len(), 2);
        assert!(s.broken("id-ben2").is_none());
    }

    // spec: CRASH-012, CHAT-151
    #[test]
    fn signing_out_and_forgetting_remove_the_account_and_a_failure_leaves_it() {
        let mut s = SignInState::default();
        s.handle(AccountEvent::Accounts(vec![row("ada")]));
        assert_eq!(s.end("id-ada", false), AccountCmd::SignOut { account: "id-ada".into() });
        assert!(s.busy("id-ada"));
        let out = s.handle(AccountEvent::Failed { command: AccountCommand::SignOut, message: "The server could not end this sign-in".into() });
        assert!(out.is_empty() && !s.busy("id-ada"), "nothing was removed: the buttons are back");
        assert_eq!(s.error.as_deref(), Some("The server could not end this sign-in"));
        assert_eq!(s.end("id-ada", true), AccountCmd::ForgetLocally { account: "id-ada".into() });
        // spec: CRASH-012 (#1464): a forgetting that failed gives the buttons back, with the name the backend really uses
        s.handle(AccountEvent::Failed { command: AccountCommand::ForgetLocally, message: "no".into() });
        assert!(!s.busy("id-ada"), "the buttons of an account whose forgetting failed are not kept off");
        s.end("id-ada", true);
        let out = s.handle(AccountEvent::Forgotten(row("ada")));
        assert_eq!(out, [Change::Remove { account: "id-ada".into(), by_person: true }]);
        assert!(!s.known("id-ada"));
        let out = s.handle(AccountEvent::SignedOut(row("ada")));
        assert_eq!(out, [Change::Remove { account: "id-ada".into(), by_person: false }], "idempotent, and an end that nobody asked for is no act of the person");
        s.handle(AccountEvent::Failed { command: AccountCommand::Restore, message: "x".into() });
        assert_eq!(s.error.as_deref(), Some("x"));
    }

    // spec: CHAT-575
    #[test]
    fn chat_575_only_a_sign_out_or_forget_that_the_person_asked_for_is_their_removal() {
        let mut s = SignInState::default();
        s.handle(AccountEvent::Accounts(vec![row("ada")]));
        // Take out `self.again.insert(...)` in `start_again` and the first answer is a removal by the person: the messages of the account would be deleted by "Sign in again".
        s.start_again("@ada:x.org", "id-ada");
        assert_eq!(s.handle(AccountEvent::Forgotten(row("ada"))), [Change::Remove { account: "id-ada".into(), by_person: false }]);
        // the forget failed: the buttons are back, and a later Sign out of the same account is the person's act
        s.handle(AccountEvent::SignedIn { account: row("ada"), restored: false });
        s.start_again("@ada:x.org", "id-ada");
        s.handle(AccountEvent::Failed { command: AccountCommand::ForgetLocally, message: "no".into() });
        assert!(!s.busy("id-ada"));
        s.handle(AccountEvent::Failed { command: AccountCommand::SignIn, message: "The sign-in was cancelled.".into() });
        // Take out `self.again.clear()` of the failed forget (or the `again.remove` in `end`) and this removal is taken for a step of "Sign in again" and deletes nothing.
        assert_eq!(s.end("id-ada", false), AccountCmd::SignOut { account: "id-ada".into() });
        assert_eq!(s.handle(AccountEvent::SignedOut(row("ada"))), [Change::Remove { account: "id-ada".into(), by_person: true }]);
        // a forget that is answered while the sign-in again is still going, and then a real Sign out: the mark of "again" does not outlive the request of the person
        s.start_again("@ada:x.org", "id-ada");
        s.end("id-ada", false);
        assert_eq!(s.handle(AccountEvent::SignedOut(row("ada"))), [Change::Remove { account: "id-ada".into(), by_person: true }]);
        // an end that was not asked for at all (another window, the server) is no act of the person
        assert_eq!(s.handle(AccountEvent::Forgotten(row("ben"))), [Change::Remove { account: "id-ben".into(), by_person: false }]);
    }
}
