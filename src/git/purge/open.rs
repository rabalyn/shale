//! The list of the deletions whose note could not be cleaned yet (CHAT-578, OWN-016), kept **outside the vault**, next to the queue of the purge: the note, the event id and when. Never a
//! text. It is written by the chat archive when a note of a deletion cannot be changed, **and by [`adopt`](super::adopt) for a live note that a rewrite taken in from another device
//! could not clean**, so it lives in the git layer; the retry of it (`chat::archive::open`) is the chat archive's.
//!
//! The file is read like `questions.json`: one that is not there is an empty list, one that cannot be read is an error and nothing is written over it, a damaged one is set aside as
//! `open-deletions.json.broken-N` and the person is told ([`damaged`]).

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
    /// The saved files of the message that stayed because a drive inside the vault was away (CHAT-586), as keys: the retry looks at them again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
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

/// Keep the deletion of `event_id` in the note `rel` until it is cleaned (the same note and event once; the first time stays). True when the entry is **new**: one that was there already
/// may be what a crash left after the change of the note and before the rest was done.
pub fn add(dir: &Path, rel: &Path, event_id: &str, now: i64) -> io::Result<bool> {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let key = names::key(rel);
    let mut all = read(dir)?;
    if all.iter().any(|e| e.note == key && e.event_id == event_id) {
        return Ok(false);
    }
    all.push(Entry { note: key, event_id: event_id.to_string(), time: now, files: vec![] });
    write(dir, all).map(|()| true)
}

/// [`add`] with the saved `files` (keys) that stayed; they are added to an entry that is there already.
pub fn add_with(dir: &Path, rel: &Path, event_id: &str, files: &[String], now: i64) -> io::Result<()> {
    add(dir, rel, event_id, now)?;
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let key = names::key(rel);
    let mut all = read(dir)?;
    let mut changed = false;
    for e in all.iter_mut().filter(|e| e.note == key && e.event_id == event_id) {
        for f in files.iter().filter(|f| !e.files.contains(f)).collect::<Vec<_>>() {
            e.files.push(f.clone());
            changed = true;
        }
    }
    if changed {
        write(dir, all)?;
    }
    Ok(())
}

/// The files that the entry of `event_id` in the note `rel` names.
pub fn files_of(dir: &Path, rel: &Path, event_id: &str) -> io::Result<Vec<String>> {
    let key = names::key(rel);
    Ok(read(dir)?.into_iter().filter(|e| e.note == key && e.event_id == event_id).flat_map(|e| e.files).collect())
}

pub fn remove(dir: &Path, gone: &Entry) -> io::Result<()> {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read(dir)?;
    let before = all.len();
    all.retain(|e| e != gone);
    if all.len() == before {
        return Ok(());
    }
    write(dir, all)
}

/// The deletion of `event_id` in the note `rel` is done: it leaves the list (whatever time it was kept at).
pub fn remove_for(dir: &Path, rel: &Path, event_id: &str) -> io::Result<()> {
    let _lock = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let key = names::key(rel);
    let mut all = read(dir)?;
    let before = all.len();
    all.retain(|e| !(e.note == key && e.event_id == event_id));
    if all.len() == before {
        return Ok(());
    }
    write(dir, all)
}
