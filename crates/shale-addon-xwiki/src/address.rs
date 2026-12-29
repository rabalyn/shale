//! The target of the XWiki export as names, and a pasted page address split into its parts (XWIKI-054 to XWIKI-056). Everything here is
//! pure: text in, text out, no vault, no network. The helper reads the sink's `url` setting through [`split`], so a pasted page address
//! also sets the server, the wiki and the target (EXT-141).
//!
//! The address forms are the ones a stock XWiki 18.4 writes (the `Assumed` list in the report of #1111):
//! - `https://host[:port][/context]/bin/view/<Space>/<Nested>/…/` and the same ending in `/WebHome`, with the names percent-encoded
//!   (a dot or a slash of a name's own is `%2E` and `%2F`), also `/bin/edit/…` as the browser shows it while a page is edited;
//! - `https://host[:port][/context]/wiki/<wiki>/view/<Space>/…` for a wiki of its own (the path-based multi-wiki address);
//! - a `?query` and a `#fragment` after it, which are left out.
//!
//! A segment is read as XWiki writes it: percent-decoded, then a backslash escapes the character after it (`\.`).

use super::names::page_name;

/// The most characters of one name (as XWIKI-002).
const MAX_NAME: usize = 250;

/// The parts of a page address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    /// scheme, host, port and the context path, no trailing slash: `https://host/xwiki`
    pub server: String,
    /// the wiki: the one of a `/wiki/<name>/view/` address, else `xwiki` (the main wiki)
    pub wiki: String,
    /// the space and the nested pages below it, as the address names them (decoded, not yet checked as page names: [`check_parts`])
    pub space: Vec<String>,
}

/// Split a page address of an XWiki into the server, the wiki and the space path (XWIKI-055). The error is a sentence that does not repeat the
/// address (it may hold a password, SEC-010).
pub fn split(address: &str) -> Result<Split, String> {
    let address = address.trim();
    let Some((scheme, rest)) = address.split_once("://") else {
        return Err("this is no page address: it has to start with https://".into());
    };
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "https" && scheme != "http" {
        return Err("this is no page address: it has to start with https://".into());
    }
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    if authority.contains('@') {
        return Err("the address holds a user name or a password: leave it out, the login is chosen below".into());
    }
    if authority.is_empty() {
        return Err("the address names no server".into());
    }
    // the fragment and the query are no part of the page
    let path = path.split('#').next().unwrap_or("");
    let path = path.split('?').next().unwrap_or("");
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    let (context, wiki, rest) = locate(&segments)?;
    let server = format!("{scheme}://{authority}{}", context.iter().map(|s| format!("/{s}")).collect::<String>());
    check_server(scheme.as_str(), authority)?;
    let mut space = Vec::new();
    for raw in rest {
        space.push(segment(raw)?);
    }
    // `…/Team/` ends in an empty segment, `…/Team/WebHome` is the page of the space `Team`
    if space.last().is_some_and(|s| s.is_empty()) {
        space.pop();
    }
    if space.last().is_some_and(|s| s == "WebHome") {
        space.pop();
    }
    if space.is_empty() {
        return Err("the address names no space: paste the address of the page that is to hold the notes, such as …/bin/view/Main/Team/".into());
    }
    Ok(Split { server, wiki, space })
}

/// The segments before the marker (the context path of the server), the wiki, and the segments after it.
fn locate<'a>(segments: &[&'a str]) -> Result<(Vec<&'a str>, String, Vec<&'a str>), String> {
    for i in 0..segments.len() {
        let at = |k: usize| segments.get(i + k).map(|s| s.to_ascii_lowercase());
        match segments[i] {
            "bin" if matches!(at(1).as_deref(), Some("view" | "edit")) => return Ok((segments[..i].to_vec(), "xwiki".into(), segments[i + 2..].to_vec())),
            "wiki" if matches!(at(2).as_deref(), Some("view" | "edit")) => {
                let wiki = segment(segments[i + 1])?;
                if wiki.is_empty() || !wiki.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-')) {
                    return Err("the wiki in the address is no name of a wiki".into());
                }
                return Ok((segments[..i].to_vec(), wiki, segments[i + 3..].to_vec()));
            }
            _ => {}
        }
    }
    Err("this is no page address of an XWiki: it has no /bin/view/ or /wiki/…/view/ in it".into())
}

/// One segment of the path as the name it stands for: percent-decoded, then the escapes of a reference (`\.`) removed.
fn segment(raw: &str) -> Result<String, String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = raw.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
            let Some(b) = hex else { return Err("the address has a broken %-escape".into()) };
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let decoded = String::from_utf8(out).map_err(|_| "the address holds a name that is no valid text".to_string())?;
    let mut name = String::new();
    let mut chars = decoded.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(next) => name.push(next),
                None => return Err("the address ends a name with a lone backslash".into()),
            }
        } else {
            name.push(c);
        }
    }
    Ok(name)
}

/// One part of the target as a page name (XWIKI-056): no empty part, no control character, at most 250 characters, none of the characters
/// that XWiki's references use. The error says what is wrong and not what was typed.
pub fn check_part(raw: &str) -> Result<String, &'static str> {
    let name = raw.trim();
    if name.is_empty() {
        Err("is empty")
    } else if name.chars().any(char::is_control) {
        Err("holds a control character")
    } else if name.chars().count() > MAX_NAME {
        Err("is longer than 250 characters")
    } else if page_name(name) != name {
        Err("holds a character that XWiki cannot take in a name (. : \\ / @ ^ % ? # and others)")
    } else {
        Ok(name.to_string())
    }
}

/// Every part of a target checked, at least one; the error names the part by its place ("Part 2 of the target …").
pub fn check_parts(parts: &[String]) -> Result<Vec<String>, String> {
    if parts.is_empty() {
        return Err("the target needs at least one name".into());
    }
    parts.iter().enumerate().map(|(i, p)| check_part(p).map_err(|why| format!("part {} of the target {why}", i + 1))).collect()
}

/// A typed target, `Main / Departments / Team X`, as its names: split at every `/`, each name trimmed. Empty text has no names. Not checked
/// ([`check_parts`]).
pub fn parse_typed(text: &str) -> Vec<String> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    text.split('/').map(|p| p.trim().to_string()).collect()
}

/// The names as a person reads them: `Main / Departments / Team X`.
pub fn show(parts: &[String]) -> String {
    parts.join(" / ")
}

/// The server part of an address as the host would take it (https, or http for this computer only, SEC-001): a host, an optional port of
/// digits, nothing else. The messages never repeat what was typed (it may hold a password, SEC-010).
pub(crate) fn check_server(scheme: &str, authority: &str) -> Result<(), String> {
    let (host, port) = match authority.strip_prefix('[') {
        Some(rest) => {
            let (inside, after) = rest.split_once(']').ok_or("the server part of the address is not usable")?;
            (format!("[{inside}]"), after.strip_prefix(':').map(str::to_string).or_else(|| after.is_empty().then(String::new)).ok_or("the server part of the address is not usable")?)
        }
        None => match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.to_string()),
            None => (authority.to_string(), String::new()),
        },
    };
    let host_chars = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']' | ':');
    if host.is_empty() || !host.chars().all(host_chars) || !port.chars().all(|c| c.is_ascii_digit()) || port.parse::<u32>().is_ok_and(|p| p > 65535) {
        return Err("the server part of the address is not usable".into());
    }
    let lower = host.to_ascii_lowercase();
    let local = matches!(lower.as_str(), "localhost" | "127.0.0.1" | "[::1]") || lower.ends_with(".localhost");
    if scheme == "http" && !local {
        return Err("only https:// addresses are used (http:// only for a server on this computer)".into());
    }
    Ok(())
}
