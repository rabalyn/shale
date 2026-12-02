//! Where the `mermaid` blocks of a note are (MERM-001, MERM-008): the one finder that the reading view and the editor's
//! preview share, so both hand the job the same text and share its cache. A block is a fenced block whose language word
//! is `mermaid` and that is closed (an unclosed one is still being typed: its lines stay code). It may stand in the body,
//! in a list item (the fence is indented) or in a quote or callout (every line carries the marks of the quote, `> `).
//! A table cell is one line and cannot hold a fence (EDIT-024), so there is no block in one.

use crate::quote_levels::split_marks;
use std::ops::Range;

/// A closed `mermaid` block of a text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// its lines, the fences included
    pub lines: Range<usize>,
    /// its code with the indentation of the fence and the quote marks taken off, every line ending with a newline
    pub code: String,
    /// the quote level of its lines: 0 in the body or a list item, 1 for `>`, 2 for `> >`
    pub level: usize,
}

/// The closed `mermaid` blocks of `text`, in order.
pub fn find(text: &str) -> Vec<Block> {
    if !text.contains("mermaid") {
        return Vec::new();
    }
    let lines: Vec<&str> = crate::markdown::lines_with_offsets(text).into_iter().map(|(_, l)| l).collect();
    let mut out: Vec<Block> = of_lines(&lines, 0, |_| 0);
    // the quotes: each run of lines with quote marks, outside the fenced blocks of the body, is read with its marks taken off
    let fenced = crate::markdown::fenced_code_lines(text);
    let mut run_start = None;
    for i in 0..=lines.len() {
        let quoted = i < lines.len() && !fenced.get(i).copied().unwrap_or(false) && split_marks(lines[i]).0 > 0;
        match (quoted, run_start) {
            (true, None) => run_start = Some(i),
            (false, Some(start)) => {
                run_start = None;
                let inner: Vec<&str> = lines[start..i].iter().map(|l| &l[split_marks(l).1..]).collect();
                out.extend(of_lines(&inner, start, |open| split_marks(lines[start + open]).0));
            }
            _ => {}
        }
    }
    out.sort_by_key(|b| b.lines.start);
    out
}

/// The closed `mermaid` blocks of `lines`, whose first line is line `first` of the text; `level` says the quote level of
/// the block that opens at a line.
fn of_lines(lines: &[&str], first: usize, level: impl Fn(usize) -> usize) -> Vec<Block> {
    crate::syntax::fences(lines)
        .into_iter()
        .filter(|f| f.closed && f.lang == "mermaid")
        .filter_map(|f| crate::code_box::code_of(lines, f.open).map(|code| Block { lines: first + f.open..first + f.end, code: format!("{code}\n"), level: level(f.open) }))
        .collect()
}

#[cfg(test)]
#[path = "blocks_tests.rs"]
mod tests;
