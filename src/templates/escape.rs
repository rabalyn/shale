//! A value is written for the place where it lands (TPL-007, TPL-061): a front matter value, the file
//! name, a link, a heading, the body. The value is text a person typed (or the clipboard): it never
//! adds a front matter key, never ends a link, never adds a heading, never leaves the folder.

/// Where a value lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// the body: as it is
    Body,
    /// a heading line: line breaks become spaces
    Heading,
    /// a line of the front matter that is no `key: value` (a block text): one line
    Line,
    /// inside `"…"` of a front matter value
    DoubleQuoted,
    /// inside `'…'` of a front matter value
    SingleQuoted,
    /// in a flow list of a front matter value, next to other text: the characters of the list are left out
    FlowInline,
    /// the target of a wiki link, `[[…]]`
    Wiki,
    /// the text of a Markdown link, `[…]`
    Label,
    /// the target of a Markdown link, `](…)`
    Target,
}

/// Write `v` into `out` as `place` needs it.
pub fn into(place: Place, v: &str, out: &mut String) {
    if place == Place::Body {
        out.push_str(v);
        return;
    }
    let mut chars = v.chars().peekable();
    while let Some(c) = chars.next() {
        let line_break = c == '\n' || c == '\u{2028}' || c == '\u{2029}' || (c == '\r' && chars.peek() != Some(&'\n'));
        if c == '\r' && !line_break {
            continue;
        }
        match place {
            Place::Body => {}
            Place::Heading | Place::Line => out.push(if line_break { ' ' } else { c }),
            Place::DoubleQuoted => match c {
                _ if line_break || (c.is_control() && c != '\t') => out.push(' '),
                '\\' | '"' => {
                    out.push('\\');
                    out.push(c);
                }
                _ => out.push(c),
            },
            Place::SingleQuoted => match c {
                _ if line_break || (c.is_control() && c != '\t') => out.push(' '),
                '\'' => out.push_str("''"),
                _ => out.push(c),
            },
            Place::FlowInline => out.push(if line_break || c.is_control() || "[]{},\"'#".contains(c) { ' ' } else { c }),
            Place::Wiki => match c {
                '[' | ']' | '|' => {}
                _ => out.push(if line_break || c.is_control() { ' ' } else { c }),
            },
            Place::Label => match c {
                '[' | ']' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                _ => out.push(if line_break || c.is_control() { ' ' } else { c }),
            },
            Place::Target => {
                if c.is_control() || " ()<>[]\\\"".contains(c) {
                    let mut buf = [0u8; 4];
                    c.encode_utf8(&mut buf).bytes().for_each(|b| out.push_str(&format!("%{b:02X}")));
                } else {
                    out.push(c);
                }
            }
        }
    }
}

/// A name typed for a question for people, written as plain text on one line (TPL-067): no link and no line start (a heading, a
/// quote, a list item) can come out of it.
pub fn plain_name(v: &str) -> String {
    let mut out = String::new();
    into(Place::Label, v.trim(), &mut out);
    let digits = out.chars().take_while(char::is_ascii_digit).count();
    let numbered = digits > 0 && out[digits..].starts_with(['.', ')']);
    if numbered || out.starts_with(['#', '>', '-', '*', '+', '`', '=', '~', '|']) {
        out.insert(if numbered { digits } else { 0 }, '\\');
    }
    out
}

/// `v` as one double-quoted YAML scalar on one line.
pub fn yaml_double(v: &str) -> String {
    let mut out = String::from("\"");
    into(Place::DoubleQuoted, v, &mut out);
    out.push('"');
    out
}

/// Is `v` a plain YAML scalar that is read back as the same text on one line?
fn plain_safe(v: &str) -> bool {
    !v.is_empty()
        && v == v.trim()
        && !v.starts_with(|c: char| "[]{}*&!|>'\"%@`-?:#,".contains(c))
        && !v.contains(": ")
        && !v.contains(" #")
        && !v.ends_with(':')
        && !v.chars().any(char::is_control)
        && !matches!(v.to_ascii_lowercase().as_str(), "true" | "false" | "yes" | "no" | "on" | "off" | "null" | "~" | "y" | "n")
}

/// `v` as a YAML scalar for a front matter value: plain when that reads back the same, else double-quoted; on one line
/// (a line break becomes a space, so a value cannot add a key or end the front matter). An empty value stays empty.
pub fn yaml_value(v: &str) -> String {
    let mut line = String::new();
    into(Place::Line, v, &mut line);
    let line = line.trim().to_string();
    if line.is_empty() || plain_safe(&line) {
        line
    } else {
        yaml_double(&line)
    }
}

/// `v`, the whole file name a pattern made, as a file name (TPL-007): what Windows forbids, `/`, `\` and `..` are replaced,
/// and a name that is empty or ends in a dot or a space is made valid.
pub fn file_name(v: &str) -> String {
    let mut s: String = v.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c }).collect();
    while s.contains("..") {
        s = s.replace("..", "-");
    }
    let s = s.trim().trim_end_matches(['.', ' ']).trim_start_matches('.').trim();
    if s.is_empty() {
        "Untitled".to_string()
    } else {
        s.to_string()
    }
}
