//! Taking a deleted chat message out of the git history (CHAT-446…CHAT-449, #828, ADR-0047).
//!
//! A deleted (redacted) message of the chat archive is replaced in every version of its note that any commit
//! holds, and its saved files are dropped from every commit; descendants are rewritten, reflogs expired and the
//! repository collected (`git gc --prune=now`), so no object holds the text any more. What is rewritten is told by a
//! [`Redaction`] (the note, the event id, the files), not by the text: no secret is ever written down for it.
//!
//! - **Local history** (a vault without `.git`: the repository outside the vault, ADR-0028) and commits that never
//!   left the device: rewritten without asking, by [`run`].
//! - **Synced history** (commits a remote has): only with the person's consent for this run ([`Consent::Given`]):
//!   the history is rewritten, a marker ([`MARKER`]) is committed on top and the branch is pushed with
//!   `--force-with-lease` (the one exception to SYNC-012). Another device finds the marker in its next sync
//!   ([`adopt`]): its unsynced commits are rebased onto the rewritten branch, the text is scrubbed from them, the
//!   old objects are collected. A device never loses work of its own.
//!
//! **A message that was deleted earlier and never queued** is looked for once in the whole history, with one question first (CHAT-576, [`earlier`], [`earlier_state`], [`earlier_words`]).
//!
//! **Every version is searched** (CHAT-571): a deleted message is found by its block id in every version of the history, not only in the note at the path it has now (`search`).
//!
//! The rewrite is done with git's plumbing (`rev-list`, `cat-file --batch`, `commit-tree`), commit by commit in
//! topological order: a commit that needs no change and has no changed parent stays as it is.

mod build;
mod control;
pub mod earlier;
pub mod earlier_disk;
pub mod earlier_state;
pub mod earlier_words;
mod local;
mod loose;
mod objects;
pub mod open;
mod recovery;
mod report;
mod search;

use control::check_cancel;
#[cfg(test)]
pub(crate) use control::{on_point, Point, CRASH};
#[cfg(test)]
pub(crate) use local::{TRIES as TRIES_LIMIT, TRIES_MADE};
#[cfg(test)]
pub(crate) use objects::BLOBS_READ;
#[cfg(test)]
pub(crate) use recovery::wait_past;
pub use recovery::{finish_stopped, note_pending, recover, release_note};
use recovery::{guard_staged, head_old, recover_locked, recovery_file, stands, still_there, write_recovery, Recovery};
pub use report::{dismiss as dismiss_report, merge_remains, read as read_report, write as write_report, Reason, Remain};
pub(crate) use search::utf16_views;
#[cfg(test)]
pub(crate) use search::HELD;
#[cfg(all(test, unix))]
pub(crate) use search::{set_limit, PARSED};

use super::history::Repo;
use super::partial::{At, Before, Call};
use super::{ensure_idle, names, Options, Out, TreeGuard, TreeLock, REMOTE};
use crate::busy::Cancel;
use crate::media::MediaFolder;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

/// The marker a synced purge commits (synced like any file of `.shale/`): the rewrites of the history, newest last.
pub const MARKER: &str = ".shale/rewrites.json";

/// What no purge can reach (CHAT-450): said in the question before a rewrite, in the settings and in the user guide.
pub const LIMITS: &str = "Not reached: annotated tags and stashes of the repository (they are not rewritten), the git server's own copies until it collects them, clones and forks of others, devices that are offline or run no Shale, Syncthing or Nextcloud file versions, backups of the computer and of the server, sites and exports already published, other chat clients, and the Matrix server itself. The search of the history finds a message by its block id in notes that are text in UTF-8 or a single-byte encoding: it looks into UTF-16 files (with or without a byte order mark, in either byte order) only for the block id, to say that it cannot clean them, finds no copy of a message that has lost its block id, only counts and says the copies made by hand, and does not look for attachments under an earlier path. It does not change the files that are still in the vault (it says them), and a device that takes in a rewrite does not rewrite the remote's history (it says what that still holds).";

/// The sentence that turns the purge of the synced history on (CHAT-448), typed as the consent of mail is (CHAT-400).
pub const PHRASE: &str = "I agree to rewrite the synced history";

/// The marker keeps this many rewrites.
const KEEP: usize = 20;

/// The git setting (device-local, in the repository's own config) that lists the rewrites this device has taken in.
const APPLIED: &str = "shale.rewriteApplied";

/// What a deleted message leaves to remove: the note, the event, and the files its block linked.
///
/// **A path is a key** (`names::key`, #1483): the vault path with `/` when the name is text (the file format of before), else a NUL and the lowercase hex of its bytes, so a name
/// that is not UTF-8 or holds a line break is kept whole in the queue and in the marker. Made with `names::key`, read with `names::key_bytes` / `names::path_of_key`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct Redaction {
    /// The note of the archive (vault path with `/`, a key: see above).
    pub note: String,
    /// The Matrix event id (`$…`), whose block id `^m-…` is in the note.
    pub event_id: String,
    /// Copies of the note that are scrubbed the same way (in `.trash/`).
    #[serde(default)]
    pub also: Vec<String>,
    /// Files of `z_media/` (and copies in `.trash/`) that belonged to the message: removed from every commit.
    #[serde(default)]
    pub files: Vec<String>,
    /// The block id `m-…` of a message whose **blocks of the person's** (and its check value) are also taken out of the earlier versions of the note, set only when the person
    /// answered Delete to the question about their text below the deleted message (OWN-016). Then `event_id` may be empty (the message's own text is queued by its deletion).
    #[serde(default)]
    pub blocks_of: Option<String>,
    /// The check values of **every block that goes** (never their text): the ones the person answered Delete for, and the older drafts of them that the history holds
    /// (made by [`complete`] on the device of the answer, under the lock, before anything is rewritten, and written into the marker). **Only this list is used**, on every
    /// device: a block goes when its value is in it, whatever the note of that device holds; a block with a value that is not in it is never cut and never "bad".
    /// An older draft that only another device's unsynced commits hold is not in the list (the limit), and no text is lost by that.
    #[serde(default)]
    pub blocks: Vec<String>,
    /// When the person answered Delete (seconds since 1970; the answer's own time, not the time a crashed Delete was finished): an older draft is a block in a commit whose
    /// **author date** is at or before it. With several answers for one message it is the **earliest**: a remark written between two answers is then never taken for a draft
    /// of the later one (it deletes less). 0: not known, and then only the values of the answers go, no draft. The rewrite keeps author dates.
    #[serde(default)]
    pub answered: i64,
    /// The block ids `m-…` of messages that were deleted **earlier** and whose event ids are not known any more (the new search of #1483, CHAT-576): found in the note, whose block holds
    /// the deleted text, never from a marker of the remote. Searched and taken out like the block id of an event (`ids_of`, `redact_note`), in the note `note` and in every earlier version
    /// of the same note. Empty for every other deletion. **A Shale of before this field reads a marker entry that has only it as one that names a note and nothing to look for**
    /// (an unknown field is ignored, `event_id` is empty): it finds nothing and cleans nothing, see CHAT-576.
    #[serde(default)]
    pub block_ids: Vec<String>,
}

impl Redaction {
    /// The same deletion, whatever list of blocks each has made of it (the list grows when a purge completes it).
    pub fn same_as(&self, o: &Redaction) -> bool {
        (&self.note, &self.event_id, &self.also, &self.files, &self.blocks_of, &self.block_ids) == (&o.note, &o.event_id, &o.also, &o.files, &o.blocks_of, &o.block_ids)
    }
}

/// `reds` with the **complete** list of the blocks that go (see [`Redaction::blocks`]), for each deletion that takes blocks out: the values of the blocks the person deleted, and
/// those of every block below the message in any version of the history (the older drafts of the deleted text), without the values of the blocks that the note **and its copies**
/// on disk hold now (what the person wrote after the answer). Made under the lock of the run. `Err` when a note, a copy or a folder cannot be read or the history cannot be
/// scanned: nothing is rewritten and nothing is said to be clean, never an empty answer. **When no note of the vault outside `.trash/` is found that holds the message, it is not
/// known what the person holds: no older draft goes then, only the values of the answer itself** (CHAT-577).
#[cfg(test)]
pub fn complete(repo: &Repo, reds: &[Redaction]) -> Result<Vec<Redaction>, String> {
    complete_held(repo, reds).map(|(reds, _)| reds)
}

/// What the notes on disk hold below the message of a deletion that takes blocks out, as [`held_sets`] found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum HeldNow {
    /// the values of the blocks of the notes that hold the message
    Values(BTreeSet<String>),
    /// no note of the vault outside `.trash/` holds the message: nothing is known of what the person holds (CHAT-577)
    Unknown,
}

/// The block ids of the messages for which no note was found (`HeldNow::Unknown`): the versions that keep a draft for them are said, not called clean.
pub(super) fn unknown_of(reds: &[Redaction], held: &[Option<HeldNow>]) -> BTreeSet<String> {
    reds.iter().zip(held).filter(|(_, h)| **h == Some(HeldNow::Unknown)).filter_map(|(r, _)| r.blocks_of.clone()).collect()
}

/// What the notes on disk hold below the message of each deletion that takes blocks out (`held_values`, OWN-016): the values of the blocks of the note and its copies. A deletion
/// with a note or a copy that this system cannot use is refused as a whole (see `targets`) and has none. [`complete`] reads it, and a purge that builds without the lock reads it
/// again under the lock to see that what it was made from is still true (CHAT-573).
pub(super) fn held_sets(repo: &Repo, reds: &[Redaction]) -> Result<Vec<Option<HeldNow>>, String> {
    reds.iter()
        .map(|r| {
            let Some(anchor) = &r.blocks_of else { return Ok(None) };
            if !unheld_paths(r, |p| note_path(p).is_some()).is_empty() {
                return Ok(None);
            }
            let Some(note) = note_path(&r.note) else { return Ok(None) };
            let also: Vec<PathBuf> = r.also.iter().filter_map(|p| note_path(p)).collect();
            crate::note_rules::held_values(&repo.vault, &note, &also, anchor).map(|held| Some(held.map_or(HeldNow::Unknown, HeldNow::Values)))
        })
        .collect()
}

/// [`complete`] with the values the notes on disk held ([`held_sets`]) when it was made.
pub(super) fn complete_held(repo: &Repo, reds: &[Redaction]) -> Result<(Vec<Redaction>, Vec<Option<HeldNow>>), String> {
    let wants: Vec<&Redaction> = reds.iter().filter(|r| r.blocks_of.is_some()).collect();
    let mut drafts: BTreeMap<usize, BTreeSet<String>> = BTreeMap::new();
    if !wants.is_empty() {
        let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
        let tips = tips(&commit_refs(repo)?);
        if !tips.is_empty() && !t.notes.is_empty() {
            collect_drafts(repo, reds, &t, &tips, &mut drafts)?;
        }
    }
    let held = held_sets(repo, reds)?;
    let done = reds
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mut r = r.clone();
            if let Some(held) = &held[i] {
                // (no note that holds the message: it is not known what the person holds, so no older draft goes, only the values of the answer, CHAT-577)
                let mut all: BTreeSet<String> = match held {
                    HeldNow::Values(held) => drafts.remove(&i).unwrap_or_default().into_iter().filter(|v| !held.contains(v)).collect(),
                    HeldNow::Unknown => BTreeSet::new(),
                };
                all.extend(r.blocks.iter().cloned());
                r.blocks = all.into_iter().collect();
            }
            r
        })
        .collect();
    Ok((done, held))
}

/// The path (bytes) and the blob of a version that the search of the drafts visited.
type DraftKey = (Vec<u8>, String);

/// The values of the blocks below the deleted messages in every version that the search finds (the notes at the paths of the deletions, and the versions elsewhere that are the
/// same notes, CHAT-571), by deletion, for the versions that were made at or before the time of the answer.
fn collect_drafts(repo: &Repo, reds: &[Redaction], t: &Targets, tips: &[String], drafts: &mut BTreeMap<usize, BTreeSet<String>>) -> Result<(), String> {
    let scope = search::scope(repo, t, search::Mode::Own)?;
    let mut values: HashMap<DraftKey, Vec<(usize, Vec<String>)>> = HashMap::new();
    let s = search::scan(repo, t, tips, &scope, &mut |v: &search::Visit<'_>| {
        for d in v.deletions {
            let del = &t.deletions[*d];
            if let Some(anchor) = &del.red.blocks_of {
                values.entry((v.path.to_vec(), v.oid.to_string())).or_default().push((del.index, crate::note_rules::block_values(v.text, anchor)));
            }
        }
    })?;
    // the author date of every commit: a draft is older than the answer, a block of a later commit is a remark written after it (and maybe edited since)
    let mut args = os(&["log", "--format=%H %at"]);
    args.extend(tips.iter().map(OsString::from));
    let dates: HashMap<String, i64> = String::from_utf8_lossy(&repo.ok(&args)?.stdout).lines().filter_map(|l| l.split_once(' ').and_then(|(h, t)| Some((h.to_string(), t.trim().parse().ok()?)))).collect();
    let mut seen: BTreeMap<(&Vec<u8>, &String), i64> = BTreeMap::new();
    for c in &s.commits {
        // the oldest commit that holds a version of a note decides
        let at = dates.get(&c.sha).copied().unwrap_or(i64::MAX);
        for n in &c.notes {
            let e = seen.entry((&n.path, &n.blob)).or_insert(at);
            *e = (*e).min(at);
        }
    }
    for ((path, blob), at) in seen {
        for (i, vals) in values.get(&(path.clone(), blob.clone())).into_iter().flatten() {
            // without the time of the answer there is no draft: only the values of the answers go
            if reds[*i].answered > 0 && at <= reds[*i].answered {
                drafts.entry(*i).or_default().extend(vals.iter().cloned());
            }
        }
    }
    Ok(())
}

impl Redaction {
    fn note_paths(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.note).chain(&self.also)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// the paths of a redaction are input (SEC-032)

/// The parts of a name of a redaction (the bytes of its key, `/` between the parts) when they are plain (SEC-032): not empty, no NUL, no empty part (so relative: a root gives
/// one), no `.` or `..`. A line break is a name like any other; `\` is a separator on Windows and refused there, as is `:` (a drive or a prefix), and a name like that of
/// another system is a name here. On every system the bytes are checked, never a path.
fn plain_parts(b: &[u8]) -> Option<Vec<&[u8]>> {
    if b.is_empty() || b.contains(&0) || (cfg!(windows) && b.iter().any(|c| matches!(c, b'\\' | b':'))) {
        return None;
    }
    let parts: Vec<&[u8]> = b.split(|c| *c == b'/').collect();
    parts.iter().all(|p| !p.is_empty() && *p != b"." && *p != b"..").then_some(parts)
}

/// Do the parts start with the folder `dir` (`/` between its parts)?
fn starts_with_dir(parts: &[&[u8]], dir: &str) -> bool {
    let d: Vec<&str> = dir.split('/').collect();
    parts.len() >= d.len() && parts.iter().zip(&d).all(|(p, q)| *p == q.as_bytes())
}

/// Do the parts lie strictly below the folder `dir`?
fn below_dir(parts: &[&[u8]], dir: &str) -> bool {
    starts_with_dir(parts, dir) && parts.len() > dir.split('/').count()
}

/// The bytes of the path of a note a redaction may change (SEC-032): a Markdown file of the vault, not in `.git/` or `.shale/`. What the history search looks for.
fn note_bytes(p: &str) -> Option<Vec<u8>> {
    let b = names::key_bytes(p)?;
    let ok = plain_parts(&b).is_some_and(|parts| b.len() >= 3 && b[b.len() - 3..].eq_ignore_ascii_case(b".md") && !matches!(parts[0], b".git" | b".shale"));
    ok.then_some(b)
}

/// The bytes of the path of a file a redaction may remove (SEC-032): see [`file_path`].
fn file_bytes(p: &str, media: &MediaFolder, addons: &str) -> Option<Vec<u8>> {
    let b = names::key_bytes(p)?;
    let ok = plain_parts(&b).is_some_and(|parts| {
        let below_addons = !addons.is_empty() && starts_with_dir(&parts, addons);
        parts.len() >= 2 && (below_dir(&parts, &media.dir) || below_dir(&parts, crate::media::folder::DEFAULT_DIR) || parts[0] == crate::vault::TRASH_DIR.as_bytes() || below_addons)
    });
    ok.then_some(b)
}

/// The path of a note a redaction may change (SEC-032): a Markdown file of the vault, not in `.git/` or `.shale/`. `None` for a name this system cannot hold.
pub fn note_path(p: &str) -> Option<PathBuf> {
    names::path_of(&note_bytes(p)?).ok()
}

/// The path of a file a redaction may remove (SEC-032): a file below the media folder of the vault (or the old default
/// one, VAULT-053), the trash or the addons folder `addons` (vault-relative, empty for none; the files of a saved chat are
/// in `<addons>/<chat folder>/data/`, CHAT-444). `None` for a name this system cannot hold.
pub fn file_path(p: &str, media: &MediaFolder, addons: &str) -> Option<PathBuf> {
    names::path_of(&file_bytes(p, media, addons)?).ok()
}

/// The note and copies of a deletion that takes blocks out (`blocks_of`) for which `holds` says no (this system cannot use the path: [`note_path`]); none for any other
/// deletion. One rule for [`targets`] and [`complete`]: such a deletion is refused as a whole, never searched with too little and never completed with too few of the blocks that
/// the person still holds. `holds` is a value so that the rule is tested on a system that holds every name.
fn unheld_paths(r: &Redaction, holds: impl Fn(&str) -> bool) -> Vec<&String> {
    if r.blocks_of.is_none() {
        return vec![];
    }
    r.note_paths().filter(|p| !holds(p)).collect()
}

/// The addons folder of the vault at `vault` as a vault-relative path (what [`file_path`] takes), from its settings; empty when
/// the setting is no usable folder name.
pub fn addons_of(vault: &Path) -> String {
    let settings = crate::publish_rules::rules::read_settings(vault).unwrap_or_default();
    crate::addons::path::check_addons_name(&settings.addons_folder).ok().map(|p| crate::vault::rel_to_string(p.as_path())).unwrap_or_default()
}

/// `rel` (already plain, see [`note_path`], [`file_path`]) below the vault, only when no part of it is a symbolic link
/// and the folder that holds it is inside the vault (SEC-032): what is changed is never reached through a link.
pub fn confined(vault: &Path, rel: &Path) -> Option<PathBuf> {
    let mut at = vault.to_path_buf();
    for c in rel.components() {
        at.push(c);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if m.file_type().is_symlink() => return None,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let abs = vault.join(rel);
    let root = std::fs::canonicalize(vault).ok()?;
    if let Ok(parent) = std::fs::canonicalize(abs.parent()?) {
        if !parent.starts_with(&root) {
            return None;
        }
    }
    Some(abs)
}

// ---------------------------------------------------------------------------------------------------------------
// the queue of what is still to be purged from the history (device-local)

/// The folder of the device-local queue of a vault: `<data folder>/shale/purge/<vault id>`. A vault without an ID
/// gets one (written to `.shale/history-id`): this is for the deletion that has something to queue.
pub fn store_dir(vault: &Path) -> Result<PathBuf, String> {
    let id = super::history::ensure_vault_id(vault)?;
    Ok(queue_dir(&id))
}

/// [`store_dir`] for the window's thread: it does not wait for the lock (PERF-027).
pub fn try_store_dir(vault: &Path) -> Result<PathBuf, String> {
    let id = super::history::try_ensure_vault_id(vault)?;
    Ok(queue_dir(&id))
}

/// [`store_dir`] for a caller that holds the vault's lock.
pub fn store_dir_held(tree: &crate::git::TreeGuard, vault: &Path) -> Result<PathBuf, String> {
    let id = super::history::ensure_vault_id_held(tree, vault)?;
    Ok(queue_dir(&id))
}

/// The queue of a vault that has an ID already; None without one (nothing was ever queued, and opening a vault must
/// not write into it).
pub fn existing_store(vault: &Path) -> Option<PathBuf> {
    super::history::vault_id(vault).map(|id| queue_dir(&id))
}

fn queue_dir(id: &str) -> PathBuf {
    super::history::default_root().with_file_name("purge").join(id)
}

#[derive(Default, Serialize, Deserialize)]
struct Queue {
    redactions: Vec<Redaction>,
    /// Seconds since 1970 of the last run (the batching of CHAT-447).
    #[serde(default)]
    last_run: i64,
}

fn read_queue(dir: &Path) -> Queue {
    crate::fsutil::read(dir.join("pending.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// The queue as a writer needs it (#1407): a file that is not there is an empty queue; one that cannot be read is an **error** and nothing is written over it; one that is damaged
/// is set aside as `pending.json.damaged-N` with what it held (the purges it named may be the only record of text that is still in the history), and the queue starts new.
fn read_queue_to_write(dir: &Path) -> io::Result<Queue> {
    let file = dir.join("pending.json");
    let bytes = match crate::fsutil::read(&file) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Queue::default()),
        Err(e) => return Err(e),
    };
    match serde_json::from_slice(&bytes) {
        Ok(q) => Ok(q),
        Err(_) => {
            let aside = (1..).map(|n| dir.join(format!("pending.json.damaged-{n}"))).find(|p| std::fs::symlink_metadata(p).is_err()).expect("a free name");
            crate::fsutil::rename_noreplace(&file, &aside)?;
            Ok(Queue::default())
        }
    }
}

fn write_queue(dir: &Path, q: &Queue) -> io::Result<()> {
    crate::fsutil::ensure_private_dir(dir)?;
    let bytes = serde_json::to_vec_pretty(q).map_err(io::Error::other)?;
    crate::fsutil::write_atomic(&dir.join("pending.json"), &bytes)
}

/// The one lock of the read-change-write of the queue: the window (a Delete, a deletion that arrives) and the job of the purge (`done`) are two threads of one process.
static QUEUE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Add what `r` says to a queued entry of the same deletion: the values of a second answer for the same message join the first (the union), so do the copies, the files and the
/// block ids that a later look found (a saved file that stayed while a drive was away goes only then, CHAT-586), and the earliest time of an answer stays.
fn join(entry: &mut Redaction, r: &Redaction) {
    for (have, new) in [(&mut entry.blocks, &r.blocks), (&mut entry.also, &r.also), (&mut entry.files, &r.files), (&mut entry.block_ids, &r.block_ids)] {
        for v in new {
            if !have.contains(v) {
                have.push(v.clone());
            }
        }
    }
    entry.answered = match (entry.answered, r.answered) {
        (0, t) | (t, 0) => t,
        (a, b) => a.min(b),
    };
}

/// Remember a deletion until the history is purged of it.
pub fn queue(dir: &Path, r: Redaction) -> io::Result<()> {
    let _lock = QUEUE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut q = read_queue_to_write(dir)?;
    match q.redactions.iter_mut().find(|x| x.note == r.note && x.event_id == r.event_id && x.blocks_of == r.blocks_of) {
        Some(entry) => join(entry, &r),
        None => q.redactions.push(r),
    }
    write_queue(dir, &q)
}

/// Remember that the blocks of the message `anchor` below it in `note` are to be taken out of the history too (the person answered Delete, OWN-016): `blocks` are the values of
/// what was deleted, `answered` the time of the answer. An entry that is queued already for the message gets the values added (a second answer is not lost).
pub fn queue_blocks(dir: &Path, note: &str, anchor: &str, blocks: &[String], answered: i64) -> io::Result<()> {
    queue(dir, Redaction { note: note.to_string(), event_id: String::new(), also: vec![], files: vec![], blocks_of: Some(anchor.to_string()), blocks: blocks.to_vec(), answered, block_ids: vec![] })
}

/// The queue as a reader that must not mistake it for empty needs it (#1407): `Err` with the reason when `pending.json` cannot be read or is damaged (what it names may still be
/// due), an empty list only when there is no file.
pub fn pending_checked(dir: &Path) -> Result<Vec<Redaction>, String> {
    match crate::fsutil::read(dir.join("pending.json")) {
        Ok(b) => serde_json::from_slice::<Queue>(&b).map(|q| q.redactions).map_err(|_| "the queue of deleted messages is damaged".to_string()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(format!("the queue of deleted messages cannot be read: {e}")),
    }
}

/// The files that hold queues that were damaged and set aside (the person is told, once).
pub fn damaged(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("pending.json.damaged-"))).collect()
}

/// The deletions whose purge of the history is still to be done.
#[cfg(test)]
pub fn pending(dir: &Path) -> Vec<Redaction> {
    read_queue(dir).redactions
}

/// The deletions are done (or given up): forget them, and the time of this run.
pub fn done(dir: &Path, gone: &[Redaction], now: i64) -> io::Result<()> {
    let _lock = QUEUE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut q = read_queue_to_write(dir)?;
    // an entry that got values while the run went (a second answer) stays queued: it goes only when every value it holds now was in the list the run started with
    q.redactions.retain(|r| !gone.iter().any(|g| g.same_as(r) && r.blocks.iter().all(|v| g.blocks.contains(v))));
    q.last_run = now;
    write_queue(dir, &q)
}

/// Seconds since 1970 of the last run, 0 for none.
pub fn last_run(dir: &Path) -> i64 {
    read_queue(dir).last_run
}

// ---------------------------------------------------------------------------------------------------------------
// git plumbing

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// Run a command with extra environment and a text on its standard input.
pub(super) fn exec(mut cmd: super::GitCommand, env: &[(&str, String)], input: Option<Vec<u8>>) -> Result<Out, String> {
    #[cfg(test)]
    super::history::GIT_RUNS.with(|c| c.set(c.get() + 1));
    for (k, v) in env {
        cmd.env(k, v);
    }
    if input.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().map_err(|e| format!("git could not be started: {e}"))?;
    let writer = input.and_then(|data| {
        child.stdin.take().map(|mut stdin| {
            std::thread::spawn(move || {
                let _ = stdin.write_all(&data);
            })
        })
    });
    let o = child.wait_with_output().map_err(|e| format!("git failed: {e}"))?;
    if let Some(w) = writer {
        let _ = w.join();
    }
    Ok(Out { ok: o.status.success(), stdout: o.stdout, stderr: String::from_utf8_lossy(&o.stderr).trim().to_string() })
}

/// `exec` that requires success.
fn exec_ok(repo: &Repo, args: &[&str], env: &[(&str, String)], input: Option<Vec<u8>>) -> Result<Out, String> {
    let o = exec(repo.command(&os(args)), env, input)?;
    if o.ok {
        Ok(o)
    } else {
        Err(format!("git {}: {}", args.iter().take(2).copied().collect::<Vec<_>>().join(" "), o.stderr))
    }
}

fn text_of(o: &Out) -> String {
    o.text()
}

/// The refs that hold commits the purge looks at, rewrites, puts back and forgets the reflogs of: the branches, the tags, the remote-tracking branches and the commits that keep a version
/// that only git's staging area held (`refs/shale/staged/<time>`, #1528). **Never `refs/shale/` as a whole**: below it the purge keeps its own temporary refs (`refs/shale/purge/<n>`,
/// `build::TEMP`). A staged ref is no remote-tracking branch: it is never pushed and never makes a history one that a remote has.
pub(super) const REF_PREFIXES: [&str; 4] = ["refs/heads", "refs/tags", "refs/remotes", STAGED];

/// The folder of the refs that keep a version that only the staging area held (#1528).
pub(super) const STAGED: &str = "refs/shale/staged";

/// The commits that refs point at: `(ref, commit)` of the refs in [`REF_PREFIXES`].
fn commit_refs(repo: &Repo) -> Result<Vec<(String, String)>, String> {
    let mut args = os(&["for-each-ref", "--format=%(refname)%09%(objectname)%09%(objecttype)"]);
    args.extend(REF_PREFIXES.iter().map(OsString::from));
    let o = repo.ok(&args)?;
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    Ok(text
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            let (name, sha, kind) = (f.next()?, f.next()?, f.next()?);
            (kind == "commit" && !name.ends_with("/HEAD")).then(|| (name.to_string(), sha.to_string()))
        })
        .collect())
}

/// What is looked for in every commit: the notes (with their deletions) and the files, by the bytes of their names.
struct Targets<'a> {
    notes: BTreeMap<Vec<u8>, Vec<&'a Redaction>>,
    files: BTreeSet<Vec<u8>>,
    /// The paths that cannot be searched (SEC-032, or a key that is none), for a person to read, each once.
    refused: Vec<String>,
    /// The deletions that have a note to search, what the search by block id needs of each (CHAT-571).
    deletions: Vec<Deletion<'a>>,
    /// The block ids of the messages for which no note was found: a version that keeps an older draft for them is counted, not called clean (CHAT-577).
    unknown: BTreeSet<String>,
}

/// One deletion as the search by block id sees it.
struct Deletion<'a> {
    /// its place in the list the targets were made from
    index: usize,
    red: &'a Redaction,
    /// the block ids of its message (one for its event, one for the message of the blocks below it)
    ids: Vec<String>,
    /// the bytes of the paths of its note and copies that can be used
    paths: Vec<Vec<u8>>,
    /// the names of those notes as a link writes them (the file name without `.md`), the notes a quote of the message links to
    stems: Vec<String>,
}

/// Is `s` a block id as the archive writes it: `m-` and 16 lowercase hex digits? (A marker of another device is input: nothing else is looked for.)
fn is_block_id(s: &str) -> bool {
    s.strip_prefix("m-").is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// The block ids of the message of a deletion: the one its event id has in a note, the ones it names itself (`block_ids`, only those that are block ids: a marker of another device is
/// input) and the one of the message whose blocks go (CHAT-571, CHAT-576).
fn ids_of(r: &Redaction) -> Vec<String> {
    let mut ids: Vec<String> = vec![];
    if !r.event_id.is_empty() {
        ids.extend(crate::note_rules::block_id(&r.event_id));
    }
    for id in r.block_ids.iter().filter(|i| is_block_id(i)) {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    if let Some(a) = r.blocks_of.as_ref().filter(|a| is_block_id(a)) {
        if !ids.contains(a) {
            ids.push(a.clone());
        }
    }
    ids
}

/// The name of a note as a link to it writes it: its file name without the extension (`.md`), when that is text.
fn stem_of(path: &[u8]) -> Option<String> {
    let name = path.rsplit(|c| *c == b'/').next()?;
    String::from_utf8(name.get(..name.len().checked_sub(3)?)?.to_vec()).ok().filter(|s| !s.is_empty())
}

fn targets<'a>(reds: &'a [Redaction], media: &MediaFolder, addons: &str) -> Targets<'a> {
    let mut t = Targets { notes: BTreeMap::new(), files: BTreeSet::new(), refused: vec![], deletions: vec![], unknown: BTreeSet::new() };
    for (index, r) in reds.iter().enumerate() {
        // a deletion that takes blocks out needs every copy of its note on disk to know what the person still holds: with one that cannot be used it is refused as a whole
        let unheld = unheld_paths(r, |p| note_path(p).is_some());
        if !unheld.is_empty() {
            t.refused.extend(unheld.iter().map(|p| names::show_key(p)));
            continue;
        }
        let mut paths: Vec<Vec<u8>> = vec![];
        for p in r.note_paths() {
            match note_bytes(p) {
                Some(b) => {
                    t.notes.entry(b.clone()).or_default().push(r);
                    paths.push(b);
                }
                None => t.refused.push(names::show_key(p)),
            }
        }
        for p in &r.files {
            match file_bytes(p, media, addons) {
                Some(b) => {
                    t.files.insert(b);
                }
                None => t.refused.push(names::show_key(p)),
            }
        }
        if !paths.is_empty() {
            let mut stems: Vec<String> = paths.iter().filter_map(|p| stem_of(p)).collect();
            stems.sort();
            stems.dedup();
            t.deletions.push(Deletion { index, red: r, ids: ids_of(r), paths, stems });
        }
    }
    t.refused.sort();
    t.refused.dedup();
    t
}

/// One commit and what it holds of the targets.
struct Seen {
    sha: String,
    parents: Vec<String>,
    /// the target notes the commit has
    notes: Vec<NoteAt>,
    /// (the bytes of the path of) the target files the commit has
    files: Vec<Vec<u8>>,
}

/// A target note in one commit: its path (bytes), its blob, and the mode of its entry (a rewrite keeps it).
struct NoteAt {
    path: Vec<u8>,
    blob: String,
    mode: String,
}

struct Scan {
    commits: Vec<Seen>,
    /// The earlier versions of the notes that hold a message whose blocks are to go and that cannot be cleaned of it for sure: `(note, how many versions)`.
    unclear: Vec<(String, usize)>,
    /// (path, blob) → the blob with the deletions made, for the blobs that change
    fixed: Fixed,
    /// What holds the block id of a deleted message and is not cleaned (CHAT-571).
    remains: Vec<Remain>,
    /// The changed versions that decide whether a rewrite of the remote is believed (`really_rewritten`): at a path of the deletions, plain UTF-8 without a byte order mark.
    decisive: HashSet<(Vec<u8>, String)>,
    /// The blobs of the files of the deletions that the commits hold: (path, blob).
    file_blobs: BTreeSet<(Vec<u8>, String)>,
    /// (the place of the deletion in the list the targets were made from, block id) of the messages whose text a version that changes shows (CHAT-576).
    touched: BTreeSet<(usize, String)>,
    /// How many versions of notes the search looked at (every note of every commit, each blob once per path): the number the result of a new search says (CHAT-576).
    looked: usize,
    /// The paths of the notes in which only a quote of a message changes (CHAT-576).
    quoting: BTreeSet<Vec<u8>>,
}

/// (path, old blob) → the id of the new blob of a changed version (empty when the search wrote nothing).
type Fixed = HashMap<(Vec<u8>, String), String>;

fn fix_key(path: &[u8], blob: &str) -> (Vec<u8>, String) {
    (path.to_vec(), blob.to_string())
}

impl Seen {
    fn bad(&self, scan_fixed: &Fixed) -> bool {
        !self.files.is_empty() || self.notes.iter().any(|n| scan_fixed.contains_key(&fix_key(&n.path, &n.blob)))
    }
}

/// `(commit, parents)` of every commit reachable from `tips`, parents first.
fn list_commits(repo: &Repo, tips: &[String]) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut args = os(&["rev-list", "--topo-order", "--reverse", "--parents"]);
    args.extend(tips.iter().map(OsString::from));
    let listing = String::from_utf8_lossy(&repo.ok(&args)?.stdout).into_owned();
    objects::parse_rev_list(&listing)
}

/// [`search::scan`] for this device's own queue (CHAT-571): every commit reachable from `tips` with what it holds of the targets and what the deletions make of it.
fn scan(repo: &Repo, t: &Targets, tips: &[String]) -> Result<Scan, String> {
    let scope = search::scope(repo, t, search::Mode::Own)?;
    search::scan(repo, t, tips, &scope, &mut |_: &search::Visit<'_>| {})
}

/// What the deletion `r` makes of an earlier version of a note: the text of the message (its own deletion), and when the person answered Delete, the blocks below the message
/// and its check value (`owned::redact_history`; a version that is not understood, with a foreign or damaged line, is left as it is).
fn redact_note(text: &str, r: &Redaction) -> Option<String> {
    let mut now = text.to_string();
    if !r.event_id.is_empty() {
        if let Some(next) = crate::note_rules::redact(&now, &r.event_id) {
            now = next;
        }
    }
    if let Some(anchor) = &r.blocks_of {
        if let Some(next) = crate::note_rules::redact_blocks(&now, anchor, &r.blocks) {
            now = next;
        }
    }
    for id in r.block_ids.iter().filter(|i| is_block_id(i)) {
        if let Some(next) = crate::note_rules::redact_block_id(&now, id) {
            now = next;
        }
    }
    (now != text).then_some(now)
}

/// What a purge would touch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assessment {
    /// Commits that hold text or files of a deleted message.
    pub commits: usize,
    /// At least one of them is on a remote (a remote-tracking branch has it).
    pub pushed: bool,
    /// The branch that would be pushed.
    pub branch: String,
    /// Where it would be pushed (the address, without passwords).
    pub remote: Option<String>,
    /// The commit the remote has for the branch now: the push is only made while the remote still has this one.
    pub tip: Option<String>,
    /// The earlier versions of notes that hold a deleted message whose blocks are to go and cannot be cleaned of it for sure (a foreign, damaged or cut check line): `(note,
    /// how many versions)`. They are not rewritten, and they are no reason to rewrite (`commits` does not count them), so another device that checks the rewrite agrees.
    pub unclear: Vec<(String, usize)>,
    /// What holds the block id of a deleted message and is not cleaned (CHAT-571): the note, how many versions, why. Said, and never "clean".
    pub remains: Vec<Remain>,
    /// The digest of what the search found (the messages, the versions that change and the first commits that hold them): what a run for an asked set holds against what it was asked
    /// about (CHAT-576, [`earlier::digest`]).
    pub digest: String,
}

fn tips(refs: &[(String, String)]) -> Vec<String> {
    let mut seen = HashSet::new();
    refs.iter().filter(|(_, s)| seen.insert(s.clone())).map(|(_, s)| s.clone()).collect()
}

/// Look through the history for what the deletions left.
pub fn assess(repo: &Repo, reds: &[Redaction]) -> Result<Assessment, String> {
    // the consent is asked for what the complete list finds, not for the answer's own values alone (a draft may be the only thing a remote holds)
    let (done, held) = complete_held(repo, reds)?;
    assess_completed(repo, &done, &unknown_of(&done, &held))
}

/// [`assess`] for deletions whose list is complete already (`run` made it under its lock); `unknown`: the messages for which no note was found ([`unknown_of`]).
fn assess_completed(repo: &Repo, reds: &[Redaction], unknown: &BTreeSet<String>) -> Result<Assessment, String> {
    let mut t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    t.unknown = unknown.clone();
    let refs = commit_refs(repo)?;
    let s = scan(repo, &t, &tips(&refs))?;
    let bad: Vec<&Seen> = s.commits.iter().filter(|c| c.bad(&s.fixed)).collect();
    let branch = if repo.git_dir.is_none() { repo.run(&os(&["symbolic-ref", "--quiet", "--short", "HEAD"]))?.text() } else { String::new() };
    let mut pushed = false;
    let mut tip = None;
    if repo.git_dir.is_none() && !bad.is_empty() {
        let remote_tips: Vec<String> = refs.iter().filter(|(n, _)| n.starts_with("refs/remotes/")).map(|(_, s)| s.clone()).collect();
        if !remote_tips.is_empty() {
            let mut args = os(&["rev-list"]);
            args.extend(remote_tips.iter().map(OsString::from));
            let reachable: HashSet<String> = String::from_utf8_lossy(&repo.ok(&args)?.stdout).lines().map(String::from).collect();
            pushed = bad.iter().any(|c| reachable.contains(&c.sha));
        }
        tip = refs.iter().find(|(n, _)| *n == format!("refs/remotes/{REMOTE}/{branch}")).map(|(_, s)| s.clone());
    }
    Ok(Assessment { commits: bad.len(), pushed, branch, remote: super::remote_url(&repo.git, &repo.vault).map(|u| super::hide_passwords(&u)), tip, unclear: s.unclear.clone(), remains: s.remains.clone(), digest: earlier::digest(&t, &s) })
}

/// The refs as they were before a rewrite, to put them back.
#[derive(Debug)]
pub struct Rewritten {
    pub old_refs: Vec<(String, String)>,
    /// Commits made new.
    pub commits: usize,
    /// What holds the block id of a deleted message and was not cleaned (CHAT-571).
    pub remains: Vec<Remain>,
    /// The blobs that held the text and are replaced or removed (id, the name of the note or file as a person reads it), for the check after the collection (CHAT-573).
    pub blobs: Vec<(String, String)>,
}

struct Meta {
    author: [String; 3],
    committer: [String; 3],
    message: Vec<u8>,
}

/// `Name <mail> 1700000000 +0100` → name, mail, date.
fn person(line: &str) -> [String; 3] {
    let (who, date) = line.rsplit_once('>').unwrap_or((line, ""));
    let (name, mail) = who.split_once(" <").unwrap_or((who, ""));
    [name.to_string(), mail.to_string(), date.trim().to_string()]
}

fn meta_of(repo: &Repo, sha: &str) -> Result<Meta, String> {
    let raw = exec_ok(repo, &["cat-file", "commit", sha], &[], None)?.stdout;
    let at = raw.windows(2).position(|w| w == b"\n\n").unwrap_or(raw.len().saturating_sub(1));
    let head = String::from_utf8_lossy(&raw[..at]).into_owned();
    let message = raw.get(at + 2..).unwrap_or(&[]).to_vec();
    let line = |key: &str| head.lines().find_map(|l| l.strip_prefix(key)).map(person).unwrap_or_default();
    Ok(Meta { author: line("author "), committer: line("committer "), message })
}

/// Rewrite every ref so that no commit holds the text or the files of the deletions. Nothing is changed when no
/// commit does. The refs are moved at the end; the old ones are returned for [`restore`].
pub fn rewrite(repo: &Repo, reds: &[Redaction]) -> Result<Rewritten, String> {
    rewrite_in(repo, reds, None, None)
}

/// [`rewrite`] with what the search knows of the deletions' notes given (`adopt` makes it before anything of the remote is merged) and the commits of the remote, which are
/// never rewritten (the two histories would part again); None: this device's own queue.
fn rewrite_in(repo: &Repo, reds: &[Redaction], adopt: Option<(&search::Scope, &HashSet<String>)>, only: Option<&str>) -> Result<Rewritten, String> {
    let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let mut refs = commit_refs(repo)?;
    // (`only`: the refs below this folder: what `adopt` cleans when no branch needs a change, the staged refs)
    refs.retain(|(name, _)| only.is_none_or(|prefix| name.starts_with(prefix)));
    let own;
    let frozen = adopt.map(|a| a.1);
    let scope = match adopt.map(|a| a.0) {
        Some(s) => s,
        None => {
            own = search::scope(repo, &t, search::Mode::Own)?;
            &own
        }
    };
    let s = search::scan_with(repo, &t, &tips(&refs), scope, &mut |_: &search::Visit<'_>| {}, true)?;
    let built = build::build(repo, s, &refs, frozen, &HashMap::new(), "")?;
    if built.map.is_empty() {
        return Ok(Rewritten { old_refs: vec![], commits: 0, remains: built.remains, blobs: vec![] });
    }
    // a version that only the staging area holds is the person's: nothing moves (the index is made to follow the branch below)
    guard_staged(repo, None, stands::NOTHING_MOVED)?;
    // all refs in one transaction: a ref that moved meanwhile moves none (CHAT-573)
    let moves = built.moves();
    let step: Vec<(&str, &str, Option<&str>)> = moves.iter().map(|(name, old, new)| (name.as_str(), new.as_str(), Some(old.as_str()))).collect();
    build::move_refs(repo, &step)?;
    let old_refs = moves.into_iter().map(|(name, old, _)| (name, old)).collect();
    // the index follows the branch (the working tree stays as it is)
    let _ = repo.run(&os(&["reset", "--quiet"]));
    Ok(Rewritten { old_refs, commits: built.made, remains: built.remains, blobs: built.old_blobs })
}

/// Put the refs back as they were before [`rewrite`].
pub fn restore(repo: &Repo, done: &Rewritten) -> Result<(), String> {
    guard_staged(repo, head_old(repo, &done.old_refs).as_deref(), stands::STAY)?;
    // one transaction: all refs go back or none
    let step: Vec<(&str, &str, Option<&str>)> = done.old_refs.iter().map(|(name, old)| (name.as_str(), old.as_str(), None)).collect();
    build::move_refs(repo, &step)?;
    let _ = repo.run(&os(&["reset", "--quiet"]));
    Ok(())
}

/// Forget the old commits: the reflogs of the branches, the remote-tracking branches, the tags, the staged refs and `HEAD` expired, leftovers of operations
/// removed, the repository collected. **Nothing else of the repository is touched** (#1383): the stashes live in the reflog
/// of `refs/stash`, so `reflog expire --all` and a collection with the default reflog expiry would drop them; the reflogs of
/// other refs stay as they are. A stash whose commits still hold the deleted text keeps those objects alive: see [`stashes_holding`].
pub fn collect(repo: &Repo, done: &Rewritten) -> Result<(), String> {
    let names: Vec<String> = done.old_refs.iter().map(|(n, _)| n.clone()).collect();
    forget_old(repo, &names)?;
    gc(repo, "now")
}

/// The reflogs of the branches, the remote-tracking branches, the tags, the staged refs and `HEAD` (and of `names`, but never `refs/stash`) expired, and `ORIG_HEAD`, `FETCH_HEAD` and `MERGE_HEAD` removed:
/// what still names an old commit, short of the repository's own collection.
pub(super) fn forget_old(repo: &Repo, names: &[String]) -> Result<(), String> {
    // the refs that were rewritten, every branch, remote-tracking branch, tag and staged ref (a fetch moved one of them past an old commit: its reflog
    // still names it) and `HEAD`; never `refs/stash`
    let mut list = os(&["for-each-ref", "--format=%(refname)"]);
    list.extend(REF_PREFIXES.iter().map(OsString::from));
    let all = repo.ok(&list)?;
    let mut names: Vec<String> = String::from_utf8_lossy(&all.stdout).lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).chain(names.iter().filter(|n| *n != "refs/stash").cloned()).collect();
    names.push("HEAD".into());
    names.sort();
    names.dedup();
    // (only refs that have a reflog: a newer git ends `reflog expire` with an error at the first ref that has none, as most tags and staged refs have none, and expires nothing after it)
    let mut expire = os(&["reflog", "expire", "--expire=now", "--expire-unreachable=now"]);
    let mut any = false;
    for n in &names {
        if repo.run(&os(&["reflog", "exists", n.as_str()]))?.ok {
            expire.push(OsString::from(n));
            any = true;
        }
    }
    if any {
        repo.ok(&expire)?;
    }
    for r in ["ORIG_HEAD", "FETCH_HEAD", "MERGE_HEAD"] {
        let _ = repo.run(&os(&["update-ref", "-d", r]));
    }
    Ok(())
}

/// `git gc` that takes what no ref reaches and is not newer than `prune` (`now`, or `@<seconds>`), with the settings of [`collect`]: the reflogs are not touched by it.
pub(super) fn gc(repo: &Repo, prune: &str) -> Result<(), String> {
    repo.ok(&os(&["-c", "gc.reflogExpire=never", "-c", "gc.reflogExpireUnreachable=never", "gc", &format!("--prune={prune}"), "--quiet"])).map(|_| ())
}

/// How many stashes of the repository still hold text or files of the deletions in their own commits or in the history they
/// hang on (a stash is not rewritten, CHAT-450). Zero without stashes.
pub fn stashes_holding(repo: &Repo, reds: &[Redaction]) -> Result<usize, String> {
    let list = repo.run(&os(&["reflog", "show", "--format=%H", "refs/stash"]))?;
    if !list.ok {
        return Ok(0);
    }
    let stashes: Vec<String> = list.text().lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect();
    if stashes.is_empty() {
        return Ok(0);
    }
    let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let s = scan(repo, &t, &stashes)?;
    let bad: HashSet<&str> = s.commits.iter().filter(|c| c.bad(&s.fixed)).map(|c| c.sha.as_str()).collect();
    if bad.is_empty() {
        return Ok(0);
    }
    let mut n = 0;
    for stash in &stashes {
        let reach = repo.ok(&os(&["rev-list", stash.as_str()]))?;
        if String::from_utf8_lossy(&reach.stdout).lines().any(|c| bad.contains(c)) {
            n += 1;
        }
    }
    Ok(n)
}

// ---------------------------------------------------------------------------------------------------------------
// one run

/// Whether a run may rewrite what a remote has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Consent {
    /// Nothing is pushed.
    No,
    /// The person was shown the assessment and said yes: push with a lease on this remote commit.
    Given { tip: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// No commit holds anything of the deletions.
    Clean,
    /// No commit holds anything that can be taken out, but earlier versions of notes could not be read for sure and may still hold the text of a deleted message: `(note,
    /// how many versions)`.
    Unclear(Vec<(String, usize)>),
    /// The commits were rewritten here (and on the remote when `pushed`).
    /// `stashes`: stashes of the repository that still hold the deleted text or files (git does not let a rewrite reach them, CHAT-450).
    /// `note`: why the note of the tip taken in could not be kept after the push (the purge is done and stays; the next sync does not believe the old note, SYNC-128).
    /// `unclear`: versions that were left as they are because they could not be read for sure (see [`Assessment::unclear`]).
    Purged { commits: usize, pushed: bool, stashes: usize, unclear: Vec<(String, usize)>, note: Option<String> },
    /// The rewrite was made, but a fresh look at **every** ref finds `left` commits that still hold what was to go: the deletions stay queued, and it is said.
    Incomplete { left: usize },
    /// A remote has commits with it, and there is no consent for this run: nothing was changed.
    NeedsConsent(Assessment),
    /// All that could be done was done (`rest`: what the run found, [`Outcome::Clean`], [`Outcome::Unclear`] or [`Outcome::Purged`]), but some path of the deletions cannot be
    /// searched (SEC-032: a folder that is no media folder any more, a name this system cannot hold, a key that is none): `paths`, as a person reads them, and/or some version
    /// that holds the block id of a deleted message was not cleaned: `remains` (CHAT-571). Such a run is never said to be clean. Its deletions are finished: they leave the queue
    /// with a lasting report (`write_report`), which the caller writes first (CHAT-447, CHAT-563).
    Left { paths: Vec<String>, remains: Vec<Remain>, rest: Box<Outcome> },
    /// The job was asked to stop while it searched or built (CHAT-573): nothing was changed, the deletions stay queued.
    Stopped,
    /// The vault's own history is done (`rest`), but the versions of held-back files on this computer could not be cleaned (`why`, SYNC-249): the deletions stay queued.
    HeldLeft { rest: Box<Outcome>, why: String },
}

/// Purge the history of the deletions: what no remote has is rewritten at once, what a remote has only with consent.
/// The long parts of a run of a local history are made without the tree lock; the lock is held to check and move the refs, and for the whole run of a synced history (never during a
/// sync). `Err` leaves the repository as it was, or as a recovery note says (CHAT-573).
/// A path that cannot be used and a version that holds a block id and is not cleaned are not forgotten: they are said in the outcome ([`Outcome::Left`]), after everything else
/// that can be done was done.
#[cfg(any(test, feature = "bench"))]
pub fn run(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], consent: &Consent) -> Result<Outcome, String> {
    run_with(repo, opts, tree, reds, consent, &Cancel::default())
}

/// [`run`] that stops when `cancel` says so, while it searches and builds (CHAT-573): [`Outcome::Stopped`], nothing changed (a stop while the
/// second history, of held-back files, is searched comes after the vault's own history is done; the next run finds that one clean).
pub fn run_with(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], consent: &Consent, cancel: &Cancel) -> Result<Outcome, String> {
    run_checked(repo, opts, tree, reds, consent, cancel, None)
}

/// [`run_with`] for a set that a person was asked about (CHAT-576): the run holds `expect` against what it finds, before it searches again and **under the lock, before the refs move**
/// (`local::check`), so that nothing slips in between the question and the yes. A set that is not the one that was asked about is [`earlier::Asking::Different`]: nothing was changed,
/// no queue entry was made, no temporary ref is left.
pub fn run_asked(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], consent: &Consent, cancel: &Cancel, expect: &earlier::Expect<'_>) -> Result<earlier::Asking, String> {
    match run_checked(repo, opts, tree, reds, consent, cancel, Some(expect)) {
        Err(e) if e == control::DIFFERS => Ok(earlier::Asking::Different),
        other => other.map(earlier::Asking::Ran),
    }
}

fn run_checked(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], consent: &Consent, cancel: &Cancel, expect: Option<&earlier::Expect<'_>>) -> Result<Outcome, String> {
    let (out, mut remains) = match run_usable(repo, opts, tree, reds, consent, cancel, expect) {
        Err(e) if e == control::STOPPED => return Ok(Outcome::Stopped),
        other => other?,
    };
    // (what the vault's own history came to is not lost when the second one fails: it may have been pushed already)
    let out = match held_too(repo, opts, tree, reds, cancel, out.clone(), &mut remains) {
        Ok(both) => both,
        Err(e) if e == control::STOPPED => return Ok(Outcome::Stopped),
        Err(why) => return Ok(Outcome::HeldLeft { rest: Box::new(out), why }),
    };
    let refused = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault)).refused;
    if (refused.is_empty() && remains.is_empty()) || !matches!(out, Outcome::Clean | Outcome::Unclear(_) | Outcome::Purged { .. }) {
        return Ok(out);
    }
    Ok(Outcome::Left { paths: refused, remains, rest: Box::new(out) })
}

/// The store of held-back files (SYNC-249) loses the same as the vault's own history, and so does what lies in the vault's own repository outside of every history (CHAT-590). Neither has a
/// remote, so they need no consent.
fn held_too(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], cancel: &Cancel, out: Outcome, remains: &mut Vec<Remain>) -> Result<Outcome, String> {
    // (a run that waits for consent changes nothing; the one with it cleans both)
    if matches!(out, Outcome::NeedsConsent(_)) {
        return Ok(out);
    }
    let held = super::history::held::find(repo);
    // (before the store is cleaned: it says what the files of the deletions were, also to the run after one that was cut off here)
    if repo.git_dir.is_none() {
        // (a history that was rewritten already is never said to be stopped with nothing changed)
        let _watch = matches!(out, Outcome::Clean).then(|| control::watch(cancel));
        merge_remains(remains, &loose::sweep(repo, held.as_ref(), tree, reds)?);
    }
    let Some(held) = held else { return Ok(out) };
    let (there, more) = run_usable(&held, opts, tree, reds, &Consent::No, cancel, None)?;
    merge_remains(remains, &more);
    Ok(both(out, there))
}

/// What the two histories of a vault came to, as one.
fn both(own: Outcome, held: Outcome) -> Outcome {
    match (own, held) {
        (Outcome::Incomplete { left: a }, Outcome::Incomplete { left: b }) => Outcome::Incomplete { left: a + b },
        (left @ Outcome::Incomplete { .. }, _) => left,
        (_, left @ Outcome::Incomplete { .. }) => left,
        (Outcome::Purged { commits, pushed, stashes, mut unclear, note }, Outcome::Purged { commits: more, unclear: also, .. }) => {
            unclear.extend(also);
            Outcome::Purged { commits: commits + more, pushed, stashes, unclear, note }
        }
        (Outcome::Purged { commits, pushed, stashes, mut unclear, note }, Outcome::Unclear(also)) | (Outcome::Unclear(also), Outcome::Purged { commits, pushed, stashes, mut unclear, note }) => {
            unclear.extend(also);
            Outcome::Purged { commits, pushed, stashes, unclear, note }
        }
        (Outcome::Unclear(mut a), Outcome::Unclear(b)) => {
            a.extend(b);
            Outcome::Unclear(a)
        }
        (Outcome::Clean, held) => held,
        (own, _) => own,
    }
}

/// [`held_too`] for a rewrite that another device made: the versions kept on this computer only lose the text too, before the marker is taken in (SYNC-249).
fn adopt_held(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], adopted: &mut Adopted) -> Result<(), String> {
    let Some(held) = super::history::held::find(repo) else { return Ok(()) };
    let (_, more) = run_usable(&held, opts, tree, reds, &Consent::No, &Cancel::default(), None)?;
    merge_remains(&mut adopted.remains, &more);
    Ok(())
}

/// What a run found, and the remains of its last look at the history.
fn run_usable(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], consent: &Consent, cancel: &Cancel, expect: Option<&earlier::Expect<'_>>) -> Result<(Outcome, Vec<Remain>), String> {
    if repo.git_dir.as_ref().is_some_and(|g| !g.join("HEAD").exists()) {
        return Ok((Outcome::Clean, vec![])); // a local history that was never made holds nothing
    }
    let _watch = control::watch(cancel);
    // what a stopped run left is finished before anything is searched, and the temporary refs of a stop during the building are taken away (CHAT-573)
    let carried = finish_stopped(repo, tree)?;
    build::clear_temp(repo)?;
    let (out, mut remains) = decide(repo, opts, tree, reds, consent, expect)?;
    merge_remains(&mut remains, &carried);
    Ok((out, remains))
}

/// The look at the history, and the way of the run: nothing to do, a local history (without the lock for the long parts), or a synced one (with the person's consent).
fn decide(repo: &Repo, opts: &Options, tree: &TreeLock, reds: &[Redaction], consent: &Consent, expect: Option<&earlier::Expect<'_>>) -> Result<(Outcome, Vec<Remain>), String> {
    // the complete list of the blocks that go is made before anything is rewritten (it goes into the marker); a note that cannot be read stops the run
    let refs = commit_refs(repo)?;
    let (completed, held) = complete_held(repo, reds)?;
    control::at(control::Point::Listed)?;
    let a = assess_completed(repo, &completed, &unknown_of(&completed, &held))?;
    // a set that is not the one that was asked about changes nothing (CHAT-576)
    if let Some(e) = expect {
        e.agrees(&a.digest)?;
    }
    if a.commits == 0 {
        return Ok((if a.unclear.is_empty() { Outcome::Clean } else { Outcome::Unclear(a.unclear) }, a.remains));
    }
    // before the work is done for nothing: a version that only the staging area holds stops the run (it is looked at again under the lock)
    guard_staged(repo, None, stands::NOTHING_MOVED)?;
    if !a.pushed {
        return local::run(repo, tree, reds, Some(local::First { refs, reds: completed, held, a }), None, expect);
    }
    let Consent::Given { tip } = consent else { return Ok((Outcome::NeedsConsent(a), vec![])) };
    // the lock is held to the end of a synced purge, and it cannot be stopped
    control::unwatch();
    let Some(guard) = tree.hold_for(Duration::from_secs(60)) else { return Err("the vault's files are in use".into()) };
    let refs = commit_refs(repo)?;
    let (completed, held) = complete_held(repo, reds)?;
    let branch = if repo.git_dir.is_none() { ensure_idle(&repo.git, &repo.vault)? } else { String::new() };
    guard_staged(repo, None, stands::NOTHING_MOVED)?;
    let a = assess_completed(repo, &completed, &unknown_of(&completed, &held))?;
    // under the lock again (CHAT-576): the set is the one that was asked about, and its messages are still there
    if let Some(e) = expect {
        e.agrees(&a.digest)?;
        if !e.still()? {
            return Err(control::DIFFERS.into());
        }
    }
    if a.commits == 0 {
        return Ok((if a.unclear.is_empty() { Outcome::Clean } else { Outcome::Unclear(a.unclear) }, a.remains));
    }
    if !a.pushed {
        // no remote has the commits any more: the local purge, with the lock held throughout
        return local::run(repo, tree, reds, Some(local::First { refs, reds: completed, held, a }), Some(guard), expect);
    }
    let unclear = a.unclear.clone();
    let (commits, stashes, note, kept) = synced(repo, opts, &completed, &branch, tip)?;
    let after = assess_completed(repo, &completed, &unknown_of(&completed, &held))?;
    let left = after.commits;
    drop(guard);
    let mut remains = with_in_vault(after.remains, &a.remains);
    merge_remains(&mut remains, &kept);
    Ok((if left > 0 { Outcome::Incomplete { left } } else { Outcome::Purged { commits, pushed: true, stashes, unclear, note } }, remains))
}

/// The remains of the last look with the files that were still in the vault when the search began: after a rewrite a quote preview that is cleaned is not matched any more, so the
/// search of the new history cannot say that its file is still in the vault.
fn with_in_vault(mut after: Vec<Remain>, before: &[Remain]) -> Vec<Remain> {
    let kept: Vec<Remain> = before.iter().filter(|r| r.reason == Reason::InVault).cloned().collect();
    merge_remains(&mut after, &kept);
    after
}

fn synced(repo: &Repo, opts: &Options, reds: &[Redaction], branch: &str, tip: &str) -> Result<(usize, usize, Option<String>, Vec<Remain>), String> {
    if !repo.run(&os(&["merge-base", "--is-ancestor", tip, "HEAD"]))?.ok {
        return Err("this device has not taken in what the remote has yet; sync first, then purge again".into());
    }
    // a note of the refs as they are, on disk before anything moves: a crash is rolled back by `recover` (CHAT-448)
    let file = recovery_file(repo)?;
    let mut note = Recovery { refs: commit_refs(repo)?, ..Default::default() };
    write_recovery(&file, &note)?;
    let rewritten = match rewrite(repo, reds) {
        Ok(r) => r,
        Err(e) => {
            return Err(match recover_locked(repo) {
                Ok(_) => e,
                Err(u) => format!("{e} (and the refs could not be put back: {u}; the next sync tries again)"),
            });
        }
    };
    let marker = repo.vault.join(MARKER);
    let before = crate::fsutil::read(&marker).ok();
    let id = crate::random::random_hex(8);
    let attempt = (|| -> Result<(), String> {
        // where the refs stand now, written down: `recover` puts a ref back only while it is there (#1381); a failure goes the way of every
        // other failure of this closure, the refs are put back
        let now = commit_refs(repo)?;
        note.moved = rewritten.old_refs.iter().filter_map(|(n, _)| now.iter().find(|(m, _)| m == n).cloned()).collect();
        // what a stop after the push needs to finish forward: the id of the rewrite, the branch, and the old blobs that held the text (CHAT-448, CHAT-573)
        note.id = Some(id.clone());
        note.branch = Some(branch.to_string());
        note.blobs = rewritten.blobs.clone();
        write_recovery(&file, &note)?;
        let mut m: Marker = before.as_deref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
        m.rewrites.push(Entry { id: id.clone(), time: now_secs(), redactions: reds.to_vec() });
        let skip = m.rewrites.len().saturating_sub(KEEP);
        m.rewrites.drain(..skip);
        if let Some(d) = marker.parent() {
            crate::vault::write_path(&repo.vault, d).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        crate::fsutil::write_atomic_in(&repo.vault, &marker, &serde_json::to_vec_pretty(&m).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let spec = format!(":(literal){MARKER}");
        repo.ok(&os(&["add", "--", &spec]))?;
        let mut c = repo.identity()?;
        let msg = opts.message("Removed deleted chat messages from the history", super::history::Reason::Sync);
        c.extend(os(&["-c", "commit.gpgsign=false", "commit", "--quiet", "--no-verify", "-m", &msg, "--only", "--", &spec]));
        repo.ok(&c)?;
        note.marker = Some(repo.ok(&os(&["rev-parse", "HEAD"]))?.text());
        write_recovery(&file, &note)?;
        #[cfg(test)]
        if tests_crash::take() {
            return Err(tests_crash::MESSAGE.into());
        }
        let lease = format!("--force-with-lease=refs/heads/{branch}:{tip}");
        let spec = format!("refs/heads/{branch}:refs/heads/{branch}");
        let push = super::transfer::push(&repo.git, &repo.vault, &[lease.as_ref()], spec.as_ref())?;
        if push.ok {
            Ok(())
        } else {
            Err(format!("git push: {}", push.stderr))
        }
    })();
    #[cfg(test)]
    if attempt.as_ref().is_err_and(|e| e == tests_crash::MESSAGE) {
        return Err(tests_crash::MESSAGE.into()); // the process "died": nothing is cleaned up
    }
    if attempt.is_ok() {
        // tests: the program ends here, with the push on the remote and nothing finished
        control::at(control::Point::Pushed)?;
    }
    if let Err(e) = attempt {
        // every undo is checked (SYNC-123): what failed to go back is said, and the note for `recover` stays then
        let mut failed: Vec<String> = vec![];
        match restore(repo, &rewritten) {
            Ok(()) => {
                if let Err(u) = std::fs::remove_file(&file) {
                    failed.push(format!("the note of the rewrite could not be removed: {u}"));
                }
            }
            Err(u) => failed.push(format!("the branches could not be put back: {u}")),
        }
        let marker_back = match before {
            Some(b) => crate::fsutil::write_atomic_in(&repo.vault, &marker, &b),
            None => match std::fs::remove_file(&marker) {
                Err(u) if u.kind() != io::ErrorKind::NotFound => Err(u),
                _ => Ok(()),
            },
        };
        if let Err(u) = marker_back {
            failed.push(format!("the marker file could not be put back: {u}"));
        }
        if failed.is_empty() {
            return Err(format!("{e} (nothing was changed: the history is as it was; the remote is as it is)"));
        }
        return Err(format!("{e} (NOT undone completely: {}; the next sync tries to put the branches back)", failed.join("; ")));
    }
    // the rewritten tip is on the remote and is this device's: the note of the tip taken in moves on to it (the tip before the rewrite is no ancestor of it)
    // (the tip the push moved, not HEAD). The purge is done and is not rolled back when the note cannot be kept: the person is told, and the next sync does not believe the old note
    // (the marker commit of the note, never the remote-tracking branch: a fetch may have moved that past commits this device has not taken in). First the note of the tip, then the
    // record that the rewrite is applied, as a run that was cut off does it
    let notice = match &note.marker {
        Some(marker) => super::taken_in::moved_on(&repo.git, &repo.vault, branch, marker, true).err(),
        None => Some("the commit of the marker is not known".to_string()),
    };
    let _ = repo.run(&os(&["config", "--add", APPLIED, &id]));
    collect(repo, &rewritten)?;
    // what git still keeps of the old versions (a stash, an annotated tag, a pack that is kept) is said
    let kept = recovery::kept_remains(&still_there(repo, &rewritten.blobs)?);
    // the note goes last: a stop before this point is finished forward by the next run or sync (the push is on the remote); old versions that are kept stay in it until the report has them
    recovery::settle_note(repo, &file, &mut note, &kept)?;
    Ok((rewritten.commits, stashes_holding(repo, reds)?, notice, kept))
}

/// A synced rewrite that was interrupted (the program ended after the refs moved and before the push was settled) is
/// rolled back: the refs go back to what they were, the marker file is put as the branch has it. Nothing is pushed;
/// the deletions are still queued, so the person is asked again before any push. (When the push had gone through, [`recover`] does not call this: it finishes the rewrite
/// forward, CHAT-448.) True when it rolled back.
fn recover_synced(repo: &Repo, file: &Path, note: Recovery) -> Result<bool, String> {
    // #1381: a ref goes back only while it stands where the purge left it (the rewritten branch, or the marker commit on top
    // of it); a snapshot or a commit made since stays on the branch. A note from the instant before the refs moved has
    // neither: nothing can have been made yet.
    let early = note.moved.is_empty() && note.marker.is_none();
    let mut skipped = false;
    let mut back: Vec<(&str, &str, Option<String>)> = vec![];
    for (name, old) in &note.refs {
        let cur = repo.run(&os(&["rev-parse", "--verify", "--quiet", name]))?;
        let cur = cur.ok.then(|| cur.text());
        if cur.as_deref() == Some(old.as_str()) {
            continue;
        }
        let left_by_us = early || cur.as_ref().is_some_and(|c| note.marker.as_ref() == Some(c) || note.moved.iter().any(|(n, v)| n == name && v == c));
        if left_by_us {
            back.push((name.as_str(), old.as_str(), cur));
        } else {
            skipped = true;
        }
    }
    guard_staged(repo, head_old(repo, &note.refs).as_deref(), stands::STAY)?;
    // one transaction: the refs that go back go back together, each only while it stands where it was seen
    let step: Vec<(&str, &str, Option<&str>)> = back.iter().map(|(n, o, c)| (*n, *o, c.as_deref())).collect();
    build::move_refs(repo, &step)?;
    let _ = repo.run(&os(&["reset", "--quiet"]));
    if !skipped {
        let at_head = repo.run(&os(&["cat-file", "-e", &format!("HEAD:{MARKER}")]))?.ok;
        if at_head {
            repo.ok(&os(&["checkout", "--quiet", "HEAD", "--", MARKER]))?;
        } else {
            let _ = std::fs::remove_file(repo.vault.join(MARKER));
        }
    }
    let _ = std::fs::remove_file(file);
    Ok(true)
}

/// Tests: make a synced rewrite end as if the program had died after the commit of the marker.
#[cfg(test)]
pub(crate) mod tests_crash {
    use std::cell::Cell;
    pub const MESSAGE: &str = "the test's crash";
    thread_local!(static CRASH: Cell<bool> = const { Cell::new(false) });
    pub fn arm() {
        CRASH.with(|c| c.set(true));
    }
    pub fn take() -> bool {
        CRASH.with(|c| c.replace(false))
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// ---------------------------------------------------------------------------------------------------------------
// the other devices

#[derive(Default, Serialize, Deserialize)]
struct Marker {
    rewrites: Vec<Entry>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    id: String,
    time: i64,
    redactions: Vec<Redaction>,
}

/// The text of the notes and the files of the deletions are taken out of the working tree. A path that is not a note
/// of the vault or a file below the media folder, `.trash/` or the addons folder (SEC-032), or that goes through a symbolic link, is skipped.
#[cfg(test)]
pub fn scrub_tree(tree: &crate::git::TreeGuard, vault: &Path, reds: &[Redaction]) -> io::Result<()> {
    scrub_tree_report(tree, vault, reds, &mut vec![], &mut vec![], &crate::vault::FailedTexts::default())
}

/// [`scrub_tree`] that also says which notes it could not clean (CHAT-571): a note that cannot be read as text, cannot be written back in its encoding or starts with two byte
/// order marks, and holds the block id of the message, is left as it is and is added to `remains`.
pub fn scrub_tree_report(tree: &crate::git::TreeGuard, vault: &Path, reds: &[Redaction], remains: &mut Vec<Remain>, retry: &mut Vec<(PathBuf, String)>, failed: &crate::vault::FailedTexts) -> io::Result<()> {
    let media = MediaFolder::load(vault);
    let addons = addons_of(vault);
    for r in reds {
        for p in r.note_paths() {
            let Some(rel) = note_path(p).filter(|rel| confined(vault, rel).is_some()) else { continue };
            scrub_note(tree, vault, rel, r, &mut Untouched { remains: &mut *remains, retry: &mut *retry }, failed)?;
        }
        for f in &r.files {
            let Some(abs) = file_path(f, &media, &addons).and_then(|rel| confined(vault, &rel)) else { continue };
            if !std::fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
                continue;
            }
            match std::fs::remove_file(&abs) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Where [`scrub_tree_report`] puts what it could not clean: the lines of the report, and the live notes and events that are tried again.
struct Untouched<'a> {
    remains: &'a mut Vec<Remain>,
    retry: &'a mut Vec<(PathBuf, String)>,
}

/// The note `rel` (and every conflict copy that a replace of it made) without the text of the deletion `r`. The blocks of the list go from the notes on disk too, the copies
/// included (they would come back into the history with the next commit); a block that is not in the list stays, wherever it is. The note is replaced only if it still
/// holds the bytes that were read (`vault::replace_file_bytes`, #1432): another program that saved it in between keeps its text, the note is read again and the new text
/// is redacted, at most `NOTE_TRIES` times in all; then it is an error (`adopt` stops before it commits or rebases anything, and the next sync takes the rewrite in
/// again: the marker is not applied yet). A third version that the replace kept as a conflict copy may hold the deleted text as well: it is scrubbed the same way. A note
/// that is gone is fine; one that cannot be read as text, cannot be written back in its encoding or starts with two byte order marks is left as it is and said (`remains`); any
/// other error is one. A note in a single-byte encoding or with a byte order mark is cleaned and written back the way it was (#1479, CHAT-571).
fn scrub_note(tree: &crate::git::TreeGuard, vault: &Path, rel: PathBuf, r: &Redaction, left: &mut Untouched, failed: &crate::vault::FailedTexts) -> io::Result<()> {
    let mut todo = vec![rel];
    while let Some(rel) = todo.pop() {
        if !scrub_once(tree, vault, &rel, r, &mut todo, left, failed)? {
            return Err(io::Error::other(format!("“{}” was changed by another program again and again while the deleted text was taken out; it may still be in it", rel.display())));
        }
    }
    Ok(())
}

/// The tries of [`scrub_note`] for one file: true when the file is settled, false when every try found it saved again. A conflict copy that a replace made goes to `todo`.
fn scrub_once(tree: &crate::git::TreeGuard, vault: &Path, rel: &Path, r: &Redaction, todo: &mut Vec<PathBuf>, left: &mut Untouched, failed: &crate::vault::FailedTexts) -> io::Result<bool> {
    for _ in 0..crate::vault::NOTE_TRIES {
        let bytes = match crate::fsutil::read(vault.join(rel)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(e) => return Err(e),
        };
        let Some(new) = scrubbed(&bytes, rel, r, left, failed) else { return Ok(true) };
        match crate::vault::replace_file_bytes(tree, vault, rel, &bytes, &new) {
            Ok(crate::vault::BytesWrite::Written) => return Ok(true),
            Ok(crate::vault::BytesWrite::Changed { copy }) => todo.extend(copy),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(e) => return Err(e),
        }
    }
    Ok(false)
}

/// The bytes of a file of the working tree with the deletion `r` taken out, in the encoding the file has (`decode_note`, `encode_note`: a byte order mark and a single-byte set stay). None
/// when nothing changes, or when the file cannot be cleaned and holds the block id of the message (then it is added to `remains` with the reason).
fn scrubbed(bytes: &[u8], rel: &Path, r: &Redaction, untouched: &mut Untouched, failed: &crate::vault::FailedTexts) -> Option<Vec<u8>> {
    // (the id as UTF-8, or as UTF-16 when the file starts with a byte order mark of UTF-16: such a file cannot be read and is said, CHAT-571)
    let holds_id = ids_of(r).iter().any(|id| crate::vault::bytes_may_hold(bytes, id));
    let mut left = |reason: Reason| {
        if holds_id {
            merge_remains(untouched.remains, &[Remain { note: rel.display().to_string(), versions: 1, reason }]);
            // a live note of the vault that holds the message of an event is tried again by this device (the list of the open deletions, written by `adopt` before the marker is recorded as taken
            // in): not a copy in the trash, and not a deletion that only takes the blocks of the person's out (it names no event: it stays in the report)
            if !r.event_id.is_empty() && !rel.starts_with(crate::vault::TRASH_DIR) {
                untouched.retry.push((rel.to_path_buf(), r.event_id.clone()));
            }
        }
        None
    };
    if bytes.starts_with(&search::TWO_MARKS) {
        return left(Reason::TwoMarks);
    }
    let Ok((text, form)) = crate::vault::decode_note(bytes.to_vec()) else { return left(Reason::Undecodable) };
    // a text that Shale's own reading failed on (DATA-034) is not written, and a parser that fails here is that too: it is said (`ReadFailed`) and the file is as it was; `adopt` puts the
    // note in the list of the open deletions, which the retry of the window works off (`chat/archive/open.rs`)
    let new = match crate::vault::guarded(&text, || redact_note(&text, r)) {
        Ok(new) => new?,
        Err(_) => return left(Reason::ReadFailed),
    };
    if failed.holds(&text) {
        return left(Reason::ReadFailed);
    }
    match crate::vault::encode_note(&new, form) {
        Ok(b) => Some(b.into_owned()),
        Err(_) => left(Reason::Unencodable),
    }
}

/// Did the remote's history really lose what the marker names (SEC-033)? Its branch must not be a plain continuation of
/// what this device saw before the fetch (a rewrite makes new commits), and no commit of it may still hold the notes'
/// text or the files of the redactions.
fn really_rewritten(repo: &Repo, t: &Targets, scope: &search::Scope, before: Option<&str>, theirs: &str) -> Result<(bool, Vec<Remain>), String> {
    // SEC-033, unchanged: a plain continuation of what this device had is no rewrite, whatever its own commits hold. `before` is the tip this device last
    // finished taking in (the note of `git::taken_in`), so a try that failed after the fetch does not turn the new tip into a "continuation".
    if before.is_some_and(|b| repo.run(&os(&["merge-base", "--is-ancestor", b, theirs])).is_ok_and(|o| o.ok)) {
        return Ok((false, vec![]));
    }
    // #1483: a marker none of whose paths can be used names nothing that could be looked for: an empty search would find nothing and believe it
    if t.notes.is_empty() && t.files.is_empty() && !t.refused.is_empty() {
        return Ok((false, vec![]));
    }
    let s = search::scan(repo, t, &[theirs.to_string()], scope, &mut |_: &search::Visit<'_>| {})?;
    // what decides is what decided before the search of every version (CHAT-571): the files, and the versions at the paths the marker names that are plain UTF-8 without a
    // byte order mark. Whatever else the search finds in the remote's history does not decide: an older Shale or a device that knows less leaves such versions, and the
    // marker is believed all the same. They are counted and said.
    let decides = |c: &Seen| !c.files.is_empty() || c.notes.iter().any(|n| s.decisive.contains(&fix_key(&n.path, &n.blob)));
    let mut left: BTreeMap<Vec<u8>, BTreeSet<String>> = BTreeMap::new();
    for n in s.commits.iter().flat_map(|c| &c.notes) {
        let key = fix_key(&n.path, &n.blob);
        if s.fixed.contains_key(&key) && !s.decisive.contains(&key) {
            left.entry(n.path.clone()).or_default().insert(n.blob.clone());
        }
    }
    let mut remains = s.remains.clone();
    let in_remote: Vec<Remain> = left.into_iter().map(|(p, b)| Remain { note: String::from_utf8_lossy(&p).into_owned(), versions: b.len(), reason: Reason::InRemote }).collect();
    merge_remains(&mut remains, &in_remote);
    Ok((!s.commits.iter().any(decides), remains))
}

/// A sync found the remote's `theirs`: if a device rewrote the history since this one last took it in (the marker
/// [`MARKER`] names a rewrite this device has not applied), take the rewrite in. The text is scrubbed from the files
/// first; if the histories diverged, the unsynced commits are rebased onto the rewritten branch (when that is not
/// possible, the history is only scrubbed and the sync's normal merge follows, #1378) and scrubbed; then the old objects are collected.
/// `before` is the remote's commit before the fetch; an ignored file of the device that the rewritten branch has too is
/// kept as a conflict copy first and listed in `adopted.kept` (SYNC-121); `adopted.stashes` counts the stashes that still hold
/// the deleted text (SYNC-125). True when a rewrite was taken in.
pub fn adopt(repo: &Repo, opts: &Options, tree: &TreeLock, before: Option<&str>, theirs: &str, adopted: &mut Adopted) -> Result<bool, String> {
    let marker = repo.run(&os(&["show", &format!("{theirs}:{MARKER}")]))?;
    if !marker.ok {
        return Ok(false);
    }
    let Ok(m) = serde_json::from_slice::<Marker>(&marker.stdout) else { return Ok(false) };
    let applied: Vec<String> = repo.run(&os(&["config", "--get-all", APPLIED]))?.text().lines().map(String::from).collect();
    let fresh: Vec<&Entry> = m.rewrites.iter().filter(|e| !applied.contains(&e.id)).collect();
    if fresh.is_empty() {
        return Ok(false);
    }
    let reds: Vec<Redaction> = fresh.iter().flat_map(|e| e.redactions.iter().cloned()).collect();
    // what the search knows of the notes of the deletions comes from this device's own history, **before** anything of the remote is merged (CHAT-571)
    let t = targets(&reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let scope = search::scope(repo, &t, search::Mode::Adopt)?;
    // a marker is only believed when the remote's history really lost what it names (SEC-033)
    let (real, theirs_remains) = really_rewritten(repo, &t, &scope, before, theirs)?;
    if !real {
        return Ok(false);
    }
    // SYNC-143: before a file is scrubbed, a commit made or a ref moved: two names that this disk takes as one stop the rewrite, nothing is changed
    super::same_name::refuse_adopt(&repo.git, &repo.vault, theirs)?;
    // the commits of the remote are never rewritten here: they are the remote's, and a commit with another id would part the two histories again
    let frozen: HashSet<String> = list_commits(repo, &[theirs.to_string()])?.into_iter().map(|(sha, _)| sha).collect();
    adopt_held(repo, opts, tree, &reds, adopted)?;
    let tree = tree.hold();
    // adopt commits everything first (`add -A`), which would replace a version that only the staging area holds: it stops instead, and the sync says why
    guard_staged(repo, None, stands::NOTHING_MOVED)?;
    let ident = repo.identity()?;
    let mut retry: Vec<(PathBuf, String)> = vec![];
    scrub_tree_report(&tree, &repo.vault, &reds, &mut adopted.remains, &mut retry, &opts.failed).map_err(|e| format!("could not take the deleted messages out of the files: {e}"))?;
    // every live note that was left (it cannot be read as text, its encoding cannot hold the cleaned text, two marks, or Shale's own reading failed on it) is kept in the list of the open deletions,
    // for each event of the marker, **before the marker is recorded as taken in**: when the list cannot be written the sync ends with an error and the marker is not recorded (it is taken in
    // again by the next sync). A read error of a note that is not NotFound ends `scrub_tree_report` with an error above, it is not passed over.
    if !retry.is_empty() {
        let store = store_dir_held(&tree, &repo.vault)?;
        let now = now_secs();
        for (rel, event_id) in &retry {
            open::add(&store, rel, event_id, now).map_err(|e| format!("a note that could not be cleaned could not be kept in the list of the open deletions ({e}): the marker is not recorded as taken in"))?;
        }
    }
    let head = repo.run(&os(&["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]))?;
    let diverged = head.ok && !repo.run(&os(&["merge-base", "--is-ancestor", &head.text(), theirs]))?.ok;
    let rewritten: Rewritten = if diverged {
        // everything of this device is committed first (what is held back too), so a rebase has a clean tree
        let commit_all = |why: &str| -> Result<(), String> {
            super::settle_hidden_names(&tree, &repo.vault, &|rel| super::tracks_below(&repo.git, &repo.vault, rel))?;
            let mut add = os(&["add", "-A", "--"]);
            add.extend(super::WHOLE_VAULT.iter().map(OsString::from));
            add.extend(super::temp_excludes().into_iter().map(OsString::from));
            repo.ok(&add)?;
            super::drives::check_staged(&repo.git, &repo.vault)?;
            if !repo.ok(&os(&["diff", "--cached", "--name-only", "-z"]))?.stdout.is_empty() {
                let mut c = ident.clone();
                c.extend(os(&["commit", "--quiet", "--no-verify", "-m", &opts.message(why, super::history::Reason::Sync)]));
                repo.ok(&c)?;
            }
            Ok(())
        };
        commit_all(&format!("Sync from {}: before taking in the rewritten history", opts.host))?;
        adopted.kept.extend(super::incoming::new_pairs(&super::incoming::keep_clashing(&repo.git, &repo.vault, &opts.stamp, theirs)?));
        let local_commits = match before {
            Some(b) if repo.run(&os(&["merge-base", "--is-ancestor", b, "HEAD"]))?.ok => repo.ok(&os(&["rev-list", "--count", &format!("{b}..HEAD")]))?.text().parse::<usize>().unwrap_or(0),
            _ => usize::MAX,
        };
        if local_commits == 0 {
            // SYNC-126: what another program wrote since the commit above is kept as a copy; the reset puts the commit's text over it
            adopted.kept.extend(super::incoming::keep_edited(&repo.git, &repo.vault, &opts.stamp)?);
            // SYNC-200: the same note as for the rebase below: a reset that cannot write every file is put right before anything is committed
            let note = rebase_note(repo)?;
            write_json(&note, &RebaseNote::look(repo, theirs, Call::Exact)?)?;
            if let Err(e) = repo.ok(&os(&["reset", "--hard", "--quiet", theirs])) {
                adopted.shelved.extend(put_right(repo, &tree, &opts.stamp).map_err(|back| format!("{e} ({back})"))?.shelved);
                return Err(e);
            }
            let _ = std::fs::remove_file(&note);
        } else if let Some(b) = before.filter(|_| local_commits != usize::MAX) {
            let mut a = ident.clone();
            a.extend(os(&["rebase", "--quiet", "--onto", theirs, b]));
            // SYNC-124: a note of our own, so a rebase that is cut off is recognised and undone by the next sync (`recover_rebase`)
            let note = rebase_note(repo)?;
            write_json(&note, &RebaseNote::look(repo, theirs, Call::Rebase)?)?;
            let done = repo.run(&a)?;
            if !done.ok {
                // the undo is checked: a rewrite never runs in the middle of a rebase. A rebase that failed before it started (it could not write the files it goes to)
                // has nothing to abort, but it may have changed files
                let undo = repo.run(&os(&["rebase", "--abort"]))?;
                if !undo.ok && ["rebase-merge", "rebase-apply"].iter().any(|d| repo.ok(&os(&["rev-parse", "--git-path", d])).is_ok_and(|o| repo.vault.join(o.text()).exists())) {
                    return Err(format!("git could not undo a rebase of the sync ({}); the next sync tries again", undo.stderr));
                }
                adopted.shelved.extend(put_right(repo, &tree, &opts.stamp)?.shelved);
            }
            let _ = std::fs::remove_file(&note);
        }
        // #1378 (CHAT-449): with no common past (`before` is None) or commits that cannot be replayed, nothing is reset and
        // nothing is committed on top of the remote's branch (that recorded every file of the others as deleted): the
        // device's own history is only scrubbed of the text, here, so the merge that follows cannot bring it back, and
        // the normal merge of the sync (conflict copies, no lost side) takes the rest in.
        rewrite_in(repo, &reds, Some((&scope, &frozen)), None)?
    } else {
        // no branch needs a change (this device's own history is part of the remote's), but a ref that keeps a staged version may hang on commits that hold the text: it is cleaned by the
        // same local rewrite, and never moved to the remote's commits (#1528)
        rewrite_in(repo, &reds, Some((&scope, &frozen)), Some(STAGED))?
    };
    // what the search of the remote's history left, and what the rewrite's search of this device's own left
    merge_remains(&mut adopted.remains, &theirs_remains);
    merge_remains(&mut adopted.remains, &rewritten.remains);
    adopted.refused = t.refused.clone();
    for e in &fresh {
        repo.ok(&os(&["config", "--add", APPLIED, &e.id]))?;
    }
    if diverged || rewritten.commits > 0 {
        collect(repo, &rewritten)?;
    }
    adopted.stashes = stashes_holding(repo, &reds)?;
    Ok(true)
}

/// The refs a rebase of `adopt` started from, in the git folder while it runs (SYNC-124).
#[derive(Serialize, Deserialize)]
struct RebaseNote {
    orig: String,
    onto: String,
    /// What was seen before git wrote the files (SYNC-200). A note of an older Shale has none.
    #[serde(default)]
    before: Before,
}

impl RebaseNote {
    fn look(repo: &Repo, onto: &str, call: Call) -> Result<RebaseNote, String> {
        let orig = repo.ok(&os(&["rev-parse", "HEAD"]))?.text();
        let before = Before::look(&repo.git, &repo.vault, &orig, onto, call)?;
        Ok(RebaseNote { orig, onto: onto.to_string(), before })
    }
}

/// The note that `adopt` writes before its reset, for the tests of SYNC-200.
#[cfg(test)]
pub(crate) fn note_a_reset(repo: &Repo, onto: &str) -> Result<(), String> {
    write_json(&rebase_note(repo)?, &RebaseNote::look(repo, onto, Call::Exact)?)
}

/// The note that `adopt` writes before its rebase, for the tests of SYNC-200.
#[cfg(test)]
pub(crate) fn note_a_rebase(repo: &Repo, onto: &str) -> Result<(), String> {
    write_json(&rebase_note(repo)?, &RebaseNote::look(repo, onto, Call::Rebase)?)
}

/// What a rebase or reset of the note changed is put back (`HEAD` stands where it started); the note goes only when all is right.
fn put_right(repo: &Repo, tree: &TreeGuard, stamp: &str) -> Result<super::incoming::Saved, String> {
    let path = rebase_note(repo)?;
    let bytes = crate::fsutil::read(&path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let mut note = serde_json::from_slice::<RebaseNote>(&bytes).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    let mut saved = super::incoming::Saved::default();
    if repo.ok(&os(&["rev-parse", "HEAD"]))?.text() == note.orig {
        if let Err(e) = note.before.put_back(tree, &At { git: &repo.git, vault: &repo.vault, ours: &note.orig, stamp }, (&[], &[]), &mut saved) {
            write_json(&path, &note)?;
            return Err(saved.told(e));
        }
    }
    let _ = std::fs::remove_file(&path);
    Ok(saved)
}

/// Whether a rebase of git is going in the repository.
fn rebasing(repo: &Repo) -> Result<bool, String> {
    for d in ["rebase-merge", "rebase-apply"] {
        if repo.vault.join(repo.ok(&os(&["rev-parse", "--git-path", d]))?.text()).exists() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// [`put_right`] for a caller that holds the tree lock and runs without a sync (the history snapshot, SYNC-200): only when a note is left and no rebase is going.
pub(crate) fn unstarted(repo: &Repo, tree: &TreeGuard, stamp: &str) -> Result<super::incoming::Saved, String> {
    if !rebase_note(repo)?.exists() || rebasing(repo)? {
        return Ok(Default::default());
    }
    put_right(repo, tree, stamp)
}

fn rebase_note(repo: &Repo) -> Result<PathBuf, String> {
    Ok(repo.vault.join(repo.ok(&os(&["rev-parse", "--git-path", super::REBASE_NOTE]))?.text()))
}

fn write_json(path: &Path, note: &RebaseNote) -> Result<(), String> {
    crate::fsutil::write_atomic(path, &serde_json::to_vec(note).map_err(|e| e.to_string())?).map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// A purge or a rebase that was cut off left its note: [`recover`] or [`recover_rebase`] may write files (PERF-086). A note that cannot be looked for counts as there.
pub fn left_over(repo: &Repo) -> Result<bool, String> {
    Ok(note_pending(repo) || rebase_note(repo)?.try_exists().unwrap_or(true))
}

/// A rebase of `adopt` that was cut off (the program ended in the middle of it) is undone: what the person may have written since is kept first
/// (`incoming::save_edits`: copies on disk, text with markers in the git folder, all checked), then the tree goes back to the commit the rebase
/// started from and the rebase is aborted (both checked). Without a rebase in progress the note is simply stale. The tree lock is taken here.
pub fn recover_rebase(repo: &Repo, stamp: &str, tree: &TreeLock) -> Result<super::incoming::Saved, String> {
    let path = rebase_note(repo)?;
    let Ok(bytes) = crate::fsutil::read(&path) else { return Ok(Default::default()) };
    let Ok(note) = serde_json::from_slice::<RebaseNote>(&bytes) else {
        let _ = std::fs::remove_file(&path);
        return Ok(Default::default());
    };
    // a rebase that is going on is ours only when its `onto` and `orig-head` are those of our note; else it is the person's, and is left alone
    let mut going = false;
    let mut ours = false;
    for d in ["rebase-merge", "rebase-apply"] {
        let dir = repo.vault.join(repo.ok(&os(&["rev-parse", "--git-path", d]))?.text());
        if !dir.exists() {
            continue;
        }
        going = true;
        let read = |f: &str| crate::fsutil::read_to_string(dir.join(f)).map(|t| t.trim().to_string()).unwrap_or_default();
        ours |= read("onto") == note.onto && read("orig-head") == note.orig;
    }
    if !going {
        // SYNC-200: no rebase, and `HEAD` where it started: a reset or rebase that failed or was cut off may have changed files
        let held = tree.hold();
        return put_right(repo, &held, stamp);
    }
    if !ours {
        let _ = std::fs::remove_file(&path);
        return Ok(Default::default());
    }
    let held = tree.hold();
    let saved = super::incoming::save_edits(&repo.git, &repo.vault, stamp, &[note.orig.as_str(), note.onto.as_str()], None)?;
    // (and what only the staging area holds as a commit, SYNC-153)
    super::staged::keep(&held, &repo.git, &repo.vault, &[])?;
    let reset = repo.run(&os(&["reset", "--hard", "--quiet", &note.orig]))?;
    if !reset.ok {
        return Err(format!("a rebase of the sync was cut off and git could not reset the files: {}; your texts are kept as copies", reset.stderr));
    }
    let undo = repo.run(&os(&["rebase", "--abort"]))?;
    if !undo.ok {
        return Err(format!("a rebase of the sync was cut off and git could not undo it: {}; run `git rebase --abort` in the vault folder", undo.stderr));
    }
    let _ = std::fs::remove_file(&path);
    Ok(saved)
}

/// What taking in a rewrite left to tell the sync.
#[derive(Debug, Default)]
pub struct Adopted {
    /// (file, copy) of the ignored files of this device that the rewritten branch would have replaced (SYNC-121).
    pub kept: Vec<(PathBuf, PathBuf)>,
    /// Texts with conflict markers that putting a failed rebase right kept in the git folder (SYNC-200).
    pub shelved: Vec<PathBuf>,
    /// Stashes that still hold the deleted text (SYNC-125).
    pub stashes: usize,
    /// Versions that hold the block id of a deleted message and were not cleaned, in the working tree and in the history (CHAT-571).
    pub remains: Vec<Remain>,
    /// Paths of the marker that this system cannot use (SEC-032), as a person reads them.
    pub refused: Vec<String>,
}

#[cfg(test)]
mod rule_tests {
    use super::*;

    // spec: CHAT-586
    #[test]
    fn chat_586_a_file_that_a_later_look_found_joins_the_queued_deletion_and_a_run_that_did_not_know_it_leaves_the_entry() {
        // the break: let `join` take the blocks only: the file is gone from the vault and stays in every version of the history
        let d = test_dir::TestDir::new("purge-join-files");
        let at_first = Redaction { note: "Chat/Day.md".into(), event_id: "$e:x".into(), ..Default::default() };
        let later = Redaction { also: vec![".trash/Day.md".into()], files: vec!["z_media/pic.png".into()], ..at_first.clone() };
        queue(&d, at_first.clone()).unwrap();
        queue(&d, later.clone()).unwrap();
        queue(&d, later.clone()).unwrap();
        queue(&d, at_first.clone()).unwrap();
        assert_eq!(pending(&d), std::slice::from_ref(&later), "one entry, nothing twice and nothing lost");
        done(&d, &[at_first], 5).unwrap();
        assert_eq!(pending(&d), std::slice::from_ref(&later), "the run started before the file was known");
        done(&d, &[later], 6).unwrap();
        assert!(pending(&d).is_empty());
    }

    // spec: CHAT-563
    #[test]
    fn chat_563_a_deletion_that_takes_blocks_out_is_refused_whole_when_a_copy_of_its_note_cannot_be_used() {
        // the break: in `unheld_paths` return nothing for a deletion with `blocks_of` (the search then runs with too few copies and `held_values` sees too little), or return the paths of any deletion
        let blocks = Redaction { note: "a.md".into(), also: vec!["b.md".into(), "c.md".into()], blocks_of: Some("m-1".into()), ..Default::default() };
        assert_eq!(unheld_paths(&blocks, |p| p != "c.md"), vec!["c.md"]);
        assert_eq!(unheld_paths(&blocks, |p| p != "a.md" && p != "c.md"), vec!["a.md", "c.md"]);
        assert!(unheld_paths(&blocks, |_| true).is_empty());
        let plain = Redaction { blocks_of: None, ..blocks };
        assert!(unheld_paths(&plain, |_| false).is_empty(), "a deletion of a message alone is searched by what it can");
    }
}
