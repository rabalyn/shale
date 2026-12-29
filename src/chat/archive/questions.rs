//! The question about what the person wrote below a deleted message (OWN-016, ADR-0080): "This message was deleted. Your text below it may contain parts of it. Delete
//! your text too?" The note holds the answer to nothing: what is asked is read from the notes ([`owned::questions`]: a deleted message that has a block of the person's
//! below it), so a deletion that came from another device is asked about too. What this device keeps is a small record, outside the vault, next to the queue of the purge
//! of the history (`git::purge`): the note, the message's block id, when it was asked, and the answer Keep. Never a text.

use super::index::looks_like_archive;
use super::{owned, purge, transcript, NoteIo};
use crate::own::canon::value;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// What the window says Delete does (OWN-016): the text below the message goes from the note, its copies and the earlier versions in the history; Keep leaves it for good.
pub const WHAT_DELETE_DOES: &str =
    "Delete: your text below this message is deleted, also from the earlier versions of the note in its history (the next purge of the history does it; a version that cannot be read for sure is left and reported). Keep: it stays for good.";

/// What the person answered about one deleted message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reply {
    Keep,
    Delete,
}

/// An answer of the window: the question as it was shown, and the reply. It waits in the state until the vault is free to be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub question: Question,
    pub reply: Reply,
}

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
    /// The person answered Delete and it is being done: **written before the note is changed**, so that a crash in between does not lose the purge of the history. The next scan
    /// finishes it when the blocks are gone from the note, and asks again when they are still there.
    #[serde(default)]
    pub deleting: bool,
    /// What Delete takes out, as check values of the blocks (never their text), so that the copies and the trash can be finished without the text.
    #[serde(default)]
    pub intent: Vec<String>,
    /// When the person answered Delete (seconds), written with the intent: a Delete that was finished later by `finish` still queues this time, not the time of finishing
    /// (a draft of the deleted text is a block older than the answer, `git::purge::Redaction::answered`).
    #[serde(default)]
    pub answered: i64,
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    records: Vec<Record>,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("questions.json")
}

/// What is remembered. A file that is not there is nothing remembered; one that cannot be read is an **error**, and nothing is written over it; one that is damaged is set
/// aside as `questions.json.broken-…` first (what it held may be a `deleted` that the history is still to be cleaned of), and the list starts new ([`damaged`] says so).
pub fn read(dir: &Path) -> io::Result<Vec<Record>> {
    let bytes = match crate::fsutil::read(file(dir)) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice::<File>(&bytes) {
        Ok(f) => Ok(f.records),
        Err(_) => {
            // (kept beside itself under a name that is free, with what it held)
            crate::fsutil::set_aside(&file(dir))?;
            Ok(vec![])
        }
    }
}

/// The files that hold what was set aside because it was damaged: the person is told, once.
pub fn damaged(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("questions.json.broken-"))).collect()
}

fn write(dir: &Path, records: Vec<Record>) -> io::Result<()> {
    // (the device-local folder of the purge queue, outside the vault)
    crate::fsutil::ensure_private_dir(dir)?;
    let bytes = serde_json::to_vec_pretty(&File { records }).map_err(io::Error::other)?;
    crate::fsutil::write_atomic(&file(dir), &bytes)
}

/// Remember that the message `anchor` of `note` is about to be deleted and may leave a block of the person's: **written before the note is changed**, so a crash between the
/// two cannot lose the question (it is dropped later by [`reconcile`] when the note shows no block).
pub fn record(dir: &Path, note: &Path, anchor: &str, now: i64) -> io::Result<()> {
    let key = crate::vault::rel_to_string(note);
    let mut all = read(dir)?;
    if all.iter().any(|r| r.note == key && r.anchor == anchor) {
        return Ok(());
    }
    all.push(Record { note: key, anchor: anchor.to_string(), asked: now, kept: false, deleted: false, deleting: false, intent: vec![], answered: 0 });
    write(dir, all)
}

fn update(dir: &Path, note: &Path, anchor: &str, now: i64, f: impl Fn(&mut Record)) -> io::Result<()> {
    let key = crate::vault::rel_to_string(note);
    let mut all = read(dir)?;
    match all.iter_mut().find(|r| r.note == key && r.anchor == anchor) {
        Some(r) => f(r),
        None => {
            let mut r = Record { note: key, anchor: anchor.to_string(), asked: now, kept: false, deleted: false, deleting: false, intent: vec![], answered: 0 };
            f(&mut r);
            all.push(r);
        }
    }
    write(dir, all)
}

/// The answer Keep: the person's text below the deleted message stays for good, and is not asked about again by itself.
pub fn keep(dir: &Path, note: &Path, anchor: &str, now: i64) -> io::Result<()> {
    update(dir, note, anchor, now, |r| {
        r.kept = true;
        r.deleting = false;
        r.intent.clear();
    })
}

/// **The one place where the removal of the blocks from the history is queued** (OWN-016). The record says that the blocks of this message were deleted from the note and that
/// earlier versions of the note, in the file history and in the git history, may still hold them. The purge of the history (`git::purge`) takes them out with the flag
/// `Redaction::blocks_of`; only this answer queues it (Keep and Later never touch the history).
pub fn queue_history_purge(dir: &Path, note: &Path, anchor: &str, values: &[String], answered: i64, now: i64) -> io::Result<()> {
    // the purge is queued first: a record that says `deleted` without it would say the history is to be cleaned and nothing would do it
    crate::git::purge::queue_blocks(dir, &crate::git::names::key(note), anchor, values, answered)?;
    update(dir, note, anchor, now, |r| {
        r.deleted = true;
        r.deleting = false;
        r.intent.clear();
        r.answered = 0;
    })
}

/// How many deleted messages wait for the person's answer about their text below them on this device (the settings and the report of the purge say so).
/// `None` when the record cannot be read: that is not "nothing waits".
pub fn waiting_count(dir: &Path) -> Option<usize> {
    read(dir).ok().map(|rs| rs.iter().filter(|r| !r.kept && !r.deleted).count())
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

/// What the look reads of a note: the index of a note that is closed (shared, nothing is copied), or the text of a note that is open in a tab (its buffer may hold more
/// than the file; a copy, because the buffer changes under the window).
pub enum NoteText {
    Closed(std::sync::Arc<crate::vault::NoteIndex>),
    Open(String),
}

impl NoteText {
    fn text(&self) -> &str {
        match self {
            NoteText::Closed(n) => &n.text,
            NoteText::Open(t) => t,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many texts of notes [`handles`] copied on this thread (a test counts them, OWN-029).
    static COPIED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many texts [`handles`] copied on this thread since the test began.
#[cfg(test)]
pub(crate) fn copied() -> usize {
    COPIED.with(std::cell::Cell::get)
}

/// What the look needs of the notes, taken on the window's thread and quickly: for each note its path and a handle on its text, and nothing else. A closed note is its
/// shared index (no text is copied); only a note that is open and starts like an archive note is copied, because its buffer is changed by the window while the look runs
/// (OWN-029). The conflict copies are in: a deletion can leave a block with the deleted text in a copy that is not the note's, and then nobody else would ask.
pub fn handles(io: &dyn NoteIo) -> Vec<(PathBuf, NoteText)> {
    io.vault()
        .notes
        .iter()
        .filter_map(|(p, n)| match io.open_text(p) {
            Some(t) => looks_like_archive(t).then(|| {
                #[cfg(test)]
                COPIED.with(|c| c.set(c.get() + 1));
                (p.clone(), NoteText::Open(t.to_string()))
            }),
            None => Some((p.clone(), NoteText::Closed(n.clone()))),
        })
        .collect()
}

/// The archive notes among `notes` (in the order of their paths) with the text they have: the ones that hold a message that was deleted and a block of the person's.
fn archive_notes(notes: &[(PathBuf, NoteText)]) -> Vec<(&Path, &str)> {
    let mut found: Vec<(&Path, &str)> = notes.iter().map(|(p, t)| (p.as_path(), t.text())).filter(|(_, text)| looks_like_archive(text) && text.contains(crate::own::blocks::OPEN) && text.contains(super::render::DELETED)).collect();
    found.sort_by(|a, b| a.0.cmp(b.0));
    found
}

/// Whether the note is a conflict copy of another note: a record is never moved to a copy (the note that was moved is found by the block id among the notes that are no copies).
fn is_copy(note: &Path) -> bool {
    note.file_name().is_some_and(|n| crate::conflict::original_of(&n.to_string_lossy()).is_some())
}

/// The note that a conflict copy is a copy of (the same folder, the name the copy was made from), when it is one.
fn original_of(copy: &Path) -> Option<PathBuf> {
    let name = copy.file_name()?.to_string_lossy().into_owned();
    crate::conflict::original_of(&name).map(|(_, base)| copy.with_file_name(base))
}

/// Every question the notes hold, whether it came from a deletion on this device or on another one, for the tests: the window takes the handles ([`handles`]) and reads
/// them on a thread ([`scan_handles`]). A copy of a note with the same
/// block of the person's below the same message is the note's question (Delete takes it out of the copy too); a copy with another block, or the only one, is a question of
/// its own.
#[cfg(test)]
pub fn scan(io: &dyn NoteIo, records: &[Record]) -> Vec<Question> {
    let mut found = scan_handles(&handles(io));
    mark_kept(&mut found, records);
    found
}

/// [`scan`] over the handles of [`handles`], without the answers Keep: it needs no vault and no record, so it can run on a thread of its own (OWN-029). A text is copied
/// only for a note that holds a question. [`mark_kept`] adds what the records say, when the result is taken in, so that an answer given meanwhile counts.
pub fn scan_handles(notes: &[(PathBuf, NoteText)]) -> Vec<Question> {
    let mut out: Vec<Question> = vec![];
    for (note, text) in archive_notes(notes) {
        let doc = transcript::parse(text);
        for anchor in owned::questions(text) {
            let Some(m) = doc.msgs.iter().find(|m| m.anchor == anchor) else { continue };
            out.push(Question { note: note.to_path_buf(), anchor, blocks: m.blocks.clone(), kept: false });
        }
    }
    let grouped: Vec<bool> = out.iter().map(|q| original_of(&q.note).is_some_and(|o| out.iter().any(|n| n.note == o && n.anchor == q.anchor && n.blocks == q.blocks))).collect();
    out.into_iter().zip(grouped).filter(|(_, g)| !g).map(|(q, _)| q).collect()
}

/// Set `kept` of each question from the records: the person answered Keep for that note and message.
pub fn mark_kept(questions: &mut [Question], records: &[Record]) {
    for q in questions.iter_mut() {
        let key = crate::vault::rel_to_string(&q.note);
        q.kept = records.iter().any(|r| r.kept && r.anchor == q.anchor && r.note == key);
    }
}

/// The records after the notes were looked at (`asked` is the result of [`scan`]): a record whose message has no block of the person's any more is dropped (unless it waits for
/// the purge of the history), and one whose note was renamed or moved is found again by the block id of its message.
pub fn reconcile(dir: &Path, records: &[Record], asked: &[Question]) -> io::Result<()> {
    let mut out: Vec<Record> = vec![];
    for r in records {
        let mut r = r.clone();
        if asked.iter().any(|q| q.anchor == r.anchor && crate::vault::rel_to_string(&q.note) == r.note) {
            out.push(r);
        } else if let Some(q) = asked.iter().find(|q| q.anchor == r.anchor && !is_copy(&q.note)) {
            r.note = crate::vault::rel_to_string(&q.note);
            out.push(r);
        } else if r.deleted || r.deleting {
            out.push(r);
        }
    }
    if out == records {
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
    /// The note was not changed for another reason (it could not be written, it is not as it was): nothing was scrubbed, queued or answered.
    Nothing,
}

/// The conflict copies of the note `note` (the copies of OWN-019 and of the sync): the only other notes that Delete touches.
fn copies_of(root: &Path, note: &Path) -> Vec<PathBuf> {
    let Some(name) = note.file_name().map(|n| n.to_string_lossy().into_owned()) else { return vec![] };
    let dir = root.join(note.parent().unwrap_or(Path::new("")));
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| crate::conflict::original_of(&e.file_name().to_string_lossy()).is_some_and(|(_, base)| base == name))
        .map(|e| note.with_file_name(e.file_name()))
        .collect();
    out.sort();
    out
}

/// The answer Delete: **exactly the blocks that were shown** are taken out of the note, its undo steps, **its conflict copies** and the copies in the trash; no other note is
/// touched (another note that holds the message has a question of its own). A block that changed since it was shown is not removed. Nothing else is done unless the note
/// itself was changed. The history of the note is queued ([`queue_history_purge`]) and **not** said to be clean.
pub fn delete(io: &mut dyn NoteIo, dir: &Path, q: &Question, now: i64) -> io::Result<Deleted> {
    let stale = std::cell::Cell::new(false);
    // the blocks are gone from the note already: an earlier Delete changed it and then failed for a copy or the trash; it is finished, not asked again
    let finishing = std::cell::Cell::new(false);
    let shown = q.blocks.clone();
    let values: Vec<String> = shown.iter().map(|b| value(b)).collect();
    let key = crate::vault::rel_to_string(&q.note);
    let queued = read(dir)?.iter().any(|r| (r.deleted || r.deleting) && r.anchor == q.anchor && r.note == key);
    // the intent is written before the note is changed: a crash after the note and before the queue cannot lose the purge of the history
    update(dir, &q.note, &q.anchor, now, |r| {
        r.deleting = true;
        r.intent = values.clone();
        // the time of the first answer stays when the same Delete is tried again
        if r.answered == 0 {
            r.answered = now;
        }
    })?;
    let answered = read(dir)?.iter().find(|r| r.anchor == q.anchor && r.note == key).map_or(now, |r| r.answered);
    let changed = io.edit(&q.note, &|_, text| {
        // the edit runs again when another program saved the note meanwhile (#1430): what an earlier run left is not this run's answer
        stale.set(false);
        finishing.set(false);
        let doc = transcript::parse(text);
        let Some(m) = doc.msgs.iter().find(|m| m.anchor == q.anchor) else {
            stale.set(true);
            return None;
        };
        if queued && m.body == super::render::DELETED && !m.blocks.iter().any(|b| shown.contains(b)) {
            finishing.set(true);
            return None;
        }
        if m.body != super::render::DELETED || m.blocks != shown {
            stale.set(true);
            return None;
        }
        owned::drop_blocks(text, &q.anchor, &shown)
    })?;
    if stale.get() || (!changed && !finishing.get()) {
        // nothing was taken out: the intent is taken back (what was asked stays asked)
        update(dir, &q.note, &q.anchor, now, |r| {
            r.deleting = r.deleted;
            r.intent.clear();
            r.answered = 0;
        })?;
        return Ok(if stale.get() { Deleted::Changed } else { Deleted::Nothing });
    }
    finish_steps(io, dir, &q.note, &q.anchor, &values, answered, now).map(|_| Deleted::Done)
}

/// What follows the change of the note itself: its undo steps, its conflict copies, the copies in the trash, and the queue of the purge of the history. The blocks are
/// found by their check values, so it can be done again after a crash without any text. It does everything it can and returns the first failure.
fn finish_steps(io: &mut dyn NoteIo, dir: &Path, note: &Path, anchor: &str, values: &[String], answered: i64, now: i64) -> io::Result<()> {
    io.forget_undo(note);
    let root = io.vault().root.clone();
    let drop = |t: &str| {
        let doc = transcript::parse(t);
        let m = doc.msgs.iter().find(|m| m.anchor == anchor)?;
        let shown: Vec<String> = m.blocks.iter().filter(|b| values.contains(&value(b))).cloned().collect();
        owned::drop_blocks(t, anchor, &shown)
    };
    let mut failure = None;
    for copy in copies_of(&root, note) {
        if let Err(e) = io.edit(&copy, &|_, text| drop(text)) {
            failure.get_or_insert(e);
        }
    }
    let (mut also, mut files, mut left) = (vec![], vec![], purge::Left::of(io.vault()));
    if let Err(e) = io.tree().and_then(|tree| purge::scrub_trash_with(tree, &root, (note, anchor), &drop, &mut files, &mut also, &mut left)) {
        failure.get_or_insert(e);
    }
    // a copy that cannot be read as text or written back, and a folder that cannot be listed, are named in the lasting report; they are no reason to ask again (CHAT-578)
    if let Err(e) = crate::git::purge::write_report(dir, &left.remains, &[], now) {
        failure.get_or_insert(e);
    }
    // the queue is the last step, and only when the copies and the trash are done: a failure leaves the intent, and the next scan does it again
    match failure {
        None => queue_history_purge(dir, note, anchor, values, answered, now),
        Some(e) => Err(e),
    }
}

/// The text of a note as the app has it now (an open buffer counts), if there is one.
fn text_of(io: &dyn NoteIo, note: &Path) -> Option<String> {
    io.open_text(note).map(String::from).or_else(|| io.vault().notes.get(note).map(|n| n.text.clone()))
}

/// The note that holds the deleted message `anchor` now, when the note of the record is not there any more or has no such message (the person renamed or moved it): found by the
/// message's own block id. When two notes hold it, the one that is not a copy and comes first.
fn moved_to(io: &dyn NoteIo, anchor: &str) -> Option<(PathBuf, String)> {
    let mut paths: Vec<&PathBuf> = io.vault().notes.keys().filter(|p| crate::conflict::original_of(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).is_none()).collect();
    paths.sort();
    paths.into_iter().find_map(|p| {
        let text = text_of(io, p)?;
        (looks_like_archive(&text) && transcript::parse(&text).msgs.iter().any(|m| m.anchor == anchor)).then(|| (p.clone(), text))
    })
}

/// The record of `note` and `anchor` now says `to` as its note (the note was moved or renamed).
fn move_record(dir: &Path, note: &str, anchor: &str, to: &str) -> io::Result<()> {
    let mut all = read(dir)?;
    for r in all.iter_mut().filter(|r| r.note == note && r.anchor == anchor) {
        r.note = to.to_string();
    }
    write(dir, all)
}

/// A Delete that was interrupted (Shale stopped between the change of the note and the queue of the history): when the blocks are gone from the note it is finished (copies,
/// trash, queue); when the message has a block, **any** block (the person wrote one since), it is not finished and the question is asked again as before. A note that was moved
/// or renamed since is found by the message's block id, and one that is gone does not stop the rest: the queue is made all the same, the history is to be cleaned. One record that
/// fails does not stop the others; the first failure is returned after all were tried. Returns how many were finished.
pub fn finish(io: &mut dyn NoteIo, dir: &Path, now: i64) -> io::Result<usize> {
    let mut done = 0;
    let mut failure: Option<io::Error> = None;
    for r in read(dir)?.into_iter().filter(|r| r.deleting && !r.deleted) {
        let mut note = PathBuf::from(&r.note);
        let mut text = text_of(io, &note).filter(|t| transcript::parse(t).msgs.iter().any(|m| m.anchor == r.anchor));
        if text.is_none() {
            if let Some((p, t)) = moved_to(io, &r.anchor) {
                if let Err(e) = move_record(dir, &r.note, &r.anchor, &crate::vault::rel_to_string(&p)) {
                    failure.get_or_insert(e);
                    continue;
                }
                (note, text) = (p, Some(t));
            }
        }
        if let Some(t) = &text {
            let doc = transcript::parse(t);
            let m = doc.msgs.iter().find(|m| m.anchor == r.anchor);
            if m.is_some_and(|m| m.body != super::render::DELETED || !m.blocks.is_empty()) {
                continue;
            }
        }
        match finish_steps(io, dir, &note, &r.anchor, &r.intent, r.answered, now) {
            Ok(()) => done += 1,
            Err(e) => {
                failure.get_or_insert(e);
            }
        }
    }
    failure.map_or(Ok(done), Err)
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
        v.edit_note(crate::git::TreeGuard::shared_test(), &note, |_| Some(with.clone())).unwrap();
        assert_eq!(redact_block(&mut v, &note, &events[0].event_id).unwrap(), super::super::follow::Redacted::Changed);
        (v, d, note, id)
    }

    fn scanned(v: &Vault, dir: &Path) -> Vec<Question> {
        scan(v, &read(dir).unwrap())
    }

    // spec: OWN-029
    #[test]
    fn own_029_the_handles_copy_no_text_of_a_closed_note_and_the_scan_over_them_is_the_scan_and_keep_is_added_at_the_end() {
        let (v, _d, note, id) = asked("chat-questions-handles");
        let dir = v.purge_store().unwrap();
        let before = copied();
        let held = handles(&v);
        // the break: copy the text in the `None` arm of `handles` (a `NoteText::Open(n.text.clone())`) and the window's thread copies the text of every note again
        assert_eq!(copied(), before, "no text of a closed note is copied on the window's thread");
        assert!(held.iter().all(|(_, t)| matches!(t, NoteText::Closed(_))));
        // a thread of its own gets the handles and finds the question that the scan finds, without the answer Keep
        let found = std::thread::spawn(move || scan_handles(&held)).join().unwrap();
        assert_eq!((found.len(), found[0].blocks.clone(), found[0].kept, found[0].anchor.clone()), (1, vec!["MY LINE".to_string()], false, id.clone()));
        keep(&dir, &note, &id, 5).unwrap();
        let mut again = found.clone();
        mark_kept(&mut again, &read(&dir).unwrap());
        // the break: take out `mark_kept` from `scan` and an answer Keep is asked again
        assert!(again[0].kept && scanned(&v, &dir)[0].kept && !found[0].kept);
        // a note that is open is the one copy: its buffer is what is read
        struct Open<'a>(&'a Vault, PathBuf, String);
        impl NoteIo for Open<'_> {
            fn tree(&self) -> std::io::Result<&crate::git::TreeGuard> {
                Ok(crate::git::TreeGuard::shared_test())
            }
            fn vault(&self) -> &Vault {
                self.0
            }
            fn open_text(&self, rel: &Path) -> Option<&str> {
                (rel == self.1).then_some(self.2.as_str())
            }
            fn create(&mut self, _: &Path, _: &str) -> io::Result<PathBuf> {
                unreachable!()
            }
            fn edit(&mut self, _: &Path, _: &dyn Fn(&crate::git::TreeGuard, &str) -> Option<String>) -> io::Result<bool> {
                unreachable!()
            }
            fn save_media(&mut self, _: &Path, _: &str, _: &[u8]) -> io::Result<PathBuf> {
                unreachable!()
            }
            fn forget_undo(&mut self, _: &Path) {}
            fn forget_text(&mut self, _: &[String]) {}
            fn purge_store(&self) -> io::Result<PathBuf> {
                unreachable!()
            }
        }
        let text = v.notes[&note].text.clone();
        let open = Open(&v, note.clone(), text);
        let before = copied();
        let held = handles(&open);
        assert_eq!(copied(), before + 1, "the one open note is copied");
        assert_eq!(held.iter().filter(|(_, t)| matches!(t, NoteText::Open(_))).count(), 1);
    }

    // spec: OWN-016
    #[test]
    fn own_016_the_question_is_read_from_the_note_and_kept_on_this_device_without_a_text() {
        let (mut v, _d, note, id) = asked("chat-questions-record");
        let dir = v.purge_store().unwrap();
        // written before the note was changed, and never a text
        let records = read(&dir).unwrap();
        assert_eq!((records.len(), records[0].anchor.as_str(), records[0].note.as_str()), (1, id.as_str(), crate::vault::rel_to_string(&note).as_str()));
        let raw = std::fs::read_to_string(dir.join("questions.json")).unwrap();
        assert!(!raw.contains("MY LINE") && !raw.contains("Standup"), "{raw}");
        // the notes hold the question, also without a record (a deletion that came from another device)
        let found = scanned(&v, &dir);
        assert_eq!((found.len(), found[0].blocks.clone(), found[0].kept), (1, vec!["MY LINE".to_string()], false));
        std::fs::remove_file(dir.join("questions.json")).unwrap();
        assert_eq!(scanned(&v, &dir).len(), 1);
        // Keep is remembered and is not asked again by itself
        keep(&dir, &note, &id, 5).unwrap();
        assert!(scanned(&v, &dir)[0].kept);
        // a record of a message that has no block any more is dropped, a moved note is found again
        update(&dir, Path::new("Gone.md"), "m-00000000000000ff", 1, |_| {}).unwrap();
        let (records, all) = (read(&dir).unwrap(), scanned(&v, &dir));
        reconcile(&dir, &records, &all).unwrap();
        assert_eq!(read(&dir).unwrap().len(), 1);
        let moved = PathBuf::from("Chat").join("Moved.md");
        v.rename(crate::git::TreeGuard::shared_test(), &note, &moved, false).unwrap();
        let (records, all) = (read(&dir).unwrap(), scanned(&v, &dir));
        reconcile(&dir, &records, &all).unwrap();
        assert_eq!(read(&dir).unwrap()[0].note, crate::vault::rel_to_string(&moved));
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_record_that_cannot_be_read_is_never_replaced_and_a_damaged_one_is_set_aside() {
        let d = test_dir::TestDir::new("chat-questions-file");
        let dir = d.join("purge");
        std::fs::create_dir_all(&dir).unwrap();
        // nothing there: nothing remembered
        assert_eq!(read(&dir).unwrap(), vec![]);
        // a record with a `deleted` in it
        record(&dir, Path::new("Chat/a.md"), "m-0000000000000001", 1).unwrap();
        queue_history_purge(&dir, Path::new("Chat/a.md"), "m-0000000000000001", &[], 1, 2).unwrap();
        // it cannot be read (a folder where the file is): an error, and nothing is written over it
        let file = dir.join("questions.json");
        let good = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(read(&dir).is_err() && record(&dir, Path::new("Chat/b.md"), "m-0000000000000002", 3).is_err());
        assert_eq!(waiting_count(&dir), None, "unreadable is not \"nothing waits\"");
        assert!(file.is_dir());
        std::fs::remove_dir(&file).unwrap();
        // damaged: set aside first, with what it held, and the list starts new
        std::fs::write(&file, b"{ \"records\": [ not json").unwrap();
        assert_eq!(read(&dir).unwrap(), vec![]);
        assert_eq!(damaged(&dir).len(), 1);
        assert_eq!(std::fs::read(&damaged(&dir)[0]).unwrap(), b"{ \"records\": [ not json");
        // (the good file is read as it is)
        std::fs::write(&file, &good).unwrap();
        assert!(read(&dir).unwrap()[0].deleted);
    }

    // spec: OWN-016
    #[test]
    fn own_016_the_question_says_that_delete_also_takes_the_text_out_of_the_earlier_versions() {
        assert!(WHAT_DELETE_DOES.contains("deleted") && WHAT_DELETE_DOES.contains("earlier versions") && WHAT_DELETE_DOES.contains("history") && WHAT_DELETE_DOES.contains("Keep"));
        assert!(!WHAT_DELETE_DOES.contains("not cleaned"));
    }

    // spec: OWN-016
    #[test]
    fn own_016_keep_queues_nothing_for_the_history_and_delete_queues_the_blocks_of_the_message_once() {
        let (v, _d, note, id) = asked("chat-questions-history");
        let dir = v.purge_store().unwrap();
        let flagged = |dir: &Path| crate::git::purge::pending(dir).into_iter().filter(|r| r.blocks_of.is_some()).collect::<Vec<_>>();
        keep(&dir, &note, &id, 1).unwrap();
        assert!(flagged(&dir).is_empty(), "Keep never touches the history");
        queue_history_purge(&dir, &note, &id, &[], 1, 2).unwrap();
        queue_history_purge(&dir, &note, &id, &[], 1, 3).unwrap();
        let queued = flagged(&dir);
        assert_eq!(queued.len(), 1, "once");
        assert_eq!((queued[0].blocks_of.as_deref(), queued[0].note.as_str()), (Some(id.as_str()), crate::vault::rel_to_string(&note).as_str()));
        assert_eq!(waiting_count(&dir), Some(0), "answered, so nothing waits");
    }

    /// The state of a Delete that stopped: the intent written, the note perhaps changed, the copy (a conflict copy of the note) as it is.
    fn interrupted(tag: &str, note_changed: bool) -> (Vault, test_dir::TestDir, PathBuf, String, PathBuf, PathBuf) {
        let (mut v, d, note, id) = asked(tag);
        let dir = v.purge_store().unwrap();
        let q = scanned(&v, &dir).remove(0);
        let copy = note.with_file_name(format!("{} (conflict 2026-12-01 1015).md", note.file_stem().unwrap().to_string_lossy()));
        std::fs::write(v.root.join(&copy), std::fs::read_to_string(v.root.join(&note)).unwrap()).unwrap();
        v.rescan();
        let values: Vec<String> = q.blocks.iter().map(|b| value(b)).collect();
        update(&dir, &note, &id, 1, |r| {
            r.deleting = true;
            r.intent = values.clone();
        })
        .unwrap();
        if note_changed {
            v.edit_note(crate::git::TreeGuard::shared_test(), &note, |t| owned::drop_blocks(t, &id, &q.blocks)).unwrap();
        }
        v.rescan();
        (v, d, note, id, copy, dir)
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_delete_that_stopped_after_the_note_was_changed_is_finished_and_the_history_is_queued() {
        let (mut v, _d, note, id, copy, dir) = interrupted("chat-questions-crash", true);
        let flagged = |dir: &Path| crate::git::purge::pending(dir).into_iter().filter(|r| r.blocks_of.is_some()).count();
        assert_eq!(flagged(&dir), 0, "the crash left nothing queued");
        // the records are kept by a scan (the question is gone from the note, the intent is not)
        let (records, all) = (read(&dir).unwrap(), scanned(&v, &dir));
        reconcile(&dir, &records, &all).unwrap();
        assert!(read(&dir).unwrap()[0].deleting, "the intent stays until it is finished");
        assert!(std::fs::read_to_string(v.root.join(&copy)).unwrap().contains("MY LINE"));
        assert_eq!(finish(&mut v, &dir, 5).unwrap(), 1);
        assert!(!std::fs::read_to_string(v.root.join(&copy)).unwrap().contains("MY LINE"), "the copy is done");
        assert_eq!(flagged(&dir), 1);
        let r = &read(&dir).unwrap()[0];
        assert!(r.deleted && !r.deleting && r.intent.is_empty() && r.anchor == id && r.note == crate::vault::rel_to_string(&note));
        assert_eq!(finish(&mut v, &dir, 6).unwrap(), 0, "a second time finds nothing");
        assert_eq!(flagged(&dir), 1);
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_crashed_delete_that_is_finished_later_queues_the_time_of_the_answer_not_the_time_of_finishing_and_a_second_answer_adds_its_values() {
        let (mut v, _d, note, id, _copy, dir) = interrupted("chat-questions-answered", true);
        update(&dir, &note, &id, 1, |r| r.answered = 100).unwrap();
        assert_eq!(finish(&mut v, &dir, 999).unwrap(), 1);
        let queued: Vec<_> = crate::git::purge::pending(&dir).into_iter().filter(|r| r.blocks_of.is_some()).collect();
        assert_eq!((queued.len(), queued[0].answered), (1, 100));
        // a second answer for the same message: its values join the entry
        queue_history_purge(&dir, &note, &id, &["0123456789abcdef".to_string()], 500, 1000).unwrap();
        let queued: Vec<_> = crate::git::purge::pending(&dir).into_iter().filter(|r| r.blocks_of.is_some()).collect();
        assert_eq!((queued.len(), queued[0].blocks.contains(&"0123456789abcdef".to_string()), queued[0].answered), (1, true, 100));
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_delete_that_stopped_before_the_note_was_changed_asks_again_and_one_that_stopped_after_the_copies_is_finished_by_the_queue() {
        let (mut v, _d, note, _id, copy, dir) = interrupted("chat-questions-crash-early", false);
        assert_eq!(finish(&mut v, &dir, 5).unwrap(), 0, "the blocks are still in the note: nothing is done");
        assert_eq!(scanned(&v, &dir).len(), 1, "the question is asked again");
        assert!(std::fs::read_to_string(v.root.join(&copy)).unwrap().contains("MY LINE"));
        assert!(crate::git::purge::pending(&dir).iter().all(|r| r.blocks_of.is_none()));
        // stopped after the note and the copies, before the queue
        let q = scanned(&v, &dir).remove(0);
        v.edit_note(crate::git::TreeGuard::shared_test(), &note, |t| owned::drop_blocks(t, &q.anchor, &q.blocks)).unwrap();
        v.edit_note(crate::git::TreeGuard::shared_test(), &copy, |t| owned::drop_blocks(t, &q.anchor, &q.blocks)).unwrap();
        v.rescan();
        assert_eq!(finish(&mut v, &dir, 6).unwrap(), 1);
        assert_eq!(crate::git::purge::pending(&dir).iter().filter(|r| r.blocks_of.is_some()).count(), 1);
        // stopped after the queue, before the record said so: the queue is not made twice
        update(&dir, &note, &q.anchor, 7, |r| r.deleted = false).unwrap();
        update(&dir, &note, &q.anchor, 7, |r| r.deleting = true).unwrap();
        assert_eq!(finish(&mut v, &dir, 8).unwrap(), 1);
        assert_eq!(crate::git::purge::pending(&dir).iter().filter(|r| r.blocks_of.is_some()).count(), 1);
    }

    /// The vault as the archive's `NoteIo` that fails the `n`-th `edit` once (the note is the first, its copies follow), to see that a Delete that stops at any step is finished.
    struct Flaky {
        v: Vault,
        fail_at: std::cell::Cell<Option<usize>>,
        edits: std::cell::Cell<usize>,
    }

    impl NoteIo for Flaky {
        fn tree(&self) -> std::io::Result<&crate::git::TreeGuard> {
            Ok(crate::git::TreeGuard::shared_test())
        }
        fn vault(&self) -> &Vault {
            &self.v
        }
        fn open_text(&self, rel: &Path) -> Option<&str> {
            self.v.open_text(rel)
        }
        fn create(&mut self, rel: &Path, text: &str) -> io::Result<PathBuf> {
            self.v.create(rel, text)
        }
        fn edit(&mut self, rel: &Path, f: &dyn Fn(&crate::git::TreeGuard, &str) -> Option<String>) -> io::Result<bool> {
            self.edits.set(self.edits.get() + 1);
            if self.fail_at.get() == Some(self.edits.get()) {
                self.fail_at.set(None);
                return Err(io::Error::other("injected"));
            }
            self.v.edit(rel, f)
        }
        fn save_media(&mut self, dir: &Path, name: &str, data: &[u8]) -> io::Result<PathBuf> {
            self.v.save_media(dir, name, data)
        }
        fn forget_undo(&mut self, rel: &Path) {
            self.v.forget_undo(rel)
        }
        fn forget_text(&mut self, texts: &[String]) {
            self.v.forget_text(texts)
        }
        fn purge_store(&self) -> io::Result<PathBuf> {
            self.v.purge_store()
        }
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_delete_that_fails_at_any_step_is_finished_the_next_time_and_the_history_is_queued_once() {
        let flagged = |dir: &Path| crate::git::purge::pending(dir).into_iter().filter(|r| r.blocks_of.is_some()).count();
        // the step of the note itself, of the copy, and of the queue
        for step in ["note", "copy", "queue"] {
            let (v, _d, note, id) = asked(&format!("chat-questions-flaky-{step}"));
            let dir = v.purge_store().unwrap();
            let q = scanned(&v, &dir).remove(0);
            let copy = note.with_file_name(format!("{} (conflict 2026-12-01 1015).md", note.file_stem().unwrap().to_string_lossy()));
            std::fs::write(v.root.join(&copy), std::fs::read_to_string(v.root.join(&note)).unwrap()).unwrap();
            let mut io = Flaky {
                v,
                fail_at: std::cell::Cell::new(match step {
                    "note" => Some(1),
                    "copy" => Some(2),
                    _ => None,
                }),
                edits: Default::default(),
            };
            if step == "queue" {
                // (the queue of the deletion of the message itself is there already: a folder takes its place, so that the queue cannot be written)
                std::fs::remove_file(dir.join("pending.json")).unwrap();
                std::fs::create_dir(dir.join("pending.json")).unwrap();
            }
            let first = delete(&mut io, &dir, &q, 1);
            assert!(first.is_err(), "{step}: the failure is told");
            assert_eq!(flagged(&dir), 0, "{step}: nothing is queued before every step is done");
            if step == "queue" {
                std::fs::remove_dir(dir.join("pending.json")).unwrap();
            }
            io.v.rescan();
            if step == "note" {
                // the note was not changed: the question is asked again, and answering again works
                assert_eq!(scanned(&io.v, &dir).len(), 1);
                assert_eq!(finish(&mut io, &dir, 2).unwrap(), 0);
                assert_eq!(delete(&mut io, &dir, &q, 3).unwrap(), Deleted::Done);
            } else {
                assert_eq!(finish(&mut io, &dir, 2).unwrap(), 1, "{step}");
            }
            assert_eq!(flagged(&dir), 1, "{step}");
            assert!(!std::fs::read_to_string(io.v.root.join(&copy)).unwrap().contains("MY LINE"), "{step}: the copy is clean");
            assert!(!std::fs::read_to_string(io.v.root.join(&note)).unwrap().contains("MY LINE"), "{step}: the note is clean");
            assert!(read(&dir).unwrap().iter().all(|r| r.anchor != id || (r.deleted && !r.deleting)), "{step}");
        }
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_note_that_was_moved_or_deleted_after_the_crash_is_found_or_does_not_stop_the_purge_and_a_block_written_since_asks_again() {
        let flagged = |dir: &Path| crate::git::purge::pending(dir).into_iter().filter(|r| r.blocks_of.is_some()).count();
        // moved: found by the block id of the message, the record follows it
        let (mut v, _d, note, _id, _copy, dir) = interrupted("chat-questions-moved", true);
        let moved = PathBuf::from("Chat").join("Moved away.md");
        v.rename(crate::git::TreeGuard::shared_test(), &note, &moved, false).unwrap();
        v.rescan();
        assert_eq!(finish(&mut v, &dir, 5).unwrap(), 1);
        assert_eq!(read(&dir).unwrap()[0].note, crate::vault::rel_to_string(&moved));
        assert_eq!(flagged(&dir), 1);
        // gone: the rest is done and the purge is queued all the same
        let (mut v, _d, note, _id, _copy, dir) = interrupted("chat-questions-gone", true);
        std::fs::remove_file(v.root.join(&note)).unwrap();
        v.rescan();
        assert_eq!(finish(&mut v, &dir, 5).unwrap(), 1);
        assert_eq!(flagged(&dir), 1);
        // a block that the person wrote since: it is not finished, it is asked again, and nothing of the history is queued
        let (mut v, _d, note, id, _copy, dir) = interrupted("chat-questions-new-block", true);
        v.edit_note(crate::git::TreeGuard::shared_test(), &note, |t| Some(t.replacen(&format!("^{id}"), &format!("^{id}\n\n{}\nNEW AFTER THE ANSWER\n{}", crate::own::blocks::OPEN, crate::own::blocks::CLOSE), 1))).unwrap();
        v.rescan();
        assert_eq!(finish(&mut v, &dir, 5).unwrap(), 0);
        assert_eq!(flagged(&dir), 0);
        assert!(std::fs::read_to_string(v.root.join(&note)).unwrap().contains("NEW AFTER THE ANSWER"));
    }

    // spec: OWN-016
    #[test]
    fn own_016_delete_takes_out_exactly_the_blocks_that_were_shown_from_the_copies_of_the_note_only_and_does_not_say_the_history_is_clean() {
        let (mut v, _d, note, id) = asked("chat-questions-delete");
        let dir = v.purge_store().unwrap();
        let q = scanned(&v, &dir).remove(0);
        // a copy of the note, as the rule of OWN-019 makes it, and another note that holds the message and has a question of its own
        let note_text = std::fs::read_to_string(v.root.join(&note)).unwrap();
        let copy = note.with_file_name(format!("{} (conflict 2026-12-01 1015).md", note.file_stem().unwrap().to_string_lossy()));
        std::fs::write(v.root.join(&copy), &note_text).unwrap();
        let other = note.with_file_name("Saved by hand.md");
        std::fs::write(v.root.join(&other), &note_text).unwrap();
        v.rescan();
        // the copy has the same block: it is the note's question; the other note is a question of its own
        let found = scanned(&v, &dir);
        assert_eq!(found.iter().map(|f| f.note.clone()).collect::<Vec<_>>(), vec![note.clone(), other.clone()], "{found:?}");
        // a block that changed since it was shown is not removed: it asks again
        let shown = Question { blocks: vec!["MY LINE, but not as it is".into()], ..q.clone() };
        assert_eq!(delete(&mut v, &dir, &shown, 9).unwrap(), Deleted::Changed);
        assert!(std::fs::read_to_string(v.root.join(&note)).unwrap().contains("MY LINE"));
        assert_eq!(delete(&mut v, &dir, &q, 9).unwrap(), Deleted::Done);
        for n in [&note, &copy] {
            let t = std::fs::read_to_string(v.root.join(n)).unwrap();
            assert!(!t.contains("MY LINE") && t.contains("*Message deleted*") && t.contains(&format!("^{id}")), "{}: {t}", n.display());
        }
        assert!(std::fs::read_to_string(v.root.join(&other)).unwrap().contains("MY LINE"), "another note is not touched by this answer");
        // a Delete that failed for a copy after the note was changed is finished by the next one: the note is done already, the copy is cleaned, the answer is Done
        std::fs::write(v.root.join(&copy), &note_text).unwrap();
        assert_eq!(delete(&mut v, &dir, &q, 10).unwrap(), Deleted::Done);
        assert!(!std::fs::read_to_string(v.root.join(&copy)).unwrap().contains("MY LINE"));
        // the history is queued in one place and not said to be clean
        assert!(read(&dir).unwrap().iter().any(|r| r.anchor == id && r.deleted));
        // the note that was not shown is asked about by itself
        assert_eq!(scanned(&v, &dir).len(), 1);
        // a copy whose block differs is a question of its own
        let differs = std::fs::read_to_string(v.root.join(&other)).unwrap().replace("MY LINE", "MY OTHER LINE");
        let third = note.with_file_name(format!("{} (conflict 2026-12-02 1015).md", note.file_stem().unwrap().to_string_lossy()));
        std::fs::write(v.root.join(&third), differs).unwrap();
        v.rescan();
        let found = scanned(&v, &dir);
        assert!(found.iter().any(|f| f.note == third && f.blocks == vec!["MY OTHER LINE".to_string()]), "{found:?}");
    }
}
