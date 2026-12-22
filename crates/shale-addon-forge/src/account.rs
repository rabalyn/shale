//! The settings of a forge account as the host sends them (EXT-104, FRG-003) and the address of its API (FRG-004). The host owns the account
//! (`[[addons.forge.accounts]]`, drawn from the manifest's `account_schema`) and sends its record, without the token, in an `invoke` (`server.rs`); the token never
//! reaches the add-on (EXT-094, FRG-005): the record holds `{"stored": true}` where it is, and nothing here reads it.

use crate::error::ForgeError;
use serde_json::Value;
use shale_source_protocol::{AccountRecord, ForgeKind};

/// What "Check the account" found out (FRG-006): who the token is, in lines for the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    pub login: String,
    pub name: String,
    pub lines: Vec<String>,
}

/// The settings of one account that the add-on uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountConfig {
    /// The id the host names the account by (the `account` of every request).
    pub id: String,
    pub kind: ForgeKind,
    /// The address of the forge's web site as typed, cleaned to scheme, host and port.
    pub url: String,
    /// The address of the forge's API, without a trailing slash (FRG-004).
    pub api: String,
    /// The favourites (`owner/name`, on GitLab `group/subgroup/project`): what is counted and indexed (FRG-290, FRG-293). They do not limit what the account lists.
    pub repos: Vec<String>,
    /// The account may write (FRG-007); off by default.
    pub write: bool,
    /// How often the index looks for changes (the host's scheduler runs it); 0: never by itself.
    pub poll_minutes: u32,
}

/// Minutes between two runs of the index sync unless the person says otherwise (FRG-201).
pub const DEFAULT_POLL_MINUTES: u64 = 5;

/// The interval the settings name, as the host's scheduler reads it too (EXT-310): 0 is "only when Shale starts and by hand", anything else is at least 2 and at most 1440.
pub fn poll_minutes(typed: u64) -> u32 {
    if typed == 0 {
        0
    } else {
        u32::try_from(typed.clamp(2, 1440)).unwrap_or(1440)
    }
}

/// What is wrong with an address a token would go to, in a sentence: https, or http on this computer; no user name.
fn check_url(url: &str) -> Result<(), String> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("the address must not hold a space or a control character".into());
    }
    let Some((scheme, rest)) = url.split_once("://") else { return Err("the address must start with https://".into()) };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err("the address must not hold a user name or a password".into());
    }
    let host = if authority.starts_with('[') { authority.split_inclusive(']').next().unwrap_or("") } else { authority.split(':').next().unwrap_or("") };
    if host.is_empty() {
        return Err("the address has no server name".into());
    }
    match scheme.to_ascii_lowercase().as_str() {
        "https" => Ok(()),
        "http" if host == "localhost" || host == "127.0.0.1" || host == "[::1]" || host.ends_with(".localhost") => Ok(()),
        "http" => Err("the address must be https (http only on this computer)".into()),
        _ => Err("the address must start with https://".into()),
    }
}

/// `scheme://host[:port]` of an address, in lower case: the path, the query and the fragment of what was typed do not matter (FRG-004).
pub fn origin(url: &str) -> Result<String, ForgeError> {
    let url = url.trim();
    check_url(url).map_err(ForgeError::Setup)?;
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    Ok(format!("{}://{}", scheme.to_ascii_lowercase(), authority.to_ascii_lowercase()))
}

/// The path of an address a GitLab may be served below (a relative URL root, FRG-176): `/gitlab` of `https://host/gitlab/?x#y`, empty for none. The segments are plain
/// (letters, digits and `. _ ~ -`); a path that holds anything else is no prefix and is left out, so the credential's request cannot be steered by the typed address.
fn path_prefix(url: &str) -> String {
    let rest = url.trim().split_once("://").map_or("", |(_, r)| r);
    let path = rest.split(['?', '#']).next().unwrap_or("").split_once('/').map_or("", |(_, p)| p);
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let plain = segments.iter().all(|s| !matches!(*s, "." | "..") && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-')));
    if plain && !segments.is_empty() {
        format!("/{}", segments.join("/"))
    } else {
        String::new()
    }
}

/// The host of `https://host[:port]`, without a port.
fn host_of(origin: &str) -> &str {
    let rest = origin.split_once("://").map_or(origin, |(_, r)| r);
    if rest.starts_with('[') {
        rest.split_inclusive(']').next().unwrap_or("")
    } else {
        rest.split(':').next().unwrap_or("")
    }
}

/// The address of the API of an account (FRG-004): `github.com` is served by `https://api.github.com`, any other GitHub (an Enterprise server) by `<url>/api/v3`;
/// Gitea and Forgejo by `<url>/api/v1`, GitLab by `<url>/api/v4` below the path of its address, if it has one (FRG-176).
pub fn api_base(kind: ForgeKind, url: &str) -> Result<String, ForgeError> {
    let origin = origin(url)?;
    let host = host_of(&origin).to_string();
    match kind {
        ForgeKind::Github if matches!(host.as_str(), "github.com" | "www.github.com" | "api.github.com") && origin.starts_with("https://") => Ok("https://api.github.com".into()),
        ForgeKind::Github => Ok(format!("{origin}/api/v3")),
        ForgeKind::Gitea | ForgeKind::Forgejo => Ok(format!("{origin}/api/v1")),
        ForgeKind::Gitlab => Ok(format!("{origin}{}/api/v4", path_prefix(url))),
        ForgeKind::Unknown => Err(ForgeError::Setup("Say which kind of forge this is: github, gitea, forgejo or gitlab.".into())),
    }
}

/// The kind the form names, or the one the address says for the well-known hosts when the field is empty.
fn kind_of(typed: &str, origin: &str) -> Result<ForgeKind, ForgeError> {
    match typed.trim().to_ascii_lowercase().as_str() {
        "github" => Ok(ForgeKind::Github),
        "gitea" => Ok(ForgeKind::Gitea),
        "forgejo" | "codeberg" => Ok(ForgeKind::Forgejo),
        "gitlab" => Ok(ForgeKind::Gitlab),
        "" => match host_of(origin) {
            "github.com" | "www.github.com" | "api.github.com" => Ok(ForgeKind::Github),
            "gitlab.com" => Ok(ForgeKind::Gitlab),
            "codeberg.org" => Ok(ForgeKind::Forgejo),
            _ => Err(ForgeError::Setup("Say which kind of forge this is: github, gitea, forgejo or gitlab.".into())),
        },
        other => Err(ForgeError::Setup(format!("{:?} is not a kind of forge Shale knows: use github, gitea, forgejo or gitlab.", crate::sanitize::line(other, 40)))),
    }
}

/// A repository name that is safe in a path: `owner/name` or `group/subgroup/project` of letters, digits and `. _ ~ -`, no empty or dot segment.
pub fn repo_name_ok(name: &str) -> bool {
    let segments: Vec<&str> = name.split('/').collect();
    name.len() <= 200 && segments.len() >= 2 && segments.iter().all(|s| !s.is_empty() && !matches!(*s, "." | "..") && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-')))
}

/// The names of the favourites (the setting `repos`): the rows of the list (`{"name": …}`) or plain texts; one that is no repository name is left out.
fn repos_of(v: Option<&Value>) -> Vec<String> {
    // a list of rows, or one text of names separated by white space or commas
    let rows: Vec<Value> = match v {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::String(t)) => t.split(|c: char| c.is_whitespace() || c == ',').filter(|n| !n.is_empty()).map(|n| Value::String(n.to_string())).collect(),
        _ => return vec![],
    };
    let mut out: Vec<String> = Vec::new();
    for row in &rows {
        let name = row.get("name").and_then(Value::as_str).or_else(|| row.as_str()).unwrap_or("").trim();
        if repo_name_ok(name) && !out.iter().any(|o| o == name) {
            out.push(name.to_string());
        }
    }
    out
}

impl AccountConfig {
    /// The account from the host's record; a field that is missing has its default, a bad kind or address is said in words.
    pub fn from_record(id: &str, record: &AccountRecord) -> Result<AccountConfig, ForgeError> {
        let origin = origin(&record.url)?;
        let kind = kind_of(record.values.get("kind").and_then(Value::as_str).unwrap_or(""), &origin)?;
        let poll = record.values.get("poll_minutes").and_then(|n| n.as_u64().or_else(|| n.as_f64().filter(|f| *f >= 0.0).map(|f| f as u64))).unwrap_or(DEFAULT_POLL_MINUTES);
        Ok(AccountConfig {
            id: id.to_string(),
            kind,
            api: api_base(kind, &record.url)?,
            url: origin,
            repos: repos_of(record.values.get("repos")),
            write: record.values.get("write").and_then(Value::as_bool).unwrap_or(false),
            poll_minutes: poll_minutes(poll),
        })
    }

    /// A repository's path below the API: `owner/name`, each part encoded.
    pub fn repo_path(&self, repo: &str) -> String {
        repo.split('/').map(crate::client::encode).collect::<Vec<_>>().join("/")
    }
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
