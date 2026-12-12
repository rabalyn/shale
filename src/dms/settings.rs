//! The Paperless-ngx settings of a vault (DMS-003, DMS-025, DMS-027, DMS-029): one server per vault, its base address and aliases,
//! the prefix of the `[[` completion and what a pick does. They are the vault's (`.shale/settings.json`, key `paperless`) and
//! travel with it; the token does not: it is a keyring secret of this computer (DMS-011, `secrets::paperless_*`).

use serde::{Deserialize, Serialize};

/// The prefix of the completion until the person changes it: `[[d ` (DMS-029).
pub const DEFAULT_PREFIX: &str = "d";
/// Prefixes that other completions use already (`[[p ` is the people picker); the person picks another.
const TAKEN_PREFIXES: [&str; 1] = ["p"];
/// The most aliases a vault keeps.
pub const MAX_ALIASES: usize = 8;

/// What a pick of a document does by default (DMS-039).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Pick {
    /// a Paperless link in the note
    #[default]
    Link,
    /// the PDF is saved into the vault and linked
    Download,
}

impl Pick {
    pub const ALL: [Pick; 2] = [Pick::Link, Pick::Download];

    pub fn label(self) -> &'static str {
        match self {
            Pick::Link => "Insert a link to the document in Paperless",
            Pick::Download => "Download the PDF into the vault and link it",
        }
    }
}

/// The Paperless part of the vault's settings. It is left out of the file while it is all default.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct PaperlessVault {
    /// The base address of the server (`https://paperless.example`); empty: no server.
    pub url: String,
    /// Other addresses the same server is known by: links to them are Paperless links too (DMS-057).
    pub aliases: Vec<String>,
    /// What follows `[[` to ask the server (`d` for `[[d `).
    pub prefix: String,
    pub pick: Pick,
}

impl Default for PaperlessVault {
    fn default() -> Self {
        PaperlessVault { url: String::new(), aliases: Vec::new(), prefix: DEFAULT_PREFIX.into(), pick: Pick::default() }
    }
}

impl PaperlessVault {
    pub fn is_default(&self) -> bool {
        *self == PaperlessVault::default()
    }

    /// A server is configured: the features of Paperless are there (DMS-030).
    pub fn is_configured(&self) -> bool {
        !self.url.is_empty()
    }

    /// The prefix in use: the saved one, or the default when the file holds none.
    pub fn prefix_or_default(&self) -> &str {
        if self.prefix.is_empty() {
            DEFAULT_PREFIX
        } else {
            &self.prefix
        }
    }
}

/// The base address of a server as it is kept (DMS-027): `https` (or `http` for this computer), no user name or password in it,
/// no query or fragment; a trailing slash and a `/api` suffix are removed.
pub fn clean_address(typed: &str) -> Result<String, String> {
    let mut url = typed.trim().trim_end_matches('/');
    if let Some(rest) = url.strip_suffix("/api") {
        url = rest.trim_end_matches('/');
    }
    if url.is_empty() {
        return Err("Type the address of the Paperless server, like https://paperless.example".into());
    }
    let authority = url.split_once("://").map_or("", |(_, r)| r.split('/').next().unwrap_or(""));
    if authority.contains('@') {
        return Err("The address must not hold a user name or a password: the token is typed on its own".into());
    }
    if url.contains(['?', '#']) {
        return Err("The address must not hold a query or a fragment".into());
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("The address must not hold blanks or control characters".into());
    }
    super::client::clean_base(url).map_err(|e| e.to_string())
}

/// The prefix of the completion (DMS-029): one to three letters or digits, not one another completion uses.
pub fn clean_prefix(typed: &str) -> Result<String, String> {
    let p = typed.trim().to_lowercase();
    if p.is_empty() || p.chars().count() > 3 || !p.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("The prefix is one to three letters or digits, like d".into());
    }
    if TAKEN_PREFIXES.contains(&p.as_str()) {
        return Err(format!("[[{p} is used by another completion: pick another prefix"));
    }
    Ok(p)
}

/// The aliases typed one per line (or separated by commas): each cleaned like the address, duplicates and the address itself dropped.
pub fn clean_aliases(typed: &str, base: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for line in typed.split(['\n', ',']).map(str::trim).filter(|l| !l.is_empty()) {
        let a = clean_address(line).map_err(|e| format!("{line}: {e}"))?;
        if a != base && !out.contains(&a) {
            out.push(a);
        }
    }
    if out.len() > MAX_ALIASES {
        return Err(format!("At most {MAX_ALIASES} aliases"));
    }
    Ok(out)
}

/// What a successful test of the connection found (DMS-028).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    /// the user of the token, as one plain line; empty when the server did not say
    pub user: String,
    /// how many documents the token may read
    pub documents: u64,
}

impl Checked {
    /// The lines the settings page shows.
    pub fn lines(&self) -> Vec<String> {
        let mut v = vec!["Paperless-ngx answers API version 10.".to_string()];
        if !self.user.is_empty() {
            v.push(format!("Signed in as {}.", self.user));
        }
        v.push(format!("The token may read documents ({} found).", self.documents));
        v
    }
}

#[cfg(all(test, unix))]
#[path = "settings_tests.rs"]
mod tests;
