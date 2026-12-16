//! The pictures of a note in the Word file (DOCX-026, #1440): a picture written the Markdown way, `![alt](target "title")`,
//! is looked up like the reading view and the other exports look it up (`Vault::resolve_media`: the note's own folder, the
//! vault's top folder, a bare name anywhere) and written with the percent-encoded vault path of its file, so that pandoc,
//! which searches only the work folder and the vault's top folder, finds it (the `![[…]]` embeds are written the same way
//! by `prepare_text_with`, DOCX-003). A picture that will not be in the Word file is named in the export's warnings (DOCX-016).
//! Only files of the vault get a path: a picture from outside stays as written and the filter drops it (DOCX-023).

use crate::vault::{rel_to_string, Shown, Vault};
use std::ops::Range;
use std::path::Path;

/// What a path must not hold to be written in `![[…]]` (DOCX-003): the characters that end a target or the link.
pub const UNWRITABLE: [char; 4] = ['#', '|', '[', ']'];

/// The extensions (lower case) of the picture files that count: the types of the filter's `PICTURES` list
/// (`assets/export/shale-docx-export.lua`, which a test keeps the same) and `webp`, which `webp::as_png` makes PNG (DOCX-025).
pub const PICTURE_TYPES: [&str; 11] = ["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "svg", "emf", "wmf", "webp"];

/// What becomes of one picture.
enum Fate {
    /// not a matter of this module
    Leave,
    /// the destination is written as this (encoded) vault path
    Write(String),
    /// the picture will not be in the Word file: why
    Warn(String),
}

/// Whether `target` names a picture file by its extension, in any case.
fn is_picture(target: &str) -> bool {
    Path::new(target).extension().and_then(|e| e.to_str()).is_some_and(|e| PICTURE_TYPES.contains(&e.to_ascii_lowercase().as_str()))
}

/// Whether the filter would take `path` (a vault path) for an address: it starts with letters and a colon (`Project: X/p.png`),
/// which `inside_vault` of the filter refuses (DOCX-023). Such a picture cannot be in the Word file.
fn looks_like_address(path: &str) -> bool {
    let mut chars = path.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic()) && chars.find(|c| !(c.is_ascii_alphanumeric() || matches!(*c, '+' | '.' | '-'))) == Some(':')
}

/// The bytes of the front matter, which the export takes off.
fn front_matter_len(text: &str) -> usize {
    text.split_inclusive('\n').take(crate::markdown::front_matter_lines(text)).map(str::len).sum()
}

/// What happens to the picture `target` of the note `rel`; `wiki`: written `![[target]]`, which `prepare_text_with` writes itself,
/// so that only a path it cannot write is a matter here. A formula SVG of a wiki embed is math, no picture.
fn fate(vault: &Vault, rel: &Path, target: &str, wiki: bool, formula: &dyn Fn(&str) -> Option<String>) -> Fate {
    if !is_picture(target) || (target.contains("://") && !crate::media::outside::is_file_link(target)) || (wiki && formula(target).is_some()) {
        return Fate::Leave;
    }
    match vault.resolve_media(target, Some(rel)) {
        Shown::Vault(p) => {
            let path = rel_to_string(&p);
            if looks_like_address(&path) {
                Fate::Warn(format!("“{path}” starts with a word and a colon, which the Word export takes for an address and does not read; rename the folder; it is not in the Word file"))
            } else if wiki && path.contains(UNWRITABLE) {
                Fate::Warn(format!("“{path}” has a character in its path that a [[link]] cannot hold (# | [ ]); write the picture as ![](…) or rename the folder; it is not in the Word file"))
            } else if wiki {
                Fate::Leave
            } else {
                Fate::Write(crate::encoding::percent_path(&path))
            }
        }
        Shown::Outside(_) => Fate::Warn(format!("“{target}” is outside the vault; only pictures of the vault are put in the Word file, so it is left out")),
        Shown::Nothing => Fate::Warn(format!("“{target}” was not found in the vault; it is not in the Word file")),
        Shown::Checking { .. } => Fate::Leave,
    }
}

/// The range of the destination of a Markdown picture without the blanks around it (angle brackets are part of it).
fn destination(text: &str, target_range: &Range<usize>) -> Option<Range<usize>> {
    let raw = text.get(target_range.clone())?;
    let start = target_range.start + (raw.len() - raw.trim_start().len());
    Some(start..start + raw.trim().len())
}

/// One change of the text: the range of the text that goes and what comes in its place.
struct Edit {
    range: Range<usize>,
    text: String,
    /// for an `<img>` tag: the warning that goes with it, given when the tag is changed (DOCX-027)
    warning: Option<String>,
    /// an `<img>` tag: its place in a raw HTML block matters
    tag: bool,
}

/// `s` as plain text of a Markdown line: every ASCII punctuation character is escaped (also `|`, so that it holds in a table cell),
/// and a line break or tab is a blank.
fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            c if c.is_ascii_punctuation() => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_whitespace() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// `address` as the destination of a Markdown link: what ends or breaks a destination is percent-encoded.
fn link_address(address: &str) -> String {
    let mut out = String::with_capacity(address.len());
    for c in address.chars().filter(|c| !c.is_control()) {
        match c {
            ' ' | '(' | ')' | '<' | '>' | '\\' => out.push_str(&format!("%{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Whether the tag at `at` is the words of a link already: in the label of a Markdown link or between `<a>` and `</a>`; a link
/// does not hold a link. `lower` is `text` in lower case.
fn in_link(lower: &str, links: &[crate::markdown::LinkSpan], web: &[crate::lists::WebLink], at: usize) -> bool {
    if links.iter().any(|l| l.markdown_style && !l.embed && l.range.contains(&at)) || web.iter().any(|w| w.label_range.contains(&at)) {
        return true;
    }
    let before = &lower[..at];
    let open = ["<a ", "<a>", "<a\t", "<a\n"].iter().filter_map(|p| before.rfind(p)).max();
    open.is_some_and(|o| before.rfind("</a>").is_none_or(|c| c < o) && lower[at..].contains("</a>"))
}

/// What the tag `tag` of the note `rel` becomes: the Markdown that is written in its place and the warning that goes with it.
/// A web address is a link (`nested`: its words only), fetched by nobody; the rest is looked up like a Markdown picture (DOCX-026).
fn tag_text(vault: &Vault, rel: &Path, tag: &crate::markdown::ImgTag, nested: bool) -> (String, Option<String>) {
    let alt = tag.alt.as_deref().map(crate::html_markdown::decode_entities).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let src = tag.src.trim();
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("data:") {
        return (escaped(&alt), Some("A picture written as a data: address is not in the Word file; only its alt text is".to_string()));
    }
    if lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//") {
        let address = crate::html_markdown::decode_entities(src);
        let words = escaped(if alt.is_empty() { &address } else { &alt });
        return (if nested { words } else { format!("[{words}]({})", link_address(&address)) }, None);
    }
    let target = crate::markdown::percent_decode(src);
    let name = target.rsplit(['/', '\\']).next().unwrap_or("").to_string();
    let words = escaped(if alt.is_empty() { &name } else { &alt });
    if !is_picture(&target) {
        return (words, Some(format!("“{target}” is not a picture type that Word can show; its words are written instead")));
    }
    if target.contains("://") && !crate::media::outside::is_file_link(&target) {
        return (format!("![{words}]()"), Some(format!("“{target}” is outside the vault; only pictures of the vault are put in the Word file, so it is left out")));
    }
    match fate(vault, rel, &target, false, &|_| None) {
        Fate::Write(path) => (format!("![{}]({path}{})", escaped(&alt), tag.width.map_or(String::new(), |w| format!(" \"shale-size={w}\""))), None),
        Fate::Warn(why) => (format!("![{words}]()"), Some(why)),
        Fate::Leave => (format!("![{words}]()"), None),
    }
}

/// The edits for the Markdown pictures of `text` and the warnings of the `![[…]]` and Markdown pictures that will not be in the file.
fn picture_edits(vault: &Vault, rel: &Path, text: &str, body: usize, formula: &dyn Fn(&str) -> Option<String>) -> (Vec<Edit>, Vec<String>) {
    let (mut edits, mut warnings) = (Vec::new(), Vec::new());
    for link in crate::markdown::find_links(text).iter().filter(|l| l.embed && l.range.start >= body) {
        let wiki = text.get(link.range.clone()).is_some_and(|t| t.starts_with("![["));
        if !wiki && !link.markdown_style {
            // an `<img>` tag: `tag_edits` reads it
            continue;
        }
        match fate(vault, rel, &link.target, wiki, formula) {
            Fate::Leave => {}
            Fate::Write(path) => {
                edits.extend(destination(text, &link.target_range).map(|range| Edit { range, text: path, warning: None, tag: false }));
            }
            Fate::Warn(why) => {
                if !warnings.contains(&why) {
                    warnings.push(why);
                }
            }
        }
    }
    (edits, warnings)
}

/// The edits for the `<img>` tags of `text` (DOCX-027) and the warning of a tag that spreads over several lines.
fn tag_edits(vault: &Vault, rel: &Path, text: &str, body: usize) -> (Vec<Edit>, Vec<String>) {
    let (mut edits, mut warnings) = (Vec::new(), Vec::new());
    let tags: Vec<_> = crate::markdown::img_tags(text).into_iter().filter(|t| t.range.start >= body).collect();
    if tags.is_empty() {
        return (edits, warnings);
    }
    let (links, web, lower) = (crate::markdown::find_links(text), crate::lists::find_web_links(text), text.to_ascii_lowercase());
    for tag in &tags {
        if !tag.closed {
            let why = "An <img> tag that spreads over several lines is not read as a picture; write it on one line or as ![](…), or Word may leave it out with the text around it".to_string();
            if !warnings.contains(&why) {
                warnings.push(why);
            }
            continue;
        }
        let (words, warning) = tag_text(vault, rel, tag, in_link(&lower, &links, &web, tag.range.start));
        edits.push(Edit { range: tag.range.clone(), text: words, warning, tag: true });
    }
    (edits, warnings)
}

/// `out` with `edit` made. A tag in a raw HTML block of its line ends the block (`html_block`); one in `<pre>`, `<script>` or
/// `<style>` stays; one in a list or a quote that starts such a block there is written but also a warning, for it may be lost.
fn apply(out: &mut String, edit: Edit, told: &mut Vec<String>) {
    use super::html_block::{place, split, Place};
    let mut warning = edit.warning;
    if edit.tag {
        match place(out, edit.range.start) {
            Place::Verbatim => return,
            Place::Open => {
                let (range, text) = split(out, edit.range, &edit.text);
                out.replace_range(range, &text);
                told.extend(warning);
                return;
            }
            Place::Container => told.push("An <img> tag in a list or a quote that starts an HTML block (<div>, <p>, <table> …) may be left out of the Word file; write the picture as ![](…)".to_string()),
            Place::Free => {}
        }
    }
    out.replace_range(edit.range, &edit.text);
    told.extend(warning.take());
}

/// `text`, the text of the note `rel`, with the destination of each Markdown picture of the vault written as the percent-encoded
/// vault path of its file (alt text and title stay as they are), each `<img>` tag written as a Markdown picture or its words
/// (DOCX-027), and the warnings of the pictures that will not be in the Word file, once for each. Nothing in code, comments or
/// the front matter.
pub fn vault_paths(vault: &Vault, rel: &Path, text: &str, formula: &dyn Fn(&str) -> Option<String>) -> (String, Vec<String>) {
    if !text.contains("![") && !text.as_bytes().windows(4).any(|w| w.eq_ignore_ascii_case(b"<img")) {
        return (text.to_string(), Vec::new());
    }
    let body = front_matter_len(text);
    let (mut edits, mut warnings) = picture_edits(vault, rel, text, body, formula);
    let (tags, tag_warnings) = tag_edits(vault, rel, text, body);
    edits.extend(tags);
    edits.sort_by_key(|e| e.range.start);
    let mut out = text.to_string();
    let mut late = Vec::new();
    // from the end, so that the ranges before stay right
    for edit in edits.into_iter().rev() {
        apply(&mut out, edit, &mut late);
    }
    late.reverse();
    for w in tag_warnings.into_iter().chain(late) {
        if !warnings.contains(&w) {
            warnings.push(w);
        }
    }
    (out, warnings)
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
