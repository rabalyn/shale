//! The person's own text in a layout note (OWN-001 to OWN-019, ADR-0080, #1396): which parts a layout note has, what the check line of the note says about them,
//! and what an update does with each part it names. The functions of `crate::own` decide; this file reads the note and the proposal for them.
//!
//! The parts (OWN-002): `f:<key>` for an owned front-matter key that an update replaces, `t` for the title line, `s:<id>` for a section and `h:<id>` for the
//! heading of that section (the heading is generated, but a change of it by the person counts, OWN-004: it is compared with the value Shale wrote for it).

use super::hash::{fingerprint, owned_text};
use super::parse::{is_part_start, Existing};
use super::section::{core, render as render_section, Resolved};
use super::LayoutExt;
use crate::markdown;
use crate::own::blocks::Rules;
use crate::own::canon::{id_of, value};
use crate::own::line::{Entry, State};
use crate::own::parts::{decide, entries_of, Current, Decision};
use shale_source_protocol::{LayoutProposal, LayoutSection, NoteLayout};

/// The id of the title part.
pub const TITLE: &str = "t";

pub fn section_part(id: &str) -> String {
    id_of(&format!("s:{id}"))
}

pub fn heading_part(id: &str) -> String {
    id_of(&format!("h:{id}"))
}

pub fn field_part(key: &str) -> String {
    id_of(&format!("f:{key}"))
}

/// The heading of a section after its number: `## 3. Max, 2026` is `Max, 2026`.
pub fn heading_text(section: &str) -> String {
    section.lines().next().and_then(|l| l.strip_prefix("## ")).and_then(|l| l.split_once(". ")).map(|(_, t)| t.to_string()).unwrap_or_default()
}

/// Whether an owned front-matter key is a part (OWN-002): an update replaces it, it is no merged list and no counter of the host's.
pub fn is_field(layout: &NoteLayout, key: &str) -> bool {
    layout.owns(key) && !layout.is_hash(key) && !layout.is_union(key) && !layout.is_leading_union(key) && layout.count_key.as_deref() != Some(key) && layout.frozen_key.as_deref() != Some(key)
}

/// The text of a front-matter entry that is hashed (OWN-004): its lines, and for a prefix list only the owned entries.
pub fn field_text(layout: &NoteLayout, key: &str, lines: &[String]) -> String {
    match layout.prefix_of(key) {
        Some(prefix) => {
            let doc = format!("---\n{}\n---\n", lines.join("\n"));
            let owned: Vec<String> = markdown::front_matter_values(&doc).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v).unwrap_or_default().into_iter().filter(|t| t.starts_with(prefix)).collect();
            format!("{key}: {}", owned.join(","))
        }
        None => lines.join("\n"),
    }
}

/// The parts of a note as it is now, in the order of the note: id and hashed text.
pub fn parts_of(layout: &NoteLayout, e: &Existing) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = e.front.iter().filter(|en| is_field(layout, &en.key)).map(|en| (field_part(&en.key), field_text(layout, &en.key, &en.lines))).collect();
    if !e.title.is_empty() {
        out.push((TITLE.to_string(), e.title.clone()));
    }
    for s in &e.sections {
        if let Some(id) = &s.id {
            out.push((section_part(id), core(layout, &s.text)));
            out.push((heading_part(id), heading_text(&s.text)));
        }
    }
    out
}

/// Whether the legacy hash of the note matches its owned text: it proves that nobody edited the note since Shale wrote it (OWN-017 a).
pub fn is_proven(layout: &NoteLayout, e: &Existing) -> bool {
    layout.hash().is_some() && e.hash.as_deref() == Some(fingerprint(&owned_text(layout, e)).as_str())
}

/// What the note knows about its parts (OWN-017): the entries of its line; or, when the legacy hash of the note matches its owned text (or the host just stamped
/// it, `trust`), every part as it is, because the hash proves that nobody edited it since Shale wrote it. An entry of the line that has the same id **and the same value**
/// as the part as it is gives its source value (OWN-013, #1408): the proof says nothing against it.
pub fn stored(layout: &NoteLayout, e: Option<&Existing>, trust: bool) -> Vec<Entry> {
    let Some(e) = e else { return vec![] };
    let line: &[Entry] = match &e.state {
        State::Entries(v) => v.as_slice(),
        _ => &[],
    };
    if trust || is_proven(layout, e) {
        return entries_of(&parts_of(layout, e))
            .into_iter()
            .map(|mut en| {
                en.source = line.iter().find(|l| l.id == en.id && l.value == en.value).and_then(|l| l.source.clone());
                en
            })
            .collect();
    }
    line.to_vec()
}

/// The entry of a part among the entries `stored` made.
pub fn entry<'a>(stored: &'a [Entry], id: &str) -> Option<&'a Entry> {
    stored.iter().find(|e| e.id == id)
}

/// The rules of the person's version in a layout note (OWN-009): a line that would start a section or end the owned part, or open an owned block, gets a backslash.
pub fn with_rules<R>(layout: &NoteLayout, f: impl FnOnce(&Rules) -> R) -> R {
    let fence = layout.has_sections().then(|| layout.fence());
    let structure = |l: &str| is_part_start(layout, l) || fence.as_ref().is_some_and(|f| l.starts_with(f.as_str()));
    let cut = |l: &str| l.to_string();
    f(&Rules { is_structure: &structure, cut_id: &cut })
}

/// What an update does with the section `s` of the proposal; None when the note has no such section (it is new).
pub fn section_verdict(layout: &NoteLayout, proposal: &LayoutProposal, e: Option<&Existing>, stored: &[Entry], s: &LayoutSection) -> Option<Decision> {
    let x = e?.sections.iter().find(|x| x.id.as_deref() == Some(s.id.as_str()))?;
    let new = core(layout, &render_section(layout, x.n, s, proposal, &Resolved::default()));
    let hashed = core(layout, &x.text);
    let odd = entry(stored, &heading_part(&s.id)).is_some_and(|h| h.value != value(&heading_text(&x.text)));
    let (heading, shown) = x.text.split_once('\n').map_or((x.text.as_str(), ""), |(h, r)| (h, r));
    let cur = Current { body: &hashed, shown: Some(shown), heading: Some(heading), odd_heading: odd };
    let decide_on = |new: &str| with_rules(layout, |rules| decide(entry(stored, &section_part(&s.id)), &cur, new, &x.blocks, rules));
    let decision = decide_on(&new);
    if s.callout.is_none() || matches!(decision, Decision::Keep | Decision::Adopt { .. }) {
        return Some(decision);
    }
    // a section that an earlier Shale wrote has no callout: when the source gives what the note was made from, it stays as it is (EXT-097); the new form is
    // for what is written from now on
    Some(match (decide_on(&core(layout, &render_section(layout, x.n, &without_callout(s), proposal, &Resolved::default()))), decision) {
        (plain @ (Decision::Keep | Decision::Adopt { .. }), _) => plain,
        (Decision::Replace { block: None, .. }, Decision::Replace { value, .. }) => Decision::Replace { value, block: None },
        (_, decision) => decision,
    })
}

/// The section as an earlier Shale wrote it: the body without a callout.
fn without_callout(s: &LayoutSection) -> LayoutSection {
    LayoutSection { callout: None, ..s.clone() }
}

/// The same for an anonymising run (`vault/retire`, replace mode): what is the same stays, what differs is replaced, and no version of the person's is kept, because the
/// run exists to take personal data out.
pub fn replace_verdict(layout: &NoteLayout, proposal: &LayoutProposal, e: Option<&Existing>, s: &LayoutSection) -> Option<Decision> {
    let x = e?.sections.iter().find(|x| x.id.as_deref() == Some(s.id.as_str()))?;
    let new = core(layout, &render_section(layout, x.n, s, proposal, &Resolved::default()));
    let held = core(layout, &x.text);
    let plain = || core(layout, &render_section(layout, x.n, &without_callout(s), proposal, &Resolved::default()));
    Some(if held == new || (s.callout.is_some() && held == plain()) { Decision::Keep } else { Decision::Replace { value: value(&new), block: None } })
}

/// What an update does with the title line.
pub fn title_verdict(layout: &NoteLayout, title: &str, e: Option<&Existing>, stored: &[Entry]) -> Option<Decision> {
    let e = e.filter(|e| !e.title.is_empty())?;
    let new = format!("# {title}");
    let cur = Current { body: &e.title, shown: Some(""), heading: Some(&e.title), odd_heading: false };
    Some(with_rules(layout, |rules| decide(entry(stored, TITLE), &cur, &new, &e.title_blocks, rules)))
}

/// The entries of a generated front matter: the key and its lines (a line that does not start with a blank, a dash or a hash and holds a colon starts one).
pub fn front_entries(front: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = vec![];
    for l in front.lines() {
        let top = !l.starts_with([' ', '\t', '-', '#']) && l.contains(':');
        match (top, out.last_mut()) {
            (true, _) => out.push((l.split(':').next().unwrap_or("").trim().to_string(), vec![l.to_string()])),
            (false, Some(e)) => e.1.push(l.to_string()),
            (false, None) => {}
        }
    }
    out
}

/// The text of a block of the person's that holds a front-matter field: a fence of `yaml` with the lines of the key, and the key it is of.
pub fn field_block(inner: &str) -> Option<(String, String)> {
    let body = inner.strip_prefix("```yaml\n")?.strip_suffix("\n```")?;
    let key = body.lines().next()?.split(':').next()?.trim().to_string();
    (!key.is_empty()).then(|| (key, body.to_string()))
}

/// What an update does with each owned front-matter key that the proposal names, that `front` (the generated text) holds and the note has: the decision, and the block to write when the person's value
/// is kept (the fenced text).
pub fn field_verdicts(layout: &NoteLayout, front: &str, e: Option<&Existing>, stored: &[Entry], named: &[&str]) -> Vec<(String, Decision, Option<String>)> {
    let Some(e) = e else { return vec![] };
    let mut out = vec![];
    for (key, lines) in front_entries(front) {
        // a key that the proposal does not name is not looked at: the person's edit of it stays unknown, never taken for Shale's text
        let Some(en) = e.front.iter().find(|x| x.key == key).filter(|_| is_field(layout, &key) && named.contains(&key.as_str())) else { continue };
        let (new, cur_text) = (field_text(layout, &key, &lines), field_text(layout, &key, &en.lines));
        let shown = en.lines.join("\n");
        let there: Vec<String> = e.head_blocks.iter().filter_map(|b| field_block(b)).filter(|(k, _)| *k == key).map(|(_, v)| v).collect();
        let cur = Current { body: &cur_text, shown: Some(&shown), heading: None, odd_heading: false };
        let d = with_rules(layout, |rules| decide(entry(stored, &field_part(&key)), &cur, &new, &there, rules));
        let block = match &d {
            Decision::Replace { block: Some(b), .. } => Some(format!("```yaml\n{b}\n```")),
            _ => None,
        };
        out.push((key, d, block));
    }
    // a key the proposal names with nothing to say is left out of the note (ZAM-050): that is an update of the field too, to nothing; what the person made of it is
    // theirs and goes into a block, and a value that Shale wrote is dropped as before
    for key in named {
        let (key, lines) = (key.to_string(), Vec::<String>::new());
        if out.iter().any(|o| o.0 == key) || front_entries(front).iter().any(|f| f.0 == key) || !is_field(layout, &key) {
            continue;
        }
        let Some(en) = e.front.iter().find(|x| x.key == key) else { continue };
        let (new, cur_text) = (field_text(layout, &key, &lines), field_text(layout, &key, &en.lines));
        let shown = en.lines.join("\n");
        let there: Vec<String> = e.head_blocks.iter().filter_map(|b| field_block(b)).filter(|(k, _)| *k == key).map(|(_, v)| v).collect();
        let cur = Current { body: &cur_text, shown: Some(&shown), heading: None, odd_heading: false };
        let d = with_rules(layout, |rules| decide(entry(stored, &field_part(&key)), &cur, &new, &there, rules));
        let block = match &d {
            Decision::Replace { block: Some(b), .. } => Some(format!("```yaml\n{b}\n```")),
            _ => None,
        };
        out.push((key, d, block));
    }
    out
}

/// Whether a field stays as the note has it after this decision (OWN-009): when the source says nothing new, and also when it only forgets a source value (an `Adopt` of a field
/// that has a value), because its text may be the person's; only an `Adopt` of a field with no value is known to hold what the source gives.
pub fn field_stays(stored: &[Entry], key: &str, d: &Decision) -> bool {
    matches!(d, Decision::Keep) || (matches!(d, Decision::Adopt { .. }) && entry(stored, &field_part(key)).is_some())
}

/// `front` with the lines of these keys as the note has them.
pub fn keep_lines(front: &str, keep: &[(String, Vec<String>)]) -> String {
    let mut out = String::new();
    let present = front_entries(front);
    for (key, lines) in &present {
        let lines = keep.iter().find(|k| &k.0 == key).map_or(lines, |k| &k.1);
        lines.iter().for_each(|l| out.push_str(&format!("{l}\n")));
    }
    // a key that the update left out and that stays (the source says nothing new about it): its lines come back at the end of the owned keys
    for (_, lines) in keep.iter().filter(|k| !present.iter().any(|p| p.0 == k.0)) {
        lines.iter().for_each(|l| out.push_str(&format!("{l}\n")));
    }
    out
}
