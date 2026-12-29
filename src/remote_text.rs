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

/// Whether the text after a `<` starts raw HTML (CommonMark): a tag name (letters, digits, `-`) that
/// ends at a blank, a slash, a `>` or the end of the line, a closing tag, `<!` or `<?`.
fn starts_html(after: &str) -> bool {
    let b = after.as_bytes();
    match b.first() {
        Some(b'!' | b'?') => true,
        Some(b'/') => b.get(1).is_some_and(u8::is_ascii_alphabetic),
        Some(c) if c.is_ascii_alphabetic() => {
            let end = b.iter().position(|c| !(c.is_ascii_alphanumeric() || *c == b'-')).unwrap_or(b.len());
            match b.get(end) {
                None => true,
                Some(c) => matches!(c, b' ' | b'\t' | b'/' | b'>'),
            }
        }
        _ => false,
    }
}

/// A `<` that starts raw HTML gets a backslash (`\<`); one that already has an odd number of them
/// before it is left alone, so the function can run twice. The text shows the same characters.
pub(crate) fn escape_html(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let backslashes = out.bytes().rev().take_while(|b| *b == b'\\').count();
        if backslashes % 2 == 0 && starts_html(&rest[i + 1..]) {
            out.push('\\');
        }
        out.push('<');
        rest = &rest[i + 1..];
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
/// ([`escape_links`]), raw HTML is escaped ([`escape_html`]) and a `file:` address is broken. What the
/// text says stays readable.
pub(crate) fn neutralise(text: &str) -> String {
    inert_lines(text, true)
}

/// `text` with every U+0000 replaced by U+FFFD (CommonMark 2.3: it is shown, nothing is lost); the text itself, not copied, when it has none. The one
/// helper of every entry point that makes the text of a note from outside (paste, import, mail, add-on text, #1487).
pub fn replace_nul(text: &str) -> std::borrow::Cow<'_, str> {
    if text.as_bytes().contains(&0) {
        std::borrow::Cow::Owned(text.replace('\0', "\u{fffd}"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// The text an add-on proposes for a note (EXT-492): every control character becomes U+FFFD, a NUL too, except tab, line feed and carriage
/// return; a form feed (converted documents hold them) becomes a line break. The text itself, not copied, when it has none. A caller whose
/// text is one line turns a form feed into a blank first ([`one_line_controls`]).
pub(crate) fn replace_controls(text: &str) -> std::borrow::Cow<'_, str> {
    let hidden = |c: char| c.is_control() && !matches!(c, '\t' | '\n' | '\r');
    if text.chars().any(hidden) {
        std::borrow::Cow::Owned(
            text.chars()
                .map(|c| match c {
                    '\u{c}' => '\n',
                    c if hidden(c) => '\u{fffd}',
                    c => c,
                })
                .collect(),
        )
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// [`replace_controls`] for a text that stays one line (a title, a line of a section's block): a form feed becomes a blank.
pub(crate) fn one_line_controls(text: &str) -> String {
    replace_controls(&text.replace('\u{c}', " ")).into_owned()
}

/// Like [`neutralise`] but raw HTML stays: for the Markdown that pandoc wrote from a Word file, where
/// every `<` of the file's own text is already escaped and the tags are the ones of the import filter.
pub(crate) fn neutralise_markdown(text: &str) -> String {
    inert_lines(text, false)
}

fn inert_lines(text: &str, html: bool) -> String {
    // every text from outside that goes into a note passes here: a NUL becomes U+FFFD (#1487)
    let cleaned = replace_nul(text);
    let text: &str = &cleaned;
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| {
            let l = escape_links(l);
            defang_file_addresses(&if html { escape_html(&l) } else { l })
        })
        .collect();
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

    // spec: SEC-041
    #[test]
    fn sec_041_raw_html_of_remote_text_is_escaped_and_normal_text_is_not() {
        assert_eq!(neutralise("<b>x</b> <img src=x onerror=y> <!-- c --> <?php ?> </div> <meta\nhttp-equiv=refresh> <br/>"), "\\<b>x\\</b> \\<img src=x onerror=y> \\<!-- c --> \\<?php ?> \\</div> \\<meta\nhttp-equiv=refresh> \\<br/>");
        let plain = "a < b, 1<2, <3, x <- y, <https://x.org>, <ada@x.org>, <a:b>, <>";
        assert_eq!(neutralise(plain), plain);
        assert_eq!(neutralise("\\<b> \\\\<b>"), "\\<b> \\\\\\<b>");
        for t in ["<script>a</script>", "x\\\\<i>", "<a\n<b"] {
            assert_eq!(neutralise(&neutralise(t)), neutralise(t), "{t:?}: again changes nothing");
        }
    }

    // spec: SEC-057
    #[test]
    fn sec_057_the_markdown_of_pandoc_keeps_its_html_but_not_its_links() {
        assert_eq!(neutralise_markdown("<!-- list: lower-alpha -->\n<u>x</u> [[a]] file:///x\n"), "<!-- list: lower-alpha -->\n<u>x</u> \\[[a]] file\\:///x\n");
    }

    // spec: SEC-042
    #[test]
    fn a_name_is_one_line_without_invisible_or_direction_characters() {
        assert_eq!(plain_name("Ada\r\nBcc: x\u{202E}\u{200B}  Lovelace\u{FEFF}"), "Ada Bcc: x Lovelace");
        assert_eq!(plain_name("  Ünïcode Näme  "), "Ünïcode Näme");
    }
}
