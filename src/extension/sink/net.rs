//! The network of a sink (EXT-135): the address the person typed, the login the host adds, and nothing a helper can read of either. A sink
//! never gets a password, a token or a cookie: they are in the keyring under `shale-addon/<addon>/<sink>/<field>` and the host adds the one
//! the settings' `login` names to each `http/request`, to the origin of the settings and to no other.

use crate::connect::{ConnectAccount, Credentials, Grant};
use crate::extension::net::{Builder, NetAccount};
use serde_json::{Map, Value};
use shale_source_protocol::{SinkDecl, SinkLogin};
use std::sync::Arc;
use zeroize::Zeroizing;

/// What a request says when the keyring has no secret for the login.
const NOT_STORED: &str = "no login is stored for this sink: type it in Settings → Add-ons → Publishing and save it";

/// The origin (`https://host[:port]`) of the address the person typed: https, or `http://` for this computer only (SEC-001), with no user name
/// or password in it (SEC-010: such an address is not kept, and the message does not repeat it), no path.
pub fn origin_of(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("no address is set".into());
    }
    if typed.chars().any(|c| c.is_control() || c == ' ') {
        return Err("the address has a space or a control character in it".into());
    }
    let (scheme, rest) = typed.split_once("://").ok_or("the address must start with https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return Err("an address with a user name or password in it is not kept: type the address alone".into());
    }
    let host = if authority.ends_with(']') { authority } else { authority.rsplit_once(':').map_or(authority, |(h, _)| h) };
    let local = matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    match scheme.to_ascii_lowercase().as_str() {
        "https" => {}
        "http" if local => {}
        "http" => return Err("the address must start with https:// (http:// only for this computer)".into()),
        _ => return Err("the address must start with https://".into()),
    }
    if host.is_empty() {
        return Err("the address has no host".into());
    }
    Ok(format!("{}://{authority}", scheme.to_ascii_lowercase()))
}

/// The longest pasted text of cookies that is kept (XWIKI-048).
const MAX_COOKIE_BYTES: usize = 3800;

/// The attributes of a `Set-Cookie` line, which are no cookies (RFC 6265): dropped from a pasted line.
const COOKIE_ATTRIBUTES: [&str; 10] = ["path", "domain", "expires", "max-age", "secure", "httponly", "samesite", "priority", "partitioned", "comment"];

/// The cookies of a browser session as the one line that is sent (XWIKI-048): `name=value` pairs joined by `; `, from a pasted `Cookie:` header
/// line, a `Set-Cookie` line (its attributes such as `Path` and `HttpOnly` are dropped) or the cookies one per line. A name that comes twice keeps its
/// last value. A control character other than the line breaks between pairs, a pair that is no `name=value`, no cookie at all and more than 3800
/// bytes are refused, without repeating the text.
pub fn clean_cookie(pasted: &str) -> Result<String, String> {
    if pasted.len() > MAX_COOKIE_BYTES {
        return Err(format!("the cookies are longer than {MAX_COOKIE_BYTES} bytes"));
    }
    let text = pasted.trim();
    let text = text.strip_prefix("Cookie:").or_else(|| text.strip_prefix("cookie:")).unwrap_or(text);
    if text.chars().any(|c| c.is_control() && c != '\n' && c != '\r') {
        return Err("the cookies have a control character in them".into());
    }
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for piece in text.split([';', '\n', '\r']) {
        let piece = piece.trim();
        if piece.is_empty() {
            continue;
        }
        let is_attribute = |n: &str| COOKIE_ATTRIBUTES.iter().any(|a| n.trim().eq_ignore_ascii_case(a));
        let Some((name, value)) = piece.split_once('=') else {
            if is_attribute(piece) {
                continue;
            }
            return Err("a cookie is not name=value".into());
        };
        if is_attribute(name) {
            continue;
        }
        let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
        // a value is what RFC 6265 calls cookie-octets: no space, comma, backslash or quote inside (one pair of quotes may wrap it)
        let inner = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
        if name.is_empty() || !name.chars().all(token) || inner.chars().any(|c| c == ' ' || c == ',' || c == '"' || c == '\\') {
            return Err("a cookie is not a plain name=value".into());
        }
        match pairs.iter_mut().find(|(n, _)| *n == name) {
            Some(slot) => slot.1 = value,
            None => pairs.push((name, value)),
        }
    }
    if pairs.is_empty() {
        return Err("there is no cookie in it".into());
    }
    Ok(pairs.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; "))
}

/// The login the settings choose (`login`), else the first the manifest declares; it must be one the manifest declares.
pub fn login_of(decl: &SinkDecl, values: &Map<String, Value>) -> Result<SinkLogin, String> {
    let wanted = values.get("login").and_then(Value::as_str).filter(|l| !l.is_empty());
    match wanted {
        None => decl.credentials.first().cloned().ok_or_else(|| "this sink takes no login".to_string()),
        Some(name) => decl.credentials.iter().find(|l| l.as_str() == name).cloned().ok_or_else(|| format!("the login {name:?} is not one this sink takes")),
    }
}

/// The secret `field` of the sink for a run (EXT-135): the keyring's, and when the keyring answers none (a machine without one), the environment variable
/// `SHALE_<CLI_ALIAS>_<FIELD>` in capitals (`SHALE_XWIKI_PASSWORD`, `SHALE_XWIKI_COOKIE`), when the sink has a `cli_alias`. The value is used for this run and
/// written nowhere. An empty value is none.
pub fn secret_of(addon: &str, decl: &SinkDecl, field: &str) -> Option<crate::secret::Secret> {
    crate::secrets::addon_secret(addon, &decl.id, field).filter(|s| !s.is_empty()).or_else(|| {
        let alias = decl.cli_alias.as_deref()?;
        let name = format!("SHALE_{}_{}", alias.to_ascii_uppercase().replace('-', "_"), field.to_ascii_uppercase());
        std::env::var(name).ok().filter(|v| !v.is_empty()).map(|v| crate::secret::Secret::new(&v))
    })
}

type Source = Arc<dyn Fn() -> Result<Zeroizing<String>, String> + Send + Sync>;

fn secret_source(addon: &str, decl: &SinkDecl, field: &'static str, cookie: bool) -> Source {
    let (addon, decl) = (addon.to_string(), decl.clone());
    Arc::new(move || {
        let secret = secret_of(&addon, &decl, field).ok_or_else(|| NOT_STORED.to_string())?;
        if cookie {
            // the keyring holds what was cleaned when it was saved; cleaned again, so a changed entry never sends a line break
            return clean_cookie(secret.expose()).map(Zeroizing::new);
        }
        Ok(Zeroizing::new(secret.expose().to_string()))
    })
}

/// What the connection service needs for the sink (EXT-062): the grant (the origin of the settings, no other) and the credentials of the chosen
/// login, asked for at each request. `Basic` reads its password from the keyring now, so this runs on the thread that answers a request.
pub fn net_account(addon: &str, decl: &SinkDecl, values: &Map<String, Value>) -> Result<NetAccount, String> {
    let field = decl.net_origin_field().ok_or("the sink declares no address field")?;
    let origin = origin_of(values.get(&field).and_then(Value::as_str).unwrap_or(""))?;
    let grant = Grant::new().named(&decl.name).own_url(&origin)?;
    let login = login_of(decl, values)?;
    let credentials = match &login {
        SinkLogin::Basic => {
            let user = values.get("user").and_then(Value::as_str).map(str::trim).filter(|u| !u.is_empty()).ok_or("no user name is set")?;
            let password = secret_of(addon, decl, login.secret_field()).ok_or(NOT_STORED)?;
            Credentials::Basic { user: user.to_string(), password }
        }
        SinkLogin::Bearer => Credentials::Bearer(secret_source(addon, decl, "token", false)),
        SinkLogin::Cookie => Credentials::Cookie(secret_source(addon, decl, "cookie", true)),
        SinkLogin::Other(name) => return Err(format!("the login {name:?} is not one this Shale knows")),
    };
    Ok(NetAccount { connect: ConnectAccount { grant, credentials }, streams: None })
}

/// The service's maker of the sink's connection: [`net_account`] when a request names the sink.
pub fn builder(addon: &str, decl: &SinkDecl, values: &Map<String, Value>) -> Builder {
    let (addon, decl, values) = (addon.to_string(), decl.clone(), values.clone());
    Arc::new(move || net_account(&addon, &decl, &values))
}

/// The settings as the helper gets them (EXT-094, EXT-134): every `secret` field is `{"stored": true}` when the keyring holds one and
/// `{"stored": false}` when not, never the value, and the settings of the host's own (`enabled`, `rules`) are left out.
pub fn settings_for_helper(addon: &str, decl: &SinkDecl, values: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for (k, v) in values {
        if k != "enabled" && k != "rules" && !decl.secret_fields().contains(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    for field in decl.secret_fields() {
        let stored = crate::secrets::addon_secret(addon, &decl.id, &field).is_some_and(|s| !s.is_empty());
        out.insert(field, serde_json::json!({ "stored": stored }));
    }
    Value::Object(out)
}

/// Keeps the secret `field` of the sink in the keyring (never in a file), a cookie cleaned first. Blocking: a keyring may ask for a password.
pub fn store_secret(addon: &str, decl: &SinkDecl, field: &str, value: &str) -> Result<(), String> {
    if !decl.secret_fields().iter().any(|f| f == field) {
        return Err(format!("{field} is not a secret field of this sink"));
    }
    let value = if field == SinkLogin::Cookie.secret_field() { clean_cookie(value)? } else { value.to_string() };
    crate::extension::accounts::credential::store(addon, &decl.id, field, &value)
}

/// Whether the keyring holds a secret for `field` of the sink.
pub fn is_stored(addon: &str, decl: &SinkDecl, field: &str) -> bool {
    crate::secrets::addon_secret(addon, &decl.id, field).is_some_and(|s| !s.is_empty())
}
