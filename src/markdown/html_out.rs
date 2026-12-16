//! Raw HTML tags with an address, before the PDF, LaTeX and Typst exports read the blocks (PDF-051, #1504). The writers of these exports print a tag they do not know as
//! characters, so `<a href="Private/Plan.md">the plan</a>` showed the path of a note, and `<file:///home/anna/x.md>` the name of the user of this computer. The one step
//! here ([`without_addresses`]) runs on the text after the embedded notes are written out and the comments are gone, and does this:
//!
//! 1. `<a href="…">words</a>`: a web, mail or phone address (the rule of [`html_url::kind`], the one place that says what that is) becomes the Markdown link
//!    `[words](address)` when that is safe (on one line, no bracket or tag in the words), otherwise the words alone. Any other address gives the words alone. The end tag
//!    goes too; an `<a name="…">words</a>` is its words. In the front matter it is always the words alone: `title: [words](address)` would begin a list for YAML.
//! 2. A tag that loads something and cannot be drawn (`<source>`, `<video>`, `<audio>`, `<iframe>`, `<object>`, `<embed>`, `<picture>`, `<track>`, `<link>`, `<base>`, `<meta>`, an
//!    `<img>` that `markdown::find_links` does not read) goes, with its end tag; the words between the tags stay. An `<img>` that is drawn stays as it is.
//! 3. Any other tag with an address attribute that is not a web, mail or phone address ([`holds_address`]: the list `ADDRESS_ATTRS`, a `url(…)`
//!    in any attribute, a `srcdoc`, or a value that is a `file:` address) goes, and so does its end tag. All other tags stay as they are (`<mark>`, `<sub>`, `<br>`, an unknown `<foo>`).
//! 4. A link in angle brackets whose address is no web, mail or phone address (`<file:///home/anna/x.md>`) is the words `(link to a file)`.
//! 5. A start tag of 1 or 2 with no attribute at all and no end tag of its own stays as typed: `cp <source> <dest>` and `the <link> field` are words of the person, and no
//!    address is in them. An end tag goes only when the start tag it belongs to ([`pairs`]) went; a lone `</a>` stays.
//!
//! Code and math stay as they are (the tags are those `html_raw::analyse` finds, which reads none in code, and math is masked), and the lines stay: a line that would
//! be empty, or would begin a quote, a list or a heading it did not, gets a no-break space (Markdown takes it for a letter; the line rules of the writers take a line of it alone for a
//! blank one, so a paragraph may end there). What is left after a tag went is read again ([`PASSES`]): the words of an `<iframe>` may hold a tag. A text that none of this touches comes back as it came (`Cow::Borrowed`).
//! The website does not use this step: its own rule is SITE-107 (`site_export::html_addr`). What was taken out is returned by line, never by address.

use super::html_attrs::{drawn_images, holds_address, parse_attrs, tag_name, Attr};
use super::html_raw::{analyse, TagText};
use super::html_url::{self, Kind};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// Tags that load something and cannot be drawn.
const LOADING: &[&str] = &["source", "video", "audio", "iframe", "object", "embed", "picture", "track", "link", "base", "meta", "img"];

/// Tags that have no end tag.
const VOID: &[&str] = &["br", "hr", "input", "meta", "col", "area", "wbr", "param", "img", "source", "track", "link", "base", "embed"];

/// What a link in angle brackets to something that is no web address is written as.
const FILE_WORDS: &str = "(link to a file)";

/// What keeps a line that would be empty, or would begin a block, from doing so: a no-break space is no blank to Markdown.
const FILLER: char = '\u{a0}';

/// How often a text is read at most: a tag that goes can leave another one (`<iframe><a href="…">`, `<<video>a href="…">`).
const PASSES: usize = 8;

/// The text without the tags and links of the module, and the line (from 1, sorted) of each thing that was taken out; a web link that is only rewritten is not one.
pub struct Done<'a> {
    pub text: Cow<'a, str>,
    pub lines: Vec<usize>,
}

/// An `<a href>` that may become a link: its start tag's edit, the address and where the words begin.
struct Pending {
    edit: usize,
    dest: String,
    from: usize,
}

struct Run<'a> {
    text: &'a str,
    edits: Vec<(Range<usize>, String)>,
    /// where each thing that was taken out stood (a byte of `text`)
    at: Vec<usize>,
    /// where the front matter ends (0: there is none)
    front: usize,
    /// the start tag of each end tag, by where they begin
    pairs: BTreeMap<usize, usize>,
    /// the start tags that have an end tag
    paired: BTreeSet<usize>,
    /// the start tags that were taken out: their end tags go too
    gone: BTreeSet<usize>,
    link: Option<Pending>,
}

/// `text` as the step of the module leaves it.
pub fn without_addresses(text: &str) -> Done<'_> {
    let mut done = pass(text);
    for _ in 1..PASSES {
        let Cow::Owned(now) = &done.text else { break };
        let again = pass(now);
        let Cow::Owned(next) = again.text else { break };
        // (no pass changes the number of lines, so the lines of each are those of the text that came in)
        done.lines.extend(again.lines);
        done.text = Cow::Owned(next);
    }
    done.lines.sort_unstable();
    done
}

/// One reading of `text`.
fn pass(text: &str) -> Done<'_> {
    if !text.contains('<') {
        return Done { text: Cow::Borrowed(text), lines: Vec::new() };
    }
    let math: Vec<Range<usize>> = super::find_math(text).iter().map(|m| m.range.clone()).collect();
    let raw = analyse(text, &math);
    let drawn = drawn_images(text);
    let tags: Vec<&TagText> = raw.texts.iter().filter(|t| !drawn.contains(&(t.start, t.start + t.joined.len()))).collect();
    let pairs = pairs(&tags);
    let paired = pairs.values().copied().collect();
    let front = super::front_matter_head(text).len();
    let mut run = Run { text, edits: Vec::new(), at: Vec::new(), front, pairs, paired, gone: BTreeSet::new(), link: None };
    for tag in tags {
        run.tag(tag);
    }
    for (range, address) in &raw.autolinks {
        if html_url::kind(address) != Kind::Plain {
            run.edits.push((range.clone(), FILE_WORDS.to_string()));
            run.at.push(range.start);
        }
    }
    if run.edits.is_empty() {
        return Done { text: Cow::Borrowed(text), lines: Vec::new() };
    }
    let lines = lines_of(text, run.at);
    Done { text: Cow::Owned(keep_lines(text, &apply(text, run.edits))), lines }
}

/// The lines (from 1) of the places `at`, in one walk over the text.
fn lines_of(text: &str, mut at: Vec<usize>) -> Vec<usize> {
    at.sort_unstable();
    let (mut line, mut seen) = (1, 0);
    at.into_iter()
        .map(|place| {
            line += text[seen..place].matches('\n').count();
            seen = place;
            line
        })
        .collect()
}

/// The name of an end tag in lower case; `None` for another tag.
fn end_name(joined: &str) -> Option<String> {
    let rest = joined.strip_prefix("</")?;
    Some(rest.chars().take_while(|c| !c.is_ascii_whitespace() && !matches!(c, '/' | '>')).collect::<String>().to_ascii_lowercase())
}

/// The start tag of each end tag (where the one and the other begin): the last one of the name before it that has no end tag yet.
fn pairs(tags: &[&TagText]) -> BTreeMap<usize, usize> {
    let mut open: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut found = BTreeMap::new();
    for tag in tags {
        let joined = tag.joined.as_str();
        if let Some(name) = end_name(joined) {
            if let Some(start) = open.get_mut(&name).and_then(Vec::pop) {
                found.insert(tag.start, start);
            }
            continue;
        }
        let name = tag_name(joined);
        // (a browser reads `<video … />` as a tag that is open)
        if name == "a" || LOADING.contains(&name.as_str()) || (!VOID.contains(&name.as_str()) && !joined.ends_with("/>")) {
            open.entry(name).or_default().push(tag.start);
        }
    }
    found
}

impl Run<'_> {
    fn tag(&mut self, tag: &TagText) {
        let joined = tag.joined.as_str();
        if let Some(name) = end_name(joined) {
            return self.end_tag(tag, &name);
        }
        let name = tag_name(joined);
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return;
        }
        let attrs = parse_attrs(joined);
        let loads = LOADING.contains(&name.as_str());
        if (loads || name == "a") && attrs.is_empty() && !self.paired.contains(&tag.start) {
            // `cp <source> <dest>`: a word of the person, not a tag
            return;
        }
        if name == "a" {
            return self.anchor(tag, &attrs);
        }
        if loads || holds_address(joined, &attrs) {
            self.put(tag, "");
            self.at.push(tag.start);
            self.gone.insert(tag.start);
        }
    }

    /// An end tag: it goes when its start tag went (a pair of `<a>` that makes a link is written here).
    fn end_tag(&mut self, tag: &TagText, name: &str) {
        if !self.pairs.get(&tag.start).is_some_and(|start| self.gone.contains(start)) {
            return;
        }
        if name == "a" {
            let pending = self.link.take();
            let words = pending.as_ref().map(|p| (p, &self.text[p.from..tag.start]));
            let closing = words.filter(|(_, between)| link_words(between)).map(|(p, _)| format!("]({})", p.dest));
            if let (Some(p), Some(closing)) = (pending, closing) {
                self.edits[p.edit].1 = "[".to_string();
                self.put(tag, &closing);
            } else {
                self.put(tag, "");
            }
        } else {
            self.put(tag, "");
        }
    }

    /// A start tag `<a …>`: it goes, and when it has a web, mail or phone address it may come back as the `[` of a link when its end tag is met.
    fn anchor(&mut self, tag: &TagText, attrs: &[Attr]) {
        self.link = None;
        self.gone.insert(tag.start);
        let joined = tag.joined.as_str();
        let typed = attrs.iter().find(|a| joined[a.name.clone()].eq_ignore_ascii_case("href")).and_then(|a| a.value.clone()).map(|v| &joined[v]);
        let first = self.edits.len();
        let from = self.put(tag, "");
        let Some(typed) = typed else { return };
        if html_url::kind(typed) != Kind::Plain {
            self.at.push(tag.start);
            return;
        }
        let dest = html_url::decode_entities(typed).map(|d| d.trim().to_string()).unwrap_or_default();
        if tag.start >= self.front && !dest.is_empty() && !dest.starts_with('#') && dest_is_safe(&dest) && !self.text[..tag.start].ends_with('!') {
            self.link = Some(Pending { edit: first, dest, from });
        }
    }

    /// The edits that write `with` in the place of the whole tag (in its first line; the other lines of the tag are emptied). Where the tag ends in the text.
    fn put(&mut self, tag: &TagText, with: &str) -> usize {
        let mut end = tag.start;
        for (i, p) in tag.places(0..tag.joined.len()).into_iter().enumerate() {
            let stop = p.start + self.text[p.clone()].trim_end_matches(['\n', '\r']).len();
            end = stop;
            self.edits.push((p.start..stop, if i == 0 { with.to_string() } else { String::new() }));
        }
        end
    }
}

/// Whether the address can stand in `[words](address)` as it is.
fn dest_is_safe(dest: &str) -> bool {
    !dest.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '(' | ')' | '<' | '>' | '\\' | '"' | '|' | '[' | ']'))
}

/// Whether `between`, the words of an `<a>`, can be the text of a link: on one line, with no bracket and no tag, and not empty.
fn link_words(between: &str) -> bool {
    !between.trim().is_empty() && !between.contains(['\n', '\r', '[', ']', '<'])
}

/// `text` with the edits made; one that begins inside an earlier one is left out.
fn apply(text: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by_key(|e| (e.0.start, e.0.end));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, with) in edits {
        if range.start >= at {
            out.push_str(&text[at..range.start]);
            out.push_str(&with);
            at = range.end;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// The marks in front of the text of a line, as Markdown reads them: blanks, `>` of quotes, the marks of list items. The length of them in bytes.
fn marks_len(line: &str) -> usize {
    let mut at = 0;
    loop {
        let rest = line[at..].trim_start_matches([' ', '\t', '>']);
        at = line.len() - rest.len();
        let word = rest.split([' ', '\t']).next().unwrap_or("");
        let list = matches!(word, "-" | "+" | "*") || (word.len() > 1 && word.ends_with(['.', ')']) && word[..word.len() - 1].bytes().all(|b| b.is_ascii_digit()));
        if !list || rest.len() == word.len() {
            return at;
        }
        at += word.len();
    }
}

/// Whether text that starts a line (after its marks) begins a block of Markdown: a quote, a heading, a list item, a rule, a fence or a table.
fn begins_block(content: &str) -> bool {
    let b = content.as_bytes();
    let spaced = |i: usize| matches!(b.get(i), None | Some(b' ' | b'\t'));
    let digits = b.iter().take_while(|c| c.is_ascii_digit()).count();
    match b.first() {
        Some(b'>' | b'|') => true,
        Some(b'#') => b.iter().find(|c| **c != b'#').is_none_or(|c| matches!(*c, b' ' | b'\t')),
        Some(b'-' | b'+' | b'*') => spaced(1) || content.starts_with("---") || content.starts_with("***"),
        Some(b'=' | b'_' | b'`' | b'~') => content.len() >= 3 && content.bytes().take(3).all(|c| c == b[0]),
        Some(c) if c.is_ascii_digit() => digits < 10 && matches!(b.get(digits), Some(b'.' | b')')) && spaced(digits + 1),
        _ => false,
    }
}

/// `edited` (the text after the edits) with each line that the edits changed kept as a line of the same paragraph: one with nothing left after its marks gets a no-break
/// space, and one whose text begins a block that its old text did not gets one in front. The lines of `edited` are those of `text`; when they are not, it is returned as it is.
fn keep_lines(text: &str, edited: &str) -> String {
    let (old, new): (Vec<&str>, Vec<&str>) = (text.split('\n').collect(), edited.split('\n').collect());
    if old.len() != new.len() {
        return edited.to_string();
    }
    let mut out = String::with_capacity(edited.len() + 8);
    for (i, (before, after)) in old.into_iter().zip(new).enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if before == after {
            out.push_str(after);
            continue;
        }
        let (body, cr) = after.strip_suffix('\r').map_or((after, ""), |b| (b, "\r"));
        // the marks are those of the line as it was: a `-` that stands first only now is no mark of a list (the edits never touch the marks)
        let typed = before.strip_suffix('\r').unwrap_or(before);
        let same = typed.bytes().zip(body.bytes()).take_while(|(a, b)| a == b).count();
        let at = marks_len(typed).min(same);
        let content = &body[at..];
        if content.trim().is_empty() {
            out.push_str(body);
            out.push(FILLER);
        } else if begins_block(content.trim_start()) && !begins_block(typed[at..].trim_start()) {
            let lead = content.len() - content.trim_start().len();
            out.push_str(&body[..at + lead]);
            out.push(FILLER);
            out.push_str(&body[at + lead..]);
        } else {
            out.push_str(body);
        }
        out.push_str(cr);
    }
    out
}
