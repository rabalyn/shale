//! Writing one property into the front matter of a note (EDIT-179, ADR-0051): only the lines of
//! that key change, everything else stays byte for byte. Pure text, no UI.

use super::types::{is_date, is_datetime, is_number};
use crate::markdown;

/// What a property is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    /// the digits as written (`12`, `-3.5`); anything that is no number is written as text
    Number(String),
    Checkbox(bool),
    /// `YYYY-MM-DD`; anything else is written as text
    Date(String),
    /// `YYYY-MM-DDTHH:MM` (with seconds and a zone when given); anything else is written as text
    DateTime(String),
    /// the items; a flow list stays flow, a block list stays a block list, a new one is a block list
    List(Vec<String>),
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

/// The value of a one-line property as it is written after `key: `; `None` for a list.
fn inline(value: &Value) -> Option<String> {
    Some(match value {
        Value::Text(t) => scalar(t),
        Value::Number(n) if is_number(n) => n.clone(),
        Value::Number(n) => scalar(n),
        Value::Checkbox(b) => b.to_string(),
        Value::Date(d) if is_date(d) => d.clone(),
        Value::Date(d) => scalar(d),
        Value::DateTime(d) if is_datetime(d) => d.clone(),
        Value::DateTime(d) => scalar(d),
        Value::Raw(r) => r.clone(),
        Value::List(_) => return None,
    })
}

/// An item of a flow list: quoted when it holds a character that ends an item.
fn flow_item(s: &str) -> String {
    if s.contains([',', '[', ']', '{', '}']) {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        scalar(s)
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

/// Whether the card may change the property `key` of `text` (EDIT-180): one value on its line, a flow list
/// that closes on it, or a block list of `- ` items. A text block (`|`, `>`), a nested map, a flow list or
/// map over several lines, an anchor or a tag, and a value with a comment after it (the reader keeps the
/// comment in the value) are shown as text and left alone. A key that is not there can be added.
pub fn editable(text: &str, key: &str) -> bool {
    if markdown::block_being_typed(text) {
        return false;
    }
    let n = markdown::front_matter_lines(text);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let Some(i) = (1..n.saturating_sub(1)).find(|&i| {
        let l = lines[i];
        !l.starts_with([' ', '\t']) && l.split_once(':').is_some_and(|(k, _)| k.trim_end().eq_ignore_ascii_case(key.trim()) && !k.is_empty())
    }) else {
        return true;
    };
    let rest = lines[i].split_once(':').map_or("", |(_, r)| r.trim_end_matches(['\r', '\n'])).trim();
    let under = || (i + 1..n.saturating_sub(1)).take_while(|&j| continues(lines[j]));
    if rest.is_empty() {
        return under().all(|j| {
            let l = lines[j].trim();
            l == "-" || (l.starts_with("- ") && trailing_comment(l).is_empty())
        });
    }
    if !trailing_comment(rest).is_empty() || under().next().is_some() {
        return false;
    }
    match rest.chars().next() {
        Some('|' | '>' | '&' | '*' | '!' | '{' | '#') => false,
        Some('[') => rest.ends_with(']'),
        _ => true,
    }
}

/// Whether a line belongs to the value of the key above it: indented, or an item of a block list.
fn continues(line: &str) -> bool {
    let l = line.trim_end_matches(['\r', '\n']);
    l.starts_with([' ', '\t']) || l.starts_with("- ") || l == "-"
}

/// `text` with the property `key` set to `value` (EDIT-179). The key keeps its spelling, its place and the line
/// ends of the note; every other byte is the same, comments and blank lines too. A comment after a
/// one-line value stays. A key that is not
/// there is added at the end of the front matter, and a note without front matter gets one at its top; a note whose front matter is being typed (no closing
/// line yet, [`markdown::block_being_typed`]) is left as it is.
pub fn write(text: &str, key: &str, value: &Value) -> String {
    if markdown::block_being_typed(text) {
        return text.to_string();
    }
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
    let block = match value {
        Value::List(items) if items.is_empty() => format!("{key_text}: []{eol}"),
        Value::List(items) if old_rest.trim_start().starts_with('[') => format!("{key_text}: [{}]{eol}", items.iter().map(|i| flow_item(i)).collect::<Vec<_>>().join(", ")),
        Value::List(items) => {
            // a list that is there keeps the indent of its items
            let indent = (start + 1..end).find_map(|j| lines.get(j).filter(|l| l.trim_start().starts_with('-')).map(|l| &l[..l.len() - l.trim_start().len()])).filter(|_| found.is_some()).unwrap_or("  ");
            let mut out = format!("{key_text}:{eol}");
            for i in items {
                out.push_str(&format!("{indent}- {}{eol}", scalar(i)));
            }
            out
        }
        other => {
            let v = inline(other).unwrap_or_default();
            let blank = if v.is_empty() { "" } else { " " };
            format!("{key_text}:{blank}{v}{}{eol}", trailing_comment(old_rest))
        }
    };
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
