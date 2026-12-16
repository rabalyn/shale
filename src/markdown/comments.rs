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
/// block, in an inline code span, and anything in an Excalidraw drawing file, whose own `%%` lines belong to the drawing.
///
/// **An opener that no closer follows is text** (EDIT-154, #1461): a `%%` or `<!--` with no `%%` or `-->` behind it, on its line or below
/// it outside fenced code, opens nothing, and the scan goes on right behind it, so a comment that stands after it is found. (The
/// scan once stayed inside such an opener to the end of the note, and every `%%private%%` below it was printed.) One shape is
/// held back all the same, because the pairing may have shifted by a stray mark earlier: a lone `%%` that follows a `%%` comment closed on
/// the same line takes the text from that closer to its end into the comment (EDIT-154, `a %% b` / `%%secret%% tail`).
pub fn find(text: &str) -> Vec<Range<usize>> {
    scan(text, false).ranges
}

/// What a scan of a note found: the comments, and what in it is doubtful.
#[derive(Default)]
struct Scanned {
    ranges: Vec<Range<usize>>,
    doubts: Vec<Doubt>,
}

/// Something in a note that an export says in a warning (EDIT-154): its line (1-based, in the text that was scanned) and what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Doubt {
    line: usize,
    kind: DoubtKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DoubtKind {
    /// a closed HTML comment that holds another `<!--`: the comment ends at the first `-->`
    Nested,
    /// an opener (`%%` or `<!--`) that no closer follows: it is text
    Unclosed(&'static str),
    /// a lone `%%` after a `%%` comment on its line: the text between is held back as a comment
    Held,
    /// a lone `%%` alone on its line after a closer that stood alone on its line: the text between is left out of an export
    HeldBlock,
}

/// The scan behind [`find`] and [`strip`]. `export`: also the block form of the doubtful `%%` (see [`strip`]), which the editor does not show.
fn scan(text: &str, export: bool) -> Scanned {
    let mut out = Scanned::default();
    if OFF.get() || (!text.contains("%%") && !text.contains("<!--")) {
        return out;
    }
    let lines = super::lines_with_offsets(text);
    let front = super::front_matter_lines(text);
    if lines.iter().take(front).any(|(_, l)| l.trim_start().starts_with("excalidraw-plugin")) {
        return out;
    }
    let fenced = super::fenced_code_lines(text);
    let live = |li: usize| li >= front && !fenced.get(li).copied().unwrap_or(false);
    // where the last `%%` and the last `-->` start in the lines the scan reads: a closer is behind a place when one starts at or after it, so
    // the question is answered in constant time and a note of many openers without a closer is read once
    let mut last: [Option<usize>; 2] = [None, None];
    for (li, &(off, line)) in lines.iter().enumerate().filter(|(li, _)| live(*li)) {
        steps(line.len());
        for (k, closer) in ["%%", "-->"].into_iter().enumerate() {
            if let Some(p) = line.rfind(closer) {
                last[k] = Some(off + p);
            }
        }
    }
    let mut reader = Reader { text, export, out: &mut out, start: 0, start_line: 0, nested: false, last_close: None };
    // what closes the open comment: `%%`, or `-->` for an HTML comment (#740)
    let mut open: Option<&'static str> = None;
    for (li, &(off, line)) in lines.iter().enumerate().skip(front) {
        if !live(li) {
            continue;
        }
        let after = off + line.len();
        open = scan_line(line, open, |closer| last[usize::from(closer == "-->")].is_some_and(|l| l > after), |mark| reader.mark(li, off, line, mark));
    }
    out
}

/// The state [`scan`] keeps between the marks [`scan_line`] tells it.
struct Reader<'a> {
    text: &'a str,
    export: bool,
    out: &'a mut Scanned,
    /// where the open comment started, and its line
    start: usize,
    start_line: usize,
    /// the open comment was said to hold another `<!--`
    nested: bool,
    /// the end of the last `%%` comment closed so far, and whether its closer stood alone on its line
    last_close: Option<(usize, bool)>,
}

impl Reader<'_> {
    /// One mark of the line `li` that starts at byte `off`.
    fn mark(&mut self, li: usize, off: usize, line: &str, mark: Mark) {
        match mark {
            Mark::Open(at) => {
                self.start = off + at;
                self.start_line = li;
                self.nested = false;
            }
            Mark::Close(end) => {
                self.out.ranges.push(self.start..off + end);
                if self.text[self.start..].starts_with("%%") {
                    self.last_close = Some((off + end, line.trim() == "%%"));
                }
            }
            Mark::Inner => {
                if !std::mem::replace(&mut self.nested, true) {
                    self.out.doubts.push(Doubt { line: self.start_line + 1, kind: DoubtKind::Nested });
                }
            }
            Mark::Unclosed { at, opener, held } => self.unclosed(li, off, line, at, opener, held),
        }
    }

    /// An opener at `at` of the line that no closer follows. A lone `%%` that follows a `%%` comment closed on its line (`held`: where it ended in
    /// the line), or (an export only) stands alone on its line after a closer that stood alone on its line, takes the text since that closer
    /// into a comment: the pairing may have shifted by a stray mark.
    fn unclosed(&mut self, li: usize, off: usize, line: &str, at: usize, opener: &'static str, held: Option<usize>) {
        let to = off + at + opener.len();
        let alone_after = match self.last_close {
            Some((from, true)) if self.export && opener == "%%" && line.trim() == "%%" => Some(from),
            _ => None,
        };
        let kind = match (held, alone_after) {
            (Some(c), _) => {
                hold(&mut self.out.ranges, off + c, to);
                DoubtKind::Held
            }
            (None, Some(from)) => {
                hold(&mut self.out.ranges, from, to);
                DoubtKind::HeldBlock
            }
            (None, None) => DoubtKind::Unclosed(opener),
        };
        self.out.doubts.push(Doubt { line: li + 1, kind });
    }
}

/// Make `from..to` part of the comments: the comment that ends at `from` grows to `to`, what lay after `from` is in it now.
fn hold(ranges: &mut Vec<Range<usize>>, from: usize, to: usize) {
    while ranges.last().is_some_and(|r| r.start >= from) {
        ranges.pop();
    }
    match ranges.last_mut() {
        Some(r) if r.end >= from => r.end = to,
        _ => ranges.push(from..to),
    }
}

/// The 1-based line and the opener (`<!--` or `%%`) of the first comment of `text` that is never closed, by the rules of [`find`] (the front matter,
/// fenced code, code spans, Shale's own markers and Excalidraw files included): an opener that no closer follows is text (#1461), and so is a
/// lone `%%` that [`strip`] holds back as a comment (the doubtful shapes of the same line and of the block form). `None` when every comment is closed.
pub fn unclosed(text: &str) -> Option<(usize, &'static str)> {
    scan(text, true).doubts.iter().find_map(|d| match d.kind {
        DoubtKind::Unclosed(opener) => Some((d.line, opener)),
        DoubtKind::Held | DoubtKind::HeldBlock => Some((d.line, "%%")),
        DoubtKind::Nested => None,
    })
}

/// The 1-based line of the first closed HTML comment of `text` that holds another `<!--` (not one of Shale's own markers), or `None`. It ends at
/// the first `-->` as in CommonMark, so what it holds is left out of an export up to there, which may be more than the writer meant (#1461).
pub fn nested(text: &str) -> Option<usize> {
    scan(text, true).doubts.iter().find(|d| d.kind == DoubtKind::Nested).map(|d| d.line)
}

/// The sentences an export says of the comments of the note `name` (EDIT-154, #1461), one for each doubtful place, in the order of the lines, with the line
/// of the note's own text and **never the text of a comment or of the text held back**: a closed HTML comment that holds another `<!--`, an opener
/// that is never closed (printed as text), and text held back as a comment by the rules of the doubtful `%%`. `text` is the note as it is
/// stored, so the lines are those of the file.
pub fn notices(text: &str, name: &str) -> Vec<String> {
    let who = if name.is_empty() { "a note".to_string() } else { format!("“{name}”") };
    let mut doubts = scan(text, true).doubts;
    doubts.sort_by_key(|d| d.line);
    doubts
        .iter()
        .map(|d| {
            let n = d.line;
            match d.kind {
                DoubtKind::Nested => format!("{who}, line {n}: a comment that starts with “<!--” holds another “<!--”; everything up to the first “-->” is left out"),
                DoubtKind::Unclosed(opener) => format!("{who}, line {n}: “{opener}” is never closed, so it is printed as text"),
                DoubtKind::Held => format!("{who}, line {n}: a “%%” without a partner follows a “%%” comment closed on the same line; the text from the end of that comment to this “%%” is left out as a comment"),
                DoubtKind::HeldBlock => format!("{who}, line {n}: a “%%” alone on its line has no partner and the last “%%” before it was alone on its line too; the text between them is left out as a comment (the editor does not show it)"),
            }
        })
        .collect()
}

thread_local! {
    static OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The work of the scans of this thread, in steps (bytes searched and marks read), for the tests that count it.
    #[cfg(test)]
    pub(crate) static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn steps(n: usize) {
    STEPS.with(|s| s.set(s.get() + n));
}

#[cfg(not(test))]
fn steps(_: usize) {}

/// While it lives, [`find`] finds no comment: what a block of the editor's table is parsed under when the note is an Excalidraw drawing whose
/// front matter lies in an earlier block (`excalidraw-plugin`: its `%%` lines are its own, [`crate::block_cuts::State::comments_off`]), so
/// that the parse of the block alone is the part of the parse of the whole note (EDIT-281). A comment that is never closed does not need it: it
/// is text, and a block holds the closer of every comment it opens.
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

/// What [`scan_line`] finds in a line: where a comment opens, where one closes (the end of its closing mark), a `<!--` inside an open HTML
/// comment, or an opener that no closer follows; positions in bytes of the line.
pub(crate) enum Mark {
    Open(usize),
    Close(usize),
    /// the open HTML comment holds another `<!--` (once for each stretch of the line it is open in)
    Inner,
    /// an opener at `at` with no closer behind it: text. `held`: for a `%%`, where the last `%%` comment closed on this line ended
    Unclosed {
        at: usize,
        opener: &'static str,
        held: Option<usize>,
    },
}

/// The openers and their closers.
const MARKS: [(&str, &str); 2] = [("%%", "%%"), ("<!--", "-->")];

/// The place of the next occurrence of an opener in a line, found again only when the scan has passed the last one found, so a line of many openers
/// is searched once for each (not once for each opener it holds).
struct Next {
    opener: &'static str,
    found: Option<Option<usize>>,
}

impl Next {
    fn after(&mut self, line: &str, at: usize) -> Option<usize> {
        match self.found {
            Some(None) => return None,
            Some(Some(p)) if p >= at => return Some(p),
            _ => {}
        }
        let p = line[at..].find(self.opener).map(|p| at + p);
        steps(p.map_or(line.len() - at, |p| p + self.opener.len() - at));
        self.found = Some(p);
        p
    }
}

/// Whether `rest`, the text after a `<!--`, makes it a marker of Shale's own (`<!-- shale: … -->`, `<!-- shale-table … -->`,
/// `<!-- dataflow:begin … -->`): the program reads it, and it stays.
fn is_own(rest: &str) -> bool {
    let inner = rest.trim_start();
    inner.starts_with("shale") || inner.starts_with("dataflow:")
}

/// Whether `line[from..to]`, inside an open HTML comment, holds a `<!--` that is not a marker of Shale's own.
fn holds_opener(line: &str, from: usize, to: usize) -> bool {
    steps(to - from);
    line[from..to].match_indices("<!--").any(|(i, _)| !is_own(&line[from + i + 4..]))
}

/// One line of the scan of [`find`] (a line that is neither in the front matter nor in a fenced code block): `open` is what closes
/// the comment open at the start of the line (`%%` or `-->`), the result what closes the one open at its end; each opening and
/// closing is told to `found`. An opener opens a comment only when a closer follows it: on its line, or (`later` is asked, with the
/// closer, once for each opener that has none on its line) on a line below. An opener that none follows is text, and the scan goes on behind it
/// ([`Mark::Unclosed`]). The cut rule of the editor's blocks (`block_cuts`) reads its lines with this, so the two never disagree about a comment.
pub(crate) fn scan_line(line: &str, mut open: Option<&'static str>, mut later: impl FnMut(&'static str) -> bool, mut found: impl FnMut(Mark)) -> Option<&'static str> {
    let codes = code_spans(line);
    // where the last closer of each kind starts in this line
    let last = [line.rfind(MARKS[0].1), line.rfind(MARKS[1].1)];
    steps(line.len());
    let mut nexts = MARKS.map(|(opener, _)| Next { opener, found: None });
    let mut pct_closed = None;
    let mut at = 0;
    loop {
        steps(1);
        match open {
            // the text of a comment is not looked at for code
            Some(closer) => {
                let stop = line[at..].find(closer).map(|p| at + p);
                if closer == "-->" && holds_opener(line, at, stop.unwrap_or(line.len())) {
                    found(Mark::Inner);
                }
                let Some(stop) = stop else { break };
                let end = stop + closer.len();
                found(Mark::Close(end));
                if closer == "%%" {
                    pct_closed = Some(end);
                }
                open = None;
                at = end;
            }
            None => {
                let next = nexts.iter_mut().enumerate().filter_map(|(i, n)| n.after(line, at).map(|p| (p, i))).min_by_key(|m| m.0);
                let Some((pos, i)) = next else { break };
                let (opener, closer) = MARKS[i];
                // an HTML comment that is Shale's own marker is read by the program and stays
                let own = opener == "<!--" && is_own(&line[pos + 4..]);
                if super::in_sorted_ranges(pos, &codes) || own {
                    at = pos + 1;
                    continue;
                }
                at = pos + opener.len();
                if last[i].is_some_and(|l| l >= at) || later(closer) {
                    found(Mark::Open(pos));
                    open = Some(closer);
                } else {
                    found(Mark::Unclosed { at: pos, opener, held: if i == 0 { pct_closed } else { None } });
                }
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
/// syntax count lines). A comment alone on its lines leaves blank lines. The doubtful `%%` of [`find`] is held back here too, and one more
/// shape that only an export reads (the editor would have to read backwards over blocks to show it): a lone `%%` that stands alone on its
/// line, after a `%%` closer that stood alone on its line (`a %% b` / `%%` / `secret` / `%%`), takes the text between them into the comment.
/// [`notices`] says each of these in words.
pub fn strip(text: &str) -> Cow<'_, str> {
    let found = scan(text, true).ranges;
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
