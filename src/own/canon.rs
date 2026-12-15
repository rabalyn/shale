//! The canonical text of a part and its check value (OWN-004).

use aws_lc_rs::digest::{Context, SHA256};

/// Line endings `\n`, trailing spaces and tabs of every line removed, blank lines at the start and the end removed, nothing else.
pub fn canonical(text: &str) -> String {
    let t = unix(text);
    let lines: Vec<&str> = t.split('\n').map(|l| l.trim_end_matches([' ', '\t'])).collect();
    let Some(first) = lines.iter().position(|l| !l.is_empty()) else { return String::new() };
    let last = lines.iter().rposition(|l| !l.is_empty()).unwrap_or(first);
    lines[first..=last].join("\n")
}

/// `\r\n` and a lone `\r` are `\n`.
pub fn unix(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Whether a note uses `\r\n` for its line ends: a note is read as `\n` text and written back with the ends it has (one helper for every writer of the rule: the whole notes, the
/// layout notes, the imports), so that a note with `\r\n` is neither taken for edited nor made a note with two kinds of line end.
pub fn uses_crlf(text: &str) -> bool {
    text.contains("\r\n")
}

/// `text` (with `\n` ends) written with the ends of the note it came from.
pub fn with_ends(text: &str, crlf: bool) -> String {
    if crlf {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    }
}

/// The block id a line ends with, or is (the line starts at the left edge and is no quote). The id is
/// returned with its `m-`.
pub fn anchor_of_line(line: &str) -> Option<&str> {
    if line.starts_with(char::is_whitespace) || line.starts_with('>') {
        return None;
    }
    let text = line.trim_end();
    let id = text.rsplit_once(" ^").map(|(_, id)| id).or_else(|| text.strip_prefix('^'))?;
    let hex = id.strip_prefix("m-")?;
    (hex.len() == 16 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))).then_some(id)
}

fn hex16(digest: &[u8]) -> String {
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// The check value of a text: the first 8 bytes of the SHA-256 of its canonical text, 16 lowercase hex digits.
pub fn value(text: &str) -> String {
    let mut ctx = Context::new(&SHA256);
    ctx.update(canonical(text).as_bytes());
    hex16(ctx.finish().as_ref())
}

/// The text that follows the first line-wise prefix of `text` whose value is `stored`: what the person **added** below what Shale wrote
/// (OWN-026). None when no prefix has that value, or nothing but blank lines follows it. One pass: the hash runs over the line ends and a
/// copy of its state is finished at each of them, so the cost is linear. A prefix is read as the canonical rule reads it: a blank line
/// at its end is not part of it, so a prefix ends at a line that has text. Text added **in front** is not found: that is an edit.
pub fn added_after(text: &str, stored: &str) -> Option<String> {
    let t = unix(text);
    let lines: Vec<&str> = t.split('\n').collect();
    let mut ctx = Context::new(&SHA256);
    let (mut started, mut pending) = (false, 0usize);
    for (i, l) in lines.iter().enumerate() {
        let s = l.trim_end_matches([' ', '\t']);
        if s.is_empty() {
            if started {
                pending += 1;
            }
            continue;
        }
        if started {
            ctx.update("\n".repeat(pending + 1).as_bytes());
        }
        ctx.update(s.as_bytes());
        (started, pending) = (true, 0);
        if hex16(ctx.clone().finish().as_ref()) == stored {
            let rest = canonical(&lines[i + 1..].join("\n"));
            return (!rest.is_empty()).then(|| trim_blank_edges(&lines[i + 1..].join("\n")));
        }
    }
    None
}

/// `text` without blank lines at its start and end, otherwise as it is.
pub fn trim_blank_edges(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(first) = lines.iter().position(|l| !l.trim().is_empty()) else { return String::new() };
    let last = lines.iter().rposition(|l| !l.trim().is_empty()).unwrap_or(first);
    lines[first..=last].join("\n")
}

/// The id of a part from the source's id (OWN-002): characters outside `A-Z a-z 0-9 _ . : -` are written `%XX`; over 64 characters it is
/// `%h` and 16 hex digits of the SHA-256 of the source's id.
pub fn id_of(source: &str) -> String {
    let mut out = String::new();
    for b in source.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    if out.is_empty() || out.len() > 64 {
        let mut ctx = Context::new(&SHA256);
        ctx.update(source.as_bytes());
        return format!("%h{}", hex16(ctx.finish().as_ref()));
    }
    out
}

/// Whether `id` is an id of a part (OWN-002; `%` is allowed for the escapes).
pub fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-' | b'%'))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: OWN-004
    #[test]
    fn own_004_the_canonical_text_ignores_line_endings_trailing_blanks_and_blank_edges() {
        assert_eq!(canonical("\n\n a  \r\nb\t\r\n\r\n\n"), " a\nb");
        assert_eq!(value("a\nb"), value("\r\na  \nb \n\n"));
        assert_ne!(value("a\nb"), value("a\n\nb"));
        assert_ne!(value("a"), value("A"));
        assert_eq!(value("").len(), 16);
        assert_eq!(value("x"), crate::digest::sha256_hex(b"x")[..16]);
    }

    // spec: OWN-005
    #[test]
    fn own_005_a_note_keeps_the_line_ends_it_has() {
        assert!(uses_crlf("a\r\nb\r\n") && !uses_crlf("a\nb\n") && uses_crlf("a\nb\r\n"));
        assert_eq!(with_ends("a\nb\n", true), "a\r\nb\r\n");
        assert_eq!(with_ends(&unix("a\r\nb\r\n"), true), "a\r\nb\r\n");
        assert_eq!(with_ends("a\nb\n", false), "a\nb\n");
    }

    // spec: OWN-002
    #[test]
    fn own_002_ids_are_safe_unique_and_bounded() {
        assert_eq!(id_of("m-0123"), "m-0123");
        assert_eq!(id_of("a b/c"), "a%20b%2Fc");
        assert!(valid_id(&id_of("$ev:ent!x")));
        let long = "x".repeat(200);
        let id = id_of(&long);
        assert!(id.starts_with("%h") && id.len() == 18 && valid_id(&id));
        assert_ne!(id_of(&long), id_of(&format!("{long}y")));
        assert!(!valid_id("") && !valid_id("a b") && !valid_id("a=b") && !valid_id(&"a".repeat(65)));
    }

    // spec: OWN-026
    #[test]
    fn own_026_text_added_below_what_shale_wrote_is_found_and_text_in_front_is_not() {
        let wrote = "first\n\nsecond";
        let s = value(wrote);
        assert_eq!(added_after("first\n\nsecond\nmine 1\nmine 2\n", &s).as_deref(), Some("mine 1\nmine 2"));
        assert_eq!(added_after("first  \r\n\r\nsecond\r\n\r\n\r\nmine", &s).as_deref(), Some("mine"));
        assert_eq!(added_after(wrote, &s), None, "nothing was added");
        assert_eq!(added_after("mine\nfirst\n\nsecond", &s), None, "in front is an edit");
        assert_eq!(added_after("first\nsecond\nmine", &s), None, "a changed blank line is an edit");
        assert_eq!(added_after("first\n\nsecond edited\nmine", &s), None);
        // the prefix can be a single line and the added text can have blank lines of its own
        assert_eq!(added_after("one\ntwo\n\nthree", &value("one")).as_deref(), Some("two\n\nthree"));
    }
}
