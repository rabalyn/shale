//! Writing one property into the front matter of a note (EDIT-179, ADR-0051): only the lines of
//! that key change, everything else stays byte for byte. Pure text, no UI.

use super::types::{is_date, is_datetime, is_number};
use crate::markdown;

/// What a property is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// the text after `key: ` exactly as given (a form of YAML that has no type here)
    Raw(String),
}

/// A string as a YAML scalar: plain when it reads back as the same text, else in double quotes
/// (`\"`, `\\`, `\n`, `\t`, `\r` and `\xNN` for the other control characters, which EDIT-067 reads).
pub fn scalar(s: &str) -> String {
    const START: &[char] = &['[', ']', '{', '}', ',', '#', '&', '*', '!', '|', '>', '\'', '"', '%', '@', '`'];
    let lower = s.to_lowercase();
    let plain = !s.is_empty()
        && s == s.trim()
        && !s.starts_with(START)
        && !s.starts_with("- ")
        && s != "-"
        && !s.starts_with("? ")
        && !s.starts_with(": ")
        && !s.contains(": ")
        && !s.contains(" #")
        && !s.ends_with(':')
        && !s.chars().any(char::is_control)
        && !matches!(lower.as_str(), "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n" | "null" | "~")
        && !is_number(s)
        && !is_date(s)
        && !is_datetime(s);
    if plain {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\x{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The value as it is written after `key: `.
fn inline(value: &Value) -> String {
    match value {
        Value::Text(t) => scalar(t),
        Value::Raw(r) => r.clone(),
    }
}

/// The comment after a plain or quoted scalar, ` # note` with the blanks before it, or empty.
fn trailing_comment(rest: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut prev = ' ';
    for (i, c) in rest.char_indices() {
        match quote {
            Some(q) => {
                if c == q && prev != '\\' {
                    quote = None;
                }
            }
            None => {
                if (c == '"' || c == '\'') && rest[..i].trim().is_empty() {
                    quote = Some(c);
                } else if c == '#' && prev.is_whitespace() {
                    let start = rest[..i].trim_end().len();
                    return &rest[start..];
                }
            }
        }
        prev = c;
    }
    ""
}

/// Whether a line belongs to the value of the key above it: indented, or an item of a block list.
fn continues(line: &str) -> bool {
    let l = line.trim_end_matches(['\r', '\n']);
    l.starts_with([' ', '\t']) || l.starts_with("- ") || l == "-"
}

/// `text` with the property `key` set to `value` (EDIT-179). The key keeps its spelling, its place and the line
/// ends of the note; every other byte is the same, comments and blank lines too. A comment after a
/// one-line value stays. A key that is not
/// there is added at the end of the front matter, and a note without front matter gets one at its top.
pub fn write(text: &str, key: &str, value: &Value) -> String {
    let n = markdown::front_matter_lines(text);
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let found = (1..n.saturating_sub(1)).find(|&i| {
        let l = lines[i];
        !l.starts_with([' ', '\t']) && l.split_once(':').is_some_and(|(k, _)| k.trim_end().eq_ignore_ascii_case(key.trim()) && !k.is_empty())
    });
    let (start, end) = match found {
        Some(i) => (i, (i + 1..n.saturating_sub(1)).find(|&j| !continues(lines[j])).unwrap_or(n.saturating_sub(1))),
        None => (n.saturating_sub(1).max(1), n.saturating_sub(1).max(1)),
    };
    let old_first = found.map(|i| lines[i]);
    let old_rest = old_first.and_then(|l| l.split_once(':')).map_or("", |(_, r)| r.trim_end_matches(['\r', '\n']));
    let key_text = old_first.and_then(|l| l.split_once(':')).map_or_else(|| key.trim().to_string(), |(k, _)| k.to_string());
    let eol = old_first.map_or(nl, |l| {
        if l.ends_with("\r\n") {
            "\r\n"
        } else if l.ends_with('\n') {
            "\n"
        } else {
            nl
        }
    });
    let block = format!("{key_text}: {}{}{eol}", inline(value), trailing_comment(old_rest));
    if n == 0 {
        return format!("---{nl}{block}---{nl}{text}");
    }
    let old: String = lines[start..end].concat();
    if found.is_some() && old == block {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + block.len());
    out.extend(lines[..start].iter().copied());
    // the line before the closing `---` may have no line end only when the file ends there: it has one
    out.push_str(&block);
    out.extend(lines[end..].iter().copied());
    out
}
