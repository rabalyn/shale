//! What a diagram contributes to the vault's link index (EXT-363, #1439): the texts and links that an add-on's `diagram/index` answered for each page, made into the plain lines the index
//! reads like the lines of a drawing (`drawing::link_lines`). **Everything here is untrusted text** (EXT-361): the add-on's answer, and the cache file of a diagram's index, which lies in a
//! folder a person may edit. Nothing in a text is run, no markup is kept, and a text can never make a second line, a task, a tag, a front matter or a block of its own in the index.
//!
//! **The line.** Every line starts with the name of the page in round brackets: `(Page 1) text`. The name is made flat (one line, no control or direction character, at most
//! [`MAX_PAGE_CHARS`] characters) and its square brackets are made round, so it can open no link; because a line always starts with `(`, it can be no list item, task, heading, quote, front
//! matter or check line, whatever the add-on wrote. A text with a `[[link]]` in it stays a line with that link (the link of a diagram counts, DRAW-016); a link field of an item
//! becomes `[[target]]` when it names something of the vault ([`is_vault_link`]: not a web address, not a `data:page/id,` link, not any other scheme). The number of lines, their length and
//! the size of the whole are bounded ([`MAX_LINES`], [`MAX_LINE_CHARS`], [`MAX_TEXT_BYTES`]), so a hostile file cannot make the index grow.
//!
//! [`check_text`] says whether a text is one this module could have made: the vault takes only such texts, wherever they come from.

use shale_source_protocol::IndexedFile;
use std::collections::HashSet;

/// The most lines a diagram has in the index.
pub const MAX_LINES: usize = 4000;
/// The most characters of a line, the page name and its brackets included.
pub const MAX_LINE_CHARS: usize = 1000;
/// The most bytes of the lines of one diagram.
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
/// The most characters of the name of a page in a line.
pub const MAX_PAGE_CHARS: usize = 60;
/// The most characters of a link target.
const MAX_TARGET_CHARS: usize = 512;
/// The most texts and links looked at for one diagram, whatever they make of lines: a hostile answer of many empty texts costs this much and no more.
const MAX_SCANNED: usize = 100_000;

/// A character that is not kept: a control character that is no white space, and the characters that hide or reorder text (zero width, direction marks, byte order mark).
fn odd(c: char) -> bool {
    (c.is_control() && !c.is_whitespace()) || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
}

/// `text` on one line: odd characters and every run of white space (line breaks, tabs and the separators of Unicode included) become one blank, the ends are trimmed, and at most `max`
/// characters stay.
pub fn flat(text: &str, max: usize) -> String {
    let spaced: String = text.chars().map(|c| if odd(c) { ' ' } else { c }).collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(max).collect()
}

/// Whether a link of an item names something of the vault (a note, a file, a path), as a drawing's link field does: not an address with `://`, not one of an other scheme (`data:page/id,`,
/// `mailto:`), not one that holds a bracket or a bar (it could end a link and begin another). `Re: plan` is a name; `Re:plan` and `data:x` are not.
pub fn is_vault_link(target: &str) -> bool {
    if target.is_empty() || target.contains("://") || target.contains(['[', ']', '|']) {
        return false;
    }
    if let Some((scheme, rest)) = target.split_once(':') {
        let schemey = scheme.len() >= 2 && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        if schemey && !rest.starts_with(char::is_whitespace) {
            return false;
        }
    }
    true
}

/// The name of a page as it stands in a line: flat, short, and with round brackets where it had square ones.
fn page_label(name: &str) -> String {
    let label = flat(name, MAX_PAGE_CHARS).replace('[', "(").replace(']', ")");
    if label.is_empty() {
        "?".to_string()
    } else {
        label
    }
}

/// The lines of a diagram's index and, beside each line, the id of the page it belongs to (so that a result opens the diagram at that page, EXT-363): the id is not the flattened and shortened
/// name in the line, which two pages may share. `pages` has as many ids as `text` has lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageLines {
    pub text: String,
    pub pages: Vec<String>,
}

/// The lines made so far, and what they cost.
#[derive(Default)]
struct Builder {
    lines: Vec<String>,
    pages: Vec<String>,
    seen: HashSet<String>,
    bytes: usize,
}

impl Builder {
    /// Adds `line` of the page `id` unless it is there already; false when the diagram has all the lines it may have.
    fn push(&mut self, line: String, id: &str) -> bool {
        if self.lines.len() >= MAX_LINES || self.bytes + line.len() + 1 > MAX_TEXT_BYTES {
            return false;
        }
        if self.seen.insert(line.clone()) {
            self.bytes += line.len() + 1;
            self.lines.push(line);
            self.pages.push(id.to_string());
        }
        true
    }
}

/// The text of the index for one file: a line for each text of each page and for each link of a page that names something of the vault, in the order of the pages (EXT-363), with the id of the
/// page beside each line.
pub fn index_text(file: &IndexedFile) -> PageLines {
    let mut out = Builder::default();
    let mut scanned = 0usize;
    'pages: for page in &file.pages {
        let prefix = format!("({})", page_label(&page.name));
        for text in &page.texts {
            scanned += 1;
            let flat_text = flat(text, MAX_LINE_CHARS);
            if scanned > MAX_SCANNED || (!flat_text.is_empty() && !out.push(cut(&format!("{prefix} {flat_text}")), &page.id)) {
                break 'pages;
            }
        }
        for link in &page.links {
            scanned += 1;
            let target = flat(link, MAX_TARGET_CHARS);
            if scanned > MAX_SCANNED || (is_vault_link(&target) && !out.push(cut(&format!("{prefix} [[{target}]]")), &page.id)) {
                break 'pages;
            }
        }
    }
    PageLines { text: out.lines.join("\n"), pages: out.pages }
}

/// `line` with at most [`MAX_LINE_CHARS`] characters.
fn cut(line: &str) -> String {
    line.chars().take(MAX_LINE_CHARS).collect()
}

/// Whether `text` is one [`index_text`] could have made: within the bounds, every line starting with `(` and holding no character that [`flat`] would have changed. The vault takes
/// no other text (a cache file that was edited, a caller that did not make it here).
pub fn check_text(text: &str) -> bool {
    if text.len() > MAX_TEXT_BYTES {
        return false;
    }
    let mut count = 0;
    for line in text.split('\n') {
        count += 1;
        if text.is_empty() {
            break;
        }
        let tidy = line.starts_with('(') && line.chars().count() <= MAX_LINE_CHARS && !line.chars().any(|c| odd(c) || (c.is_whitespace() && c != ' '));
        if count > MAX_LINES || !tidy {
            return false;
        }
    }
    true
}

/// Whether `lines` is one [`index_text`] could have made: [`check_text`], and for each line the id of its page by the **rule of the protocol** (`check_id`: not empty, at most 256 bytes, no control
/// character), which is the rule the add-on's answer passed. An id is never shown and never part of a line, so it is not flattened: a page called `page 1` or with a zero-width character in its id is indexed.
pub fn check_lines(lines: &PageLines) -> bool {
    let count = if lines.text.is_empty() { 0 } else { lines.text.split('\n').count() };
    check_text(&lines.text) && lines.pages.len() == count && lines.pages.iter().all(|id| shale_source_protocol::validate::check_id("page id", id).is_ok())
}

#[cfg(test)]
mod tests;
