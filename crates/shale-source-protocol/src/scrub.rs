//! Text that may reach a person or a log, with the secrets taken out (#1360): an error of a library or a line a helper wrote
//! to its stderr can carry an access token in a URL, a bearer header or a `password=` pair, and neither the status line of an
//! account nor a log file may keep it. Pure text, no I/O (EXT-076); the host and the add-ons share it so that both
//! sides scrub by the same rules (EXT-285).
//!
//! The rules, applied in this order:
//! 1. a **URL** (`scheme://...`) loses its user and password (`user:pw@`) and its query and fragment (`?a=b#c` becomes `?[hidden]`);
//! 2. the word after **`Bearer `** or **`Basic `** (the scheme of an `Authorization` header, any case) is hidden;
//! 3. the value of a **secret key** (`access_token`, `refresh_token`, `id_token`, `login_token`, `token`, `password`, `passwd`, `secret`,
//!    `client_secret`, `api_key`, `apikey`, `recovery_key`, `passphrase`, `authorization`, any case) after `=` or `:` (with or without quotes
//!    around key and value, as in a query, a header or JSON) is hidden; the value of `authorization` runs to the end of the line;
//! 4. a word that **starts like a Matrix token** (`syt_`, `syr_`, `mat_`, `mar_`, `sk-`) is hidden.
//!
//! A hidden value reads `[hidden]`.

/// What stands where a secret was.
pub const HIDDEN: &str = "[hidden]";

/// The longest reason that goes to a status line, in characters.
pub const REASON_MAX: usize = 300;

const SECRET_KEYS: [&str; 14] = ["access_token", "refresh_token", "id_token", "login_token", "client_secret", "recovery_key", "passphrase", "api_key", "apikey", "password", "passwd", "secret", "token", "authorization"];

const TOKEN_PREFIXES: [&str; 5] = ["syt_", "syr_", "mat_", "mar_", "sk-"];

/// `text` without its secrets (the rules above). Keeps line breaks.
pub fn scrub(text: &str) -> String {
    let text = urls(text);
    let text = bearer(&text);
    let text = pairs(&text);
    prefixed(&text)
}

/// A reason for a status line: scrubbed, on one line, at most [`REASON_MAX`] characters (cut with `…`).
pub fn reason(text: &str) -> String {
    let one_line: String = scrub(text).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    cut(&words, REASON_MAX)
}

/// `text` cut to `max` characters, with `…` at the cut.
pub fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn is_url_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']' | '}' | ',')
}

fn urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("://") {
        let body_start = at + 3;
        let end = rest[body_start..].find(is_url_end).map_or(rest.len(), |i| body_start + i);
        let body = &rest[body_start..end];
        out.push_str(&rest[..body_start]);
        // user and password: before an `@` that comes before the first `/`, `?` or `#`
        let authority_end = body.find(['/', '?', '#']).unwrap_or(body.len());
        let body = match body[..authority_end].rfind('@') {
            Some(i) => &body[i + 1..],
            None => body,
        };
        match body.find(['?', '#']) {
            Some(i) => {
                out.push_str(&body[..i]);
                out.push_str("?[hidden]");
            }
            None => out.push_str(body),
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn bearer(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let mut from = 0;
    while let Some(i) = ["bearer ", "basic "].iter().filter_map(|s| lower[from..].find(s).map(|i| (i + from, s.len()))).min() {
        let (at, len) = i;
        // a whole word: not the end of another word (`nonbearer `)
        let word_start = at == 0 || !lower.as_bytes()[at - 1].is_ascii_alphanumeric();
        let value_start = at + len;
        let value_end = text[value_start..].find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',')).map_or(text.len(), |i| value_start + i);
        from = value_end.max(value_start);
        if word_start && value_end > value_start && &text[value_start..value_end] != HIDDEN {
            out.push_str(&text[done..value_start]);
            out.push_str(HIDDEN);
            done = value_end;
        }
    }
    out.push_str(&text[done..]);
    out
}

fn pairs(text: &str) -> String {
    let mut text = text.to_string();
    for key in SECRET_KEYS {
        let mut from = 0;
        loop {
            let lower = text.to_ascii_lowercase();
            let Some(at) = lower[from..].find(key).map(|i| i + from) else { break };
            from = at + key.len();
            let bytes = text.as_bytes();
            let mut i = from;
            // the closing quote of a quoted key, then the separator
            if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
                i += 1;
            }
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
            if i >= bytes.len() || !matches!(bytes[i], b'=' | b':') {
                continue;
            }
            i += 1;
            while i < bytes.len() && bytes[i] == b' ' {
                i += 1;
            }
            if i < bytes.len() && matches!(bytes[i], b'"' | b'\'') {
                i += 1;
            }
            let rest = &text[i..];
            let len = if key == "authorization" { rest.find(['\n', '"', '\'']).unwrap_or(rest.len()) } else { rest.find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '&' | ',' | '}' | ')' | ';')).unwrap_or(rest.len()) };
            if len == 0 || &rest[..len] == HIDDEN {
                continue;
            }
            text.replace_range(i..i + len, HIDDEN);
            from = i + HIDDEN.len();
        }
    }
    text
}

fn prefixed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        let lower = word.to_ascii_lowercase();
        out.push_str(if TOKEN_PREFIXES.iter().any(|p| lower.starts_with(p)) { HIDDEN } else { word });
        word.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-285
    #[test]
    fn ext_285_a_token_in_a_url_query_or_the_userinfo_of_a_url_is_hidden() {
        let s = scrub("request to https://bob:hunter2@matrix.example.org/_matrix/client/v3/sync?access_token=syt_abc123&timeout=3000#x failed: 502");
        assert_eq!(s, "request to https://matrix.example.org/_matrix/client/v3/sync?[hidden] failed: 502");
        assert!(!s.contains("hunter2") && !s.contains("abc123"));
    }

    // spec: EXT-285
    #[test]
    fn ext_285_a_bearer_header_and_an_authorization_value_are_hidden() {
        let s = scrub("sent Authorization: Bearer syt_secretvalue.abc-def to the server");
        assert!(!s.contains("secretvalue"), "{s}");
        assert!(s.contains("Bearer [hidden]") || s.contains("Authorization: [hidden]"), "{s}");
        let s = scrub("headers: {\"authorization\": \"Basic dXNlcjpwdw==\"}");
        assert!(!s.contains("dXNlcjpwdw"), "{s}");
        let s = scrub("bearer abc.def");
        assert_eq!(s, "bearer [hidden]");
        // a word that only ends like the scheme is not one
        assert_eq!(scrub("nonbearer thing"), "nonbearer thing");
    }

    // spec: EXT-285
    #[test]
    fn ext_285_a_secret_key_with_its_value_is_hidden_in_a_query_a_pair_and_json() {
        assert_eq!(scrub("password=hunter2 next"), "password=[hidden] next");
        assert_eq!(scrub("{\"access_token\":\"abc123\",\"user\":\"bob\"}"), "{\"access_token\":\"[hidden]\",\"user\":\"bob\"}");
        assert_eq!(scrub("Refresh_Token: xyz;"), "Refresh_Token: [hidden];");
        // a key without a separator is no pair
        let plain = "tokens are fine, a token is not a pair";
        assert_eq!(scrub(plain), plain);
    }

    // spec: EXT-285
    #[test]
    fn ext_285_a_word_that_starts_like_a_matrix_token_is_hidden_and_other_text_stays() {
        assert_eq!(scrub("the token syt_YWxpY2U_abc was refused (mat_1234)"), "the token [hidden] was refused ([hidden])");
        let plain = "error sending request for url: connection reset by peer (os error 104)";
        assert_eq!(scrub(plain), plain);
    }

    // spec: EXT-285
    #[test]
    fn ext_285_a_reason_is_one_line_and_cut_at_the_limit_without_a_half_token() {
        let long = format!("failed\nbecause {} access_token=abc", "é".repeat(400));
        let r = reason(&long);
        assert_eq!(r.chars().count(), REASON_MAX);
        assert!(r.ends_with('…') && !r.contains('\n'));
        let short = reason("a  b\n\tc access_token=zzz");
        assert_eq!(short, "a b c access_token=[hidden]");
    }
}
