//! The references of an importer's text (EXT-147 point 4): an add-on never writes a link or an embed of the vault; it proposes a
//! **reference** and the host turns it into a link once the names are chosen, so the links the host makes here are the only links an
//! importer's text produces (SEC-041).
//!
//! * `{{note:<path>[#section][|label]}}`: a link to a note of the import, `<path>` below the import folder without `.md` (empty: this note,
//!   `{{note:#section}}`); `!{{note:<path>}}` embeds it.
//! * `{{file:<media id>[|label]}}`: a link to a media file; `!{{file:<media id>[|width[|label]]}}`: an embed when the file is an image
//!   (with the width), and a link with the label, or the file's name, for any other file.
//!
//! A reference to something that is not in this import is its label as text: it can reach nothing else. A `|` in a table cell may come as `\|`.

use crate::remote_text::plain_name;
use std::collections::HashMap;

/// A media file once the host has named it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaTarget {
    /// the path of the file from the vault root
    pub path: String,
    pub image: bool,
    /// the text of a link that names no label: the name of the file the host made, or for a file the vault had already, the source's own name
    pub name: String,
}

/// What a reference can point to: the notes of the import and its media files.
pub struct Targets<'a> {
    /// the path of each note below the import folder without `.md` → its path from the vault root without `.md`
    pub notes: &'a HashMap<String, String>,
    /// the media id → the file
    pub media: &'a HashMap<String, MediaTarget>,
}

/// The longest reference that is read; a longer `{{` is text.
const MAX_REFERENCE: usize = 2048;

/// A label or section of a link: one line, and no character that ends a wikilink early (EXT-113, EXT-116).
fn clean(s: &str) -> String {
    plain_name(s).replace(['[', ']', '|'], " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The last part of a path or media id, for a reference that has nothing to point to.
fn last_part(s: &str) -> &str {
    s.rsplit(['/', ':']).next().unwrap_or(s)
}

/// The first `max` bytes of `s`, cut at a character boundary.
fn prefix(s: &str, max: usize) -> &str {
    let mut n = max.min(s.len());
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

fn width(s: Option<&str>) -> Option<&str> {
    s.filter(|w| !w.is_empty() && w.len() <= 5 && w.bytes().all(|b| b.is_ascii_digit()))
}

fn note_link(parts: &[&str], embed: bool, t: &Targets) -> String {
    let (path, section) = parts[0].split_once('#').unwrap_or((parts[0], ""));
    let (section, label) = (clean(section), parts.get(1).map(|l| clean(l)).unwrap_or_default());
    let shown = |fallback: &str| if label.is_empty() { clean(fallback) } else { label.clone() };
    let section_part = if section.is_empty() { String::new() } else { format!("#{section}") };
    if path.is_empty() {
        return if section.is_empty() { shown("") } else { format!("[[#{section}{}]]", if label.is_empty() { String::new() } else { format!("|{label}") }) };
    }
    match t.notes.get(path) {
        Some(full) if embed => format!("![[{full}]]"),
        Some(full) => format!("[[{full}{section_part}{}]]", if label.is_empty() { String::new() } else { format!("|{label}") }),
        None => shown(last_part(path)),
    }
}

fn file_link(parts: &[&str], embed: bool, t: &Targets) -> String {
    let id = parts[0];
    let Some(m) = t.media.get(id) else {
        let label = parts.get(if embed { 2 } else { 1 }).map(|l| clean(l)).unwrap_or_default();
        return if label.is_empty() { clean(last_part(id)) } else { label };
    };
    if embed && m.image {
        return match width(parts.get(1).copied()) {
            Some(w) => format!("![[{}|{w}]]", m.path),
            None => format!("![[{}]]", m.path),
        };
    }
    let label = parts.get(if embed { 2 } else { 1 }).map(|l| clean(l)).unwrap_or_default();
    format!("[[{}|{}]]", m.path, if label.is_empty() { clean(&m.name) } else { label })
}

/// `text` with every reference turned into the link it means.
pub fn resolve(text: &str, t: &Targets) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("{{") {
        let body = &rest[at + 2..];
        let kind = ["note:", "file:"].iter().find(|k| body.starts_with(**k));
        let end = prefix(body, MAX_REFERENCE).find("}}");
        let (Some(kind), Some(end)) = (kind, end) else {
            out.push_str(&rest[..at + 2]);
            rest = body;
            continue;
        };
        let embed = rest[..at].ends_with('!');
        out.push_str(&rest[..at - usize::from(embed)]);
        let inner = body[kind.len()..end].replace("\\|", "|");
        let parts: Vec<&str> = inner.splitn(3, '|').collect();
        out.push_str(&if *kind == "note:" { note_link(&parts, embed, t) } else { file_link(&parts, embed, t) });
        rest = &body[end + 2..];
    }
    out.push_str(rest);
    out
}
