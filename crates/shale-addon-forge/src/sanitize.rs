//! Hostile text (FRG-012, FRG-110, ADR-0081 decision 6): every string a forge sends is untrusted. A one-line field (a title, a name, a label, a branch, a commit subject,
//! a login, a CI job name) loses the control characters, the bidi overrides and isolates and the zero-width characters, and is cut to its length; a body loses the control
//! characters but the line break, the carriage return and the tab, and is cut at 256 KiB with a flag. What is left passes the checks of the protocol crate, so one hostile
//! item never fails a whole page. Raw HTML and `[[vault links]]` are not touched here: the host renders a body as text (FRG-013).

use shale_source_protocol::{cap_forge_body, MAX_FORGE_URL};

/// A character that is invisible or reorders text: the bidi controls of the protocol check and the zero-width characters.
pub(crate) fn is_hidden(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// A one-line field: no control, bidi or zero-width character, surrounding space trimmed, at most `max` characters.
pub fn line(text: &str, max: usize) -> String {
    let cleaned: String = text.chars().filter(|c| !c.is_control() && !is_hidden(*c)).collect();
    cleaned.trim().chars().take(max).collect()
}

/// A body: no control character but `\n`, `\r` and `\t`, cut at the protocol's cap. The flag says it was cut.
pub fn body(text: &str) -> (String, bool) {
    let cleaned: String = text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t')).collect();
    let (kept, cut) = cap_forge_body(&cleaned);
    (kept.to_string(), cut)
}

/// An address: an `http` or `https` address without a control, space or hidden character, else empty. Only plain spaces round it are trimmed: a line break or a tab
/// at its end is a control character and makes it empty, like one inside.
pub fn url(text: &str) -> String {
    let t = text.trim_matches(' ');
    let plain = t.len() <= MAX_FORGE_URL && !t.chars().any(|c| c.is_control() || c.is_whitespace() || is_hidden(c));
    if plain && (t.starts_with("https://") || t.starts_with("http://")) {
        t.to_string()
    } else {
        String::new()
    }
}

/// A commit id: 7 to 64 hex digits (lower case), else empty. A forge's own text is never put into an address or a key unless it is this.
pub fn sha(text: &str) -> String {
    let t = text.trim();
    if (7..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        t.to_ascii_lowercase()
    } else {
        String::new()
    }
}

/// A label colour: six hex digits, else empty.
pub fn colour(text: &str) -> String {
    let t = text.trim().trim_start_matches('#');
    if t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit()) {
        t.to_ascii_lowercase()
    } else {
        String::new()
    }
}

/// A time in the shape the protocol checks (`2026-12-14T10:00:00Z`), else empty.
pub fn time(text: &str) -> String {
    let t = text.trim();
    let b = t.as_bytes();
    let shape = (20..=40).contains(&b.len()) && t.is_ascii() && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[16] == b':';
    if shape && !b.iter().any(u8::is_ascii_control) {
        t.to_string()
    } else {
        String::new()
    }
}

#[cfg(test)]
#[path = "sanitize_tests.rs"]
mod tests;
