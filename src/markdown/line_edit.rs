//! The lines a typed key changed (EDIT-194, rabalyn/shale#953, ADR-0035 step 2).
//!
//! Most of what Shale derives from a note's text (the index of links, tasks and tags, the links the editor
//! draws, the fold blocks) is made line by line. A key that types into a line of plain prose changes none of
//! it but the places after the line (their byte offsets, or their line numbers). [`Span::between`] finds the
//! whole lines two versions of a text differ in, [`Span::plain_for_index`] and [`Span::plain_for_blocks`] say
//! whether such a change can only have moved what lies after it, and [`Span::shift`] moves a range. Where a
//! change is not plain (a `[`, a `#`, a fence, a comment, the front matter, a line of a list or a heading)
//! the callers parse the text again, as before: the result is the same, only the work is not O(note).

use std::ops::Range;

/// The characters that start something the index of a note reads (a link, a tag, a task, a fence, a comment): a line without one
/// holds nothing of it.
const SPECIAL: &[u8] = b"[]#`~%<>";

/// The whole lines in which an old and a new text differ: both texts are equal before `start` (the start of
/// a line) and equal from the end of the region (the end of a line, before its `\n`, or the end of the text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub old_end: usize,
    pub new_end: usize,
}

/// How many leading bytes `a` and `b` have in common (compares in blocks, so a long equal part costs a memcmp).
fn common_prefix(a: &[u8], b: &[u8]) -> usize {
    const BLOCK: usize = 256;
    let n = a.len().min(b.len());
    let mut i = 0;
    while i + BLOCK <= n && a[i..i + BLOCK] == b[i..i + BLOCK] {
        i += BLOCK;
    }
    i + a[i..n].iter().zip(&b[i..n]).take_while(|(x, y)| x == y).count()
}

/// How many trailing bytes `a` and `b` have in common, at most `max`.
fn common_suffix(a: &[u8], b: &[u8], max: usize) -> usize {
    const BLOCK: usize = 256;
    let n = a.len().min(b.len()).min(max);
    let mut i = 0;
    while i + BLOCK <= n && a[a.len() - i - BLOCK..a.len() - i] == b[b.len() - i - BLOCK..b.len() - i] {
        i += BLOCK;
    }
    i + a[..a.len() - i].iter().rev().zip(b[..b.len() - i].iter().rev()).take(n - i).take_while(|(x, y)| x == y).count()
}

/// What the text box changed in a text the editor follows: the revisions before and after, the lines it changed and the old text of them
/// (the old text as a whole is not kept, EDIT-292).
#[derive(Clone, Debug)]
pub struct Edited {
    pub from: u64,
    pub to: u64,
    pub span: Span,
    pub old: String,
}

impl Span {
    /// The lines `old` and `new` differ in; `None` when they are equal.
    pub fn between(old: &str, new: &str) -> Option<Span> {
        let (o, n) = (old.as_bytes(), new.as_bytes());
        let p = common_prefix(o, n);
        if p == o.len() && p == n.len() {
            return None;
        }
        let start = n[..p].iter().rposition(|&c| c == b'\n').map_or(0, |i| i + 1);
        let s = common_suffix(o, n, o.len().min(n.len()) - p);
        let tail = n.len() - s;
        let new_end = n[tail..].iter().position(|&c| c == b'\n').map_or(n.len(), |i| tail + i);
        let old_end = o.len() - (n.len() - new_end);
        Some(Span { start, old_end, new_end })
    }

    /// The change of the length of the text.
    pub fn delta(&self) -> isize {
        self.new_end as isize - self.old_end as isize
    }

    /// The old and the new text of the region.
    pub fn regions<'a>(&self, old: &'a str, new: &'a str) -> (&'a str, &'a str) {
        (&old[self.start..self.old_end], &new[self.start..self.new_end])
    }

    /// Where a byte offset of the old text lies in the new one; `None` for one inside the changed lines.
    pub fn shift(&self, at: usize) -> Option<usize> {
        if at < self.start {
            Some(at)
        } else if at >= self.old_end {
            Some((at as isize + self.delta()) as usize)
        } else {
            None
        }
    }

    /// Move a range that lies before or after the changed lines (see [`Span::shift`]).
    pub fn shift_range(&self, r: &Range<usize>) -> Option<Range<usize>> {
        Some(self.shift(r.start)?..self.shift(r.end)?)
    }

    /// The change of the number of lines.
    pub fn lines_delta(&self, old: &str, new: &str) -> isize {
        let (o, n) = self.regions(old, new);
        count_lines(n) as isize - count_lines(o) as isize
    }

    /// Does a change in these lines leave the index of the note (its links, tasks and tags, EDIT-194) as it
    /// is, but for where they lie? That is so when neither text of the region has a character any of them
    /// starts with or that opens a fence or a comment, and the change is neither in the first line (it may
    /// make a front matter) nor in a front matter, nor does it touch a `---` where a front matter may start.
    pub fn plain_for_index(&self, old: &str, new: &str) -> bool {
        let (o, n) = self.regions(old, new);
        if self.start == 0 || o.bytes().chain(n.bytes()).any(|c| SPECIAL.contains(&c)) {
            return false;
        }
        if old.starts_with("---") {
            // an unclosed front matter may be closed by a `---` below
            return self.start >= front_end(old) && !o.bytes().chain(n.bytes()).any(|c| c == b'-');
        }
        true
    }

    /// Does the change only give the `modified:` property of a closed front matter another value (a save stamps it, VAULT-046)? That
    /// leaves the index as it is, but for where things lie, when the old and the new region are each one line that starts with that key
    /// (not indented, in any case), inside the front matter of both texts and not its first line, and neither has a character of
    /// [`SPECIAL`]. Adding or removing the line, a value over several lines, and a `modified:` line of the body are not that.
    pub fn plain_for_modified(&self, old: &str, new: &str) -> bool {
        let (o, n) = self.regions(old, new);
        let is_modified = |r: &str| !r.contains('\n') && r.split_once(':').is_some_and(|(k, _)| k.trim_end().eq_ignore_ascii_case("modified") && !k.starts_with(char::is_whitespace)) && !r.bytes().any(|c| SPECIAL.contains(&c));
        // the closing `---` line is not part of the region, so the region ends before the end of the front matter
        self.start > 0 && is_modified(o) && is_modified(n) && self.old_end < front_end(old) && self.new_end < front_end(new)
    }

    /// Does the change leave the headings of the note (EDIT-195) as they are, but for where they lie? That is
    /// [`Span::plain_for_index`] and no `$` in the lines (a `$$` makes a formula that holds no heading).
    pub fn plain_for_headings(&self, old: &str, new: &str) -> bool {
        let (o, n) = self.regions(old, new);
        self.plain_for_index(old, new) && !o.contains('$') && !n.contains('$')
    }

    /// Does the change leave the fold blocks and the callouts of the note (EDIT-194) as they are? That is so
    /// when it is in one line before and after, a line of prose that stays one: not blank, with the same
    /// indentation, no mark of a heading, a list, a quote, a table, a code fence or a signature at its start
    /// (nor a back tick or tilde anywhere), not the header of a block (`headers`: the header lines of the
    /// blocks), not in the front matter or in its first line.
    pub fn plain_for_blocks(&self, old: &str, new: &str, headers: impl Fn(usize) -> bool) -> bool {
        let (o, n) = self.regions(old, new);
        if old.starts_with("---") && self.start < front_end(old) {
            return false;
        }
        self.plain_regions(o, new, n, headers)
    }

    /// [`Span::plain_for_blocks`] for a caller that has the old text of the changed lines only (`o`) and the new text whole: the lines before
    /// the change are the same in both, so the front matter and the line number are read from the new text (EDIT-292).
    pub fn plain_for_blocks_by(&self, o: &str, new: &str, headers: impl Fn(usize) -> bool) -> bool {
        if new.starts_with("---") && self.start < front_end(new) {
            return false;
        }
        self.plain_regions(o, new, &new[self.start..self.new_end], headers)
    }

    fn plain_regions(&self, o: &str, new: &str, n: &str, headers: impl Fn(usize) -> bool) -> bool {
        if self.start == 0 || o.contains('\n') || n.contains('\n') || o.trim().is_empty() || n.trim().is_empty() {
            return false;
        }
        let lead = |l: &str| l.len() - l.trim_start().len();
        if o[..lead(o)] != n[..lead(n)] {
            return false;
        }
        let marked = |l: &str| l.trim_start().starts_with(|c: char| c.is_ascii_digit() || "#>-*+|`~[<=%!:".contains(c)) || l.contains(['`', '~']);
        if marked(o) || marked(n) {
            return false;
        }
        // (the line is counted from the top: the index of the lines of the whole text is not made for it, EDIT-285)
        !headers(crate::markdown::line_index::count_newlines(&new.as_bytes()[..self.start]))
    }
}

/// How many lines `text` has: one more than its `\n`.
fn count_lines(text: &str) -> usize {
    text.bytes().filter(|&c| c == b'\n').count() + 1
}

/// The byte offset where the front matter of `text` ends (0 when there is none).
fn front_end(text: &str) -> usize {
    let n = crate::markdown::front_matter_lines(text);
    let mut at = 0;
    for _ in 0..n {
        at = text[at..].find('\n').map_or(text.len(), |p| at + p + 1);
    }
    at
}
