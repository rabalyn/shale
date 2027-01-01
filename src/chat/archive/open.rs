//! The retry of the deletions whose note could not be cleaned yet (CHAT-578, OWN-016). The list itself (`git::purge::open`, outside the vault, never a text) is written here by
//! `follow::redact_block` and by `purge::after_deletion`, and by the rewrite of another device taken in (`git::purge::adopt`).
//!
//! The list is tried again when the window starts and then at most hourly, at a quiet moment under the tree lock ([`retry`]): the deletion of the note is made as it is made at first
//! ([`follow::redact_block`](super::follow::redact_block)), which queues the history when it works, and then the entry goes. A note that is gone is looked up by the block id of the
//! message; when nothing holds the message any more the entry goes. A note that still fails keeps its entry, with no new line in the report and no new message. While the list has
//! entries no status says that the history is clean.

use super::follow::{self, Redacted};
use super::{purge, NoteIo};
use crate::git::names;
use crate::git::purge::open::{read, remove, Entry};
use std::io;
use std::path::{Path, PathBuf};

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
    let rel = names::path_of_key(&entry.note);
    // only a note that is not there is gone; any other error says nothing about it
    let mut unknown = false;
    if let Some(rel) = &rel {
        match std::fs::symlink_metadata(io.vault().root.join(rel)) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => unknown = true,
        }
    }
    // **every** note that holds the undeleted message is cleaned, the note of the entry or another one (it was moved, copied or saved again)
    let holders = purge::find_holders(io, &entry.event_id, rel.as_deref());
    unknown |= holders.unknown;
    let (mut blocked, mut cleaned) = (vec![], vec![]);
    for holder in &holders.found {
        match follow::redact_block(io, holder, &entry.event_id)? {
            Redacted::NotClean => blocked.push(holder.clone()),
            Redacted::Changed => cleaned.push(holder.clone()),
            Redacted::Unchanged => {}
        }
    }
    // the entry stays while something that may hold the message is not known, and while its own note is not clean (a note that is not clean has its entry from `redact_block`)
    if unknown || blocked.iter().any(|b| names::key(b) == entry.note) {
        return Ok(());
    }
    // it goes when nobody holds the message undeleted: what follows the change of the note is done once more, without the old text (a crash or a failed queue after the change leaves
    // the note clean and the rest undone): the copies, the trash, the undo steps and the queue; the saved file of the message is not found again,
    // but for one that was left because a drive was away, which the entry names (CHAT-586)
    if let Some(rel) = rel.as_deref().or(holders.found.first().map(PathBuf::as_path)).filter(|r| !cleaned.iter().any(|c| c == r)) {
        if purge::after_deletion(io, rel, &entry.event_id, "")? {
            return Ok(());
        }
    }
    remove(dir, entry)
}
