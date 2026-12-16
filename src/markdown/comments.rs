//! Obsidian comments (EDIT-154): `%%inline%%` and `%%` … `%%` over several lines, and HTML comments
//! `<!-- … -->` (#740, EDIT-172) the same way. Pure text, no UI.
//!
//! A comment is text the writer keeps for themselves: the reading view hides it (EDIT-155), the
//! editor dims it (EDIT-156) and no export has it (PDF-043, TEX-067, SITE-085, DOCX-020, BOOK-023).

use std::borrow::Cow;
use std::ops::Range;

/// The byte ranges of the comments of `text`, delimiters included, in order. A comment runs from a
/// `%%` to the next `%%`, over lines too; an HTML comment `<!-- … -->` is one as well (#740, EDIT-172), unless
/// it is a marker of Shale's own (`<!-- shale… -->`, `<!-- dataflow:… -->`). Not comments: a `%%` in the front matter, in a fenced code
/// block, in an inline code span, a `%%` that is never closed (it stays text, as in Obsidian), and
/// anything in an Excalidraw drawing file, whose own `%%` lines belong to the drawing.
pub fn find(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    if OFF.get() || (!text.contains("%%") && !text.contains("<!--")) {
        return out;
    }
    let lines = super::lines_with_offsets(text);
    let front = super::front_matter_lines(text);
    if lines.iter().take(front).any(|(_, l)| l.trim_start().starts_with("excalidraw-plugin")) {
        return out;
    }
    let fenced = super::fenced_code_lines(text);
    // what closes the open comment: `%%`, or `-->` for an HTML comment (#740); and where it started
    let mut open: Option<&'static str> = None;
    let mut start = 0;
    for (li, &(off, line)) in lines.iter().enumerate().skip(front) {
        if fenced.get(li).copied().unwrap_or(false) {
            continue;
        }
        open = scan_line(line, open, |mark| match mark {
            Mark::Open(at) => start = off + at,
            Mark::Close(end) => out.push(start..off + end),
        });
    }
    out
}

/// The first comment of `text` that never closes: its 1-based line and its opener (`"%%"` or `"<!--"`), by the rules of [`find`] (front matter, fenced code, code spans, Shale's own
/// markers and Excalidraw files are no comments). [`find`] leaves such an opener as text, so an export that must not send a comment asks this first and refuses the note: whether the
/// rest of the note was meant to be private is not for Shale to guess (#1460). The scan is the one of [`find`] and changes with it: #1461 replaces it, the name, the shape and the
/// meaning of this function stay.
pub fn unclosed(text: &str) -> Option<(usize, &'static str)> {
    if OFF.get() || (!text.contains("%%") && !text.contains("<!--")) {
        return None;
    }
    let lines = super::lines_with_offsets(text);
    let front = super::front_matter_lines(text);
    if lines.iter().take(front).any(|(_, l)| l.trim_start().starts_with("excalidraw-plugin")) {
        return None;
    }
    let fenced = super::fenced_code_lines(text);
    let mut open: Option<&'static str> = None;
    let mut at_line = 0;
    for (li, &(_, line)) in lines.iter().enumerate().skip(front) {
        if fenced.get(li).copied().unwrap_or(false) {
            continue;
        }
        open = scan_line(line, open, |mark| {
            if let Mark::Open(_) = mark {
                at_line = li + 1;
            }
        });
    }
    open.map(|closer| (at_line, if closer == "%%" { "%%" } else { "<!--" }))
}

thread_local! {
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// While it lives, [`find`] finds no comment: what a block of the editor's table is parsed under when the scan of the comments of its note
/// stopped before it (an opener that is never closed: the rest of the note has no comment, [`crate::block_cuts::State::comments_off`]), so
/// that the parse of the block alone is the part of the parse of the whole note (EDIT-281).
pub struct Off(bool);

impl Off {
    pub fn set(on: bool) -> Off {
        Off(OFF.replace(on))
    }
}

impl Drop for Off {
    fn drop(&mut self) {
        OFF.set(self.0);
    }
}

/// What [`scan_line`] finds in a line: where a comment opens, or where one closes (the end of its closing mark), in bytes of the line.
pub(crate) enum Mark {
    Open(usize),
    Close(usize),
}

/// One line of the scan of [`find`] (a line that is neither in the front matter nor in a fenced code block): `open` is what closes
/// the comment open at the start of the line (`%%` or `-->`), the result what closes the one open at its end; each opening and
/// closing is told to `found`. The cut rule of the editor's blocks (`block_cuts`) reads its lines with this, so the two never
/// disagree about a comment.
pub(crate) fn scan_line(line: &str, mut open: Option<&'static str>, mut found: impl FnMut(Mark)) -> Option<&'static str> {
    let codes = code_spans(line);
    let mut at = 0;
    loop {
        match open {
            // the text of a comment is not looked at for code
            Some(closer) => {
                let Some(p) = line[at..].find(closer) else { break };
                let end = at + p + closer.len();
                found(Mark::Close(end));
                open = None;
                at = end;
            }
            None => {
                let next = [("%%", "%%"), ("<!--", "-->")].into_iter().filter_map(|(o, c)| line[at..].find(o).map(|p| (at + p, o, c))).min_by_key(|m| m.0);
                let Some((pos, opener, closer)) = next else { break };
                // an HTML comment that is Shale's own marker (`<!-- shale: … -->`, `<!-- shale-table … -->`,
                // `<!-- dataflow:begin … -->`) is read by the program and stays
                let own = opener == "<!--" && {
                    let inner = line[pos + 4..].trim_start();
                    inner.starts_with("shale") || inner.starts_with("dataflow:")
                };
                if super::in_ranges(pos, &codes) || own {
                    at = pos + 1;
                    continue;
                }
                found(Mark::Open(pos));
                open = Some(closer);
                at = pos + opener.len();
            }
        }
    }
    open
}

/// Whether `pos` is inside one of the sorted `comments`.
pub fn contains(comments: &[Range<usize>], pos: usize) -> bool {
    let i = comments.partition_point(|r| r.end <= pos);
    comments.get(i).is_some_and(|r| r.start <= pos)
}

/// `text` without its comments, for an export (EDIT-154): the text of a comment is gone, its line
/// breaks stay, so every line after it keeps its number (error messages and the labels of the thesis
/// syntax count lines). A comment alone on its lines leaves blank lines.
pub fn strip(text: &str) -> Cow<'_, str> {
    let found = find(text);
    if found.is_empty() {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in &found {
        out.push_str(&text[at..r.start]);
        out.extend(text[r.clone()].chars().filter(|c| matches!(c, '\n' | '\r')));
        at = r.end;
    }
    out.push_str(&text[at..]);
    out.into()
}

/// `text` with the text of its comments written as spaces, for the reading view (EDIT-155): every
/// byte offset and every line stays where it is (a task box is toggled, a link followed and a fold
/// kept by offsets into the real text), only the characters are gone.
pub fn mask(text: &str) -> Cow<'_, str> {
    let found = find(text);
    if found.is_empty() {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in &found {
        out.push_str(&text[at..r.start]);
        out.extend(text[r.clone()].bytes().map(|b| if matches!(b, b'\n' | b'\r') { b as char } else { ' ' }));
        at = r.end;
    }
    out.push_str(&text[at..]);
    out.into()
}

/// The code spans of one line (CommonMark): a run of backticks, the text up to the next run of the
/// same length, and that run. A run without its end is letters.
fn code_spans(line: &str) -> Vec<Range<usize>> {
    let b = line.as_bytes();
    let run_at = |i: usize| b[i..].iter().take_while(|&&c| c == b'`').count();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'`' {
            i += 1;
            continue;
        }
        let n = run_at(i);
        let mut j = i + n;
        let mut end = None;
        while j < b.len() {
            if b[j] == b'`' {
                let m = run_at(j);
                if m == n {
                    end = Some(j + m);
                    break;
                }
                j += m;
            } else {
                j += 1;
            }
        }
        match end {
            Some(e) => {
                out.push(i..e);
                i = e;
            }
            None => i += n,
        }
    }
    out
}
