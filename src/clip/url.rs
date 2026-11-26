//! The source address of a clip (CLIP-032).

/// Parameter names that carry a secret, whole (compared in lower case).
const SECRET_NAMES: &[&str] = &["key", "auth", "sig", "sid", "code", "jwt", "otp", "session", "sessionid", "signature", "apikey", "api_key", "api-key", "passwd"];

/// Pieces that make any parameter name a secret (`access_token`, `X-Amz-Security-Token`, `client_secret`, `X-Amz-Signature`, `password`).
const SECRET_PARTS: &[&str] = &["token", "secret", "password", "signature"];

fn is_secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_NAMES.contains(&name.as_str()) || SECRET_PARTS.iter().any(|p| name.contains(p))
}

/// The page address without its fragment and without the query parameters that look like tokens
/// (CLIP-032); the others stay as they are, in their order.
pub fn clean_source_url(url: &str) -> String {
    let url = url.split_once('#').map_or(url, |(before, _)| before);
    let Some((base, query)) = url.split_once('?') else {
        return url.to_string();
    };
    let kept: Vec<&str> = query.split('&').filter(|param| !param.is_empty() && !is_secret_name(param.split_once('=').map_or(*param, |(name, _)| name))).collect();
    if kept.is_empty() {
        base.to_string()
    } else {
        format!("{base}?{}", kept.join("&"))
    }
}
