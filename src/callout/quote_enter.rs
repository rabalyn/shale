//! Enter on a line of a quote or callout (EDIT-500, EDIT-501): the next line starts with the same marks, a list goes on as
//! outside a quote, and Enter on a line with only marks takes one level off. Vim's `o` and `O` use it too. Pure text in,
//! text out; asked only when a key was pressed.

use super::attendees::{self, line_break};
use super::model::{fenced_lines, levels, marks_len};
use super::parse_head;
use crate::{lists, markdown};

/// The quote line that holds the cursor.
struct Line<'a> {
    lines: Vec<(usize, &'a str)>,
    /// its number, from 0
    n: usize,
    from: usize,
    /// without its line end
    text: &'a str,
    depth: usize,
    /// the bytes of its quote marks
    marks: usize,
    /// inside a code fence that is itself inside the quote
    code: bool,
}

/// The line at byte `cursor`, when it is a quote line that is not in the front matter or in a code fence of the note.
fn line_at(text: &str, cursor: usize) -> Option<Line<'_>> {
    let lines = markdown::lines_with_offsets(text);
    let n = lines.iter().rposition(|(from, _)| *from <= cursor)?;
    let (from, line) = lines[n];
    let depth = levels(line).0;
    if depth == 0 || n < markdown::front_matter_lines(text) || markdown::fenced_code_lines(text).get(n) == Some(&true) {
        return None;
    }
    let code = fenced_lines(text, &lines).get(n) == Some(&true);
    Some(Line { marks: marks_len(line, depth), lines, n, from, text: line, depth, code })
}

/// Whether the line is the head line of a callout and starts its quote.
fn starts_callout(q: &Line<'_>) -> bool {
    let starts = q.n == 0 || levels(q.lines[q.n - 1].1).0 < q.depth;
    !q.code && starts && parse_head(q.text[q.marks..].trim_start()).is_some()
}

/// A new line above the line with one quote level less, so that a head below it stays the start of its quote: the new text and
/// the marks of the new line.
fn open_above<'a>(text: &str, q: &Line<'a>) -> (String, &'a str) {
    let marks = &q.text[..marks_len(q.text, q.depth - 1)];
    (format!("{}{marks}{}{}", &text[..q.from], line_break(text), &text[q.from..]), marks)
}

/// Enter with the cursor `cursor` (a byte) on a quote line: the new text and the cursor in it, or none when Enter is the plain
/// break (no quote line, the cursor inside or before the marks).
pub fn enter(text: &str, cursor: usize) -> Option<(String, usize)> {
    let q = line_at(text, cursor)?;
    let col = (cursor - q.from).min(q.text.len());
    if col < q.marks {
        return None;
    }
    let cursor = q.from + col;
    let content = &q.text[q.marks..];
    if starts_callout(&q) && content[..col - q.marks].trim().is_empty() {
        // the plain break would put a quote line above the head; the cursor moves with its line
        let (new, _) = open_above(text, &q);
        let moved = new.len() - text.len();
        return Some((new, cursor + moved));
    }
    if !q.code {
        if content.trim().is_empty() {
            // one level less; at the first level the quote has ended
            let outer = &q.text[..marks_len(q.text, q.depth - 1)];
            return Some((format!("{}{outer}{}", &text[..q.from], &text[q.from + q.text.len()..]), q.from + outer.len()));
        }
        if let Some(prefix) = lists::list_prefix(content) {
            // an empty tick line in the middle of an attendee list stays the plain break (EDIT-474)
            if content[prefix.len.min(content.len())..].trim().is_empty() && attendees::on_tick_line(text, cursor) {
                return None;
            }
            if let Some(made) = list_item(text, &q, col) {
                return Some(made);
            }
        }
    }
    let insert = format!("{}{}", line_break(text), &q.text[..q.marks]);
    let rest = &text[cursor..];
    let rest = if q.code { rest } else { rest.trim_start_matches(' ') };
    Some((format!("{}{insert}{rest}", &text[..cursor]), cursor + insert.len()))
}

/// The list item at byte `col` of the line, continued as outside a quote: the lines of its quote level around it, without their
/// marks, go through `lists::continue_list` (which numbers the following items), and get their marks back.
fn list_item(text: &str, q: &Line<'_>, col: usize) -> Option<(String, usize)> {
    let same = |k: usize| levels(q.lines[k].1).0 == q.depth;
    let (mut first, mut last) = (q.n, q.n);
    while first > 0 && same(first - 1) {
        first -= 1;
    }
    while last + 1 < q.lines.len() && same(last + 1) {
        last += 1;
    }
    let block = &q.lines[first..=last];
    let marks: Vec<&str> = block.iter().map(|(_, l)| &l[..marks_len(l, q.depth)]).collect();
    let bare: Vec<&str> = block.iter().map(|(_, l)| &l[marks_len(l, q.depth)..]).collect();
    let k = q.n - first;
    let cursor = bare[..k].iter().map(|l| l.len() + 1).sum::<usize>() + col - q.marks;
    let (made, at) = lists::continue_list(&bare.join("\n"), cursor)?;
    let line = made[..at].matches('\n').count();
    let column = at - made[..at].rfind('\n').map_or(0, |p| p + 1);
    let new: Vec<&str> = made.split('\n').collect();
    // one line more for a new item, none for an empty one that goes
    let added = new.len().saturating_sub(bare.len());
    let mut out = text[..q.lines[first].0].to_string();
    let mut cursor = out.len();
    for (i, l) in new.iter().enumerate() {
        if i > 0 {
            out.push_str(line_break(text));
        }
        // the new line takes the marks of the line it was split from
        out.push_str(marks[if i <= k { i } else { i - added }]);
        if i == line {
            cursor = out.len() + column;
        }
        out.push_str(l);
    }
    out.push_str(&text[q.lines[last].0 + q.lines[last].1.len()..]);
    Some((out, cursor))
}

/// Vim's `O` on a quote line that holds byte `cursor`: a new line with the same marks above it, and the cursor behind the
/// marks. Above the head line of a callout the marks have one level less, so the head stays the start of its quote.
pub fn above(text: &str, cursor: usize) -> Option<(String, usize)> {
    let q = line_at(text, cursor)?;
    if starts_callout(&q) {
        let (new, marks) = open_above(text, &q);
        return Some((new, q.from + marks.len()));
    }
    let marks = &q.text[..q.marks];
    let new = format!("{}{marks}{}{}", &text[..q.from], line_break(text), &text[q.from..]);
    Some((new, q.from + marks.len()))
}
