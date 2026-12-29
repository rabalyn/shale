//! Hostile text (NBX-006, NBX-007, FRG-012): everything NetBox sends is untrusted. A one-line text loses control, bidi and zero-width
//! characters and runs of space and is cut; a description keeps its line breaks. What is left passes the checks of the protocol
//! crate, so one bad value never costs the whole answer.

use shale_source_protocol::{check_forge_time, check_forge_url};

/// A character that is invisible or reorders text.
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// One line of at most `max` characters.
pub fn line(text: &str, max: usize) -> String {
    let kept: String = text.chars().filter(|c| !is_hidden(*c) && (c.is_whitespace() || !c.is_control())).collect();
    let joined = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(max).collect::<String>().trim_end().to_string()
}

/// A text of several lines of at most `max` characters: the only control characters left are the line break and the tab.
pub fn block(text: &str, max: usize) -> String {
    let kept: String = text.chars().filter(|c| !is_hidden(*c) && (matches!(c, '\n' | '\t') || !c.is_control())).collect();
    kept.trim().chars().take(max).collect::<String>().trim_end().to_string()
}

/// A time of the shape the protocol checks (`2026-12-14T10:00:00Z`), else empty.
pub fn time(text: &str) -> String {
    if check_forge_time("time", text).is_ok() {
        text.to_string()
    } else {
        String::new()
    }
}

/// Whether `url` is an address the protocol takes: http or https, not too long, no space, control or bidi character.
pub fn is_address(url: &str) -> bool {
    !url.is_empty() && check_forge_url("url", url).is_ok() && !url.chars().any(is_hidden)
}

#[cfg(test)]
#[path = "clean_tests.rs"]
mod tests;
