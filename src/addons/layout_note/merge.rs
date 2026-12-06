//! Render a new layout note and merge an update into the person's note (EXT-097, ZAM-037 to ZAM-039, ZAM-050, ZAM-057):
//! the `render` of today's `zammad/note.rs`, driven by the manifest's layout and the add-on's owned parts. Pure text in,
//! text out, no files: the same proposal gives the same bytes (no time of the run in a note), the person's own text is
//! kept byte for byte, and an edit of an owned part is told apart by the hash.
//!
//! A note is: the front matter, the `# title` line, the owned sections, the person's heading and what follows it.
//! Two steps: [`plan`] says which sections are new or changed (only their files are fetched, EXT-101), [`merge`]
//! writes the finished text with the files' links in it.

use super::hash::{edited, fingerprint, owned_text};
use super::parse::{Entry, Existing};
use super::scalar::{flow_list, render as render_value};
use super::section::{core, render as render_section, Resolved};
use super::LayoutExt;
use shale_source_protocol::{KeyValue, LayoutKey, LayoutProposal, NoteLayout};

/// What a proposal changes in a note, before any file is fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The note has the frozen key: it is left as it is (ZAM-048).
    pub frozen: bool,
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
}

/// A finished note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// The person changed an owned part of the note this was made from (EXT-098).
    pub edited: bool,
}

/// Whether the note carries the frozen key (EXT-095).
pub fn is_frozen(layout: &NoteLayout, existing: &Existing) -> bool {
    layout.frozen_key.as_ref().is_some_and(|k| existing.has(k))
}

/// Which sections of the proposal are new or changed: the note holds a section with the same id and the same block and
/// body (the heading and the links of the files do not count) as it is (ZAM-037).
pub fn plan(layout: &NoteLayout, proposal: &LayoutProposal, existing: Option<&Existing>, opts: &Options) -> Plan {
    let frozen = opts.replace.is_none() && existing.is_some_and(|e| is_frozen(layout, e));
    let fetch = proposal.sections.iter().filter(|s| !holds_current(layout, proposal, existing, s)).map(|s| s.id.clone()).collect();
    Plan { frozen, fetch }
}

fn holds_current(layout: &NoteLayout, proposal: &LayoutProposal, existing: Option<&Existing>, s: &shale_source_protocol::LayoutSection) -> bool {
    existing.and_then(|e| e.sections.iter().find(|x| x.id.as_deref() == Some(s.id.as_str()))).is_some_and(|x| core(layout, &x.text) == core(layout, &render_section(layout, x.n, s, proposal, &Resolved::default())))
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
/// sections came to.
pub fn merge(layout: &NoteLayout, proposal: &LayoutProposal, existing: Option<&Existing>, resolved: &Resolved, opts: &Options) -> Merged {
    // the sections: the note's own, a section of the proposal that changed replaces its section, a new one is appended
    let mut sections: Vec<String> = existing.map(|e| e.sections.iter().map(|s| s.text.clone()).collect()).unwrap_or_default();
    for s in &proposal.sections {
        let at = existing.and_then(|e| e.sections.iter().position(|x| x.id.as_deref() == Some(s.id.as_str())));
        match (at, existing) {
            (Some(_), _) if holds_current(layout, proposal, existing, s) => {}
            (Some(i), Some(e)) => sections[i] = render_section(layout, e.sections[i].n, s, proposal, resolved),
            _ => {
                let n = sections.len() + 1;
                sections.push(render_section(layout, n, s, proposal, resolved));
            }
        }
    }
    let front = front(layout, proposal, existing, sections.len(), opts);
    let persons: String = existing.map(|e| e.front.iter().filter(|en| !layout.owns(&en.key)).flat_map(|en| en.lines.iter().map(|l| format!("{l}\n"))).collect()).unwrap_or_default();

    // the body: the title, the lines under it, the sections, the person's heading and the person's text below
    let mut body = String::new();
    match existing {
        Some(e) if !e.head.is_empty() => body.extend(e.head.iter().map(|l| format!("{l}\n"))),
        _ => body.push('\n'),
    }
    let title = super::safe::title(&proposal.title);
    match existing.filter(|e| title.is_empty() && !e.title.is_empty()) {
        Some(e) => body.push_str(&format!("{}\n", e.title)),
        None => body.push_str(&format!("# {title}\n")),
    }
    match existing.map(|e| e.intro.join("\n")).filter(|i| !i.trim().is_empty()) {
        Some(i) => body.push_str(&format!("{}\n\n", i.trim_end())),
        None => body.push('\n'),
    }
    for s in &sections {
        body.push_str(&format!("{s}\n\n"));
    }
    match existing {
        Some(e) if !e.tail.is_empty() => body.push_str(&e.tail.join("\n")),
        _ => body.push_str(&format!("{}\n", layout.person_heading.trim_end())),
    }

    let was_edited = existing.is_some_and(|e| edited(layout, e));
    if opts.replace.is_some() {
        return Merged { text: format!("---\n{front}{persons}---\n{body}"), edited: was_edited };
    }
    // the fingerprint of what the add-on owns of the finished note; a family with no hash key has none (EXT-111)
    let Some(hash_key) = layout.hash() else { return Merged { text: format!("---\n{front}{persons}---\n{body}"), edited: false } };
    let draft = format!("---\n{front}{hash_key}: x\n{persons}---\n{body}");
    let hash = Existing::parse(layout, &draft).map(|e| fingerprint(&owned_text(layout, &e))).unwrap_or_default();
    Merged { text: format!("---\n{front}{hash_key}: {hash}\n{persons}---\n{body}"), edited: was_edited }
}
