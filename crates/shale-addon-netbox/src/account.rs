//! An account (NBX-002): the address of a NetBox, with the path it is served below, and the types it searches. The token stays with the
//! host, which adds it to the requests to this account's server only.

use crate::clean;
use crate::custom::Named;
use crate::facts::Facts;
use crate::kinds::{Kind, KINDS};
use serde_json::Value;
use shale_source_protocol::AccountRecord;
use std::sync::{Arc, Mutex, MutexGuard};

/// The longest address of an account, so that every address made below it still fits the protocol.
const MAX_BASE: usize = 1024;

/// The address of a NetBox: `scheme://host[:port]` in lower case without the default port, and the path below the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    origin: String,
    path: String,
}

/// An address taken apart; the query and the fragment are left out.
struct Parts<'a> {
    scheme: String,
    host: String,
    origin: String,
    path: &'a str,
}

/// The parts of a plain web address; None for any other text.
fn split(url: &str) -> Option<Parts<'_>> {
    if url.contains('\\') || !clean::is_address(&url.to_ascii_lowercase()) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.rfind(':') {
        Some(at) if !authority[at..].contains(']') => (&authority[..at], Some(&authority[at + 1..])),
        _ => (authority, None),
    };
    let host = host.to_ascii_lowercase();
    let v6 = host.starts_with('[') && host.ends_with(']');
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') || (v6 && matches!(c, '[' | ']' | ':'));
    if host.is_empty() || !host.chars().all(plain) {
        return None;
    }
    let default_port = if scheme == "https" { 443 } else { 80 };
    let origin = match port.map(str::parse::<u16>) {
        None => format!("{scheme}://{host}"),
        Some(Ok(n)) if n == default_port => format!("{scheme}://{host}"),
        Some(Ok(n)) => format!("{scheme}://{host}:{n}"),
        Some(Err(_)) => return None,
    };
    let path = tail.split(['?', '#']).next().unwrap_or("");
    Some(Parts { scheme, host, origin, path })
}

/// A path without a step that leaves it, written plainly or encoded.
fn stays(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    !lower.contains("%2e") && !lower.contains("%2f") && !path.split('/').any(|s| s == "." || s == "..")
}

impl Base {
    /// The address as typed into the form: https, or http on this computer.
    pub fn parse(url: &str) -> Result<Base, String> {
        let url = url.trim();
        let Parts { scheme, host, origin, path } = split(url).ok_or("Type the address of your NetBox, for example https://netbox.example.")?;
        let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost");
        if scheme != "https" && !(scheme == "http" && local) {
            return Err("The address must be https (http only on this computer).".into());
        }
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let plain = segments.iter().all(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-')));
        if !plain || !stays(path) || url.len() > MAX_BASE {
            return Err("The path of the address is not one NetBox can be served below.".into());
        }
        let path = segments.iter().map(|s| format!("/{s}")).collect();
        Ok(Base { origin, path })
    }

    /// The address of a request to the API; `tail` is what follows `/api/`.
    pub fn api(&self, tail: &str) -> String {
        format!("{}{}/api/{tail}", self.origin, self.path)
    }

    /// The page of the object `id` of a type, as a person opens it.
    pub fn page(&self, kind: &Kind, id: u64) -> String {
        format!("{}{}/{}/{id}/", self.origin, self.path, kind.path)
    }

    /// What follows this address in `url`, from the `/` on, without query and fragment; None for an address of another place.
    pub fn below<'a>(&self, url: &'a str) -> Option<&'a str> {
        let parts = split(url)?;
        let rest = parts.path.strip_prefix(self.path.as_str())?;
        (parts.origin == self.origin && rest.starts_with('/') && stays(rest)).then_some(rest)
    }
}

/// The settings of one account that the add-on uses.
#[derive(Debug, Clone)]
pub struct AccountConfig {
    /// The id the host names the account by.
    pub id: String,
    pub base: Base,
    /// The types a search asks, in the order of [`KINDS`].
    pub kinds: Vec<&'static Kind>,
    /// The custom fields to search (NBX-020).
    pub custom: Named,
    /// What was learned of them (NBX-020): in memory only, so it goes with the record.
    facts: Arc<Mutex<Facts>>,
}

impl AccountConfig {
    pub fn from_record(id: &str, record: &AccountRecord) -> Result<AccountConfig, String> {
        let base = Base::parse(&record.url)?;
        let chosen = |k: &&Kind| record.values.get(k.setting).and_then(Value::as_bool).unwrap_or(k.on_by_default);
        let custom = Named::read(record.values.get("custom_fields"));
        Ok(AccountConfig { id: id.to_string(), base, kinds: KINDS.iter().filter(chosen).collect(), custom, facts: Arc::default() })
    }

    pub fn facts(&self) -> MutexGuard<'_, Facts> {
        self.facts.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
