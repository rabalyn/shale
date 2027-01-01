//! An account (KOW-013): the address of a KitchenOwl, with the path it is served below, and what was learned about its server while the
//! helper runs. The token stays with the host, which adds it to the requests to this account's server only.

use crate::clean;
use crate::version::Standing;
use serde_json::Value;
use shale_source_protocol::AccountRecord;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

/// The longest address of an account, so that every address made below it still fits the protocol.
const MAX_BASE: usize = 1024;

/// The address of a KitchenOwl: `scheme://host[:port]` in lower case without the default port, and the path below the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Base {
    origin: String,
    path: String,
}

/// The scheme, the host and the rest of a plain web address; None for any other text.
fn split(url: &str) -> Option<(String, String, String, &str)> {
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
    Some((scheme, host, origin, path))
}

/// A path without a step that leaves it, written plainly or encoded.
fn stays(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    !lower.contains("%2e") && !lower.contains("%2f") && !path.split('/').any(|s| s == "." || s == "..")
}

impl Base {
    /// The address as typed into the form: https, or http on this computer.
    pub fn parse(url: &str) -> Option<Base> {
        let url = url.trim();
        let (scheme, host, origin, path) = split(url)?;
        let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") || host.ends_with(".localhost");
        if scheme != "https" && !(scheme == "http" && local) {
            return None;
        }
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let plain = segments.iter().all(|s| s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-')));
        if !plain || !stays(path) || url.len() > MAX_BASE {
            return None;
        }
        let path = segments.iter().map(|s| format!("/{s}")).collect();
        Some(Base { origin, path })
    }

    /// The address of a request to the API; `tail` is what follows `/api/`.
    pub fn api(&self, tail: &str) -> String {
        format!("{}{}/api/{tail}", self.origin, self.path)
    }
}

/// The names of the people of the households, by their number, and whether they were asked for.
#[derive(Debug, Default)]
pub struct People {
    pub names: BTreeMap<u64, String>,
    pub asked: bool,
}

/// One account: its address and what the helper learned while it runs. A changed record makes a new one, so all of it is forgotten.
#[derive(Debug)]
pub struct AccountConfig {
    /// The id the host names the account by.
    pub id: String,
    pub base: Base,
    standing: Mutex<Option<Standing>>,
    people: Mutex<People>,
    /// What the last overview read of each household, for the one reading that follows it.
    answers: Mutex<BTreeMap<u64, Value>>,
}

impl AccountConfig {
    pub fn from_record(id: &str, record: &AccountRecord) -> Option<AccountConfig> {
        let base = Base::parse(&record.url)?;
        Some(AccountConfig { id: id.to_string(), base, standing: Mutex::new(None), people: Mutex::new(People::default()), answers: Mutex::default() })
    }

    pub fn standing(&self) -> MutexGuard<'_, Option<Standing>> {
        self.standing.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn people(&self) -> MutexGuard<'_, People> {
        self.people.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keeps the answers of an overview in the place of those before.
    pub fn keep_answers(&self, answers: BTreeMap<u64, Value>) {
        *self.answers.lock().unwrap_or_else(|e| e.into_inner()) = answers;
    }

    /// The answers of the last overview, once: whoever takes them leaves none, so that none is shown a second time.
    pub fn take_answers(&self) -> BTreeMap<u64, Value> {
        std::mem::take(&mut self.answers.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
