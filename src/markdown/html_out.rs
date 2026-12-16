//! Raw HTML tags with an address, before the PDF, LaTeX and Typst exports read the blocks (PDF-051, #1504). The writers of these exports print a tag they do not know as
//! characters, so `<a href="Private/Plan.md">the plan</a>` showed the path of a note, and `<file:///home/anna/x.md>` the name of the user of this computer. The one step
//! here ([`without_addresses`]) runs on the text after the embedded notes are written out and the comments are gone, and does this:
//!
//! 1. `<a href="…">words</a>`: a web, mail or phone address (the rule of [`html_url::kind`], the one place that says what that is) becomes the Markdown link
//!    `[words](address)` when that is safe (on one line, no bracket or tag in the words), otherwise the words alone. Any other address gives the words alone. The end tag
//!    goes too; an `<a>` without `href` is its words.
//! 2. A tag that loads something and cannot be drawn (`<source>`, `<video>`, `<audio>`, `<iframe>`, `<object>`, `<embed>`, `<picture>`, `<track>`, `<link>`, `<base>`, an
//!    `<img>` that `markdown::find_links` does not read) goes, with its end tag; the words between the tags stay. An `<img>` that is drawn stays as it is.
//! 3. Any other tag with an address attribute that is not a web, mail or phone address (the list [`ADDRESS_ATTRS`]), a `style` with a `url(…)` that is not a web
//!    address, a `srcdoc`, or a value that is a `file:` address goes, and so does its end tag. All other tags stay as they are (`<mark>`, `<sub>`, `<br>`, an unknown `<foo>`).
//! 4. A link in angle brackets whose address is no web, mail or phone address (`<file:///home/anna/x.md>`) is the words `(link to a file)`.
//!
//! Code and math stay as they are (the tags are those `html_raw::analyse` finds, which reads none in code, and math is masked), and the lines stay: a line that would
//! be empty, or would begin a quote, a list or a heading it did not, is kept by a no-break space. A text that none of this touches comes back as it came (`Cow::Borrowed`).
//! The website does not use this step: its own rule is SITE-107 (`site_export::html_addr`). What was taken out is returned by place, never by address.

use super::html_attrs::{drawn_images, parse_attrs, tag_name, Attr, ADDRESS_ATTRS};
use super::html_raw::{analyse, TagText};
use super::html_url::{self, Kind};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

/// Tags that load something and cannot be drawn.
const LOADING: &[&str] = &["source", "video", "audio", "iframe", "object", "embed", "picture", "track", "link", "base", "img"];

/// Tags that have no end tag.
const VOID: &[&str] = &["br", "hr", "input", "meta", "col", "area", "wbr", "param", "img", "source", "track", "link", "base", "embed"];

/// What a link in angle brackets to something that is no web address is written as.
const FILE_WORDS: &str = "(link to a file)";

/// What keeps a line that would be empty, or would begin a block, from doing so: a no-break space is no blank to Markdown.
const FILLER: char = '\u{a0}';

/// The text without the tags and links of the module, and where each thing that was taken out stood (a byte of the text that came in, sorted); a web link that is only
/// rewritten is not one.
pub struct Done<'a> {
    pub text: Cow<'a, str>,
    pub at: Vec<usize>,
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
    at: Vec<usize>,
    /// how many start tags of each name were taken out and have no end tag yet: their end tags go too
    removed: BTreeMap<String, usize>,
    link: Option<Pending>,
}

/// `text` as the step of the module leaves it.
pub fn without_addresses(text: &str) -> Done<'_> {
    if !text.contains('<') {
        return Done { text: Cow::Borrowed(text), at: Vec::new() };
    }
    let math: Vec<Range<usize>> = super::find_math(text).iter().map(|m| m.range.clone()).collect();
    let raw = analyse(text, &math);
    let drawn = drawn_images(text);
    let mut run = Run { text, edits: Vec::new(), at: Vec::new(), removed: BTreeMap::new(), link: None };
    for tag in raw.texts.iter().filter(|t| !drawn.contains(&(t.start, t.start + t.joined.len()))) {
        run.tag(tag);
    }
    for (range, address) in &raw.autolinks {
        if html_url::kind(address) != Kind::Plain {
            run.edits.push((range.clone(), FILE_WORDS.to_string()));
            run.at.push(range.start);
        }
    }
    if run.edits.is_empty() {
        return Done { text: Cow::Borrowed(text), at: Vec::new() };
    }
    run.at.sort_unstable();
    Done { text: Cow::Owned(keep_lines(text, &apply(text, run.edits))), at: run.at }
}

impl Run<'_> {
    fn tag(&mut self, tag: &TagText) {
        let joined = tag.joined.as_str();
        if let Some(end) = joined.strip_prefix("</") {
            let name: String = end.chars().take_while(|c| !c.is_ascii_whitespace() && !matches!(c, '/' | '>')).collect::<String>().to_ascii_lowercase();
            return self.end_tag(tag, &name);
        }
        let name = tag_name(joined);
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return;
        }
        let attrs = parse_attrs(joined);
        if name == "a" {
            return self.anchor(tag, &attrs);
        }
        let loads = LOADING.contains(&name.as_str());
        if loads || holds_address(joined, &attrs) {
            self.put(tag, "");
            self.at.push(tag.start);
            if !loads && !VOID.contains(&name.as_str()) && !joined.ends_with("/>") {
                *self.removed.entry(name).or_insert(0) += 1;
            }
        }
    }

    /// An end tag: that of an `<a>` always goes (a pair that makes a link is written by the end tag of it), and that of a tag that was taken out or that loads something.
    fn end_tag(&mut self, tag: &TagText, name: &str) {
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
        } else if LOADING.contains(&name) {
            self.put(tag, "");
        } else if let Some(n) = self.removed.get_mut(name).filter(|n| **n > 0) {
            *n -= 1;
            self.put(tag, "");
        }
    }

    /// A start tag `<a …>`: it goes, and when it has a web, mail or phone address it may come back as the `[` of a link when its end tag is met.
    fn anchor(&mut self, tag: &TagText, attrs: &[Attr]) {
        self.link = None;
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
        if !dest.is_empty() && !dest.starts_with('#') && dest_is_safe(&dest) && !self.text[..tag.start].ends_with('!') {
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

/// Whether the tag holds an address that is no web, mail or phone address: an address attribute, a `srcdoc`, a `style` that loads such a file, or any value that is a `file:` address.
fn holds_address(joined: &str, attrs: &[Attr]) -> bool {
    attrs.iter().any(|a| {
        let name = joined[a.name.clone()].to_ascii_lowercase();
        let typed = a.value.clone().map_or("", |v| &joined[v]);
        let decoded = html_url::decode_entities(typed);
        (ADDRESS_ATTRS.contains(&name.as_str()) && html_url::kind(typed) != Kind::Plain)
            || name == "srcdoc"
            || (name == "style" && !decoded.as_deref().is_some_and(html_url::style_is_safe))
            || decoded.as_deref().is_some_and(|d| d.trim().get(..5).is_some_and(|f| f.eq_ignore_ascii_case("file:")))
    })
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
        let at = marks_len(body);
        let content = &body[at..];
        if content.trim().is_empty() {
            out.push_str(body);
            out.push(FILLER);
        } else if begins_block(content.trim_start()) && !begins_block(before[marks_len(before.strip_suffix('\r').unwrap_or(before))..].trim_start()) {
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
