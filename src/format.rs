//! The text transforms of the formatting toolbar (EDIT-027): what a button does to the note's text
//! and selection. Pure functions on a string and a byte selection, no UI.

use crate::callout::attendees::line_break;
use crate::colour_tags::{self, Kind, Run};
use std::ops::Range;

/// A toolbar command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Bold,
    Italic,
    Strike,
    Highlight,
    Code,
    /// 1 to 6; 0 is normal text
    Heading(u8),
    Bullet,
    Numbered,
    Task,
    Quote,
    CodeBlock,
    Rule,
    /// the page-break marker line (EDIT-066)
    PageBreak,
    /// wrap the paragraphs under the selection in the alignment wrapper, or take it off (EDIT-111)
    Align(crate::markdown::Align),
    WikiLink,
    WebLink,
    /// starts the `[!` file picker
    Embed,
    Table,
    /// a carousel callout with an embed to fill: `> [!carousel]` and `> ![[]]` (EDIT-169)
    Carousel,
    /// an attendee list with one empty tick box to fill: `> [!attendees]` and `> - [ ] ` (EDIT-467)
    Attendees,
    /// a callout of a built-in type as a block of its own; a selection becomes its body (EDIT-200)
    Callout(crate::callout::Kind),
    /// a highlight colour; `None` takes the highlight off
    HighlightColour(Option<[u8; 3]>),
    /// a font colour; `None` takes it off
    FontColour(Option<[u8; 3]>),
    Clear,
}

/// The new text and the new selection (bytes).
pub type Out = (String, Range<usize>);

/// Do `cmd` to `text` with the selection `sel` (bytes; a cursor is an empty range). `None`: nothing to do. A line break that is
/// written has the note's line ending, and the lines that are not touched stay byte for byte (EDIT-503).
pub fn apply(cmd: Cmd, text: &str, sel: Range<usize>) -> Option<Out> {
    let sel = clamp(text, sel);
    match cmd {
        Cmd::Bold => leave_span(text, &sel, "**").or_else(|| inline(text, sel, &Style::Wrap { open: "**", close: "**" })),
        Cmd::Italic => leave_span(text, &sel, "*").or_else(|| inline(text, sel, &Style::Wrap { open: "*", close: "*" })),
        Cmd::Strike => leave_span(text, &sel, "~~").or_else(|| inline(text, sel, &Style::Wrap { open: "~~", close: "~~" })),
        Cmd::Highlight => leave_span(text, &sel, "==").or_else(|| inline(text, sel, &Style::Wrap { open: "==", close: "==" })),
        Cmd::Code => leave_span(text, &sel, "`").or_else(|| inline(text, sel, &Style::Wrap { open: "`", close: "`" })),
        Cmd::WikiLink => inline(text, sel, &Style::Wrap { open: "[[", close: "]]" }),
        Cmd::WebLink => web_link(text, sel),
        Cmd::HighlightColour(c) => inline(text, sel, &Style::Colour(Kind::Mark, c)),
        Cmd::FontColour(c) => inline(text, sel, &Style::Colour(Kind::Font, c)),
        Cmd::Heading(n) => lines(text, sel, |ps| heading(ps, n.min(6))),
        Cmd::Bullet => lines(text, sel, bullet),
        Cmd::Numbered => lines(text, sel, numbered),
        Cmd::Task => lines(text, sel, task),
        Cmd::Quote => lines(text, sel, quote),
        Cmd::CodeBlock => code_block(text, sel),
        Cmd::Rule => rule(text, sel),
        Cmd::PageBreak => Some(block_after(text, sel.end, PAGE_BREAK, None)),
        Cmd::Align(a) => align(text, sel, a),
        Cmd::Embed => Some(insert(text, sel.end, "[!", 2..2)),
        Cmd::Table => table(text, sel),
        Cmd::Carousel => Some(block_after(text, sel.end, CAROUSEL, Some(CAROUSEL.find("]]").unwrap_or(0)..CAROUSEL.find("]]").unwrap_or(0)))),
        Cmd::Attendees => Some(attendees(text, sel.end)),
        Cmd::Callout(kind) => Some(callout(text, sel, kind)),
        Cmd::Clear => clear(text, sel),
    }
}

/// Whether `cmd` can be done to the text of a table cell edited in the grid (EDIT-030): the inline
/// commands. The line commands, the table and the embed (it starts the note's file picker) make no sense there.
pub fn works_in_a_cell(cmd: Cmd) -> bool {
    matches!(cmd, Cmd::Bold | Cmd::Italic | Cmd::Strike | Cmd::Highlight | Cmd::Code | Cmd::WikiLink | Cmd::WebLink | Cmd::HighlightColour(_) | Cmd::FontColour(_) | Cmd::Clear)
}

/// Whether `cmd` is "on" at the selection, for the pressed look of a button: the selection (or the
/// cursor) is inside the markers of an inline command, or the line has the marker of a line command.
pub fn is_on(cmd: Cmd, text: &str, sel: Range<usize>) -> bool {
    let sel = clamp(text, sel);
    let style = match cmd {
        Cmd::Bold => Style::Wrap { open: "**", close: "**" },
        Cmd::Italic => Style::Wrap { open: "*", close: "*" },
        Cmd::Strike => Style::Wrap { open: "~~", close: "~~" },
        Cmd::Highlight => Style::Wrap { open: "==", close: "==" },
        Cmd::Code => Style::Wrap { open: "`", close: "`" },
        Cmd::Heading(_) | Cmd::Bullet | Cmd::Numbered | Cmd::Task | Cmd::Quote => {
            let (start, end) = line_bounds(text, sel.start);
            let p = parse(&text[start..end]);
            return match cmd {
                Cmd::Heading(n) => p.marker == Marker::Heading(n.min(6)),
                Cmd::Bullet => matches!(p.marker, Marker::Bullet),
                Cmd::Numbered => matches!(p.marker, Marker::Numbered),
                Cmd::Task => matches!(p.marker, Marker::Task(_)),
                _ => p.quote_end > 0,
            };
        }
        Cmd::Align(a) => {
            let line = text[..sel.start].matches('\n').count();
            return match crate::markdown::align_at(&crate::markdown::align_blocks(text), line) {
                Some(now) => now == a,
                None => a == crate::markdown::Align::Left,
            };
        }
        _ => return false,
    };
    let (start, end) = line_bounds(text, sel.start);
    let line = &text[start..end];
    let seg = (sel.start - start).min(end - start)..(sel.end.min(end) - start).min(end - start);
    style.is_on(line, &seg)
}

/// The commands the toolbar shows pressed at a selection (PERF-052): [`is_on`] of each, made once for a text and a selection.
#[derive(Clone, Debug, PartialEq)]
pub struct Pressed {
    sel: Range<usize>,
    on: Vec<Cmd>,
}

impl Pressed {
    const SHOWN: [Cmd; 18] = [
        Cmd::Bold,
        Cmd::Italic,
        Cmd::Strike,
        Cmd::Highlight,
        Cmd::Code,
        Cmd::Heading(1),
        Cmd::Heading(2),
        Cmd::Heading(3),
        Cmd::Heading(4),
        Cmd::Heading(5),
        Cmd::Heading(6),
        Cmd::Bullet,
        Cmd::Numbered,
        Cmd::Task,
        Cmd::Quote,
        Cmd::Align(crate::markdown::Align::Left),
        Cmd::Align(crate::markdown::Align::Center),
        Cmd::Align(crate::markdown::Align::Right),
    ];

    /// Whether `sel` is the selection these were made for.
    pub fn is_for(&self, sel: &Range<usize>) -> bool {
        self.sel == *sel
    }

    /// The pressed commands of the toolbar at `sel` in `text`.
    pub fn of(text: &str, sel: &Range<usize>) -> Pressed {
        Pressed { sel: sel.clone(), on: Self::SHOWN.into_iter().filter(|c| is_on(*c, text, sel.clone())).collect() }
    }

    /// [`is_on`] of a command the toolbar shows.
    pub fn on(&self, cmd: Cmd) -> bool {
        self.on.contains(&cmd)
    }

    /// The level of the heading at the selection, 0 for none.
    pub fn heading(&self) -> u8 {
        (1..=6u8).find(|n| self.on(Cmd::Heading(*n))).unwrap_or(0)
    }
}

fn clamp(text: &str, sel: Range<usize>) -> Range<usize> {
    let fix = |mut i: usize| {
        i = i.min(text.len());
        while !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    // nothing is written between the `\r` and the `\n` of one line end
    let whole = |i: usize| if text[..i].ends_with('\r') && text[i..].starts_with('\n') { i - 1 } else { i };
    let (a, b) = (whole(fix(sel.start)), whole(fix(sel.end)));
    a.min(b)..a.max(b)
}

/// The start and end (before the line break) of the line holding byte `at`.
fn line_bounds(text: &str, at: usize) -> (usize, usize) {
    let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    let mut end = text[at..].find('\n').map_or(text.len(), |p| at + p);
    if text[start..end].ends_with('\r') {
        end -= 1;
    }
    (start, end)
}

/// `text` with `ins` put at `at`, and the selection `sel` (relative to `ins`) selected.
fn insert(text: &str, at: usize, ins: &str, sel: Range<usize>) -> Out {
    let mut out = String::with_capacity(text.len() + ins.len());
    out.push_str(&text[..at]);
    out.push_str(ins);
    out.push_str(&text[at..]);
    (out, at + sel.start..at + sel.end)
}

// ---------------------------------------------------------------- lines

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    None,
    Heading(u8),
    Bullet,
    Numbered,
    /// done
    Task(bool),
}

/// A line cut into `quote` + `indent` + `marker` + content.
#[derive(Clone, Debug)]
struct Parts {
    /// end of the `> ` prefix
    quote_end: usize,
    /// end of the indentation after it
    indent_end: usize,
    marker: Marker,
    /// start of the content
    content: usize,
}

fn parse(line: &str) -> Parts {
    let b = line.as_bytes();
    // `> `, repeated; up to three spaces may come before each
    let mut quote_end = 0;
    let mut i = 0;
    loop {
        let mut j = i;
        while j < b.len() && j - i < 3 && b[j] == b' ' {
            j += 1;
        }
        if b.get(j) == Some(&b'>') {
            i = j + 1;
            if b.get(i) == Some(&b' ') {
                i += 1;
            }
            quote_end = i;
        } else {
            break;
        }
    }
    let rest = &line[quote_end..];
    let indent = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    let indent_end = quote_end + indent;
    let body = &line[indent_end..];
    let (marker, len) = if indent == 0 && crate::markdown::heading_level(body).is_some() {
        let n = crate::markdown::heading_level(body).unwrap_or(1);
        (Marker::Heading(n as u8), n + 1)
    } else if let Some(r) = ["- ", "* ", "+ "].iter().find(|m| body.starts_with(**m)).map(|_| &body[2..]) {
        match r.as_bytes().get(..4).and_then(|b| (b[0] == b'[' && b[2] == b']' && b[3] == b' ').then(|| crate::markdown::check_state(b[1])).flatten()) {
            Some(done) => (Marker::Task(done), 6),
            None => (Marker::Bullet, 2),
        }
    } else {
        let digits = body.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && body[digits..].starts_with(". ") {
            (Marker::Numbered, digits + 2)
        } else {
            (Marker::None, 0)
        }
    };
    Parts { quote_end, indent_end, marker, content: indent_end + len }
}

/// The lines a selection touches: byte ranges of their text (without the line break).
fn touched(text: &str, sel: &Range<usize>) -> Vec<Range<usize>> {
    let (first, _) = line_bounds(text, sel.start);
    // a selection that ends at the start of a line does not touch that line
    let last_at = if sel.end > sel.start && text[..sel.end].ends_with('\n') { sel.end - 1 } else { sel.end };
    let mut out = Vec::new();
    let mut at = first;
    loop {
        let (s, e) = line_bounds(text, at);
        out.push(s..e);
        let next = text[at..].find('\n').map(|p| at + p + 1);
        match next {
            Some(n) if n <= last_at => at = n,
            _ => break,
        }
    }
    out
}

/// One touched line the command may change.
struct Target<'a> {
    line: &'a str,
    parts: Parts,
}

/// Run a line command: `f` gets the target lines (not in fenced code, and not blank when there are
/// several) and returns the new text of each.
fn lines(text: &str, sel: Range<usize>, f: impl Fn(&[Target]) -> Vec<String>) -> Option<Out> {
    let touched = touched(text, &sel);
    let fenced = crate::markdown::fenced_code_lines(text);
    let first_line = text[..touched[0].start].matches('\n').count();
    let many = touched.len() > 1;
    let idx: Vec<usize> = (0..touched.len()).filter(|k| !fenced.get(first_line + k).copied().unwrap_or(false) && !(many && text[touched[*k].clone()].trim().is_empty())).collect();
    if idx.is_empty() {
        return None;
    }
    let targets: Vec<Target> = idx
        .iter()
        .map(|k| {
            let line = &text[touched[*k].clone()];
            Target { line, parts: parse(line) }
        })
        .collect();
    let new = f(&targets);
    let head = &text[..touched[0].start];
    let mut out = String::from(head);
    let mut cursor_at = None;
    for (k, r) in touched.iter().enumerate() {
        if k > 0 {
            // the line end as it was
            out.push_str(&text[touched[k - 1].end..r.start]);
        }
        let start = out.len();
        match idx.iter().position(|i| *i == k) {
            Some(t) => {
                out.push_str(&new[t]);
                if sel.is_empty() {
                    let old = &targets[t].parts;
                    let fresh = parse(&new[t]);
                    cursor_at = Some(start + fresh.content + (sel.start - r.start).saturating_sub(old.content));
                }
            }
            None => out.push_str(&text[r.clone()]),
        }
    }
    let end = out.len();
    out.push_str(&text[touched.last()?.end..]);
    let sel = match cursor_at {
        Some(c) => c..c,
        None => head.len()..end,
    };
    Some((out, sel))
}

fn content<'a>(t: &Target<'a>) -> &'a str {
    &t.line[t.parts.content..]
}

fn quote_of<'a>(t: &Target<'a>) -> &'a str {
    &t.line[..t.parts.quote_end]
}

fn indent_of<'a>(t: &Target<'a>) -> &'a str {
    &t.line[t.parts.quote_end..t.parts.indent_end]
}

fn heading(ts: &[Target], n: u8) -> Vec<String> {
    let all = n > 0 && ts.iter().all(|t| t.parts.marker == Marker::Heading(n));
    ts.iter()
        .map(|t| {
            if n == 0 && !matches!(t.parts.marker, Marker::Heading(_)) {
                return t.line.to_string();
            }
            let head = if n == 0 || all { String::new() } else { format!("{} ", "#".repeat(n as usize)) };
            // a heading starts its line: no indentation
            let indent = if head.is_empty() && !matches!(t.parts.marker, Marker::Heading(_)) { indent_of(t) } else { "" };
            format!("{}{}{}{}", quote_of(t), indent, head, content(t))
        })
        .collect()
}

fn bullet(ts: &[Target]) -> Vec<String> {
    let all = ts.iter().all(|t| t.parts.marker == Marker::Bullet);
    ts.iter().map(|t| format!("{}{}{}{}", quote_of(t), indent_of(t), if all { "" } else { "- " }, content(t))).collect()
}

fn numbered(ts: &[Target]) -> Vec<String> {
    let all = ts.iter().all(|t| t.parts.marker == Marker::Numbered);
    ts.iter().enumerate().map(|(k, t)| format!("{}{}{}{}", quote_of(t), indent_of(t), if all { String::new() } else { format!("{}. ", k + 1) }, content(t))).collect()
}

fn task(ts: &[Target]) -> Vec<String> {
    let all = ts.iter().all(|t| matches!(t.parts.marker, Marker::Task(_)));
    ts.iter().map(|t| if matches!(t.parts.marker, Marker::Task(_)) && !all { t.line.to_string() } else { format!("{}{}{}{}", quote_of(t), indent_of(t), if all { "" } else { "- [ ] " }, content(t)) }).collect()
}

fn quote(ts: &[Target]) -> Vec<String> {
    let all = ts.iter().all(|t| t.parts.quote_end > 0);
    ts.iter()
        .map(|t| {
            if all {
                // take off the outermost level
                let q = quote_of(t);
                let gt = q.find('>').unwrap_or(0);
                let after = &q[gt + 1..];
                let after = after.strip_prefix(' ').unwrap_or(after);
                format!("{after}{}", &t.line[t.parts.quote_end..])
            } else if t.parts.quote_end > 0 {
                t.line.to_string()
            } else {
                format!("> {}", t.line)
            }
        })
        .collect()
}

// ---------------------------------------------------------------- inline

/// The style key pressed again at the end of its span (EDIT-119): with the cursor (no selection) just
/// before the closing marker of a span the same style opened earlier on the line, the cursor moves
/// behind the marker and the text stays. `None` otherwise (also on an empty pair, which the command
/// takes off, EDIT-027).
fn leave_span(text: &str, sel: &Range<usize>, marker: &'static str) -> Option<Out> {
    if !sel.is_empty() {
        return None;
    }
    let (start, end) = line_bounds(text, sel.start);
    let line = &text[start..end];
    // a cursor between the `\r` and the `\n` is at the end of the line
    let at = (sel.start - start).min(line.len());
    if (Style::Wrap { open: marker, close: marker }).wrapped(line, &(at..at)).is_some() {
        return None;
    }
    let (before, after) = (&line[..at], &line[at..]);
    let n = marker.len();
    let step = if marker.starts_with('*') {
        let stack = open_stars(before);
        let run = run_after(line, at, b'*');
        // the key of a span closes it and every span inside it, innermost first
        stack.iter().rposition(|k| *k == n).and_then(|i| {
            let total: usize = stack[i..].iter().sum();
            // what is left of the run must close spans further out, one after the other
            let rest = run.checked_sub(total)?;
            (rest == 0 || (1..=i).any(|j| stack[i - j..i].iter().sum::<usize>() == rest)).then_some(total)
        })
    } else {
        (after.starts_with(marker) && before.matches(marker).count() % 2 == 1).then_some(n)
    };
    step.map(|step| {
        let c = start + at + step;
        (text.to_string(), c..c)
    })
}

/// The spans of `*` open at the end of `s`, outermost first: 1 for an italic, 2 for a bold. A run of
/// stars closes the innermost open spans it covers, else opens; `***` opens an italic around a bold
/// (CommonMark: `***x***` is `<em><strong>x</strong></em>`).
fn open_stars(s: &str) -> Vec<usize> {
    let mut stack: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let run = run_after(s, i, b'*');
        if run == 0 {
            i += 1;
            continue;
        }
        i += run;
        let mut left = run;
        while left > 0 {
            match stack.last() {
                Some(top) if *top <= left => {
                    left -= *top;
                    stack.pop();
                }
                _ if left >= 3 && !stack.contains(&1) && !stack.contains(&2) => {
                    stack.extend([1, 2]);
                    left -= 3;
                }
                _ if left >= 2 => {
                    stack.push(2);
                    left -= 2;
                }
                _ => {
                    stack.push(1);
                    left -= 1;
                }
            }
        }
    }
    stack
}

/// What an inline command does to one line.
enum Style {
    Wrap { open: &'static str, close: &'static str },
    Colour(Kind, Option<[u8; 3]>),
    Clear,
}

/// One line's new text and where the formatted part is now.
type LineOut = (String, Range<usize>);

/// The length of the run of `c` ending at `end` (or starting at `start`).
fn run_before(s: &str, end: usize, c: u8) -> usize {
    s.as_bytes()[..end].iter().rev().take_while(|b| **b == c).count()
}
fn run_after(s: &str, start: usize, c: u8) -> usize {
    s.as_bytes()[start..].iter().take_while(|b| **b == c).count()
}

impl Style {
    /// Where the markers of a wrap are, if the segment is wrapped: (left marker, right marker).
    fn wrapped(&self, line: &str, seg: &Range<usize>) -> Option<(Range<usize>, Range<usize>)> {
        let Style::Wrap { open, close } = self else { return None };
        let k = open.len();
        if *open == "*" || *open == "**" {
            // runs of `*`: one is italic, two bold, three both
            let ok = |n: usize| if k == 1 { n % 2 == 1 } else { n >= 2 };
            let (before, after) = (run_before(line, seg.start, b'*'), run_after(line, seg.end, b'*'));
            if ok(before) && ok(after) && !(seg.is_empty() && before != after) {
                return Some((seg.start - k..seg.start, seg.end..seg.end + k));
            }
            if !seg.is_empty() {
                let (l, r) = (run_after(line, seg.start, b'*'), run_before(line, seg.end, b'*'));
                if l + r <= seg.len() && ok(l) && ok(r) {
                    return Some((seg.start..seg.start + k, seg.end - k..seg.end));
                }
            }
            return None;
        }
        if line[..seg.start].ends_with(open) && line[seg.end..].starts_with(close) {
            return Some((seg.start - k..seg.start, seg.end..seg.end + close.len()));
        }
        let s = &line[seg.clone()];
        (s.len() >= open.len() + close.len() && s.starts_with(open) && s.ends_with(close)).then(|| (seg.start..seg.start + open.len(), seg.end - close.len()..seg.end))
    }

    fn is_on(&self, line: &str, seg: &Range<usize>) -> bool {
        match self {
            Style::Wrap { .. } => self.wrapped(line, seg).is_some(),
            Style::Colour(kind, _) => colour_run(line, seg, *kind).is_some(),
            Style::Clear => false,
        }
    }

    /// Apply to one segment of one line; `remove`: take the formatting off (a toggle that is on).
    fn apply(&self, line: &str, seg: &Range<usize>, remove: bool) -> LineOut {
        match self {
            Style::Wrap { open, close } => {
                if remove {
                    if let Some((l, r)) = self.wrapped(line, seg) {
                        let mut out = String::from(&line[..l.start]);
                        out.push_str(&line[l.end..r.start]);
                        out.push_str(&line[r.end..]);
                        return (out, l.start..l.start + (r.start - l.end));
                    }
                }
                let mut out = String::from(&line[..seg.start]);
                out.push_str(open);
                out.push_str(&line[seg.clone()]);
                out.push_str(close);
                out.push_str(&line[seg.end..]);
                (out, seg.start + open.len()..seg.end + open.len())
            }
            Style::Colour(kind, c) => colour_line(line, seg, *kind, *c),
            Style::Clear => clear_line(line, seg),
        }
    }
}

/// The text of `line` from which the tags of `runs` that are in `drop` are cut; `seg` moves along.
fn cut(line: &str, mut cuts: Vec<Range<usize>>, seg: &Range<usize>) -> LineOut {
    cuts.sort_by_key(|r| r.start);
    let mut out = String::new();
    let mut at = 0;
    let (mut a, mut b) = (seg.start, seg.end);
    for r in &cuts {
        out.push_str(&line[at..r.start]);
        at = r.end;
        let len = r.end - r.start;
        if r.end <= seg.start {
            a -= len;
            b -= len;
        } else if r.start >= seg.end {
        } else if r.start >= seg.start && r.end <= seg.end {
            b -= len;
        }
    }
    out.push_str(&line[at..]);
    (out, a..b)
}

/// The run of `kind` whose coloured text holds `seg` (the innermost).
fn colour_run(line: &str, seg: &Range<usize>, kind: Kind) -> Option<Run> {
    colour_tags::find(line).into_iter().filter(|r| r.kind == kind && r.inner().start <= seg.start && seg.end <= r.inner().end).min_by_key(|r| r.inner().len())
}

/// Colour (or, with `None`, un-colour) the segment of a line.
fn colour_line(line: &str, seg: &Range<usize>, kind: Kind, colour: Option<[u8; 3]>) -> LineOut {
    let (open_of, close) = match kind {
        Kind::Mark => (colour_tags::mark_open as fn([u8; 3]) -> String, colour_tags::MARK_CLOSE),
        _ => (colour_tags::font_open as fn([u8; 3]) -> String, colour_tags::FONT_CLOSE),
    };
    // a plain `==highlight==` around the text goes when it gets a colour or is cleared
    let (line, seg) = if kind == Kind::Mark {
        let w = Style::Wrap { open: "==", close: "==" };
        match w.wrapped(line, seg) {
            Some(_) => w.apply(line, seg, true),
            None => (line.to_string(), seg.clone()),
        }
    } else {
        (line.to_string(), seg.clone())
    };
    let (line, seg) = (line.as_str(), seg);
    let runs = colour_tags::find(line);
    // text inside a run of this kind: its colour is replaced, the rest of the run keeps its own
    let inside = if seg.is_empty() {
        runs.iter().filter(|r| r.kind == kind && r.inner().start <= seg.start && seg.start <= r.inner().end).min_by_key(|r| r.inner().len())
    } else {
        runs.iter().filter(|r| r.kind == kind && r.inner().start <= seg.start && seg.end <= r.inner().end).min_by_key(|r| r.inner().len())
    };
    if let Some(r) = inside {
        let inner = r.inner();
        let mut part = if seg.is_empty() { inner.clone() } else { seg.clone() };
        // the pieces of the run must not cut through tags inside it: grow over the runs that part cuts into or sits in
        loop {
            let q = runs.iter().find(|q| *q != r && q.open.start >= inner.start && q.close.end <= inner.end && q.open.start < part.end && part.start < q.close.end && !(part.start <= q.open.start && q.close.end <= part.end));
            match q {
                Some(q) => part = part.start.min(q.open.start)..part.end.max(q.close.end),
                None => break,
            }
        }
        let old_open = &line[r.open.clone()];
        let mut out = String::from(&line[..r.open.start]);
        let mut sel = 0..0;
        if part.start > inner.start {
            out.push_str(old_open);
            out.push_str(&line[inner.start..part.start]);
            out.push_str(close);
        }
        match colour {
            Some(c) => {
                let o = open_of(c);
                out.push_str(&o);
                sel.start = out.len();
                out.push_str(&line[part.clone()]);
                sel.end = out.len();
                out.push_str(close);
            }
            None => {
                sel.start = out.len();
                out.push_str(&line[part.clone()]);
                sel.end = out.len();
            }
        }
        if part.end < inner.end {
            out.push_str(old_open);
            out.push_str(&line[part.end..inner.end]);
            out.push_str(close);
        }
        out.push_str(&line[r.close.end..]);
        return (out, sel);
    }
    let Some(c) = colour else {
        if seg.is_empty() {
            return (line.to_string(), seg.clone());
        }
        // no run holds the segment: drop the runs of this kind inside it
        let (mut a, mut b) = (seg.start, seg.end);
        expand(&runs, &mut a, &mut b);
        let cuts: Vec<Range<usize>> = runs.iter().filter(|r| r.kind == kind && a <= r.open.start && r.close.end <= b).flat_map(|r| [r.open.clone(), r.close.clone()]).collect();
        return cut(line, cuts, &(a..b));
    };
    if seg.is_empty() {
        let o = open_of(c);
        let mut out = String::from(&line[..seg.start]);
        out.push_str(&o);
        let at = out.len();
        out.push_str(close);
        out.push_str(&line[seg.end..]);
        return (out, at..at);
    }
    // the colour goes round the segment, grown to whole runs it cuts into; runs of this kind inside it go
    let (mut a, mut b) = (seg.start, seg.end);
    expand(&runs, &mut a, &mut b);
    let cuts: Vec<Range<usize>> = runs.iter().filter(|r| r.kind == kind && a <= r.open.start && r.close.end <= b).flat_map(|r| [r.open.clone(), r.close.clone()]).collect();
    let (stripped, inner) = cut(line, cuts, &(a..b));
    let o = open_of(c);
    let mut out = String::from(&stripped[..inner.start]);
    out.push_str(&o);
    let s = out.len();
    out.push_str(&stripped[inner.clone()]);
    let e = out.len();
    out.push_str(close);
    out.push_str(&stripped[inner.end..]);
    (out, s..e)
}

/// Grow `a..b` over every run (of any kind) that it cuts into, so that the tags stay nested.
fn expand(runs: &[Run], a: &mut usize, b: &mut usize) {
    loop {
        let mut grew = false;
        for r in runs {
            let total = r.open.start..r.close.end;
            let disjoint = total.end <= *a || total.start >= *b;
            let holds_all = total.start >= *a && total.end <= *b;
            let in_inner = r.inner().start <= *a && *b <= r.inner().end;
            if !disjoint && !holds_all && !in_inner {
                *a = (*a).min(total.start);
                *b = (*b).max(total.end);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
}

/// Clear the formatting of a segment: colour tags and the markers of bold, italic, strikethrough,
/// highlight and code in it and right around it.
fn clear_line(line: &str, seg: &Range<usize>) -> LineOut {
    let (mut line, mut seg) = (line.to_string(), seg.clone());
    for kind in [Kind::Mark, Kind::Font] {
        (line, seg) = colour_line(&line, &seg, kind, None);
    }
    // markers just outside the segment, as long as both sides have the same one
    for m in ["**", "__", "~~", "==", "`", "*", "_"] {
        while line[..seg.start].ends_with(m) && line[seg.end..].starts_with(m) {
            let n = m.len();
            line = format!("{}{}{}", &line[..seg.start - n], &line[seg.start..seg.end], &line[seg.end + n..]);
            seg = seg.start - n..seg.end - n;
        }
    }
    let s = line[seg.clone()].to_string();
    let cleaned = strip_markers(&s);
    line.replace_range(seg.clone(), &cleaned);
    let end = seg.start + cleaned.len();
    (line, seg.start..end)
}

/// `s` without its `**`, `__`, `~~`, `==`, backticks, `*` and `_` that mark italics.
fn strip_markers(s: &str) -> String {
    let mut t = s.to_string();
    for m in ["**", "__", "~~", "==", "`", "*"] {
        t = t.replace(m, "");
    }
    // `_italic_`: an underscore that opens (not inside a word) with its closing one
    let b: Vec<char> = t.chars().collect();
    let mut drop = vec![false; b.len()];
    let mut i = 0;
    while i < b.len() {
        if b[i] == '_' && (i == 0 || !b[i - 1].is_alphanumeric()) && b.get(i + 1).is_some_and(|c| !c.is_whitespace() && *c != '_') {
            if let Some(j) = (i + 1..b.len()).find(|j| b[*j] == '_' && !b[*j - 1].is_whitespace() && b.get(*j + 1).is_none_or(|c| !c.is_alphanumeric())) {
                drop[i] = true;
                drop[j] = true;
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    b.iter().zip(&drop).filter(|(_, d)| !**d).map(|(c, _)| *c).collect()
}

/// The table lines of `text` by line number: `true` for a delimiter row (EDIT-024).
fn table_lines(text: &str) -> std::collections::HashMap<usize, bool> {
    let mut out = std::collections::HashMap::new();
    for b in crate::table::find_tables(text) {
        let t = b.table_lines();
        for l in t.clone() {
            out.insert(l, l == t.start + 1);
        }
    }
    out
}

/// The pieces of `a..b` in a table line: one per cell it covers, without the pipes and the blanks
/// around the cell text, so that markers never span a `|` (raba/shale#234).
fn cell_pieces(line: &str, a: usize, b: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for c in crate::table::cell_ranges(line) {
        let (mut x, mut y) = (a.max(c.start), b.min(c.end));
        while x < y && line[x..].starts_with(char::is_whitespace) {
            x += line[x..].chars().next().map_or(1, char::len_utf8);
        }
        while y > x && line[..y].ends_with(char::is_whitespace) {
            y -= line[..y].chars().next_back().map_or(1, char::len_utf8);
        }
        if x < y {
            out.push(x..y);
        }
    }
    out
}

/// Run an inline command over the selection, line by line (the markers do not span lines), and in
/// a table cell by cell (the delimiter row is left alone).
fn inline(text: &str, sel: Range<usize>, style: &Style) -> Option<Out> {
    let touched = touched(text, &sel);
    let fenced = crate::markdown::fenced_code_lines(text);
    let tables = table_lines(text);
    let first_line = text[..touched[0].start].matches('\n').count();
    // the segments: the part of each line the selection covers, without the line's own markers and blanks
    let mut segs: Vec<(Range<usize>, Vec<Range<usize>>)> = Vec::new();
    for (k, r) in touched.iter().enumerate() {
        let n = first_line + k;
        if fenced.get(n).copied().unwrap_or(false) || tables.get(&n) == Some(&true) {
            continue;
        }
        let line = &text[r.clone()];
        let from = (sel.start.max(r.start) - r.start).min(line.len());
        let to = sel.end.min(r.end) - r.start;
        if sel.is_empty() {
            segs.push((r.clone(), std::iter::once(from..from).collect()));
            continue;
        }
        let (mut a, mut b) = (from.max(parse(line).content), to);
        if a >= b {
            continue;
        }
        if tables.contains_key(&n) {
            let pieces = cell_pieces(line, a, b);
            if !pieces.is_empty() {
                segs.push((r.clone(), pieces));
            }
            continue;
        }
        while a < b && line[a..].starts_with(char::is_whitespace) {
            a += line[a..].chars().next().map_or(1, char::len_utf8);
        }
        while b > a && line[..b].ends_with(char::is_whitespace) {
            b -= line[..b].chars().next_back().map_or(1, char::len_utf8);
        }
        if a < b {
            segs.push((r.clone(), std::iter::once(a..b).collect()));
        }
    }
    if segs.is_empty() {
        return None;
    }
    let toggle = matches!(style, Style::Wrap { .. });
    let all_on = toggle && segs.iter().all(|(r, ps)| ps.iter().all(|s| style.is_on(&text[r.clone()], s)));
    let mut out = String::from(&text[..segs[0].0.start]);
    let mut at = segs[0].0.start;
    let mut sel_out: Option<Range<usize>> = None;
    let mut last = 0..0;
    for (r, pieces) in &segs {
        out.push_str(&text[at..r.start]);
        let orig = &text[r.clone()];
        // the pieces of a line from the last to the first, so that the earlier offsets stay valid
        let mut line = orig.to_string();
        let (mut first_in, mut last_in): (Option<usize>, Option<(usize, usize)>) = (None, None);
        for s in pieces.iter().rev() {
            let (new, inner) = if toggle && !all_on && style.is_on(orig, s) { (line.clone(), s.clone()) } else { style.apply(&line, s, all_on) };
            line = new;
            if last_in.is_none() {
                last_in = Some((inner.end, line.len()));
            }
            first_in = Some(inner.start);
        }
        let base = out.len();
        out.push_str(&line);
        let (end, len_then) = last_in.unwrap_or((0, line.len()));
        // what the earlier pieces added moves the end of the last one
        let abs = base + first_in.unwrap_or(0)..(base + end + line.len()).saturating_sub(len_then);
        sel_out.get_or_insert(abs.clone());
        last = abs;
        at = r.end;
    }
    out.push_str(&text[at..]);
    let first = sel_out?;
    let result = first.start..last.end;
    (out != text).then_some((out, result))
}

/// `[text](url)`: wraps the selection and selects `url`; a selected URL becomes the link's target;
/// a selected link goes back to its text.
fn web_link(text: &str, sel: Range<usize>) -> Option<Out> {
    let s = &text[sel.clone()];
    // a whole `[label](url)` selected: back to its label
    if let Some(label) = s.strip_prefix('[').and_then(|r| r.strip_suffix(')')).and_then(|r| r.split_once("](")).map(|(l, _)| l) {
        let mut out = String::from(&text[..sel.start]);
        out.push_str(label);
        let end = out.len();
        out.push_str(&text[sel.end..]);
        return Some((out, sel.start..end));
    }
    if s.contains('\n') {
        return None;
    }
    let is_url = crate::lists::is_web_url(s.trim());
    let (label, url) = if is_url { ("", s.trim()) } else { (s, "url") };
    let mut ins = format!("[{label}](");
    let from = ins.len();
    ins.push_str(url);
    let to = ins.len();
    ins.push(')');
    let mut out = String::from(&text[..sel.start]);
    out.push_str(&ins);
    out.push_str(&text[sel.end..]);
    Some(if is_url { (out, sel.start + 1..sel.start + 1) } else { (out, sel.start + from..sel.start + to) })
}

// ---------------------------------------------------------------- blocks

fn code_block(text: &str, sel: Range<usize>) -> Option<Out> {
    let ts = touched(text, &sel);
    let (a, b) = (ts[0].start, ts.last()?.end);
    let blank = sel.is_empty() && text[a..b].trim().is_empty();
    // already fenced: the fences go
    let before = text[..a].strip_suffix('\n').map(|t| &t[t.rfind('\n').map_or(0, |p| p + 1)..]);
    let after = break_at(text, b).map(|sep| {
        let t = &text[b + sep.len()..];
        (sep, t[..t.find('\n').unwrap_or(t.len())].trim_end_matches('\r'))
    });
    if let (Some(f1), Some((sep, f2))) = (before, after) {
        if f1.trim_start().starts_with("```") && f2.trim() == "```" && !blank {
            let start = a - 1 - f1.len();
            let end = b + sep.len() + f2.len();
            let mut out = String::from(&text[..start]);
            out.push_str(&text[a..b]);
            let e = out.len();
            out.push_str(&text[end..]);
            return Some((out, start..e));
        }
    }
    let nl = line_break(text);
    let (open, close) = (format!("```{nl}"), format!("{nl}```"));
    if blank {
        let mut out = String::from(&text[..a]);
        out.push_str(&open);
        let at = out.len();
        out.push_str(&close);
        out.push_str(&text[b..]);
        return Some((out, at..at));
    }
    if sel.is_empty() {
        // an empty fence after the cursor's line
        let mut out = String::from(&text[..b]);
        out.push_str(nl);
        out.push_str(&open);
        let at = out.len();
        out.push_str(&close);
        out.push_str(&text[b..]);
        return Some((out, at..at));
    }
    let mut out = String::from(&text[..a]);
    out.push_str(&open);
    let s = out.len();
    out.push_str(&text[a..b]);
    let e = out.len();
    out.push_str(&close);
    out.push_str(&text[b..]);
    Some((out, s..e))
}

/// The line end that starts at byte `at`, if one does.
fn break_at(text: &str, at: usize) -> Option<&'static str> {
    ["\r\n", "\n"].into_iter().find(|n| text[at..].starts_with(n))
}

/// A line of its own after the cursor's line: `ins` (a block that ends with a line break, written with `\n`), with a
/// blank line before it unless the line is blank; the cursor goes after it. `select` counts in `ins`.
pub(crate) fn block_after(text: &str, at: usize, ins: &str, select: Option<Range<usize>>) -> Out {
    let (s, e) = line_bounds(text, at);
    let blank = text[s..e].trim().is_empty();
    let nl = line_break(text);
    let own = break_at(text, e);
    // the line before the block keeps its own line end
    let (pos, lead) = if blank { (s, String::new()) } else { (e, format!("{}{nl}", own.unwrap_or(nl))) };
    let mut out = String::from(&text[..pos]);
    out.push_str(&lead);
    let base = out.len();
    out.push_str(&ins.replace('\n', nl));
    let end = out.len();
    // the line break of the line the block replaces or follows already ends it
    out.push_str(&text[e + own.map_or(0, str::len)..]);
    // a place in `ins` moves by the `\r` written before it
    let moved = |p: usize| base + p + ins[..p].matches('\n').count() * (nl.len() - 1);
    match select {
        Some(r) => (out, moved(r.start)..moved(r.end)),
        None => (out, end..end),
    }
}

fn rule(text: &str, sel: Range<usize>) -> Option<Out> {
    Some(block_after(text, sel.end, "---\n", None))
}

/// The attendee list of the insert menus: the head line with the vault's word and a line with an empty tick box, which the cursor goes into.
fn attendees(text: &str, at: usize) -> Out {
    let block = format!("> [!{}]\n> - [ ] \n", crate::callout::attendees::write_word());
    let cursor = block.len() - 1;
    block_after(text, at, &block, Some(cursor..cursor))
}

/// The block of the carousel button: the callout line and a line with an empty embed, which the cursor goes into.
const CAROUSEL: &str = "> [!carousel]\n> ![[]]\n";

/// The word of the head line of a built-in callout type: its name (`[!tip]`, EDIT-158).
pub(crate) fn callout_word(kind: crate::callout::Kind) -> &'static str {
    crate::callout::WORDS.iter().find(|(k, _)| *k == kind).map_or("note", |(_, words)| words[0])
}

/// The callout button (EDIT-200): the head line `> [!type] ` as a block of its own, set off from the text
/// around it by blank lines (a quote line right under a paragraph line would join it). With no selection the cursor goes
/// after `] ` of the head, for the title. A selection becomes the body: the lines it touches (a selection that ends at the
/// start of a line leaves that line out) are each prefixed with `> `, a blank one with `>`, and the cursor goes to the end of the body.
fn callout(text: &str, sel: Range<usize>, kind: crate::callout::Kind) -> Out {
    let head = format!("> [!{}] ", callout_word(kind));
    let (start, _) = line_bounds(text, sel.start);
    let last = if sel.end > sel.start && text[..sel.end].ends_with('\n') { sel.end - 1 } else { sel.end };
    let (_, end) = line_bounds(text, last);
    let body = &text[start..end];
    let selected = sel.start < sel.end && !body.trim().is_empty();
    // with no selection the block goes after the cursor's line (on a blank line it takes the place of the line)
    let from = if selected || text[start..end].trim().is_empty() { start } else { end };
    let nl = line_break(text);
    let own = break_at(text, end);
    let mut out = String::from(&text[..from]);
    if !out.is_empty() && !out.ends_with("\n\n") && !out.ends_with("\n\r\n") {
        if !out.ends_with('\n') {
            // the cursor's line keeps its own line end
            out.push_str(own.unwrap_or(nl));
        }
        out.push_str(nl);
    }
    out.push_str(&head);
    let mut cursor = out.len();
    if selected {
        out.push_str(nl);
        for (k, line) in body.split('\n').enumerate() {
            if k > 0 {
                // a `\r` is still at the end of the line before
                out.push('\n');
            }
            out.push_str(if line.trim().is_empty() { ">" } else { "> " });
            out.push_str(line);
        }
        cursor = out.len();
    }
    // the line break that ended the last line of the selection, or a replaced line, ends the block; a blank line separates it
    // from what follows
    out.push_str(if from > start { nl } else { own.unwrap_or(nl) });
    if let Some(sep) = own {
        let rest = &text[end + sep.len()..];
        if !rest.is_empty() && break_at(rest, 0).is_none() {
            out.push_str(nl);
        }
        out.push_str(rest);
    }
    (out, cursor..cursor)
}

/// The marker line of a page break, in the form Obsidian writes (PDF-020).
const PAGE_BREAK: &str = "<div style=\"page-break-after: always;\"></div>\n";

/// A change of the text: bytes `start..end` become `ins`.
struct Edit {
    start: usize,
    end: usize,
    ins: String,
    /// for an insertion: a position at `start` stays before it (the closing line of a wrapper)
    stays_before: bool,
}

/// `text` with the (ordered, not overlapping) `edits` made, and `sel` moved along with the text.
fn splice(text: &str, edits: &[Edit], sel: Range<usize>) -> Out {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for e in edits {
        out.push_str(&text[at..e.start]);
        out.push_str(&e.ins);
        at = e.end;
    }
    out.push_str(&text[at..]);
    let map = |p: usize| {
        let mut shift = 0isize;
        for e in edits {
            let moved = (e.ins.len() as isize) - (e.end - e.start) as isize;
            if p >= e.end && !(e.start == e.end && p == e.start && e.stays_before) {
                shift += moved;
            } else if p > e.start {
                return (e.start as isize + shift) as usize;
            } else {
                break;
            }
        }
        (p as isize + shift) as usize
    };
    (out, map(sel.start)..map(sel.end))
}

/// The alignment buttons (EDIT-111): the paragraphs the selection touches (a paragraph is the
/// lines up to the blank ones) go between `<div align="…">` and `</div>` lines, each with a blank
/// line next to it (the form Obsidian renders as Markdown). Where the selection is in a wrapper
/// already, the button changes its alignment, or takes the wrapper off when it is the same one
/// (or left, which is no wrapper).
fn align(text: &str, sel: Range<usize>, a: crate::markdown::Align) -> Option<Out> {
    use crate::markdown::{align_blocks, front_matter_lines, is_align_edge, lines_with_offsets};
    let lines = lines_with_offsets(text);
    let t = touched(text, &sel);
    let first_touched = text[..t[0].start].matches('\n').count();
    let last_touched = first_touched + t.len() - 1;
    let fenced = crate::markdown::fenced_code_lines(text);
    if first_touched < front_matter_lines(text) || (first_touched..=last_touched).any(|l| fenced.get(l).copied().unwrap_or(false)) {
        return None;
    }
    let blank = |l: usize| lines[l].1.trim().is_empty();
    // before the line end, `\r` included
    let end_of = |l: usize| lines[l].0 + lines[l].1.len();
    let blocks = align_blocks(text);
    if let Some(b) = blocks.iter().find(|b| b.open <= last_touched && b.close >= first_touched) {
        if a == crate::markdown::Align::Left || a == b.align {
            // take the wrapper off with the blank line each of its lines has inside
            let mut gone = vec![b.open, b.close];
            if b.open + 1 < b.close && blank(b.open + 1) {
                gone.push(b.open + 1);
            }
            if b.close > b.open + 2 && blank(b.close - 1) {
                gone.push(b.close - 1);
            }
            gone.sort_unstable();
            let edits: Vec<Edit> = gone
                .iter()
                .map(|&l| {
                    // a line goes with its line break
                    let end = lines.get(l + 1).map_or(text.len(), |n| n.0);
                    Edit { start: lines[l].0, end, ins: String::new(), stays_before: false }
                })
                .collect();
            return Some(splice(text, &edits, sel));
        }
        let (start, end) = (lines[b.open].0, end_of(b.open));
        return Some(splice(text, &[Edit { start, end, ins: a.open_line(), stays_before: false }], sel));
    }
    if a == crate::markdown::Align::Left {
        return None;
    }
    // the paragraphs: out to the blank lines (or the wrapper lines of a neighbour), in from blank ends of the selection
    let (mut first, mut last) = (first_touched, last_touched);
    while first < last && blank(first) {
        first += 1;
    }
    while last > first && blank(last) {
        last -= 1;
    }
    if blank(first) {
        return None;
    }
    let front = front_matter_lines(text);
    while first > front && !blank(first - 1) && !is_align_edge(&blocks, first - 1) {
        first -= 1;
    }
    while last + 1 < lines.len() && !blank(last + 1) && !is_align_edge(&blocks, last + 1) {
        last += 1;
    }
    let nl = line_break(text);
    let edits = [Edit { start: lines[first].0, end: lines[first].0, ins: format!("{}{nl}{nl}", a.open_line()), stays_before: false }, Edit { start: end_of(last), end: end_of(last), ins: format!("{nl}{nl}</div>"), stays_before: true }];
    Some(splice(text, &edits, sel))
}

const TABLE: &str = "| Column 1 | Column 2 |\n| --- | --- |\n|  |  |\n|  |  |\n";

fn table(text: &str, sel: Range<usize>) -> Option<Out> {
    Some(block_after(text, sel.end, TABLE, Some(2..10)))
}

// ---------------------------------------------------------------- clearing

/// A line without its quote, indentation, heading, list and task markers.
fn strip_all(mut line: &str) -> &str {
    loop {
        let p = parse(line);
        if p.content == 0 {
            return line;
        }
        line = &line[p.content..];
    }
}

fn clear(text: &str, sel: Range<usize>) -> Option<Out> {
    // the markers of the lines first, then the inline formatting of what is selected
    let by_line = lines(text, sel.clone(), |ts| ts.iter().map(|t| strip_all(t.line).to_string()).collect());
    let (t1, s1) = match &by_line {
        Some((t, s)) if t != text => (t.as_str(), s.clone()),
        _ => (text, sel.clone()),
    };
    let inl = if sel.is_empty() { None } else { inline(t1, s1.clone(), &Style::Clear) };
    match (inl, by_line) {
        (Some(o), _) => Some(o),
        (None, Some((t, s))) if t != text => Some((t, s)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EDIT-169
    #[test]
    fn edit_169_the_carousel_button_inserts_the_callout_and_an_empty_embed_and_the_cursor_goes_into_it() {
        let (text, sel) = apply(Cmd::Carousel, "", 0..0).unwrap();
        assert_eq!(text, "> [!carousel]\n> ![[]]\n");
        assert_eq!(sel, 19..19, "between the brackets of the embed");
        // after a paragraph it is a block of its own
        let (text, sel) = apply(Cmd::Carousel, "Intro", 5..5).unwrap();
        assert_eq!(text, "Intro\n\n> [!carousel]\n> ![[]]\n");
        assert_eq!(&text[sel.start - 3..sel.start], "![[");
        assert!(!works_in_a_cell(Cmd::Carousel));
    }

    /// The text and the selection of the callout button for `kind` on `text` with the selection `sel`.
    fn callout_of(kind: crate::callout::Kind, text: &str, sel: Range<usize>) -> (String, Range<usize>) {
        apply(Cmd::Callout(kind), text, sel).unwrap()
    }

    // spec: EDIT-200
    #[test]
    fn edit_200_the_callout_button_with_no_selection_writes_the_head_and_the_cursor_goes_after_the_bracket() {
        use crate::callout::Kind;
        let (text, sel) = callout_of(Kind::Tip, "", 0..0);
        assert_eq!(text, "> [!tip] \n");
        assert_eq!(sel, 9..9, "after `] ` on the head line");
        // on a blank line it takes the line's place, after a paragraph it is a block of its own
        let (text, sel) = callout_of(Kind::Warning, "Intro\n\n\nafter\n", 7..7);
        assert_eq!(text, "Intro\n\n> [!warning] \n\nafter\n");
        assert_eq!(&text[..sel.start], "Intro\n\n> [!warning] ");
        let (text, sel) = callout_of(Kind::Note, "Intro", 5..5);
        assert_eq!(text, "Intro\n\n> [!note] \n");
        assert_eq!(sel, 17..17);
        // every built-in type writes its own word, not an alias
        for kind in Kind::BUILTIN {
            assert_eq!(callout_of(kind, "", 0..0).0, format!("> [!{}] \n", callout_word(kind)));
        }
        assert_eq!(callout_word(Kind::Abstract), "abstract");
        assert!(!works_in_a_cell(Cmd::Callout(Kind::Note)));
    }

    // spec: EDIT-200
    #[test]
    fn edit_200_a_callout_in_the_middle_of_a_paragraph_splits_it_into_blocks_with_blank_lines_between() {
        use crate::callout::Kind;
        let (text, sel) = callout_of(Kind::Info, "one\ntwo\nthree\n", 5..5);
        assert_eq!(text, "one\ntwo\n\n> [!info] \n\nthree\n", "the quote does not join the line under it");
        assert_eq!(&text[..sel.start], "one\ntwo\n\n> [!info] ");
        let (text, _) = callout_of(Kind::Info, "one\n\ntwo\n", 1..1);
        assert_eq!(text, "one\n\n> [!info] \n\ntwo\n", "blank lines are not doubled");
        let (text, _) = callout_of(Kind::Info, "one\r\ntwo\r\n", 1..1);
        assert_eq!(text, "one\r\n\r\n> [!info] \r\n\r\ntwo\r\n");
    }

    // spec: EDIT-200, EDIT-502
    #[test]
    fn edit_200_a_selection_becomes_the_body_with_a_quote_mark_on_every_line_and_the_cursor_at_its_end() {
        use crate::callout::Kind;
        // one line, selected in part: the whole line is the body
        let (text, sel) = callout_of(Kind::Quote, "Intro\n\nsome words here\n\nafter", 8..13);
        assert_eq!(text, "Intro\n\n> [!quote] \n> some words here\n\nafter");
        assert_eq!(&text[sel.start..], "\n\nafter", "at the end of the body");
        // several lines, a blank one between; the selection starts and ends mid-line
        let (text, sel) = callout_of(Kind::Danger, "a\nb1\n\nb2\nc\n", 3..8);
        assert_eq!(text, "a\n\n> [!danger] \n> b1\n>\n> b2\n\nc\n");
        assert_eq!(&text[..sel.start], "a\n\n> [!danger] \n> b1\n>\n> b2");
        // a selection that ends at the start of a line leaves that line out
        let (text, _) = callout_of(Kind::Note, "x\ny\nz\n", 0..4);
        assert_eq!(text, "> [!note] \n> x\n> y\n\nz\n");
        // the end of the text: the cursor is at the end of the body
        let (text, sel) = callout_of(Kind::Note, "x\ny", 0..3);
        assert_eq!(text, "> [!note] \n> x\n> y\n");
        assert_eq!(sel, 18..18);
    }

    // spec: EDIT-502
    #[test]
    fn edit_502_a_selection_with_quote_lines_becomes_a_callout_with_those_one_level_deeper() {
        use crate::callout::Kind;
        // the break: in `callout`, put `> ` only before lines that do not start with `>`
        let (text, _) = callout_of(Kind::Note, "> a\n> > b\nc", 0..11);
        assert_eq!(text, "> [!note] \n> > a\n> > > b\n> c\n");
    }

    /// Apply with the selection marked in `src` by `[` and `]` (a cursor by `|`); the result in the same notation.
    fn run(cmd: Cmd, src: &str) -> String {
        let (text, sel) = parse_marks(src);
        match apply(cmd, &text, sel) {
            Some((t, s)) => show(&t, s),
            None => "<none>".to_string(),
        }
    }

    fn parse_marks(src: &str) -> (String, Range<usize>) {
        let mut text = String::new();
        let (mut a, mut b) = (None, None);
        for c in src.chars() {
            match c {
                '⟦' => a = Some(text.len()),
                '⟧' => b = Some(text.len()),
                '|' => {
                    a = Some(text.len());
                    b = Some(text.len())
                }
                c => text.push(c),
            }
        }
        (text, a.unwrap()..b.unwrap())
    }

    fn show(text: &str, sel: Range<usize>) -> String {
        if sel.is_empty() {
            format!("{}|{}", &text[..sel.start], &text[sel.start..])
        } else {
            format!("{}⟦{}⟧{}", &text[..sel.start], &text[sel.clone()], &text[sel.end..])
        }
    }

    // spec: EDIT-027
    #[test]
    fn inline_buttons_wrap_the_selection_and_unwrap_it_again() {
        assert_eq!(run(Cmd::Bold, "a ⟦word⟧ b"), "a **⟦word⟧** b");
        assert_eq!(run(Cmd::Bold, "a **⟦word⟧** b"), "a ⟦word⟧ b", "markers around the selection");
        assert_eq!(run(Cmd::Bold, "a ⟦**word**⟧ b"), "a ⟦word⟧ b", "markers inside the selection");
        assert_eq!(run(Cmd::Strike, "⟦x⟧"), "~~⟦x⟧~~");
        assert_eq!(run(Cmd::Highlight, "⟦x⟧"), "==⟦x⟧==");
        assert_eq!(run(Cmd::Code, "⟦x⟧"), "`⟦x⟧`");
        assert_eq!(run(Cmd::WikiLink, "⟦Note⟧"), "[[⟦Note⟧]]");
        assert_eq!(run(Cmd::WikiLink, "[[⟦Note⟧]]"), "⟦Note⟧");
        assert_eq!(run(Cmd::Italic, "⟦é ü⟧"), "*⟦é ü⟧*");
    }

    // spec: EDIT-027
    #[test]
    fn with_no_selection_the_markers_go_in_with_the_cursor_between_and_come_out_when_empty() {
        assert_eq!(run(Cmd::Bold, "a |b"), "a **|**b");
        assert_eq!(run(Cmd::Italic, "a |"), "a *|*");
        assert_eq!(run(Cmd::Code, "|"), "`|`");
        assert_eq!(run(Cmd::Bold, "a **|** b"), "a | b", "an empty pair is taken off");
        assert_eq!(run(Cmd::WikiLink, "|"), "[[|]]");
    }

    // spec: EDIT-119
    #[test]
    fn a_style_key_at_the_end_of_its_span_leaves_it_for_every_inline_style() {
        for (cmd, m) in [(Cmd::Bold, "**"), (Cmd::Italic, "*"), (Cmd::Strike, "~~"), (Cmd::Highlight, "=="), (Cmd::Code, "`")] {
            assert_eq!(run(cmd, &format!("a {m}word|{m} b")), format!("a {m}word{m}| b"), "{m}: the cursor goes behind the closing marker");
            assert_eq!(run(cmd, &format!("a {m}|{m} b")), "a | b", "{m}: an empty pair is taken off");
            assert_eq!(run(cmd, &format!("{m}x{m} y| z")), format!("{m}x{m} y{m}|{m} z"), "{m}: after a finished span a new pair opens");
            assert_eq!(run(cmd, &format!("{m}wo|rd{m}")), format!("{m}wo{m}|{m}rd{m}"), "{m}: inside the span, not at its end, nothing is left");
            assert_eq!(run(cmd, &format!("a| {m}word{m}")), format!("a{m}|{m} {m}word{m}"), "{m}: before the opening marker of a later span a pair opens");
        }
    }

    // spec: EDIT-119
    #[test]
    fn style_keys_nest_and_only_the_same_style_leaves() {
        assert_eq!(run(Cmd::Italic, "**bold|**"), "**bold*|***", "italic inside bold opens");
        assert_eq!(run(Cmd::Italic, "**bold *it|***"), "**bold *it*|**", "italic leaves italic");
        assert_eq!(run(Cmd::Bold, "**bold *it*|**"), "**bold *it***|", "and bold leaves bold");
        assert_eq!(run(Cmd::Bold, "**bold *it|***"), "**bold *it***|", "the outer key leaves the inner span too");
        assert_eq!(run(Cmd::Italic, "***x|***"), "***x***|", "`***` is italic around bold: the italic is the outer span and leaves both");
        assert_eq!(run(Cmd::Bold, "***x|***"), "***x**|*", "bold is the inner span and leaves alone");
        assert_eq!(run(Cmd::Strike, "**x|**"), "**x~~|~~**", "another style opens a pair inside bold");
        assert_eq!(run(Cmd::Bold, "~~x|~~"), "~~x**|**~~");
        assert_eq!(run(Cmd::Italic, "**|**"), "***|***", "an empty bold pair is no italic one");
    }

    // spec: EDIT-119
    #[test]
    fn leaving_a_span_keeps_a_selection_wrapping_and_looks_at_one_line() {
        assert_eq!(run(Cmd::Bold, "**⟦word⟧**"), "⟦word⟧", "with a selection the markers come off as before");
        assert_eq!(run(Cmd::Bold, "⟦word⟧"), "**⟦word⟧**");
        // the line before is not looked at: a marker pair does not span lines
        assert_eq!(run(Cmd::Bold, "**a\nb|**"), "**a\nb**|****");
    }

    // spec: EDIT-027
    #[test]
    fn bold_and_italic_do_not_take_each_other_apart() {
        assert_eq!(run(Cmd::Italic, "**⟦x⟧**"), "***⟦x⟧***", "italic on bold text adds");
        assert_eq!(run(Cmd::Italic, "***⟦x⟧***"), "**⟦x⟧**", "italic off keeps bold");
        assert_eq!(run(Cmd::Bold, "***⟦x⟧***"), "*⟦x⟧*", "bold off keeps italic");
        assert_eq!(run(Cmd::Bold, "*⟦x⟧*"), "***⟦x⟧***");
        assert_eq!(run(Cmd::Italic, "*⟦x⟧*"), "⟦x⟧");
        assert_eq!(run(Cmd::Italic, "⟦***x***⟧"), "⟦**x**⟧");
    }

    // spec: EDIT-027
    #[test]
    fn a_selection_over_several_lines_is_wrapped_line_by_line_without_the_list_markers() {
        assert_eq!(run(Cmd::Bold, "⟦- one\n- two\n> three⟧"), "- **⟦one**\n- **two**\n> **three⟧**");
        assert_eq!(run(Cmd::Bold, "- ⟦**one**\n- **two**⟧"), "- ⟦one\n- two⟧");
        // one line done and the other not: the missing one gets it
        assert_eq!(run(Cmd::Bold, "⟦**a**\nb⟧"), "⟦**a**\n**b⟧**", "the selection is the text inside the markers");
        assert_eq!(run(Cmd::Bold, "⟦ spaced \n⟧x"), " **⟦spaced⟧** \nx", "blanks at the edges stay outside the markers");
    }

    // spec: EDIT-027
    #[test]
    fn heading_buttons_set_replace_and_toggle_off() {
        assert_eq!(run(Cmd::Heading(2), "ab|c"), "## ab|c");
        assert_eq!(run(Cmd::Heading(3), "## ab|c"), "### ab|c", "another level replaces");
        assert_eq!(run(Cmd::Heading(2), "## ab|c"), "ab|c", "the same level toggles off");
        assert_eq!(run(Cmd::Heading(0), "### ab|c"), "ab|c", "normal text");
        assert_eq!(run(Cmd::Heading(0), "ab|c"), "ab|c");
        assert_eq!(run(Cmd::Heading(1), "- ab|c"), "# ab|c", "a list marker is replaced");
        assert_eq!(run(Cmd::Heading(1), "> ab|c"), "> # ab|c", "inside a quote");
        assert_eq!(run(Cmd::Heading(1), "|"), "# |");
        assert_eq!(run(Cmd::Heading(6), "⟦a\nb⟧"), "⟦###### a\n###### b⟧");
        assert_eq!(run(Cmd::Heading(9), "a|"), "###### a|", "levels above 6 are 6");
        assert_eq!(run(Cmd::Heading(0), "- a|"), "- a|", "normal text leaves a list alone");
    }

    // spec: EDIT-027
    #[test]
    fn list_buttons_apply_to_every_line_touched_and_toggle_off() {
        assert_eq!(run(Cmd::Bullet, "a|b\nc"), "- a|b\nc");
        assert_eq!(run(Cmd::Bullet, "a⟦b\nc⟧"), "⟦- ab\n- c⟧", "the selection becomes the lines");
        assert_eq!(run(Cmd::Bullet, "⟦- a\n- b⟧"), "⟦a\nb⟧");
        assert_eq!(run(Cmd::Bullet, "⟦- a\nb⟧"), "⟦- a\n- b⟧", "mixed: all get it");
        assert_eq!(run(Cmd::Numbered, "⟦a\nb\n\nc⟧"), "⟦1. a\n2. b\n\n3. c⟧", "blank lines in a selection stay blank");
        assert_eq!(run(Cmd::Numbered, "⟦1. a\n2. b⟧"), "⟦a\nb⟧");
        assert_eq!(run(Cmd::Numbered, "⟦- a\n- b⟧"), "⟦1. a\n2. b⟧");
        assert_eq!(run(Cmd::Task, "⟦a\n- [x] b⟧"), "⟦- [ ] a\n- [x] b⟧", "a ticked task stays ticked");
        assert_eq!(run(Cmd::Task, "⟦- [ ] a\n- [x] b⟧"), "⟦a\nb⟧");
        assert_eq!(run(Cmd::Task, "  - a|"), "  - [ ] a|", "indentation stays");
        assert_eq!(run(Cmd::Bullet, "  1. a|"), "  - a|");
        assert_eq!(run(Cmd::Bullet, "|"), "- |");
    }

    // spec: EDIT-027
    #[test]
    fn a_selection_ending_at_the_start_of_a_line_does_not_touch_that_line() {
        assert_eq!(run(Cmd::Quote, "⟦a\n⟧b"), "⟦> a⟧\nb");
        assert_eq!(run(Cmd::Quote, "⟦a\nb⟧"), "⟦> a\n> b⟧");
    }

    // spec: EDIT-027
    #[test]
    fn quote_adds_a_level_to_lines_without_one_and_takes_the_outer_level_off() {
        assert_eq!(run(Cmd::Quote, "a|b"), "> a|b");
        assert_eq!(run(Cmd::Quote, "> a|b"), "a|b");
        assert_eq!(run(Cmd::Quote, "> > a|b"), "> a|b");
        assert_eq!(run(Cmd::Quote, "⟦> a\nb⟧"), "⟦> a\n> b⟧");
        assert_eq!(run(Cmd::Quote, "- a|"), "> - a|");
    }

    // spec: EDIT-027
    #[test]
    fn lines_in_fenced_code_are_left_alone_by_the_line_buttons() {
        assert_eq!(run(Cmd::Bullet, "```\na|\n```"), "<none>");
        assert_eq!(run(Cmd::Bold, "```\n⟦a⟧\n```"), "<none>");
        assert_eq!(run(Cmd::Bullet, "⟦a\n```\nb\n```⟧"), "⟦- a\n```\nb\n```⟧");
    }

    // spec: EDIT-027
    #[test]
    fn code_block_fences_the_lines_and_toggles() {
        assert_eq!(run(Cmd::CodeBlock, "x\n⟦a\nb⟧\ny"), "x\n```\n⟦a\nb⟧\n```\ny");
        assert_eq!(run(Cmd::CodeBlock, "x\n```\n⟦a⟧\n```\ny"), "x\n⟦a⟧\ny");
        assert_eq!(run(Cmd::CodeBlock, "|"), "```\n|\n```");
        assert_eq!(run(Cmd::CodeBlock, "ab|c"), "abc\n```\n|\n```");
    }

    // spec: EDIT-027
    #[test]
    fn rule_and_table_are_blocks_of_their_own_after_the_line() {
        assert_eq!(run(Cmd::Rule, "a|b\nc"), "ab\n\n---\n|c");
        assert_eq!(run(Cmd::Rule, "ab|"), "ab\n\n---\n|");
        assert_eq!(run(Cmd::Rule, "|\nc"), "---\n|c");
        let (t, s) = apply(Cmd::Table, "intro", 5..5).unwrap();
        assert_eq!(t, "intro\n\n| Column 1 | Column 2 |\n| --- | --- |\n|  |  |\n|  |  |\n");
        assert_eq!(&t[s], "Column 1", "the first header cell is selected");
        let tables = crate::table::find_tables(&t);
        assert_eq!(tables.len(), 1, "the table is a table to Shale");
        assert_eq!((tables[0].table.header.len(), tables[0].table.rows.len()), (2, 2));
    }

    // spec: EDIT-066
    #[test]
    fn the_page_break_is_a_marker_line_of_its_own_after_the_line() {
        let m = r#"<div style="page-break-after: always;"></div>"#;
        assert_eq!(run(Cmd::PageBreak, "a|b\nc"), format!("ab\n\n{m}\n|c"));
        assert_eq!(run(Cmd::PageBreak, "ab|"), format!("ab\n\n{m}\n|"));
        assert_eq!(run(Cmd::PageBreak, "|\nc"), format!("{m}\n|c"));
        let (t, _) = apply(Cmd::PageBreak, "intro", 5..5).unwrap();
        assert_eq!(crate::markdown::page_break_lines(&t), vec![2], "Shale reads what it wrote as a page break");
        assert!(!works_in_a_cell(Cmd::PageBreak));
        assert!(!is_on(Cmd::PageBreak, &t, 7..7));
    }

    // spec: EDIT-027
    #[test]
    fn links_wrap_the_selection_and_the_embed_starts_the_file_picker() {
        assert_eq!(run(Cmd::WebLink, "⟦text⟧"), "[text](⟦url⟧)");
        assert_eq!(run(Cmd::WebLink, "|"), "[](⟦url⟧)");
        assert_eq!(run(Cmd::WebLink, "⟦https://example.com⟧"), "[|](https://example.com)");
        assert_eq!(run(Cmd::WebLink, "⟦[text](https://x.y)⟧"), "⟦text⟧");
        assert_eq!(run(Cmd::WebLink, "⟦a\nb⟧"), "<none>");
        assert_eq!(run(Cmd::Embed, "a|"), "a[!|");
        assert_eq!(run(Cmd::Embed, "a⟦b⟧c"), "ab[!|c", "inserted after the selection");
    }

    // spec: EDIT-028
    #[test]
    fn a_highlight_colour_wraps_in_a_mark_and_a_font_colour_in_a_span() {
        let y = Some([255, 255, 0]);
        assert_eq!(run(Cmd::HighlightColour(y), "a ⟦word⟧"), "a <mark style=\"background: #FFFF00;\">⟦word⟧</mark>");
        assert_eq!(run(Cmd::FontColour(Some([255, 0, 0])), "⟦w⟧"), "<span style=\"color: #FF0000;\">⟦w⟧</span>");
        assert_eq!(run(Cmd::HighlightColour(y), "|"), "<mark style=\"background: #FFFF00;\">|</mark>");
        assert_eq!(run(Cmd::HighlightColour(None), "|"), "<none>");
        // each line of a selection gets its own pair (tags do not span lines)
        assert_eq!(run(Cmd::FontColour(Some([0, 0, 255])), "⟦a\nb⟧"), "<span style=\"color: #0000FF;\">⟦a</span>\n<span style=\"color: #0000FF;\">b⟧</span>");
    }

    // spec: EDIT-028
    #[test]
    fn a_colour_on_coloured_text_replaces_the_colour_instead_of_nesting() {
        let g = Some([0x39, 0xff, 0x14]);
        let m = |c: &str, t: &str| format!("<mark style=\"background: {c};\">{t}</mark>");
        assert_eq!(run(Cmd::HighlightColour(g), &m("#FFFF00", "⟦word⟧")), m("#39FF14", "⟦word⟧"), "the text of a mark selected");
        assert_eq!(run(Cmd::HighlightColour(g), &m("#FFFF00", "wo|rd")), m("#39FF14", "⟦word⟧"), "a cursor in a mark recolours the whole mark");
        assert_eq!(run(Cmd::HighlightColour(g), "<mark style='background:#ff0'>⟦word⟧</mark>"), m("#39FF14", "⟦word⟧"), "a tolerant tag is read and the canonical one written");
        // a part of the mark: the mark is split in three
        assert_eq!(run(Cmd::HighlightColour(g), &m("#FFFF00", "a⟦b⟧c")), format!("{}{}{}", m("#FFFF00", "a"), m("#39FF14", "⟦b⟧"), m("#FFFF00", "c")));
        // the whole mark with its tags selected
        assert_eq!(run(Cmd::HighlightColour(g), &format!("⟦{}⟧", m("#FFFF00", "word"))), m("#39FF14", "⟦word⟧"));
        // text with two marks in it: one mark round all, no nesting
        assert_eq!(run(Cmd::HighlightColour(g), &format!("⟦{} and {}⟧", m("#111111", "a"), m("#222222", "b"))), m("#39FF14", "⟦a and b⟧"));
        // a selection that cuts into a mark grows over the whole mark
        assert_eq!(run(Cmd::HighlightColour(g), "x ⟦y <mark style=\"background: #FFFF00;\">a⟧b</mark>"), format!("x {}", m("#39FF14", "⟦y ab⟧")));
    }

    // spec: EDIT-028
    #[test]
    fn no_highlight_takes_off_the_mark_and_the_plain_highlight() {
        let m = |t: &str| format!("<mark style=\"background: #FFFF00;\">{t}</mark>");
        assert_eq!(run(Cmd::HighlightColour(None), &m("⟦word⟧")), "⟦word⟧");
        assert_eq!(run(Cmd::HighlightColour(None), &m("wo|rd")), "⟦word⟧", "the cursor's mark");
        assert_eq!(run(Cmd::HighlightColour(None), "a ==⟦word⟧== b"), "a ⟦word⟧ b");
        assert_eq!(run(Cmd::HighlightColour(None), "⟦==word==⟧"), "⟦word⟧");
        assert_eq!(run(Cmd::HighlightColour(None), &m("a⟦b⟧c")), format!("{}⟦b⟧{}", m("a"), m("c")));
        assert_eq!(run(Cmd::HighlightColour(Some([255, 0, 255])), "==⟦word⟧=="), "<mark style=\"background: #FF00FF;\">⟦word⟧</mark>", "a colour replaces the plain highlight");
        assert_eq!(run(Cmd::HighlightColour(None), "⟦plain⟧"), "<none>", "nothing to take off");
        // a span inside the mark is not cut in two: the mark ends and starts around it
        let src = "<mark style=\"background: #FFFF00;\"><span style=\"color: #FF0000;\">a⟦b⟧c</span></mark>";
        let (t, _) = apply(Cmd::HighlightColour(None), &parse_marks(src).0, parse_marks(src).1).unwrap();
        assert_eq!(t, "<span style=\"color: #FF0000;\">abc</span>");
    }

    // spec: EDIT-028, EDIT-029
    #[test]
    fn mark_and_span_nest_properly_and_never_cross() {
        let src = "<mark style=\"background: #FFFF00;\">ab</mark>";
        let at = src.find("ab").unwrap();
        let (t, _) = apply(Cmd::FontColour(Some([255, 0, 0])), src, at..at + 1).unwrap();
        assert!(colour_tags::find(&t).len() == 2 && t.contains("</span>b</mark>"), "{t}");
        // a span cut by the end of the selection: the mark grows over the whole span
        let src = "a <span style=\"color: #FF0000;\">b c</span> d";
        let (t, _) = apply(Cmd::HighlightColour(Some([255, 255, 0])), src, 0..src.find('c').unwrap() + 1).unwrap();
        let runs = colour_tags::find(&t);
        assert_eq!(runs.len(), 2, "{t}");
        let mark = runs.iter().find(|r| r.kind == Kind::Mark).unwrap();
        let font = runs.iter().find(|r| r.kind == Kind::Font).unwrap();
        assert!(mark.open.start < font.open.start && font.close.end <= mark.close.start, "properly nested: {t}");
    }

    // spec: EDIT-027
    #[test]
    fn clear_formatting_removes_markers_colours_and_the_line_markers() {
        assert_eq!(run(Cmd::Clear, "⟦**a** *b* ~~c~~ ==d== `e`⟧"), "⟦a b c d e⟧");
        assert_eq!(run(Cmd::Clear, "**⟦a⟧**"), "⟦a⟧", "markers around the selection");
        assert_eq!(run(Cmd::Clear, "⟦<span style=\"color: #FF0000;\"><mark style=\"background: #FFFF00;\">a</mark></span>⟧"), "⟦a⟧");
        assert_eq!(run(Cmd::Clear, "⟦## - [ ] a_b and _it_⟧"), "⟦a_b and it⟧", "snake_case keeps its underscore");
        assert_eq!(run(Cmd::Clear, "⟦# Title\n> - [ ] **x**⟧"), "⟦Title\nx⟧");
        assert_eq!(run(Cmd::Clear, "# a|b"), "a|b");
        assert_eq!(run(Cmd::Clear, "a|b"), "<none>");
    }

    // spec: EDIT-027
    #[test]
    fn is_on_tells_what_is_applied_at_the_cursor() {
        let on = |cmd, src: &str| {
            let (t, s) = parse_marks(src);
            is_on(cmd, &t, s)
        };
        assert!(on(Cmd::Bold, "**⟦a⟧**"));
        assert!(!on(Cmd::Bold, "⟦a⟧"));
        assert!(on(Cmd::Italic, "*⟦a⟧*"));
        assert!(!on(Cmd::Italic, "**⟦a⟧**"));
        assert!(on(Cmd::Heading(2), "## a|"));
        assert!(!on(Cmd::Heading(1), "## a|"));
        assert!(on(Cmd::Bullet, "- a|"));
        assert!(on(Cmd::Task, "- [x] a|"));
        assert!(on(Cmd::Numbered, "3. a|"));
        assert!(on(Cmd::Quote, "> a|"));
        assert!(!on(Cmd::Rule, "a|"));
    }

    // spec: EDIT-111
    #[test]
    fn an_align_button_wraps_the_paragraphs_under_the_selection_in_a_div() {
        use crate::markdown::Align::{Center, Left, Right};
        let o = "<div align=\"center\">";
        assert_eq!(run(Cmd::Align(Center), "intro\n\nab|c\nde\n\nlast"), format!("intro\n\n{o}\n\nab|c\nde\n\n</div>\n\nlast"), "the whole paragraph, the cursor stays in its text");
        assert_eq!(run(Cmd::Align(Right), "|# Title"), "<div align=\"right\">\n\n|# Title\n\n</div>");
        assert_eq!(run(Cmd::Align(Center), "⟦a\n\nb⟧\n\nc"), format!("{o}\n\n⟦a\n\nb⟧\n\n</div>\n\nc"), "two paragraphs in one wrapper");
        let (t, _) = apply(Cmd::Align(Center), "x\n\nword\n\ny", 4..4).unwrap();
        assert_eq!(crate::markdown::align_blocks(&t).len(), 1, "Shale reads what it wrote as a wrapper");
        // nothing to wrap
        assert_eq!(run(Cmd::Align(Center), "a\n|\nb"), "<none>", "a blank line");
        assert_eq!(run(Cmd::Align(Left), "a|b"), "<none>", "left is no wrapper");
        assert_eq!(run(Cmd::Align(Center), "```\nco|de\n```"), "<none>", "code");
        assert_eq!(run(Cmd::Align(Center), "---\ntitle: x|\n---\nbody"), "<none>", "the front matter");
        assert!(!works_in_a_cell(Cmd::Align(Center)));
    }

    // spec: EDIT-111
    #[test]
    fn in_a_wrapper_the_buttons_change_the_alignment_or_take_it_off() {
        use crate::markdown::Align::{Center, Left, Right};
        let c = "a\n\n<div align=\"center\">\n\nte|xt\n\n</div>\n\nb";
        assert_eq!(run(Cmd::Align(Right), c), "a\n\n<div align=\"right\">\n\nte|xt\n\n</div>\n\nb");
        assert_eq!(run(Cmd::Align(Center), c), "a\n\nte|xt\n\nb", "the same button again");
        assert_eq!(run(Cmd::Align(Left), c), "a\n\nte|xt\n\nb");
        // without the blank lines, and at the end of the note
        assert_eq!(run(Cmd::Align(Left), "<div align=\"right\">\nte|xt\n</div>"), "te|xt\n");
        assert_eq!(run(Cmd::Align(Left), "x\n<div align=\"right\">\n\nte|xt\n\n</div>"), "x\nte|xt\n");
        // the cursor on the wrapper line itself
        assert_eq!(run(Cmd::Align(Left), "<div align=\"center\">|\n\ntext\n\n</div>"), "|text\n");
        // pressed look
        let (t, sel) = parse_marks(c);
        assert!(is_on(Cmd::Align(Center), &t, sel.clone()));
        assert!(!is_on(Cmd::Align(Right), &t, sel.clone()));
        assert!(!is_on(Cmd::Align(Left), &t, sel));
        assert!(is_on(Cmd::Align(Left), &t, 0..0));
        assert!(!is_on(Cmd::Align(Center), &t, 0..0));
    }

    // spec: EDIT-027
    #[test]
    fn odd_selections_never_panic_or_split_a_character() {
        for cmd in [
            Cmd::Bold,
            Cmd::Italic,
            Cmd::Code,
            Cmd::Heading(1),
            Cmd::Bullet,
            Cmd::Quote,
            Cmd::CodeBlock,
            Cmd::Rule,
            Cmd::PageBreak,
            Cmd::Align(crate::markdown::Align::Center),
            Cmd::Align(crate::markdown::Align::Left),
            Cmd::Table,
            Cmd::WebLink,
            Cmd::WikiLink,
            Cmd::Embed,
            Cmd::Clear,
            Cmd::HighlightColour(Some([1, 2, 3])),
            Cmd::FontColour(None),
        ] {
            for text in ["", "\n", "é", "aé\r\nb\n", "<mark style=\"background: #fff\">é</mark>", "```\n"] {
                for a in 0..=text.len() + 2 {
                    for b in 0..=text.len() + 2 {
                        if let Some((t, s)) = apply(cmd, text, a..b) {
                            assert!(s.start <= s.end && s.end <= t.len() && t.is_char_boundary(s.start) && t.is_char_boundary(s.end), "{cmd:?} {text:?} {a}..{b}");
                        }
                    }
                }
            }
        }
    }

    // spec: EDIT-027, EDIT-029
    #[test]
    fn in_a_table_the_markers_go_round_each_cell_and_never_across_a_pipe() {
        let text = "| A | B |\n|---|---|\n| bar | baz |\n";
        let from = text.find("bar").unwrap();
        let to = text.find("baz").unwrap() + 3;
        let (t, sel) = apply(Cmd::FontColour(Some([240, 138, 28])), text, from..to).unwrap();
        assert_eq!(t, "| A | B |\n|---|---|\n| <span style=\"color: #F08A1C;\">bar</span> | <span style=\"color: #F08A1C;\">baz</span> |\n");
        assert_eq!(&t[sel], "bar</span> | <span style=\"color: #F08A1C;\">baz");
        let tables = crate::table::find_tables(&t);
        assert_eq!(tables[0].table.rows[0].len(), 2, "still two cells");
        // the whole table: the delimiter row is left alone, every cell gets its own markers
        let (t, _) = apply(Cmd::Bold, text, 0..text.len()).unwrap();
        assert_eq!(t, "| **A** | **B** |\n|---|---|\n| **bar** | **baz** |\n");
        // and a second press takes them off again
        let (back, _) = apply(Cmd::Bold, &t, 0..t.len()).unwrap();
        assert_eq!(back, text);
        // part of a cell
        let at = text.find("az").unwrap();
        assert_eq!(apply(Cmd::Italic, text, at..at + 2).unwrap().0, "| A | B |\n|---|---|\n| bar | b*az* |\n");
    }

    // spec: EDIT-030, EDIT-066, EDIT-111
    #[test]
    fn only_the_inline_commands_work_in_a_table_cell() {
        let inline = [Cmd::Bold, Cmd::Italic, Cmd::Strike, Cmd::Highlight, Cmd::Code, Cmd::WikiLink, Cmd::WebLink, Cmd::HighlightColour(None), Cmd::FontColour(Some([1, 2, 3])), Cmd::Clear];
        let other = [Cmd::Heading(0), Cmd::Heading(2), Cmd::Bullet, Cmd::Numbered, Cmd::Task, Cmd::Quote, Cmd::CodeBlock, Cmd::Rule, Cmd::PageBreak, Cmd::Align(crate::markdown::Align::Right), Cmd::Embed, Cmd::Table];
        assert!(inline.into_iter().all(works_in_a_cell));
        assert!(!other.into_iter().any(works_in_a_cell));
    }

    /// The command after `c`, from bold to clear. No `_`: a new command has to take its place here.
    fn next(c: Cmd) -> Option<Cmd> {
        use crate::markdown::Align;
        Some(match c {
            Cmd::Bold => Cmd::Italic,
            Cmd::Italic => Cmd::Strike,
            Cmd::Strike => Cmd::Highlight,
            Cmd::Highlight => Cmd::Code,
            Cmd::Code => Cmd::Heading(2),
            Cmd::Heading(_) => Cmd::Bullet,
            Cmd::Bullet => Cmd::Numbered,
            Cmd::Numbered => Cmd::Task,
            Cmd::Task => Cmd::Quote,
            Cmd::Quote => Cmd::CodeBlock,
            Cmd::CodeBlock => Cmd::Rule,
            Cmd::Rule => Cmd::PageBreak,
            Cmd::PageBreak => Cmd::Align(Align::Center),
            Cmd::Align(Align::Center) => Cmd::Align(Align::Left),
            Cmd::Align(_) => Cmd::WikiLink,
            Cmd::WikiLink => Cmd::WebLink,
            Cmd::WebLink => Cmd::Embed,
            Cmd::Embed => Cmd::Table,
            Cmd::Table => Cmd::Carousel,
            Cmd::Carousel => Cmd::Attendees,
            Cmd::Attendees => Cmd::Callout(crate::callout::Kind::Note),
            Cmd::Callout(_) => Cmd::HighlightColour(Some([1, 2, 3])),
            Cmd::HighlightColour(_) => Cmd::FontColour(Some([1, 2, 3])),
            Cmd::FontColour(_) => Cmd::Clear,
            Cmd::Clear => return None,
        })
    }

    fn crlf(s: &str) -> String {
        s.replace('\n', "\r\n")
    }

    /// The same text and selection in the note with CRLF line ends.
    fn crlf_out((text, sel): Out) -> Out {
        let at = |p: usize| p + text[..p].matches('\n').count();
        (crlf(&text), at(sel.start)..at(sel.end))
    }

    // spec: EDIT-503
    #[test]
    fn edit_503_every_command_writes_the_line_ending_of_the_note_and_leaves_the_other_lines() {
        // the break: any one of them writes "\n" again, or `lines` joins with '\n' without the `\r`, or `code_block` looks for "\n" only
        let notes = ["one two\nthree **four**\n\nfive\n", "intro\n\n```\ncode\n```\n", "<div align=\"center\">\n\nmid\n\n</div>\n", "> a\n> > b\n- c"];
        let mut cmd = Some(Cmd::Bold);
        while let Some(c) = cmd {
            for note in notes {
                for a in 0..=note.len() {
                    for b in a..=note.len() {
                        let windows = crlf(note);
                        let sel = crlf_out((note.to_string(), a..b)).1;
                        let unix = apply(c, note, a..b);
                        let got = apply(c, &windows, sel);
                        assert_eq!(got, unix.clone().map(crlf_out), "{c:?} {note:?} {a}..{b}");
                        // pressed again (a toggle takes its own off)
                        if let (Some((u, us)), Some((w, ws))) = (unix, got) {
                            assert_eq!(apply(c, &w, ws), apply(c, &u, us).map(crlf_out), "{c:?} twice on {note:?} {a}..{b}");
                        }
                    }
                }
            }
            cmd = next(c);
        }
    }

    // spec: EDIT-503
    #[test]
    fn edit_503_in_a_note_with_both_line_endings_the_untouched_lines_keep_theirs() {
        // the break: join the touched lines with "\n", or give the cursor's line the note's ending in `block_after` or `callout`
        let note = "a\nb\r\nc\n";
        assert_eq!(apply(Cmd::Bullet, note, 0..3).unwrap().0, "- a\n- b\r\nc\n");
        assert_eq!(apply(Cmd::Rule, note, 0..0).unwrap().0, "a\n\r\n---\r\nb\r\nc\n");
        assert_eq!(apply(Cmd::Callout(crate::callout::Kind::Note), note, 0..0).unwrap().0, "a\n\r\n> [!note] \r\n\r\nb\r\nc\n");
        // a place between `\r` and `\n` counts as the end of the line
        assert_eq!(apply(Cmd::Embed, "a\r\nb", 2..2).unwrap().0, "a[!\r\nb");
    }
}
