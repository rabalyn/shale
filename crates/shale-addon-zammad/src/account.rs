//! The settings of a Zammad account as the host sends them (EXT-104, ZAM-001) and the check of the account (ZAM-002). The host
//! owns the account (`[[addons.zammad.accounts]]`, drawn from the manifest's `account_schema`) and sends the account's
//! settings object, without the token, with a request that needs it (`settings`); the token never reaches the add-on (EXT-094).

use crate::client::{Client, Error};
use crate::clock::months_before;
use crate::query::Query;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use shale_addon_sdk::host::Host;

/// The overlap of an incremental run: it asks from this long before the start of the last good run (ZAM-032). Fixed; the setting
/// "Look back days" of the first versions is gone (#1094), and one that an older settings file still holds is not read.
pub const MARGIN_SECS: i64 = 86_400;

/// The settings of one Zammad account that the add-on uses: the address of the instance, the queries and the sync settings
/// of ZAM-031 to ZAM-057. The host's own fields (name, folder, schedule) are not the add-on's business.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountConfig {
    /// The address of the instance: `https`, or `http` on this computer (SOC-015).
    pub url: String,
    /// The queries that choose the tickets (ZAM-013).
    pub queries: Vec<Query>,
    /// Only tickets last updated within this many days are synced; 0: no limit (ZAM-124).
    pub max_age_days: u32,
    /// A seed that would fetch more tickets than this asks first (ZAM-031); 0: never asks.
    pub ask_above: u32,
    /// The biggest attachment that is downloaded, in megabytes (ZAM-053).
    pub max_file_mb: u32,
    /// Custom ticket attributes written as `zammad-<name>` (ZAM-057).
    pub extra_fields: Vec<String>,
    /// The attribute of a Zammad user that holds the organisation's user ID; its value is `org-user-id` in the contact note
    /// (ZAM-063). Empty: none.
    pub user_id_field: String,
    /// The age limit of the fetch in months (ZAM-049): the narrower of the fetch window and a confirmed retention, as the host
    /// works it out; a ticket last updated before it is not fetched. None: every ticket.
    pub horizon_months: Option<u32>,
}

impl Default for AccountConfig {
    fn default() -> AccountConfig {
        AccountConfig { url: String::new(), queries: vec![], max_age_days: 0, ask_above: 2000, max_file_mb: 25, extra_fields: vec![], user_id_field: String::new(), horizon_months: None }
    }
}

/// A number the host may have written as a whole or as a float; anything else is no number.
fn number(v: &Value, key: &str) -> Option<u32> {
    let n = v.get(key)?;
    n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64)).map(|n| n.min(u64::from(u32::MAX)) as u32)
}

/// The custom attributes: a list of names, or one text of names separated by commas (a text field of the account form).
fn names(v: &Value) -> Vec<String> {
    let list: Vec<String> = match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        Value::String(s) => s.split(',').map(str::to_string).collect(),
        _ => vec![],
    };
    list.into_iter().map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect()
}

impl AccountConfig {
    /// The settings as the host sent them: a field that is missing or not what it should be has its default, so one wrong
    /// value does not cost the others.
    pub fn from_json(v: &Value) -> AccountConfig {
        let d = AccountConfig::default();
        AccountConfig {
            url: v.get("url").and_then(Value::as_str).unwrap_or("").to_string(),
            queries: v.get("queries").and_then(Value::as_array).map(|a| a.iter().filter_map(|q| serde_json::from_value::<Query>(q.clone()).ok()).collect()).unwrap_or_default(),
            max_age_days: number(v, "max_age_days").unwrap_or(d.max_age_days),
            ask_above: number(v, "ask_above").unwrap_or(d.ask_above),
            max_file_mb: number(v, "max_file_mb").unwrap_or(d.max_file_mb),
            extra_fields: v.get("extra_fields").map(names).unwrap_or_default(),
            user_id_field: v.get("user_id_field").and_then(Value::as_str).unwrap_or("").trim().to_string(),
            horizon_months: number(v, "horizon_months").filter(|m| *m > 0),
        }
    }

    /// The oldest `updated_at` a run at `now` (seconds since 1970) asks for: the narrower of the account's age limit and the global
    /// fetch window (ZAM-124, ZAM-049), both counted back from `now`. None: every ticket.
    pub fn cutoff(&self, now: i64) -> Option<i64> {
        let horizon = self.horizon_months.map(|m| months_before(now, m));
        let limit = (self.max_age_days > 0).then(|| now - i64::from(self.max_age_days) * 86_400);
        horizon.into_iter().chain(limit).max()
    }

    /// The largest file that is listed with a request, in bytes (a bigger one is linked back to the ticket).
    pub fn max_file_bytes(&self) -> u64 {
        u64::from(self.max_file_mb) * 1_000_000
    }
}

/// What the check of an account found out (ZAM-002, ZAM-019).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

/// The check of the account: who the token is, whether it may read tickets, whether the search has an index. A token without
/// `ticket.agent` is not refused by Zammad (findings §8), so the right is found by asking for another user: that answers 200
/// with it and 403 without it.
pub fn check(client: &Client, host: &mut dyn Host) -> Result<Checked, Error> {
    let me = client.me(host)?;
    let other = if me.id == 1 { 2 } else { 1 };
    let can_read_tickets = match client.user(host, other) {
        Ok(_) => true,
        Err(Error::Status { code: 403, .. }) => false,
        // no such user: the id is free on this instance, and the answer says nothing about the right
        Err(Error::Status { code: 404, .. }) => me.can_read_tickets(),
        Err(e) => return Err(e),
    };
    let search_index = if can_read_tickets { client.has_search_index(host).ok() } else { None };
    Ok(Checked { name: me.name, login: me.login, roles: me.roles, can_read_tickets, search_index })
}

/// A failed check in the words the account form shows (ZAM-002): a refused token, an address that is not reachable or not
/// Zammad, and a certificate that is not trusted each say so.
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
