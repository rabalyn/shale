//! How Shale signs in to the XWiki (XWIKI-010, XWIKI-047): a user name and password through HTTP Basic, or the session cookies of the
//! person's browser. [`cookie_line`] cleans what the person pastes into the one line that is kept in the keyring and sent as the `Cookie`
//! header; nothing here ever puts a cookie into an error, a debug output or a message.

use serde::{Deserialize, Serialize};

/// The words of a session that is over (XWIKI-050); the same in the command, the Settings page and the push task.
pub const EXPIRED: &str = "The XWiki session has expired: sign in again in the browser and paste the new cookie";

/// The words of a Basic login that the server treats as a guest's (XWIKI-062): a wrong password, or an account that may not sign in.
pub const NOT_SIGNED_IN: &str = "The XWiki did not sign the user in: the user name or password is wrong, or the account may not sign in";

/// The most bytes of the cookie line (a `Secret` is made of whole pages; a browser's cookies for one wiki are far smaller).
const MAX_LINE: usize = 3800;

/// Which login the vault's XWiki settings use (XWIKI-047).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LoginKind {
    /// a user name and password through HTTP Basic: the test stack and wikis with XWiki's own login form
    #[default]
    Basic,
    /// the session cookies of the browser, for a wiki that signs in through an identity provider
    Cookie,
}

/// What the attributes of a pasted `Set-Cookie` line are called: they are no cookies and are left out.
const ATTRIBUTES: [&str; 8] = ["path", "domain", "expires", "max-age", "samesite", "secure", "httponly", "partitioned"];

/// A character of a cookie name (RFC 6265: a token).
fn name_char(c: char) -> bool {
    c.is_ascii_graphic() && !"()<>@,;:\\\"/[]?={}".contains(c)
}

/// A character of a cookie value (RFC 6265 `cookie-octet`).
fn value_char(c: char) -> bool {
    c.is_ascii_graphic() && !matches!(c, '"' | ',' | ';' | '\\')
}

/// The cookies the person pasted, as the one line `name=value; name=value` (XWIKI-048). Both a bare line and a whole `Cookie:` header line
/// of the browser's developer tools are taken; only `name=value` pairs are kept (a `Path=/` or `HttpOnly` of a copied `Set-Cookie` is dropped,
/// a name that comes twice keeps its last value); a line break or another control character, a pair that is no cookie, text that is no
/// cookie at all and a line that is too long are refused. The error never repeats what was pasted.
pub fn cookie_line(pasted: &str) -> Result<String, String> {
    let text = pasted.trim();
    if text.chars().any(char::is_control) {
        return Err("the cookie must be one line with no line break or control character: copy only the value of the Cookie header".into());
    }
    let text = text.get(..7).filter(|head| head.eq_ignore_ascii_case("cookie:")).map_or(text, |_| text[7..].trim());
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for part in text.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let Some((name, value)) = part.split_once('=') else {
            if ATTRIBUTES.iter().any(|a| part.eq_ignore_ascii_case(a)) {
                continue;
            }
            return Err("a part of the cookie is no name=value pair: paste the cookies as name=value; name=value".into());
        };
        let (name, value) = (name.trim(), value.trim());
        if ATTRIBUTES.iter().any(|a| name.eq_ignore_ascii_case(a)) {
            continue;
        }
        if name.is_empty() || !name.chars().all(name_char) || !value.chars().all(value_char) {
            return Err("a cookie holds a character that a cookie cannot hold: paste the cookies as name=value; name=value".into());
        }
        match pairs.iter_mut().find(|(n, _)| *n == name) {
            Some(p) => p.1 = value,
            None => pairs.push((name, value)),
        }
    }
    if pairs.is_empty() {
        return Err("no cookie found: paste the cookies of the wiki, at least JSESSIONID, as name=value; name=value".into());
    }
    let line = pairs.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; ");
    if line.len() > MAX_LINE {
        return Err("the cookies are too long: paste only the cookies of the wiki's address (JSESSIONID and the remember-me cookies)".into());
    }
    Ok(line)
}

/// The names of the cookies of a cleaned line, for words that say what is stored (never the values).
pub fn cookie_names(line: &str) -> Vec<&str> {
    line.split(';').filter_map(|p| p.split_once('=').map(|(n, _)| n.trim())).collect()
}
