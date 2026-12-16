//! Text that looks like a secret (FRG-016): the check the preview of a write makes before the person sends. It reuses the token rule of `git` (the usual prefixes of the
//! big hosts, or a long run of letters and digits) for each word of the text, and adds the other prefixes of the forges and a private key block. It only warns: a second
//! click sends. A commit hash (all hex digits) is not a secret.

/// Prefixes of the tokens of GitHub, GitLab and Gitea-like forges that `git::looks_like_token` does not list, and of a private key block.
const EXTRA_PREFIXES: [&str; 3] = ["glcbt-", "glrt-", "glft-"];

/// The word of `text` that looks like a secret (for the warning to say what was found, cut short), none when there is none.
pub fn find(text: &str) -> Option<String> {
    if text.contains("-----BEGIN") && text.contains("PRIVATE KEY-----") {
        return Some("-----BEGIN … PRIVATE KEY-----".to_string());
    }
    text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ',' | ';' | '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | '=' | ':')).find(|w| is_secret(w)).map(shortened)
}

fn is_secret(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    if word.len() < 8 || is_hex(word) {
        return false;
    }
    let lower = word.to_ascii_lowercase();
    EXTRA_PREFIXES.iter().any(|p| lower.starts_with(p)) || crate::git::looks_like_token(word)
}

fn is_hex(word: &str) -> bool {
    word.chars().all(|c| c.is_ascii_hexdigit())
}

/// The first characters of the word and an ellipsis: the warning never repeats a whole secret.
fn shortened(word: &str) -> String {
    let head: String = word.chars().take(6).collect();
    format!("{head}…")
}
