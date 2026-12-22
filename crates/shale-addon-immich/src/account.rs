//! An account (IMM-002): the address of an Immich, with the path it is served below, whether to search by content, and what was learned
//! about its server while the helper runs. The key stays with the host, which adds it to the requests to this account's server only.

use crate::clean;
use serde_json::Value;
use shale_source_protocol::AccountRecord;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Mutex, MutexGuard};

/// The longest address of an account, so that every address made below it still fits the protocol.
const MAX_BASE: usize = 1024;

/// The most file names remembered for one account.
const MAX_NAMES: usize = 256;

/// The address of an Immich: `scheme://host[:port]` in lower case without the default port, and the path below the host.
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
        let Parts { scheme, host, origin, path } = split(url).ok_or("Type the address of your Immich, for example https://photos.example.")?;
        let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost");
        if scheme != "https" && !(scheme == "http" && local) {
            return Err("The address must be https (http only on this computer).".into());
        }
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let plain = segments.iter().all(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-')));
        if !plain || !stays(path) || url.len() > MAX_BASE {
            return Err("The path of the address is not one Immich can be served below.".into());
        }
        let path = segments.iter().map(|s| format!("/{s}")).collect();
        Ok(Base { origin, path })
    }

    /// The address of a request to the API; `tail` is what follows `/api/`.
    pub fn api(&self, tail: &str) -> String {
        format!("{}{}/api/{tail}", self.origin, self.path)
    }

    /// The page of the asset `id`, as a person opens it (IMM-006). The id is checked by the caller ([`crate::asset::is_uuid`]).
    pub fn page(&self, id: &str) -> String {
        format!("{}{}/photos/{id}", self.origin, self.path)
    }

    /// What follows this address in `url`, from the `/` on, without query and fragment; None for an address of another place.
    pub fn below<'a>(&self, url: &'a str) -> Option<&'a str> {
        let parts = split(url)?;
        let rest = parts.path.strip_prefix(self.path.as_str())?;
        (parts.origin == self.origin && rest.starts_with('/') && stays(rest)).then_some(rest)
    }
}

/// One account: its settings, and what the helper learned while it runs. A changed record makes a new one, so all of it is forgotten.
#[derive(Debug)]
pub struct AccountConfig {
    /// The id the host names the account by.
    pub id: String,
    pub base: Base,
    /// Whether a search also asks Immich's smart search.
    pub search_content: bool,
    /// The server said that smart search is off: it is not asked again (IMM-003).
    pub smart_off: AtomicBool,
    /// The key was refused the albums: they are not asked for again (IMM-007).
    pub no_albums: AtomicBool,
    /// The file names of assets seen, by id, for the name of a small picture (IMM-009).
    names: Mutex<HashMap<String, String>>,
}

impl AccountConfig {
    pub fn from_record(id: &str, record: &AccountRecord) -> Result<AccountConfig, String> {
        let base = Base::parse(&record.url)?;
        let search_content = record.values.get("search_content").and_then(Value::as_bool).unwrap_or(true);
        Ok(AccountConfig { id: id.to_string(), base, search_content, smart_off: AtomicBool::new(false), no_albums: AtomicBool::new(false), names: Mutex::new(HashMap::new()) })
    }

    fn names(&self) -> MutexGuard<'_, HashMap<String, String>> {
        self.names.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn remember(&self, id: &str, name: &str) {
        if name.is_empty() {
            return;
        }
        let mut names = self.names();
        if names.len() >= MAX_NAMES && !names.contains_key(id) {
            names.clear();
        }
        names.insert(id.to_string(), name.to_string());
    }

    pub fn name_of(&self, id: &str) -> Option<String> {
        self.names().get(id).cloned()
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
