//! Text that comes from other people (posts, chat messages, mails, their names) and is written into
//! a note: it is made inert first (SEC-041, SEC-042). The one place for it: the importers of social
//! posts, the chat archive and the mail import all use these functions.
//!
//! * [`escape_links`] / [`neutralise`]: the link and embed syntax of Shale stays text. `[[…]]` and
//!   `![[…]]` (a note, a file, `@Library/…`) never become a link or an embed of the vault, and a
//!   `file:` address never becomes a link to a file of this computer.
//! * [`plain_name`]: a name or header value on one line, without control, zero-width or
//!   direction-changing characters, so it cannot look like another name.

/// A `[[` of remote text becomes a backslash and `[[`: the text of a sender never links a file of the
/// vault, and the archive's own line for a saved attachment stays the only one that does (SEC-033).
pub(crate) fn escape_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find("[[") {
        out.push_str(&rest[..i]);
        if !rest[..i].ends_with('\\') {
            out.push('\\');
        }
        out.push_str("[[");
        rest = &rest[i + 2..];
    }
    out.push_str(rest);
    out
}

/// `file:` followed by a slash or backslash gets a backslash before the colon (`file\://…`), so that
/// it is no address of a file of this computer; the text stays readable.
fn defang_file_addresses(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while let Some(i) = lower[at..].find("file:").map(|i| i + at) {
        let after = i + 5;
        if matches!(line.as_bytes().get(after), Some(b'/' | b'\\')) {
            out.push_str(&line[at..after - 1]);
            out.push_str("\\:");
        } else {
            out.push_str(&line[at..after]);
        }
        at = after;
    }
    out.push_str(&line[at..]);
    out
}

/// Remote text made inert for a note, line by line: the link and embed syntax is escaped
/// ([`escape_links`]) and a `file:` address is broken. What the text says stays readable.
pub(crate) fn neutralise(text: &str) -> String {
    let mut lines: Vec<String> = text.lines().map(|l| defang_file_addresses(&escape_links(l))).collect();
    if text.ends_with('\n') {
        lines.push(String::new());
    }
    lines.join("\n")
}

/// A name or a header value as one line: line breaks and other control characters become a blank,
/// zero-width, bidi and other format characters are removed (the set of the opener: SEC-034).
pub(crate) fn plain_name(s: &str) -> String {
    let cleaned: String = s.chars().filter(|c| !crate::opener::is_invisible(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-041
    #[test]
    fn link_and_embed_syntax_of_remote_text_stays_text() {
        assert_eq!(escape_links("a [[b]] \\[[c]] ![[d]]"), "a \\[[b]] \\[[c]] !\\[[d]]");
        assert_eq!(neutralise("x ![[@Library/a.png]]\ny [[Private note]]\n"), "x !\\[[@Library/a.png]]\ny \\[[Private note]]\n");
        let f = neutralise("![](file:///a/b.png) [x](FILE:////host/share/a.png) file:\\\\h\\s see file: only");
        assert!(!f.to_ascii_lowercase().contains("file:/") && !f.contains("file:\\"), "{f}");
        assert!(f.contains("file\\://") && f.contains("FILE\\:////") && f.contains("see file: only"), "{f}");
        assert_eq!(neutralise(&neutralise("[[a]] file:///x")), neutralise("[[a]] file:///x"), "again changes nothing");
        assert_eq!(neutralise("plain text, a [link](https://x.org)"), "plain text, a [link](https://x.org)");
    }

    // spec: SEC-042
    #[test]
    fn a_name_is_one_line_without_invisible_or_direction_characters() {
        assert_eq!(plain_name("Ada\r\nBcc: x\u{202E}\u{200B}  Lovelace\u{FEFF}"), "Ada Bcc: x Lovelace");
        assert_eq!(plain_name("  Ünïcode Näme  "), "Ünïcode Näme");
    }
}
