//! Block IDs (LINK-009): `^id` at the end of a paragraph, a list item or any line, or on a line of its own
//! after a block (a table, a quote), and the links `[[Note#^id]]` that point at them. Pure text, no UI.

use std::borrow::Cow;
use std::ops::Range;

/// One block ID of a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockId {
    /// The ID, without the `^`.
    pub id: String,
    /// The line the marker is on (0-based).
    pub line: usize,
    /// The first line of the block the ID names: `line` itself, or for an ID on a line of its own the
    /// first line of the block above it (blank lines between are skipped).
    pub target: usize,
    /// The bytes of the marker, `^id`.
    pub range: Range<usize>,
    /// Whether the marker is alone on its line.
    pub own_line: bool,
}

/// Whether `s` can be a block ID (letters, digits and `-`, as in Obsidian).
pub fn is_id(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The block IDs of `text`, in order. Not looked at: the front matter, fenced code and comments.
pub fn find(text: &str) -> Vec<BlockId> {
    let mut out = Vec::new();
    if !text.contains('^') {
        return out;
    }
    let masked = super::comments::mask(text);
    let lines = super::lines_with_offsets(&masked);
    let front = super::front_matter_lines(&masked);
    let fenced = super::fenced_code_lines(&masked);
    let is_fenced = |i: usize| fenced.get(i).copied().unwrap_or(false);
    let blank = |i: usize| lines[i].1.trim().is_empty();
    for (li, &(off, line)) in lines.iter().enumerate().skip(front) {
        if is_fenced(li) {
            continue;
        }
        let line = line.trim_end();
        let Some(pos) = line.rfind('^') else { continue };
        let id = &line[pos + 1..];
        let before = &line[..pos];
        if !is_id(id) || !(before.is_empty() || before.ends_with([' ', '\t'])) {
            continue;
        }
        let own_line = before.trim().is_empty();
        let mut target = li;
        if own_line {
            let mut i = li;
            while i > front && blank(i - 1) {
                i -= 1;
            }
            if i > front {
                target = i - 1;
                while target > front && !blank(target - 1) && !is_fenced(target - 1) {
                    target -= 1;
                }
            }
        }
        out.push(BlockId { id: id.to_string(), line: li, target, range: off + pos..off + pos + 1 + id.len(), own_line });
    }
    out
}

/// The line of the block with the ID `id` (with or without the `^`, ignoring case): the first match.
pub fn find_block(text: &str, id: &str) -> Option<usize> {
    let want = id.trim().trim_start_matches('^').to_lowercase();
    find(text).into_iter().find(|b| b.id.to_lowercase() == want).map(|b| b.target)
}

/// The bytes to take out for the marker of `b`: the marker, and the blanks before it unless it is
/// alone on its line.
fn cut(text: &str, b: &BlockId) -> Range<usize> {
    if b.own_line {
        b.range.clone()
    } else {
        text[..b.range.start].trim_end_matches([' ', '\t']).len()..b.range.end
    }
}

fn rewrite(text: &str, fill: impl Fn(&str) -> String) -> Cow<'_, str> {
    let found = find(text);
    if found.is_empty() {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for b in &found {
        let r = cut(text, b);
        out.push_str(&text[at..r.start]);
        out.push_str(&fill(&text[r.clone()]));
        at = r.end;
    }
    out.push_str(&text[at..]);
    out.into()
}

/// `text` without its block IDs, for an export (LINK-009): the `^id` and the blanks before it are gone,
/// every line stays where it was (an ID alone on its line leaves a blank line).
pub fn strip(text: &str) -> Cow<'_, str> {
    rewrite(text, |_| String::new())
}

/// `text` with its block IDs written as spaces, for the reading view: every offset stays.
pub fn mask(text: &str) -> Cow<'_, str> {
    rewrite(text, |s| " ".repeat(s.len()))
}
