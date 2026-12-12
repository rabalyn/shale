//! Where the cursor is in the `template:` block of a template note's front matter, and the keys and values that block takes
//! (EDIT-297, #1207, TPL-002, TPL-032). The tables below are the key tables of the spec rows, kept in code;
//! `edit_297_the_keys_of_the_tables_are_the_keys_the_reader_knows` checks them against the reader of the block (`model`).

use crate::tag_assist::front_matter_line;

/// The keys of the `template:` block (TPL-002).
pub(super) const TEMPLATE_KEYS: &[&str] = &["name", "kind", "key", "folder", "filename", "capture"];
/// The keys of the `capture:` block (TPL-032).
pub(super) const CAPTURE_KEYS: &[&str] = &["target", "file", "heading", "position", "date-heading", "group"];
/// The values of `kind` (TPL-002).
pub(super) const KINDS: &[&str] = &["new-note", "insert", "capture"];
/// The values of `target` (TPL-032).
pub(super) const TARGETS: &[&str] = &["new-note", "heading", "journal"];
/// The values of `position` (TPL-032).
pub(super) const POSITIONS: &[&str] = &["append", "prepend"];

/// The values a key takes from a fixed list; none for a key whose value is free (and for `folder`, which lists the vault's folders).
pub(super) fn values_of(key: &str) -> Option<&'static [&'static str]> {
    match key {
        "kind" => Some(KINDS),
        "target" => Some(TARGETS),
        "position" => Some(POSITIONS),
        _ => None,
    }
}

/// What the cursor is typing.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Spot {
    /// a key of the `template:` block, or of its `capture:` block (`true`)
    Key { capture: bool },
    /// the value of this key
    Value(String),
}

/// The word being typed in the `template:` block: where it starts, what is typed and what it is.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Typing {
    pub start: usize,
    pub typed: String,
    pub spot: Spot,
}

/// The block a line belongs to.
#[derive(PartialEq, Eq)]
enum Block {
    Template,
    Capture,
    /// the items of `kind:` written as a list
    KindList,
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// The block of a line with `indent` whose lines above are `above`: the nearest line above that is less indented owns it.
fn block_of(above: &str, indent: usize) -> Option<Block> {
    let mut rows = above.lines().rev().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).map(|l| (indent_of(l), l.trim()));
    let (parent_indent, parent) = rows.find(|(i, _)| *i < indent)?;
    if parent == "template:" {
        return (parent_indent == 0).then_some(Block::Template);
    }
    let (_, grand) = rows.find(|(i, _)| *i < parent_indent)?;
    if grand != "template:" {
        return None;
    }
    match parent {
        "capture:" => Some(Block::Capture),
        "kind:" => Some(Block::KindList),
        _ => None,
    }
}

/// The word typed at byte `cursor` of `text` when that is a key or a value of the `template:` block (also a `capture: {…}` written
/// on one line); none anywhere else (the body, other properties, a line that is not indented).
pub(super) fn typing_at(text: &str, cursor: usize) -> Option<Typing> {
    let before = text.get(..cursor)?;
    let line_start = before.rfind('\n').map_or(0, |p| p + 1);
    if !front_matter_line(text, line_start) {
        return None;
    }
    let line = &before[line_start..];
    let indent = indent_of(line);
    if indent == 0 {
        return None;
    }
    let block = block_of(&before[..line_start], indent)?;
    let rest = line.trim_start();
    if block == Block::KindList {
        let typed = rest.strip_prefix("- ")?.trim_start();
        return word(typed, cursor).map(|(start, typed)| Typing { start, typed, spot: Spot::Value("kind".into()) });
    }
    // `capture: {target: heading, fi` written on one line: what follows the last `{` or `,` is a key of the capture block
    let (segment, capture) = match rest.strip_prefix("capture:").filter(|_| block == Block::Template).and_then(|r| r.find('{').map(|_| r)) {
        Some(flow) if !flow.contains('}') => (flow.rsplit(['{', ',']).next().unwrap_or("").trim_start(), true),
        _ => (rest, block == Block::Capture),
    };
    match segment.find(':') {
        Some(colon) => {
            let (key, after) = (segment[..colon].trim(), &segment[colon + 1..]);
            if !after.starts_with([' ', '\t']) {
                return None;
            }
            let typed = after.trim_start();
            Some(Typing { start: cursor - typed.len(), typed: typed.to_string(), spot: Spot::Value(key.to_string()) })
        }
        None => word(segment, cursor).map(|(start, typed)| Typing { start, typed, spot: Spot::Key { capture } }),
    }
}

/// The word `typed` that ends at `cursor`: where it starts and what it is, when it has only the characters of a key or a value.
fn word(typed: &str, cursor: usize) -> Option<(usize, String)> {
    typed.chars().all(|c| c.is_alphabetic() || c == '-').then(|| (cursor - typed.len(), typed.to_string()))
}
