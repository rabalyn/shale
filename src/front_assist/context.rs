//! Where the cursor is in the front matter of a note, and what it is typing there (EDIT-310 to EDIT-314, #1295): a property name,
//! or the value of one, also an item of its list (`order: [a, ` and `- `). The lists of [`super::sources`] open from it.

use crate::markdown;
use crate::tag_assist::front_matter_line;

/// What the cursor is typing.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Spot {
    /// the name of a property
    Key,
    /// a value of the property of this name
    Value(String),
}

/// The word being typed in the front matter: where it starts, what is typed and what it is.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Typing {
    pub start: usize,
    pub typed: String,
    pub spot: Spot,
}

/// The properties of the front matter of `text` with their values, names in lower case; also while it is not closed yet (a note
/// that is being typed has no closing `---`, which `markdown::front_matter_values` does not read).
pub(super) fn properties(text: &str) -> Vec<(String, Vec<String>)> {
    if !markdown::front_matter_head(text).is_empty() || !text.starts_with("---") {
        return markdown::front_matter_values(text);
    }
    let Some((_, rest)) = text.split_once('\n') else { return Vec::new() };
    markdown::front_matter_values(&format!("---\n{rest}\n---"))
}

/// A character a property name is made of.
fn is_key_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_')
}

fn is_key(word: &str) -> bool {
    !word.is_empty() && word.chars().all(is_key_char)
}

/// The word typed at byte `cursor` of `text` when that is a property name or a value in the front matter; none anywhere else (the
/// body, an indented line that is no list item: the `template:` block has its own help, a value in quotes or a comment).
pub(super) fn typing_at(text: &str, cursor: usize) -> Option<Typing> {
    let before = text.get(..cursor)?;
    let line_start = before.rfind('\n').map_or(0, |p| p + 1);
    if !front_matter_line(text, line_start) {
        return None;
    }
    let line = &before[line_start..];
    let rest = line.trim_start();
    if let Some(item) = rest.strip_prefix("- ") {
        let key = list_owner(&before[..line_start])?;
        return value_at(item.trim_start(), cursor, key);
    }
    if line.len() != rest.len() {
        return None;
    }
    match line.find(':') {
        // a line that starts with `-` is a list item or the closing `---` being typed, no name
        None => (line.is_empty() || (is_key(line) && !line.starts_with('-'))).then(|| Typing { start: cursor - line.len(), typed: line.to_string(), spot: Spot::Key }),
        Some(colon) => {
            let (key, after) = (&line[..colon], &line[colon + 1..]);
            if !is_key(key) || !after.starts_with([' ', '\t']) {
                return None;
            }
            let value = after.trim_start();
            match value.strip_prefix('[') {
                Some(inner) if !inner.contains(']') => value_at(inner.rsplit(',').next().unwrap_or("").trim_start(), cursor, key.to_lowercase()),
                _ => value_at(value, cursor, key.to_lowercase()),
            }
        }
    }
}

/// The value `word` that ends at `cursor` for the property `key`; none for a word a plain value cannot be (quotes, brackets, a comment).
fn value_at(word: &str, cursor: usize, key: String) -> Option<Typing> {
    if word.starts_with(['"', '\'', '{', '|', '>', '&', '*', '!']) || word.contains(['[', ']', '#']) {
        return None;
    }
    Some(Typing { start: cursor - word.len(), typed: word.to_string(), spot: Spot::Value(key) })
}

/// The property that owns the list whose item is typed below `above`: the nearest line above that is no item, when it is `key:` and
/// nothing else, not indented.
fn list_owner(above: &str) -> Option<String> {
    let owner = above.lines().rev().find(|l| !l.trim_start().starts_with("- ") && l.trim() != "-")?;
    let key = owner.trim_end().strip_suffix(':')?;
    is_key(key).then(|| key.to_lowercase())
}
