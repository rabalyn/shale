//! Deletions whose note could not be cleaned yet (CHAT-578, OWN-016): the note of the message, or another note of the vault that holds it, could not be changed (it cannot be read as
//! text, cannot be written in its encoding, another program saved it again and again). The message reads "deleted" nowhere else, so nobody would try again: this device keeps a small
//! list of them, **outside the vault**, next to the queue of the purge of the history: the note, the event id and when. Never a text.
//!
//! The list is tried again when the window starts and then at most hourly, at a quiet moment under the tree lock ([`retry`]): the deletion of the note is made as it is made at first
//! ([`follow::redact_block`](super::follow::redact_block)), which queues the history when it works, and then the entry goes. A note that is gone is looked up by the block id of the
//! message; when nothing holds the message any more the entry goes. A note that still fails keeps its entry, with no new line in the report and no new message. While the list has
//! entries no status says that the history is clean.
//!
//! The file is read like `questions.json`: one that is not there is an empty list, one that cannot be read is an error and nothing is written over it, a damaged one is set aside as
//! `open-deletions.json.broken-N` and the person is told ([`damaged`]).

use super::follow::{self, Redacted};
use super::render::anchor;
use super::{purge, NoteIo};
use crate::git::names;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// One deletion that waits for its note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The note, a key (`names::key`: the vault path with `/`, or the bytes of a name that is not text).
    pub note: String,
    /// The Matrix event id of the deleted message.
    pub event_id: String,
    /// When it was left (seconds since 1970).
    pub time: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    entries: Vec<Entry>,
}

/// The one lock of the read-change-write of the list.
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn file(dir: &Path) -> PathBuf {
    dir.join("open-deletions.json")
}

/// The list. A file that is not there is an empty list; one that cannot be read is an **error** and nothing is written over it; a damaged one is set aside first ([`damaged`]).
pub fn read(dir: &Path) -> io::Result<Vec<Entry>> {
    let bytes = match crate::fsutil::read(file(dir)) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<File>(&bytes) {
        Ok(f) => Ok(f.entries),
        Err(_) => {
            crate::fsutil::set_aside(&file(dir))?;
            Ok(vec![])
        }
    }
}

/// The files that hold lists that were damaged and set aside: the person is told, once.
pub fn damaged(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("open-deletions.json.broken-"))).collect()
}

/// How many deletions wait; `None` when the list cannot be read (that is not "none").
pub fn count(dir: &Path) -> Option<usize> {
    std::fs::symlink_metadata(file(dir)).map_or(Some(0), |_| read(dir).ok().map(|e| e.len()))
}

fn write(dir: &Path, entries: Vec<Entry>) -> io::Result<()> {
    crate::fsutil::ensure_private_dir(dir)?;
    let bytes = serde_json::to_vec_pretty(&File { entries }).map_err(io::Error::other)?;
    crate::fsutil::write_atomic(&file(dir), &bytes)
}

/// Keep the deletion of `event_id` in the note `rel` until it is cleaned (the same note and event once; the first time stays).
pub fn add(dir: &Path, rel: &Path, event_id: &str, now: i64) -> io::Result<()> {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let key = names::key(rel);
    let mut all = read(dir)?;
    if all.iter().any(|e| e.note == key && e.event_id == event_id) {
        return Ok(());
    }
    all.push(Entry { note: key, event_id: event_id.to_string(), time: now });
    write(dir, all)
}

fn remove(dir: &Path, gone: &Entry) -> io::Result<()> {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read(dir)?;
    let before = all.len();
    all.retain(|e| e != gone);
    if all.len() == before {
        return Ok(());
    }
    write(dir, all)
}

/// Try every entry again: the note is cleaned as at first and the history is queued; the entry goes when that worked, when the note shows nothing of the message any more, and when
/// nothing in the vault holds the message. A note that still cannot be changed keeps its entry (a note that moved gets its new path). The first error that is not a failure of the note
/// itself (the list, the report or the queue cannot be written) is returned after the others were tried.
pub fn retry(io: &mut dyn NoteIo) -> io::Result<()> {
    let dir = io.purge_store()?;
    let mut failure = None;
    for entry in read(&dir)? {
        if let Err(e) = retry_one(io, &dir, &entry) {
            failure.get_or_insert(e);
        }
    }
    failure.map_or(Ok(()), Err)
}

fn retry_one(io: &mut dyn NoteIo, dir: &Path, entry: &Entry) -> io::Result<()> {
    // a key that names nothing cannot be opened
    let Some(rel) = names::path_of_key(&entry.note) else { return remove(dir, entry) };
    let here = std::fs::symlink_metadata(io.vault().root.join(&rel)).is_ok_and(|m| m.is_file());
    let target = if here { Some(rel) } else { purge::find_holder(io, &anchor(&entry.event_id)) };
    let Some(target) = target else { return remove(dir, entry) };
    match follow::redact_block(io, &target, &entry.event_id)? {
        Redacted::NotClean => {
            // (a note that moved: its new place has an entry now, the old one goes)
            if names::key(&target) != entry.note {
                remove(dir, entry)?;
            }
            Ok(())
        }
        Redacted::Changed | Redacted::Unchanged => {
            // the history is queued for the note in any case: the note itself, or only a quote in it, was changed
            purge::queue_deletion(io, &target, &entry.event_id)?;
            remove(dir, entry)
        }
    }
}
