//! Rewrite Paperless links (DMS-060, DMS-061, ADR-0061, #972): after a server move the old address is kept as an alias of the new
//! one (Settings → Add-ons → Paperless); this turns the links that use an alias into links on the base address. Only recognised links are
//! touched (DMS-061), nothing inside code spans or fenced blocks, and the dialog shows what will change before it does. The
//! text work is here, tested without a window; the notes are written by the window (`app/dms.rs`, `edit_note_text`).

use super::links::Recogniser;
use std::ops::Range;
use std::path::PathBuf;

/// The most examples (old address, new address) the dialog shows.
pub(crate) const MAX_EXAMPLES: usize = 5;

/// The text of `text` with every link that uses an alias on the base address, and how many links changed; `None` when there is
/// none. The address of `[label](address)` and a bare address are changed; a label that is the old address is changed with it.
pub(crate) fn rewrite(text: &str, rec: &Recogniser) -> Option<(String, usize)> {
    let (edits, _) = edits_of(text, rec);
    if edits.is_empty() {
        return None;
    }
    let count = edits.iter().filter(|e| e.link).count();
    let mut out = text.to_string();
    for e in edits.iter().rev() {
        out.replace_range(e.range.clone(), &e.new);
    }
    Some((out, count))
}

/// One replacement of text.
struct Edit {
    range: Range<usize>,
    new: String,
    /// the address of a link (a label that repeats it is an edit too, but not another link)
    link: bool,
}

/// The replacements of `text` in the order of the text, and the (old, new) address of each link.
fn edits_of(text: &str, rec: &Recogniser) -> (Vec<Edit>, Vec<(String, String)>) {
    let mut edits = Vec::new();
    let mut pairs = Vec::new();
    // find_web_links skips fenced blocks and code spans
    for w in crate::lists::find_web_links(text) {
        let Some(doc) = rec.recognise(&w.url).filter(|d| d.alias) else { continue };
        let new = rec.on_base(&w.url, &doc);
        // `[label](address)`: the address stands after the label; a bare address and `<address>` are the whole link
        let whole = w.label_range == w.range || text[w.range.clone()].starts_with('<');
        let from = if whole { w.range.start } else { w.label_range.end };
        let Some(at) = text.get(from..w.range.end).and_then(|t| t.find(&w.url)).map(|i| from + i) else { continue };
        if !whole && text.get(w.label_range.clone()) == Some(w.url.as_str()) {
            edits.push(Edit { range: w.label_range.clone(), new: new.clone(), link: false });
        }
        edits.push(Edit { range: at..at + w.url.len(), new: new.clone(), link: true });
        pairs.push((w.url, new));
    }
    edits.sort_by_key(|e| e.range.start);
    (edits, pairs)
}

/// What the rewrite would do to one note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) rel: PathBuf,
    /// the text the plan was made from: the note is changed only while it still says this
    pub(crate) text: String,
    pub(crate) links: usize,
    /// the first changes, as (old address, new address)
    pub(crate) examples: Vec<(String, String)>,
}

/// The notes among `notes` (path, text) that have links to change, in the order of their paths (DMS-060).
pub(crate) fn plan<'a>(notes: impl Iterator<Item = (&'a PathBuf, &'a str)>, rec: &Recogniser) -> Vec<Item> {
    let mut items: Vec<Item> = notes
        .filter_map(|(rel, text)| {
            let (edits, mut pairs) = edits_of(text, rec);
            let links = edits.iter().filter(|e| e.link).count();
            pairs.truncate(MAX_EXAMPLES);
            (links > 0).then(|| Item { rel: rel.clone(), text: text.to_string(), links, examples: pairs })
        })
        .collect();
    items.sort_by(|a, b| a.rel.cmp(&b.rel));
    items
}

/// The dialog of the rewrite: what it was asked for and what it will change.
pub(crate) struct Dialog {
    pub(crate) rec: Recogniser,
    /// the note that was open when it was asked for, if any: the narrow scope
    pub(crate) note: Option<PathBuf>,
    /// the scope is the whole vault, not just `note`
    pub(crate) whole_vault: bool,
    pub(crate) plan: Vec<Item>,
}

#[cfg(test)]
#[path = "rewrite_tests.rs"]
mod tests;
