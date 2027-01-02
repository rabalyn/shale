//! Markdown helpers: wiki-link / task / tag / heading parsing.
//! Everything here is pure (no UI) so it is easy to unit test.

use crate::i18n::tr;
use crate::property_doc::{Holds, Property};
use std::ops::Range;

pub mod blocks;
/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] = &[
    Property::new("title", || tr("property-title")),
    Property::new("aliases", || tr("property-aliases")),
    Property::new("tags", || tr("property-tags")),
    Property::new("tag", || tr("property-tag")).hidden(),
    Property::new("alias", || tr("property-alias")).hidden(),
    Property::new("cssclasses", || tr("property-cssclasses")),
    Property::new("float-numbering", || tr("property-float-numbering")),
    Property::new("thesis-part", || tr("property-thesis-part")).fits(&["book"]),
    Property::new("language", || tr("property-language")).fits(&["book"]),
    Property::new("citation-style", || tr("property-citation-style")).fits(&["book"]),
    Property::new("bibliography", || tr("property-bibliography")).fits(&["book"]),
    Property::new("numbered-headings", || tr("property-numbered-headings")).holds(Holds::Flag),
    Property::new("created", || tr("property-created")).holds(Holds::Date).hidden(),
    Property::new("modified", || tr("property-modified")).holds(Holds::Date).hidden(),
    Property::new("priority", || tr("property-priority")).words(&[("highest", None), ("high", None), ("medium", None), ("low", None), ("lowest", None)]),
];

#[cfg(test)]
mod blocks_tests;
pub mod citations;
pub mod comments;
#[cfg(test)]
mod comments_tests;
#[cfg(test)]
mod comments_ui_tests;
pub mod details;
#[cfg(test)]
mod details_tests;
pub mod export_embeds;
#[cfg(test)]
mod export_embeds_tests;
pub mod export_prep;
pub mod export_scope;
#[cfg(test)]
pub(crate) mod export_unreadable_tests;
pub mod footnote_embed;
#[cfg(test)]
mod footnote_embed_tests;
pub mod footnote_nest;
#[cfg(test)]
mod footnote_nest_tests;
pub mod footnote_unused;
#[cfg(test)]
mod footnote_unused_tests;
pub mod html_attrs;
pub mod html_out;
#[cfg(test)]
pub(crate) mod html_out_tests;
pub mod html_raw;
#[cfg(test)]
mod html_raw_tests;
pub mod html_url;
pub mod labels;
pub mod line_edit;
#[cfg(test)]
pub(crate) mod line_edit_tests;
pub mod line_index;
pub mod line_numbers;
pub mod private_count;
pub mod transclusion;
#[cfg(test)]
mod transclusion_tests;

/// A link found in a note: `[[Target]]`, `[[Target|Alias]]`, `[[Target#Heading]]`,
/// `![[Embed]]` or a markdown link `[text](Target.md)` that points inside the vault, or a `file://`
/// address of a media file outside it (MEDIA-015).
#[derive(Clone, Debug, PartialEq)]
pub struct LinkSpan {
    /// Byte range of the whole link including brackets (and the `!` of an embed).
    pub range: Range<usize>,
    /// Byte range of the target name inside the text.
    pub target_range: Range<usize>,
    /// Target note name (without `#heading` and `|alias`), trimmed.
    pub target: String,
    pub heading: Option<String>,
    pub alias: Option<String>,
    pub embed: bool,
    /// true for `[text](target)` style links.
    pub markdown_style: bool,
    /// The title of a `[text](target "title")` link or picture, written after the target.
    pub title: Option<String>,
}

impl LinkSpan {
    /// The text shown to the reader (alias, or the target). The size of an embed (`|360`,
    /// `|300x200`) is no label (LINK-086): the words before it are, else the target.
    pub fn display(&self) -> String {
        if let Some(a) = &self.alias {
            if self.embed_width().is_none() {
                return a.clone();
            }
            if let Some((words, _)) = a.rsplit_once('|').filter(|(w, _)| !w.trim().is_empty()) {
                return words.trim().to_string();
            }
        }
        match &self.heading {
            Some(h) if self.target.is_empty() => h.clone(),
            // a view option of a file is no heading: the file is named, with its page where one is asked (LINK-088)
            Some(h) if (self.embed || self.target.to_ascii_lowercase().ends_with(".pdf")) && is_view_option(h) => match view_value(h, "page") {
                Some(page) => crate::i18n::tr_args("link-file-page", &[("name", self.target.as_str()), ("page", &page.to_string())]),
                None => self.target.clone(),
            },
            Some(h) => format!("{} > {}", self.target, h),
            None => self.target.clone(),
        }
    }
}

/// Is what stands after the `#` of a link only what an embed asks of its view (`page=3`,
/// `page=3&height=400`, PDF-045), and so no heading of the file (LINK-088)?
fn is_view_option(heading: &str) -> bool {
    heading.split('&').all(|part| part.split_once('=').is_some_and(|(k, _)| view_value(part, k.trim()).is_some() && ["page", "height"].iter().any(|known| k.trim().eq_ignore_ascii_case(known))))
}

/// The number that the view option `key` of `heading` gives.
fn view_value(heading: &str, key: &str) -> Option<u32> {
    let found = heading.split('&').filter_map(|part| part.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case(key));
    found.and_then(|(_, v)| v.trim().parse::<u32>().ok())
}

impl LinkSpan {
    /// A library link or a file link to a media file outside the vault (MEDIA-014, MEDIA-015). Such
    /// a link is no note, so it is not red and never creates one; whether the vault has a file of
    /// that path is `Vault::resolve`'s business.
    pub fn is_outside(&self) -> bool {
        crate::media::outside::spot(&self.target).is_some()
    }

    /// The width an embed asks for (`![[pic.png|300]]`, `|300x200` too: the width counts), if its
    /// last `|` part is a number (EDIT-052). Obsidian's Markdown form reads it from the label,
    /// `![alt|300](pic.png)`, but only after a `|`: a label that is a number alone is its alt text (#861).
    pub fn embed_width(&self) -> Option<f32> {
        if !self.embed || (self.markdown_style && !self.alias.as_deref().is_some_and(|a| a.contains('|'))) {
            return None;
        }
        let a = self.alias.as_deref()?.rsplit('|').next()?.trim();
        let w = a.split(['x', 'X']).next()?;
        w.parse::<u32>().ok().filter(|w| *w > 0).map(|w| w as f32)
    }
}

/// The last page of a PDF that an embed can show (a page after it counts as this one).
pub const MAX_EMBED_PAGE: usize = 200;

/// What an embed asks for in its link (EDIT-165, PDF-045): the width and the height of `![[pic.png|300x200]]`
/// (the height only together with a width), and for a PDF the page and the height of
/// `![[doc.pdf#page=3&height=400]]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EmbedAsk {
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// 1-based
    pub page: Option<usize>,
}

impl LinkSpan {
    /// What this embed asks for: a size in the last `|` part, a page and a height after the `#` (a PDF).
    pub fn embed_ask(&self) -> EmbedAsk {
        let mut ask = EmbedAsk { width: self.embed_width(), ..EmbedAsk::default() };
        if !self.embed {
            return ask;
        }
        let number = |v: &str| v.trim().parse::<u32>().ok().filter(|n| *n > 0);
        if let Some(a) = self.alias.as_deref().and_then(|a| a.rsplit('|').next()) {
            if let Some((_, h)) = a.trim().split_once(['x', 'X']) {
                ask.height = ask.width.and(number(h)).map(|h| h as f32);
            }
        }
        // a Markdown embed takes its size from the label only, never a page or a height after a `#`
        if self.markdown_style {
            return ask;
        }
        for part in self.heading.iter().flat_map(|h| h.split('&')) {
            match part.split_once('=') {
                Some((k, v)) if k.trim().eq_ignore_ascii_case("page") => ask.page = number(v).map(|n| (n as usize).min(MAX_EMBED_PAGE)),
                Some((k, v)) if k.trim().eq_ignore_ascii_case("height") => ask.height = number(v).map(|n| n as f32),
                _ => {}
            }
        }
        ask
    }
}

/// The text of a `![[…]]` embed with its width set to `width` points (`|300`): an existing
/// numeric last `|` part is replaced, otherwise one is added (EDIT-052).
pub fn embed_with_width(link: &str, width: u32) -> String {
    let Some(inner) = link.strip_suffix("]]") else { return link.to_string() };
    let (head, last) = inner.rsplit_once('|').map(|(h, l)| (Some(h), l)).unwrap_or((None, inner));
    let numeric = !last.is_empty() && last.split(['x', 'X']).all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    match head {
        Some(h) if numeric => format!("{h}|{width}]]"),
        _ => format!("{inner}|{width}]]"),
    }
}

/// A `- [ ] task` line.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    /// 0-based line number.
    pub line: usize,
    /// Byte offset of the character inside the brackets (` `, `x` or a custom mark, TASK-006).
    pub check_offset: usize,
    /// Mark `x`, or a custom mark with a done stamp (TASK-007).
    pub done: bool,
    /// What the mark says: open, in progress (`/`) or cancelled (`-`) (TASK-007).
    pub kind: TaskKind,
    pub text: String,
    pub indent: usize,
    /// `📅 2026-01-31` or `due:2026-01-31`, if present.
    pub due: Option<String>,
}

impl Task {
    /// Whether the task still has to be done: not done and not cancelled (TASK-007).
    pub fn open(&self) -> bool {
        !self.done && self.kind != TaskKind::Cancelled
    }
}

/// The states a task mark can say besides done (TASK-007): `/` is in progress, `-` is cancelled, any
/// other mark (a space, `?`, `!`, `>`, …) is plain open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Open,
    InProgress,
    Cancelled,
}

/// The state a task mark says (TASK-007).
pub fn task_kind(mark: u8) -> TaskKind {
    match mark {
        b'/' => TaskKind::InProgress,
        b'-' => TaskKind::Cancelled,
        _ => TaskKind::Open,
    }
}

/// What a tick on a custom mark appends (TASK-007): ` ✅ 2026-11-26`, the stamp of Obsidian's Tasks plugin.
pub const DONE_STAMP: &str = "✅";

/// Where the done stamp is in the text of a task (TASK-007): the `✅`, the blank before it and the date
/// after it (`✅ 2026-11-26`), as a byte range of `text`.
pub fn done_stamp(text: &str) -> Option<Range<usize>> {
    let at = text.find(DONE_STAMP)?;
    let start = text[..at].trim_end_matches([' ', '\t']).len();
    let mut end = at + DONE_STAMP.len();
    let rest = &text[end..];
    let after_blank = rest.trim_start_matches([' ', '\t']);
    if let Some(d) = after_blank.get(..10).filter(|d| d.bytes().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == b'-' } else { c.is_ascii_digit() })) {
        end += rest.len() - after_blank.len() + d.len();
    }
    Some(start..end)
}

/// The opening fence of a code block (EDIT-189, CommonMark): a run of at least three backticks or
/// tildes, the character and the length of the run. The info string of a backtick fence holds no
/// backtick. Any indent is accepted (a fence in a list item).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FenceMark {
    pub ch: char,
    pub len: usize,
}

impl FenceMark {
    /// The fence `line` opens, if it opens one.
    pub fn open(line: &str) -> Option<FenceMark> {
        let t = line.trim_start();
        let ch = t.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let len = t.chars().take_while(|c| *c == ch).count();
        (len >= 3 && !(ch == '`' && t[len..].contains('`'))).then_some(FenceMark { ch, len })
    }

    /// Whether `line` closes this fence: a run of the same character at least as long, and nothing
    /// after it but spaces. A longer fence holds shorter ones as text.
    pub fn closes(&self, line: &str) -> bool {
        let t = line.trim();
        t.len() >= self.len && t.chars().all(|c| c == self.ch)
    }
}

/// The line of the closing fence of the block opened at `line(open)`
/// (EDIT-189), or `len` when it is never closed. `line(i)` reads the text of line `i`.
pub fn fence_close_line<'a>(len: usize, open: usize, line: impl Fn(usize) -> &'a str) -> usize {
    let Some(mark) = FenceMark::open(line(open)) else { return open + 1 };
    (open + 1..len).find(|i| mark.closes(line(*i))).unwrap_or(len)
}

type Entries = std::sync::Arc<Vec<(String, Vec<String>, bool)>>;

thread_local! {
    /// the window asks for the fenced lines of the open note in many places of every frame (PERF-030)
    static FENCED: std::cell::RefCell<crate::text_memo::TextMemo<std::sync::Arc<Vec<bool>>>> = std::cell::RefCell::default();
    /// ... and for its properties, of which only the front matter counts
    static ENTRIES: std::cell::RefCell<crate::text_memo::TextMemo<Entries>> = std::cell::RefCell::new(crate::text_memo::TextMemo::with_min(1));
    /// ... and for its alignment wrappers, which the toolbar asks about for each of its three alignment buttons
    static ALIGN: std::cell::RefCell<crate::text_memo::TextMemo<std::sync::Arc<Vec<AlignBlock>>>> = std::cell::RefCell::default();
}

/// How many scans of fenced lines, of front matter and of alignment wrappers this thread made, not found in the memo (tests, PERF-030).
#[cfg(test)]
pub(crate) fn scans_made() -> (usize, usize, usize) {
    (FENCED.with(|m| m.borrow().made), ENTRIES.with(|m| m.borrow().made), ALIGN.with(|m| m.borrow().made))
}

/// Which lines are inside fenced code blocks (``` or ~~~), fences included. A block closes at a
/// fence of the same character that is at least as long as the opening one (EDIT-189).
pub fn fenced_code_lines(text: &str) -> Vec<bool> {
    let kept = FENCED.with(|m| m.borrow_mut().get(text, |t| std::sync::Arc::new(scan_fenced_code_lines(t))));
    Vec::clone(&kept)
}

/// The scan behind [`fenced_code_lines`].
fn scan_fenced_code_lines(text: &str) -> Vec<bool> {
    // a fence is three of the same mark or more: a note with none has no fenced line, and finding that out is a search, not a read of every line (PERF-076)
    if !text.contains("```") && !text.contains("~~~") {
        return vec![false; line_index::line_count(text)];
    }
    let mut out = Vec::new();
    let mut open: Option<FenceMark> = None;
    for line in text.split('\n') {
        match open {
            Some(mark) => {
                out.push(true);
                if mark.closes(line) {
                    open = None;
                }
            }
            None => {
                open = FenceMark::open(line);
                out.push(open.is_some());
            }
        }
    }
    out
}

/// Iterate lines with their starting byte offsets (lines split on '\n', '\r' kept off).
pub fn lines_with_offsets(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    for line in text.split('\n') {
        out.push((start, line.strip_suffix('\r').unwrap_or(line)));
        start += line.len() + 1;
    }
    out
}

/// Byte ranges of inline code spans (`code`) in a single line, relative to the line.
pub(crate) fn inline_code_ranges(line: &str) -> Vec<Range<usize>> {
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'`' {
            if let Some(end) = line[i + 1..].find('`') {
                out.push(i..i + 1 + end + 1);
                i = i + 1 + end + 1;
                continue;
            } else {
                break;
            }
        }
        i += 1;
    }
    out
}

fn in_ranges(pos: usize, ranges: &[Range<usize>]) -> bool {
    ranges.iter().any(|r| r.contains(&pos))
}

/// [`in_ranges`] for ranges that are sorted and do not overlap (the inline code of a line): a binary search.
fn in_sorted_ranges(pos: usize, ranges: &[Range<usize>]) -> bool {
    let at = ranges.partition_point(|r| r.end <= pos);
    ranges.get(at).is_some_and(|r| r.start <= pos)
}

/// The next place of a pattern in a line from a position that only grows: the answer is kept, so a line that asks for the
/// same `]]` from every one of its `[[` looks for it once (SEC-046) instead of once for each.
struct NextAt<'a> {
    pattern: &'a str,
    /// `None`: not looked for yet; `Some(None)`: there is none from the last place on
    found: Option<Option<usize>>,
}

impl<'a> NextAt<'a> {
    fn new(pattern: &'a str) -> Self {
        NextAt { pattern, found: None }
    }

    /// The first place of the pattern at or after `from` in `line`.
    fn find(&mut self, line: &str, from: usize) -> Option<usize> {
        match self.found {
            Some(None) => return None,
            Some(Some(at)) if at >= from => return Some(at),
            _ => {}
        }
        let at = line.get(from..).and_then(|rest| rest.find(self.pattern)).map(|p| from + p);
        self.found = Some(at);
        at
    }
}

/// The longest link destination that is looked at: what is longer is no link, and a line of `[a](((` is not read again to its
/// end from each of its brackets.
const MAX_DESTINATION: usize = 4096;

fn is_external(target: &str) -> bool {
    let t = target.to_ascii_lowercase();
    t.contains("://") || t.starts_with("mailto:") || t.starts_with('#') || t.starts_with("www.")
}

/// Undo `%20` style escapes in markdown link targets.
pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Strip a trailing `.md` from a link target (case-insensitive).
pub fn strip_md_ext(name: &str) -> &str {
    if name.len() > 3 && name.is_char_boundary(name.len() - 3) && name[name.len() - 3..].eq_ignore_ascii_case(".md") {
        &name[..name.len() - 3]
    } else {
        name
    }
}

/// The alias of an `<img>` tag as a wiki embed writes it: `alt|width`, `alt` or `width` (#740).
fn img_alias(tag: &str) -> Option<String> {
    let alt = html_attr(tag, "alt").map(|(_, v)| v).filter(|v| !v.trim().is_empty());
    let width = html_attr(tag, "width").and_then(|(_, v)| v.trim().trim_end_matches("px").parse::<u32>().ok()).filter(|w| *w > 0);
    match (alt, width) {
        (Some(a), Some(w)) => Some(format!("{}|{w}", a.trim())),
        (Some(a), None) => Some(a.trim().to_string()),
        (None, Some(w)) => Some(w.to_string()),
        (None, None) => None,
    }
}

/// The inside of a `[[wiki]]` link at its alias bar: what stands before it (target and heading as written, without the one
/// backslash that escapes the bar in a table row) and what follows it. The one reader of the bar (LINK-085).
pub fn wiki_split(inner: &str) -> (&str, Option<&str>) {
    match inner.split_once('|') {
        Some((head, alias)) => (head.strip_suffix('\\').unwrap_or(head), Some(alias)),
        None => (inner, None),
    }
}

/// Is the line of byte `at` of `text` a row of a table, one in a quote too? There a bar that is no border of a cell is
/// written `\|` (LINK-085).
pub fn in_table_row(text: &str, at: usize) -> bool {
    fn bare(line: &str) -> &str {
        line.trim_start_matches([' ', '\t', '>']).trim_end()
    }
    fn delimiter(line: &str) -> bool {
        let line = bare(line);
        line.contains('|') && line.contains('-') && line.bytes().all(|b| matches!(b, b'|' | b'-' | b':' | b' ' | b'\t'))
    }
    let start = text.as_bytes()[..at.min(text.len())].iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
    let mut here = text[start..].split('\n');
    if !here.next().is_some_and(|l| bare(l).contains('|')) {
        return false;
    }
    // the header has the delimiter row below it, every other row has it above, with rows only between
    here.next().is_some_and(delimiter) || text[..start].split('\n').rev().skip(1).take_while(|l| bare(l).contains('|')).any(delimiter)
}

/// The bar that a link written at byte `at` of `text` takes before its words: `\|` in a table row (LINK-085).
pub fn bar_at(text: &str, at: usize) -> &'static str {
    if in_table_row(text, at) {
        "\\|"
    } else {
        "|"
    }
}

/// `written` (one or more links about to be written at byte `at` of `text`) with every bare `|` escaped when that place is a
/// table row, so that it does not end the cell (LINK-085).
pub fn fit_to_row<'a>(text: &str, at: usize, written: &'a str) -> std::borrow::Cow<'a, str> {
    if !written.contains('|') || !in_table_row(text, at) {
        return written.into();
    }
    escape_bars(written).into()
}

/// `written` with every `|` that is not escaped yet written `\|`, as a table row needs it (LINK-085).
pub fn escape_bars(written: &str) -> String {
    let mut out = String::with_capacity(written.len() + 2);
    let mut last = ' ';
    for c in written.chars() {
        if c == '|' && last != '\\' {
            out.push('\\');
        }
        out.push(c);
        last = c;
    }
    out
}

/// The target (as written), heading and alias of the inside of a `[[wiki]]` link.
fn wiki_parts(inner: &str) -> (&str, Option<String>, Option<String>) {
    let (before_alias, alias) = wiki_split(inner);
    let alias = alias.map(|a| a.trim().replace("\\|", "|"));
    // "Receipt #2583.eml" is a file name, not "Receipt" with a heading
    let (target, heading) = match before_alias.find('#').filter(|_| !is_file_with_hash(before_alias)) {
        Some(p) => (&before_alias[..p], Some(before_alias[p + 1..].trim().to_string())),
        None => (before_alias, None),
    };
    (target, heading, alias)
}

/// Find every internal link in `text`, skipping fenced and inline code.
pub fn find_links(text: &str) -> Vec<LinkSpan> {
    let code = fenced_code_lines(text);
    let mut out = Vec::new();
    for (li, (off, line)) in lines_with_offsets(text).into_iter().enumerate() {
        if code.get(li).copied().unwrap_or(false) {
            continue;
        }
        let codes = inline_code_ranges(line);
        let b = line.as_bytes();
        let (mut close_wiki, mut open_in_wiki, mut open_in_label, mut close_in_label, mut label_end, mut tag_end) = (NextAt::new("]]"), NextAt::new("["), NextAt::new("["), NextAt::new("]"), NextAt::new("]("), NextAt::new(">"));
        let mut i = 0;
        while i < b.len() {
            if in_sorted_ranges(i, &codes) {
                i += 1;
                continue;
            }
            // [[wiki]]
            if b[i] == b'[' && i + 1 < b.len() && b[i + 1] == b'[' {
                if let Some(close) = close_wiki.find(line, i + 2).map(|at| at - (i + 2)) {
                    let inner_start = i + 2;
                    let inner = &line[inner_start..inner_start + close];
                    if open_in_wiki.find(line, inner_start).is_none_or(|at| at >= inner_start + close) && !inner.trim().is_empty() {
                        let embed = i > 0 && b[i - 1] == b'!';
                        let start = if embed { i - 1 } else { i };
                        let end = inner_start + close + 2;
                        let (target, heading, alias) = wiki_parts(inner);
                        let lead = target.len() - target.trim_start().len();
                        let t_trim = target.trim();
                        let target_range = off + inner_start + lead..off + inner_start + lead + t_trim.len();
                        out.push(LinkSpan {
                            range: off + start..off + end,
                            target_range,
                            target: strip_md_ext(t_trim).to_string(),
                            heading: heading.filter(|h| !h.is_empty()),
                            alias: alias.filter(|a| !a.is_empty()),
                            embed,
                            markdown_style: false,
                            title: None,
                        });
                        i = end;
                        continue;
                    }
                }
            }
            // [text](target)
            if b[i] == b'[' && (i == 0 || b[i - 1] != b'[') {
                if let Some(close_rel) = label_end.find(line, i + 1).map(|at| at - (i + 1)) {
                    let text_end = i + 1 + close_rel;
                    let label = &line[i + 1..text_end];
                    if open_in_label.find(line, i + 1).is_none_or(|at| at >= text_end) && close_in_label.find(line, i + 1).is_none_or(|at| at >= text_end) {
                        let dest_from = text_end + 2;
                        let mut dest_to = line.len().min(dest_from + MAX_DESTINATION);
                        while !line.is_char_boundary(dest_to) {
                            dest_to -= 1;
                        }
                        if let Some((dest_end, close)) = md_destination(&line[dest_from..dest_to]) {
                            let t_start = text_end + 2;
                            let t_end = t_start + dest_end;
                            let raw = line[t_start..t_end].trim();
                            let raw = raw.trim_start_matches('<').trim_end_matches('>');
                            // a `file://` address of a media file is a link too (MEDIA-015); its target stays as
                            // written, the address is decoded once where it is read
                            let file_link = crate::media::outside::is_file_link(raw);
                            if !raw.is_empty() && (!is_external(raw) || file_link) {
                                let embed = i > 0 && b[i - 1] == b'!';
                                let start = if embed { i - 1 } else { i };
                                // the `#` that starts the heading is the written one: a `%23` is a `#` of the name (#538)
                                let (target, heading) = match raw.find('#').filter(|_| !file_link) {
                                    Some(p) => (percent_decode(&raw[..p]), Some(percent_decode(&raw[p + 1..]))),
                                    None if file_link => (raw.to_string(), None),
                                    None => (percent_decode(raw), None),
                                };
                                // Use the file name part: folder/Note.md -> keep the path for resolution.
                                out.push(LinkSpan {
                                    range: off + start..off + t_start + close + 1,
                                    target_range: off + t_start..off + t_end,
                                    target: strip_md_ext(&target).to_string(),
                                    heading,
                                    alias: Some(label.to_string()).filter(|s| !s.is_empty()),
                                    embed,
                                    markdown_style: true,
                                    title: link_title(&line[t_end..t_start + close]),
                                });
                                i = t_start + close + 1;
                                continue;
                            }
                        }
                    }
                }
            }
            // <img src="pic.png" alt="text" width="300">: a picture of the vault, as `![[pic.png|text|300]]` (#740)
            if b[i] == b'<' && line.get(i..i + 4).is_some_and(|t| t.eq_ignore_ascii_case("<img")) && b.get(i + 4).is_some_and(|c| c.is_ascii_whitespace() || *c == b'/') {
                if let Some(end) = tag_end.find(line, i).map(|e| e + 1) {
                    let tag = &line[i..end];
                    if let Some((src_at, src)) = html_attr(tag, "src").filter(|(_, v)| !v.trim().is_empty() && (!is_external(v.trim()) || crate::media::outside::is_file_link(v.trim()))) {
                        let alias = img_alias(tag);
                        out.push(LinkSpan {
                            range: off + i..off + end,
                            target_range: off + i + src_at..off + i + src_at + src.len(),
                            target: percent_decode(src.trim()),
                            heading: None,
                            alias,
                            embed: true,
                            markdown_style: false,
                            title: None,
                        });
                        i = end;
                        continue;
                    }
                }
            }
            i += 1;
        }
    }
    // a link in a comment is no link (EDIT-157)
    let comments = comments::find(text);
    if !comments.is_empty() {
        out.retain(|l| !comments::contains(&comments, l.range.start));
    }
    out
}

/// An `<img>` tag of a text (EDIT-174), whatever its `src` is: `find_links` gives the ones of the vault and of `file://` as
/// embeds, this gives every one, so that an export can say what it makes of a web address too (DOCX-027).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImgTag {
    /// the whole tag (bytes of the text); for a tag that is not closed on its line: from `<img` to the end of the line
    pub range: Range<usize>,
    /// the `src` as written, empty for a tag that is not closed
    pub src: String,
    /// the `alt` as written (entities not decoded)
    pub alt: Option<String>,
    /// the `width` in pixels, when it is a number (`300` or `300px`)
    pub width: Option<u32>,
    /// false: the tag spreads over several lines, which is not read as a picture anywhere in Shale
    pub closed: bool,
}

/// The `<img src="…">` tags of `text`, not in fenced or inline code and not in a comment, in the order of the text. A tag with no
/// `src` is none; one whose `>` is not on its line is given with `closed` false.
pub fn img_tags(text: &str) -> Vec<ImgTag> {
    let mut out = Vec::new();
    if !text.as_bytes().windows(4).any(|w| w.eq_ignore_ascii_case(b"<img")) {
        return out;
    }
    let code = fenced_code_lines(text);
    for (li, (off, line)) in lines_with_offsets(text).into_iter().enumerate() {
        if code.get(li).copied().unwrap_or(false) {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let codes = inline_code_ranges(line);
        let mut from = 0;
        for (i, _) in lower.match_indices("<img") {
            if i < from || in_sorted_ranges(i, &codes) || !line.as_bytes().get(i + 4).is_none_or(|c| c.is_ascii_whitespace() || *c == b'/') {
                continue;
            }
            let Some(end) = line[i..].find('>').map(|e| i + e + 1) else {
                out.push(ImgTag { range: off + i..off + line.len(), src: String::new(), alt: None, width: None, closed: false });
                continue;
            };
            from = end;
            let tag = &line[i..end];
            let Some((_, src)) = html_attr(tag, "src").filter(|(_, v)| !v.trim().is_empty()) else { continue };
            let alt = html_attr(tag, "alt").map(|(_, v)| v.to_string());
            let width = html_attr(tag, "width").and_then(|(_, v)| v.trim().trim_end_matches("px").parse::<u32>().ok()).filter(|w| *w > 0);
            out.push(ImgTag { range: off + i..off + end, src: src.to_string(), alt, width, closed: true });
        }
    }
    let comments = comments::find(text);
    if !comments.is_empty() {
        out.retain(|t| !comments::contains(&comments, t.range.start));
    }
    out
}

/// The value of the attribute `name` in an HTML tag, quoted with `"` or `'` (any case of the name), and
/// where the value starts in the tag.
pub(crate) fn html_attr<'a>(tag: &'a str, name: &str) -> Option<(usize, &'a str)> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find(name) {
        let at = from + p;
        from = at + name.len();
        if !tag.as_bytes()[at - 1].is_ascii_whitespace() {
            continue;
        }
        let rest = tag[at + name.len()..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else { continue };
        let rest = rest.trim_start();
        let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
        let start = tag.len() - rest.len() + 1;
        let close = tag[start..].find(q)?;
        return Some((start, &tag[start..start + close]));
    }
    None
}

/// Where a markdown link's destination and its end are: `rest` is the text after `](`, the result
/// is `(dest_end, close)`, the end of the destination (with the blanks that follow it, when no title
/// follows) and the place of the closing `)`; `None` when no valid destination closes (the `[x](` is
/// plain text then, LINK-001). A destination in `<…>` holds no `<` and ends at the first `>`; any
/// other destination holds no control character and balanced parentheses. Spaces stay allowed in it
/// (Shale's file links), a `[[` (a wiki link) and a `](` (a nested link) are not. A CommonMark title
/// (`"t"`, `'t'` or `(t)`, after at least one space or tab, with `\` escapes, on the one line) may
/// follow the destination before the `)`: it is no part of the destination, so nothing that reads a
/// link's target ever sees it, and a rewrite of the target leaves it as it is (LINK-001).
pub(crate) fn md_destination(rest: &str) -> Option<(usize, usize)> {
    let lead = rest.len() - rest.trim_start().len();
    if rest[lead..].starts_with('<') {
        let close = rest[lead + 1..].find(['<', '>'])? + lead + 1;
        if rest.as_bytes()[close] != b'>' || rest[..close].contains("[[") {
            return None;
        }
        let end = close + 1;
        let after = &rest[end..];
        let blanks = after.len() - after.trim_start_matches([' ', '\t']).len();
        if after[blanks..].starts_with(')') {
            return Some((end + blanks, end + blanks));
        }
        // a title needs a blank before it
        if blanks == 0 {
            return None;
        }
        return title_then_close(after).map(|c| (end, end + c));
    }
    let mut depth = 0usize;
    for (p, c) in rest[lead..].char_indices().map(|(p, c)| (p + lead, c)) {
        match c {
            ' ' | '\t' if depth == 0 => {
                if let Some(close) = title_then_close(&rest[p..]) {
                    return Some((p, p + close));
                }
                // a tab that starts no title is a control character
                if c == '\t' {
                    return None;
                }
            }
            '(' => depth += 1,
            ')' if depth == 0 => return Some((p, p)),
            ')' => depth -= 1,
            c if c.is_control() => return None,
            // a `[[` starts a wiki link, which a destination does not swallow
            '[' if rest[p + 1..].starts_with('[') => return None,
            // a nested link is no target
            ']' if rest[p + 1..].starts_with('(') => return None,
            _ => {}
        }
    }
    None
}

/// `s` starts with the blanks before a title: the place (in `s`) of the `)` that closes the link
/// when blanks, a title and blanks, then the `)` follow, else `None`.
/// The title of a link from the text between its target and its `)`: `"a title"`, `'a title'` or `(a title)`, without its marks.
fn link_title(s: &str) -> Option<String> {
    let s = s.trim();
    let mut chars = s.chars();
    let (open, close) = (chars.next()?, chars.next_back()?);
    if !matches!((open, close), ('"', '"') | ('\'', '\'') | ('(', ')')) {
        return None;
    }
    // a backslash in front of a punctuation mark is an escape
    let mut out = String::new();
    let mut inner = s[1..s.len() - 1].chars().peekable();
    while let Some(c) = inner.next() {
        match inner.peek() {
            Some(n) if c == '\\' && n.is_ascii_punctuation() => {}
            _ => out.push(c),
        }
    }
    Some(out)
}

fn title_then_close(s: &str) -> Option<usize> {
    let blanks = |t: &str| t.len() - t.trim_start_matches([' ', '\t']).len();
    let at = blanks(s);
    let t = &s[at..];
    let (open, close) = match t.chars().next()? {
        '"' => ('"', '"'),
        '\'' => ('\'', '\''),
        '(' => ('(', ')'),
        _ => return None,
    };
    let mut chars = t.char_indices().skip(1);
    while let Some((p, c)) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            // a `(title)` holds no unescaped `(`
            c if c == open && open == '(' => return None,
            c if c == close => {
                let end = at + p + 1;
                let more = blanks(&s[end..]);
                return s[end + more..].starts_with(')').then_some(end + more);
            }
            _ => {}
        }
    }
    None
}

/// Find `- [ ]` / `* [x]` / `1. [ ]` tasks, skipping fenced code.
pub fn find_tasks(text: &str) -> Vec<Task> {
    // a task in a comment is no task (EDIT-157)
    let text = &*comments::mask(text);
    let code = fenced_code_lines(text);
    let mut out = Vec::new();
    for (li, (off, line)) in lines_with_offsets(text).into_iter().enumerate() {
        if code.get(li).copied().unwrap_or(false) {
            continue;
        }
        if let Some((check_rel, done, rest, indent)) = parse_task_line(line) {
            let text = rest.trim().to_string();
            let due = find_due(&text);
            let kind = task_kind(line.as_bytes()[check_rel]);
            out.push(Task { line: li, check_offset: off + check_rel, done, kind, text, indent, due });
        }
    }
    out
}

/// What the character inside the brackets of a task says (TASK-006): `Some(true)` for `x` or `X`
/// (done), `Some(false)` for a space and for a custom mark (open: any ASCII punctuation other
/// than a bracket, such as `?`, `!`, `-`, `/`, `>`; a letter or digit is none, so `- [1] Smith`
/// of a reference list stays a list), `None` for anything else.
pub fn check_state(c: u8) -> Option<bool> {
    match c {
        b' ' => Some(false),
        b'x' | b'X' => Some(true),
        c if c.is_ascii_punctuation() && c != b'[' && c != b']' => Some(false),
        _ => None,
    }
}

/// If `line` is a task, returns (offset of check char, done, text after `] `, indent).
pub fn parse_task_line(line: &str) -> Option<(usize, bool, &str, usize)> {
    let indent = line.len() - line.trim_start().len();
    let t = &line[indent..];
    let after_marker = if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") {
        2
    } else {
        let digits = t.bytes().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")) {
            digits + 2
        } else {
            return None;
        }
    };
    let rest = &t[after_marker..];
    let rb = rest.as_bytes();
    if rb.len() >= 3 && rb[0] == b'[' && rb[2] == b']' && (rb.len() == 3 || rb[3] == b' ') {
        let text = if rest.len() > 4 { &rest[4..] } else { "" };
        // a custom mark with a done stamp is done (TASK-007); a space with one is not
        let done = check_state(rb[1])? || (rb[1] != b' ' && done_stamp(text).is_some());
        return Some((indent + after_marker + 1, done, text, indent));
    }
    None
}

fn find_due(text: &str) -> Option<String> {
    for key in ["📅", "due:", "@due("] {
        if let Some(p) = text.find(key) {
            let rest = text[p + key.len()..].trim_start();
            // (get: the 10th byte may be inside a character, as in "due:Müllabfuhr")
            if let Some(d) = rest.get(..10) {
                let ok = d.bytes().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == b'-' } else { c.is_ascii_digit() });
                if ok {
                    return Some(d.to_string());
                }
            }
        }
    }
    None
}

/// Whether the byte `at` of `text` is the mark between the brackets of a task, also of one behind quote marks (TASK-012). Comments are blank here,
/// as where the tasks are found and drawn (EDIT-157).
fn is_task_mark(text: &str, at: usize) -> bool {
    let text = &*comments::mask(text);
    let (Some(before), Some(after)) = (text.get(..at), text.get(at..)) else { return false };
    let start = before.rfind('\n').map_or(0, |n| n + 1);
    let end = after.find('\n').map_or(text.len(), |n| at + n);
    let mut item = text[start..end].trim_end_matches('\r');
    while let Some(quoted) = item.trim_start().strip_prefix('>') {
        item = quoted;
    }
    let cut = text[start..end].trim_end_matches('\r').len() - item.len();
    parse_task_line(item).is_some_and(|(mark, ..)| start + cut + mark == at)
}

/// Toggle a task checkbox at `check_offset` in `text`. Returns true if changed; a place that is not the mark of a task changes nothing (TASK-012).
pub fn toggle_task_at(text: &mut String, check_offset: usize) -> bool {
    if !is_task_mark(text, check_offset) {
        return false;
    }
    match text.as_bytes().get(check_offset) {
        Some(b' ') => {
            text.replace_range(check_offset..check_offset + 1, "x");
            true
        }
        Some(b'x') | Some(b'X') => {
            text.replace_range(check_offset..check_offset + 1, " ");
            true
        }
        // a custom mark stays; a tick puts a done stamp at the end of the line, an untick takes it away (TASK-007)
        Some(c) if check_state(*c).is_some() => {
            let line_start = check_offset - text[..check_offset].rfind('\n').map_or(check_offset, |n| check_offset - n - 1);
            let line_end = text[check_offset..].find('\n').map_or(text.len(), |n| check_offset + n);
            let line = &text[line_start..line_end];
            let body = line.strip_suffix('\r').unwrap_or(line);
            let from = check_offset - line_start + 1;
            match body.get(from..).and_then(done_stamp) {
                Some(stamp) => text.replace_range(line_start + from + stamp.start..line_start + from + stamp.end, ""),
                None => {
                    let end = line_start + body.trim_end().len();
                    let today = crate::panels::today().unwrap_or_default();
                    text.insert_str(end, &format!(" {DONE_STAMP} {today}"));
                }
            }
            true
        }
        _ => false,
    }
}

/// `#tags` in text (not inside code, not headings). Returns (byte range, tag without '#').
/// Tags in the note's properties at the top: `tags: [a, b]`, `tags: a, b` or a `- a` list.
pub fn frontmatter_tags(text: &str) -> Vec<String> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return vec![];
    }
    let mut out = Vec::new();
    let mut in_list = false;
    for l in lines {
        if l.trim() == "---" {
            break;
        }
        let clean = |s: &str| s.trim().trim_matches(|c| c == '"' || c == '\'').trim_start_matches('#').to_string();
        if in_list {
            if let Some(item) = l.trim_start().strip_prefix("- ") {
                out.push(clean(item));
                continue;
            }
            in_list = false;
        }
        if let Some(rest) = l.strip_prefix("tags:").or_else(|| l.strip_prefix("tag:")) {
            let rest = rest.trim().trim_start_matches('[').trim_end_matches(']');
            if rest.is_empty() {
                in_list = true;
            }
            out.extend(rest.split(|c: char| c == ',' || c.is_whitespace()).map(clean));
        }
    }
    out.retain(|t| !t.is_empty());
    out
}

pub fn find_tags(text: &str) -> Vec<(Range<usize>, String)> {
    // a tag in a comment is no tag (EDIT-157)
    let text = &*comments::mask(text);
    let code = fenced_code_lines(text);
    let mut out = Vec::new();
    for (li, (off, line)) in lines_with_offsets(text).into_iter().enumerate() {
        if code.get(li).copied().unwrap_or(false) {
            continue;
        }
        let mut codes = inline_code_ranges(line);
        // the colour in `<mark style="background: #FFFF00;">` is no tag (EDIT-028)
        codes.extend(crate::colour_tags::open_tags(line));
        // a "#" inside a [[link]] is part of the link (heading or file name), not a tag
        let mut from = 0;
        while let Some(st) = line[from..].find("[[").map(|p| p + from) {
            match line[st..].find("]]") {
                Some(e) => {
                    codes.push(st..st + e + 2);
                    from = st + e + 2;
                }
                None => break,
            }
        }
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'#' && (i == 0 || b[i - 1] == b' ' || b[i - 1] == b'\t' || b[i - 1] == b'(') && !in_ranges(i, &codes) {
                let rest = &line[i + 1..];
                let len: usize = rest.char_indices().take_while(|(_, c)| c.is_alphanumeric() || *c == '_' || *c == '-' || *c == '/').map(|(_, c)| c.len_utf8()).sum();
                let tag = &rest[..len];
                if len > 0 && !tag.chars().all(|c| c.is_ascii_digit()) {
                    out.push((off + i..off + i + 1 + len, tag.to_string()));
                    i += 1 + len;
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

// ------------------------------------------------------------------ footnotes (EDIT-050)

/// A footnote reference `[^label]` in a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootnoteRef {
    /// 0-based line number
    pub line: usize,
    /// byte range of `[^label]` in the line
    pub range: Range<usize>,
    pub label: String,
}

/// A footnote definition `[^label]: text` with the lines it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootnoteDef {
    pub label: String,
    /// the lines of the definition (0-based, end excluded): its first line and the indented ones after it
    pub lines: Range<usize>,
    /// byte range of `[^label]:` in the first line
    pub marker: Range<usize>,
}

/// The footnotes of a note: references and definitions, in the order of the text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Footnotes {
    pub refs: Vec<FootnoteRef>,
    pub defs: Vec<FootnoteDef>,
    /// the inline footnotes `^[text]` (EDIT-167), numbered together with the references
    pub inline: Vec<InlineNote>,
}

/// An inline footnote `^[text]` in a note (EDIT-167): a footnote that carries its own text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineNote {
    /// 0-based line number
    pub line: usize,
    /// byte range of the whole `^[text]` in the line
    pub range: Range<usize>,
    /// byte range of the text inside the brackets, in the line
    pub text: Range<usize>,
    /// its number: its place among the footnote marks of the note (a label counts at its first
    /// reference), starting at 1
    pub number: usize,
}

/// The start of the label that stands for an inline footnote where an export turns it into a
/// definition (EDIT-167): `shale-inline-<number>`.
pub const INLINE_LABEL_PREFIX: &str = "shale-inline-";

/// What a footnote mark shows for `label`: the label, for the label of an inline footnote that an
/// export wrote (EDIT-167) its number, and for that of a note embedded in an export (EDIT-320) the label of that note.
pub fn footnote_mark_text(label: &str) -> &str {
    // the label of a footnote of an embedded note (EDIT-320) shows as it is written in that note
    if let Some(own) = footnote_embed::embed_label_parts(label) {
        return own;
    }
    label.strip_prefix(INLINE_LABEL_PREFIX).filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())).unwrap_or(label)
}

impl Footnotes {
    /// The (first) definition of `label`.
    pub fn def(&self, label: &str) -> Option<&FootnoteDef> {
        self.defs.iter().find(|d| d.label == label)
    }

    /// The first reference to `label`.
    pub fn first_ref(&self, label: &str) -> Option<&FootnoteRef> {
        self.refs.iter().find(|r| r.label == label)
    }

    /// The labels that have a definition.
    pub fn defined(&self) -> std::collections::HashSet<String> {
        self.defs.iter().map(|d| d.label.clone()).collect()
    }

    /// The definition that has `line` as its first line.
    pub fn def_at(&self, line: usize) -> Option<&FootnoteDef> {
        self.defs.iter().find(|d| d.lines.start == line)
    }

    /// Whether `line` is an indented line after the first line of a definition.
    pub fn is_continuation(&self, line: usize) -> bool {
        self.defs.iter().any(|d| d.lines.start < line && line < d.lines.end)
    }
}

fn is_footnote_label_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

/// The `[^label]:` that starts a line: its label and its byte range.
pub fn footnote_def_marker(line: &str) -> Option<(String, Range<usize>)> {
    let rest = line.strip_prefix("[^")?;
    let len: usize = rest.chars().take_while(|c| is_footnote_label_char(*c)).map(char::len_utf8).sum();
    (len > 0 && rest[len..].starts_with("]:")).then(|| (rest[..len].to_string(), 0..2 + len + 2))
}

/// Whether a line continues a footnote definition: indented by 2 spaces (as Obsidian reads it) or
/// more, or a tab, and not blank (EDIT-164).
pub fn is_footnote_continuation(line: &str) -> bool {
    (line.starts_with("  ") || line.starts_with('\t')) && !line.trim().is_empty()
}

/// The footnote references in one line, not the ones in inline code and not the label of a
/// definition at the start of the line. Ranges are in the line.
pub fn footnote_refs_in_line(line: &str) -> Vec<(Range<usize>, String)> {
    if !line.contains("[^") {
        return Vec::new();
    }
    let code = inline_code_ranges(line);
    let own = footnote_def_marker(line).map(|(_, r)| r);
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = line[from..].find("[^") {
        let at = from + p;
        from = at + 2;
        let rest = &line[at + 2..];
        let len: usize = rest.chars().take_while(|c| is_footnote_label_char(*c)).map(char::len_utf8).sum();
        if len == 0 || !rest[len..].starts_with(']') || in_ranges(at, &code) || own.as_ref().is_some_and(|r| r.start == at) {
            continue;
        }
        let end = at + 2 + len + 1;
        out.push((at..end, rest[..len].to_string()));
        from = end;
    }
    out
}

/// The inline footnotes `^[text]` in one line, as the range of the whole footnote and the range of
/// its text (EDIT-167). The text ends at the `]` that matches the `[` (brackets inside are balanced;
/// a backtick span inside is skipped; `\]` is no bracket). Not in inline code, not in math, not
/// after a backslash, not empty, and one that does not close in the line is none. A `^[` inside the
/// text is plain text.
pub fn inline_notes_in_line(line: &str) -> Vec<(Range<usize>, Range<usize>)> {
    if !line.contains("^[") {
        return Vec::new();
    }
    let code = inline_code_ranges(line);
    let math: Vec<Range<usize>> = if line.contains('$') { find_math(line).into_iter().map(|m| m.range).collect() } else { Vec::new() };
    let b = line.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = line[from..].find("^[") {
        let at = from + p;
        from = at + 2;
        if in_ranges(at, &code) || in_ranges(at, &math) || (at > 0 && b[at - 1] == b'\\') {
            continue;
        }
        let mut depth = 1;
        let mut i = at + 2;
        let mut end = None;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 1,
                b'`' => {
                    if let Some(e) = line[i + 1..].find('`') {
                        i += e + 1;
                    }
                }
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i);
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let Some(end) = end else { continue };
        if line[at + 2..end].trim().is_empty() {
            continue;
        }
        out.push((at..end + 1, at + 2..end));
        from = end + 1;
    }
    out
}

/// The footnotes of a note (EDIT-050, EDIT-167). Fenced code and front matter hold none.
pub fn find_footnotes(text: &str) -> Footnotes {
    // what a comment holds is no footnote (EDIT-154): its characters are spaces, every offset stays
    let text = &*comments::mask(text);
    let code = fenced_code_lines(text);
    let front = front_matter_lines(text);
    let lines = lines_with_offsets(text);
    let mut out = Footnotes::default();
    let mut li = 0;
    while li < lines.len() {
        let line = lines[li].1;
        if li < front || code.get(li).copied().unwrap_or(false) {
            li += 1;
            continue;
        }
        let is_def = footnote_def_marker(line).is_some();
        let inside = if is_def { Vec::new() } else { inline_notes_in_line(line) };
        for (range, text) in &inside {
            out.inline.push(InlineNote { line: li, range: range.clone(), text: text.clone(), number: 0 });
        }
        for (range, label) in footnote_refs_in_line(line) {
            // a reference inside an inline footnote is part of its text
            if !inside.iter().any(|(r, _)| r.contains(&range.start)) {
                out.refs.push(FootnoteRef { line: li, range, label });
            }
        }
        if let Some((label, marker)) = footnote_def_marker(line) {
            let mut end = li + 1;
            while end < lines.len() && !code.get(end).copied().unwrap_or(false) && is_footnote_continuation(lines[end].1) {
                for (range, label) in footnote_refs_in_line(lines[end].1) {
                    out.refs.push(FootnoteRef { line: end, range, label });
                }
                end += 1;
            }
            out.defs.push(FootnoteDef { label, lines: li..end, marker });
            li = end;
            continue;
        }
        li += 1;
    }
    out.number_inline();
    out
}

impl Footnotes {
    /// Give the inline footnotes their numbers: the marks of the note in the order of the text, a
    /// reference to a defined label counted at its first place only (EDIT-167).
    fn number_inline(&mut self) {
        if self.inline.is_empty() {
            return;
        }
        let defined = self.defined();
        let mut marks: Vec<(usize, usize, Option<&str>)> = self.refs.iter().filter(|r| defined.contains(&r.label)).map(|r| (r.line, r.range.start, Some(r.label.as_str()))).collect();
        marks.extend(self.inline.iter().map(|n| (n.line, n.range.start, None)));
        marks.sort_by_key(|m| (m.0, m.1));
        let mut seen = std::collections::HashSet::new();
        let mut next = 0;
        let mut numbers = Vec::new();
        for (line, start, label) in marks {
            match label {
                Some(l) => next += usize::from(seen.insert(l)),
                None => {
                    next += 1;
                    numbers.push(((line, start), next));
                }
            }
        }
        for n in &mut self.inline {
            n.number = numbers.iter().find(|(k, _)| *k == (n.line, n.range.start)).map_or(0, |(_, v)| *v);
        }
    }
}

/// The text of a note with every inline footnote `^[text]` turned into a reference
/// `[^shale-inline-N]` and a definition `[^shale-inline-N]: text` at the end of the note (EDIT-167),
/// so that the exports, which know references and definitions, write it as a footnote. Lines
/// that hold no inline footnote stay where they are.
pub fn inline_notes_as_definitions(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains("^[") {
        return std::borrow::Cow::Borrowed(text);
    }
    let notes = find_footnotes(text);
    if notes.inline.is_empty() {
        return std::borrow::Cow::Borrowed(text);
    }
    let lines = lines_with_offsets(text);
    let mut out = text.to_string();
    for n in notes.inline.iter().rev() {
        let at = lines[n.line].0;
        out.replace_range(at + n.range.start..at + n.range.end, &format!("[^{INLINE_LABEL_PREFIX}{}]", n.number));
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push('\n');
    for n in &notes.inline {
        let at = lines[n.line].0;
        out.push_str(&format!("[^{INLINE_LABEL_PREFIX}{}]: {}\n", n.number, text[at + n.text.start..at + n.text.end].trim()));
    }
    std::borrow::Cow::Owned(out)
}

thread_local! {
    /// The labels that have a definition in the note that is being drawn (EDIT-050).
    static DEFINED: std::cell::RefCell<std::collections::HashSet<String>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

/// The labels that have a definition, in force while this value lives: the inline layout of the
/// reading view, tables and the PDF export shows a reference as a footnote mark only for these
/// (EDIT-050). The labels before come back when it is dropped.
pub struct DefinedFootnotes(std::collections::HashSet<String>);

impl DefinedFootnotes {
    pub fn set(labels: std::collections::HashSet<String>) -> Self {
        DefinedFootnotes(DEFINED.with(|d| std::mem::replace(&mut *d.borrow_mut(), labels)))
    }
}

impl Drop for DefinedFootnotes {
    fn drop(&mut self) {
        DEFINED.with(|d| *d.borrow_mut() = std::mem::take(&mut self.0));
    }
}

/// The labels set by [`DefinedFootnotes`].
pub fn defined_footnotes_in_scope() -> std::collections::HashSet<String> {
    DEFINED.with(|d| d.borrow().clone())
}

/// Whether the note being drawn has a definition for `label` (see [`DefinedFootnotes`]).
pub fn footnote_is_defined(label: &str) -> bool {
    DEFINED.with(|d| d.borrow().contains(label))
}

// ------------------------------------------------------------------ math (EDIT-046)

/// A formula in a note: `$…$`, `$$…$$` or a ```` ```math ```` block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MathSpan {
    /// the whole formula with its delimiters, bytes of the text
    pub range: Range<usize>,
    /// the TeX inside the delimiters
    pub tex: Range<usize>,
    /// `$$…$$` and ```` ```math ````: typeset in display style
    pub display: bool,
    /// the formula takes whole lines (`$$` on lines of their own, a `math` fence, or `$$…$$` alone
    /// on its line): it is drawn centred on its own
    pub block: bool,
    /// the lines it takes (0-based, end excluded)
    pub lines: Range<usize>,
}

/// The formulas of a note, in the order of the text (EDIT-046). Inline math is `$…$` where the
/// opening `$` is not followed by a space and the closing one is not preceded by a space nor
/// followed by a digit, on one line; `\$` is a dollar sign. Display math is `$$…$$` on one line,
/// or `$$` on lines of their own around other lines; a ```` ```math ```` fence is display math too.
/// Nothing in code, in other fences or in the front matter counts.
pub fn find_math(text: &str) -> Vec<MathSpan> {
    let lines = lines_with_offsets(text);
    let mut out = Vec::new();
    let mut li = front_matter_lines(text);
    // inside a fence: its mark, and for a math fence the line and the byte where the body starts
    let mut fence: Option<(FenceMark, Option<(usize, usize)>)> = None;
    while li < lines.len() {
        let (off, line) = lines[li];
        match (fence, FenceMark::open(line)) {
            (Some((mark, open)), _) => {
                if mark.closes(line) {
                    if let Some((first, body)) = open {
                        let end = off + line.len();
                        out.push(MathSpan { range: lines[first].0..end, tex: body..off.saturating_sub(1).max(body), display: true, block: true, lines: first..li + 1 });
                    }
                    fence = None;
                }
            }
            (None, Some(mark)) => {
                let math = mark.ch == '`' && is_math_info(line.trim_start()[mark.len..].trim());
                fence = Some((mark, math.then(|| (li, off + line.len() + 1))));
            }
            (None, None) if line.trim() == "$$" => {
                let close = (li + 2..lines.len()).find_map(|k| closes_display(lines[k].1).map(|end| (k, end)));
                if let Some((k, end)) = close {
                    let body = off + line.len() + 1;
                    out.push(MathSpan { range: off..lines[k].0 + end, tex: body..lines[k].0 - 1, display: true, block: true, lines: li..k + 1 });
                    li = k;
                }
            }
            (None, None) => inline_math(line, off, li, &mut out),
        }
        li += 1;
    }
    out
}

/// Whether the info string of a fence says math: `math`, or `math {#eq:energy}` with the label of
/// the equation (EDIT-122, ADR-0039 §2).
fn is_math_info(info: &str) -> bool {
    let Some(rest) = info.get(..4).filter(|w| w.eq_ignore_ascii_case("math")).map(|_| &info[4..]) else { return false };
    let label = rest.trim();
    rest.is_empty() || (rest.starts_with(' ') && citations::parse_label(label).is_some_and(|(kind, _, len)| kind == citations::Kind::Equation && len == label.len()))
}

/// Whether `line` closes a `$$` block: where the formula ends in the line, `None` when it does not.
/// A closing `$$` stands alone or is followed by the label of the equation (`$$ {#eq:energy}`).
pub(crate) fn closes_display(line: &str) -> Option<usize> {
    if line.trim() == "$$" {
        return Some(line.len());
    }
    let lead = line.len() - line.trim_start().len();
    let label = line[lead..].strip_prefix("$$")?.trim();
    citations::parse_label(label).is_some_and(|(kind, _, len)| kind == citations::Kind::Equation && len == label.len()).then_some(lead + 2)
}

/// The formulas inside one line (see [`find_math`]).
fn inline_math(line: &str, off: usize, li: usize, out: &mut Vec<MathSpan>) {
    let b = line.as_bytes();
    let code = inline_code_ranges(line);
    let mut i = 0;
    // the first position after `from` where `want` (`$` or `$$`) stands, outside code and not escaped
    let find = |from: usize, want: &str| -> Option<usize> {
        let mut k = from;
        while k < b.len() {
            if b[k] == b'\\' {
                k += 1 + line[k + 1..].chars().next().map_or(0, char::len_utf8);
            } else if let Some(r) = code.iter().find(|r| r.contains(&k)) {
                k = r.end;
            } else if b[k..].starts_with(want.as_bytes()) {
                return Some(k);
            } else {
                k += 1;
            }
        }
        None
    };
    while i < b.len() {
        if b[i] == b'\\' {
            i += 1 + line[i + 1..].chars().next().map_or(0, char::len_utf8);
        } else if let Some(r) = code.iter().find(|r| r.contains(&i)) {
            i = r.end;
        } else if b[i] != b'$' {
            i += 1;
        } else if b.get(i + 1) == Some(&b'$') {
            match find(i + 2, "$$").filter(|&j| !line[i + 2..j].trim().is_empty()) {
                Some(j) => {
                    // alone on its line: nothing before it, and nothing after it but the label of an equation (EDIT-128)
                    let after = line[j + 2..].trim();
                    let alone = line[..i].trim().is_empty() && (after.is_empty() || citations::parse_label(after).is_some_and(|(kind, _, len)| kind == citations::Kind::Equation && len == after.len()));
                    out.push(MathSpan { range: off + i..off + j + 2, tex: off + i + 2..off + j, display: true, block: alone, lines: li..li + 1 });
                    i = j + 2;
                }
                None => i += 2,
            }
        } else {
            let opens = line[i + 1..].chars().next().is_some_and(|c| !c.is_whitespace());
            let mut from = i + 1;
            let close = loop {
                let Some(j) = opens.then(|| find(from, "$")).flatten() else { break None };
                let ok = j > i + 1 && !line[..j].ends_with(char::is_whitespace) && !b.get(j + 1).is_some_and(u8::is_ascii_digit);
                if ok {
                    break Some(j);
                }
                from = j + 1;
            };
            match close {
                Some(j) => {
                    out.push(MathSpan { range: off + i..off + j + 1, tex: off + i + 1..off + j, display: false, block: false, lines: li..li + 1 });
                    i = j + 1;
                }
                None => i += 1,
            }
        }
    }
}

/// The lines of a text whose first line is an opening `---` that no closing `---` line follows: from that line to the first one that is neither blank nor a
/// `#` comment, without their line ends and trailing blanks. `None` when the text does not begin so.
pub fn unclosed_head(text: &str) -> Option<Vec<&str>> {
    let mut lines = text.split('\n').map(str::trim_end);
    let first = lines.next().filter(|l| l.trim_start() == "---")?;
    if front_matter_lines(text) != 0 {
        return None;
    }
    let mut head = vec![first];
    for l in lines {
        head.push(l);
        if !l.is_empty() && !l.trim_start().starts_with('#') {
            break;
        }
    }
    Some(head)
}

/// Whether `text` begins with an opening `---` without a closing line and what follows it can still become front matter (VAULT-045): nothing yet, a `key:`
/// line, a `...` end, or the line that is being typed (the last one, without a line end). Anything else under the `---` is a horizontal rule and text.
/// No writer puts front matter in front of a block that is being typed.
pub fn block_being_typed(text: &str) -> bool {
    let Some(head) = unclosed_head(text) else { return false };
    let is_key = |l: &str| !l.starts_with([' ', '\t', '-', '[', '{', '*', '>', '|', '!', '&', '%', '@', '`']) && l.split_once(':').is_some_and(|(k, v)| !k.is_empty() && (v.is_empty() || v.starts_with([' ', '\t'])));
    match head.last().filter(|l| head.len() > 1 && !l.is_empty() && !l.trim_start().starts_with('#')) {
        None => true,
        Some(l) => text.split('\n').count() == head.len() || *l == "..." || is_key(l),
    }
}

/// How many lines the front matter (`---` … `---` at the top) takes; 0 when there is none.
pub fn front_matter_lines(text: &str) -> usize {
    let mut lines = text.split('\n');
    if lines.next().map(str::trim) != Some("---") {
        return 0;
    }
    lines.position(|l| l.trim() == "---").map_or(0, |p| p + 2)
}

/// The text of one YAML scalar: the quotes around it are removed; in a double-quoted one the
/// escapes are decoded (`\"`, `\\`, `\/`, `\n`, `\t`, `\r`, `\0`, `\xNN`, `\uNNNN`, `\UNNNNNNNN`; an
/// unknown escape stays as written), in a single-quoted one `''` is one `'`. A plain value is kept
/// as it is (EDIT-067).
pub(crate) fn yaml_scalar(v: &str) -> String {
    let v = v.trim();
    let quoted_by = |q: char| v.len() >= 2 && v.starts_with(q) && v.ends_with(q);
    if quoted_by('\'') {
        return v[1..v.len() - 1].replace("''", "'");
    }
    if !quoted_by('"') {
        return v.to_string();
    }
    let mut out = String::new();
    let mut chars = v[1..v.len() - 1].chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let rest = chars.as_str();
        let hex = |n: usize| rest.get(1..1 + n).filter(|h| h.chars().all(|c| c.is_ascii_hexdigit())).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
        let Some(e) = chars.next() else {
            out.push('\\');
            break;
        };
        let (decoded, digits): (Option<char>, usize) = match e {
            '"' | '\\' | '/' => (Some(e), 0),
            'n' => (Some('\n'), 0),
            't' => (Some('\t'), 0),
            'r' => (Some('\r'), 0),
            '0' => (Some('\0'), 0),
            'x' => (hex(2), 2),
            'u' => (hex(4), 4),
            'U' => (hex(8), 8),
            _ => (None, 0),
        };
        match decoded {
            Some(d) => {
                out.push(d);
                chars.by_ref().take(digits).for_each(drop);
            }
            None => {
                out.push('\\');
                out.push(e);
            }
        }
    }
    out
}

/// The length of the `[[link]]` at the start of `s`: none when it does not start with one or the link is not closed before another bracket.
fn leading_wiki_link(s: &str) -> Option<usize> {
    let inner = s.strip_prefix("[[")?;
    let end = inner.find(['[', ']'])?;
    (end > 0 && inner[end..].starts_with("]]")).then_some(end + 4)
}

/// The links of a value that is one `[[link]]` or a row of them separated by commas, each whole (EDIT-477); none for any other value, so
/// that `[a, b]` and `[[[a]], [[b]]]` stay flow lists. A comment after the last link and a comma after it are allowed.
pub(crate) fn link_row(value: &str) -> Option<Vec<&str>> {
    let mut rest = value.trim();
    let mut links = vec![];
    loop {
        let len = leading_wiki_link(rest)?;
        links.push(&rest[..len]);
        let after = &rest[len..];
        let next = after.trim_start();
        if next.is_empty() || (next.starts_with('#') && next.len() < after.len()) {
            return Some(links);
        }
        let comma = next.strip_prefix(',')?;
        rest = comma.trim_start();
        if rest.is_empty() || (rest.starts_with('#') && rest.len() < comma.len()) {
            return Some(links);
        }
    }
}

/// The items of a flow list (`a, "b, c", 'd'`): cut at the commas outside quotes.
pub(crate) fn yaml_flow_items(inner: &str) -> Vec<&str> {
    let (mut items, mut from, mut quote, mut escaped, mut whole) = (Vec::new(), 0, None, false, 0);
    for (i, c) in inner.char_indices() {
        // the comma of `[[Doe, Anna]]` ends no item (EDIT-477)
        if i < whole {
            continue;
        }
        match (quote, c) {
            (Some('"'), _) if escaped => escaped = false,
            (Some('"'), '\\') => escaped = true,
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') if inner[from..i].trim().is_empty() => quote = Some(c),
            (None, '[') => whole = i + leading_wiki_link(&inner[i..]).unwrap_or(0),
            (None, ',') => {
                items.push(&inner[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    items.push(&inner[from..]);
    items
}

/// The properties of the front matter as (key in lower case, values): `key: value` has one value,
/// `key: [a, b]`, a row of links `key: [[a]], [[b]]` ([`link_row`]) and a list of `- item` lines have several, `key: |` takes its indented lines.
/// Quotes around a value are removed and their escapes decoded (`yaml_scalar`, EDIT-067); nothing
/// else is interpreted (no dates, no numbers, no nesting).
pub fn front_matter_values(text: &str) -> Vec<(String, Vec<String>)> {
    front_matter_entries(text).into_iter().map(|(k, v, _)| (k, v)).collect()
}

/// A line of the front matter without its YAML comment: a `#` at the start of the line or after white space, outside quotes, ends it (`title: x # private`). The tree reads
/// only the values of the keys it needs, but a value is the text up to the end of the line, so the comment would be part of it (#1460).
pub(crate) fn cut_yaml_comment(line: &str) -> &str {
    let (mut quote, mut escaped, mut before, mut last) = (None::<char>, false, true, '\0');
    for (i, c) in line.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            // a quote opens a value only where a value can start
            None if (c == '"' || c == '\'') && matches!(last, '\0' | ':' | '-' | '[' | ',') => quote = Some(c),
            None if c == '#' && before => return line[..i].trim_end(),
            None => {}
        }
        before = c.is_whitespace();
        if !before {
            last = c;
        }
    }
    line
}

/// The text with the YAML comments of its front matter cut off, to read the properties from (`sink_doc`, and the text the tree form of a sink is made of, `sinks::stripped::gate`).
pub fn without_yaml_comments(text: &str) -> String {
    let front = front_matter_lines(text);
    text.split('\n').enumerate().map(|(i, l)| if i < front { cut_yaml_comment(l) } else { l }).collect::<Vec<_>>().join("\n")
}

/// `front_matter_values` plus, per key, whether its value was written as one plain string
/// (`key: a, b`), not as a list, a flow list or a block.
pub(crate) fn front_matter_entries(text: &str) -> Vec<(String, Vec<String>, bool)> {
    let head = front_matter_head(text);
    if head.is_empty() {
        return vec![];
    }
    let kept = ENTRIES.with(|m| m.borrow_mut().get(head, |h| std::sync::Arc::new(scan_front_matter_entries(h))));
    Vec::clone(&kept)
}

/// The text of the front matter, from its first `---` to the closing `---` line; empty when there is none (an unclosed one is none).
pub(crate) fn front_matter_head(text: &str) -> &str {
    let mut at = 0;
    let mut lines = text.split('\n');
    if lines.next().map(str::trim) != Some("---") {
        return "";
    }
    at += text.find('\n').map_or(text.len(), |p| p + 1);
    for line in lines {
        if line.trim() == "---" {
            return &text[..at + line.len()];
        }
        at += line.len() + 1;
    }
    ""
}

/// The scan behind [`front_matter_entries`], of the text from [`front_matter_head`].
fn scan_front_matter_entries(text: &str) -> Vec<(String, Vec<String>, bool)> {
    let unquote = yaml_scalar;
    if front_matter_lines(text) == 0 {
        return vec![];
    }
    let mut lines = text.lines();
    lines.next();
    let mut out: Vec<(String, Vec<String>, bool)> = Vec::new();
    // the key whose following lines (a list or a block) are still being read
    let mut open: Option<usize> = None;
    for l in lines {
        if l.trim() == "---" {
            break;
        }
        let item = l.trim().strip_prefix("- ").or_else(|| (l.trim() == "-").then_some(""));
        match (open, item) {
            (Some(i), Some(it)) if l.starts_with(char::is_whitespace) || l.starts_with('-') => {
                out[i].1.push(unquote(it));
                continue;
            }
            (Some(i), _) if l.starts_with(char::is_whitespace) && !l.trim().is_empty() => {
                out[i].1.push(l.trim().to_string());
                continue;
            }
            _ => {}
        }
        let Some((key, value)) = l.split_once(':').filter(|(k, _)| !k.is_empty() && !k.starts_with(char::is_whitespace) && !k.starts_with('#')) else {
            continue;
        };
        let value = value.trim();
        // `[[a]], [[b]]` starts and ends like a flow list and is none: the links are the values, and one link is one plain value (EDIT-477)
        let row = link_row(value);
        let block = matches!(value, "" | "|" | ">" | "|-" | ">-");
        let scalar = row.as_ref().map_or_else(|| !block && !(value.starts_with('[') && value.ends_with(']')), |r| r.len() == 1);
        let values = match value {
            _ if row.is_some() => row.into_iter().flatten().map(str::to_string).collect(),
            "" | "|" | ">" | "|-" | ">-" => vec![],
            v if v.starts_with('[') && v.ends_with(']') => yaml_flow_items(&v[1..v.len() - 1]).into_iter().map(unquote).filter(|x| !x.is_empty()).collect(),
            v => vec![unquote(v)],
        };
        open = block.then_some(out.len());
        out.push((key.trim().to_lowercase(), values, scalar));
    }
    out
}

/// The other names of a note (LINK-020): the values of `aliases:` and `alias:` in its properties
/// (a list, `[a, b]` or one value), in order, each once (case ignored). A name that a link cannot
/// hold (it has `/`, `|`, `#`, `[` or `]`, or it is empty) is left out.
pub fn aliases(text: &str) -> Vec<String> {
    if !text.starts_with("---") {
        return vec![];
    }
    let mut out: Vec<String> = Vec::new();
    for (key, values, scalar) in front_matter_entries(text) {
        if key != "aliases" && key != "alias" {
            continue;
        }
        // `aliases: a, b` (one plain string) is the old comma form, as in Obsidian; a list item keeps its comma
        let values: Vec<String> = if scalar { values.iter().flat_map(|v| v.split(',').map(str::to_string).collect::<Vec<_>>()).collect() } else { values };
        for v in values {
            let v = v.trim();
            if v.is_empty() || v.contains(['/', '|', '#', '[', ']']) || out.iter().any(|o| o.to_lowercase() == v.to_lowercase()) {
                continue;
            }
            out.push(v.to_string());
        }
    }
    out
}

/// The `title:` property of a note (VAULT-052): its first non-empty value.
pub fn title_property(text: &str) -> Option<String> {
    if !text.starts_with("---") {
        return None;
    }
    let (_, values, _) = front_matter_entries(text).into_iter().find(|(k, _, _)| k.trim().eq_ignore_ascii_case("title"))?;
    values.into_iter().map(|v| v.trim().to_string()).find(|v| !v.is_empty())
}

/// Headings: (line number, level, title). Fenced code, `$$` math blocks and front matter hold none.
pub fn find_headings(text: &str) -> Vec<(usize, usize, String)> {
    let mut code = fenced_code_lines(text);
    let front = front_matter_lines(text);
    if text.contains("$$") {
        for m in find_math(text).into_iter().filter(|m| m.block) {
            for line in m.lines {
                code[line] = true;
            }
        }
    }
    let mut out = Vec::new();
    for (li, (_, line)) in lines_with_offsets(text).into_iter().enumerate() {
        if li < front || code.get(li).copied().unwrap_or(false) {
            continue;
        }
        if let Some(level) = heading_level(line) {
            out.push((li, level, line[level..].trim().to_string()));
        }
    }
    out
}

/// `text` with all its headings moved up by the same number of levels so that the highest becomes
/// `#` (`### a` / `#### b` → `# a` / `## b`); None when it has a `#` heading already or no heading
/// at all. Headings in fenced code and front matter, and all other text, stay as they are
/// (IMP-034, EDIT-038).
pub fn lift_headings(text: &str) -> Option<String> {
    if headings_are_structure(text) {
        return None;
    }
    let heads = find_headings(text);
    let by = heads.iter().map(|h| h.1).min()?.checked_sub(1).filter(|by| *by > 0)?;
    let lines = lines_with_offsets(text);
    let mut out = text.to_string();
    for (line, _, _) in heads.into_iter().rev() {
        let at = lines[line].0;
        out.replace_range(at..at + by, "");
    }
    Some(out)
}

/// The title of a heading as it reads: no inline markup, links by their shown text.
pub fn heading_plain(title: &str) -> String {
    let links: Vec<(LinkSpan, bool)> = find_links(title).into_iter().map(|l| (l, true)).collect();
    let (job, _, _) = crate::reader::inline_job(title, &links, 14.0, crate::theme::palette().text, false);
    job.text.trim().to_string()
}

/// The line of the first heading whose text is `heading`, ignoring case, surrounding spaces and
/// inline markup (LINK-015): `## **Plan** v2` is found by `Plan v2`.
pub fn find_heading(text: &str, heading: &str) -> Option<usize> {
    // `#^id` names a block, not a heading (LINK-009)
    if heading.trim_start().starts_with('^') {
        return blocks::find_block(text, heading);
    }
    let heads = find_headings(text);
    let same = |t: &str, want: &str| heading_plain(t).to_lowercase() == heading_plain(want).to_lowercase();
    // `A#B#C`: the heading C below a heading B below a heading A (LINK-023); a heading whose own
    // text holds a `#` is found by the whole text first
    if let Some(line) = heads.iter().find(|(_, _, t)| same(t, heading)).map(|h| h.0) {
        return Some(line);
    }
    let parts: Vec<&str> = heading.split('#').collect();
    if parts.len() < 2 {
        return None;
    }
    // each part is searched below the one before it, inside its section
    let (mut from, mut to, mut level) = (0, heads.len(), 0);
    let mut found = None;
    for part in parts {
        let i = heads[from..to].iter().position(|(_, l, t)| *l > level && same(t, part))? + from;
        // the section ends at the next heading that is not deeper
        to = heads[i + 1..to].iter().position(|(_, l, _)| *l <= heads[i].1).map_or(to, |e| e + i + 1);
        found = Some(heads[i].0);
        (from, level) = (i + 1, heads[i].1);
    }
    found
}

/// Is this a note of the chat archive (`type: chat-…` in its front matter, CHAT-404)? Its headings
/// are the senders' in a transcript (CHAT-432): not numbered, and no matter which levels they use.
pub fn is_chat_note(text: &str) -> bool {
    front_matter_values(text).into_iter().any(|(k, v)| k == "type" && v.iter().any(|t| t.trim().trim_matches('"').starts_with("chat-")))
}

/// Do the heading levels of this note carry meaning, so that nothing may shift them (EDIT-116)? A board's `##` headings are its
/// lanes (BOARD-002), a chat note's are the senders of a transcript (CHAT-432).
pub fn headings_are_structure(text: &str) -> bool {
    let text = crate::vault::without_mark(text);
    is_chat_note(text) || front_matter_values(text).into_iter().any(|(k, v)| k == "type" && v.iter().any(|t| t.trim().trim_matches(['"', '\'']).trim().eq_ignore_ascii_case("board")))
}

/// What the front matter's `numbered-headings:` says (`true`/`false`, `yes`/`no`); none when it has none or says something else.
pub fn numbered_headings_property(text: &str) -> Option<bool> {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return None;
    }
    for l in lines {
        if l.trim() == "---" {
            break;
        }
        if let Some(v) = l.strip_prefix("numbered-headings:") {
            match v.trim().trim_matches(|c| c == '"' || c == '\'').to_lowercase().as_str() {
                "true" | "yes" => return Some(true),
                "false" | "no" => return Some(false),
                _ => {}
            }
        }
    }
    None
}

/// Whether the headings of this note are numbered: the front matter's `numbered-headings:`
/// (`true`/`false`, `yes`/`no`) when it has one, else no for a note of the chat archive (CHAT-432),
/// else `vault_default` (CFG-042).
pub fn headings_numbered(text: &str, vault_default: bool) -> bool {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return vault_default;
    }
    for l in lines {
        if l.trim() == "---" {
            break;
        }
        if let Some(v) = l.strip_prefix("numbered-headings:") {
            match v.trim().trim_matches(|c| c == '"' || c == '\'').to_lowercase().as_str() {
                "true" | "yes" => return true,
                "false" | "no" => return false,
                _ => {}
            }
        }
    }
    vault_default && !is_chat_note(text)
}

/// The headings with their numbers (LINK-014): (line, level, title as in [`find_headings`], number
/// such as `1.2`). Every level is numbered by nesting from `#` (the note's title is its title line,
/// VAULT-025, not a heading); a heading deeper than the one before it but with nothing shallower
/// above it starts at 1. The number is always `Some` for a real heading; the `Option` stays so the
/// signature is stable for its callers.
pub fn heading_numbers(text: &str) -> Vec<(usize, usize, String, Option<String>)> {
    heading_numbers_from(text, &mut HeadingState::default())
}

/// The headings that are open at a place of a note, which the numbers of the headings after it go on from (EDIT-249): the level and
/// number of each open heading, how many children it has had, and how many headings came at the top.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct HeadingState {
    open: Vec<(usize, Vec<usize>, usize)>,
    top: usize,
}

impl HeadingState {
    /// The state after the headings of these levels, in the order of the note.
    #[cfg(test)]
    pub fn after(levels: impl IntoIterator<Item = usize>) -> HeadingState {
        let mut state = HeadingState::default();
        state.go_on(levels);
        state
    }

    /// The headings of these levels come, in the order of the note.
    pub fn go_on(&mut self, levels: impl IntoIterator<Item = usize>) {
        levels.into_iter().for_each(|level| {
            self.next(level);
        });
    }

    /// A heading of `level` comes: its number.
    fn next(&mut self, level: usize) -> Vec<usize> {
        while self.open.last().is_some_and(|(l, _, _)| *l >= level) {
            self.open.pop();
        }
        let number = match self.open.last_mut() {
            Some((_, n, kids)) => {
                *kids += 1;
                let mut n = n.clone();
                n.push(*kids);
                n
            }
            None => {
                self.top += 1;
                vec![self.top]
            }
        };
        self.open.push((level, number.clone(), 0));
        number
    }
}

/// The headings of `text` with their numbers, going on from `state` (the headings of the note before this text); `state` is left as
/// it is after the last heading.
pub fn heading_numbers_from(text: &str, state: &mut HeadingState) -> Vec<(usize, usize, String, Option<String>)> {
    let mut out = Vec::new();
    for (line, level, title) in find_headings(text) {
        let label = state.next(level).iter().map(usize::to_string).collect::<Vec<_>>().join(".");
        out.push((line, level, title, Some(label)));
    }
    out
}

/// `# Title` → Some(1). Requires a space after the hashes.
pub fn heading_level(line: &str) -> Option<usize> {
    let n = line.bytes().take_while(|c| *c == b'#').count();
    if (1..=6).contains(&n) && line.as_bytes().get(n) == Some(&b' ') {
        Some(n)
    } else {
        None
    }
}

/// Whether `line` is a page-break marker (PDF-020): a line of its own that holds an empty `<div>`
/// whose `style` has `page-break-after: always` (the form Obsidian writes), `page-break-before:
/// always`, `break-after: page` or `break-before: page`; case, spaces, either quote and a
/// trailing `;` do not matter. Whether the line is inside a code fence or the front matter is
/// [`page_break_lines`]'s to say.
pub fn page_break_line(line: &str) -> bool {
    let t = line.trim().to_ascii_lowercase();
    let Some(rest) = t.strip_prefix("<div") else { return false };
    let Some(rest) = rest.strip_prefix(char::is_whitespace) else { return false };
    let Some(rest) = rest.trim_start().strip_prefix("style") else { return false };
    let Some(rest) = rest.trim_start().strip_prefix('=') else { return false };
    let rest = rest.trim_start();
    let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { return false };
    let Some((style, rest)) = rest[1..].split_once(quote) else { return false };
    let Some(rest) = rest.trim_start().strip_prefix('>') else { return false };
    if rest.trim() != "</div>" {
        return false;
    }
    style.split(';').any(|decl| {
        let Some((name, value)) = decl.split_once(':') else { return false };
        matches!((name.trim(), value.trim()), ("page-break-after" | "page-break-before", "always") | ("break-after" | "break-before", "page"))
    })
}

/// The lines (indices) of `text` that are page-break markers (PDF-020): not those in a code
/// fence or the front matter.
pub fn page_break_lines(text: &str) -> Vec<usize> {
    let fenced = fenced_code_lines(text);
    let front = front_matter_lines(text);
    lines_with_offsets(text).iter().enumerate().filter(|(i, (_, l))| *i >= front && !fenced.get(*i).copied().unwrap_or(false) && page_break_line(l)).map(|(i, _)| i).collect()
}

/// How a paragraph is aligned (PDF-028). `Left` is no wrapper at all in what Shale writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
    Justify,
}

impl Align {
    /// The value of the `align` attribute of the wrapper that writes it.
    pub fn word(self) -> &'static str {
        match self {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "justify",
        }
    }

    /// The opening line of the wrapper that writes it: `<div align="center">`.
    pub fn open_line(self) -> String {
        format!("<div align=\"{}\">", self.word())
    }
}

/// The alignment an opening wrapper line asks for (PDF-028): a line of its own that holds
/// `<div align="center">` (also `right`, `justify` and `left`). Case, spaces around `=` and either
/// quote kind do not matter; another attribute, another tag, another value or text before or after
/// it on the line is no wrapper.
pub fn align_open_line(line: &str) -> Option<Align> {
    let t = line.trim().to_ascii_lowercase();
    let rest = t.strip_prefix("<div")?.strip_prefix(char::is_whitespace)?.trim_start().strip_prefix("align")?.trim_start().strip_prefix('=')?.trim_start();
    let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let (value, rest) = rest[1..].split_once(quote)?;
    if rest.trim() != ">" {
        return None;
    }
    match value.trim() {
        "left" => Some(Align::Left),
        "center" => Some(Align::Center),
        "right" => Some(Align::Right),
        "justify" => Some(Align::Justify),
        _ => None,
    }
}

/// Whether `line` is the closing line of a wrapper: `</div>` alone.
pub fn align_close_line(line: &str) -> bool {
    line.trim().eq_ignore_ascii_case("</div>")
}

/// A wrapper that aligns the paragraphs and headings between its two lines (PDF-028): the lines
/// (indices) of its opening and closing line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlignBlock {
    pub open: usize,
    pub close: usize,
    pub align: Align,
}

impl AlignBlock {
    /// Whether `line` is the opening or the closing line of the wrapper.
    pub fn is_edge(&self, line: usize) -> bool {
        line == self.open || line == self.close
    }

    /// Whether `line` is between the two lines of the wrapper.
    pub fn holds(&self, line: usize) -> bool {
        line > self.open && line < self.close
    }
}

/// The wrappers of `text` (PDF-028), in order: an opening line with the next `</div>` line after
/// it, as long as no other opening line comes first. An opening line without a closing one is
/// text; so is anything in a code fence or the front matter.
pub fn align_blocks(text: &str) -> Vec<AlignBlock> {
    let kept = ALIGN.with(|m| m.borrow_mut().get(text, |t| std::sync::Arc::new(scan_align_blocks(t))));
    Vec::clone(&kept)
}

/// The scan behind [`align_blocks`].
fn scan_align_blocks(text: &str) -> Vec<AlignBlock> {
    // a wrapper opens with `<div` (in any case): a note with no `<` has none (PERF-076)
    if !text.contains('<') {
        return Vec::new();
    }
    let fenced = fenced_code_lines(text);
    let front = front_matter_lines(text);
    let lines = lines_with_offsets(text);
    let plain = |i: usize| i >= front && !fenced.get(i).copied().unwrap_or(false);
    let mut out = Vec::new();
    let mut i = front;
    while i < lines.len() {
        let Some(align) = align_open_line(lines[i].1).filter(|_| plain(i)) else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < lines.len() && !(plain(j) && (align_close_line(lines[j].1) || align_open_line(lines[j].1).is_some())) {
            j += 1;
        }
        if j < lines.len() && align_close_line(lines[j].1) {
            out.push(AlignBlock { open: i, close: j, align });
            i = j + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// The alignment of line `line` of a note with these wrappers (PDF-028): that of the wrapper that
/// holds it, `None` outside every wrapper (and on the wrapper lines).
pub fn align_at(blocks: &[AlignBlock], line: usize) -> Option<Align> {
    blocks.iter().find(|b| b.holds(line)).map(|b| b.align)
}

/// Whether `line` is the opening or closing line of a wrapper.
pub fn is_align_edge(blocks: &[AlignBlock], line: usize) -> bool {
    blocks.iter().any(|b| b.is_edge(line))
}

/// The link's target as written in the text: `Projects/Old.md`, `../Old` (percent-decoded,
/// without `<…>`, `#heading` or `|alias`). Unlike [`LinkSpan::target`] it keeps a `.md`.
pub fn written_target(text: &str, link: &LinkSpan) -> String {
    let raw = text.get(link.target_range.clone()).unwrap_or("");
    if !link.markdown_style {
        return raw.trim().to_string();
    }
    let (_, core, _) = split_md_target(raw);
    let core = core.trim_start_matches('<').trim_end_matches('>');
    percent_decode(core.find('#').map_or(core, |p| &core[..p]))
}

/// Leading space, the target itself and trailing space of a markdown link's `(…)` part.
fn split_md_target(raw: &str) -> (&str, &str, &str) {
    let core = raw.trim();
    let lead = raw.len() - raw.trim_start().len();
    (&raw[..lead], core, &raw[lead + core.len()..])
}

/// The text that replaces `link.target_range` so the link points to `new_target` (a path or name
/// as it should be written, e.g. `Projects/New` or `New.md`). Everything else is kept: alias and
/// heading (outside the range for `[[…]]`), and for markdown links the `#heading`, `<…>` and the
/// spaces around the target. Markdown links without `<…>` get spaces and parentheses encoded.
pub fn replace_target(text: &str, link: &LinkSpan, new_target: &str) -> String {
    if !link.markdown_style {
        return new_target.to_string();
    }
    let raw = text.get(link.target_range.clone()).unwrap_or("");
    let (lead, core, trail) = split_md_target(raw);
    let angle = core.starts_with('<') && core.ends_with('>') && core.len() >= 2;
    let inner = if angle { &core[1..core.len() - 1] } else { core };
    let fragment = inner.find('#').map(|p| &inner[p..]).unwrap_or("");
    // `%`, `#` and parentheses are always encoded (the parser stops at the first `)` and splits
    // at `#`); spaces only outside `<…>`
    let mut target = String::with_capacity(new_target.len());
    for c in new_target.chars() {
        match c {
            '%' => target.push_str("%25"),
            ' ' if !angle => target.push_str("%20"),
            '(' => target.push_str("%28"),
            ')' => target.push_str("%29"),
            '#' => target.push_str("%23"),
            c => target.push(c),
        }
    }
    if angle {
        format!("{lead}<{target}{fragment}>{trail}")
    } else {
        format!("{lead}{target}{fragment}{trail}")
    }
}

/// [`replace_target`] for a move that gives a file a name that says nothing (a hash, ADDON-033): the byte range to
/// replace and its new text, which also give a link without display text the file's old `name` as its text, so the
/// reader keeps seeing the name. A wikilink gets `|name` (an embed's size stays last: `|name|300`, as IMP-103 writes
/// it), a Markdown link with an empty label gets the label `name`; a link that has display text keeps it. The range
/// starts at the label for a Markdown link and ends before the closing brackets for a wikilink, never beyond the link.
pub fn replace_target_showing(text: &str, link: &LinkSpan, new_target: &str, name: &str) -> (Range<usize>, String) {
    let plain = (link.target_range.clone(), replace_target(text, link, new_target));
    let name = crate::media::dedup::display_text(name);
    if name.is_empty() {
        return plain;
    }
    let tr = link.target_range.clone();
    let t = &plain.1;
    if link.markdown_style {
        let label_start = link.range.start + usize::from(link.embed) + 1;
        let open = text.get(label_start - 1..label_start) == Some("[");
        let bare = match link.alias.as_deref() {
            None => true,
            // `![|300](pic.png)`: the label holds only the size
            Some(a) => link.embed && a.starts_with('|'),
        };
        return match text.get(label_start..tr.start) {
            Some(between) if open && bare => (label_start..tr.end, format!("{name}{between}{t}")),
            _ => plain,
        };
    }
    let close = link.range.end.saturating_sub(2);
    let (Some(tail), Some("]]")) = (text.get(tr.end..close), text.get(close..link.range.end)) else { return plain };
    // the bar as a table row needs it (LINK-085)
    let bar = bar_at(text, link.range.start);
    match link.alias.as_deref() {
        None => (tr.start..close, format!("{t}{tail}{bar}{name}")),
        // `![[pic.png|300]]`: the alias is only the size
        Some(a) if link.embed && link.embed_width().is_some() && !a.contains('|') => match tail.find('|') {
            Some(p) => {
                let bar = if tail[..p].ends_with('\\') { "\\|" } else { bar };
                (tr.start..close, format!("{t}{}{name}{bar}{}", &tail[..=p], &tail[p + 1..]))
            }
            None => plain,
        },
        Some(_) => plain,
    }
}

/// Point every link of `text` whose target is `target` (as [`LinkSpan::target`]: no `.md`, case
/// ignored) at the note `new_stem` in the same place (the last part of the path is replaced), so a
/// red link still reaches the note made for it under a name with a date prefix (CFG-043):
/// `[[Plan]]` → `[[261117_Plan|Plan]]` (a wiki link keeps its alias, or gets the text it showed as
/// one; an embed gets none), `[[Plan#H]]` → `[[261117_Plan#H|Plan > H]]`, `[t](Plan.md)` →
/// `[t](261117_Plan.md)`, `[[./Plan]]` → `[[./261117_Plan|./Plan]]`. None when no link matches.
pub fn relink_to(text: &str, target: &str, new_stem: &str) -> Option<String> {
    let want = strip_md_ext(target.trim());
    let mut out = text.to_string();
    let mut changed = false;
    for link in find_links(text).into_iter().rev().filter(|l| l.target.eq_ignore_ascii_case(want)) {
        let written = written_target(text, &link);
        let (dir, file) = written.rsplit_once('/').map_or(("", written.as_str()), |(d, f)| (&written[..d.len() + 1], f));
        let ext = if file.len() > 3 && file.is_char_boundary(file.len() - 3) && file[file.len() - 3..].eq_ignore_ascii_case(".md") { &file[file.len() - 3..] } else { "" };
        let new_written = format!("{dir}{new_stem}{ext}");
        if !link.markdown_style && link.alias.is_none() && !link.embed {
            out.insert_str(link.range.end - 2, &format!("{}{}", bar_at(text, link.range.start), link.display()));
        }
        out.replace_range(link.target_range.clone(), &replace_target(text, &link, &new_written));
        changed = true;
    }
    changed.then_some(out)
}

/// Byte index of the start of 0-based line `line`.
pub fn line_start_byte(text: &str, line: usize) -> usize {
    line_index::line_start(text, line)
}

/// Convert a byte offset to a char index.
pub fn byte_to_char(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

/// Convert a char index to a byte offset.
///
/// The frame asks for this many times (the cursor, the selection, the folds), at the end of a note too, so it counts the chars
/// 64 bytes at a time (the bytes that are not the continuation of a char, which the compiler counts with vector instructions)
/// and decodes only the block the char is in (PERF-053).
pub fn char_to_byte(text: &str, ch: usize) -> usize {
    const BLOCK: usize = 64;
    let bytes = text.as_bytes();
    let (mut seen, mut at) = (0, 0);
    for block in bytes.as_chunks::<BLOCK>().0 {
        // (a sum of bytes, which the vector units add 16 or 32 at a time; 64 fit in one)
        let starts = usize::from(block.iter().map(|b| u8::from(*b as i8 >= -64)).sum::<u8>());
        if seen + starts > ch {
            break;
        }
        seen += starts;
        at += BLOCK;
    }
    for (i, b) in bytes[at..].iter().enumerate() {
        if *b as i8 >= -64 {
            if seen == ch {
                return at + i;
            }
            seen += 1;
        }
    }
    text.len()
}

/// Is `name` a valid file name for a note? (no slashes or reserved characters)
/// A link target like `z_media/…/Receipt #2583.eml`: the part after the `#` ends in a file
/// extension, so the `#` belongs to the file name (headings don't end in `.pdf`).
fn is_file_with_hash(t: &str) -> bool {
    let Some(p) = t.rfind('#') else { return false };
    let after = t[p + 1..].trim();
    match after.rsplit_once('.') {
        Some((stem, ext)) => !stem.is_empty() && (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) && ext.chars().any(|c| c.is_ascii_alphabetic()),
        None => false,
    }
}

/// A file or note name that works inside `[[…]]` links: `#` (heading), `|` (alias), `^`
/// (block) and brackets would break the link, so they are left out or replaced.
pub fn link_safe_name(name: &str) -> String {
    let s: String = name
        .chars()
        .filter(|c| *c != '#')
        .map(|c| match c {
            '|' | '^' => '-',
            '[' => '(',
            ']' => ')',
            c => c,
        })
        .collect();
    s.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Byte offset of the first place in `line` where `query_lower` (already lowercase) starts,
/// ignoring case: also for letters whose lowercase form has another length (`ẞ`, `İ`).
pub fn find_ci(line: &str, query_lower: &str) -> Option<usize> {
    if query_lower.is_empty() {
        return Some(0);
    }
    // the common case, without taking the line apart: plain ASCII on both sides
    if query_lower.is_ascii() && line.is_ascii() {
        let q = query_lower.as_bytes();
        return line.as_bytes().windows(q.len()).position(|w| w.eq_ignore_ascii_case(q));
    }
    line.char_indices().map(|(i, _)| i).find(|&i| {
        let mut rest = line[i..].chars().flat_map(char::to_lowercase);
        query_lower.chars().all(|q| rest.next() == Some(q))
    })
}

pub fn sanitize_note_name(name: &str) -> String {
    sanitize_note_name_max(name, crate::fsutil::TYPED_NAME_MAX)
}

/// [`sanitize_note_name`] cut to `max_bytes`.
pub fn sanitize_note_name_max(name: &str, max_bytes: usize) -> String {
    let name = name.trim_start_matches(|c: char| c == '.' || c.is_whitespace());
    crate::fsutil::portable_name(name, max_bytes).trim().to_string()
}

/// Simple case-insensitive fuzzy score: higher is better, None = no match.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    fuzzy_score_key(&crate::vault::name_key(query), &crate::vault::name_key(candidate))
}

/// [`fuzzy_score`] of a typed text and a name that are both already normalised ([`crate::vault::name_key`]), the typed text
/// not empty: for lists that keep the keys of their names (PERF-040).
pub fn fuzzy_score_key(q: &str, c: &str) -> Option<i32> {
    if c == q {
        return Some(1000);
    }
    if c.starts_with(q) {
        return Some(800 - c.len() as i32);
    }
    if let Some(p) = c.find(q) {
        return Some(600 - p as i32 - c.len() as i32);
    }
    // subsequence
    let mut ci = c.chars();
    let mut score = 300;
    for qc in q.chars() {
        let mut skipped = 0;
        loop {
            match ci.next() {
                Some(x) if x == qc => break,
                Some(_) => skipped += 1,
                None => return None,
            }
        }
        score -= skipped;
    }
    Some(score - c.len() as i32)
}

#[cfg(test)]
mod tests {
    // spec: LINK-086
    #[test]
    fn link_086_the_size_of_an_embed_is_no_label() {
        let shown = |t: &str| find_links(t).remove(0).display();
        assert_eq!(shown("![[z_media/harbour.png|360]]"), "z_media/harbour.png");
        assert_eq!(shown("![[a.png|300x200]]"), "a.png");
        assert_eq!(shown("> ![[a.png|360]]"), "a.png", "a slide of a carousel");
        assert_eq!(shown("![[a.png|My picture|300]]"), "My picture");
        assert_eq!(shown("![[doc.pdf#page=2|300]]"), "doc.pdf, page 2");
        assert_eq!(shown("![alt|300](a.png)"), "alt");
        assert_eq!(shown("![300](a.png)"), "300", "in Markdown's form a number alone is the alt text");
        assert_eq!(shown("[[Note|2024]]"), "2024", "a link that embeds nothing keeps its number");
    }

    // spec: LINK-088
    #[test]
    fn link_088_a_view_option_is_no_heading() {
        let shown = |t: &str| find_links(t).remove(0).display();
        assert_eq!(shown("![[File.pdf#height=580]]"), "File.pdf");
        assert_eq!(shown("![[File.pdf#page=3&height=580]]"), "File.pdf, page 3");
        assert_eq!(shown("[[File.pdf#page=3]]"), "File.pdf, page 3");
        assert_eq!(shown("![[plan.drawio#height=300]]"), "plan.drawio");
        assert_eq!(shown("[[Note#height=300]]"), "Note > height=300", "a link to a note may name such a heading");
        assert_eq!(shown("![[Note#Pages = 3]]"), "Note > Pages = 3", "words are a heading");
    }

    // spec: PDF-020
    #[test]
    fn page_break_lines_are_the_obsidian_div_in_its_forms_and_near_misses_are_not() {
        for yes in [
            r#"<div style="page-break-after: always;"></div>"#,
            r#"<div style="page-break-after: always"></div>"#,
            r#"  <DIV  STYLE = 'Page-Break-Before:ALWAYS;' > </Div>  "#,
            r#"<div style="break-after: page;"></div>"#,
            r#"<div style='break-before:page'></div>"#,
            r#"<div style="color: red; page-break-after: always;"></div>"#,
        ] {
            assert!(page_break_line(yes), "{yes}");
        }
        for no in [
            r#"<div style="page-break-after: avoid;"></div>"#,
            r#"<div style="break-after: always;"></div>"#,
            r#"<div style="page-break-after: always;">text</div>"#,
            r#"text <div style="page-break-after: always;"></div>"#,
            r#"<div style="page-break-after: always;">"#,
            r#"<div class="page-break-after: always;"></div>"#,
            r#"<span style="page-break-after: always;"></span>"#,
            r#"<div style="page-break-after: always;"></div> more"#,
            "<div></div>",
            "",
        ] {
            assert!(!page_break_line(no), "{no}");
        }
    }

    // spec: PDF-020
    #[test]
    fn page_breaks_in_code_fences_and_front_matter_are_not_markers() {
        let m = r#"<div style="page-break-after: always;"></div>"#;
        let text = format!(
            "---
title: {m}
{m}
---
a
{m}
```
{m}
```
{m}"
        );
        assert_eq!(page_break_lines(&text), vec![5, 9]);
    }

    // spec: PDF-028
    #[test]
    fn the_align_wrapper_is_a_div_with_an_align_attribute_on_its_own_line() {
        for (line, want) in [(r#"<div align="center">"#, Align::Center), ("  <DIV  Align = 'Right' >  ", Align::Right), (r#"<div align="justify">"#, Align::Justify), (r#"<div align="left">"#, Align::Left)] {
            assert_eq!(align_open_line(line), Some(want), "{line}");
        }
        for no in [
            r#"<div align="middle">"#,
            r#"<div align="center" class="x">"#,
            r#"<div>"#,
            r#"text <div align="center">"#,
            r#"<div align="center">text"#,
            r#"<div align="center"></div>"#,
            r#"<div style="text-align: center">"#,
            r#"<p align="center">"#,
            r#"<divalign="center">"#,
        ] {
            assert_eq!(align_open_line(no), None, "{no}");
        }
        assert!(align_close_line("</div>") && align_close_line("  </DIV> "));
        assert!(!align_close_line("</div> x") && !align_close_line("</p>"));
        assert_eq!(Align::Center.open_line(), r#"<div align="center">"#);
    }

    // spec: PDF-028
    #[test]
    fn a_wrapper_holds_the_lines_up_to_the_next_closing_line_and_is_none_without_one() {
        let text = "a\n<div align=\"center\">\n\nb\n\n</div>\nc\n<div align=\"right\">\nd\n</div>\n<div align=\"center\">\nlost";
        let blocks = align_blocks(text);
        assert_eq!(blocks, vec![AlignBlock { open: 1, close: 5, align: Align::Center }, AlignBlock { open: 7, close: 9, align: Align::Right }]);
        assert_eq!(align_at(&blocks, 3), Some(Align::Center));
        assert_eq!(align_at(&blocks, 8), Some(Align::Right));
        assert_eq!((align_at(&blocks, 0), align_at(&blocks, 1), align_at(&blocks, 6), align_at(&blocks, 11)), (None, None, None, None));
        assert!(is_align_edge(&blocks, 1) && is_align_edge(&blocks, 9) && !is_align_edge(&blocks, 3));
        // another opening line first: the first has no closing line
        let nested = "<div align=\"center\">\n<div align=\"right\">\nx\n</div>";
        assert_eq!(align_blocks(nested), vec![AlignBlock { open: 1, close: 3, align: Align::Right }]);
    }

    // spec: PDF-028
    #[test]
    fn wrappers_in_code_fences_and_front_matter_are_text() {
        let o = r#"<div align="center">"#;
        let text = format!("---\ntitle: x\n{o}\n</div>\n---\n```\n{o}\n</div>\n```\n{o}\nok\n</div>");
        assert_eq!(align_blocks(&text), vec![AlignBlock { open: 9, close: 11, align: Align::Center }]);
        // the page-break marker is not a wrapper
        assert!(align_blocks(r#"<div style="page-break-after: always;"></div>"#).is_empty());
    }

    // spec: EDIT-052
    #[test]
    fn an_embeds_width_is_its_last_numeric_alias_part() {
        let w = |t: &str| find_links(t).into_iter().next().and_then(|l| l.embed_width());
        assert_eq!(w("![[a.png|300]]"), Some(300.0));
        assert_eq!(w("![[a.png|300x200]]"), Some(300.0));
        assert_eq!(w("![[a.png|a caption|120]]"), Some(120.0));
        assert_eq!(w("![[a.png|a caption]]"), None);
        assert_eq!(w("![[a.png]]"), None);
        assert_eq!(w("![[a.png|0]]"), None);
        assert_eq!(w("[[a|300]]"), None, "only an embed has a width");
        assert_eq!(embed_with_width("![[a.png]]", 300), "![[a.png|300]]");
        assert_eq!(embed_with_width("![[a.png|100]]", 300), "![[a.png|300]]");
        assert_eq!(embed_with_width("![[a.png|100x50]]", 300), "![[a.png|300]]");
        assert_eq!(embed_with_width("![[a.png|a caption]]", 300), "![[a.png|a caption|300]]");
        assert_eq!(embed_with_width("![[2024]]", 300), "![[2024|300]]");
    }

    use super::*;

    // spec: LINK-001, #1210
    #[test]
    fn link_001_blanks_around_the_bar_and_inside_the_brackets_are_no_part_of_target_heading_or_alias() {
        let t = "[[myNiceLink | Link A]] [[ Note # Head | Alias ]] ![[img.png | 200]] ![[img.png | Cap | 200 ]]";
        let l = find_links(t);
        assert_eq!(l.len(), 4);
        assert_eq!((l[0].target.as_str(), l[0].alias.as_deref(), l[0].display().as_str()), ("myNiceLink", Some("Link A"), "Link A"));
        assert_eq!(&t[l[0].target_range.clone()], "myNiceLink");
        assert_eq!((l[1].target.as_str(), l[1].heading.as_deref(), l[1].alias.as_deref()), ("Note", Some("Head"), Some("Alias")));
        assert_eq!(l[2].embed_width(), Some(200.0));
        assert_eq!(l[3].embed_width(), Some(200.0));
        // a rename changes the target only; the blanks the person typed stay
        let mut out = t.to_string();
        out.replace_range(l[0].target_range.clone(), &replace_target(t, &l[0], "New Name"));
        assert!(out.starts_with("[[New Name | Link A]] "), "{out}");
    }

    // spec: LINK-001
    #[test]
    fn wiki_links_basic() {
        let t = "See [[Alpha]] and [[Beta|the beta]] and [[Gamma#Intro]].";
        let l = find_links(t);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].target, "Alpha");
        assert_eq!(&t[l[0].range.clone()], "[[Alpha]]");
        assert_eq!(&t[l[0].target_range.clone()], "Alpha");
        assert_eq!(l[1].alias.as_deref(), Some("the beta"));
        assert_eq!(l[1].target, "Beta");
        assert_eq!(l[2].heading.as_deref(), Some("Intro"));
        assert_eq!(l[2].target, "Gamma");
    }

    // spec: LINK-001
    #[test]
    fn embeds_and_md_links() {
        let t = "![[Sketch.excalidraw]]\n[text](My%20Note.md) [web](https://x.org)";
        let l = find_links(t);
        assert_eq!(l.len(), 2);
        assert!(l[0].embed);
        assert_eq!(l[0].target, "Sketch.excalidraw");
        assert!(l[1].markdown_style);
        assert_eq!(l[1].target, "My Note");
    }

    // spec: MEDIA-014, MEDIA-015, LINK-001, MEDIA-018
    #[test]
    fn library_links_and_file_links_to_media_are_links() {
        let t = "![[@Videos/2024/a.mp4|480]] [[@Music/Album/b.flac]]\n![](<file:///home/ada/My Videos/a.mp4>) ![pic](file:///home/ada/My%20Pics/a%20b.png) [song](<file:///home/ada/Track #3.mp3>)";
        let l = find_links(t);
        assert_eq!(l.len(), 5, "{l:?}");
        assert_eq!((l[0].target.as_str(), l[0].embed, l[0].embed_width()), ("@Videos/2024/a.mp4", true, Some(480.0)));
        assert_eq!((l[1].target.as_str(), l[1].embed), ("@Music/Album/b.flac", false));
        assert_eq!((l[2].target.as_str(), l[2].embed, l[2].markdown_style), ("file:///home/ada/My Videos/a.mp4", true, true), "the angle brackets are not part of it");
        assert_eq!(&t[l[2].range.clone()], "![](<file:///home/ada/My Videos/a.mp4>)");
        assert_eq!((l[3].target.as_str(), l[3].alias.as_deref()), ("file:///home/ada/My%20Pics/a%20b.png", Some("pic")), "the address is kept as written, it is decoded once where it is read");
        assert_eq!((l[4].target.as_str(), l[4].heading.as_deref()), ("file:///home/ada/Track #3.mp3", None), "a # is part of a file name, not a heading");
        assert!(l.iter().all(|l| l.is_outside()));
        // not links: another kind of file, another scheme, an address with a host, inside code
        let not = "[a](file:///home/ada/notes.docx) [b](https://x.org/a.mp4) [c](file://host/a.mp4) `![](file:///a.mp4)` [[@Videos]] [[@Videos/notes.docx]]";
        let found: Vec<_> = find_links(not).into_iter().map(|l| l.target).collect();
        assert_eq!(found, ["@Videos", "@Videos/notes.docx"], "only the two wiki links (notes, red as before); none is an outside link");
        assert!(find_links("[[@Videos]]")[0].target == "@Videos" && !find_links("[[@Videos]]")[0].is_outside());
        assert!(!find_links("[[@Videos/notes.docx]]")[0].is_outside());
    }

    // spec: LINK-001
    #[test]
    fn links_skip_code() {
        let t = "`[[Not]]` [[Yes]]\n```\n[[NoFence]]\n```\n[[After]]";
        let names: Vec<_> = find_links(t).into_iter().map(|l| l.target).collect();
        assert_eq!(names, vec!["Yes", "After"]);
    }

    // spec: LINK-001
    #[test]
    fn unicode_links() {
        let t = "Über [[Ärger]] ok";
        let l = find_links(t);
        assert_eq!(l[0].target, "Ärger");
        assert_eq!(&t[l[0].range.clone()], "[[Ärger]]");
    }

    // spec: TASK-001, TASK-002
    #[test]
    fn tasks_parse_and_toggle() {
        let mut t = String::from("- [ ] one\n  * [x] two 📅 2026-12-01\n- [ab] not\n1. [ ] three\n- [] no");
        let tasks = find_tasks(&t);
        assert_eq!(tasks.len(), 3);
        assert!(!tasks[0].done);
        assert!(tasks[1].done);
        assert_eq!(tasks[1].indent, 2);
        assert_eq!(tasks[1].due.as_deref(), Some("2026-12-01"));
        assert_eq!(tasks[2].text, "three");
        assert!(toggle_task_at(&mut t, tasks[0].check_offset));
        assert!(t.starts_with("- [x] one"));
        assert!(toggle_task_at(&mut t, tasks[1].check_offset));
        assert!(find_tasks(&t).iter().all(|x| x.line != 1 || !x.done));
    }

    // spec: TAG-001
    #[test]
    fn tags() {
        let t = "#one two #two/sub `#code` x#no #123\n# Heading";
        let tags: Vec<_> = find_tags(t).into_iter().map(|t| t.1).collect();
        assert_eq!(tags, vec!["one", "two/sub"]);
    }

    // spec: VAULT-016
    #[test]
    fn replace_target_keeps_heading_and_brackets() {
        let t = "[[Projects/Old#H|alias]] [x](Old.md#Intro) [y]( <My Old.md#A b> ) [z](../Old%20One.md)";
        let l = find_links(t);
        assert_eq!(written_target(t, &l[0]), "Projects/Old");
        assert_eq!(written_target(t, &l[1]), "Old.md");
        assert_eq!(written_target(t, &l[2]), "My Old.md");
        assert_eq!(written_target(t, &l[3]), "../Old One.md");
        let mut out = t.to_string();
        let new = ["Projects/New Name", "New Name.md", "New (1).md", "../a%b.md"];
        for (l, n) in l.iter().zip(new).rev() {
            out.replace_range(l.target_range.clone(), &replace_target(t, l, n));
        }
        assert_eq!(out, "[[Projects/New Name#H|alias]] [x](New%20Name.md#Intro) [y]( <New %281%29.md#A b> ) [z](../a%25b.md)");
        // what was written reads back as the new target
        let back = find_links(&out);
        assert_eq!(back[1].target, "New Name");
        assert_eq!(back[1].heading.as_deref(), Some("Intro"));
        assert_eq!(back[2].target, "New (1)");
        assert_eq!(back[3].target, "../a%b");
    }

    // spec: LINK-001
    #[test]
    fn a_markdown_link_or_image_may_have_a_title_in_any_of_the_three_forms() {
        for (t, target, title) in [
            ("[x](path.md \"the title\")", "path", "\"the title\""),
            ("[x](path.md 'the title')", "path", "'the title'"),
            ("[x](path.md (the title))", "path", "(the title)"),
            ("![alt](pic.png 'title')", "pic.png", "'title'"),
            ("[x](path.md\t\"t\"  )", "path", "\"t\""),
            ("[x](  path.md   \"t\" )", "path", "\"t\""),
            ("[x](My Note.md \"t\")", "My Note", "\"t\""),
            ("[x](dir/New (1).md \"t\")", "dir/New (1)", "\"t\""),
            ("[x](<my note.md> \"t\")", "my note", "\"t\""),
            ("[x](<my note.md>\t't')", "my note", "'t'"),
            ("[x](path.md \"a \\\" ) b\")", "path", "\"a \\\" ) b\""),
            ("[x](path.md 'it\\'s')", "path", "'it\\'s'"),
            ("[x](path.md (a \\( b))", "path", "(a \\( b)"),
            ("[x](path.md \"\")", "path", "\"\""),
        ] {
            let l = find_links(t);
            assert_eq!(l.len(), 1, "{t}");
            assert_eq!(l[0].target, target, "{t}");
            assert_eq!(l[0].range, 0..t.len(), "the whole link, the title included: {t}");
            assert!(t[l[0].target_range.clone()].trim().len() < t.len() && !t[l[0].target_range.clone()].contains(title), "the title is no part of the target: {t}");
            assert!(l[0].markdown_style && l[0].heading.is_none(), "{t}");
            // only the target changes, the title and the blanks stay (LINK-018)
            let new = format!("{}{}{}", &t[..l[0].target_range.start], replace_target(t, &l[0], "N.md"), &t[l[0].target_range.end..]);
            assert!(new.contains(title), "{new}");
            let after = find_links(&new);
            assert_eq!((after.len(), after[0].target.as_str(), after[0].range.end), (1, "N", new.len()), "{new}");
        }
        let l = find_links("[x](a.md \"t\")")[0].clone();
        assert_eq!(written_target("[x](a.md \"t\")", &l), "a.md");
        // the heading comes before the title
        let h = find_links("[x](a.md#Intro \"t\")");
        assert_eq!((h[0].target.as_str(), h[0].heading.as_deref()), ("a", Some("Intro")));
        assert!(!h[0].embed);
        assert!(find_links("![x](a.png 't')")[0].embed);
        // an outside file link keeps its address
        let f = find_links("![v](file:///tmp/a.mp4 \"t\")");
        assert_eq!(f[0].target, "file:///tmp/a.mp4");
        // a title in a code span or fence is no link
        assert!(find_links("`[x](a.md \"t\")`\n```\n[x](a.md 'title')\n```").is_empty());
        // two links on a line
        assert_eq!(find_links("[a](a.md \"1\") [b](b.md '2')").iter().map(|l| l.target.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    }

    // spec: LINK-001
    #[test]
    fn what_is_no_title_stays_part_of_the_destination_or_makes_no_link() {
        // no blank before the title, an unclosed title, text after it: the old reading of the destination
        for (t, dest) in [("[x](a.md\"t\")", "a.md\"t\""), ("[x](a.md \"t)", "a.md \"t"), ("[x](a.md 'x' y)", "a.md 'x' y"), ("[x](a.md (t(u)))", "a.md (t(u))")] {
            let l = find_links(t);
            assert_eq!(l.len(), 1, "{t}");
            assert_eq!(&t[l[0].target_range.clone()], dest, "{t}");
        }
        assert!(find_links("[x](<a.md>\"t\")").is_empty());
        assert!(find_links("[x](<a.md> \"t\" x)").is_empty());
        // a title does not span a line, so a blank line cannot be inside it either
        assert!(find_links("[x](a.md \"t\n\nu\")").is_empty());
        // a destination with a blank that is no title keeps it (Shale's file names with spaces)
        assert_eq!(find_links("[x](My Note \"quoted\" more.md)")[0].target, "My Note \"quoted\" more");
        assert_eq!(find_links("[x](a b.md)")[0].target, "a b");
        // a tab that starts no title is still a control character
        assert!(find_links("[x](a\tb.md)").is_empty());
    }

    // spec: LINK-001
    #[test]
    fn an_unclosed_link_opener_does_not_take_in_a_later_link() {
        let t = "[x]([a](b.md)";
        let l = find_links(t);
        assert_eq!(l.len(), 1);
        assert_eq!((l[0].target.as_str(), l[0].range.start), ("b", 4));
        // the same after the target is replaced
        let new = format!("{}{}{}", &t[..l[0].target_range.start], replace_target(t, &l[0], "c d.md"), &t[l[0].target_range.end..]);
        let after = find_links(&new);
        assert_eq!((after.len(), after[0].target.as_str(), after[0].range.start), (1, "c d", 4));
        assert!(find_links("[x](a [b](c.md").is_empty());
        assert!(find_links("[x](<a<b>)").is_empty());
        assert_eq!(find_links("[x](New (1).md)")[0].target, "New (1)");
        // a wiki link after the opener stays one when its name holds a `)`
        let w = find_links("[x]([[)#Head|alias]]");
        assert_eq!((w.len(), w[0].range.start, w[0].markdown_style), (1, 4, false));
        assert!(find_links("[x]([[a]]").iter().all(|l| !l.markdown_style));
        // a nested link is no destination: the inner one is found, before and after the replacing
        for t in ["[x]([f](A))", "[x]([f](file:///tmp/a.png))"] {
            let l = find_links(t);
            assert_eq!((l.len(), l[0].range.start), (1, 4), "{t}");
            let new = format!("{}{}{}", &t[..l[0].target_range.start], replace_target(t, &l[0], "B"), &t[l[0].target_range.end..]);
            let after = find_links(&new);
            assert_eq!((after.len(), after[0].range.start), (1, 4), "{new}");
        }
        // single brackets in a file name are fine
        let p = find_links("[pic](photo [1].png)");
        assert_eq!((p.len(), p[0].target.as_str()), (1, "photo [1].png"));
        let n = find_links("[n](Meeting [draft].md)");
        assert_eq!((n.len(), n[0].target.as_str()), (1, "Meeting [draft]"));
    }

    // spec: TAG-001, LINK-006, VAULT-012
    #[test]
    fn file_names_with_a_hash_sign() {
        let l = find_links("- [[z_media/2026/11/261112_Your receipt from Shop, Limited #2583-3353-7982.eml]] and [[Note#Intro]] and [[Plan#Version 1.2]]");
        assert_eq!(l[0].target, "z_media/2026/11/261112_Your receipt from Shop, Limited #2583-3353-7982.eml");
        assert_eq!(l[0].heading, None);
        assert_eq!((l[1].target.as_str(), l[1].heading.as_deref()), ("Note", Some("Intro")));
        assert_eq!((l[2].target.as_str(), l[2].heading.as_deref()), ("Plan", Some("Version 1.2")), "a number is no extension");
        assert_eq!(link_safe_name("Receipt #2583 [paid] | A^B.eml"), "Receipt 2583 (paid) - A-B.eml");
        let tags: Vec<String> = find_tags("- [[z_media/x/Receipt #2583-3353.eml]] #real").into_iter().map(|t| t.1).collect();
        assert_eq!(tags, vec!["real"], "no tag from inside the link");
    }

    // spec: LINK-007
    #[test]
    fn headings() {
        let h = find_headings("# A\ntext\n## B\n#notheading\n```\n# code\n```");
        assert_eq!(h, vec![(0, 1, "A".into()), (2, 2, "B".into())]);
    }

    // spec: EDIT-116
    #[test]
    fn edit_116_a_heading_in_a_math_block_is_no_heading() {
        let text = "# A\n$$\n# comment\nx = 1\n$$\n## B\n```math\n# not either\n```\n$$ # one line $$\n### C\n";
        let h: Vec<_> = find_headings(text).into_iter().map(|h| (h.0, h.1)).collect();
        assert_eq!(h, vec![(0, 1), (5, 2), (10, 3)]);
        assert_eq!(lift_headings("## A\n$$\n## in math\n$$\n### B").as_deref(), Some("# A\n$$\n## in math\n$$\n## B"), "the shift leaves the math alone");
        assert_eq!(find_headings("$$\n# no closing line\n").len(), 1, "a $$ that is never closed is no math block");
    }

    // spec: EDIT-001, PERF-004
    // spec: NAV-009
    #[test]
    fn find_ignores_case_also_for_other_letters() {
        assert_eq!(find_ci("first Apple", "apple"), Some(6));
        assert_eq!(find_ci("  Ünïcode ÄPFEL", "äpfel"), Some("  Ünïcode ".len()));
        assert_eq!(find_ci("Die STRAẞE", "straße"), Some(4));
        assert_eq!(find_ci("nothing", "apple"), None);
        assert_eq!(find_ci("x", ""), Some(0));
        // the ASCII shortcut finds what the general search finds
        let general = |line: &str, q: &str| {
            line.char_indices().map(|(i, _)| i).find(|&i| {
                let mut rest = line[i..].chars().flat_map(char::to_lowercase);
                q.chars().all(|c| rest.next() == Some(c))
            })
        };
        for line in ["", "a", "Apple pie and APPLE jam", "xxapple", "applx", "The Kelvin K sign \u{212A} here", "İstanbul is", "plain text, no match"] {
            for q in ["a", "apple", "k", "kelvin k", "i", "istanbul", "pie and", "zzz", "jam"] {
                assert_eq!(find_ci(line, q), general(line, q), "{line:?} {q:?}");
            }
        }
    }

    // spec: EDIT-001
    #[test]
    fn fuzzy() {
        assert!(fuzzy_score("al", "Alpha").unwrap() > fuzzy_score("al", "Total").unwrap());
        assert!(fuzzy_score("xyz", "Alpha").is_none());
        assert!(fuzzy_score("apa", "Alpha").is_some());
    }

    // spec: LINK-001
    #[test]
    fn offsets() {
        let t = "äb\ncd";
        assert_eq!(line_start_byte(t, 1), 4);
        assert_eq!(byte_to_char(t, 4), 3);
        assert_eq!(char_to_byte(t, 3), 4);
    }

    // spec: EDIT-028
    #[test]
    fn the_colour_in_a_mark_or_span_tag_is_no_hashtag() {
        let text = "<mark style=\"background: #FFFF00;\">hi</mark> <span style='color: #F00'>x</span> <mark style=\"background: #0F0\">open #real";
        let tags: Vec<String> = find_tags(text).into_iter().map(|(_, t)| t).collect();
        assert_eq!(tags, vec!["real"], "only the real tag is one, also after an unclosed mark");
    }

    fn numbers(text: &str) -> Vec<(usize, Option<String>)> {
        heading_numbers(text).into_iter().map(|(l, _, _, n)| (l, n)).collect()
    }

    // spec: LINK-014
    #[test]
    fn headings_are_numbered_by_nesting_from_h1() {
        let text = "# Title\n## A\n### B\n### C\n## D\n#### E\n### F\n## G\n# Next\n## H\n";
        let n: Vec<Option<String>> = numbers(text).into_iter().map(|(_, n)| n).collect();
        let s = |x: &str| Some(x.to_string());
        assert_eq!(n, vec![s("1"), s("1.1"), s("1.1.1"), s("1.1.2"), s("1.2"), s("1.2.1"), s("1.2.2"), s("1.3"), s("2"), s("2.1")], "a #### under a ## is 1.2.1, a later ### goes on after it");
        let (line, level, title, num) = &heading_numbers("x\n## Plan v2")[0];
        assert_eq!((*line, *level, title.as_str(), num.as_deref()), (1, 2, "Plan v2", Some("1")));
        let n: Vec<Option<String>> = numbers("# A\n### C\n## B").into_iter().map(|(_, n)| n).collect();
        assert_eq!(n, vec![s("1"), s("1.1"), s("1.2")], "a ### directly under a # is 1.1");
    }

    // spec: LINK-014
    #[test]
    fn a_heading_with_nothing_shallower_above_it_starts_at_one() {
        let n: Vec<Option<String>> = numbers("### X\n#### Y\n## A\n# Another\n## B").into_iter().map(|(_, n)| n).collect();
        let s = |x: &str| Some(x.to_string());
        assert_eq!(n, vec![s("1"), s("1.1"), s("2"), s("3"), s("3.1")]);
    }

    // spec: LINK-014
    #[test]
    fn code_fences_and_front_matter_hold_no_headings() {
        let text = "---\n# a yaml comment\ntitle: x\n---\n## A\n```\n## not\n```\n## B\n";
        assert_eq!(numbers(text), vec![(4, Some("1".into())), (8, Some("2".into()))]);
        assert_eq!(find_headings(text).len(), 2);
        assert_eq!(front_matter_lines(text), 4);
        assert_eq!(front_matter_lines("---\nunclosed\n"), 0);
        assert_eq!(front_matter_lines("text"), 0);
    }

    // spec: EDIT-067
    #[test]
    fn double_quoted_values_decode_their_escapes_and_single_quoted_ones_their_doubled_quote() {
        let one = |v: &str| front_matter_values(&format!("---\nk: {v}\n---\n")).remove(0).1;
        assert_eq!(one(r#""\"Nils Mundhenke\" <n@x.org>""#), vec![r#""Nils Mundhenke" <n@x.org>"#.to_string()]);
        assert_eq!(one(r#""a\\b \/ c""#), vec![r"a\b / c".to_string()]);
        assert_eq!(one(r#""l1\nl2\tx\ry\0z""#), vec!["l1\nl2\tx\ry\0z".to_string()]);
        assert_eq!(one(r#""\x41\u00e4\U0001F600""#), vec!["A\u{e4}\u{1F600}".to_string()]);
        assert_eq!(one(r#""\q \xZZ \u12""#), vec![r"\q \xZZ \u12".to_string()], "an unknown or broken escape stays as written");
        assert_eq!(one(r#""ends with \\""#), vec![r"ends with \".to_string()]);
        assert_eq!(one("'it''s'"), vec!["it's".to_string()]);
        assert_eq!(one(r"'a\nb'"), vec![r"a\nb".to_string()], "no escapes in single quotes");
        assert_eq!(one(r"plain \n \\ ''"), vec![r"plain \n \\ ''".to_string()], "a plain value is unchanged");
    }

    // spec: EDIT-067
    #[test]
    fn list_items_decode_like_scalars_and_a_comma_in_quotes_does_not_split() {
        let got = front_matter_values("---\nflow: [a, \"b, \\\"c\\\"\", 'd, e', f]\nblock:\n  - \"x \\\"y\\\"\"\n  - 'it''s'\n---\n");
        assert_eq!(got[0].1, vec!["a", "b, \"c\"", "d, e", "f"]);
        assert_eq!(got[1].1, vec!["x \"y\"", "it's"]);
    }

    // spec: EDIT-477
    #[test]
    fn edit_477_a_value_that_is_a_row_of_links_is_read_as_those_links_whole() {
        let read = |v: &str| front_matter_entries(&format!("---\nmembers: {v}\n---\n")).remove(0);
        let got = |v: &str| {
            let (_, values, plain) = read(v);
            (values, plain)
        };
        let list = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let four = "[[261212_Anna|Anna]], [[261212_Ben|Ben]], [[Carl]], [[Dana|Dana]]";
        assert_eq!(got(four), (list(&["[[261212_Anna|Anna]]", "[[261212_Ben|Ben]]", "[[Carl]]", "[[Dana|Dana]]"]), false));
        assert_eq!(got("[[Anna]]"), (list(&["[[Anna]]"]), true), "one link is one plain value, its brackets kept");
        assert_eq!(got("[[Doe, Anna]]"), (list(&["[[Doe, Anna]]"]), true), "a comma in a name cuts nothing");
        assert_eq!(got("[[Doe, Anna]], [[Ben]],  # the team"), (list(&["[[Doe, Anna]]", "[[Ben]]"]), false));
        assert_eq!(got("[[Anna]],[[Ben]]"), (list(&["[[Anna]]", "[[Ben]]"]), false));
        // flow lists keep their meaning
        assert_eq!(got("[a, \"b, c\"]"), (list(&["a", "b, c"]), false));
        assert_eq!(got("[\"[[Anna]]\", \"[[Ben]]\"]"), (list(&["[[Anna]]", "[[Ben]]"]), false));
        assert_eq!(got("[[[Anna]], [[Ben]]]"), (list(&["[[Anna]]", "[[Ben]]"]), false));
        assert_eq!(got("[[Doe, Anna], x]"), (list(&["[Doe", "Anna]", "x"]), false), "a list in a list is cut as before");
        assert_eq!(got("[[[Doe, Anna]], [[Ben]]]"), (list(&["[[Doe, Anna]]", "[[Ben]]"]), false), "the comma of a link in a list cuts nothing");
    }

    // spec: TEX-013, TEX-018
    #[test]
    fn front_matter_values_are_scalars_lists_and_blocks_with_their_quotes_removed() {
        let text = "---\nTitle: \"A: B\"\nauthor: [Ada, 'Bob C.']\nreviewer:\n  - Prof. X\n  - Prof. Y\nrecipient: |\n  Line one\n  Line two\nempty:\nnumbered-headings: false\n# comment: no\n---\nbody: not a property\n";
        let got = front_matter_values(text);
        let get = |k: &str| got.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        assert_eq!(get("title"), Some(vec!["A: B".to_string()]), "keys are lower case, quotes go");
        assert_eq!(get("author"), Some(vec!["Ada".to_string(), "Bob C.".to_string()]));
        assert_eq!(get("reviewer"), Some(vec!["Prof. X".to_string(), "Prof. Y".to_string()]));
        assert_eq!(get("recipient"), Some(vec!["Line one".to_string(), "Line two".to_string()]));
        assert_eq!(get("empty"), Some(vec![]));
        assert_eq!(get("numbered-headings"), Some(vec!["false".to_string()]));
        assert!(get("body").is_none() && get("# comment").is_none() && got.len() == 6, "{got:?}");
        assert!(front_matter_values("no front matter\nkey: value").is_empty());
        assert!(front_matter_values("---\nunclosed: value\n").is_empty(), "no closing line, no front matter (as front_matter_lines)");
    }

    // spec: EDIT-116, BOARD-002, CHAT-432
    #[test]
    fn edit_116_board_002_the_headings_of_a_board_and_of_a_chat_note_are_never_lifted() {
        for front in ["type: board", "type: \"Board\"", "type: chat-archive"] {
            let text = format!("---\n{front}\n---\n## Doing\nquery: x\n### Sub\n");
            assert_eq!(lift_headings(&text), None, "{front}");
            assert_eq!(lift_headings(&format!("\u{feff}{text}")), None, "with a byte order mark: {front}");
        }
        for other in ["---\ntype: note\n---\n## A\n", "---\ntype: boards\n---\n## A\n", "## A\n"] {
            assert!(lift_headings(other).is_some(), "{other:?}");
        }
    }

    // spec: IMP-034, EDIT-038
    #[test]
    fn lifting_moves_every_heading_up_so_the_highest_becomes_h1_and_leaves_the_rest() {
        assert_eq!(lift_headings("### a\ntext\n#### b\n").as_deref(), Some("# a\ntext\n## b\n"));
        assert_eq!(lift_headings("## a\n## b\n### c").as_deref(), Some("# a\n# b\n## c"));
        assert_eq!(lift_headings("###### deep").as_deref(), Some("# deep"), "also from the deepest level");
        // code fences, front matter, other lines and the line ends stay
        let text = "---\n# yaml\n---\n## A\r\n```\n## in code\n```\n#tag and ## not at the start\n### B\n";
        assert_eq!(lift_headings(text).as_deref(), Some("---\n# yaml\n---\n# A\r\n```\n## in code\n```\n#tag and ## not at the start\n## B\n"));
        // nothing to do: a # heading, no heading, headings only in code
        assert_eq!(lift_headings("# A\n## B"), None);
        assert_eq!(lift_headings("## A\n# B"), None, "a # anywhere");
        assert_eq!(lift_headings("just text\n#nospace"), None);
        assert_eq!(lift_headings("```\n## code\n```\n"), None);
        assert_eq!(lift_headings(""), None);
    }

    // spec: VAULT-025
    #[test]
    fn a_date_prefix_is_exactly_six_digits_and_an_underscore() {
        use crate::vault::title_of;
        assert_eq!(title_of("261117_Plan.md"), "Plan");
        assert_eq!(title_of("261117_Plan"), "Plan");
        assert_eq!(title_of("Plan.md"), "Plan");
        assert_eq!(title_of("12345_Plan"), "12345_Plan", "five digits");
        assert_eq!(title_of("1234567_Plan"), "1234567_Plan", "seven digits");
        assert_eq!(title_of("26111a_Plan"), "26111a_Plan");
        assert_eq!(title_of("261117 Plan"), "261117 Plan", "no underscore");
        assert_eq!(title_of("261117_"), "261117_", "a name that is only the prefix keeps it");
        assert_eq!(title_of("261117_261118_Plan"), "261118_Plan", "only one prefix goes");
        assert_eq!(title_of("٢٦١١١٧_Plan"), "٢٦١١١٧_Plan", "ASCII digits only");
    }

    // spec: CFG-043
    #[test]
    fn red_links_are_pointed_at_the_note_made_with_a_date_prefix() {
        let t = "a [[Plan]] b [[plan|My plan]] c [[Plan#Goals]] d ![[Plan]] e [t](Plan.md) f [u](Plan.md#Goals) g [[Other]] h `[[Plan]]`\n";
        let want = "a [[261117_Plan|Plan]] b [[261117_Plan|My plan]] c [[261117_Plan#Goals|Plan > Goals]] d ![[261117_Plan]] e [t](261117_Plan.md) f [u](261117_Plan.md#Goals) g [[Other]] h `[[Plan]]`\n";
        assert_eq!(relink_to(t, "Plan", "261117_Plan").as_deref(), Some(want));
        assert_eq!(relink_to("[[Other]]", "Plan", "261117_Plan"), None);
        // a path keeps its folder; the new name may carry a number after a clash
        assert_eq!(relink_to("[[./Sub]] [[../x/Sub.md]]", "./Sub", "261117_Sub 1").as_deref(), Some("[[./261117_Sub 1|./Sub]] [[../x/Sub.md]]"));
        assert_eq!(relink_to("[a](../Notes/Fresh)", "../Notes/Fresh", "261117_Fresh").as_deref(), Some("[a](../Notes/261117_Fresh)"));
    }

    // spec: CFG-042
    #[test]
    fn front_matter_overrides_the_vault_default_for_numbered_headings() {
        let with = |v: &str| format!("---\nnumbered-headings: {v}\n---\n## A");
        for (v, want) in [("true", true), ("yes", true), ("false", false), ("no", false), ("\"No\"", false), ("TRUE", true)] {
            assert_eq!(headings_numbered(&with(v), !want), want, "{v} wins over the default");
        }
        assert!(headings_numbered("## A", true));
        assert!(!headings_numbered("## A", false));
        assert!(headings_numbered(&with("maybe"), true), "an unknown value is ignored");
        assert!(!headings_numbered("## A\nnumbered-headings: true", false), "only the front matter counts");
        assert!(!headings_numbered("---\ntags: x\n---\nnumbered-headings: true", false));
    }

    // spec: CHAT-432, CFG-042
    #[test]
    fn the_senders_headings_of_a_chat_note_are_not_numbered_unless_the_note_says_so() {
        let chat = |extra: &str| format!("---\ntype: chat-archive\n{extra}---\n# Room\n#### 09:12 · Ben\n");
        assert!(is_chat_note(&chat("")) && is_chat_note("---\ntype: \"chat-thread\"\n---\n") && !is_chat_note("---\ntype: note\n---\n") && !is_chat_note("# type: chat-archive"));
        assert!(!headings_numbered(&chat(""), true), "a transcript's headings are no outline");
        assert!(headings_numbered(&chat("numbered-headings: true\n"), false), "the note's own word wins");
        assert!(headings_numbered("---\ntype: note\n---\n## A", true));
    }

    // spec: LINK-015
    #[test]
    fn a_heading_is_found_ignoring_case_spaces_and_markup() {
        let text = "# T\n## **Plan** v2\n## Plan v2\n## [[Note|Linked]] part\n```\n## Hidden\n```\n";
        assert_eq!(find_heading(text, "plan v2"), Some(1), "the first match wins");
        assert_eq!(find_heading(text, "  PLAN V2  "), Some(1));
        assert_eq!(find_heading(text, "Linked part"), Some(3));
        assert_eq!(find_heading(text, "Hidden"), None);
        assert_eq!(find_heading(text, "Nope"), None);
    }

    // spec: EDIT-050
    #[test]
    fn footnote_references_and_definitions_are_found_with_their_lines() {
        let text = "Text[^1] and[^note-2], again [^1].\n\n[^1]: The body[^3]\n    goes on\n\tand on\nnot indented\n[^note-2]: two\n[^3]: three\n";
        let f = find_footnotes(text);
        let refs: Vec<(usize, &str, Range<usize>)> = f.refs.iter().map(|r| (r.line, r.label.as_str(), r.range.clone())).collect();
        assert_eq!(refs, [(0, "1", 4..8), (0, "note-2", 12..21), (0, "1", 29..33), (2, "3", 14..18)]);
        let defs: Vec<(&str, Range<usize>, Range<usize>)> = f.defs.iter().map(|d| (d.label.as_str(), d.lines.clone(), d.marker.clone())).collect();
        assert_eq!(defs, [("1", 2..5, 0..5), ("note-2", 6..7, 0..10), ("3", 7..8, 0..5)]);
        assert_eq!(f.def("note-2").map(|d| d.lines.start), Some(6));
        assert_eq!(f.first_ref("1").map(|r| r.line), Some(0));
        assert!(f.first_ref("nobody").is_none() && f.def("nobody").is_none());
        assert_eq!(f.def_at(2).map(|d| d.label.as_str()), Some("1"));
        assert!(f.def_at(3).is_none());
        assert!(f.is_continuation(3) && f.is_continuation(4) && !f.is_continuation(2) && !f.is_continuation(5));
        assert_eq!(f.defined(), ["1", "note-2", "3"].iter().map(|s| s.to_string()).collect());
    }

    // spec: EDIT-050
    #[test]
    fn a_footnote_marker_at_the_start_of_a_line_is_a_definition_and_no_reference() {
        assert_eq!(footnote_def_marker("[^a]: x"), Some(("a".to_string(), 0..5)));
        assert_eq!(footnote_def_marker("[^Ä_-9]:x"), Some(("Ä_-9".to_string(), 0..9)));
        for no in ["[^a] x", " [^a]: x", "[^]: x", "[^a b]: x", "[a]: x", "[^a:"] {
            assert_eq!(footnote_def_marker(no), None, "{no}");
        }
        assert!(footnote_refs_in_line("[^a]: x").is_empty(), "the label of a definition is no reference");
        assert_eq!(footnote_refs_in_line(" [^a]: x").len(), 1, "indented, it is a reference");
        assert!(is_footnote_continuation("    x") && is_footnote_continuation("\tx"));
        assert!(is_footnote_continuation("  x") && is_footnote_continuation("   x"), "two spaces are enough (EDIT-164)");
        assert!(!is_footnote_continuation(" x") && !is_footnote_continuation("    ") && !is_footnote_continuation("x"));
    }

    // spec: EDIT-050
    #[test]
    fn footnotes_in_code_front_matter_and_with_odd_labels_are_none() {
        for text in ["`a[^1]b`", "```\n[^1]\n[^1]: x\n```", "---\nk: [^1]\n---\n", "[^]", "[^a b]", "[^1", "[1]", "^[]", "^[ ]", "^[open"] {
            assert_eq!(find_footnotes(text), Footnotes::default(), "{text}");
        }
        // the code ends at its backticks; a reference after it is one
        assert_eq!(find_footnotes("`x` y[^1]").refs.len(), 1);
        // an indented line after a definition in fenced code is no continuation
        let f = find_footnotes("[^1]: a\n```\n    x\n```\n");
        assert_eq!(f.defs[0].lines, 0..1);
    }

    // spec: EDIT-174
    #[test]
    fn edit_174_an_img_tag_is_a_picture_embed_with_its_alt_text_and_width() {
        let text = "a <img src=\"My%20pic.png\" alt=\"Sea at dusk\" width=\"300\"> b <IMG SRC='x.png'/> c <img src=\"https://e.org/x.png\"> d `<img src=\"c.png\">` <img alt=\"none\">\n";
        let links = find_links(text);
        assert_eq!(links.len(), 2, "{links:?}");
        let (l, m) = (&links[0], &links[1]);
        assert_eq!((&text[l.range.clone()], l.target.as_str(), l.alias.as_deref(), l.embed), ("<img src=\"My%20pic.png\" alt=\"Sea at dusk\" width=\"300\">", "My pic.png", Some("Sea at dusk|300"), true));
        assert_eq!(&text[l.target_range.clone()], "My%20pic.png");
        assert_eq!(l.embed_width(), Some(300.0));
        assert_eq!((m.target.as_str(), m.alias.clone()), ("x.png", None));
        let w = find_links("<img src=\"a.png\" width=\"120px\">");
        assert_eq!(w[0].embed_width(), Some(120.0));
    }

    fn inline_texts(line: &str) -> Vec<&str> {
        inline_notes_in_line(line).into_iter().map(|(_, t)| &line[t]).collect()
    }

    // spec: EDIT-167
    #[test]
    fn edit_167_an_inline_footnote_ends_at_the_matching_bracket() {
        assert_eq!(inline_texts("a^[one] b^[two]"), ["one", "two"]);
        assert_eq!(inline_texts("a^[see [[Note]] and [x](u)] b"), ["see [[Note]] and [x](u)"], "brackets inside are balanced");
        assert_eq!(inline_texts("a^[x ^[y] z] b"), ["x ^[y] z"], "a ^[ inside is plain text");
        assert_eq!(inline_texts("a^[a `]` b] c"), ["a `]` b"], "a bracket in code inside does not end it");
        assert_eq!(inline_texts(r"a^[a \] b] c"), [r"a \] b"], "an escaped bracket does not end it");
        let line = "x ^[é ü] y";
        let (whole, text) = inline_notes_in_line(line).remove(0);
        assert_eq!((&line[whole], &line[text]), ("^[é ü]", "é ü"));
        // none: in inline code, math, after a backslash, empty, unclosed, or a reference
        for none in ["`a^[x]`", "$a^[x]$", r"a\^[x]", "a^[]", "a^[  ]", "a^[x", "a[^x]", "a^ [x]"] {
            assert!(inline_notes_in_line(none).is_empty(), "{none}");
        }
        assert_eq!(inline_texts("`c` a^[x]"), ["x"], "after code it is one");
        // none in fenced code and front matter
        assert!(find_footnotes("```\na^[x]\n```\n").inline.is_empty());
        assert!(find_footnotes("---\nk: a^[x]\n---\n").inline.is_empty());
        // in a definition and its continuation it is text; a reference inside one is part of its text
        let f = find_footnotes("[^1]: d^[x]\n  more^[y]\n\nt^[a [^1] b][^1]\n");
        assert_eq!(f.inline.len(), 1, "only the one in the text");
        assert_eq!(f.refs.iter().map(|r| r.line).collect::<Vec<_>>(), [3], "the [^1] inside the text is no reference");
    }

    // spec: EDIT-167, EDIT-171, EDIT-172
    #[test]
    fn edit_167_a_backslash_or_a_comment_makes_it_no_inline_footnote() {
        let f = find_footnotes("a \\^[x] b <!-- c^[y] d[^1] --> e %% f^[z] %% g^[w]\n\n[^1]: d\n");
        assert_eq!(f.inline.len(), 1, "{:?}", f.inline);
        assert_eq!(f.inline[0].number, 1, "a comment holds no footnote mark, so the first mark is this one");
        assert!(f.refs.is_empty(), "the reference in the comment is none: {:?}", f.refs);
    }

    // spec: EDIT-167
    #[test]
    fn edit_167_inline_footnotes_are_numbered_with_the_references() {
        let text = "a^[one] b[^x] c^[two] d[^x] e[^none] f[^y] g^[three]\n\n[^x]: X\n[^y]: Y\n";
        let f = find_footnotes(text);
        // marks in order: inline(1), x(2), inline(3), x again, [^none] is undefined, y(4), inline(5)
        assert_eq!(f.inline.iter().map(|n| n.number).collect::<Vec<_>>(), [1, 3, 5]);
        assert_eq!(f.inline.iter().map(|n| (n.line, &text[n.text.clone()])).collect::<Vec<_>>(), [(0, "one"), (0, "two"), (0, "three")]);
        // lines count too
        let f = find_footnotes("a^[p]\nb[^1]\nc^[q]\n[^1]: d\n");
        assert_eq!(f.inline.iter().map(|n| (n.line, n.number)).collect::<Vec<_>>(), [(0, 1), (2, 3)]);
        // a note with no inline footnote has none
        assert!(find_footnotes("a[^1]\n[^1]: d").inline.is_empty());
        assert_eq!(footnote_mark_text("shale-inline-12"), "12");
        for same in ["note", "shale-inline-", "shale-inline-x", "1"] {
            assert_eq!(footnote_mark_text(same), same);
        }
    }

    // spec: EDIT-167
    #[test]
    fn edit_167_an_inline_footnote_is_written_as_a_reference_and_a_definition_for_the_exports() {
        assert!(matches!(inline_notes_as_definitions("no notes [^1]\n[^1]: d"), std::borrow::Cow::Borrowed(_)));
        assert!(matches!(inline_notes_as_definitions("`^[x]` only"), std::borrow::Cow::Borrowed(_)));
        let out = inline_notes_as_definitions("A^[one] and B[^1] and C^[two [[L]]]\nnext line\n\n[^1]: d\n");
        assert_eq!(out, "A[^shale-inline-1] and B[^1] and C[^shale-inline-3]\nnext line\n\n[^1]: d\n\n[^shale-inline-1]: one\n[^shale-inline-3]: two [[L]]\n");
        // the lines of the note stay where they were
        assert_eq!(out.lines().take(4).count(), 4);
        // no final newline: one is added; the result is read as footnotes with a definition each
        let out = inline_notes_as_definitions("x^[y]");
        assert_eq!(out, "x[^shale-inline-1]\n\n[^shale-inline-1]: y\n");
        let f = find_footnotes(&out);
        assert_eq!((f.refs.len(), f.defs.len(), f.inline.len()), (1, 1, 0));
    }

    // spec: EDIT-050
    #[test]
    fn the_defined_labels_hold_while_their_guard_lives() {
        assert!(!footnote_is_defined("a"));
        let outer = DefinedFootnotes::set(["a".to_string()].into());
        assert!(footnote_is_defined("a") && defined_footnotes_in_scope().len() == 1);
        {
            let _inner = DefinedFootnotes::set(["b".to_string()].into());
            assert!(footnote_is_defined("b") && !footnote_is_defined("a"));
        }
        assert!(footnote_is_defined("a") && !footnote_is_defined("b"), "the outer labels come back");
        drop(outer);
        assert!(!footnote_is_defined("a"));
    }

    fn tex_of(text: &str) -> Vec<(String, bool, bool)> {
        find_math(text).into_iter().map(|m| (text[m.tex].to_string(), m.display, m.block)).collect()
    }

    // spec: LINK-001
    #[test]
    fn a_percent_encoded_hash_is_part_of_the_name_and_a_written_one_starts_the_heading() {
        let text = "[t](a%23b.md#h%20x)";
        let l = &find_links(text)[0];
        assert_eq!((l.target.as_str(), l.heading.as_deref()), ("a#b", Some("h x")));
        assert_eq!(written_target(text, l), "a#b.md");
        // a new target with a `#` is written escaped, and the link reads back with it (#538)
        let (r, new) = (&l.target_range, format!("{}{}{}", &text[..l.target_range.start], replace_target(text, l, "#"), &text[l.target_range.end..]));
        assert_eq!((new.as_str(), r.start), ("[t](%23#h%20x)", 4));
        assert_eq!(find_links(&new)[0].target, "#");
    }

    // spec: EDIT-046
    #[test]
    fn a_dollar_before_a_multibyte_character_is_no_math_and_no_panic() {
        // the scan for the closing `$` stepped over bytes and sliced inside the `é` (#538)
        for text in ["$é", "$é$$", "$$é", "$ü ü", "$$📅 x"] {
            let _ = find_math(text);
        }
        assert_eq!(find_math("$é$").len(), 1);
    }

    // spec: EDIT-046
    #[test]
    fn inline_math_follows_the_dollar_rules() {
        assert_eq!(tex_of("Let $x^2$ be, and $a+b$."), vec![("x^2".into(), false, false), ("a+b".into(), false, false)]);
        assert!(tex_of("it costs $5 and $10 today").is_empty(), "a price is no math");
        assert!(tex_of("$ x$ and $x $ end").is_empty(), "a space inside the dollars: no math");
        assert!(tex_of("a $$ b").is_empty(), "no closing dollars");
        assert!(tex_of("$x$5 is not math").is_empty(), "the closing dollar before a digit is no closing");
        assert_eq!(tex_of(r"pay \$5 and $x$"), vec![("x".into(), false, false)], "an escaped dollar is a dollar");
        assert_eq!(tex_of(r"$a\$b$"), vec![(r"a\$b".into(), false, false)], "an escaped dollar inside the formula stays in it");
        let t = "a $x$ b";
        let m = &find_math(t)[0];
        assert_eq!((&t[m.range.clone()], &t[m.tex.clone()], m.lines.clone()), ("$x$", "x", 0..1));
    }

    // spec: EDIT-046
    #[test]
    fn display_math_is_one_line_or_dollar_lines_or_a_math_fence() {
        assert_eq!(tex_of("$$x=1$$"), vec![("x=1".into(), true, true)], "alone on its line: a block");
        assert_eq!(tex_of("a $$x=1$$ b"), vec![("x=1".into(), true, false)], "in a line of text: display style, no block");
        let t = "a\n$$\nx = 1\ny = 2\n$$\nb";
        let m = find_math(t);
        assert_eq!(m.len(), 1);
        assert_eq!((&t[m[0].tex.clone()], m[0].display, m[0].block, m[0].lines.clone()), ("x = 1\ny = 2", true, true, 1..5));
        assert_eq!(&t[m[0].range.clone()], "$$\nx = 1\ny = 2\n$$");
        let f = "```math\n\\frac{a}{b}\n```\nafter $y$";
        let m = find_math(f);
        assert_eq!(m.len(), 2);
        assert_eq!((&f[m[0].tex.clone()], m[0].display, m[0].block, m[0].lines.clone()), ("\\frac{a}{b}", true, true, 0..3));
        assert_eq!(&f[m[1].tex.clone()], "y");
        assert!(tex_of("$$\nx\n").is_empty(), "no closing $$ line: no math");
        assert!(tex_of("$$ $$").is_empty(), "an empty formula is none");
    }

    // spec: EDIT-046
    #[test]
    fn math_in_code_and_front_matter_is_none() {
        assert!(tex_of("a `$x$` b").is_empty());
        assert_eq!(tex_of("`a` $x$ `b`"), vec![("x".into(), false, false)]);
        assert!(tex_of("```\n$x$\n$$\ny\n$$\n```\n").is_empty());
        assert!(tex_of("~~~\n$x$\n~~~").is_empty());
        assert!(tex_of("---\ntitle: $x$ and $y$\n---\ntext").is_empty());
        assert_eq!(tex_of("---\na: 1\n---\n$z$"), vec![("z".into(), false, false)]);
        assert!(tex_of("```rust\n$x$\n```").is_empty(), "other fences are code");
    }
}
