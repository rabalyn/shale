//! The raw HTML of a note's text, as Goldmark reads it, and what in it would hide the rest of the page (SITE-103, #1462).
//!
//! Hugo builds the Markdown of a page with Goldmark and `unsafe = true`, so the raw HTML of a note stays on the page. Two
//! things follow, and both lose words without a word: Goldmark reads **no Markdown inside an HTML block**, and a browser
//! reads everything after a tag it never sees closed (`<!--`, `<script>`, `<style>`, `<textarea>`, an `<svg>`...) as that
//! tag's content, which is not page text. This module does the two jobs they need, once:
//!
//! 1. [`analyse`] finds the HTML blocks of CommonMark 0.31 (types 1 to 7, also in quotes and list items, type 7 not
//!    interrupting a paragraph) with `pulldown-cmark`, which reads the same blocks as Goldmark (the HTML block examples of the
//!    specification, which both parsers pass, were run through Hugo for this), and the tags and the text-only places inside raw
//!    HTML, so that a caller knows where Markdown is read and where it is not.
//! 2. [`fix_unclosed`] escapes an opener that is never closed, so the opener shows as characters and the text below it is an ordinary
//!    part of the page. After that change the text below may be Markdown that was in a block
//!    before, and may hold another such opener, so it works in rounds until nothing changes; a round is linear, the rounds are
//!    few, and a hostile note with 20000 openers is done in two.
//!
//! One difference between the two parsers is made up for: the end condition of an HTML block of type 1 is any of `</pre>`,
//! `</script>`, `</style>`, `</textarea>` in any case (CommonMark, Goldmark), while `pulldown-cmark` takes only the one that
//! fits the opener, in lower case. The text pulldown reads has those end tags in lower case, and a block's end is judged here.

use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// The most rounds of [`fix_unclosed`]: a round that finds nothing ends it earlier; what is still found after the last one is
/// written as text without looking again.
const ROUNDS: usize = 5;

/// How many bytes of tags the scan may read for each byte of the text: a note made of tags that never end could make every one
/// read to the end of its block. When it is used up, a tag counts as one that does not end (and is written as text).
const STEPS_PER_BYTE: usize = 16;

/// Elements whose content a browser reads as text, not as page: it ends at its end tag, so a start tag without one swallows the
/// rest of the page. `plaintext` has no end tag at all.
const TEXT_ELEMENTS: &[&str] = &["script", "style", "textarea", "title", "xmp", "iframe", "noembed", "noframes", "noscript", "plaintext"];

/// Elements whose content is parsed, but is not shown (or is shown as something else) while the element is open, so a start
/// tag without an end tag hides what follows: the fallback of a `<video>`, `<audio>`, `<canvas>`, `<object>`, `<progress>` and `<meter>`,
/// the inert content of a `<template>`, the text that a `<select>` or `<datalist>` does not show, a `<dialog>` that is not open, a
/// `<details>` that is folded, and the text directly in an `<svg>` or `<math>`.
const CONTAINERS: &[&str] = &["template", "select", "datalist", "object", "video", "audio", "canvas", "progress", "meter", "dialog", "details", "svg", "math"];

/// The names of the HTML blocks of type 6 (CommonMark 0.31.2).
const TYPE_6: &[&str] = &[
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

/// One HTML block of a text (CommonMark 0.31, types 1 to 7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HtmlBlock {
    /// from the `<` of its first line to the end of its last line
    pub range: Range<usize>,
    /// 1 `<script`, `<pre`, `<style`, `<textarea`; 2 `<!--`; 3 `<?`; 4 `<!X`; 5 `<![CDATA[`; 6 a tag of the list of CommonMark; 7 any other complete tag
    pub kind: u8,
    /// types 1 to 5: a line of the block meets the end condition of its type; 6 and 7 end at a blank line, so they are always closed
    pub closed: bool,
    /// the lines of the block, each without the `> ` of a quote or the indent of a list item
    lines: Vec<Range<usize>>,
}

/// A `<` that is to be written as `&lt;`, and how the page names it: `<script>`, `<!--`, `<div`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// where the `<` is, in the text that was looked at
    pub at: usize,
    pub tag: String,
}

/// A tag as a browser reads it (SITE-107): its text without the marks of quotes and list items that stand in front of the lines of a tag over several
/// lines, and where each line of it stands in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagText {
    /// where the tag starts in the text
    pub start: usize,
    /// the tag from its `<` to its `>`
    pub joined: String,
    /// for each line of it: where it starts in `joined`, where it starts in the text, and its length
    parts: Vec<(usize, usize, usize)>,
}

impl TagText {
    /// Where the bytes `r` of `joined` stand in the text: one range for each line they cover, so that nothing of a mark in front of a line is in them.
    pub fn places(&self, r: Range<usize>) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        for &(j, t, len) in &self.parts {
            let (from, to) = (r.start.max(j), r.end.min(j + len));
            if from < to {
                out.push(t + (from - j)..t + (to - j));
            }
        }
        out
    }
}

/// What a look at a text finds. All ranges are in the text that was looked at.
#[derive(Debug, Default)]
pub struct Raw {
    /// the HTML blocks, in order
    pub blocks: Vec<HtmlBlock>,
    /// every tag of raw HTML (block and inline), with its attributes: no Markdown is read in it
    pub tags: Vec<Range<usize>>,
    /// the same tags as a browser reads them, with their text and where its parts stand (SITE-107), sorted by where they start
    pub texts: Vec<TagText>,
    /// text that is not Markdown and not page: the content of `<script>`, `<style>`, `<textarea>`... up to their end tag, comments and the other declarations; nothing of a note is changed there
    pub literal: Vec<Range<usize>>,
    /// code (a span, a fence, an indented block): an opener there is characters already
    pub code: Vec<Range<usize>>,
    /// the links in angle brackets (`<https://example.org>`, `<file:///x>`): where each one is and its address (SITE-107)
    pub autolinks: Vec<(Range<usize>, String)>,
    /// the link reference definitions that count (`[r]: address "title"`, also in a quote or a list item, with the address on the next line): where the address
    /// and the title stand, after the `:`, and the address (SITE-107)
    pub definitions: Vec<(Range<usize>, String)>,
    /// what would hide the text below it
    pub problems: Vec<Problem>,
    /// the work of the scan of tags, in bytes read (the test of the linear bound)
    #[cfg(test)]
    pub steps: usize,
}

fn in_ranges(ranges: &[Range<usize>], pos: usize) -> bool {
    let at = ranges.partition_point(|r| r.end <= pos);
    ranges.get(at).is_some_and(|r| r.start <= pos)
}

impl Raw {
    /// The HTML block that holds `pos`.
    pub fn block_at(&self, pos: usize) -> Option<&HtmlBlock> {
        let at = self.blocks.partition_point(|b| b.range.end <= pos);
        self.blocks.get(at).filter(|b| b.range.start <= pos)
    }

    /// The tag (with its attributes) that holds `pos`.
    pub fn tag_at(&self, pos: usize) -> Option<&Range<usize>> {
        let at = self.tags.partition_point(|r| r.end <= pos);
        self.tags.get(at).filter(|r| r.start <= pos)
    }

    pub fn in_literal(&self, pos: usize) -> bool {
        in_ranges(&self.literal, pos)
    }

    /// Whether `pos` is in raw HTML where no Markdown is read: an HTML block, a tag, or a text-only place.
    pub fn is_raw(&self, pos: usize) -> bool {
        self.block_at(pos).is_some() || self.tag_at(pos).is_some() || self.in_literal(pos)
    }
}

/// A copy of `text` for `pulldown-cmark` to read, in which every byte stays where it was: the four end tags of a block of type 1
/// (`</script>`, `</pre>`, `</style>`, `</textarea>`) are in lower case, because pulldown looks for the one that fits the opener, in
/// lower case, while the end of the block is any of them in any case (CommonMark, Goldmark; it is judged here); and what Shale
/// reads as math (`mask`) is blanked, as Goldmark's math reads it before any HTML.
fn copy_for_parser(text: &str, mask: &[Range<usize>]) -> String {
    let mut bytes = text.as_bytes().to_vec();
    let lower = text.to_ascii_lowercase();
    for end in ["</script>", "</pre>", "</style>", "</textarea>"] {
        for (at, _) in lower.match_indices(end) {
            bytes[at..at + end.len()].copy_from_slice(end.as_bytes());
        }
    }
    for r in mask {
        for b in bytes.get_mut(r.clone()).into_iter().flatten() {
            if *b != b'\n' && *b != b'\r' {
                *b = b' ';
            }
        }
    }
    String::from_utf8(bytes).unwrap_or_default()
}

/// What pulldown reads: the HTML blocks, the inline raw HTML (the lines of each tag), the code and the links in angle brackets, by place.
struct Parsed {
    blocks: Vec<HtmlBlock>,
    inline: Vec<Vec<Range<usize>>>,
    code: Vec<Range<usize>>,
    autolinks: Vec<(Range<usize>, String)>,
    definitions: Vec<(Range<usize>, String)>,
}

fn parse(text: &str, mask: &[Range<usize>]) -> Parsed {
    let copy = copy_for_parser(text, mask);
    let options = Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES | Options::ENABLE_DEFINITION_LIST;
    let mut found = Parsed { blocks: Vec::new(), inline: Vec::new(), code: Vec::new(), autolinks: Vec::new(), definitions: Vec::new() };
    let mut open: Option<Vec<Range<usize>>> = None;
    let parser = Parser::new_ext(&copy, options);
    for (_, d) in parser.reference_definitions().iter() {
        let span = copy.get(d.span.clone()).unwrap_or("");
        if let Some(after) = after_label(span) {
            found.definitions.push((d.span.start + after..d.span.start + span.trim_end().len().max(after), d.dest.to_string()));
        }
    }
    // (the parser keeps them in a map, in no order)
    found.definitions.sort_by_key(|(range, _)| range.start);
    for (event, range) in parser.into_offset_iter() {
        match event {
            Event::Start(Tag::HtmlBlock) => open = Some(Vec::new()),
            Event::Html(_) => open.iter_mut().for_each(|lines| lines.push(range.clone())),
            Event::End(TagEnd::HtmlBlock) => found.blocks.extend(open.take().and_then(|lines| make_block(text, lines))),
            Event::InlineHtml(shown) => found.inline.push(inline_pieces(&copy, range, &shown)),
            Event::Start(Tag::Link { link_type: LinkType::Autolink, dest_url, .. }) => found.autolinks.push((range, dest_url.to_string())),
            Event::Code(_) | Event::Start(Tag::CodeBlock(_)) => found.code.push(range),
            _ => {}
        }
    }
    found
}

/// Where the address of the link reference definition `span` (`[label]: address`) may start: after the `:` that follows the first `]` without a `\` before it.
fn after_label(span: &str) -> Option<usize> {
    let b = span.as_bytes();
    let mut i = 0;
    while i < b.len() && b[i] != b']' {
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    (b.get(i + 1) == Some(&b':')).then_some(i + 2)
}

/// The lines of an inline tag as a browser reads them: what `pulldown-cmark` gives for the tag has the marks of quotes and list items taken off the
/// front of its lines, the range of the event has not. Each line of the one is the end of a line of the other; one that is not gives the lines of the
/// range. A piece is never more than one line, so that an edit of a tag over several lines keeps its line breaks (SITE-107, PDF-051).
fn inline_pieces(copy: &str, range: Range<usize>, shown: &str) -> Vec<Range<usize>> {
    let Some(source) = copy.get(range.clone()) else { return vec![range] };
    let by_line = || {
        let mut at = range.start;
        let mut pieces = Vec::new();
        for line in source.split_inclusive('\n') {
            pieces.push(at..at + line.len());
            at += line.len();
        }
        pieces
    };
    if source == shown {
        return by_line();
    }
    let mut pieces = Vec::new();
    let mut at = range.start;
    let (mut from_text, mut from_shown) = (source.split_inclusive('\n'), shown.split_inclusive('\n'));
    loop {
        match (from_text.next(), from_shown.next()) {
            (Some(line), Some(kept)) if line.ends_with(kept) => {
                pieces.push(at + line.len() - kept.len()..at + line.len());
                at += line.len();
            }
            (None, None) => return pieces,
            _ => return by_line(),
        }
    }
}

fn make_block(text: &str, lines: Vec<Range<usize>>) -> Option<HtmlBlock> {
    let (first, last) = (lines.first()?, lines.last()?);
    let end = text.get(..last.end)?.trim_end_matches(['\n', '\r']).len().max(first.start);
    let kind = block_kind(text.get(first.clone())?);
    let closed = kind >= 6 || lines.iter().any(|l| ends_block(kind, text.get(l.clone()).unwrap_or("")));
    Some(HtmlBlock { range: first.start..end, kind, closed, lines })
}

/// The type (1 to 7) of the HTML block that starts with `head`, the text of its first line from the `<`.
fn block_kind(head: &str) -> u8 {
    let low = head.to_ascii_lowercase();
    let named = |name: &str| low.strip_prefix(name).is_some_and(|r| r.is_empty() || r.starts_with(|c: char| c.is_ascii_whitespace() || c == '>'));
    if ["<script", "<pre", "<style", "<textarea"].iter().any(|n| named(n)) {
        1
    } else if low.starts_with("<!--") {
        2
    } else if low.starts_with("<?") {
        3
    } else if low.starts_with("<![cdata[") {
        5
    } else if low.starts_with("<!") && low.as_bytes().get(2).is_some_and(u8::is_ascii_alphabetic) {
        4
    } else if is_type_6(&low) {
        6
    } else {
        7
    }
}

fn is_type_6(low: &str) -> bool {
    let rest = low.strip_prefix('<').unwrap_or("");
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
    let (name, after) = rest.split_at(end);
    TYPE_6.contains(&name) && (after.is_empty() || after.starts_with(|c: char| c.is_ascii_whitespace() || c == '>') || after.starts_with("/>"))
}

/// Whether `line` meets the end condition of an HTML block of `kind` (1 to 5, CommonMark 0.31.2): any of the four end tags in
/// any case for type 1.
fn ends_block(kind: u8, line: &str) -> bool {
    match kind {
        1 => {
            let low = line.to_ascii_lowercase();
            ["</script>", "</pre>", "</style>", "</textarea>"].iter().any(|t| low.contains(t))
        }
        2 => line.contains("-->"),
        3 => line.contains("?>"),
        4 => line.contains('>'),
        5 => line.contains("]]>"),
        _ => true,
    }
}

/// How a block of type 1 to 5 that is never closed is named in a warning.
fn opener_name(head: &str, kind: u8) -> String {
    match kind {
        1 => {
            let name: String = head.chars().skip(1).take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_ascii_lowercase();
            format!("<{name}>")
        }
        2 => "<!--".into(),
        3 => "<?".into(),
        4 => "<!".into(),
        _ => "<![CDATA[".into(),
    }
}

/// A piece of text that the scan of tags reads as one: the lines of a block (without the prefix of their quote or item) or one
/// inline tag. `map` has, for each piece, where it starts in `joined` and in the text.
struct Seg {
    joined: String,
    map: Vec<(usize, usize)>,
}

impl Seg {
    fn new(text: &str, pieces: &[Range<usize>]) -> Seg {
        let mut joined = String::new();
        let mut map = Vec::with_capacity(pieces.len());
        for p in pieces {
            map.push((joined.len(), p.start));
            joined.push_str(text.get(p.clone()).unwrap_or(""));
        }
        Seg { joined, map }
    }

    /// The place in the text of a place in `joined`.
    fn at(&self, off: usize) -> usize {
        let i = self.map.partition_point(|m| m.0 <= off).saturating_sub(1);
        self.map.get(i).map_or(off, |m| m.1 + (off - m.0))
    }

    /// The tag at `from..to` of `joined`, as a browser reads it.
    fn tag_text(&self, from: usize, to: usize) -> TagText {
        let mut parts = Vec::new();
        let first = self.map.partition_point(|m| m.0 <= from).saturating_sub(1);
        for i in first..self.map.len() {
            let (j, t) = self.map[i];
            if j >= to {
                break;
            }
            let stop = self.map.get(i + 1).map_or(self.joined.len(), |m| m.0);
            let (a, b) = (from.max(j), to.min(stop));
            if a < b {
                parts.push((a - from, t + (a - j), b - a));
            }
        }
        TagText { start: self.at(from), joined: self.joined.get(from..to).unwrap_or("").to_string(), parts }
    }

    /// The range in the text of a range of `joined`.
    fn span(&self, r: Range<usize>) -> Range<usize> {
        let last = r.end.max(r.start + 1) - 1;
        self.at(r.start)..self.at(last) + 1
    }
}

/// What a tag at a place is.
enum Tagged {
    /// a `<` that starts no tag (`a < b`)
    NotATag,
    /// a tag that has no `>` before the text ends (or an attribute quote that is never closed): its lower-case name
    Unterminated(String),
    /// a tag: its name in lower case, where it ends (after the `>`), whether it is an end tag, whether it ends with `/>`
    Tag { name: String, end: usize, closing: bool, self_closing: bool },
}

/// Read the tag at `at` (a `<`) of `s`, as a browser does: a quoted attribute value may hold `>`. `budget` is the work that is
/// left (bytes); when it is used up the tag is one that does not end.
fn parse_tag(s: &str, at: usize, budget: &mut usize) -> Tagged {
    let b = s.as_bytes();
    let mut i = at + 1;
    let closing = b.get(i) == Some(&b'/');
    i += usize::from(closing);
    if !b.get(i).is_some_and(u8::is_ascii_alphabetic) {
        return Tagged::NotATag;
    }
    let name_start = i;
    while i < b.len() && *budget > 0 && !(b[i].is_ascii_whitespace() || b[i] == b'/' || b[i] == b'>') {
        i += 1;
        *budget -= 1;
    }
    let name = s.get(name_start..i).unwrap_or("").to_ascii_lowercase();
    let mut slash = false;
    loop {
        if *budget == 0 || i >= b.len() {
            return Tagged::Unterminated(name);
        }
        *budget -= 1;
        match b[i] {
            b'>' => return Tagged::Tag { name, end: i + 1, closing, self_closing: slash },
            b'/' => slash = true,
            c if c.is_ascii_whitespace() => {}
            _ => {
                slash = false;
                while i < b.len() && !(b[i].is_ascii_whitespace() || matches!(b[i], b'/' | b'>' | b'=')) {
                    i += 1;
                    *budget = budget.saturating_sub(1);
                }
                i = skip_blanks(b, i);
                if b.get(i) == Some(&b'=') {
                    match skip_value(s, skip_blanks(b, i + 1), budget) {
                        Some(next) => i = next,
                        None => return Tagged::Unterminated(name),
                    }
                }
                continue;
            }
        }
        i += 1;
    }
}

fn skip_blanks(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// The place after the value of an attribute that starts at `i`: `None` when its quote is never closed.
fn skip_value(s: &str, i: usize, budget: &mut usize) -> Option<usize> {
    let b = s.as_bytes();
    match b.get(i) {
        Some(&q) if q == b'"' || q == b'\'' => {
            let rest = s.get(i + 1..)?;
            // (what is read is paid for, also when the quote is never closed)
            *budget = budget.saturating_sub(rest.find(q as char).map_or(rest.len(), |p| p + 1));
            rest.find(q as char).map(|p| i + 1 + p + 1)
        }
        _ => {
            let mut j = i;
            while j < b.len() && !(b[j].is_ascii_whitespace() || b[j] == b'>') {
                j += 1;
            }
            *budget = budget.saturating_sub(j - i);
            Some(j)
        }
    }
}

/// Where an end tag `</name` (any case, followed by a blank, `/` or `>`) starts in `s` at or after `from`.
fn end_tag_at(s: &str, from: usize, name: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut p = from;
    while let Some(rel) = s.get(p..)?.find("</") {
        let q = p + rel;
        let named = b.get(q + 2..q + 2 + name.len()).is_some_and(|n| n.eq_ignore_ascii_case(name.as_bytes()));
        if named && b.get(q + 2 + name.len()).is_none_or(|c| c.is_ascii_whitespace() || *c == b'/' || *c == b'>') {
            return Some(q);
        }
        p = q + 2;
    }
    None
}

/// An element whose content is text and whose end tag has not been seen yet.
struct Swallow {
    name: String,
    /// the `<` of its start tag, in the text
    at: usize,
    /// where its start tag ends: the segment and the place in it
    from: (usize, usize),
    /// where its content starts, in the text
    content: usize,
}

struct Scanner<'a> {
    segs: &'a [Seg],
    text_len: usize,
    /// the names of elements of which a start tag was found that never ends: another one cannot end either
    dead: HashSet<String>,
    /// no `-->` is left in the segment from here on
    comment_dead: bool,
    containers: HashMap<String, Vec<usize>>,
    budget: usize,
    found: Raw,
}

/// Look at the tags of `segs` (the raw HTML of a text, in order) as a browser reads them.
fn scan_tags(segs: &[Seg], text_len: usize) -> Raw {
    let mut s = Scanner { segs, text_len, dead: HashSet::new(), comment_dead: false, containers: HashMap::new(), budget: STEPS_PER_BYTE * text_len + 1024, found: Raw::default() };
    let mut from = (0, 0);
    while let Some(again) = s.pass(from) {
        from = again;
    }
    for (name, places) in std::mem::take(&mut s.containers) {
        s.found.problems.extend(places.into_iter().map(|at| Problem { at, tag: format!("<{name}>") }));
    }
    #[cfg(test)]
    {
        s.found.steps = STEPS_PER_BYTE * text_len + 1024 - s.budget;
    }
    s.found
}

impl Scanner<'_> {
    /// One walk over the segments from `from`. `None` when it is done; `Some(place)` when an element of text never ended: it is a
    /// problem, and the walk is made again from after its tag, as the text it is going to be.
    fn pass(&mut self, from: (usize, usize)) -> Option<(usize, usize)> {
        let mut swallowing: Option<Swallow> = None;
        for si in from.0..self.segs.len() {
            let mut off = if si == from.0 { from.1 } else { 0 };
            self.comment_dead = false;
            loop {
                if let Some(name) = swallowing.as_ref().map(|s| s.name.clone()) {
                    let Some(at) = end_tag_at(&self.segs[si].joined, off, &name) else { break };
                    let to = self.segs[si].at(at);
                    self.found.literal.extend(swallowing.take().map(|s| s.content..to));
                    off = at;
                }
                match self.step(si, off, &mut swallowing) {
                    Some(next) => off = next,
                    None => break,
                }
            }
        }
        let s = swallowing?;
        if s.name == "xmp" {
            // an `<xmp>` that never ends shows the rest as it is written: the words stay on the page
            self.found.literal.push(s.content..self.text_len);
            return None;
        }
        self.found.problems.push(Problem { at: s.at, tag: format!("<{}>", s.name) });
        self.dead.insert(s.name);
        Some(s.from)
    }

    /// Read what starts at the next `<` of segment `si` from `off`. Returns where to go on, `None` when the segment has no more.
    fn step(&mut self, si: usize, off: usize, swallowing: &mut Option<Swallow>) -> Option<usize> {
        let segs = self.segs;
        let seg = &segs[si];
        let s = seg.joined.as_str();
        let at = off + s.get(off..)?.find('<')?;
        let rest = &s[at..];
        if rest.starts_with("<!--") {
            let closed = if self.comment_dead { None } else { s[at + 2..].find("-->") };
            self.comment_dead = closed.is_none();
            return Some(match closed {
                Some(p) => {
                    self.found.literal.push(seg.span(at..at + 2 + p + 3));
                    at + 2 + p + 3
                }
                None => {
                    self.found.problems.push(Problem { at: seg.at(at), tag: "<!--".into() });
                    at + 4
                }
            });
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            let end = rest.find('>').map_or(s.len(), |p| at + p + 1);
            self.found.literal.push(seg.span(at..end));
            return Some(end);
        }
        Some(match parse_tag(s, at, &mut self.budget) {
            Tagged::NotATag => at + 1,
            Tagged::Unterminated(name) => {
                self.found.problems.push(Problem { at: seg.at(at), tag: format!("<{name}") });
                at + 1
            }
            Tagged::Tag { name, end, closing, self_closing } => {
                self.found.tags.push(seg.span(at..end));
                self.found.texts.push(seg.tag_text(at, end));
                if closing {
                    // (an end tag with no start tag before it closes nothing)
                    if let Some(open) = self.containers.get_mut(&name) {
                        open.pop();
                    }
                } else {
                    self.start_tag(si, (at, end), name, self_closing, swallowing);
                }
                end
            }
        })
    }

    fn start_tag(&mut self, si: usize, tag: (usize, usize), name: String, self_closing: bool, swallowing: &mut Option<Swallow>) {
        let segs = self.segs;
        let seg = &segs[si];
        let (at, end) = (seg.at(tag.0), seg.at(tag.1 - 1) + 1);
        let (text_element, container) = (TEXT_ELEMENTS.contains(&name.as_str()), CONTAINERS.contains(&name.as_str()));
        if name == "plaintext" {
            self.found.problems.push(Problem { at, tag: "<plaintext>".into() });
        } else if text_element {
            if self.dead.contains(&name) {
                self.found.problems.push(Problem { at, tag: format!("<{name}>") });
            } else {
                *swallowing = Some(Swallow { name, at, from: (si, tag.1), content: end });
            }
        } else if container && !(self_closing && (name == "svg" || name == "math")) {
            self.containers.entry(name).or_default().push(at);
        }
    }
}

/// Sort and join ranges that touch or overlap.
fn merged(mut v: Vec<Range<usize>>) -> Vec<Range<usize>> {
    v.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::with_capacity(v.len());
    for r in v {
        match out.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => out.push(r),
        }
    }
    out
}

/// Look at `text`: its HTML blocks, its tags and text-only places, and what would hide the text below it. `math` are the
/// ranges that Shale reads as math (`markdown::find_math`): Goldmark reads them before any HTML, so none is HTML here.
pub fn analyse(text: &str, math: &[Range<usize>]) -> Raw {
    // (a text with no `<` can still have a link reference definition)
    if !text.contains('<') && !text.contains("]:") {
        return Raw::default();
    }
    analyse_all(text, math)
}

/// [`analyse`] without the shortcut for a text with no `<`: [`fix_unclosed`] needs the code of a text in which every `<` is written as text.
fn analyse_all(text: &str, math: &[Range<usize>]) -> Raw {
    let Parsed { blocks, inline, code, autolinks, definitions } = parse(text, math);
    let mut segs: Vec<Seg> = Vec::new();
    let mut order: Vec<(usize, Seg)> = Vec::new();
    for b in &blocks {
        order.push((b.range.start, Seg::new(text, &b.lines)));
    }
    for pieces in &inline {
        if let Some(first) = pieces.first() {
            order.push((first.start, Seg::new(text, pieces)));
        }
    }
    order.sort_by_key(|(start, _)| *start);
    segs.extend(order.into_iter().map(|(_, s)| s));
    let mut raw = scan_tags(&segs, text.len());
    // a block that is never closed hides the Markdown below it, and what is not Markdown is not read at all: it is a problem too
    for b in blocks.iter().filter(|b| !b.closed) {
        raw.problems.push(Problem { at: b.range.start, tag: opener_name(text.get(b.range.clone()).unwrap_or(""), b.kind) });
    }
    raw.literal.extend(blocks.iter().filter(|b| (2..=5).contains(&b.kind)).map(|b| b.range.clone()));
    let by_place: BTreeMap<usize, Problem> = raw.problems.drain(..).map(|p| (p.at, p)).collect();
    raw.problems = by_place.into_values().collect();
    // (tags that touch are not joined: a picture tag is told from the tag before it by where it starts)
    raw.tags.sort_by_key(|r| (r.start, r.end));
    raw.texts.sort_by_key(|t| t.start);
    raw.texts.dedup_by_key(|t| t.start);
    raw.literal = merged(std::mem::take(&mut raw.literal));
    raw.code = merged(code);
    raw.autolinks = autolinks;
    raw.definitions = definitions;
    raw.blocks = blocks;
    raw
}

/// What [`fix_unclosed`] did.
#[derive(Debug, Default)]
pub struct Fixed {
    /// the text with every unclosed opener escaped, with every line where it was
    pub text: String,
    /// the openers that were written as text: where they are in the text that was given, and how they are named, in order
    pub problems: Vec<Problem>,
    /// how many times the text was read
    #[cfg(test)]
    pub rounds: usize,
    /// the work of the scans of tags, in bytes read, over all rounds
    #[cfg(test)]
    pub steps: usize,
}

/// A byte that is not in `text`, to stand for a `<` that is written as text until the end (so no place moves).
fn free_mark(text: &str) -> Option<u8> {
    (1u8..=8).find(|m| !text.as_bytes().contains(m))
}

/// Write a marked opener as literal text. Goldmark's typographer would otherwise change its comment hyphens or attribute quotes.
fn write_literal_opener(out: &mut String, text: &str) {
    if let Some(after) = text.strip_prefix("<!--") {
        out.push_str("&lt;!&#45;&#45;");
        out.push_str(after);
        return;
    }

    out.push_str("&lt;");
    let mut from = 1;
    let line = text.split_once('\n').map_or(text, |(first, _)| first);
    if line.as_bytes().get(1).is_some_and(|b| b.is_ascii_alphabetic() || *b == b'/') {
        for attr in super::html_attrs::parse_attrs(line) {
            let Some(value) = attr.value else { continue };
            let open = value.start - 1;
            let entity = match line.as_bytes()[open] {
                b'"' => "&#34;",
                b'\'' => "&#39;",
                _ => continue,
            };
            out.push_str(&line[from..open]);
            out.push_str(entity);
            from = open + 1;
            if value.end < attr.whole.end {
                out.push_str(&line[from..value.end]);
                out.push_str(entity);
                from = value.end + 1;
            }
        }
    }
    out.push_str(&text[from..]);
}

/// Write every opener of `text` that is never closed as text (`<` as `&lt;`), until nothing is left: the text below an opener
/// that is written as text may be Markdown, and may hold other openers. `math` as for [`analyse`]. A `<` that stands in code
/// is never written as text (it is characters there), also when it was taken for an opener while an earlier opener still
/// hid it.
pub fn fix_unclosed(text: &str, math: &[Range<usize>]) -> Fixed {
    let mark = free_mark(text).filter(|_| text.contains('<'));
    let Some(mark) = mark else { return Fixed { text: text.to_string(), ..Fixed::default() } };
    let mut cur = text.as_bytes().to_vec();
    let mut written: BTreeMap<usize, String> = BTreeMap::new();
    let mut frozen: BTreeSet<usize> = BTreeSet::new();
    let mut rounds = 0;
    #[cfg(test)]
    let mut steps = 0;
    loop {
        rounds += 1;
        let seen = String::from_utf8(cur.clone()).unwrap_or_default();
        // (once every `<` is written as text the shortcut of `analyse` would find no code, and a `<` in code could not go back)
        let raw = analyse_all(&seen, math);
        #[cfg(test)]
        {
            steps += raw.steps;
        }
        // a `<` that was written as text before it was known to be in code goes back
        let back: Vec<usize> = written.keys().copied().filter(|p| in_ranges(&raw.code, *p)).collect();
        for p in &back {
            cur[*p] = b'<';
            written.remove(p);
            frozen.insert(*p);
        }
        let last = rounds >= ROUNDS;
        let fresh: Vec<&Problem> = raw.problems.iter().filter(|p| cur.get(p.at) == Some(&b'<') && (last || !frozen.contains(&p.at))).collect();
        for p in &fresh {
            cur[p.at] = mark;
            written.insert(p.at, p.tag.clone());
        }
        if (fresh.is_empty() && back.is_empty()) || last {
            break;
        }
    }
    let mut literal = String::with_capacity(text.len());
    let mut places = written.keys().copied().peekable();
    literal.push_str(&text[..places.peek().copied().unwrap_or(text.len())]);
    while let Some(at) = places.next() {
        let end = places.peek().copied().unwrap_or(text.len());
        write_literal_opener(&mut literal, &text[at..end]);
    }
    Fixed {
        text: literal,
        problems: written.into_iter().map(|(at, tag)| Problem { at, tag }).collect(),
        #[cfg(test)]
        rounds,
        #[cfg(test)]
        steps,
    }
}
