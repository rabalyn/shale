//! Render a new layout note and merge an update into the person's note (EXT-097, ZAM-037 to ZAM-039, ZAM-050, ZAM-057, OWN-001 to OWN-019):
//! the `render` of today's `zammad/note.rs`, driven by the manifest's layout and the add-on's owned parts. Pure text in,
//! text out, no files: the same proposal gives the same bytes (no time of the run in a note), the person's own text is
//! kept byte for byte, and an edit of an owned part is told apart by the check value of the part (`owned`): the part gets the
//! new version and the person's version goes into a block below it.
//!
//! A note is: the front matter, the `# title` line, the owned sections, the person's heading and what follows it.
//! Two steps: [`plan`] says which sections are new or changed (only their files are fetched, EXT-101), [`merge`]
//! writes the finished text with the files' links in it.

use super::hash::{fingerprint, owned_text};
use super::owned::{self, TITLE};
use super::parse::{Entry, Existing};
use super::scalar::{flow_list, render as render_value};
use super::section::{render as render_section, Resolved};
use super::LayoutExt;
use crate::own::blocks::{escape_markers, wrap};
use crate::own::canon::value;
use crate::own::line::{attach, Entry as LineEntry, State};
use crate::own::parts::{needs_copy, settle, Decision, Settle};
use shale_source_protocol::{KeyValue, LayoutKey, LayoutProposal, NoteLayout};

/// What a proposal changes in a note, before any file is fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The note has the frozen key: it is left as it is (ZAM-048).
    pub frozen: bool,
    /// The note's check line is of a format this Shale does not know (a newer Shale wrote it): the note is left as it is and the person is told (OWN-003).
    pub foreign: bool,
    /// The ids of the sections that are new or changed, in the proposal's order: only their files are fetched.
    pub fetch: Vec<String>,
}

/// How the text is made.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// `vault/retire` in replace mode (EXT-102): the frozen key is set (with this date when the parts do not carry it),
    /// the hash is dropped, and the frozen check is not made.
    pub replace: Option<String>,
    /// A part after the first of a note (EXT-096): the note's front matter stays where it is, the keys of the part are set in place
    /// or added after the owned keys, the count is written in place, and only the sections of the part are appended or replaced.
    pub append: bool,
    /// The note is what Shale just wrote plus what the host stamped into it (`created:`, `modified:`): every part of it is Shale's (OWN-017).
    pub trust: bool,
}

/// A finished note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    /// The finished note, its check line last (OWN-003).
    pub text: String,
    /// The note must be copied whole before it is written: a part of unknown state is replaced (OWN-017, OWN-019).
    pub copy: bool,
    /// How many of the person's versions were written as blocks by this merge (OWN-009).
    pub blocks: u32,
}

/// Whether the note carries the frozen key (EXT-095).
pub fn is_frozen(layout: &NoteLayout, existing: &Existing) -> bool {
    layout.frozen_key.as_ref().is_some_and(|k| existing.has(k))
}

/// Which sections of the proposal are new or changed: the note holds a section with the same id and the same block and
/// body (the heading and the links of the files do not count) as it is (ZAM-037).
pub fn plan(layout: &NoteLayout, proposal: &LayoutProposal, existing: Option<&Existing>, opts: &Options) -> Plan {
    let foreign = existing.is_some_and(|e| e.state == State::Foreign);
    let frozen = opts.replace.is_none() && existing.is_some_and(|e| is_frozen(layout, e) || e.state == State::Foreign);
    let stored = owned::stored(layout, existing, opts.trust);
    let fetch = proposal.sections.iter().filter(|s| !holds_current(layout, proposal, existing, &stored, opts, s)).map(|s| s.id.clone()).collect();
    Plan { frozen, foreign, fetch }
}

/// The note keeps its section as it is (OWN-009): the source says nothing new, or the part is the same.
fn holds_current(layout: &NoteLayout, proposal: &LayoutProposal, existing: Option<&Existing>, stored: &[LineEntry], opts: &Options, s: &shale_source_protocol::LayoutSection) -> bool {
    let verdict = if opts.replace.is_some() { owned::replace_verdict(layout, proposal, existing, s) } else { owned::section_verdict(layout, proposal, existing, stored, s) };
    matches!(verdict, Some(Decision::Keep | Decision::Adopt { .. }))
}

/// The text of a key's value, merged with the note's where the layout says so: a `union` list keeps the note's entries
/// first and appends the new ones, a prefix list keeps the entries without the prefix and replaces those with it.
fn value_text(layout: &NoteLayout, k: &LayoutKey, existing: Option<&Existing>) -> Option<String> {
    match &k.value {
        KeyValue::List(new) if layout.is_union(&k.key) => {
            let mut all = existing.map(|e| e.values(&k.key)).unwrap_or_default();
            for n in new {
                if !all.iter().any(|a| a.eq_ignore_ascii_case(n)) {
                    all.push(n.clone());
                }
            }
            // (a note of today holds `zammad-queries: []` when no query names it: an empty union list is written, not left out, unlike
            // an empty list of any other key, ZAM-050)
            Some(flow_list(&all))
        }
        KeyValue::List(new) if layout.is_leading_union(&k.key) => {
            // the proposal's entries first, then the note's old ones, each once without regard to case, as they are (EXT-111)
            let mut all: Vec<String> = Vec::new();
            for n in new.iter().cloned().chain(existing.map(|e| e.values(&k.key)).unwrap_or_default()) {
                if !all.iter().any(|a| a.eq_ignore_ascii_case(&n)) {
                    all.push(n);
                }
            }
            (!all.is_empty()).then(|| flow_list(&all))
        }
        KeyValue::List(new) if layout.prefix_of(&k.key).is_some() => {
            let prefix = layout.prefix_of(&k.key).unwrap_or("");
            let mut all: Vec<String> = existing.map(|e| e.values(&k.key).into_iter().filter(|t| !t.starts_with(prefix)).collect()).unwrap_or_default();
            for n in new.iter().filter(|n| n.starts_with(prefix)) {
                if !all.contains(n) {
                    all.push(n.clone());
                }
            }
            (!all.is_empty()).then(|| flow_list(&all))
        }
        v => render_value(v),
    }
}

fn is_late(layout: &NoteLayout, proposal: &LayoutProposal, key: &str) -> bool {
    layout.late_keys.iter().any(|k| k == key) || proposal.late_keys.iter().any(|k| k.key == key)
}

/// The front matter of a part after the first (EXT-096): the note's owned entries stay in their order, the keys the part names are set
/// in place or, when the note lacks them, added after the owned entries, and the count key is written in place from the sections.
fn front_appended(layout: &NoteLayout, proposal: &LayoutProposal, existing: &Existing, count: usize) -> String {
    let named: Vec<&LayoutKey> = proposal.keys.iter().chain(&proposal.late_keys).collect();
    let mut out = String::new();
    let mut done: Vec<&str> = Vec::new();
    let mut counted = false;
    for en in &existing.front {
        if layout.is_hash(&en.key) || !layout.owns(&en.key) {
            continue;
        }
        if layout.count_key.as_deref() == Some(en.key.as_str()) {
            out.push_str(&format!("{}: {count}\n", en.key));
            counted = true;
        } else if let Some(k) = named.iter().find(|k| k.key == en.key) {
            done.push(&k.key);
            match value_text(layout, k, Some(existing)) {
                Some(v) => out.push_str(&format!("{}: {v}\n", k.key)),
                None => en.lines.iter().for_each(|l| out.push_str(&format!("{l}\n"))),
            }
        } else {
            en.lines.iter().for_each(|l| out.push_str(&format!("{l}\n")));
        }
    }
    for k in named.iter().filter(|k| !done.contains(&k.key.as_str())) {
        if layout.count_key.as_deref() == Some(k.key.as_str()) {
            continue;
        }
        if let Some(v) = value_text(layout, k, Some(existing)) {
            out.push_str(&format!("{}: {v}\n", k.key));
        }
    }
    if let (Some(count_key), false) = (&layout.count_key, counted) {
        out.push_str(&format!("{count_key}: {count}\n"));
    }
    out
}

/// The front matter (without the hash and the person's keys) in the order of EXT-097 (a).
fn front(layout: &NoteLayout, proposal: &LayoutProposal, existing: Option<&Existing>, count: usize, opts: &Options) -> String {
    if let (true, Some(e)) = (opts.append, existing) {
        return front_appended(layout, proposal, e, count);
    }
    let named = |key: &str| proposal.keys.iter().chain(&proposal.late_keys).any(|k| k.key == key);
    let late = |key: &str| is_late(layout, proposal, key);
    let counted = |k: &LayoutKey| if layout.count_key.as_deref() == Some(k.key.as_str()) { LayoutKey { key: k.key.clone(), value: KeyValue::Number(count.into()) } } else { k.clone() };
    let main: Vec<(String, String)> = proposal.keys.iter().filter(|k| !late(&k.key)).map(counted).filter_map(|k| value_text(layout, &k, existing).map(|v| (k.key, v))).collect();
    // the note's own owned keys that the proposal does not name: a key of an owned prefix (the marks of a later phase)
    // follows the named ones, any other stays after the key that came before it in the note, so a run that says nothing
    // of a key keeps it where it was
    let (mut first, mut after_key, mut marks): (Vec<&Entry>, Vec<(String, &Entry)>, Vec<&Entry>) = (vec![], vec![], vec![]);
    let mut last: Option<String> = None;
    for en in existing.iter().flat_map(|e| e.front.iter()) {
        if layout.is_hash(&en.key) {
            continue;
        }
        if named(&en.key) {
            if !late(&en.key) {
                last = Some(en.key.clone());
            }
            continue;
        }
        // (the count key is written from the sections, wherever the note had it)
        if layout.count_key.as_deref() == Some(en.key.as_str()) {
            continue;
        }
        if !layout.owns(&en.key) || (opts.replace.is_some() && layout.frozen_key.as_deref() == Some(en.key.as_str())) {
            continue;
        }
        if layout.owns_by_prefix(&en.key) {
            marks.push(en);
        } else {
            match &last {
                Some(k) => after_key.push((k.clone(), en)),
                None => first.push(en),
            }
        }
    }
    let mut out = String::new();
    let push_entry = |out: &mut String, en: &Entry| out.extend(en.lines.iter().map(|l| format!("{l}\n")));
    first.iter().for_each(|en| push_entry(&mut out, en));
    for (k, v) in &main {
        out.push_str(&format!("{k}: {v}\n"));
        after_key.iter().filter(|(after, _)| after == k).for_each(|(_, en)| push_entry(&mut out, en));
    }
    if let Some(count_key) = layout.count_key.as_ref().filter(|k| !named(k)) {
        out.push_str(&format!("{count_key}: {count}\n"));
    }
    marks.iter().for_each(|en| push_entry(&mut out, en));
    for k in proposal.keys.iter().filter(|k| late(&k.key)).chain(&proposal.late_keys) {
        if let Some(v) = value_text(layout, k, existing) {
            out.push_str(&format!("{}: {v}\n", k.key));
        }
    }
    if let (Some(date), Some(frozen)) = (&opts.replace, &layout.frozen_key) {
        if !named(frozen) {
            out.push_str(&format!("{frozen}: {date}\n"));
        }
    }
    out
}

/// The note: new (`existing` is `None`), or the update of one that exists. The person's other keys, the person's heading
/// and what follows it are carried over byte for byte (ZAM-038). `resolved` says what the files of the new and changed
/// sections came to. An owned part is updated by the three ways of OWN-009: it stays when the source says nothing new, it is replaced when it is
/// untouched, and when the person edited it the new version is written and their version goes into a block below it. The check line is last.
pub fn merge(layout: &NoteLayout, proposal: &LayoutProposal, existing: Option<&Existing>, resolved: &Resolved, opts: &Options) -> Merged {
    let replace = opts.replace.is_some();
    let stored = owned::stored(layout, existing, opts.trust);
    // the sections: the note's own, a section of the proposal that changed replaces its section, a new one is appended
    let mut sections: Vec<String> = existing.map(|e| e.sections.iter().map(|s| s.text.clone()).collect()).unwrap_or_default();
    let mut section_blocks: Vec<Vec<String>> = existing.map(|e| e.sections.iter().map(|s| s.blocks.clone()).collect()).unwrap_or_default();
    let mut decisions: Vec<(String, Decision)> = vec![];
    let mut written: Vec<String> = vec![];
    let mut made = 0u32;
    for s in &proposal.sections {
        let at = existing.and_then(|e| e.sections.iter().position(|x| x.id.as_deref() == Some(s.id.as_str())));
        let verdict = if replace { owned::replace_verdict(layout, proposal, existing, s) } else { owned::section_verdict(layout, proposal, existing, &stored, s) };
        match (at, existing, verdict) {
            (Some(_), _, Some(Decision::Keep)) => {}
            (Some(_), _, Some(d @ Decision::Adopt { .. })) => {
                // a section that had no value takes the value of its text, its heading too; one that had a value only forgets the source value (OWN-009): its heading is
                // not looked at again, so a heading the person changed stays theirs
                if owned::entry(&stored, &owned::section_part(&s.id)).is_none() {
                    written.push(s.id.clone());
                }
                decisions.push((owned::section_part(&s.id), d));
            }
            (Some(i), Some(e), Some(d)) => {
                sections[i] = render_section(layout, e.sections[i].n, s, proposal, resolved);
                if let Decision::Replace { block: Some(b), .. } = &d {
                    section_blocks[i].push(escape_markers(b.trim_matches('\n')));
                    made += 1;
                }
                written.push(s.id.clone());
                decisions.push((owned::section_part(&s.id), d));
            }
            _ => {
                let n = sections.len() + 1;
                sections.push(render_section(layout, n, s, proposal, resolved));
                section_blocks.push(vec![]);
            }
        }
    }
    let mut front = front(layout, proposal, existing, sections.len(), opts);
    // the fields: a value the source did not change is the person's, a changed one is the source's and the person's goes into a block below the front matter (OWN-010)
    let mut front_blocks: Vec<String> = vec![];
    if !replace {
        let named: Vec<&str> = proposal.keys.iter().chain(&proposal.late_keys).map(|k| k.key.as_str()).collect();
        let verdicts = owned::field_verdicts(layout, &front, existing, &stored, &named);
        let keep: Vec<(String, Vec<String>)> =
            verdicts.iter().filter(|(k, d, _)| owned::field_stays(&stored, k, d)).filter_map(|(k, _, _)| existing.and_then(|e| e.front.iter().find(|x| &x.key == k)).map(|x| (k.clone(), x.lines.clone()))).collect();
        front = owned::keep_lines(&front, &keep);
        for (key, d, block) in verdicts {
            front_blocks.extend(block);
            made += u32::from(matches!(&d, Decision::Replace { block: Some(_), .. }));
            decisions.push((owned::field_part(&key), d));
        }
    }
    let persons: String = existing.map(|e| e.front.iter().filter(|en| !layout.owns(&en.key)).flat_map(|en| en.lines.iter().map(|l| format!("{l}\n"))).collect()).unwrap_or_default();

    // the body: the blocks of the fields, the head, the title and its blocks, the lines under it, the sections with their blocks, the person's heading and the person's text below
    let mut body = String::new();
    front_blocks.iter().for_each(|b| body.push_str(&format!("{}\n", wrap(b))));
    match existing {
        Some(e) if !e.head.is_empty() => body.extend(e.head.iter().map(|l| format!("{l}\n"))),
        _ => body.push('\n'),
    }
    let title = super::safe::title(&proposal.title);
    let mut title_blocks: Vec<String> = existing.map(|e| e.title_blocks.clone()).unwrap_or_default();
    let verdict = if replace || title.is_empty() { None } else { owned::title_verdict(layout, &title, existing, &stored) };
    let keep_title = existing.filter(|e| (title.is_empty() && !e.title.is_empty()) || matches!(verdict, Some(Decision::Keep | Decision::Adopt { .. })));
    match keep_title {
        Some(e) => {
            body.push_str(&format!("{}\n", e.title));
            if let Some(d @ Decision::Adopt { .. }) = verdict {
                decisions.push((TITLE.to_string(), d));
            }
        }
        None => {
            body.push_str(&format!("# {title}\n"));
            if let Some(d) = verdict {
                if let Decision::Replace { block: Some(b), .. } = &d {
                    title_blocks.push(escape_markers(b.trim_matches('\n')));
                    made += 1;
                }
                decisions.push((TITLE.to_string(), d));
            }
        }
    }
    title_blocks.iter().for_each(|b| body.push_str(&format!("\n{}\n", wrap(b))));
    match existing.map(|e| e.intro.join("\n")).filter(|i| !i.trim().is_empty()) {
        Some(i) => body.push_str(&format!("{}\n\n", i.trim_end())),
        None => body.push('\n'),
    }
    for (s, blocks) in sections.iter().zip(&section_blocks) {
        body.push_str(s);
        blocks.iter().for_each(|b| body.push_str(&format!("\n\n{}", wrap(b))));
        body.push_str("\n\n");
    }
    match existing {
        Some(e) if !e.tail.is_empty() => body.push_str(&e.tail.join("\n")),
        _ => body.push_str(&format!("{}\n", layout.person_heading.trim_end())),
    }

    let ends = |t: String| crate::own::canon::with_ends(&t, existing.is_some_and(|e| e.crlf));
    if replace {
        return Merged { text: ends(format!("---\n{front}{persons}---\n{body}")), copy: false, blocks: 0 };
    }
    let done = Done { front: &front, persons: &persons, body: &body, stored: &stored, decisions: &decisions, written: &written, made };
    finish(layout, existing, &done, &ends)
}

/// What [`merge`] has made of a note when only its check line and its legacy fingerprint are left to do.
struct Done<'a> {
    front: &'a str,
    persons: &'a str,
    body: &'a str,
    stored: &'a [LineEntry],
    decisions: &'a [(String, Decision)],
    written: &'a [String],
    made: u32,
}

/// The entries of the check line in one order for every device: the line of a note whose entries are the same as before keeps its order (the order alone is no change and
/// no reason to write a note), any other line is sorted by id. Two devices that write the same note, one part at a time or whole, get the same line.
fn in_line_order(mut entries: Vec<LineEntry>, existing: Option<&Existing>) -> Vec<LineEntry> {
    if let Some(State::Entries(old)) = existing.map(|e| &e.state) {
        // (the source value is no change of the order: a line whose ids and values are as before keeps its order and takes the entries as they are now)
        if old.len() == entries.len() && old.iter().all(|o| entries.iter().any(|e| e.id == o.id && e.value == o.value)) {
            return old.iter().filter_map(|o| entries.iter().find(|e| e.id == o.id).cloned()).collect();
        }
    }
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    entries
}

/// The finished note with its check line last and its legacy fingerprint (OWN-003, OWN-009, OWN-015, OWN-017).
fn finish(layout: &NoteLayout, existing: Option<&Existing>, done: &Done, ends: &dyn Fn(String) -> String) -> Merged {
    let Done { front, persons, body, stored, decisions, written, made } = *done;
    // the owned text of the finished note, without the blocks, for the legacy fingerprint (OWN-015)
    let draft = |hash: &str| match layout.hash() {
        Some(k) => format!("---\n{front}{k}: {hash}\n{persons}---\n{body}"),
        None => format!("---\n{front}{persons}---\n{body}"),
    };
    let parsed = Existing::parse(layout, &draft("x"));
    // the check line: what is known of each part now (OWN-009, OWN-017)
    let before: Vec<String> = existing.map(|e| owned::parts_of(layout, e).into_iter().map(|p| p.0).collect()).unwrap_or_default();
    let known_stored = |id: &str| owned::entry(stored, id).cloned();
    let section_of = |id: &str| written.iter().any(|w| owned::heading_part(w) == id);
    let parts: Vec<Settle> = parsed
        .as_ref()
        .map(|e| owned::parts_of(layout, e))
        .unwrap_or_default()
        .into_iter()
        .map(|(id, text)| {
            let known = match decisions.iter().find(|d| d.0 == id) {
                Some((_, d)) => d.entry(&id, known_stored(&id).as_ref()),
                None if section_of(&id) || !before.contains(&id) => Some(LineEntry::new(id.clone(), value(&text))),
                None => known_stored(&id),
            };
            Settle { id, known, of_text: value(&text) }
        })
        .collect();
    let copy = needs_copy(&decisions.iter().map(|d| d.1.clone()).collect::<Vec<_>>());
    let entries = in_line_order(settle(&parts, copy), existing);
    // the legacy fingerprint is the proof that nobody edited the note (OWN-017): it is true only when every part has a value and holds what it was written with. A part that the
    // person edited and the update left as it is (OWN-009 a), or that is of unknown state, makes it another one, so that neither an older Shale nor this one takes the note for unedited
    let consistent = parts.iter().all(|p| entries.iter().any(|e| e.id == p.id && e.value == p.of_text));
    let hash = parsed.as_ref().filter(|_| layout.hash().is_some()).map(|e| fingerprint(&owned_text(layout, e))).map(|h| if consistent { h } else { fingerprint(&format!("{h}\nedited")) }).unwrap_or_default();
    let text = draft(&hash);
    Merged { text: ends(if entries.is_empty() { text } else { attach(&text, &entries) }), copy, blocks: made }
}
