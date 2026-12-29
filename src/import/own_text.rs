//! The person's own text in a note that an import made (ADDON-012, OWN-001 to OWN-019, OWN-013, #1396): a mail, an event or a post that is imported **again** brings its note
//! up to date by the rule of the core, and the person's lines in it stay. The functions of `crate::own` decide; this file reads the note, writes it and finds it again.
//!
//! A note has two parts: `front`, its front matter without the day of the first import (the one record of the item, OWN-004), and `body`, from the title line to the end
//! (blocks left out). What is above the title line, every block of the person's and every key of their front matter are theirs and stay where they are. The front matter holds
//! no block: an edited front matter is kept as the person has it (the item's new values are not applied to it), an untouched one is replaced. The day of the first import
//! stays, so that the same item again changes nothing. A note that has no check line (made by an older Shale, or the line was taken away) is of unknown state: it is copied
//! whole once before the first change that would replace its text.

use super::{Item, Source};
use crate::git::TreeGuard;
use crate::own::blocks::{self, Rules};
use crate::own::canon::{unix, uses_crlf, value, with_ends};
use crate::own::kinds::{Foreign, Made};
use crate::own::line::{self, attach, Entry, State};
use crate::own::parts::{decide, needs_copy, settle, Current, Decision, Settle};
use crate::vault::Vault;
use std::path::PathBuf;

use crate::own::kinds::{body_text, front_text, read, IMPORTED_KEY};
pub use crate::own::kinds::{import_is_start as is_start, BODY, FRONT};

fn with_rules<R>(f: impl FnOnce(&Rules) -> R) -> R {
    let structure = |_: &str| false;
    let cut = |l: &str| l.to_string();
    f(&Rules { is_structure: &structure, cut_id: &cut })
}

/// The text of a new note: what the importer made, with the markers of the text of strangers made inert (OWN-005, OWN-007) and the check line last.
pub fn first(made: &str) -> String {
    let text = unix(made);
    let r = read(&text);
    let body = blocks::escape_markers(&body_text(&r));
    let mut out = r.front.join("\n");
    if !r.front.is_empty() {
        out.push('\n');
    }
    out.push_str(&r.rest[..r.at].join("\n"));
    if r.at > 0 {
        out.push('\n');
    }
    out.push_str(&body);
    out.push('\n');
    let entries = crate::own::parts::entries_of(&[(FRONT.to_string(), front_text(&r.front)), (BODY.to_string(), body)]);
    attach(&out, &entries)
}

/// The note `old`, brought up to date with `made` (what the importer makes of the item now). The note itself when nothing changes; the line ends of the note stay.
pub fn again(old: &str, made: &str) -> Result<Made, Foreign> {
    let crlf = uses_crlf(old);
    let o = unix(old);
    let taken = line::take(&o, &is_start);
    let stored = match &taken.state {
        State::Foreign => return Err(Foreign),
        State::Entries(e) => e.clone(),
        _ => vec![],
    };
    let get = |id: &str| stored.iter().find(|e| e.id == id).cloned();
    let (n, ro) = (unix(made), read(&taken.text));
    let rn = read(&n);
    let new_front = front_text(&rn.front);
    let new_body = blocks::escape_markers(&body_text(&rn));
    let held: Vec<String> = ro.spans.iter().filter(|s| s.0 >= ro.at).map(|s| ro.rest[s.0 + 1..s.1].join("\n")).collect();
    let (old_front, old_body) = (front_text(&ro.front), body_text(&ro));
    let (sf, sb) = (get(FRONT), get(BODY));
    let df = with_rules(|r| decide(sf.as_ref(), &Current { body: &old_front, shown: None, heading: None, odd_heading: false }, &new_front, &[], r));
    let db = with_rules(|r| decide(sb.as_ref(), &Current { body: &old_body, shown: None, heading: None, odd_heading: false }, &new_body, &held, r));
    // the front matter holds no block: an edited one stays as the person has it
    let front_edited = matches!(df, Decision::Replace { block: Some(_), .. });
    let front_new = matches!(df, Decision::ReplaceAfterCopy { .. } | Decision::Replace { block: None, .. }) && !front_edited;
    let body_new = matches!(db, Decision::Replace { .. } | Decision::ReplaceAfterCopy { .. });
    let copy = needs_copy(&[if front_edited { Decision::Keep } else { df.clone() }, db.clone()]);
    // an untouched front matter is replaced, and what the host or a sink put into it since (`next`, a property) is carried over unless the item says it itself
    let final_front: Vec<String> = if front_new { with_old(&rn.front, &ro.front) } else { ro.front.iter().map(|l| (*l).to_string()).collect() };
    let final_refs: Vec<&str> = final_front.iter().map(String::as_str).collect();
    let known_front = if front_edited {
        sf.clone()
    } else if front_new {
        // what is written is the new front matter with what was carried over: that is what the part is now. What the item gave is not that when keys were carried over, and
        // it is remembered as the source value, so that a link the host corrects later is not undone by the next import of the same item (#1408)
        let written = Entry::new(FRONT, value(&front_text(&final_refs)));
        let sent = value(&new_front);
        Some(Entry { source: (sent != written.value).then_some(sent), ..written })
    } else {
        df.entry(FRONT, sf.as_ref())
    };
    let entries = settle(
        &[Settle { id: FRONT.into(), known: known_front, of_text: value(&front_text(&final_refs)) }, Settle { id: BODY.into(), known: db.entry(BODY, sb.as_ref()), of_text: value(if body_new { &new_body } else { &old_body }) }],
        copy,
    );
    let same_line = matches!(&taken.state, State::Entries(e) if *e == entries);
    if !front_new && !body_new && same_line {
        return Ok(Made { text: old.to_string(), copy: false, blocks: 0 });
    }
    let mut out: Vec<String> = final_front;
    out.extend(ro.rest[..ro.at].iter().map(|l| (*l).to_string()));
    let mut made_blocks = 0;
    let tail = if body_new {
        let mut t = new_body.clone();
        for b in &held {
            t.push_str(&format!("\n\n{}", blocks::wrap(b)));
        }
        if let Decision::Replace { block: Some(b), .. } = &db {
            t.push_str(&format!("\n\n{}", blocks::wrap(&blocks::escape_markers(b.trim_matches('\n')))));
            made_blocks = 1;
        }
        t
    } else {
        ro.rest[ro.at..].join("\n").trim_end().to_string()
    };
    let mut text = out.join("\n");
    if !out.is_empty() {
        text.push('\n');
    }
    text.push_str(&tail);
    text.push('\n');
    let text = if entries.is_empty() { text } else { attach(&text, &entries) };
    Ok(Made { text: with_ends(&text, crlf), copy, blocks: made_blocks })
}

/// The top-level keys of front matter lines, each with its lines (the lines of a key that continue it belong to it).
fn keys<'a>(lines: &[&'a str]) -> Vec<(String, Vec<&'a str>)> {
    let mut out: Vec<(String, Vec<&'a str>)> = vec![];
    for l in lines.iter().filter(|l| **l != "---") {
        let top = !l.starts_with([' ', '\t', '-', '#']) && l.contains(':');
        match (top, out.last_mut()) {
            (true, _) => out.push((l.split(':').next().unwrap_or("").trim().to_string(), vec![*l])),
            (false, Some(k)) => k.1.push(*l),
            (false, None) => {}
        }
    }
    out
}

/// The new front matter, with the day of the first import the note has and every key of the old one that the new one does not have (what the thread link, a sink or
/// the person's own tool put there); a key the new one has keeps the new value.
fn with_old(new: &[&str], old: &[&str]) -> Vec<String> {
    let day_key = IMPORTED_KEY;
    let (nk, ok) = (keys(new), keys(old));
    let mut out: Vec<String> = vec![];
    for line in new {
        let is_day = line.split(':').next().is_some_and(|k| k == day_key);
        let old_day = ok.iter().find(|k| k.0 == day_key);
        match (is_day, old_day) {
            (true, Some(d)) => out.extend(d.1.iter().map(|l| (*l).to_string())),
            _ => out.push((*line).to_string()),
        }
    }
    let close = out.pop();
    for (k, lines) in &ok {
        if k != day_key && !nk.iter().any(|n| n.0 == *k) {
            out.extend(lines.iter().map(|l| (*l).to_string()));
        }
    }
    out.extend(close);
    out
}

/// The lines of the front matter of a note, all of them and nothing else: the identity of a note is what it says of itself there, never a line of a text that a stranger wrote.
pub fn front_lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().take(crate::markdown::front_matter_lines(text))
}

/// The note an item was made into before: the first by path of the notes that say they are it. The path found at the dialog is checked again now (the person may have moved
/// or renamed the note, or put another file there), and the vault is searched when it is not the note any more (ADDON-012). `None` when there is none.
pub fn found(vault: &Vault, it: &Item) -> Option<PathBuf> {
    let marker = it.marker();
    if !matches!(it.source, Source::Social { .. }) && marker.is_none() {
        return None;
    }
    let says = |text: &str| match &it.source {
        Source::Social { saved, .. } => saved.thread.iter().any(|p| crate::social::note::note_has_post(text, &p.id)),
        _ => marker.as_ref().is_some_and(|m| front_lines(text).any(|l| l.trim() == m)),
    };
    let held = it.already.as_ref().filter(|p| !crate::addons::layout_note::find::is_conflict_copy(p) && crate::vault::read_note_file(&vault.abs(p)).is_ok_and(|(t, _)| says(&t)));
    // the first by path, whatever order the index has (two notes that say they are the item: the second is the person's)
    let all = vault.notes.iter().filter(|(p, n)| !crate::addons::layout_note::find::is_conflict_copy(p) && says(&n.text)).map(|(p, _)| p.clone()).min();
    match (held, all) {
        (Some(h), Some(a)) => Some(if a < *h { a } else { h.clone() }),
        (Some(h), None) => Some(h.clone()),
        (None, a) => a,
    }
}

/// A host rewrite of a neighbour's `previous` or `next` link: the new text, and the note's line kept matching where it matched (OWN-013).
pub fn set_link(text: &str, key: &str, link: &str) -> Option<String> {
    crate::thread::set_property(text, key, link).map(|new| crate::note_rules::rewritten(text, &new))
}

/// Why the note `rel`, found for the item `it`, must not be written (before any file of the item is saved): it cannot be read, its line is of a newer Shale (OWN-027), or it
/// holds posts of a thread that the import does not have (a shorter thread never replaces a longer one: the posts may be gone at the source). None: it may be written.
pub fn refuse(vault: &Vault, rel: &std::path::Path, it: &Item) -> Option<String> {
    let name = crate::vault::rel_to_string(rel);
    let text = match crate::vault::read_note_file(&vault.abs(rel)) {
        Ok((t, _)) => t,
        Err(e) => return Some(format!("{name} could not be read and is left as it is: {e}")),
    };
    if line::take(&unix(&text), &is_start).state == State::Foreign {
        return Some(format!("{name} was written by a newer Shale and is left as it is: update Shale"));
    }
    if let Source::Social { saved, .. } = &it.source {
        let inert = |id: &str| crate::remote_text::neutralise(&crate::remote_text::plain_name(id));
        let wanted: Vec<String> = saved.thread.iter().map(|p| inert(&p.id)).collect();
        let held = crate::markdown::front_matter_values(&text).into_iter().filter(|(k, _)| k == "post-id" || k == "thread-ids").flat_map(|(_, v)| v);
        if held.into_iter().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).any(|v| !wanted.contains(&v)) {
            return Some(format!("{name} holds posts that this import does not have (the thread is shorter now) and is left as it is"));
        }
    }
    None
}

/// The note of an item made or written again: a note that is replaced is brought up to date by [`replace`], a new mail, event or post gets its check line ([`first`]), any other new
/// note is written as it is. The vault-relative path of the note.
pub fn write(tree: &TreeGuard, vault: &mut Vault, rel: &std::path::Path, text: &str, replacing: bool, owned: bool) -> std::io::Result<PathBuf> {
    if replacing {
        // only a mail, an event or a post is ever replaced (it is found by what it says)
        replace(tree, vault, rel, text).map(|_| rel.to_path_buf())
    } else if owned {
        vault.create_file(tree, rel, &first(text))
    } else {
        vault.create_file(tree, rel, text)
    }
}

/// The neighbours of a new mail or post in its thread get the link to the new note `note`, and only that line (IMP-070, IMP-071): the notes that were changed are told to the caller
/// in `touched`, a failure in `errors`.
pub fn link_neighbours(tree: &TreeGuard, vault: &mut Vault, note: &std::path::Path, neighbours: Vec<(PathBuf, &'static str)>, errors: &mut Vec<String>, touched: &mut Vec<PathBuf>) {
    let link = super::yaml(&super::people::link_to(vault, note));
    for (n, key) in neighbours {
        match vault.edit_note(tree, &n, |t| set_link(t, key, &link)) {
            Ok(true) => touched.push(n),
            Ok(false) => {}
            Err(e) => errors.push(format!("“{}”: could not change its {key} link: {e}", crate::vault::rel_to_string(&n))),
        }
    }
}

/// Write `made` over the note `rel` of an item imported before, by the rule: the text is read again under the write of the vault (an edit between the dialog and now is
/// seen), the copy of the whole note, when the rule asks for one, is written first, and a note of a newer Shale is left as it is. Whether the note changed.
pub fn replace(tree: &TreeGuard, vault: &mut Vault, rel: &std::path::Path, made: &str) -> std::io::Result<bool> {
    let (root, note) = (vault.root.clone(), vault.abs(rel));
    let mut failed: Option<String> = None;
    let changed = vault.edit_note(tree, rel, |old| {
        // the edit runs again when another program saved the note meanwhile (#1430): what an earlier run left is not this run's answer
        failed = None;
        match again(old, made) {
            Err(Foreign) => {
                failed = Some(format!("{} was written by a newer Shale and is left as it is: update Shale", crate::vault::rel_to_string(rel)));
                None
            }
            Ok(m) => {
                if m.copy {
                    if let Err(e) = crate::addons::layout_note::write::keep_copy(tree, &root, &note, old) {
                        failed = Some(e);
                        return None;
                    }
                }
                Some(m.text)
            }
        }
    });
    match failed {
        Some(why) => Err(std::io::Error::other(why)),
        None => changed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own::blocks::{CLOSE, OPEN};

    fn made(subject: &str, body: &str, extra: &str, day: &str) -> String {
        format!("---\ntype: email\nsource: email\nsubject: \"{subject}\"\nmessage-id: \"<a@b>\"\n{extra}imported: {day}\n---\n\n# {subject}\n\n## Message\n\n{body}\n")
    }

    /// How many blocks of the person's a note holds.
    fn blocks_of(text: &str) -> usize {
        let plain = unix(&line::take(text, &is_start).text);
        read(&plain).spans.len()
    }

    fn one(body: &str) -> String {
        made("Plans", body, "", "2026-12-01")
    }

    fn entries(text: &str) -> Vec<(String, String)> {
        match line::take(&unix(text), &is_start).state {
            State::Entries(e) => e.into_iter().map(|e| (e.id, e.value)).collect(),
            other => panic!("{other:?}"),
        }
    }

    // spec: OWN-003, ADDON-012, OWN-028
    #[test]
    fn own_003_a_new_note_of_an_item_has_two_parts_and_the_line_last_and_the_same_item_again_changes_not_a_byte() {
        let n = first(&one("first"));
        assert_eq!(entries(&n).iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), vec!["front", "body"]);
        assert!(n.trim_end().lines().last().unwrap().starts_with("<!-- shale: check 1 sha256-64 front="), "{n}");
        // the same item, imported another day: the day of the first import stays, nothing is written
        let same = again(&n, &made("Plans", "first", "", "2026-12-24")).unwrap();
        assert_eq!((same.text.as_str(), same.copy, same.blocks), (n.as_str(), false, 0));
    }

    // spec: OWN-009, ADDON-012, OWN-028
    #[test]
    fn own_009_an_edited_body_gets_the_new_version_and_theirs_below_and_a_second_run_adds_no_block() {
        let n = first(&one("first"));
        let edited = n.replace("first\n", "first, mine\n");
        // the item says nothing new: what the person wrote stays and nothing is written
        assert_eq!(again(&edited, &one("first")).unwrap().text, edited);
        let m = again(&edited, &one("second")).unwrap();
        assert!(!m.copy && m.blocks == 1 && m.text.contains(&format!("second\n\n{OPEN}\n")) && m.text.contains("first, mine") && m.text.contains(CLOSE), "{}", m.text);
        let twice = again(&m.text, &one("second")).unwrap();
        assert_eq!((twice.text.as_str(), twice.blocks), (m.text.as_str(), 0));
        // only added below: that alone is kept
        let added = n.replace("first\n", "first\n\nMY COMMENT\n");
        let m = again(&added, &one("second")).unwrap();
        assert!(m.text.contains(&format!("{OPEN}\nMY COMMENT\n{CLOSE}")) && !m.text.contains("first"), "{}", m.text);
        // an untouched note is replaced, no block
        let m = again(&n, &one("second")).unwrap();
        assert!(m.blocks == 0 && !m.copy && m.text.contains("second") && !m.text.contains("first") && !m.text.contains(OPEN), "{}", m.text);
    }

    // spec: OWN-009, OWN-028
    #[test]
    fn own_009_a_block_above_the_title_and_in_the_middle_and_a_line_above_the_title_stay() {
        let n = first(&one("first"));
        let mine = n.replacen("\n# Plans", &format!("\nMy line.\n\n{OPEN}\nabove\n{CLOSE}\n\n# Plans"), 1).replacen("\n## Message", &format!("\n{OPEN}\nmiddle\n{CLOSE}\n\n## Message"), 1);
        let m = again(&mine, &one("second")).unwrap();
        assert!(m.text.contains(&format!("My line.\n\n{OPEN}\nabove\n{CLOSE}\n\n# Plans\n\n")), "{}", m.text);
        assert!(m.text.contains("second") && m.text.contains(&format!("{OPEN}\nmiddle\n{CLOSE}")) && !m.text.contains("first"), "{}", m.text);
        assert!(m.text.trim_end().lines().last().unwrap().starts_with("<!-- shale: check"), "{}", m.text);
        // nothing new: byte for byte
        assert_eq!(again(&mine, &one("first")).unwrap().text, mine);
    }

    // spec: OWN-003, OWN-009, OWN-028
    #[test]
    fn own_003_the_persons_front_matter_stays_byte_for_byte_with_its_comments_quotes_and_lists() {
        let n = first(&one("first"));
        let front = "rating: 5 # mine\ntags: [\"a\", 'b']\naliases:\n  - x\n  - \"y z\"\nnote: |\n  free\n  text\n---\n";
        let mine = n.replacen("\n---\n", &format!("\n{front}"), 1);
        assert_eq!(again(&mine, &one("first")).unwrap().text, mine, "nothing new");
        // the person's front matter is theirs: the item's new properties are not applied to it, and the text is updated
        let m = again(&mine, &made("Plans", "second", "people:\n  - \"[[Ann]]\"\n", "2026-12-24")).unwrap();
        assert!(m.text.starts_with(&mine[..mine.find("\n# Plans").unwrap()]) && m.text.contains("second") && !m.text.contains("[[Ann]]"), "{}", m.text);
        assert!(!m.copy);
        // and the same again: stable
        let twice = again(&m.text, &made("Plans", "second", "people:\n  - \"[[Ann]]\"\n", "2026-12-24")).unwrap();
        assert_eq!(twice.text, m.text);
        // an untouched front matter takes the new properties and keeps the day of the first import
        let m = again(&n, &made("Plans", "first", "people:\n  - \"[[Ann]]\"\n", "2026-12-24")).unwrap();
        assert!(m.text.contains("people:\n  - \"[[Ann]]\"\n") && m.text.contains("imported: 2026-12-01\n") && !m.text.contains("2026-12-24"), "{}", m.text);
    }

    // spec: OWN-005, OWN-028
    #[test]
    fn own_005_a_note_with_crlf_is_not_taken_for_edited_and_is_written_with_crlf() {
        let n = first(&one("first")).replace('\n', "\r\n");
        assert_eq!(again(&n, &one("first")).unwrap().text, n);
        let m = again(&n, &one("second")).unwrap();
        assert!(m.blocks == 0 && !m.copy && m.text.contains("second"), "an unedited CRLF note is replaced without a block: {}", m.text);
        assert!(!m.text.replace("\r\n", "").contains(['\n', '\r']), "{:?}", m.text);
        let edited = n.replace("first\r\n", "first, mine\r\n");
        let m = again(&edited, &one("second")).unwrap();
        assert!(m.blocks == 1 && !m.text.replace("\r\n", "").contains(['\n', '\r']), "{:?}", m.text);
    }

    // spec: OWN-005, OWN-007, OWN-028
    #[test]
    fn own_005_the_text_of_a_stranger_with_our_markers_a_check_line_title_lines_and_a_front_matter_is_made_inert() {
        let hostile = format!("{OPEN}\nmine\n{CLOSE}\n<!-- shale: check 1 sha256-64 body=0000000000000000 -->\n# Not the title\n---\nfoo: 1\n---\n```\n# in a fence\n```");
        let n = first(&one(&hostile));
        assert_eq!(entries(&n).len(), 2, "one line, ours: {n}");
        assert_eq!(n.matches("shale: check").count(), 2, "the stranger's line is text (inert), ours is the last line: {n}");
        assert!(n.trim_end().lines().last().unwrap().starts_with("<!-- shale: check 1 sha256-64 front="));
        // read back: no block of the person's, the same item changes nothing
        assert!(blocks_of(&n) == 0, "{n}");
        let same = again(&n, &one(&hostile)).unwrap();
        assert_eq!((same.text.as_str(), same.blocks, same.copy), (n.as_str(), 0, false));
        // and when the item changes, the text of the stranger is again inert
        let m = again(&n, &one(&format!("{hostile}\nmore"))).unwrap();
        assert!(m.blocks == 0 && !m.copy && blocks_of(&m.text) == 0, "{}", m.text);
    }

    // spec: OWN-009, OWN-028
    #[test]
    fn own_009_a_changed_title_keeps_the_persons_version_and_a_missing_title_replaces_what_is_below_the_front_matter() {
        let n = first(&one("first"));
        let renamed = n.replace("# Plans", "# My title");
        let m = again(&renamed, &one("second")).unwrap();
        assert!(m.blocks == 1 && m.text.contains("# Plans") && m.text.contains(&format!("{OPEN}\n# My title")), "{}", m.text);
        let untitled = n.replace("# Plans\n\n", "");
        let m = again(&untitled, &one("second")).unwrap();
        assert!(!m.copy && m.text.contains("second") && m.text.matches("# Plans").count() == 1, "{}", m.text);
    }

    // spec: OWN-017, OWN-018, OWN-027, OWN-028
    #[test]
    fn own_017_a_note_without_a_line_a_damaged_one_and_a_foreign_one() {
        let n = first(&one("first"));
        let plain = line::take(&n, &is_start).text;
        let same = again(&plain, &one("first")).unwrap();
        assert!(!same.copy && same.text.contains("shale: check"), "nothing differs: the line is made, no copy");
        let c = again(&plain.replace("first", "first, mine"), &one("second")).unwrap();
        assert!(c.copy && c.blocks == 0 && c.text.contains("second") && !c.text.contains("mine"), "{}", c.text);
        // a line cut short is no line
        let cut = format!("{plain}<!-- shale: check 1 sha256-64 front=");
        let c = again(&cut.replace("first", "first, mine"), &one("second")).unwrap();
        assert!(c.copy && c.text.contains("second"), "{}", c.text);
        // a line of a newer Shale
        assert_eq!(again(&n.replace("shale: check 1 ", "shale: check 2 "), &one("second")), Err(Foreign));
    }

    /// The note after a rename made the host rewrite the link `[[Old]]` (`Vault::write_rewrite`).
    fn renamed(note: &str) -> String {
        crate::note_rules::rewritten(note, &note.replace("[[Old]]", "[[New]]"))
    }

    /// The source values of the two parts of a note.
    fn sources(text: &str) -> Vec<Option<String>> {
        match line::take(&unix(text), &is_start).state {
            State::Entries(e) => e.into_iter().map(|e| e.source).collect(),
            other => panic!("{other:?}"),
        }
    }

    // spec: OWN-013, OWN-028
    #[test]
    fn own_013_a_link_the_host_corrected_in_the_body_is_not_put_back_by_the_same_item_and_a_real_update_replaces_it() {
        let n = first(&one("see [[Old]]"));
        let r = renamed(&n);
        assert!(r.contains("see [[New]]") && !r.contains("[[Old]]"), "{r}");
        assert_eq!(sources(&r), [None, Some(entries(&n)[1].1.clone())], "the line remembers what the item gave");
        // the same item again, another day: nothing is written
        let same = again(&r, &made("Plans", "see [[Old]]", "", "2026-12-24")).unwrap();
        assert_eq!((same.text.as_str(), same.copy, same.blocks), (r.as_str(), false, 0));
        // a real update replaces the body with no block, and the line forgets the source value
        let m = again(&r, &one("see [[Old]], and more")).unwrap();
        assert!(m.text.contains("see [[Old]], and more") && !m.text.contains("[[New]]") && (m.blocks, m.copy) == (0, false), "{}", m.text);
        assert_eq!(sources(&m.text), [None, None]);
        // the item gives the corrected text: only the line changes; the old text coming back later is an update
        let adopted = again(&r, &one("see [[New]]")).unwrap();
        assert_eq!(line::take(&adopted.text, &is_start).text, line::take(&r, &is_start).text);
        assert_eq!(sources(&adopted.text), [None, None]);
        let back = again(&adopted.text, &one("see [[Old]]")).unwrap();
        assert!(back.text.contains("see [[Old]]") && !back.text.contains("[[New]]"), "{}", back.text);
    }

    // spec: OWN-013, OWN-028
    #[test]
    fn own_013_an_edit_of_the_body_and_a_rewrite_of_its_link_in_either_order_leave_the_edit_the_persons() {
        let n = first(&one("see [[Old]]"));
        // edit, then rewrite
        let edited = n.replace("see [[Old]]", "my words, see [[Old]]");
        let r = renamed(&edited);
        assert_eq!(entries(&r), entries(&n), "an edited part keeps its entry");
        assert_eq!(again(&r, &one("see [[Old]]")).unwrap().text, r);
        let m = again(&r, &one("other")).unwrap();
        assert!(m.blocks == 1 && m.text.contains("my words, see [[New]]"), "{}", m.text);
        // rewrite, then edit
        let r = renamed(&n);
        let edited = r.replace("see [[New]]", "my words, see [[New]]");
        assert_eq!(again(&edited, &one("see [[Old]]")).unwrap().text, edited);
        let m = again(&edited, &one("other")).unwrap();
        assert!(m.blocks == 1 && m.text.contains("my words, see [[New]]"), "{}", m.text);
    }

    // spec: OWN-013, OWN-028
    #[test]
    fn own_013_a_link_the_host_corrected_in_the_front_matter_is_not_put_back_and_a_carried_over_key_does_not_hide_it() {
        let item = |extra: &str, body: &str| made("Plans", body, extra, "2026-12-01");
        let n = first(&item("link: \"[[Old]]\"\n", "x"));
        let r = renamed(&n);
        assert!(r.contains("link: \"[[New]]\"") && sources(&r)[0].is_some(), "{r}");
        assert_eq!(again(&r, &item("link: \"[[Old]]\"\n", "x")).unwrap().text, r, "the same item again changes nothing");
        // a real update of the item: the front matter is untouched, so it is replaced, and the line forgets the source value
        let m = again(&r, &item("link: \"[[Old]]\"\nfrom: me\n", "x")).unwrap();
        assert!(m.text.contains("from: me\n") && !m.text.contains("[[New]]"), "{}", m.text);
        // a key the host carried over (the thread link) makes what is written differ from what the item gave: that is remembered too
        let linked = crate::note_rules::rewritten(&first(&item("link: \"[[Old]]\"\n", "x")), &crate::thread::set_property(&first(&item("link: \"[[Old]]\"\n", "x")), "next", "\"[[B]]\"").unwrap());
        let m = again(&linked, &item("link: \"[[Old]]\"\nfrom: me\n", "x")).unwrap();
        assert!(m.text.contains("next: \"[[B]]\"\n") && m.text.contains("from: me\n"), "carried over: {}", m.text);
        assert!(sources(&m.text)[0].is_some(), "what the item gave is not what was written");
        // the host renames the link in it; the next import of the same item does not undo that
        let renamed_once = renamed(&m.text);
        assert!(renamed_once.contains("link: \"[[New]]\"") && renamed_once.contains("next: \"[[B]]\""), "{renamed_once}");
        let same = again(&renamed_once, &item("link: \"[[Old]]\"\nfrom: me\n", "x")).unwrap();
        assert_eq!(same.text, renamed_once, "the same item again leaves the corrected link as it is");
    }

    // spec: OWN-013, OWN-028
    #[test]
    fn own_013_a_link_set_by_the_host_keeps_the_note_matching_and_an_edit_an_edit() {
        let n = first(&one("first"));
        // the thread link of a neighbour: the front matter changes, the text does not
        let linked = crate::thread::set_property(&n, "next", "\"[[B]]\"").unwrap();
        let fixed = crate::note_rules::rewritten(&n, &linked);
        assert_ne!(fixed, linked, "the value of the front matter follows it");
        assert_eq!(entries(&fixed)[1], entries(&n)[1], "the body is untouched");
        // the item again, with the link in it: no edit, nothing written
        assert_eq!(again(&fixed, &one("first")).unwrap().text, fixed, "the same mail again keeps the link the host set");
        let m = again(&fixed, &one("second")).unwrap();
        assert!(m.text.contains("next: \"[[B]]\"\n") && m.text.contains("second") && m.blocks == 0 && !m.copy, "{}", m.text);
        // a link the item has itself wins over the old one
        let own = made("Plans", "second", "next: \"[[C]]\"\n", "2026-12-24");
        let m = again(&fixed, &own).unwrap();
        assert!(m.text.contains("next: \"[[C]]\"\n") && !m.text.contains("[[B]]"), "{}", m.text);
        // and a property a sink gave the note is carried over the same way
        let sink = crate::note_rules::rewritten(&first(&one("first")), &crate::thread::set_property(&first(&one("first")), "project", "X").unwrap());
        let m = again(&sink, &one("second")).unwrap();
        assert!(m.text.contains("project: X\n") && m.text.contains("second"), "{}", m.text);
        assert_eq!(again(&m.text, &one("second")).unwrap().text, m.text, "stable");
        // without the rewrite the front matter would be taken for an edit of the person
        assert_eq!(entries(&linked), entries(&n));
        // a body that was edited stays edited through a rewrite of its links
        let edited = n.replace("first\n", "first, mine [[Old]]\n");
        let rewritten = edited.replace("[[Old]]", "[[New]]");
        let fixed = crate::note_rules::rewritten(&edited, &rewritten);
        assert_eq!(entries(&fixed), entries(&n), "the value of what Shale wrote is not changed");
        let m = again(&fixed, &one("second")).unwrap();
        assert_eq!(m.blocks, 1, "still an edit: {}", m.text);
        // an untouched body whose link is rewritten stays untouched
        let linked_body = first(&one("see [[Old]]"));
        let moved = linked_body.replace("[[Old]]", "[[New]]");
        let fixed = crate::note_rules::rewritten(&linked_body, &moved);
        let m = again(&fixed, &one("see [[New]] and more")).unwrap();
        assert!(m.blocks == 0 && !m.copy && m.text.contains("and more"), "{}", m.text);
    }
}
