//! The answers to what waits (PPL-063), written safely (PPL-064) and taken back (PPL-068). The note is written through the caller's
//! [`Notes`] writer (the checked replace of PPL-046, an open note's buffer as one undo step); a waiting file is removed only after the
//! note on disk holds the answer, and an undo restores a file before it takes a value out of a note again. So at every moment a value
//! that the person has not thrown away is in the note or in a waiting file.

use super::{declined_hash, Entry, What};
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
    if entry.missing {
        return vec![Answer::Discard];
    }
    match &entry.what {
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
    let (group, person) = match &entry.what {
        What::Block { group, .. } => (group, None),
        What::Removed { group, person, .. } => (group, Some(person)),
        _ => return text.to_string(),
    };
    let words = markers::Words::current();
    let mut edits: Vec<(Range<usize>, String)> = vec![];
    for found in block::find(text).iter().filter(|b| &b.group == group) {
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
    Write(String),
}

/// PPL-064: give `answer` to `entry`. `listed` is what the list says now: an entry that is not in it, as the person saw it, is not
/// answered.
pub fn answer(tree: &TreeGuard, root: &Path, book: &Path, listed: &[Entry], entry: &Entry, answer: Answer, notes: &mut dyn Notes) -> Result<Undo, Refused> {
    if !offered(entry).contains(&answer) {
        return Err(Refused::NotOffered);
    }
    if !listed.contains(entry) {
        return Err(Refused::Changed);
    }
    let write = |e: std::io::Error| Refused::Write(e.to_string());
    let stored = match &entry.what {
        What::Stored { stored, .. } => Some(stored),
        _ => None,
    };
    if let Some(s) = stored {
        if crate::fsutil::read(&root.join(&s.file)).ok().as_ref() != Some(&s.bytes) {
            return Err(Refused::Changed);
        }
    }
    let mut undo = Undo { note: entry.note.clone(), text: None, removed: vec![], added: vec![] };
    if !matches!(answer, Answer::Keep | Answer::Discard) {
        // the text the answer was worked out from, so that a note that cannot take it is told apart from one that changed
        let form = std::cell::Cell::new(false);
        let wrote = notes.change(tree, &entry.note, &|text| {
            let new = edit(text, entry, answer);
            form.set(new.is_none());
            new.filter(|n| n != text)
        });
        undo.text = wrote.map_err(Refused::Write)?;
        match &undo.text {
            None if form.get() => return Err(Refused::Form),
            None => return Err(Refused::Changed),
            Some((_, after)) => holds(root, &entry.note, after, entry, answer)?,
        }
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
    Ok(undo)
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

/// PPL-068: take `undo` back. False when the note changed after the answer: it is not overwritten, and the value waits again.
pub fn undo(tree: &TreeGuard, root: &Path, undo: &Undo, notes: &mut dyn Notes) -> Result<bool, Refused> {
    let write = |e: std::io::Error| Refused::Write(e.to_string());
    for (file, bytes) in &undo.removed {
        super::store::restore(tree, root, file, bytes).map_err(write)?;
    }
    if let Some((before, after)) = &undo.text {
        let wrote = notes.change(tree, &undo.note, &|text| (text == after).then(|| before.clone()));
        if wrote.map_err(Refused::Write)?.is_none() {
            return Ok(false);
        }
    }
    for (file, bytes) in &undo.added {
        super::store::remove(tree, root, file, bytes).map_err(write)?;
    }
    Ok(true)
}
