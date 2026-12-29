//! The seam between the window and the Matrix client (CHAT-150, CHAT-151, #761, #759, ADR-0072).
//!
//! `src/chat/` has no SDK types and is always compiled; the client is the Matrix add-on, a helper program that the window talks to through the protocol
//! (`extension::chat`, EXT-170). What the window needs of the client is here as plain types: the accounts on this computer ([`AccountRow`]), the commands of
//! the settings' sign-in ([`AccountCmd`]) and its answers ([`AccountEvent`]), and a [`RealBackend`] that hands out the [`ChatSource`] of an account.
//! The real one is made by `extension::chat::start`. The settings' sign-in is driven through this trait, so its tests use a backend of their own
//! (`signin_ui::tests`).

use super::{ChatAccountEntry, ChatSource};

/// The name of a command of the accounts: one value for the add-on, this backend and the settings (#1464).
pub use shale_source_protocol::AccountCommand;

/// An account as the Matrix client knows it (no secret in it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRow {
    /// the id of the account, which is also `ChatAccountEntry::id`
    pub id: String,
    pub user_id: String,
    pub device_id: String,
    pub homeserver: String,
    /// signed in with OAuth 2.0 (false: the older single sign-on)
    pub oauth: bool,
}

impl AccountRow {
    /// The entry of the settings file for this account.
    pub fn entry(&self) -> ChatAccountEntry {
        let name = self.user_id.trim_start_matches('@').split(':').next().unwrap_or_default().to_string();
        ChatAccountEntry { id: self.id.clone(), user_id: self.user_id.clone(), homeserver: self.homeserver.clone(), display_name: if name.is_empty() { self.user_id.clone() } else { name }, demo: false, ..Default::default() }
    }
}

/// How far a sign-in is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignInStep {
    Discovering,
    ClientRegistered,
    /// the browser was asked to open this address
    WaitingForBrowser {
        url: String,
    },
    Finishing,
}

impl SignInStep {
    /// What the settings say while the step is going on.
    pub fn text(&self) -> &'static str {
        match self {
            SignInStep::Discovering => "Looking up the server…",
            SignInStep::ClientRegistered => "Shale is known to the server's account service.",
            SignInStep::WaitingForBrowser { .. } => "Waiting for you in the browser…",
            SignInStep::Finishing => "Finishing the sign-in…",
        }
    }
}

/// What the settings ask of the accounts of the client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountCmd {
    /// open the browser to sign in: `target` is a user ID, a server name or an address; `legacy` asks for the
    /// older single sign-on
    SignIn {
        target: String,
        legacy: bool,
    },
    CancelSignIn,
    /// bring the accounts of earlier runs back (no browser, no network)
    Restore,
    /// end the device on the server and remove the account here
    SignOut {
        account: String,
    },
    /// remove the account here only
    ForgetLocally {
        account: String,
    },
    /// empty the SDK's cache of media of the account, and only that (CHAT-426): Data usage asks for it
    ClearMediaCache {
        account: String,
    },
    /// the sending settings (CHAT-516, CHAT-517): global, for every account
    Policy(super::SendPolicy),
}

/// What the client tells the settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountEvent {
    Progress(SignInStep),
    SignedIn {
        account: AccountRow,
        restored: bool,
    },
    RestoreFailed {
        account: AccountRow,
        message: String,
    },
    /// a part of `Restore`: the system keyring did not answer, so it is not known whether the account is signed in. It stays (CHAT-231)
    KeyringSilent {
        account: AccountRow,
    },
    /// the accounts on this computer (the end of `Restore`)
    Accounts(Vec<AccountRow>),
    SignedOut(AccountRow),
    Forgotten(AccountRow),
    /// the server ended the account's session: the person signs in again
    SessionEnded {
        account: String,
        message: String,
    },
    /// the answer to `ClearMediaCache`: the bytes given back, or why the cache could not be emptied
    MediaCacheCleared {
        account: String,
        result: Result<u64, String>,
    },
    /// a command did not work (`command` names it), in words. Every command ends with its result or with this, also when it panicked (#1464).
    Failed {
        command: AccountCommand,
        message: String,
    },
    /// a command panicked, which is an error in Shale: it ends with this answer, and the window says it in its own language (a thread of the backend has none). For the clear of
    /// a media cache `account` names the account, whose answer it is (#1464)
    Panicked {
        command: AccountCommand,
        account: Option<String>,
    },
}

/// The client behind the chat view: the accounts' commands and the source of each account.
pub trait RealBackend: Send + Sync {
    /// Queue a command; never waits.
    fn account(&self, cmd: AccountCmd);
    /// What arrived since the last call, in order; never waits.
    fn poll_accounts(&self) -> Vec<AccountEvent>;
    /// The source of an account (CHAT-150): it starts the account's sync.
    fn connect(&self, entry: &ChatAccountEntry) -> Box<dyn ChatSource>;
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-151
    #[test]
    fn an_account_row_makes_the_entry_of_the_settings() {
        let row = AccountRow { id: "m1".into(), user_id: "@ada:example.org".into(), device_id: "D".into(), homeserver: "https://example.org".into(), oauth: true };
        let e = row.entry();
        assert_eq!((e.id.as_str(), e.user_id.as_str(), e.display_name.as_str(), e.demo), ("m1", "@ada:example.org", "ada", false));
        let odd = AccountRow { user_id: "@:x".into(), ..row };
        assert_eq!(odd.entry().display_name, "@:x", "no name: the whole user ID");
    }
}
