//! `<details>` (#740, EDIT-188): a collapsible block written as HTML, the way GitHub and Obsidian
//! notes have it:
//!
//! ```text
//! <details>
//! <summary>The title</summary>
//!
//! Body, any Markdown.
//! </details>
//! ```
//!
//! Pure text, no UI. The reading view draws the block with a chevron ([`crate::reader`]), the editor
//! dims the tags ([`tags_in_line`]) and every export prints the block open, the summary as a bold
//! line ([`flatten`], called by [`super::export_prep::prepare_for_export`]).
//!
//! The tags are read when they stand on lines of their own: `<details>` (with `open` for a block
//! that starts open) alone on its line, a `<summary>…</summary>` on that line or on the next
//! non-blank one, and `</details>` alone on its line. Not blocks: one in a fenced code block or the
//! front matter, one that is never closed, a `</details>` with no opening, and the tags on the same
//! line as other text (`<details><summary>T</summary>body</details>`).

use std::borrow::Cow;
use std::ops::Range;

/// What the title says when the block has no `<summary>`: the browsers' own word.
pub const DEFAULT_SUMMARY: &str = "Details";

/// A `<details>` block of a note. Lines are the indexes of [`super::lines_with_offsets`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    /// from the line of `<details>` to the line of `</details>`, that one included
    pub lines: Range<usize>,
    /// how many blocks hold this one (0 for an outer one)
    pub depth: usize,
    /// the tag has the attribute `open`: the block starts open
    pub open: bool,
    /// the Markdown of the title (`<summary>`), [`DEFAULT_SUMMARY`] when there is none
    pub summary: String,
    /// the lines of the head: the `<details>` line and the line of the `<summary>` when that is another one
    pub head: Range<usize>,
    /// the lines between the head and `</details>`
    pub body: Range<usize>,
}

/// The `<details …>` tag that a line starts with: whether it has `open`, and what follows the tag. At most three spaces of indent.
fn open_tag(line: &str) -> Option<(bool, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let s = &line[indent..];
    let head = s.get(..8).filter(|h| h.eq_ignore_ascii_case("<details"))?;
    let rest = &s[head.len()..];
    if !rest.starts_with(['>', ' ', '\t']) {
        return None;
    }
    let end = rest.find('>')?;
    let open = rest[..end].split_whitespace().any(|a| a.eq_ignore_ascii_case("open") || a.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("open=")));
    Some((open, &rest[end + 1..]))
}

/// The Markdown inside `<summary>…</summary>` when `s` is nothing else (blanks around it are fine).
fn summary_of(s: &str) -> Option<&str> {
    summary_parts(s).map(|(_, inner, _)| &s[inner])
}

/// The three parts of a line that is a summary: the opening tag, the text, the closing tag (byte ranges of `s`).
fn summary_parts(s: &str) -> Option<(Range<usize>, Range<usize>, Range<usize>)> {
    let lower = s.to_ascii_lowercase();
    let start = lower.len() - lower.trim_start().len();
    let t = &lower[start..];
    if !t.starts_with("<summary") || !t["<summary".len()..].starts_with(['>', ' ', '\t']) {
        return None;
    }
    let gt = start + t.find('>')?;
    let close = lower.rfind("</summary>")?;
    if close < gt + 1 || !lower[close + "</summary>".len()..].trim().is_empty() {
        return None;
    }
    // the text between the tags may not hold a tag of its own kind
    (!lower[gt + 1..close].contains("<summary")).then_some(())?;
    Some((start..gt + 1, gt + 1..close, close..close + "</summary>".len()))
}

fn is_close(line: &str) -> bool {
    line.trim().eq_ignore_ascii_case("</details>")
}

/// The `<details>` blocks of `text`, in the order of their first lines (outer before inner).
pub fn find(text: &str) -> Vec<Details> {
    if !text.to_ascii_lowercase().contains("<details") {
        return Vec::new();
    }
    let lines = super::lines_with_offsets(text);
    let fenced = super::fenced_code_lines(text);
    let skip = super::front_matter_lines(text);
    let code = |n: usize| fenced.get(n).copied().unwrap_or(false);
    // the blocks that are open: the line of the tag, `open`, the summary and the end of the head
    let mut stack: Vec<(usize, bool, String, usize)> = Vec::new();
    let mut out: Vec<Details> = Vec::new();
    for (n, &(_, line)) in lines.iter().enumerate().skip(skip) {
        if code(n) {
            continue;
        }
        if let Some((open, rest)) = open_tag(line) {
            if rest.trim().is_empty() {
                // the summary may be on the next line that has text
                let next = (n + 1..lines.len()).find(|&j| !lines[j].1.trim().is_empty());
                match next.filter(|&j| !code(j)).and_then(|j| summary_of(lines[j].1).map(|s| (j, s))) {
                    Some((j, s)) => stack.push((n, open, s.trim().to_string(), j + 1)),
                    None => stack.push((n, open, DEFAULT_SUMMARY.to_string(), n + 1)),
                }
            } else if let Some(s) = summary_of(rest) {
                stack.push((n, open, s.trim().to_string(), n + 1));
            }
        } else if is_close(line) {
            if let Some((start, open, summary, head_end)) = stack.pop() {
                out.push(Details { lines: start..n + 1, depth: 0, open, summary, head: start..head_end, body: head_end..n });
            }
        }
    }
    out.sort_by_key(|d| d.lines.start);
    // a block that is inside another one is nested: the blocks that hold it are the ones that start before and end after
    let spans: Vec<Range<usize>> = out.iter().map(|d| d.lines.clone()).collect();
    for d in &mut out {
        d.depth = spans.iter().filter(|s| s.start < d.lines.start && d.lines.end <= s.end).count();
    }
    out
}

/// A line that is a tag of a block, for the editor, which draws line by line: the byte ranges of the tags of the line (they are
/// markup) and the range of the title, which is drawn bold. Empty for any other line. The line is not looked at for a matching
/// `</details>`: a tag with no partner is dimmed too.
pub fn tags_in_line(line: &str) -> (Vec<Range<usize>>, Option<Range<usize>>) {
    if is_close(line) {
        let start = line.len() - line.trim_start().len();
        return (std::iter::once(start..start + "</details>".len()).collect(), None);
    }
    let mut tags = Vec::new();
    let mut title = None;
    let mut rest_from = 0;
    if let Some((_, rest)) = open_tag(line) {
        let end = line.len() - rest.len();
        tags.push(line.len() - line.trim_start().len()..end);
        rest_from = end;
        if rest.trim().is_empty() {
            return (tags, None);
        }
    }
    if let Some((open, inner, close)) = summary_parts(&line[rest_from..]) {
        let at = |r: Range<usize>| r.start + rest_from..r.end + rest_from;
        tags.push(at(open));
        tags.push(at(close));
        title = Some(at(inner));
    } else if rest_from > 0 {
        // text after `<details>` that is no summary: the line is no tag line
        return (Vec::new(), None);
    }
    (tags, title)
}

/// The text of a note as an export prints it (EDIT-188): every block open, its title a bold line
/// (`**Title**`), the tags gone. The lines stay where they are: the `<details>` line is the title, the tag lines that remain
/// are empty. Only where the title would run into the text around it (no blank line between them) a blank line is added.
pub fn flatten(text: &str) -> Cow<'_, str> {
    let blocks = find(text);
    if blocks.is_empty() {
        return Cow::Borrowed(text);
    }
    let lines: Vec<&str> = super::lines_with_offsets(text).into_iter().map(|(_, l)| l).collect();
    let mut shown: Vec<Option<String>> = lines.iter().map(|l| Some((*l).to_string())).collect();
    for b in &blocks {
        shown[b.head.start] = Some(format!("**{}**", b.summary));
        shown[b.head.start + 1..b.head.end].fill(Some(String::new()));
        shown[b.lines.end - 1] = Some(String::new());
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + blocks.len());
    for (n, line) in shown.into_iter().enumerate() {
        let line = line.unwrap_or_default();
        let titles = blocks.iter().any(|b| b.head.start == n);
        // the title is a paragraph of its own: a blank line before it and after it, when there is none yet
        if titles && out.last().is_some_and(|l| !l.trim().is_empty()) {
            out.push(String::new());
        }
        let after_title = blocks.iter().any(|b| b.head.end == n && b.head.end - b.head.start == 1);
        if after_title && !line.trim().is_empty() {
            out.push(String::new());
        }
        out.push(line);
    }
    Cow::Owned(out.join("\n"))
}
