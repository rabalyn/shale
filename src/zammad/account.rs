//! A Zammad account as the settings file holds it (ZAM-001): a name, the address of the instance,
//! the vault folder, the queries and the sync settings, without the token (ZAM-003: the keyring
//! holds it, `secrets::zammad_*`), and the check of the account (ZAM-002).

use super::client::{Client, Error};
use super::query::Query;
use crate::http_curl;
use crate::secret::Secret;
use serde::{Deserialize, Serialize};

/// The folder of the ticket notes when the account names none (ZAM-001), **below the addons folder** (ZAM-045,
/// ADR-0058): the notes below it (`<YYYY>/<MM>/`, ZAM-050) and the files (`data/<YYYY>/<MM>/`, ZAM-053) are
/// derived from it (`sync.rs`, `attachments::dir_of`) through `addons::source_path`, the ignore, guard and usage
/// rules take it from here (`gitsync::ignore::Sources`).
pub const DEFAULT_FOLDER: &str = "Zammad-Tickets";

/// The settings of one Zammad account. The token is not part of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZammadAccount {
    /// Any unique name; it is also the `zammad-account` of the notes and part of the keyring entry.
    pub name: String,
    /// The address of the instance: `https`, or `http` on this computer (SOC-015).
    pub url: String,
    /// The folder of the ticket notes, relative to the addons folder (ZAM-045); empty: the default.
    pub folder: String,
    /// The queries that choose the tickets (ZAM-013).
    pub queries: Vec<Query>,
    /// A run when Shale starts (ZAM-033).
    pub sync_on_start: bool,
    /// Hours between two runs; 0: no regular run (ZAM-033).
    pub sync_hours: u32,
    /// Days an incremental run looks back before the last good run (ZAM-032).
    pub margin_days: u32,
    /// A seed that would fetch more tickets than this asks first (ZAM-031); 0: never asks.
    pub ask_above: u32,
    /// The biggest attachment that is downloaded, in megabytes (ZAM-053).
    pub max_file_mb: u32,
    /// Custom ticket attributes written as `zammad-<name>` (ZAM-057).
    pub extra_fields: Vec<String>,
    /// The attribute of a Zammad user that holds the organisation's user ID (a custom attribute of the user record), first
    /// step of the matching with the own address book (ZAM-063); empty: the step is skipped.
    pub user_id_field: String,
    /// The property of an own contact note that holds the same ID (ZAM-063); empty: the step is skipped.
    pub own_id_property: String,
}

impl Default for ZammadAccount {
    fn default() -> ZammadAccount {
        ZammadAccount {
            name: String::new(),
            url: String::new(),
            folder: DEFAULT_FOLDER.into(),
            queries: vec![],
            sync_on_start: true,
            sync_hours: 1,
            margin_days: 1,
            ask_above: 2000,
            max_file_mb: 25,
            extra_fields: vec![],
            user_id_field: String::new(),
            own_id_property: String::new(),
        }
    }
}

impl ZammadAccount {
    /// The address without a trailing slash.
    pub fn base(&self) -> String {
        self.url.trim().trim_end_matches('/').to_string()
    }

    /// The folder of the notes, as typed or the default.
    pub fn folder_or_default(&self) -> String {
        let f = self.folder.trim().trim_matches('/');
        if f.is_empty() {
            DEFAULT_FOLDER.into()
        } else {
            f.to_string()
        }
    }

    /// What is wrong with the account's settings, in a sentence; None when it can be saved.
    pub fn problem(&self, others: &[&str]) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("The account needs a name.".into());
        }
        if others.iter().any(|o| o.eq_ignore_ascii_case(self.name.trim())) {
            return Some("Another Zammad account has this name.".into());
        }
        if let Err(e) = http_curl::check_url(self.base().as_str()) {
            return Some(format!("The address: {e}."));
        }
        // the folder is a name below the addons folder (ADDON-002, ADDON-003); an empty one is the default
        if !self.folder.trim().is_empty() {
            if let Err(e) = crate::addons::path::check_relative(&self.folder) {
                return Some(format!("{}: {e}", crate::source_folders::Source::ZammadTickets.setting_name()));
            }
        }
        None
    }

    /// The seconds a run looks back before its last good start (ZAM-032).
    pub fn margin_secs(&self) -> i64 {
        i64::from(self.margin_days) * 86_400
    }

    /// The largest file that is downloaded, in bytes.
    pub fn max_file_bytes(&self) -> u64 {
        u64::from(self.max_file_mb) * 1_000_000
    }
}

/// An account as the settings file holds it: the account and, only when no system keyring took the
/// token, the token itself (the settings file can only be read by its owner).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ZammadAccountEntry {
    #[serde(flatten)]
    pub account: ZammadAccount,
    /// the token; empty while the keyring holds it
    #[serde(default, skip_serializing_if = "Secret::is_empty")]
    pub secret: Secret,
}

impl std::fmt::Debug for ZammadAccountEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZammadAccountEntry").field("account", &self.account).field("secret", &http_curl::redacted(self.secret.expose())).finish()
    }
}

impl ZammadAccountEntry {
    /// Keep the token of a new account in the keyring (blocking: the keyring may ask for its
    /// password), or in the entry when there is no keyring.
    pub fn new(account: ZammadAccount, token: &Secret) -> ZammadAccountEntry {
        let secret = crate::secrets::zammad_store_or_keep(&account.base(), &account.name, token);
        ZammadAccountEntry { account, secret }
    }

    /// The client of the account, with its token from the keyring or the entry (blocking, like `new`).
    pub fn client(&self) -> Result<Client, Error> {
        Client::for_account(&self.account.base(), &self.account.name, &self.secret)
    }
}

/// What the check of an account found out (ZAM-002, ZAM-019).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// the user of the token
    pub name: String,
    pub login: String,
    pub roles: Vec<String>,
    /// the token may read tickets (`ticket.agent`), found by asking for another user (findings §8)
    pub can_read_tickets: bool,
    /// the search has its full syntax (an index); None: not found out
    pub search_index: Option<bool>,
}

impl Checked {
    /// The result in words, one line each.
    pub fn lines(&self) -> Vec<String> {
        let who = if self.name.is_empty() { self.login.clone() } else { format!("{} ({})", self.name, self.login) };
        let mut out = vec![format!("Signed in as {who}, roles: {}.", if self.roles.is_empty() { "none".to_string() } else { self.roles.join(", ") })];
        out.push(if self.can_read_tickets {
            "The token may read tickets (ticket.agent).".into()
        } else {
            "The token may not read tickets: Zammad gives it no ticket.agent permission, so a search finds nothing. Make a new token with ticket.agent.".into()
        });
        if self.search_index == Some(false) {
            out.push("This Zammad seems to search without an index: the query syntax of the search box may not work fully.".into());
        }
        out
    }
}

/// The check of the account: who the token is, whether it may read tickets, whether the search has
/// an index. A token without `ticket.agent` is not refused by Zammad (findings §8), so the right is
/// found by asking for another user: that answers 200 with it and 403 without it.
pub fn check(client: &Client) -> Result<Checked, Error> {
    let me = client.me()?;
    let other = if me.id == 1 { 2 } else { 1 };
    let can_read_tickets = match client.user(other) {
        Ok(_) => true,
        Err(Error::Status { code: 403, .. }) => false,
        // no such user: the id is free on this instance, and the answer says nothing about the right
        Err(Error::Status { code: 404, .. }) => me.can_read_tickets(),
        Err(e) => return Err(e),
    };
    let search_index = if can_read_tickets { client.has_search_index().ok() } else { None };
    Ok(Checked { name: me.name, login: me.login, roles: me.roles, can_read_tickets, search_index })
}

/// A failed check in the words the account dialog shows (ZAM-002): a refused token, an address that
/// is not reachable or not Zammad, and a certificate that is not trusted each say so.
pub fn failure_text(e: &Error) -> String {
    match e {
        Error::Unauthorized => "Zammad refused the token. Check that it is correct, not expired and has the permission ticket.agent.".into(),
        Error::Network(m) if m.to_ascii_lowercase().contains("certificate") => format!("The certificate of the server is not trusted: {m}"),
        Error::Network(m) => format!("Zammad cannot be reached at this address: {m}"),
        Error::Parse(_) => "The address answers, but not like a Zammad server. Check the address (https://zammad.example, without a path).".into(),
        other => other.to_string(),
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
