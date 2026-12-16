//! Where a picture written for an `<img>` tag stands in the raw HTML blocks of CommonMark (DOCX-027, #1446): pandoc reads a
//! line that starts such a block (type 6: `<div>`, `<p>`, `<table>` …; type 7: a complete tag alone on its line, `<img src>`
//! or `<picture>`) and every line below it up to the next blank line as one raw block, which the Word writer drops with the
//! text in it. A Markdown picture inside such a block is lost too, so the picture gets blank lines around it and ends the block.
//! A block of `<pre>`, `<script>`, `<style>` or `<textarea>` is left alone.

use std::ops::Range;

/// What surrounds a picture in the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// in a paragraph or alone: nothing to do
    Free,
    /// in a raw HTML block that starts at the margin: the picture needs blank lines around it
    Open,
    /// in a `<pre>`, `<script>`, `<style>` or `<textarea>` block: the text is left alone
    Verbatim,
    /// the line is in a list or a quote and starts a raw HTML block there: blank lines would need the prefix of the container
    Container,
}

/// The names of the tags that start a block of type 6.
const BLOCKS: [&str; 62] = [
    "address",
    "article",
    "aside",
    "base",
    "basefont",
    "blockquote",
    "body",
    "caption",
    "center",
    "col",
    "colgroup",
    "dd",
    "details",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "fieldset",
    "figcaption",
    "figure",
    "footer",
    "form",
    "frame",
    "frameset",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hr",
    "html",
    "iframe",
    "legend",
    "li",
    "link",
    "main",
    "menu",
    "menuitem",
    "nav",
    "noframes",
    "ol",
    "optgroup",
    "option",
    "p",
    "param",
    "search",
    "section",
    "summary",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "title",
    "tr",
    "track",
    "ul",
];

/// The names of the tags whose block (type 1) ends at the closing tag, not at a blank line.
const VERBATIM: [&str; 4] = ["pre", "script", "style", "textarea"];

/// The name (lower case) of the tag `s` starts with, whether it is a closing tag, and the text after the name.
fn tag_name(s: &str) -> Option<(String, bool, &str)> {
    let r = s.strip_prefix('<')?;
    let (closing, r) = r.strip_prefix('/').map_or((false, r), |r| (true, r));
    if !r.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let n = r.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).unwrap_or(r.len());
    Some((r[..n].to_ascii_lowercase(), closing, &r[n..]))
}

/// Whether `rest` (after a tag name) goes on as CommonMark wants for the start of a block: a blank, `>`, `/>` or the end.
fn name_ends(rest: &str) -> bool {
    rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == '>') || rest.starts_with("/>")
}

/// The text after the first `>` of an open tag that is not in quotes.
fn after_open_tag(rest: &str) -> Option<&str> {
    let mut quote: Option<char> = None;
    for (i, c) in rest.char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Some(&rest[i + 1..]),
            _ => {}
        }
    }
    None
}

/// Whether `s` starts a raw block of type 6.
fn starts_type6(s: &str) -> bool {
    tag_name(s).is_some_and(|(n, _, rest)| BLOCKS.contains(&n.as_str()) && name_ends(rest))
}

/// Whether `s` starts a raw block of type 1 (`<pre`, `<script`, `<style`, `<textarea`).
fn starts_type1(s: &str) -> bool {
    tag_name(s).is_some_and(|(n, closing, rest)| !closing && VERBATIM.contains(&n.as_str()) && name_ends(rest))
}

/// Whether `s` is a complete open or closing tag alone on its line (type 7; not one of the type 1 names).
fn starts_type7(s: &str) -> bool {
    let Some((name, closing, rest)) = tag_name(s) else { return false };
    if VERBATIM.contains(&name.as_str()) || !(name_ends(rest) || rest.starts_with('/')) {
        return false;
    }
    let after = if closing { rest.trim_start().strip_prefix('>') } else { after_open_tag(rest) };
    after.is_some_and(|a| a.trim().is_empty())
}

/// The line without its indentation, when that is at most three columns (a tab is four); None for more: that is code.
fn at_margin(line: &str) -> Option<&str> {
    let mut cols = 0;
    for (i, c) in line.char_indices() {
        match c {
            ' ' => cols += 1,
            '\t' => cols += 4,
            _ => return (cols <= 3).then_some(&line[i..]),
        }
    }
    Some("")
}

/// The line after the marks of a quote or a list item at its start (`> `, `- `, `1. `), when it has any.
fn after_container(line: &str) -> Option<&str> {
    let mut rest = at_margin(line)?;
    let mut any = false;
    loop {
        let t = rest.trim_start();
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        let next = if let Some(r) = t.strip_prefix('>') {
            r
        } else if let Some(r) = t.strip_prefix(['-', '*', '+']).filter(|r| r.starts_with([' ', '\t'])) {
            r
        } else if (1..=9).contains(&digits) && t[digits..].starts_with(['.', ')']) && t[digits + 1..].starts_with([' ', '\t']) {
            &t[digits + 1..]
        } else {
            return any.then_some(t);
        };
        any = true;
        rest = next;
    }
}

/// Whether `line` opens or closes a fenced code block.
fn is_fence(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```") || t.starts_with("~~~")
}

/// The lines of the paragraph-like run (no blank line, no fence) that ends with the line of `at`, the first line first.
fn run_lines(text: &str, at: usize) -> Vec<&str> {
    let line_start = |p: usize| text[..p].rfind('\n').map_or(0, |i| i + 1);
    let start = line_start(at);
    let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    let mut lines = vec![&text[start..end]];
    let mut s = start;
    while s > 0 {
        let prev = line_start(s - 1);
        let line = &text[prev..s - 1];
        if line.trim().is_empty() || is_fence(line) {
            break;
        }
        lines.push(line);
        s = prev;
    }
    lines.reverse();
    lines
}

/// Where the last of `lines` (the lines of a run without a blank line, the first one first) stands in the raw HTML blocks of
/// CommonMark: `Open`, `Verbatim` or `Free`.
fn state(lines: &[&str]) -> Place {
    let (mut open, mut verbatim, mut fresh) = (false, false, true);
    for (k, line) in lines.iter().enumerate() {
        let lower = line.to_ascii_lowercase();
        let closes = VERBATIM.iter().any(|n| lower.contains(&format!("</{n}")));
        let last = k + 1 == lines.len();
        if verbatim {
            if last {
                return Place::Verbatim;
            }
            verbatim = !closes;
            fresh = !verbatim;
            continue;
        }
        // a block of type 7 cannot interrupt a paragraph: it starts a run, follows a heading or the end of a block of type 1
        let may7 = fresh || (k > 0 && lines[k - 1].trim_start().starts_with('#'));
        fresh = false;
        let Some(t) = at_margin(line).filter(|_| !open) else { continue };
        if starts_type1(t) {
            if last {
                return Place::Verbatim;
            }
            verbatim = !closes;
            fresh = !verbatim;
        } else if starts_type6(t) || (may7 && starts_type7(t)) {
            open = true;
        }
    }
    if open {
        Place::Open
    } else {
        Place::Free
    }
}

/// Where the tag at `at` of `text` stands.
pub fn place(text: &str, at: usize) -> Place {
    let lines = run_lines(text, at);
    let last = lines.last().copied().unwrap_or("");
    if let Some(rest) = after_container(last) {
        return if starts_type6(rest) { Place::Container } else { Place::Free };
    }
    state(&lines)
}

/// Whether `line` (without indentation) starts a raw block that would take the lines below it with it: a tag of type 6 or 1, or a
/// complete tag alone on its line.
fn starts_block(line: &str) -> bool {
    starts_type6(line) || starts_type1(line) || starts_type7(line)
}

/// The edit that puts `replacement` in place of `tag` so that it ends the raw block of its line: blank lines around it, and the
/// text that stood after the tag, in the line and in the lines below up to the next blank line, as paragraphs or blocks of their
/// own with their indentation taken off (four columns would make it code); a line of them that starts a raw block again (`</p>`)
/// gets a blank line after it, or it would take the text below it along. Returns the range to replace (it reaches to the end of
/// the block) and the text for it.
pub fn split(text: &str, tag: Range<usize>, replacement: &str) -> (Range<usize>, String) {
    let line_end = text[tag.end..].find('\n').map_or(text.len(), |i| tag.end + i);
    let mut lines = vec![text[tag.end..line_end].trim_start()];
    let mut end = line_end;
    while end < text.len() {
        let next = end + 1;
        let next_end = text[next..].find('\n').map_or(text.len(), |i| next + i);
        let line = &text[next..next_end];
        if line.trim().is_empty() || is_fence(line) {
            break;
        }
        lines.push(line.trim_start());
        end = next_end;
    }
    let mut out = format!("\n\n{replacement}\n\n{}", lines[0]);
    let mut blank = starts_block(lines[0]);
    for line in &lines[1..] {
        out.push_str(if blank { "\n\n" } else { "\n" });
        out.push_str(line);
        blank = starts_block(line);
    }
    (tag.start..end, out)
}

#[cfg(test)]
#[path = "html_block_tests.rs"]
mod tests;
