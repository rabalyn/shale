//! The text of an importer is inert (EXT-147 point 4, EXT-116, SEC-041, SEC-042): add-ons are untrusted, so the host and not the add-on
//! makes the Markdown it proposes safe. Every body goes through [`remote_text::neutralise`]: `[[` and `![[` are escaped (no text becomes a
//! link or an embed of the vault), `file:` addresses are broken and raw HTML is escaped.
//!
//! **One narrow exception, for importers only** (owner decisions 2026-12-10 and 2026-12-11, a narrow widening of SEC-041): these tags stay
//! when each is opened and closed in the same note and they nest as HTML allows:
//! - `<u>`, `<sub>`, `<sup>`, `<details>` and `<summary>`, with no attribute (`<summary>` directly in `<details>`, `<details>` not inside
//!   a phrasing tag);
//! - `<table>`, `<thead>`, `<tbody>`, `<tr>`, `<td>` and `<th>` (a table of merged cells, IMP-091), with **only the attributes `colspan` and
//!   `rowspan` on `<td>` and `<th>`**, whose value is a whole number from 1 to 100; any other attribute, or a value that is none, is
//!   dropped from the tag and the tag stays (`<td style="x" colspan="2">` is `<td colspan="2">`).
//!
//! A tag with an attribute where none is allowed, an unclosed or misnested tag, a script or any other tag is escaped as before, and no
//! other add-on's text gets the exception.

use crate::remote_text::{neutralise, replace_controls};

/// The tags that are kept; the index of a name is the kind that stands for it while the rest is neutralised.
const NAMES: [&str; 11] = ["u", "sub", "sup", "details", "summary", "table", "thead", "tbody", "tr", "td", "th"];
const U: usize = 0;
const SUP: usize = 2;
const DETAILS: usize = 3;
const SUMMARY: usize = 4;
const TABLE: usize = 5;
const THEAD: usize = 6;
const TBODY: usize = 7;
const TR: usize = 8;
const TD: usize = 9;
const TH: usize = 10;

/// The private-use characters that stand for a kept tag while the rest is neutralised: `PLACEHOLDER + 2 * name (+ 1 for a closing tag)`, then
/// for an opening `<td>` or `<th>` `COLSPAN + n` and `ROWSPAN + n` when the tag has them. No text of an importer holds one (they are removed
/// first).
const PLACEHOLDER: u32 = 0xE100;
const COLSPAN: u32 = 0xE200;
const ROWSPAN: u32 = 0xE300;
const PRIVATE_END: u32 = 0xE400;

/// The largest `colspan` and `rowspan`.
const MAX_SPAN: u32 = 100;

/// How deep kept tags may nest; a deeper one is escaped.
const MAX_NEST: usize = 30;

/// The longest tag that is looked at, in bytes.
const MAX_TAG: usize = 200;

/// A tag of the text that may be kept.
struct Found {
    at: usize,
    len: usize,
    name: usize,
    close: bool,
    colspan: Option<u32>,
    rowspan: Option<u32>,
    keep: bool,
}

fn is_placeholder(c: char) -> bool {
    (PLACEHOLDER..PRIVATE_END).contains(&(c as u32))
}

/// The attributes of a `<td>` or `<th>` as far as they are kept: `colspan` and `rowspan`, each a number from 1 to 100. Other attributes and
/// bad values are dropped. `None` when the text is not attributes at all (an unfinished quote): the tag is then not kept.
fn spans(attrs: &str) -> Option<(Option<u32>, Option<u32>)> {
    let (mut colspan, mut rowspan) = (None, None);
    let mut rest = attrs.trim_start();
    while !rest.is_empty() {
        let end = rest.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return None;
        }
        let after = after.trim_start();
        let value = if let Some(v) = after.strip_prefix('=') {
            let v = v.trim_start();
            let (value, tail) = match v.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let close = v[1..].find(q)?;
                    (&v[1..1 + close], &v[close + 2..])
                }
                _ => {
                    let e = v.find(char::is_whitespace).unwrap_or(v.len());
                    (&v[..e], &v[e..])
                }
            };
            rest = tail.trim_start();
            value
        } else {
            rest = after;
            ""
        };
        let number = value.trim().parse::<u32>().ok().filter(|n| (1..=MAX_SPAN).contains(n));
        match name.to_ascii_lowercase().as_str() {
            "colspan" => colspan = number.or(colspan),
            "rowspan" => rowspan = number.or(rowspan),
            _ => {}
        }
    }
    Some((colspan, rowspan))
}

/// The tag that starts at `text[pos..]` (which starts with `<`), when it is one that may be kept.
fn tag_at(text: &str, pos: usize) -> Option<Found> {
    let rest = &text[pos + 1..];
    let (close, rest) = rest.strip_prefix('/').map_or((false, rest), |r| (true, r));
    let name_end = rest.find(|c: char| !c.is_ascii_lowercase()).unwrap_or(rest.len());
    let name = NAMES.iter().position(|n| *n == &rest[..name_end])?;
    let after = &rest[name_end..];
    let limit = after.char_indices().nth(MAX_TAG).map_or(after.len(), |(i, _)| i);
    let gt = after[..limit].find('>')?;
    let inside = &after[..gt];
    if inside.contains('<') {
        return None;
    }
    let len = 1 + usize::from(close) + name_end + gt + 1;
    let (mut colspan, mut rowspan) = (None, None);
    if !inside.is_empty() {
        // only an opening `<td>` or `<th>` has attributes, and only their spans stay; the name must end at a blank
        if close || !matches!(name, TD | TH) || !inside.starts_with(char::is_whitespace) {
            return None;
        }
        let (c, r) = spans(inside.trim_end_matches('/'))?;
        colspan = c;
        rowspan = r;
    }
    Some(Found { at: pos, len, name, close, colspan, rowspan, keep: false })
}

/// Whether an opening tag of `name` may stand in `parent` (the tag it is directly in, none: the text).
fn fits(name: usize, parent: Option<usize>) -> bool {
    match name {
        // phrasing tags stand anywhere
        U..=SUP => true,
        DETAILS => matches!(parent, None | Some(DETAILS | TD | TH)),
        SUMMARY => parent == Some(DETAILS),
        TABLE => matches!(parent, None | Some(DETAILS | TD | TH)),
        THEAD | TBODY => parent == Some(TABLE),
        TR => matches!(parent, Some(TABLE | THEAD | TBODY)),
        _ => parent == Some(TR),
    }
}

/// The tags of `text` that are kept: each is opened and closed properly and stands where HTML lets it stand.
fn find_tags(text: &str) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find('<') {
        let pos = at + i;
        match tag_at(text, pos) {
            Some(tag) => {
                at = pos + tag.len;
                found.push(tag);
            }
            None => at = pos + 1,
        }
    }
    // a stack of the open tags (their index in `found`); an opening tag is kept when it closes
    let mut open: Vec<usize> = Vec::new();
    for n in 0..found.len() {
        let name = found[n].name;
        if !found[n].close {
            let parent = open.last().map(|p| found[*p].name);
            if fits(name, parent) && open.len() < MAX_NEST {
                open.push(n);
            }
        } else if open.last().is_some_and(|p| found[*p].name == name) {
            if let Some(p) = open.pop() {
                found[p].keep = true;
                found[n].keep = true;
            }
        }
    }
    found.retain(|f| f.keep);
    found
}

/// The characters that stand for `tag`.
fn placeholder(tag: &Found, out: &mut String) {
    out.extend(char::from_u32(PLACEHOLDER + 2 * tag.name as u32 + u32::from(tag.close)));
    out.extend(tag.colspan.and_then(|n| char::from_u32(COLSPAN + n)));
    out.extend(tag.rowspan.and_then(|n| char::from_u32(ROWSPAN + n)));
}

/// `text` for a note: neutralised, with the kept tags of the exception.
pub fn inert_text(text: &str) -> String {
    let text: String = replace_controls(text).chars().filter(|c| !is_placeholder(*c)).collect();
    let mut protected = String::with_capacity(text.len());
    let mut from = 0;
    for f in find_tags(&text) {
        protected.push_str(&text[from..f.at]);
        placeholder(&f, &mut protected);
        from = f.at + f.len;
    }
    protected.push_str(&text[from..]);
    let inert = neutralise(&protected);
    // the tags come back: `<name` then the spans, then `>`
    let mut out = String::with_capacity(inert.len());
    let mut chars = inert.chars().peekable();
    while let Some(c) = chars.next() {
        let Some(k) = (c as u32).checked_sub(PLACEHOLDER).filter(|k| *k < 2 * NAMES.len() as u32) else {
            out.push(c);
            continue;
        };
        let (name, close) = (NAMES[k as usize / 2], k % 2 == 1);
        out.push_str(if close { "</" } else { "<" });
        out.push_str(name);
        while let Some(&span) = chars.peek().filter(|p| (COLSPAN..PRIVATE_END).contains(&(**p as u32))) {
            chars.next();
            let (attr, n) = if (span as u32) < ROWSPAN { ("colspan", span as u32 - COLSPAN) } else { ("rowspan", span as u32 - ROWSPAN) };
            out.push_str(&format!(" {attr}=\"{n}\""));
        }
        out.push('>');
    }
    out
}
