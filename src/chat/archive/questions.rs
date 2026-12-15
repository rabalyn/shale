//! The question about what the person wrote below a deleted message (OWN-016, ADR-0080): "This message was deleted. Your text below it may contain parts of it. Delete
//! your text too?" The note holds the answer to nothing: what is asked is read from the notes ([`owned::questions`]: a deleted message that has a block of the person's
//! below it), so a deletion that came from another device is asked about too. What this device keeps is a small record, outside the vault, next to the queue of the purge
//! of the history (`git::purge`): the note, the message's block id, when it was asked, and the answer Keep. Never a text.

use super::index::looks_like_archive;
use super::{owned, purge, transcript, NoteIo};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// What this device remembers of a question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// The note, vault path with `/`.
    pub note: String,
    /// The block id `m-…` of the deleted message.
    pub anchor: String,
    /// When it was asked first (seconds).
    pub asked: i64,
    /// The person answered Keep: it is not asked again by itself, and stays reachable from the settings.
    #[serde(default)]
    pub kept: bool,
    /// The person answered Delete: the blocks are gone from the note, and the earlier versions of the note in the history may still hold them. See [`queue_history_purge`].
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    records: Vec<Record>,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("questions.json")
}

/// What is remembered.
pub fn read(dir: &Path) -> Vec<Record> {
    crate::fsutil::read(file(dir)).ok().and_then(|b| serde_json::from_slice::<File>(&b).ok()).map(|f| f.records).unwrap_or_default()
}

fn write(dir: &Path, records: Vec<Record>) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let bytes = serde_json::to_vec_pretty(&File { records }).map_err(io::Error::other)?;
    crate::fsutil::write_atomic(&file(dir), &bytes)
}

/// Remember that the message `anchor` of `note` is about to be deleted and may leave a block of the person's: **written before the note is changed**, so a crash between the
/// two cannot lose the question (it is dropped later by [`reconcile`] when the note shows no block).
pub fn record(dir: &Path, note: &Path, anchor: &str, now: i64) -> io::Result<()> {
    let key = crate::vault::rel_to_string(note);
    let mut all = read(dir);
    if all.iter().any(|r| r.note == key && r.anchor == anchor) {
        return Ok(());
    }
    all.push(Record { note: key, anchor: anchor.to_string(), asked: now, kept: false, deleted: false });
    write(dir, all)
}

fn update(dir: &Path, note: &Path, anchor: &str, now: i64, f: impl Fn(&mut Record)) -> io::Result<()> {
    let key = crate::vault::rel_to_string(note);
    let mut all = read(dir);
    match all.iter_mut().find(|r| r.note == key && r.anchor == anchor) {
        Some(r) => f(r),
        None => {
            let mut r = Record { note: key, anchor: anchor.to_string(), asked: now, kept: false, deleted: false };
            f(&mut r);
            all.push(r);
        }
    }
    write(dir, all)
}

/// The answer Keep: the person's text below the deleted message stays for good, and is not asked about again by itself.
pub fn keep(dir: &Path, note: &Path, anchor: &str, now: i64) -> io::Result<()> {
    update(dir, note, anchor, now, |r| r.kept = true)
}

/// **The one place where the removal of the blocks from the history is queued** (OWN-016). The record says that the blocks of this message were deleted from the note and that
/// earlier versions of the note, in the file history and in the git history, may still hold them. The purge of the history (`git::purge`) does not take this up yet: it needs a
/// flag on `Redaction` that also removes the blocks of the message, and the report "waiting for your answer" (`src/git/purge.rs`, `src/app/purge.rs`), which
/// `claude/sync-no-loss-1378` rewrites. Until then nothing says that the history is clean.
pub fn queue_history_purge(dir: &Path, note: &Path, anchor: &str, now: i64) -> io::Result<()> {
    update(dir, note, anchor, now, |r| r.deleted = true)
}

/// A question as the notes hold it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub note: PathBuf,
    pub anchor: String,
    /// The blocks of the person's below the message, as they stand in the note now.
    pub blocks: Vec<String>,
    /// The person answered Keep before.
    pub kept: bool,
}

/// The archive notes of the vault with the text they have now (a note open in a tab counts with its buffer); a conflict copy is no note of the archive.
fn archive_notes(io: &dyn NoteIo) -> Vec<(PathBuf, String)> {
    let mut paths: Vec<&PathBuf> = io.vault().notes.keys().collect();
    paths.sort();
    paths
        .into_iter()
        .filter(|p| !p.file_name().is_some_and(|f| crate::conflict::original_of(&f.to_string_lossy()).is_some()))
        .filter_map(|p| {
            let text = io.open_text(p).map(String::from).or_else(|| io.vault().notes.get(p).map(|n| n.text.clone()))?;
            (looks_like_archive(&text) && text.contains(crate::own::blocks::OPEN) && text.contains(super::render::DELETED)).then(|| (p.clone(), text))
        })
        .collect()
}

/// Every question the notes hold, whether it came from a deletion on this device or on another one.
pub fn pending(io: &dyn NoteIo, dir: &Path) -> Vec<Question> {
    let records = read(dir);
    let mut out = vec![];
    for (note, text) in archive_notes(io) {
        let doc = transcript::parse(&text);
        for anchor in owned::questions(&text) {
            let Some(m) = doc.msgs.iter().find(|m| m.anchor == anchor) else { continue };
            let key = crate::vault::rel_to_string(&note);
            let kept = records.iter().any(|r| r.kept && r.anchor == anchor && r.note == key);
            out.push(Question { note: note.clone(), anchor, blocks: m.blocks.clone(), kept });
        }
    }
    out
}

/// The records after the notes were looked at: a record whose message has no block of the person's any more is dropped (unless it waits for the purge of the history), and one
/// whose note was renamed or moved is found again by the block id of its message.
pub fn reconcile(io: &dyn NoteIo, dir: &Path) -> io::Result<()> {
    let records = read(dir);
    if records.is_empty() {
        return Ok(());
    }
    let asked = pending(io, dir);
    let mut out: Vec<Record> = vec![];
    for mut r in records {
        if asked.iter().any(|q| q.anchor == r.anchor && crate::vault::rel_to_string(&q.note) == r.note) {
            out.push(r);
        } else if let Some(q) = asked.iter().find(|q| q.anchor == r.anchor) {
            r.note = crate::vault::rel_to_string(&q.note);
            out.push(r);
        } else if r.deleted {
            out.push(r);
        }
    }
    if out.len() == read(dir).len() && out == read(dir) {
        return Ok(());
    }
    write(dir, out)
}

/// What Delete did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deleted {
    Done,
    /// The blocks are not the ones that were shown (the person changed them since): nothing was removed, the question is asked again.
    Changed,
}

/// The answer Delete: **exactly the blocks that were shown** are taken out of the note, its undo steps, its conflict copies and the copies in the trash. A block that changed since it
/// was shown is not removed. The history of the note is queued ([`queue_history_purge`]) and **not** said to be clean.
pub fn delete(io: &mut dyn NoteIo, dir: &Path, q: &Question, now: i64) -> io::Result<Deleted> {
    let stale = std::cell::Cell::new(false);
    let shown = q.blocks.clone();
    io.edit(&q.note, &|text| {
        let doc = transcript::parse(text);
        let Some(m) = doc.msgs.iter().find(|m| m.anchor == q.anchor) else {
            stale.set(true);
            return None;
        };
        if m.body != super::render::DELETED || m.blocks != shown {
            stale.set(true);
            return None;
        }
        owned::drop_blocks(text, &q.anchor, &shown)
    })?;
    if stale.get() {
        return Ok(Deleted::Changed);
    }
    io.forget_undo(&q.note);
    let root = io.vault().root.clone();
    let drop = |t: &str| owned::drop_blocks(t, &q.anchor, &shown);
    let (mut also, mut files) = (vec![], vec![]);
    let copies = purge::scrub_notes_holding(io, &root, &q.note, &q.anchor, &drop, &mut also);
    let trash = purge::scrub_trash_with(&root, &q.note, &drop, &mut files, &mut also);
    queue_history_purge(dir, &q.note, &q.anchor, now)?;
    copies.and(trash)?;
    Ok(Deleted::Done)
}

#[cfg(test)]
mod tests {
    use super::super::auto::{sync_room, Room};
    use super::super::follow::redact_block;
    use super::super::render::anchor;
    use super::super::save::tests::{consenting, demo_events, vault};
    use super::*;
    use crate::chat::fake::DEV;
    use crate::vault::Vault;

    /// The demo room archived, the first message with a line of the person's below it and then deleted: the vault, the note, the block id of the message.
    fn asked(tag: &str) -> (Vault, test_dir::TestDir, PathBuf, String) {
        let (mut v, d) = vault(tag);
        let entry = consenting();
        let events = demo_events("Standup", "Back from lunch");
        let w = sync_room(&mut v, &Room { entry: &entry, room_id: DEV, room_name: "Development", folder: Path::new("Chat"), since: 0 }, &events).unwrap();
        let note = w[0].path.clone();
        let id = anchor(&events[0].event_id);
        let with = std::fs::read_to_string(v.root.join(&note)).unwrap().replacen(&format!(" ^{id}"), &format!("\n\nMY LINE ^{id}"), 1);
        v.edit_note(&note, |_| Some(with.clone())).unwrap();
        assert!(redact_block(&mut v, &note, &events[0].event_id).unwrap());
        (v, d, note, id)
    }

    // spec: OWN-016
    #[test]
    fn own_016_the_question_is_read_from_the_note_and_kept_on_this_device_without_a_text() {
        let (mut v, _d, note, id) = asked("chat-questions-record");
        let dir = v.purge_store().unwrap();
        // written before the note was changed, and never a text
        let records = read(&dir);
        assert_eq!((records.len(), records[0].anchor.as_str(), records[0].note.as_str()), (1, id.as_str(), crate::vault::rel_to_string(&note).as_str()));
        let raw = std::fs::read_to_string(dir.join("questions.json")).unwrap();
        assert!(!raw.contains("MY LINE") && !raw.contains("Standup"), "{raw}");
        // the notes hold the question, also without a record (a deletion that came from another device)
        let found = pending(&v, &dir);
        assert_eq!((found.len(), found[0].blocks.clone(), found[0].kept), (1, vec!["MY LINE".to_string()], false));
        std::fs::remove_file(dir.join("questions.json")).unwrap();
        assert_eq!(pending(&v, &dir).len(), 1);
        // Keep is remembered and is not asked again by itself
        keep(&dir, &note, &id, 5).unwrap();
        assert!(pending(&v, &dir)[0].kept);
        // a record of a message that has no block any more is dropped, a moved note is found again
        update(&dir, Path::new("Gone.md"), "m-00000000000000ff", 1, |_| {}).unwrap();
        reconcile(&v, &dir).unwrap();
        assert_eq!(read(&dir).len(), 1);
        let moved = PathBuf::from("Chat").join("Moved.md");
        v.rename(&note, &moved, false).unwrap();
        reconcile(&v, &dir).unwrap();
        assert_eq!(read(&dir)[0].note, crate::vault::rel_to_string(&moved));
    }

    // spec: OWN-016
    #[test]
    fn own_016_delete_takes_out_exactly_the_blocks_that_were_shown_and_from_the_copies_and_does_not_say_the_history_is_clean() {
        let (mut v, _d, note, id) = asked("chat-questions-delete");
        let dir = v.purge_store().unwrap();
        let q = pending(&v, &dir).remove(0);
        // a copy of the note, as the rule of OWN-019 makes it
        let copy = note.with_file_name("Copy (conflict 2026-12-01 1015).md");
        std::fs::write(v.root.join(&copy), std::fs::read_to_string(v.root.join(&note)).unwrap()).unwrap();
        v.rescan();
        // a block that changed since it was shown is not removed: it asks again
        let shown = Question { blocks: vec!["MY LINE, but not as it is".into()], ..q.clone() };
        assert_eq!(delete(&mut v, &dir, &shown, 9).unwrap(), Deleted::Changed);
        assert!(std::fs::read_to_string(v.root.join(&note)).unwrap().contains("MY LINE"));
        assert_eq!(delete(&mut v, &dir, &q, 9).unwrap(), Deleted::Done);
        for n in [&note, &copy] {
            let t = std::fs::read_to_string(v.root.join(n)).unwrap();
            assert!(!t.contains("MY LINE") && t.contains("*Message deleted*") && t.contains(&format!("^{id}")), "{}: {t}", n.display());
        }
        // the history is queued in one place and not said to be clean
        let r = read(&dir);
        assert!(r.iter().any(|r| r.anchor == id && r.deleted));
        assert!(pending(&v, &dir).is_empty());
    }
}
