//! The names of held-back files that a sent note still holds, typed by its author (ADDON-046, #1524). A file that a private note links is not sent (ADDON-044) and a
//! link or an embed of it is only the person's own words in the tree of a page. But the note may also **write** the file's name where no link is read: in a
//! front-matter property the sink reads (`cover: z_media/plan.pdf`), in raw HTML (`<a href="z_media/plan.pdf">`), or, when the tree of a note is not valid and the note is sent as one
//! `protected` block of its own Markdown, anywhere in its text. The text and the tree are never changed; the result says it, one line for each note, file and place.

use super::choose::is_held;
use crate::markdown;
use crate::vault::Vault;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The attributes of an HTML tag that name a file.
const ATTRS: [&str; 4] = ["src", "href", "data", "poster"];
/// The longest tag that is looked at: a `<` with no `>` within this is no tag, so a text of many `<` is not read again to its end from each of them.
const MAX_TAG: usize = 2000;
const IN_TEXT: &str = "in the text of the note, which is sent as it is written";

/// The note a tree was made of, and what its names are compared with.
pub(super) struct Note<'a> {
    pub(super) vault: &'a Vault,
    pub(super) rel: &'a Path,
    /// The key of the note in the plan: the words start with it.
    pub(super) key: &'a str,
    /// The files the text of the note shows by its links (`shown_by` of the plan).
    pub(super) shown: &'a [PathBuf],
    /// The text the tree was made of: what the gate passed (EXT-159), never the raw note.
    pub(super) text: &'a str,
    pub(super) page_keys: &'a [String],
    /// The files that a private note that is not sent links (ADDON-044): empty, and nothing is looked at.
    pub(super) private: &'a BTreeSet<PathBuf>,
}

/// The held file that the target `target` of a link, a path or a name names, as the vault resolves it from this note (`resolve`, the way a link finds its file).
fn held_by(n: &Note, target: &str) -> Option<PathBuf> {
    let target = target.trim();
    if target.is_empty() {
        return None;
    }
    let found = n.vault.resolve(target, Some(n.rel))?;
    is_held(n.vault, n.private, &found).then_some(found)
}

/// The held files a front-matter value names: the targets of its links (`[[plan.pdf]]`, `[text](z_media/plan.pdf)`), as the link scan reads them, or else the value itself as a path.
fn held_by_value(n: &Note, value: &str) -> Vec<PathBuf> {
    let links = markdown::find_links(value);
    if links.is_empty() {
        return held_by(n, value).into_iter().collect();
    }
    links.iter().filter_map(|l| held_by(n, &l.target)).collect()
}

/// The values of the attributes that name a file, of the HTML tags of `text`, with the percent-encoding undone as a browser does.
fn html_values(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(p) = text[from..].find('<') {
        let at = from + p;
        from = at + 1;
        if !text.as_bytes().get(at + 1).is_some_and(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let mut limit = text.len().min(at + MAX_TAG);
        while !text.is_char_boundary(limit) {
            limit -= 1;
        }
        let Some(end) = text[at..limit].find('>') else { continue };
        let tag = &text[at..at + end + 1];
        out.extend(ATTRS.iter().filter_map(|a| markdown::html_attr(tag, a)).map(|(_, v)| markdown::percent_decode(v.trim())).filter(|v| !v.is_empty()));
    }
    out
}

/// The front-matter values of the note: of the keys the sink reads, or of every key; the comment of a YAML line (` # …`) is cut off, as the tree does it.
fn front_values(n: &Note, every_key: bool) -> Vec<String> {
    let mut out = Vec::new();
    for (key, values) in markdown::front_matter_values(n.text) {
        if every_key || n.page_keys.contains(&key) {
            out.extend(values.iter().map(|v| v.split(" #").next().unwrap_or("").trim().to_string()));
        }
    }
    out
}

/// Whether the note may name a held file anywhere at all, which a cheap look at its links, its HTML and its properties tells; the tree is read only when it does.
fn may_name(n: &Note) -> bool {
    n.shown.iter().any(|t| is_held(n.vault, n.private, t)) || html_values(n.text).iter().any(|v| held_by(n, v).is_some()) || front_values(n, false).iter().any(|v| !held_by_value(n, v).is_empty())
}

/// Whether the line is an embed on a line of its own, which the tree makes a figure or an embed and not text (`pdf::blocks`: one link that is an embed and fills the line, or one at the start
/// of the line followed only by a figure label): an `<img>` of such a line writes no name. The same condition as there (that module is a feature and cannot be used from here).
fn is_embed_line(line: &str) -> bool {
    let links = markdown::find_links(line);
    let [link] = links.as_slice() else { return false };
    if !link.embed {
        return false;
    }
    let lead = line.len() - line.trim_start().len();
    let rest = line[link.range.end..].trim_end();
    let rest = rest.strip_prefix(' ').unwrap_or(rest);
    let label = link.range.start == lead && markdown::citations::parse_label(rest).is_some_and(|(kind, _, len)| kind == markdown::citations::Kind::Figure && len == rest.len());
    line.trim().len() == link.range.len() || label
}

/// The line with its code spans made blank.
fn without_code_spans(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    for span in markdown::inline_code_ranges(line) {
        out.push_str(&line[at..span.start]);
        out.push(' ');
        at = span.end;
    }
    out.push_str(&line[at..]);
    out
}

/// The text the tree writes as it is, for the HTML in it: the gated text without its front matter, its fenced code blocks, its code spans and the `<img>` of a line that is an embed of
/// its own; the lines stay in their order, so a tag over several lines is whole. Display math (`$$`) and a `$…$` formula stay: their source is sent as written.
fn written_text(text: &str) -> String {
    let fenced = markdown::fenced_code_lines(text);
    let front = markdown::front_matter_lines(text);
    let mut out = String::with_capacity(text.len());
    for (i, (_, line)) in markdown::lines_with_offsets(text).into_iter().enumerate() {
        let has_img = line.as_bytes().windows(4).any(|w| w.eq_ignore_ascii_case(b"<img"));
        if i >= front && !fenced.get(i).copied().unwrap_or(false) && !(has_img && is_embed_line(line)) {
            out.push_str(&without_code_spans(line));
        }
        out.push('\n');
    }
    out
}

/// Whether a tree is the one a tree that was not valid is replaced by: one `protected` block of the text the gate passed and nothing else. A `protected` block among others,
/// or with another source, stands for an ordinary part of a note.
pub(super) fn is_fallback(doc: &Value, text: &str) -> bool {
    let blocks = doc["blocks"].as_array().map_or(&[][..], Vec::as_slice);
    let alone = matches!(blocks, [b] if b["type"] == "protected" && b["syntax"] == "markdown" && b["source"].as_str() == Some(text));
    alone && ["properties", "footnotes", "files"].iter().all(|k| doc[*k].as_array().is_none_or(Vec::is_empty))
}

/// The held files named in a text that goes out as it is written: by a link, in HTML or in a front-matter value of any key.
fn named_in_text(n: &Note) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = n.shown.iter().filter(|t| is_held(n.vault, n.private, t)).cloned().collect();
    files.extend(html_values(n.text).iter().filter_map(|v| held_by(n, v)));
    files.extend(front_values(n, true).iter().flat_map(|v| held_by_value(n, v)));
    files
}

/// The file and the place of each name that the note holds: in a property of the tree `doc` (the JSON the plan was made with), in HTML (read from the text), or in the text of a note that is sent whole.
fn places(n: &Note, doc: &Value) -> Vec<(PathBuf, String)> {
    if is_fallback(doc, n.text) {
        return named_in_text(n).into_iter().map(|f| (f, IN_TEXT.to_string())).collect();
    }
    let mut out = Vec::new();
    for property in doc["properties"].as_array().into_iter().flatten() {
        let (Some(key), Some(value)) = (property["key"].as_str(), property["value"].as_str()) else { continue };
        out.extend(held_by_value(n, value).into_iter().map(|f| (f, format!("in the property “{key}”"))));
    }
    // the HTML is read from the text, not from the tree: the tree splits a tag at an emphasis (`_`, `*`, `==`, `~~`), a formula and a line break, and the name stays on the page
    out.extend(html_values(&written_text(n.text)).iter().filter_map(|v| held_by(n, v)).map(|f| (f, "in HTML".to_string())));
    out
}

/// The words for the names of held files that the note still holds, one line for each file and place, in the order of the lines: `A.md: the page still holds the name of plan.pdf,
/// which is not sent, in the property “cover”`. Never names the private note. Empty when no file is held, or the note holds none of their names.
pub(super) fn of(n: &Note, tree: &[u8]) -> Vec<String> {
    if n.private.is_empty() || !may_name(n) {
        return Vec::new();
    }
    let Ok(doc) = serde_json::from_slice::<Value>(tree) else { return Vec::new() };
    let lines: BTreeSet<String> =
        places(n, &doc).into_iter().map(|(file, place)| format!("{}: the page still holds the name of {}, which is not sent, {place}", n.key, file.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())).collect();
    lines.into_iter().collect()
}
