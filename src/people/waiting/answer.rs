//! The answers to what waits (PPL-063), written safely (PPL-064) and taken back (PPL-068). The note is written through the caller's
//! [`Notes`] writer (the checked replace of PPL-046, an open note's buffer as one undo step); a waiting file is removed only after the
//! note on disk holds the answer, and an undo restores a file before it takes a value out of a note again. So at every moment a value
//! that the person has not thrown away is in the note or in a waiting file.

use super::{declined_hash, still_asks, Entry, What};
use crate::git::TreeGuard;
use crate::markdown;
use crate::people::groups::{block, markers};
use crate::properties;
use std::ops::Range;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// the new value instead of the person's
    Take,
    /// the person's stays (an empty field stays empty)
    Keep,
    /// the new value beside the person's, in a list of numbers or addresses
    Add,
    /// removed people's lines go, added people's marks go
    UpdateList,
    /// the marks go, the lines stay
    KeepList,
    RemoveHere,
    KeepPerson,
    /// the note is missing: the value is thrown away
    Discard,
}

/// The answers `entry` allows; none is preselected.
pub fn offered(entry: &Entry) -> Vec<Answer> {
    if entry.missing || matches!(entry.what, What::Stored { anonymized: true, .. }) {
        return vec![Answer::Discard];
    }
    match &entry.what {
        // a value that the note holds in a form Shale does not edit: nothing can be written
        What::Stored { locked: true, .. } | What::New { locked: true, .. } => vec![Answer::Keep],
        What::Stored { items, current, .. } | What::New { items, current, .. } => {
            if current.is_empty() {
                return vec![Answer::Take, Answer::Keep];
            }
            match items {
                None => vec![Answer::Take, Answer::Keep],
                // taking the new value would drop the other numbers
                Some(n) if *n > 1 => vec![Answer::Keep, Answer::Add],
                Some(_) => vec![Answer::Take, Answer::Keep, Answer::Add],
            }
        }
        // nothing to remove: both answers would take the marks off (PPL-075)
        What::Block { removed, .. } if removed.is_empty() => vec![Answer::KeepList],
        What::Block { .. } => vec![Answer::UpdateList, Answer::KeepList],
        What::Removed { own_text: true, .. } => vec![Answer::KeepPerson],
        What::Removed { .. } => vec![Answer::RemoveHere, Answer::KeepPerson],
    }
}

/// The i18n key of the button of `answer` on `entry`: every button names what it does.
pub fn label(entry: &Entry, answer: Answer) -> String {
    use crate::i18n::tr;
    let (field, empty) = match &entry.what {
        What::Stored { field, current, .. } | What::New { field, current, .. } => (field.to_lowercase(), current.is_empty()),
        _ => (String::new(), false),
    };
    match answer {
        Answer::Take => tr("waiting-take"),
        Answer::Keep if empty => tr("waiting-leave-empty"),
        Answer::Keep => tr("waiting-keep"),
        Answer::Add if field.starts_with("email") => tr("waiting-add-address"),
        Answer::Add => tr("waiting-add-number"),
        Answer::UpdateList => tr("waiting-update-list"),
        Answer::KeepList if matches!(&entry.what, What::Block { removed, .. } if removed.is_empty()) => tr("waiting-marks-ok"),
        Answer::KeepList => tr("waiting-keep-list"),
        Answer::RemoveHere => tr("waiting-remove-here"),
        Answer::KeepPerson => tr("waiting-keep-person"),
        Answer::Discard => tr("waiting-discard"),
    }
}

/// The value of `entry` as YAML text after `key: `.
fn new_value(entry: &Entry) -> Option<(&str, String)> {
    match &entry.what {
        What::Stored { field, stored, .. } => match &stored.record.kind {
            super::store::Kind::Field { value, .. } => Some((field, value.clone())),
            super::store::Kind::Declined { .. } => None,
        },
        What::New { field, value, .. } => Some((field, properties::scalar(value))),
        _ => None,
    }
}

/// The values of the key `key` of `text`.
fn values(text: &str, key: &str) -> Vec<String> {
    markdown::front_matter_values(text).into_iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v).unwrap_or_default().into_iter().filter(|v| !v.trim().is_empty()).collect()
}

/// The text of the note after `answer` on `entry`: `text` itself when the answer changes no note, none when the note cannot take it
/// (a value written in a form that Shale leaves alone, EDIT-180).
pub fn edit(text: &str, entry: &Entry, answer: Answer) -> Option<String> {
    Some(match answer {
        Answer::Keep | Answer::Discard => text.to_string(),
        Answer::Take | Answer::Add => {
            let (field, raw) = new_value(entry)?;
            if !properties::editable(text, field) {
                return None;
            }
            let value = if answer == Answer::Take {
                if raw.is_empty() {
                    return Some(crate::note_props::remove_property(text, field));
                }
                properties::Value::Raw(raw)
            } else {
                let mut list = values(text, field);
                list.push(markdown::yaml_scalar(&raw));
                properties::Value::List(list)
            };
            properties::write(text, field, &value)
        }
        Answer::UpdateList | Answer::KeepList | Answer::RemoveHere | Answer::KeepPerson => edit_blocks(text, entry, answer),
    })
}

/// The marks of the group block of `entry`, taken off or with their lines.
fn edit_blocks(text: &str, entry: &Entry, answer: Answer) -> String {
    let (group, person, nth) = match &entry.what {
        What::Block { group, nth, .. } => (group, None, nth),
        What::Removed { group, person, nth, .. } => (group, Some(person), nth),
        _ => return text.to_string(),
    };
    let words = markers::Words::current();
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    // only the block the row is about (PPL-076); a block keeps its head line, so the count does not move
    for (_, found) in block::find(text).iter().filter(|b| &b.group == group).enumerate().filter(|(i, _)| nth.is_none_or(|(n, _)| n == i + 1)) {
        for item in found.items.iter().filter(|i| person.is_none_or(|p| &i.target == p)) {
            let Some(line) = text.get(item.line.clone()) else { continue };
            let link = item.link.start - item.line.start..item.link.end - item.line.start;
            let markers::Around::Marker { range, kept, mark, .. } = markers::around(line, link.clone(), &words) else { continue };
            let gone = match (mark, answer) {
                (markers::Mark::Changed, _) => continue,
                (markers::Mark::Removed, Answer::UpdateList | Answer::RemoveHere) => !super::own_text(line, &range, &kept),
                (markers::Mark::Added, Answer::RemoveHere | Answer::KeepPerson) => continue,
                _ => false,
            };
            if gone {
                edits.push((whole_line(text, &item.line), String::new()));
            } else if mark == markers::Mark::Added || answer == Answer::KeepList || answer == Answer::KeepPerson {
                let new = format!("{}{kept}", &line[link]);
                edits.push((item.line.start + range.start..item.line.start + range.end, new));
            }
        }
    }
    let mut out = text.to_string();
    for (range, new) in edits.into_iter().rev() {
        out.replace_range(range, &new);
    }
    out
}

/// The line `line` with its line break; the last line of a text without one takes the break before it.
fn whole_line(text: &str, line: &Range<usize>) -> Range<usize> {
    let rest = &text[line.end..];
    let after = if rest.starts_with("\r\n") { 2 } else { usize::from(rest.starts_with('\n')) };
    if after > 0 {
        return line.start..line.end + after;
    }
    let before = &text[..line.start];
    let cut = if before.ends_with("\r\n") { 2 } else { usize::from(before.ends_with('\n')) };
    line.start - cut..line.end
}

/// The writer of notes of the caller: the app (buffers and the checked replace) or a test.
pub trait Notes {
    /// Change the note `rel`: `change` gets its text as it is now and gives the new one, none to leave it. The text before and after,
    /// none when nothing was written, an error when it could not be written for certain.
    fn change(&mut self, tree: &TreeGuard, rel: &Path, change: &dyn Fn(&str) -> Option<String>) -> Result<Option<(String, String)>, String>;
}

/// What one answer did, and how to take it back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    pub note: PathBuf,
    /// the text of the note before and after, when it was written
    pub text: Option<(String, String)>,
    /// waiting files removed, with their bytes
    pub removed: Vec<(PathBuf, Vec<u8>)>,
    /// waiting files made (a declined value)
    pub added: Vec<(PathBuf, Vec<u8>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// the note or the waiting value changed since the list was drawn: nothing was written
    Changed,
    /// the note holds the value in a form that Shale does not change
    Form,
    /// the answer is not one of this entry
    NotOffered,
    /// another of the answers given at once writes the same field
    Another,
    Write(String),
}

/// What [`answer_all`] did: one [`Undo`] for each note, and the entries that were not answered with the reason.
#[derive(Debug, Default)]
pub struct Answered {
    pub done: Vec<Undo>,
    pub refused: Vec<(Entry, Refused)>,
}

/// NAV-084: give `answer` to every entry of `entries`. Each note is written once however many of its entries are answered, and an entry
/// that cannot be written is left with its reason while the others are done.
pub fn answer_all(tree: &TreeGuard, root: &Path, books: &[String], listed: &[Entry], entries: &[Entry], answer: Answer, notes: &mut dyn Notes) -> Answered {
    let mut groups: Vec<(&Path, Vec<&Entry>)> = vec![];
    for entry in entries {
        match groups.iter_mut().find(|(note, _)| *note == entry.note) {
            Some((_, list)) => list.push(entry),
            None => groups.push((&entry.note, vec![entry])),
        }
    }
    let mut out = Answered::default();
    for (note, group) in groups {
        let book = super::store::book_of(note, books).unwrap_or_default();
        let (undo, refused) = answer_note(tree, root, &book, listed, &group, answer, notes);
        out.done.extend(undo);
        out.refused.extend(refused);
    }
    out
}

/// PPL-064: give `answer` to one entry (the tests of each answer).
#[cfg(test)]
pub fn answer(tree: &TreeGuard, root: &Path, book: &Path, listed: &[Entry], entry: &Entry, answer: Answer, notes: &mut dyn Notes) -> Result<Undo, Refused> {
    let (undo, mut refused) = answer_note(tree, root, book, listed, &[entry], answer, notes);
    match refused.pop() {
        Some((_, why)) => Err(why),
        None => undo.ok_or(Refused::Changed),
    }
}

/// The field an answer to `entry` writes.
fn written_field(entry: &Entry, answer: Answer) -> Option<String> {
    matches!(answer, Answer::Take | Answer::Add).then(|| new_value(entry).map(|(field, _)| field.to_lowercase())).flatten()
}

/// PPL-064: the entries `entries` of one note. `listed` is what the list says now: an entry that is not in it, as the person saw it, is
/// not answered. The note is written once, before any waiting file is removed or made.
fn answer_note(tree: &TreeGuard, root: &Path, book: &Path, listed: &[Entry], entries: &[&Entry], answer: Answer, notes: &mut dyn Notes) -> (Option<Undo>, Vec<(Entry, Refused)>) {
    let mut refused: Vec<(Entry, Refused)> = vec![];
    let mut wanted: Vec<&Entry> = vec![];
    let mut fields: Vec<String> = vec![];
    for &entry in entries {
        let why = if !offered(entry).contains(&answer) {
            Some(Refused::NotOffered)
        } else if !listed.contains(entry) || !unchanged(root, entry) {
            Some(Refused::Changed)
        } else {
            // taking one value and then another would throw the first one away
            match written_field(entry, answer) {
                Some(field) if answer == Answer::Take && fields.contains(&field) => Some(Refused::Another),
                field => {
                    fields.extend(field);
                    None
                }
            }
        };
        match why {
            Some(why) => refused.push((entry.clone(), why)),
            None => wanted.push(entry),
        }
    }
    let Some(note) = wanted.first().map(|e| e.note.clone()) else { return (None, refused) };
    let mut undo = Undo { note: note.clone(), text: None, removed: vec![], added: vec![] };
    if !matches!(answer, Answer::Keep | Answer::Discard) {
        // the entries whose value the note cannot take, as found on the text that was changed
        let form = std::cell::RefCell::new(Vec::new());
        // PPL-076: the rows whose block the text no longer has as it was listed; the list may be older than the text
        let gone = std::cell::RefCell::new(Vec::new());
        let wrote = notes.change(tree, &note, &|text| {
            let mut new = text.to_string();
            let mut cannot = vec![];
            *gone.borrow_mut() = (0..wanted.len()).filter(|&i| !still_asks(text, wanted[i])).collect();
            for (i, entry) in wanted.iter().enumerate() {
                if gone.borrow().contains(&i) {
                    continue;
                }
                match edit(&new, entry, answer) {
                    Some(next) => new = next,
                    None => cannot.push(i),
                }
            }
            *form.borrow_mut() = cannot;
            (new != text).then_some(new)
        });
        let (cannot, gone) = (form.into_inner(), gone.into_inner());
        for i in (0..wanted.len()).rev() {
            if gone.contains(&i) {
                refused.push((wanted.remove(i).clone(), Refused::Changed));
            } else if cannot.contains(&i) {
                refused.push((wanted.remove(i).clone(), Refused::Form));
            }
        }
        // (every row may be gone, and then nothing was to be written)
        if wanted.is_empty() {
            return (None, refused);
        }
        let why = match wrote {
            Err(e) => Some(Refused::Write(e)),
            Ok(None) => Some(Refused::Changed),
            Ok(Some(text)) => {
                undo.text = Some(text);
                None
            }
        };
        if let Some(why) = why {
            refused.extend(wanted.into_iter().map(|e| (e.clone(), why.clone())));
            return (None, refused);
        }
    }
    for entry in wanted {
        let after = undo.text.as_ref().map(|(_, after)| after.clone());
        match settle(tree, root, book, entry, answer, after.as_deref(), &mut undo) {
            Ok(()) => {}
            Err(why) => refused.push((entry.clone(), why)),
        }
    }
    let nothing = undo.text.is_none() && undo.removed.is_empty() && undo.added.is_empty();
    ((!nothing).then_some(undo), refused)
}

/// The waiting file of `entry` holds what was listed.
fn unchanged(root: &Path, entry: &Entry) -> bool {
    match &entry.what {
        What::Stored { stored, .. } => crate::fsutil::read(root.join(&stored.file)).ok().as_ref() == Some(&stored.bytes),
        _ => true,
    }
}

/// What follows the write of the note for one entry: its waiting file goes (only when the note on disk holds the answer), or a declined
/// value is remembered.
fn settle(tree: &TreeGuard, root: &Path, book: &Path, entry: &Entry, answer: Answer, after: Option<&str>, undo: &mut Undo) -> Result<(), Refused> {
    let write = |e: std::io::Error| Refused::Write(e.to_string());
    if let Some(after) = after {
        holds(root, &entry.note, after, entry, answer)?;
    }
    match (&entry.what, answer) {
        (What::Stored { stored, .. }, _) => {
            if !super::store::remove(tree, root, &stored.file, &stored.bytes).map_err(write)? {
                return Err(Refused::Changed);
            }
            undo.removed.push((stored.file.clone(), stored.bytes.clone()));
        }
        // PPL-065: remembered by the value's hash, not the value
        (What::New { field, value, .. }, Answer::Keep) => {
            let record = super::store::Record {
                note: entry.note.clone(),
                identities: vec![],
                field: field.clone(),
                source: entry.source.clone(),
                day: crate::today::today_string(),
                kind: super::store::Kind::Declined { sha256: declined_hash(field, value) },
            };
            undo.added.push(super::store::add(tree, root, book, &record).map_err(write)?);
        }
        _ => {}
    }
    Ok(())
}

/// The note **on disk** holds the value that was taken: only then may its waiting file go (no value only in a buffer).
fn holds(root: &Path, note: &Path, after: &str, entry: &Entry, answer: Answer) -> Result<(), Refused> {
    let disk = crate::vault::read_note_bytes(&root.join(note)).ok().map(|n| n.text);
    let ok = disk.is_some_and(|disk| match (answer, new_value(entry)) {
        (Answer::Take | Answer::Add, Some((field, _))) => values(&disk, field) == values(after, field),
        _ => true,
    });
    if ok {
        Ok(())
    } else {
        Err(Refused::Write("the note was not saved".into()))
    }
}

/// A note with its `created:` and `modified:` lines left out: a save writes them, so they differ where nothing else does.
pub fn unstamped(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|l| !l.starts_with("created:") && !l.starts_with("modified:"))
}

/// PPL-068: take `undo` back. False when the note changed after the answer: it is not overwritten, and the value waits again.
pub fn undo(tree: &TreeGuard, root: &Path, undo: &Undo, notes: &mut dyn Notes) -> Result<bool, Refused> {
    let write = |e: std::io::Error| Refused::Write(e.to_string());
    for (file, bytes) in &undo.removed {
        super::store::restore(tree, root, file, bytes).map_err(write)?;
    }
    if let Some((before, after)) = &undo.text {
        // (a second try after a failed one may find the note as before already)
        let done = std::cell::Cell::new(false);
        let wrote = notes.change(tree, &undo.note, &|text| {
            done.set(unstamped(text).eq(unstamped(before)));
            (text == after).then(|| before.clone())
        });
        if wrote.map_err(Refused::Write)?.is_none() && !done.get() {
            return Ok(false);
        }
    }
    for (file, bytes) in &undo.added {
        super::store::remove(tree, root, file, bytes).map_err(write)?;
    }
    Ok(true)
}
