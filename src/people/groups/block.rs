//! The group block of a note (PPL-042): a callout `> [!group] [[Team A]]` whose list lines `> - [[Person]]` are the group's people.
//! The block ends at the first line that is not part of the callout. This finds the blocks and their lines in a text and writes
//! a new one; what an update changes is only inside the ranges found here.

use crate::markdown;
use std::ops::Range;

/// The callout type of a group block.
const TYPE: &str = "[!group]";

/// One list line of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// the bytes of the line, without its line break
    pub line: Range<usize>,
    /// the target of the person's link as written (`Anna` of `[[Anna|A.]]`)
    pub target: String,
    /// the bytes of the whole link, `[[Anna|A.]]`
    pub link: Range<usize>,
}

/// A group block found in a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// the target of the group's link in the title as written (`Team A`)
    pub group: String,
    /// the bytes of all its lines, without the last line break: an appended line goes at `lines.end`
    pub lines: Range<usize>,
    /// how many quote marks its head line has: 2 for a block inside an attendee list
    pub depth: usize,
    /// its list lines that have a link, in the order written
    pub items: Vec<Item>,
}

/// The lines of `text` with their start byte and without the line break (and without a `\r` before it).
fn lines_of(text: &str) -> Vec<(usize, &str)> {
    let mut at = 0;
    text.split('\n')
        .map(|l| {
            let start = at;
            at += l.len() + 1;
            (start, l.strip_suffix('\r').unwrap_or(l))
        })
        .collect()
}

/// What follows the quote marks of a callout line: the byte offset of the content and the content. None for a line that is no quote.
fn quoted(line: &str) -> Option<(usize, &str)> {
    let t = line.trim_start_matches(' ');
    if !t.starts_with('>') {
        return None;
    }
    let mut at = line.len() - t.len();
    let mut rest = t;
    while let Some(r) = rest.strip_prefix('>') {
        at += 1;
        let spaces = r.len() - r.trim_start_matches(' ').len();
        at += spaces;
        rest = &r[spaces..];
    }
    Some((at, rest))
}

/// How many quote marks `line` starts with.
fn depth_of(line: &str) -> usize {
    quoted(line).map_or(0, |(at, _)| line[..at].matches('>').count())
}

/// The first link of `s` that is no embed, with its range in `s`.
fn first_link(s: &str) -> Option<markdown::LinkSpan> {
    markdown::find_links(s).into_iter().find(|l| !l.embed)
}

/// Every group block of `text`, in the order of the text (PPL-042). A text inside the front matter is never a block.
pub fn find(text: &str) -> Vec<Block> {
    let front = markdown::front_matter_head(text).len();
    let lines = lines_of(text);
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let (start, line) = lines[i];
        let header = (start >= front).then(|| quoted(line)).flatten().filter(|(_, c)| c.get(..TYPE.len()).is_some_and(|h| h.eq_ignore_ascii_case(TYPE)));
        let Some((_, content)) = header else {
            i += 1;
            continue;
        };
        let title = &content[TYPE.len()..];
        let Some(group) = first_link(title) else {
            i += 1;
            continue;
        };
        let depth = depth_of(line);
        let mut block = Block { group: group.target, lines: start..start + line.len(), depth, items: vec![] };
        let mut j = i + 1;
        while j < lines.len() && depth_of(lines[j].1) >= depth {
            let (s, l) = lines[j];
            block.lines.end = s + l.len();
            if let Some((c_at, c)) = quoted(l) {
                let bullet = ["- ", "* ", "+ "].iter().find(|b| c.starts_with(**b));
                if let Some(b) = bullet {
                    let prefix_len = c_at + b.len();
                    if let Some(link) = first_link(&l[prefix_len..]) {
                        block.items.push(Item { line: s..s + l.len(), target: link.target, link: s + prefix_len + link.range.start..s + prefix_len + link.range.end });
                    }
                }
            }
            j += 1;
        }
        out.push(block);
        i = j;
    }
    out
}

/// A new group block (PPL-041, PPL-042): the title with `group_link` and one line per entry of `people` (each a link, as the vault
/// writes it), without markers and without a closing line break. `boxes`: each line has an open tick box (PPL-080).
pub fn render(group_link: &str, people: &[String], boxes: bool) -> String {
    let mut out = format!("> {TYPE} {group_link}");
    let bullet = if boxes { "\n> - [ ] " } else { "\n> - " };
    for p in people {
        out.push_str(bullet);
        out.push_str(p);
    }
    out
}
