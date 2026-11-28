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
        if !own_line && !super::transclusion::is_item(line) {
            // a paragraph: the ID names it from its first line
            while target > front && !blank(target - 1) && !is_fenced(target - 1) && super::heading_level(lines[target - 1].1).is_none() {
                target -= 1;
            }
        }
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

fn rewrite(text: &str, fill: impl Fn(&BlockId, usize) -> String) -> Cow<'_, str> {
    let found = find(text);
    if found.is_empty() {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for b in &found {
        let r = cut(text, b);
        out.push_str(&text[at..r.start]);
        out.push_str(&fill(b, r.len()));
        at = r.end;
    }
    out.push_str(&text[at..]);
    out.into()
}

/// `text` without its block IDs, for an export (LINK-009): the `^id` and the blanks before it are gone,
/// every line stays where it was (an ID alone on its line leaves a blank line).
pub fn strip(text: &str) -> Cow<'_, str> {
    rewrite(text, |_, _| String::new())
}

/// `text` with the marker of every block ID written as `mark(id)` (the ID in lower case, without the `^`),
/// after a blank unless the marker was on a line of its own: the site writes an anchor in its place
/// (LINK-009, #756). Every line stays where it was.
pub fn replace<'a>(text: &'a str, mark: &dyn Fn(&str) -> String) -> Cow<'a, str> {
    rewrite(text, |b, _| {
        let m = mark(&b.id.to_lowercase());
        if b.own_line || m.is_empty() {
            m
        } else {
            format!(" {m}")
        }
    })
}

/// `text` with its block IDs written as spaces, for the reading view: every offset stays.
pub fn mask(text: &str) -> Cow<'_, str> {
    rewrite(text, |_, n| " ".repeat(n))
}

/// A block that has no ID yet and can get one (LINK-009, #756).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The line the ID is written at the end of: the paragraph's last line, or the list item's line.
    pub line: usize,
    /// That line, trimmed.
    pub text: String,
}

/// The blocks of `text` that can get an ID at the end of a line: paragraphs (the ID goes on the last
/// line) and list items (on the item's line). Not offered: headings, quotes and tables (their ID goes
/// on a line of its own, which no completion writes), code, comments, front matter, the lines that
/// continue a list item, and a block that has an ID already.
pub fn without_id(text: &str) -> Vec<Candidate> {
    let masked = super::comments::mask(text);
    let lines: Vec<&str> = super::lines_with_offsets(&masked).into_iter().map(|(_, l)| l).collect();
    let front = super::front_matter_lines(&masked);
    let fenced = super::fenced_code_lines(&masked);
    let have = find(text);
    let mut out: Vec<Candidate> = Vec::new();
    let push = |first: usize, last: usize, out: &mut Vec<Candidate>| {
        let named = have.iter().any(|b| (!b.own_line && b.line == last) || (b.own_line && b.target == first));
        if !named {
            out.push(Candidate { line: last, text: lines[last].trim().to_string() });
        }
    };
    let mut para: Option<usize> = None;
    let mut in_item = false;
    for li in front..=lines.len() {
        let line = lines.get(li).copied().unwrap_or("");
        let plain = li < lines.len() && !fenced.get(li).copied().unwrap_or(false) && !line.trim().is_empty() && !is_other(line);
        let item = plain && super::transclusion::is_item(line);
        if plain && !item && (para.is_some() || !(in_item && line.starts_with([' ', '\t']))) {
            para.get_or_insert(li);
            continue;
        }
        if let Some(first) = para.take() {
            push(first, li - 1, &mut out);
        }
        if item {
            push(li, li, &mut out);
        }
        in_item = item || (plain && in_item);
    }
    out
}

/// A line that is no paragraph text: a heading, a quote, a table row or a rule.
fn is_other(line: &str) -> bool {
    let t = line.trim_start();
    // an ID on a line of its own belongs to the block above it
    t.strip_prefix('^').is_some_and(|id| is_id(id.trim_end())) || super::heading_level(line).is_some() || t.starts_with(['>', '|']) || (t.len() >= 3 && t.chars().all(|c| matches!(c, '-' | '*' | '_' | ' ')) && t.chars().any(|c| c != ' '))
}

/// A new ID for the block of `text` at `line`: six letters and digits made from that line, the same
/// each time it is asked, and not one that the note has already.
pub fn new_id(text: &str, line: usize) -> String {
    use std::hash::{Hash, Hasher};
    let taken: Vec<String> = find(text).into_iter().map(|b| b.id.to_lowercase()).collect();
    let mut salt = 0u32;
    loop {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text.lines().nth(line).unwrap_or_default().trim(), line, salt).hash(&mut h);
        let mut n = h.finish();
        let id: String = (0..6)
            .map(|_| {
                let c = b"abcdefghijklmnopqrstuvwxyz0123456789"[(n % 36) as usize] as char;
                n /= 36;
                c
            })
            .collect();
        if !taken.contains(&id) {
            return id;
        }
        salt += 1;
    }
}

/// `text` with ` ^id` at the end of `line`, when that line is `expect` (trimmed) and has no ID; None
/// when the note has changed since the block was listed.
pub fn add_id(text: &str, line: usize, expect: &str, id: &str) -> Option<String> {
    if !is_id(id) {
        return None;
    }
    let (off, l) = *super::lines_with_offsets(text).get(line)?;
    if l.trim() != expect || find(text).iter().any(|b| b.line == line) {
        return None;
    }
    let mut out = text.to_string();
    out.insert_str(off + l.trim_end().len(), &format!(" ^{id}"));
    Some(out)
}

/// How the `#…` part of a link is looked up among the places of a note that exports know: a block
/// (`^id`) by its ID in lower case with the `^`, a heading by its plain text in lower case.
pub fn place_key(part: &str) -> String {
    if part.trim_start().starts_with('^') {
        part.trim().to_lowercase()
    } else {
        super::heading_plain(part).to_lowercase()
    }
}
