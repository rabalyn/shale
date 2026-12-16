//! A layout note after a rewrite by the host (OWN-013, #1409): a rename or a move that points a link at another file, or any other rewrite of text that
//! `Vault::write_rewrite` makes, is no edit of the person, so the check line of the note follows it (`own::rebase`) and the legacy fingerprint of a note that nobody
//! edited follows too. The core cannot split a layout note into parts, because its layout is in the add-on's manifest: when an add-on starts, [`register`] gives the
//! core a function per layout (`note_rules::register_layouts`), and `note_rules::rewritten` asks them. Pure: text in, text out.

use super::find::identity_of;
use super::hash::{fingerprint, owned_text};
use super::owned::{self, parts_of, TITLE};
use super::parse::{is_part_start, Existing};
use super::LayoutExt as _;
use crate::markdown::{front_matter_lines, front_matter_values};
use crate::own::canon::{unix, uses_crlf, with_ends};
use crate::own::line::{self, attach, Entry, State};
use crate::own::rebase::rebase;
use shale_source_protocol::NoteLayout;
use std::sync::Arc;

/// The layouts of the add-on `id` (its manifest's families) are what the core asks about a note that has none of the kinds it knows. Called when the add-on starts. Stopping it
/// does not take them away: the layout is still the right one for the notes it wrote.
pub fn register(id: &str, layouts: &[&NoteLayout]) {
    let rewrites = layouts
        .iter()
        .map(|l| {
            let layout = (*l).clone();
            Arc::new(move |old: &str, new: &str| rewritten(&layout, old, new)) as crate::note_rules::LayoutRewrite
        })
        .collect();
    crate::note_rules::register_layouts(id, rewrites);
}

/// Whether a part id is one that a layout note makes (OWN-002): the title, a field, a section or its heading.
fn makes(id: &str) -> bool {
    id == TITLE || ["f:", "s:", "h:"].iter().any(|p| id.starts_with(p))
}

/// The two texts are the same item: both carry the identity keys of the layout, with the same values.
fn same_item(layout: &NoteLayout, old: &str, new: &str) -> bool {
    let identity = |t: &str| identity_of(layout, &front_matter_values(t)).filter(|i| !i.is_empty());
    identity(old).is_some() && identity(old) == identity(new)
}

/// `text` (a note read as `\n` text, without its line) with the legacy fingerprint line of the front matter set to `hash`; None when the note has no such line.
fn stamped(layout: &NoteLayout, text: &str, hash: &str) -> Option<String> {
    let key = layout.hash()?;
    let count = front_matter_lines(text);
    let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
    let at = (1..count.saturating_sub(1)).find(|&i| !lines[i].starts_with([' ', '\t', '-', '#']) && lines[i].split(':').next().is_some_and(|k| k.trim().eq_ignore_ascii_case(key)))?;
    let written = lines[at].split(':').next().unwrap_or(key).trim_end().to_string();
    lines[at] = format!("{written}: {hash}");
    Some(lines.join("\n"))
}

/// The entries in the order of the note's own line, then any that it did not have, in the order of the parts.
fn in_order(rebased: Vec<Entry>, line: Option<&[Entry]>) -> Vec<Entry> {
    let Some(line) = line else { return rebased };
    let mut out: Vec<Entry> = line.iter().filter_map(|o| rebased.iter().find(|r| r.id == o.id).cloned()).collect();
    out.extend(rebased.iter().filter(|r| !line.iter().any(|o| o.id == r.id)).cloned());
    out
}

/// `new`, the note `old` after a rewrite of the host, made right for the layout: the check line follows the parts that matched (they keep matching, and remember what the
/// source gave, `own::rebase`), and the legacy fingerprint follows when it proved the note unedited before. None when the note is no note of this layout, when it is not
/// understood (a foreign or damaged line, another line before and after the rewrite, a note that has neither a line nor a proof, an id this layout does not make) or when
/// nothing needs to change: the rewrite then stays as the host made it, and the person's text is never guessed at.
///
/// * A note **with a line**: its entries are rebased over the parts before and after; its hash is written anew only when it matched the old text (a hash that did not match
///   stays byte for byte, so an edit stays an edit for an older Shale too).
/// * A note **without a line** whose hash matched the old text is proven unedited: it gets its line, from the rebased entries, because without it the value of what the
///   source gave could not be kept; one without a proof stays without (unknown stays unknown).
/// * Nothing else of the text changes, and the line ends stay.
pub fn rewritten(layout: &NoteLayout, old: &str, new: &str) -> Option<String> {
    let (o, n) = (unix(old), unix(new));
    if !same_item(layout, &o, &n) {
        return None;
    }
    let (eo, en) = (Existing::parse(layout, &o)?, Existing::parse(layout, &n)?);
    let old_line: Option<Vec<Entry>> = match (&eo.state, &en.state) {
        (State::Entries(a), State::Entries(b)) if a == b && a.iter().all(|e| makes(&e.id)) => Some(a.clone()),
        (State::Missing, State::Missing) => None,
        _ => return None,
    };
    let proven = owned::is_proven(layout, &eo);
    if old_line.is_none() && !proven {
        return None;
    }
    let rebased = rebase(&owned::stored(layout, Some(&eo), false), &parts_of(layout, &eo), &parts_of(layout, &en));
    let entries = in_order(rebased, old_line.as_deref());
    // nothing for the line to follow, and no proof to write again: the rewrite stays as the host made it
    if !proven && old_line.as_deref() == Some(entries.as_slice()) {
        return None;
    }
    let mut body = line::take(&n, &|l| is_part_start(layout, l)).text;
    if proven {
        body = stamped(layout, &body, &fingerprint(&owned_text(layout, &en)))?;
    }
    let text = if entries.is_empty() { body } else { attach(&body, &entries) };
    // the proof must still hold for the note as it is now, or it is not written
    if proven && !Existing::parse(layout, &text).is_some_and(|e| owned::is_proven(layout, &e)) {
        return None;
    }
    let done = with_ends(&text, uses_crlf(new));
    (done != new).then_some(done)
}
