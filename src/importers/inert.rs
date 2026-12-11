//! The text of an importer is inert (EXT-147 point 4, EXT-116, SEC-041, SEC-042): add-ons are untrusted, so the host and not the add-on
//! makes the Markdown it proposes safe. Every body goes through [`remote_text::neutralise`]: `[[` and `![[` are escaped (no text becomes a
//! link or an embed of the vault), `file:` addresses are broken and raw HTML is escaped.
//!
//! **One narrow exception, for importers only** (owner decision 2026-12-10, a narrow widening of SEC-041): the five tags `<u>`, `<sub>`,
//! `<sup>`, `<details>` and `<summary>` stay, with no attribute, when each is opened and closed in the same note and they nest as HTML
//! allows (`<summary>` directly in `<details>`, `<details>` not inside a phrasing tag). A tag with an attribute, an unclosed or misnested
//! tag, a script or any other tag is escaped as before, and no other add-on's text gets the exception.

use crate::remote_text::neutralise;

/// The tags that are kept, as written; the index of a tag is the placeholder that stands for it while the rest is neutralised.
const TAGS: [&str; 10] = ["<u>", "</u>", "<sub>", "</sub>", "<sup>", "</sup>", "<details>", "</details>", "<summary>", "</summary>"];

/// The first of the private-use characters that stand for a kept tag: no text of an importer holds one (they are removed first).
const PLACEHOLDER: u32 = 0xE100;

/// How deep kept tags may nest; a deeper one is escaped.
const MAX_NEST: usize = 20;

/// A kept tag at a place of the text.
struct Found {
    at: usize,
    kind: usize,
    keep: bool,
}

fn is_placeholder(c: char) -> bool {
    (PLACEHOLDER..PLACEHOLDER + 0x100).contains(&(c as u32))
}

/// Where each of the five tags stands in `text`, with whether it is kept: whether it is opened and closed properly.
fn find_tags(text: &str) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut at = 0;
    while let Some(i) = text[at..].find('<') {
        let pos = at + i;
        at = pos + 1;
        if let Some(kind) = TAGS.iter().position(|t| text[pos..].starts_with(t)) {
            found.push(Found { at: pos, kind, keep: false });
            at = pos + TAGS[kind].len();
        }
    }
    // a stack of the open tags (their index in `found`); an opening tag is kept when it closes
    let mut open: Vec<usize> = Vec::new();
    let name = |kind: usize| kind / 2;
    for n in 0..found.len() {
        let kind = found[n].kind;
        if kind.is_multiple_of(2) {
            // `u`, `sub` and `sup` may stand anywhere; `details` not inside them or in a `summary`; `summary` only directly in `details`
            let parent = open.last().map(|p| name(found[*p].kind));
            let fits = match name(kind) {
                0..=2 => true,
                3 => matches!(parent, None | Some(3)),
                _ => parent == Some(3),
            };
            if fits && open.len() < MAX_NEST {
                open.push(n);
            }
        } else if open.last().is_some_and(|p| name(found[*p].kind) == name(kind)) {
            if let Some(p) = open.pop() {
                found[p].keep = true;
                found[n].keep = true;
            }
        }
    }
    found.retain(|f| f.keep);
    found
}

/// `text` for a note: neutralised, with the kept tags of the exception.
pub fn inert_text(text: &str) -> String {
    let text: String = text.chars().filter(|c| !is_placeholder(*c)).collect();
    let mut protected = String::with_capacity(text.len());
    let mut from = 0;
    for f in find_tags(&text) {
        protected.push_str(&text[from..f.at]);
        protected.push(char::from_u32(PLACEHOLDER + f.kind as u32).unwrap_or('\u{FFFD}'));
        from = f.at + TAGS[f.kind].len();
    }
    protected.push_str(&text[from..]);
    let inert = neutralise(&protected);
    let mut out = String::with_capacity(inert.len());
    for c in inert.chars() {
        match (c as u32).checked_sub(PLACEHOLDER).and_then(|k| TAGS.get(k as usize)) {
            Some(tag) => out.push_str(tag),
            None => out.push(c),
        }
    }
    out
}
