//! The sink's settings as the helper reads them (XWIKI-002, XWIKI-040, XWIKI-047, XWIKI-053, XWIKI-054): `url`, `wiki`, `space`, `home`, `login`
//! and `user` of the block `sinks.xwiki.push` of the vault. A secret is never here: the host holds the password and the cookie and adds the
//! one the `login` names to each request (EXT-135), so the settings only say `{"stored": true}` for them.

use crate::address::{check_parts, check_server, parse_typed, show, split};
use crate::names::page_name;
use serde_json::Value;

/// How the host signs in (XWIKI-047).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Login {
    /// a user name and password through HTTP Basic, which the host adds
    Basic,
    /// the cookies of a browser session, which the host adds; a write also carries the form token (XWIKI-049)
    Cookie,
}

/// What a push needs to know of the XWiki.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// `https://host[:port][/context]`, no trailing slash
    pub server: String,
    pub wiki: String,
    /// the names of the target: a space and the nested pages below it (XWIKI-054)
    pub target: Vec<String>,
    /// the folder of the vault that is the target, vault-relative with `/`; empty: the top of the vault (XWIKI-053)
    pub home: String,
    pub login: Login,
}

fn text<'a>(settings: &'a Value, key: &str) -> &'a str {
    settings.get(key).and_then(Value::as_str).map_or("", str::trim)
}

/// The server of an address that is no page address: `https://host[:port][/context]`, without a trailing slash (XWIKI-002). The host has
/// checked the origin already (EXT-135); this is the helper's own look at the part it builds its requests from.
pub fn server_of(address: &str) -> Result<String, String> {
    let address = address.trim().trim_end_matches('/');
    let Some((scheme, rest)) = address.split_once("://") else { return Err("the address must start with https://".into()) };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err("the address must start with https://".into());
    }
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    if authority.contains('@') {
        return Err("the address holds a user name or a password: leave it out".into());
    }
    if path.contains(['?', '#']) || path.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("the address holds a query, a fragment or a space: give the address of the XWiki alone".into());
    }
    check_server(&scheme, authority)?;
    Ok(format!("{scheme}://{authority}{path}"))
}

/// The target when the settings name none: the vault's name (XWIKI-002), if it is a clean name of a page.
fn default_target(vault_name: &str) -> Result<Vec<String>, String> {
    let name = vault_name.trim();
    if name.is_empty() {
        return Err("no target is set: type the space of the XWiki that is to hold the notes, such as Main / Team X".into());
    }
    let clean = page_name(name);
    if clean != name {
        return Err(format!("the vault's name holds a character that XWiki cannot take in a name (. : \\ / @ ^ % ? # and others): set the target in the settings, such as “{clean}”"));
    }
    Ok(vec![name.to_string()])
}

/// The home folder of the settings (XWIKI-053): empty is the top of the vault; otherwise folder names below the vault, no `..`, no hidden
/// folder, no drive and no backslash.
pub fn home_of(typed: &str) -> Result<String, String> {
    let typed = typed.trim().trim_matches('/');
    if typed.is_empty() {
        return Ok(String::new());
    }
    for part in typed.split('/') {
        if part.is_empty() || part.starts_with('.') || part.contains(['\\', ':']) || part.chars().any(char::is_control) {
            return Err("the home folder is no folder below the vault: use a path such as Work/Wiki, with / between the folders".into());
        }
    }
    Ok(typed.to_string())
}

impl Config {
    /// The settings of the push or the check. An address that is a page address of the XWiki (`…/bin/view/Main/Team/`) also gives the wiki and
    /// the target, when the settings name none (XWIKI-055); with none at all the target is the name of the vault's folder, `vault_name` (XWIKI-002). The
    /// error is a sentence that does not repeat what was typed.
    pub fn from_settings(settings: &Value, vault_name: &str) -> Result<Config, String> {
        let url = text(settings, "url");
        if url.is_empty() {
            return Err("no address of the XWiki is set".into());
        }
        let (server, from_address) = match split(url) {
            Ok(s) => (s.server.clone(), Some(s)),
            Err(_) => (server_of(url)?, None),
        };
        let wiki = Some(text(settings, "wiki")).filter(|w| !w.is_empty()).map(str::to_string).or_else(|| from_address.as_ref().map(|s| s.wiki.clone())).unwrap_or_else(|| "xwiki".to_string());
        if !wiki.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-')) {
            return Err("the wiki is no name of a wiki".into());
        }
        let typed = parse_typed(text(settings, "space"));
        let names = if typed.iter().all(String::is_empty) { from_address.map(|s| s.space).unwrap_or_default() } else { typed };
        // (nothing typed and no page address: the name of the vault's folder, as before the move, XWIKI-002)
        let names = if names.is_empty() { default_target(vault_name)? } else { names };
        let target = check_parts(&names)?;
        let login = match text(settings, "login") {
            "" | "basic" => Login::Basic,
            "cookie" => Login::Cookie,
            _ => return Err("the login is neither a user name with a password nor a browser session".into()),
        };
        Ok(Config { server, wiki, target, home: home_of(text(settings, "home"))?, login })
    }

    /// The target as a person reads it: `Main / Departments / Team X`.
    pub fn space(&self) -> String {
        show(&self.target)
    }
}
