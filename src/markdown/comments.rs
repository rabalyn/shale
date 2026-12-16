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
    scan(text, Of::Note).ranges
}

/// The comments of a **chat message** (CHAT-570, #1480): its byte ranges, or the 1-based line and the opener (`%%` or `<!--`) of the first place
/// that is in doubt, of any kind (an opener that no closer follows, a lone `%%` held back, a closed HTML comment that holds another `<!--`), in the
/// order of the lines (a `%%` comment that holds a `<!--` that nothing closes inside it, `%% a <!-- b %% SECRET -->`, is one too, #1485: a lone `-->` in prose is none). A message is no note, so it is read as the text it is: no front matter (a message that starts with `---` is scanned from its first
/// line), no Excalidraw exception, and no HTML comment is a marker of the program (`<!-- shale-list -->` is a comment like any other). Code is as in
/// [`find`]. The block form of the doubtful `%%` is read as an export reads it ([`strip`]). A caller that cannot tell what is private sends nothing.
pub fn in_message(text: &str) -> Result<Vec<Range<usize>>, (usize, &'static str)> {
    let scanned = scan(text, Of::Message);
    match first_doubt(text, &scanned) {
        None => Ok(scanned.ranges),
        Some(d) => Err(d),
    }
}

/// The 1-based line and the opener of the first place of `text` that is in doubt: what the scan says, or a comment that holds a `<!--` that nothing closes inside it
/// ([`opener_left`], #1485). The smaller line wins; on a tie the scan's doubt.
fn first_doubt(text: &str, scanned: &Scanned) -> Option<(usize, &'static str)> {
    let said = scanned.doubts.iter().min_by_key(|d| d.line).map(|d| (d.line, d.kind.sign()));
    let left = scanned.ranges.iter().find_map(|r| opener_left(&text[r.clone()]).map(|at| (text[..r.start + at].matches('\n').count() + 1, "<!--")));
    match (said, left) {
        (Some(d), Some(l)) => Some(if l.0 < d.0 { l } else { d }),
        (said, left) => said.or(left),
    }
}

/// How many comments the bytes of a **note file** hold, and the 1-based line and the opener (`%%` or `<!--`) of the first place that is in doubt, for the
/// warning before a note goes out as a file (CHAT-525, MAIL-127, #1482). The scan is the one of an export ([`notices`]): a note has front matter, a
/// marker of the program is no comment, an Excalidraw file has none. It is **never switched off** by [`Off`] (that is for the editor's parse of a block):
/// a count that missed a comment would say less than the file holds. Never the text of a comment.
pub fn count(text: &str) -> (usize, Option<(usize, &'static str)>) {
    let (ranges, doubt) = found(text);
    (ranges.len(), doubt)
}

/// The scan behind [`count`]: the byte ranges of the comments of a **note file** (delimiters included, in order) and the first place in doubt, by the same rules as `count`.
/// `count` is derived from it, so a caller that shows the comments (the question before a note from disk is attached, MAIL-253, #1491) and the count cannot disagree.
pub fn found(text: &str) -> (Vec<Range<usize>>, Option<(usize, &'static str)>) {
    let _on = Off::set(false);
    let scanned = scan(text, Of::Export);
    let doubt = first_doubt(text, &scanned);
    (scanned.ranges, doubt)
}

/// The byte offset, within `comment` (one comment as [`find`] gives it, delimiters included), of the first `<!--` inside it (its own marks aside) that has no `-->` behind it
/// inside the same comment. An HTML comment ends at its first `-->`, so every `<!--` inside one is such a one, and `%% a <!-- b %% PRIVATE -->` would leave ` PRIVATE -->` as text
/// of what the person meant as private. A `<!--` that is closed inside a `%%` comment (`%% a <!-- x --> b %%`) is fine. A marker of the program is no exception.
/// The one place that says it, for the sinks (`sinks::stripped`, #1460) and the chat (`in_message`, #1485).
pub fn opener_left(comment: &str) -> Option<usize> {
    let (inner, start) = match comment.strip_prefix("%%").and_then(|i| i.strip_suffix("%%")) {
        Some(i) => (i, 2),
        None => (comment.strip_prefix("<!--").and_then(|i| i.strip_suffix("-->")).unwrap_or(""), 4),
    };
    inner.match_indices("<!--").find(|(i, _)| !inner[i + 4..].contains("-->")).map(|(i, _)| start + i)
}

/// What a scan reads: a note as the editor shows it, a note as an export reads it, or a chat message.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Of {
    Note,
    Export,
    Message,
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

impl DoubtKind {
    /// The mark the doubt is about.
    fn sign(self) -> &'static str {
        match self {
            DoubtKind::Nested => "<!--",
            DoubtKind::Unclosed(opener) => opener,
            DoubtKind::Held | DoubtKind::HeldBlock => "%%",
        }
    }
}

/// The scan behind [`find`], [`strip`] and [`in_message`]. `of`: an export (and a message) also reads the block form of the doubtful `%%` (see [`strip`]),
/// which the editor does not show; a message has no front matter, no Excalidraw exception and no marker of the program.
fn scan(text: &str, of: Of) -> Scanned {
    let mut out = Scanned::default();
    if (of != Of::Message && OFF.get()) || (!text.contains("%%") && !text.contains("<!--")) {
        return out;
    }
    let lines = super::lines_with_offsets(text);
    let front = if of == Of::Message { 0 } else { super::front_matter_lines(text) };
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
    let mut reader = Reader { text, of, out: &mut out, start: 0, start_line: 0, nested: false, last_close: None };
    // what closes the open comment: `%%`, or `-->` for an HTML comment (#740)
    let mut open: Option<&'static str> = None;
    for (li, &(off, line)) in lines.iter().enumerate().skip(front) {
        if !live(li) {
            continue;
        }
        let after = off + line.len();
        open = scan_line(line, open, of != Of::Message, |closer| last[usize::from(closer == "-->")].is_some_and(|l| l > after), |mark| reader.mark(li, off, line, mark));
    }
    out
}

/// The state [`scan`] keeps between the marks [`scan_line`] tells it.
struct Reader<'a> {
    text: &'a str,
    of: Of,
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
            Some((from, true)) if self.of != Of::Note && opener == "%%" && line.trim() == "%%" => Some(from),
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
    scan(text, Of::Export).doubts.iter().find_map(|d| match d.kind {
        DoubtKind::Unclosed(opener) => Some((d.line, opener)),
        DoubtKind::Held | DoubtKind::HeldBlock => Some((d.line, "%%")),
        DoubtKind::Nested => None,
    })
}

/// The sentences an export says of the comments of the note `name` (EDIT-154, #1461), one for each doubtful place, in the order of the lines, with the line
/// of the note's own text and **never the text of a comment or of the text held back**: a closed HTML comment that holds another `<!--`, an opener
/// that is never closed (printed as text), and text held back as a comment by the rules of the doubtful `%%`. `text` is the note as it is
/// stored, so the lines are those of the file.
pub fn notices(text: &str, name: &str) -> Vec<String> {
    let who = if name.is_empty() { "a note".to_string() } else { format!("“{name}”") };
    let mut doubts = scan(text, Of::Export).doubts;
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

/// The place of the next occurrence of a word in a line, found again only when the scan has passed the last one found, so a line of many
/// openers is searched once for each (not once for each opener it holds).
struct Next {
    word: &'static str,
    found: Option<Option<usize>>,
}

impl Next {
    fn new(word: &'static str) -> Next {
        Next { word, found: None }
    }

    fn after(&mut self, line: &str, at: usize) -> Option<usize> {
        match self.found {
            Some(None) => return None,
            Some(Some(p)) if p >= at => return Some(p),
            _ => {}
        }
        let p = line[at..].find(self.word).map(|p| at + p);
        steps(p.map_or(line.len() - at, |p| p + self.word.len() - at));
        self.found = Some(p);
        p
    }
}

/// The runs of backticks of a line and, for each, the next run of the same length (its partner, CommonMark: a code span is a run, the text up
/// to the next run of the same length, and that run; a run with no partner is text), worked out in one pass.
struct Ticks {
    /// start and length of each run
    runs: Vec<(usize, usize)>,
    partner: Vec<Option<usize>>,
}

impl Ticks {
    fn of(line: &str) -> Ticks {
        let b = line.as_bytes();
        let mut runs = Vec::new();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'`' {
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                runs.push((i, n));
                i += n;
            } else {
                i += 1;
            }
        }
        steps(b.len());
        let mut later: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        let mut partner = vec![None; runs.len()];
        for (k, &(_, n)) in runs.iter().enumerate().rev() {
            partner[k] = later.insert(n, k);
        }
        Ticks { runs, partner }
    }

    /// Where the scan goes on after the run that starts at `pos`: behind its partner (the whole code span is skipped: a mark in it means
    /// nothing), or behind the run itself when it has none.
    fn skip(&self, pos: usize) -> usize {
        let k = self.runs.partition_point(|r| r.0 < pos);
        let (start, n) = self.runs[self.partner[k].unwrap_or(k)];
        start + n
    }
}

/// Whether `inner`, the text of an HTML comment (what stands between its `<!--` and its `-->` on the same line), is a marker of the program that stays what it is: no
/// comment, in the reading view, the editor and every export. **The list is what the code really handles** (#1461), the exact forms, with the closer; everything
/// else that starts with the same word is a person's comment (`<!-- shale is too slow here -->`, `<!-- shale-table Tom is slow -->`, `<!-- shale-list of todos -->`,
/// `<!-- shale: bibliography, see Tom -->`).
/// - `shale: bibliography`, `shale: list-of-figures`, `list-of-tables`, `list-of-abbreviations`, `list-of-glossary` (`thesis::view::Marker::of`,
///   `pdf::blocks::Marker::of_line`: the two words, then nothing).
/// - `shale-table` with no word or only words `edit=…`, `cols=…`, `rows=…` (`table::parse_meta`; a damaged value is one, the parser ignores it).
/// - `shale-list`, alone or with `lower-alpha`, `upper-alpha`, `lower-roman` or `upper-roman` (`docx_export::list_markers_kept` writes it, the filter of the
///   Word export reads it).
/// - `dataflow:begin <flow>` and `dataflow:end <flow>` (`dataflow.rs`, the generated blocks of the developer docs).
///
/// The markers of the person's versions and the check line are a family of their own (`own::output::is_marker_line`, asked of the line when the `<!--` is the first
/// thing on it): the readers that protect the person's text decide, not this list. The tests hold the list and the parsers together (`edit_172_*`).
pub(crate) fn is_marker(inner: &str) -> bool {
    let t = inner.trim();
    if t.len() > MARKER_MAX || !(t.starts_with("shale") || t.starts_with("dataflow:")) {
        return false;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    match words.as_slice() {
        ["shale:", w] => ["bibliography", "list-of-figures", "list-of-tables", "list-of-abbreviations", "list-of-glossary"].contains(w),
        ["shale-list"] => true,
        ["shale-list", style] => ["lower-alpha", "upper-alpha", "lower-roman", "upper-roman"].contains(style),
        ["dataflow:begin" | "dataflow:end", _] => true,
        ["shale-table", rest @ ..] => rest.iter().all(|w| w.split_once('=').is_some_and(|(k, _)| ["edit", "cols", "rows"].contains(&k))),
        _ => false,
    }
}

/// The longest text of a marker that is read word by word (a longer one is a comment): a limit so that a line of many markers is read in linear time.
const MARKER_MAX: usize = 4096;

/// Whether `line[from..to]`, inside an open HTML comment, holds a `<!--` that is not a marker of the program (`program`: there are markers of the program, a
/// chat message has none); `closed`: the comment's `-->` is at `to` (a `<!--` in the middle of a line is never one of the person's versions or a check line).
fn holds_opener(line: &str, from: usize, to: usize, closed: bool, program: bool) -> bool {
    steps(to - from);
    line[from..to].match_indices("<!--").any(|(i, _)| !(program && closed && is_marker(&line[from + i + 4..to])))
}

/// One line of the scan of [`find`] (a line that is neither in the front matter nor in a fenced code block): `open` is what closes
/// the comment open at the start of the line (`%%` or `-->`), the result what closes the one open at its end; each opening and
/// closing is told to `found`. An opener opens a comment only when a closer follows it: on its line, or (`later` is asked, with the
/// closer, once for each opener that has none on its line) on a line below. An opener that none follows is text, and the scan goes on behind it
/// ([`Mark::Unclosed`]). **The line is read from left to right and what opens first wins**: in a comment a backtick means nothing, in a code span
/// (a run of backticks, the next run of the same length) a comment mark means nothing, and a run with no partner is text. The cut rule of the
/// editor's blocks (`block_cuts`) reads its lines with this, so the two never disagree about a comment. `program`: an HTML comment that is a marker of the program
/// is no comment (the notes); a chat message has no marker, every `<!--` in it opens a comment (CHAT-570).
pub(crate) fn scan_line(line: &str, mut open: Option<&'static str>, program: bool, mut later: impl FnMut(&'static str) -> bool, mut found: impl FnMut(Mark)) -> Option<&'static str> {
    // where the last closer of each kind starts in this line
    let last = [line.rfind(MARKS[0].1), line.rfind(MARKS[1].1)];
    steps(line.len());
    let ticks = Ticks::of(line);
    let mut nexts = [Next::new(MARKS[0].0), Next::new(MARKS[1].0), Next::new("`")];
    let mut arrow = Next::new("-->");
    let mut own_line: Option<bool> = None;
    let mut pct_closed = None;
    let mut at = 0;
    loop {
        steps(1);
        match open {
            // the text of a comment is not looked at for code
            Some(closer) => {
                let stop = line[at..].find(closer).map(|p| at + p);
                if closer == "-->" && holds_opener(line, at, stop.unwrap_or(line.len()), stop.is_some(), program) {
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
                if i == 2 {
                    at = ticks.skip(pos);
                    continue;
                }
                let (opener, closer) = MARKS[i];
                // an HTML comment that is a marker of the program is read by it and stays: one of the family of the person's versions and the check line when
                // its `<!--` is the first thing on the line and the readers of `own` take the line for one (asked once for a line), else one of the exact forms
                let own = program && opener == "<!--" && {
                    let stop = last[1].filter(|l| *l >= pos + 4).and_then(|_| arrow.after(line, pos + 4));
                    let by_own = line[..pos].trim().is_empty() && *own_line.get_or_insert_with(|| crate::own::output::is_marker_line(line));
                    by_own || stop.is_some_and(|end| is_marker(&line[pos + 4..end]))
                };
                if own {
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
    let found = scan(text, Of::Export).ranges;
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
