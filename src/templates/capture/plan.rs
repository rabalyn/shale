//! Where the text of a capture goes in a note (TPL-032 to TPL-034): a pure function from the text of the note (or none, for a
//! note that is not there yet) and the place to the edited text. It only ever **inserts** one block, so the rest of the note is
//! byte for byte as it was; the result says where the block went, so the window can keep the cursor of the person where it was.

use crate::markdown::front_matter_lines;

/// The place in a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    /// under the heading `path` (nested headings, outermost first), at the end of its section or, with `prepend`, directly
    /// after the heading line
    Heading { path: Vec<String>, prepend: bool },
    /// today's entry: under the heading `heading` (the date), at the end of its section
    Journal { heading: String },
}

/// The edited note: the block that was inserted is `text[at..at + added]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Planned {
    pub text: String,
    pub at: usize,
    pub added: usize,
}

/// One line of the note: where it starts and ends (the line break included) and what it says without the break.
struct Line<'a> {
    start: usize,
    end: usize,
    body: &'a str,
}

fn split(text: &str) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    let mut start = 0;
    for l in text.split_inclusive('\n') {
        out.push(Line { start, end: start + l.len(), body: l.trim_end_matches(['\n', '\r']) });
        start += l.len();
    }
    out
}

/// A heading of the note: its line, its level and its text.
struct Head {
    line: usize,
    level: usize,
    title: String,
}

/// `(level, text)` when the line is an ATX heading (up to three spaces of indent, one to six `#`; a closing run of `#` is not part of the text).
fn heading_of(body: &str) -> Option<(usize, String)> {
    let t = body.trim_start_matches(' ');
    if body.len() - t.len() > 3 {
        return None;
    }
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = &t[hashes..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    let title = rest.trim();
    let stripped = title.trim_end_matches('#');
    let title = if stripped.is_empty() || stripped.ends_with([' ', '\t']) { stripped.trim() } else { title };
    Some((hashes, title.to_string()))
}

fn fence_char(t: &str) -> Option<char> {
    if t.starts_with("```") {
        Some('`')
    } else if t.starts_with("~~~") {
        Some('~')
    } else {
        None
    }
}

/// The headings of the note outside its front matter and its fenced code blocks.
fn headings(lines: &[Line<'_>], skip: usize) -> Vec<Head> {
    let mut out = Vec::new();
    let mut fence: Option<char> = None;
    for (i, l) in lines.iter().enumerate().skip(skip) {
        if let Some(c) = fence_char(l.body.trim_start()) {
            match fence {
                None => fence = Some(c),
                Some(open) if open == c => fence = None,
                Some(_) => {}
            }
            continue;
        }
        if fence.is_some() {
            continue;
        }
        if let Some((level, title)) = heading_of(l.body) {
            out.push(Head { line: i, level, title });
        }
    }
    out
}

/// The line where the section of the heading `i` ends: the next heading of the same or a higher level, or the end of the note.
fn section_end(heads: &[Head], i: usize, lines: usize) -> usize {
    heads[i + 1..].iter().find(|h| h.level <= heads[i].level).map_or(lines, |h| h.line)
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// How much of `path` the note has: the number of parts found, and the heading of the last one. Each part is looked for
/// in the section of the one before it, at any deeper level, the first match counting.
fn locate(heads: &[Head], lines: usize, path: &[String]) -> (usize, Option<usize>) {
    let (mut lo, mut hi, mut level) = (0, heads.len(), 0);
    let (mut matched, mut deepest) = (0, None);
    for part in path {
        let Some(i) = (lo..hi).find(|&i| heads[i].level > level && same(&heads[i].title, part)) else { break };
        matched += 1;
        deepest = Some(i);
        level = heads[i].level;
        let end = section_end(heads, i, lines);
        lo = i + 1;
        hi = heads.partition_point(|h| h.line < end).max(lo);
    }
    (matched, deepest)
}

fn is_list_item(body: &str) -> bool {
    let t = body.trim_start();
    if ["- ", "* ", "+ "].iter().any(|p| t.starts_with(p)) || matches!(t, "-" | "*" | "+") {
        return true;
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    digits > 0 && t[digits..].starts_with([')', '.']) && t[digits + 1..].starts_with(' ')
}

/// The text of a capture without the blank lines around it.
fn clean(text: &str) -> String {
    let t = text.replace("\r\n", "\n").replace('\r', "\n");
    let t = t.trim_end();
    let skip: usize = t.split_inclusive('\n').take_while(|l| l.trim().is_empty()).map(str::len).sum();
    t[skip..].to_string()
}

/// The last line of `from..end` that is not blank.
fn last_nonblank(lines: &[Line<'_>], from: usize, end: usize) -> Option<usize> {
    (from..end).rfind(|&l| !lines[l].body.trim().is_empty())
}

/// Insert `text` into `note` at `spot`. A note that is not there (`None`) is made: its text is the headings of the spot and
/// the text. The text goes after a blank line (a list item that continues a list does not), after the last line of the section
/// that is not blank, so the blank lines that end a section stay where they are; a heading that is not there is added at the
/// end of its parent's section (the end of the note when no part of the path is there) with the level below its parent (the
/// level of the shallowest heading of the note, but at least 2, when no part is there; in a note with no headings 1 for a
/// heading path and 2 for a date). A `text` that is empty changes nothing.
pub fn insert(note: Option<&str>, spot: &Spot, text: &str) -> Planned {
    let old = note.unwrap_or("");
    let body = clean(text);
    if body.is_empty() {
        return Planned { text: old.to_string(), at: 0, added: 0 };
    }
    let eol = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let lines = split(old);
    let heads = headings(&lines, front_matter_lines(old).min(lines.len()));
    let (path, prepend, empty_level) = match spot {
        Spot::Heading { path, prepend } => (path.as_slice(), *prepend, 1),
        Spot::Journal { heading } => (std::slice::from_ref(heading), false, 2),
    };
    let (matched, deepest) = locate(&heads, lines.len(), path);
    let missing = &path[matched..];
    let first_line = body.lines().next().unwrap_or("");
    let last_line = body.lines().last().unwrap_or("");
    // the line the block goes after (none: the start of the note), whether a blank line comes before it, and the block
    let (after, blank_before, mut block) = match (deepest, missing.is_empty(), prepend) {
        // a heading that is there, the text right after its line
        (Some(i), true, true) => (Some(heads[i].line), false, String::new()),
        // a heading that is there: the end of its section
        (Some(i), true, false) => {
            let last = last_nonblank(&lines, heads[i].line + 1, section_end(&heads, i, lines.len())).unwrap_or(heads[i].line);
            let continues = last != heads[i].line && is_list_item(lines[last].body) && is_list_item(first_line);
            (Some(last), !continues, String::new())
        }
        // the missing headings go at the end of the section of the last one that is there, or of the note
        (found, _, _) => {
            let end = found.map_or(lines.len(), |i| section_end(&heads, i, lines.len()));
            let from = found.map_or(0, |i| heads[i].line + 1);
            let last = last_nonblank(&lines, from, end).or(found.map(|i| heads[i].line));
            let base = match found {
                Some(i) => heads[i].level + 1,
                None => heads.iter().map(|h| h.level).min().map_or(empty_level, |m| m.max(2)),
            };
            let mut block = String::new();
            for (k, part) in missing.iter().enumerate() {
                block.push_str(&"#".repeat((base + k).min(6)));
                block.push(' ');
                block.push_str(part);
                block.push_str(eol);
                block.push_str(eol);
            }
            (last, true, block)
        }
    };
    block.push_str(&body.replace('\n', eol));
    block.push_str(eol);
    let prev = after.map(|i| &lines[i]);
    let next = lines.get(after.map_or(0, |i| i + 1));
    let mut ins = String::new();
    if let Some(p) = prev {
        if p.end == p.start + p.body.len() {
            // the last line of the note has no line break
            ins.push_str(eol);
        }
        if blank_before {
            ins.push_str(eol);
        }
    }
    ins.push_str(&block);
    if let Some(n) = next {
        let tight = prepend && missing.is_empty() && is_list_item(last_line) && is_list_item(n.body);
        if !n.body.trim().is_empty() && !tight {
            ins.push_str(eol);
        }
    }
    let at = prev.map_or(0, |p| p.end);
    let mut out = String::with_capacity(old.len() + ins.len());
    out.push_str(&old[..at]);
    out.push_str(&ins);
    out.push_str(&old[at..]);
    Planned { text: out, at, added: ins.len() }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
