//! The sink's settings as the helper reads them (XWIKI-002, XWIKI-040, XWIKI-047, XWIKI-053, XWIKI-054, XWIKI-160): `url`, `wiki`, the list `homes` (each row a
//! home folder and its `space`), `login` and `user` of the block `sinks.xwiki.push` of the vault; the plain `home` and `space` of the time before the list are
//! read as one row while the list has none. A secret is never here: the host holds the password and the cookie and adds the
//! one the `login` names to each request (EXT-135), so the settings only say `{"stored": true}` for them.

use crate::address::{check_parts, check_server, parse_typed, show, split, Split};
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

/// One home folder and the target it is pushed into (XWIKI-053, XWIKI-054, XWIKI-160).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    /// the folder of the vault that is the target, vault-relative with `/`; empty: the top of the vault (XWIKI-053)
    pub home: String,
    /// the names of the target: a space and the nested pages below it (XWIKI-054)
    pub target: Vec<String>,
}

impl Home {
    /// The target as a person reads it: `Main / Departments / Team X`.
    pub fn space(&self) -> String {
        show(&self.target)
    }

    /// The home folder as a person reads it: the folder, or the whole vault for the top of it.
    pub fn folder(&self) -> String {
        if self.home.is_empty() {
            "the whole vault".to_string()
        } else {
            self.home.clone()
        }
    }
}

/// What a push needs to know of the XWiki.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// `https://host[:port][/context]`, no trailing slash
    pub server: String,
    pub wiki: String,
    /// the home folders with their targets, at least one; none of two homes nor of two targets is equal to or inside another (XWIKI-160)
    pub homes: Vec<Home>,
    /// the one home was read from the plain `home` and `space` of the settings before the list `homes` (XWIKI-160): the dry run says so
    pub old_settings: bool,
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

/// The target of one home: the typed names, else the page address's, else the vault's name (XWIKI-002, XWIKI-054, XWIKI-055).
fn target_of(typed: &str, address: Option<&Split>, vault_name: &str) -> Result<Vec<String>, String> {
    let typed = parse_typed(typed);
    let names = if typed.iter().all(String::is_empty) { address.map(|s| s.space.clone()).unwrap_or_default() } else { typed };
    // (nothing typed and no page address: the name of the vault's folder, as before the move, XWIKI-002)
    let names = if names.is_empty() { default_target(vault_name)? } else { names };
    check_parts(&names)
}

/// The names of a home folder, compared without regard to case as the vault's names are.
fn folder_names(home: &str) -> Vec<String> {
    home.split('/').filter(|p| !p.is_empty()).map(str::to_lowercase).collect()
}

/// The names of a target as the pages get them, compared without regard to case.
fn space_names(target: &[String]) -> Vec<String> {
    target.iter().map(|p| page_name(p).to_lowercase()).collect()
}

/// Whether one path of names is the other or below it.
fn overlaps(a: &[String], b: &[String]) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// XWIKI-160: no two homes are equal or nested, and no two targets either, so a home never writes into another home's tree. The error names both rows
/// (counted from 1 as the settings page shows them) and not what was typed.
pub fn check_homes(homes: &[Home]) -> Result<(), String> {
    for (i, later) in homes.iter().enumerate() {
        for (j, earlier) in homes.iter().enumerate().take(i) {
            if overlaps(&folder_names(&later.home), &folder_names(&earlier.home)) {
                return Err(format!("Row {} and row {} name the same home folder or one inside the other: the home folders may not overlap", j + 1, i + 1));
            }
            if overlaps(&space_names(&later.target), &space_names(&earlier.target)) {
                return Err(format!("Row {} and row {} have the same target or one below the other: a home may not write into the pages of another", j + 1, i + 1));
            }
        }
    }
    Ok(())
}

/// The homes of the settings: the rows of `homes`, or, while it has none, the plain `home` and `space` as one row (and `true`, XWIKI-160).
fn homes_of(settings: &Value, address: Option<&Split>, vault_name: &str) -> Result<(Vec<Home>, bool), String> {
    let Some(rows) = settings.get("homes").and_then(Value::as_array).filter(|rows| !rows.is_empty()) else {
        let one = Home { home: home_of(text(settings, "home"))?, target: target_of(text(settings, "space"), address, vault_name)? };
        return Ok((vec![one], true));
    };
    let mut homes = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let n = i + 1;
        let home = home_of(text(row, "home")).map_err(|e| format!("Row {n}: {e}"))?;
        let target = target_of(text(row, "space"), address, vault_name).map_err(|e| format!("Row {n}: {e}"))?;
        homes.push(Home { home, target });
    }
    check_homes(&homes)?;
    Ok((homes, false))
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
        let (homes, old_settings) = homes_of(settings, from_address.as_ref(), vault_name)?;
        let login = match text(settings, "login") {
            "" | "basic" => Login::Basic,
            "cookie" => Login::Cookie,
            _ => return Err("the login is neither a user name with a password nor a browser session".into()),
        };
        Ok(Config { server, wiki, homes, old_settings, login })
    }

    /// The part of the download paths of this wiki that comes before `/bin/download/…` (XWIKI-146): the path of the server's address (`https://host/ctx` gives
    /// `/ctx`, an address with no path gives nothing), so a page holds a root-relative path and no host name. `None` for a wiki other than the main one (`xwiki`):
    /// a sub-wiki has other paths, so a video there is a link.
    pub fn download_base(&self) -> Option<String> {
        if !self.wiki.eq_ignore_ascii_case("xwiki") {
            return None;
        }
        let rest = self.server.split_once("://").map_or(self.server.as_str(), |(_, rest)| rest);
        Some(rest.find('/').map_or("", |at| &rest[at..]).trim_end_matches('/').to_string())
    }

    /// The targets as a person reads them: `Main / Departments / Team X`, several one after the other with `; ` between.
    pub fn spaces(&self) -> String {
        self.homes.iter().map(Home::space).collect::<Vec<_>>().join("; ")
    }
}
