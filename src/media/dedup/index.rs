//! The hash index of the media of a vault (IMP-099 to IMP-101, IMP-106): which file holds which SHA-256, kept
//! in memory for the process and in a cache file of the vault's device-local folder (`media-hashes.json`). The
//! file is only a cache: it is built again from the vault's files when it is missing, and an entry is never
//! trusted over the disk (IMP-101, ADR-0003): a file is linked only after its bytes were read and gave the hash
//! ([`super::proof`]); the build alone takes size and modification time as enough to skip a file it read before.

use super::proof::{read_proved, Read, Stamp};
use super::{hash_file, MIN_SIZE};
use crate::busy::Cancel;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The name of the cache file.
pub(super) const FILE: &str = "media-hashes.json";
/// The version of the cache file; another one is read as a missing file.
const VERSION: u32 = 1;
/// The most bytes of the cache file that are read.
const READ_MAX: u64 = 512 << 20;
/// A file whose modification time lies within this many seconds of the moment its entry was made may have been
/// written again in the same tick of the clock, with the same size: it is hashed again.
const RACY_SECS: u64 = 2;
/// How often the cache file is written while entries are added one by one.
const FLUSH_EVERY: Duration = Duration::from_secs(5);

/// What the index knows of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub size: u64,
    /// the modification time, nanoseconds since 1970 (0: the system gave none)
    pub mtime: u64,
    pub hash: String,
    /// when the entry was made, seconds since 1970
    pub at: u64,
}

/// One entry in the file: path (with `/`), size, modification time, hash, time of the entry.
#[derive(Serialize, Deserialize)]
struct Row(String, u64, u64, String, u64);

/// The file Shale wrote for an attachment of an add-on's note (EXT-415): its vault-relative path and what it held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wrote {
    pub rel: PathBuf,
    pub size: u64,
    pub hash: String,
}

/// One [`Wrote`] in the file: the hash that names the attachment, path (with `/`), size, hash.
#[derive(Serialize, Deserialize)]
struct WroteRow(String, String, u64, String);

#[derive(Serialize, Deserialize)]
struct Disk {
    version: u32,
    /// the whole vault was read (a cancelled or unfinished build leaves it false)
    complete: bool,
    entries: Vec<Row>,
    /// by attachment (absent in a file of before)
    #[serde(default)]
    written: Vec<WroteRow>,
}

/// The index of one vault.
#[derive(Default)]
pub(super) struct State {
    loaded: bool,
    complete: bool,
    building: bool,
    pending: bool,
    entries: HashMap<PathBuf, Entry>,
    by_hash: HashMap<String, Vec<PathBuf>>,
    written: HashMap<String, Wrote>,
    dirty: bool,
    flushed: Option<Instant>,
    /// the files (and their modification times) the vault's last scan listed
    seen: Option<HashMap<PathBuf, Option<SystemTime>>>,
}

impl State {
    /// Put an entry; a path holds one entry at a time (a path listed twice keeps the last).
    pub(super) fn insert(&mut self, rel: PathBuf, e: Entry) {
        self.take(&rel);
        self.by_hash.entry(e.hash.clone()).or_default().push(rel.clone());
        self.entries.insert(rel, e);
        self.dirty = true;
    }

    pub(super) fn remove(&mut self, rel: &Path) {
        if self.take(rel) {
            self.dirty = true;
        }
    }

    fn take(&mut self, rel: &Path) -> bool {
        let Some(old) = self.entries.remove(rel) else { return false };
        if let Some(paths) = self.by_hash.get_mut(&old.hash) {
            paths.retain(|p| p != rel);
            if paths.is_empty() {
                self.by_hash.remove(&old.hash);
            }
        }
        true
    }

    fn load(&mut self, file: &Path) {
        self.loaded = true;
        let Ok(bytes) = crate::limits::read_capped(file, READ_MAX) else { return };
        let Ok(disk) = serde_json::from_slice::<Disk>(&bytes) else { return };
        if disk.version != VERSION {
            return;
        }
        for Row(path, size, mtime, hash, at) in disk.entries {
            let rel: PathBuf = path.split('/').collect();
            // a cache file that someone edited: a path that leaves the vault or a hash that is none is no entry
            if is_plain(&rel) && is_hash(&hash) {
                self.insert(rel, Entry { size, mtime, hash, at });
            }
        }
        for WroteRow(attachment, path, size, hash) in disk.written {
            let rel: PathBuf = path.split('/').collect();
            if is_hash(&attachment) && is_plain(&rel) && is_hash(&hash) {
                self.written.insert(attachment, Wrote { rel, size, hash });
            }
        }
        self.complete = disk.complete;
        self.dirty = false;
    }

    /// The cache file's bytes; None while the index holds nothing (an empty index is not written).
    fn to_bytes(&self) -> Option<Vec<u8>> {
        if self.entries.is_empty() && self.written.is_empty() {
            return None;
        }
        let mut rows: Vec<Row> = self.entries.iter().map(|(p, e)| Row(crate::vault::rel_to_string(p), e.size, e.mtime, e.hash.clone(), e.at)).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let mut written: Vec<WroteRow> = self.written.iter().map(|(a, w)| WroteRow(a.clone(), crate::vault::rel_to_string(&w.rel), w.size, w.hash.clone())).collect();
        written.sort_by(|a, b| a.0.cmp(&b.0));
        serde_json::to_vec(&Disk { version: VERSION, complete: self.complete, entries: rows, written }).ok()
    }
}

/// A path that stays in the vault.
fn is_plain(rel: &Path) -> bool {
    !rel.as_os_str().is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_)))
}

fn is_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

static REGISTRY: Mutex<Option<HashMap<PathBuf, State>>> = Mutex::new(None);

fn key(root: &Path) -> PathBuf {
    root.canonicalize().map(crate::fsutil::plain_path).unwrap_or_else(|_| root.to_path_buf())
}

/// Where the cache file of the vault at `root` is: with the other device-local files of the vault.
pub(crate) fn file_in(root: &Path) -> PathBuf {
    crate::device_local::local_dir(root).join(FILE)
}

/// Run `f` on the index of the vault at `root`, which is read from its cache file the first time.
pub(super) fn with<R>(root: &Path, f: impl FnOnce(&mut State) -> R) -> R {
    let k = key(root);
    let mut guard = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let state = guard.get_or_insert_with(HashMap::new).entry(k).or_default();
    if !state.loaded {
        state.load(&file_in(root));
    }
    f(state)
}

/// Forget what is in memory for the vault, so the cache file is read again next time (the cache was cleared).
pub(crate) fn reset(root: &Path) {
    let k = key(root);
    let mut guard = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(map) = guard.as_mut() {
        map.remove(&k);
    }
}

/// Write the cache file when something changed since it was written last.
pub(crate) fn flush(root: &Path) -> io::Result<()> {
    let bytes = with(root, |s| {
        if !s.dirty {
            return None;
        }
        s.dirty = false;
        s.flushed = Some(Instant::now());
        s.to_bytes()
    });
    let Some(bytes) = bytes else { return Ok(()) };
    let written = write_cache(root, &bytes);
    if written.is_err() {
        // the cache is not on disk: the next flush tries again (record asks only every FLUSH_EVERY seconds)
        with(root, |s| s.dirty = true);
    }
    written
}

/// Write the cache file below the vault's local folder (NET-016, SEC-079): a link in the vault's `.shale` is refused,
/// the folder outside the vault of a synced vault is Shale's own and is made when it is missing.
fn write_cache(root: &Path, bytes: &[u8]) -> io::Result<()> {
    let file = file_in(root);
    if let Some(dir) = file.parent() {
        crate::device_local::write_path(root, dir)?;
        crate::fsutil::make_dirs_for(root, dir)?;
    }
    crate::device_local::write_path(root, &file)?;
    crate::fsutil::write_atomic(&file, bytes)
}

fn mtime_ns(meta: &fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as u64).unwrap_or(0)
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Whether the entry may be taken for the file as it is: the same size and modification time, and the file was not
/// changed so close to the entry's time that a later change could have left both as they were. Only [`build`] takes
/// this as enough, to skip a file it need not read again: a stale entry there costs a missed reuse at most, because
/// every reuse reads the file ([`lookup`], IMP-101).
fn trusted(e: &Entry, meta: &fs::Metadata) -> bool {
    let mtime = mtime_ns(meta);
    e.size == meta.len() && e.mtime == mtime && mtime != 0 && e.at > mtime / 1_000_000_000 + RACY_SECS
}

/// A file with the bytes of `hash` (and `len` bytes) that the index lists, whose bytes were read now and are these
/// bytes, and that `reusable` accepts (IMP-101, IMP-107): its path and its stamp as it was read. An entry is never
/// taken for the file, not even when size and time match: every candidate is read ([`read_proved`]), `stop` ends it.
/// What the read contradicts is corrected or dropped on the way: other bytes make the entry say what the file
/// holds; a file that is gone is dropped; a file that is there but cannot be proved (another size, changed while it
/// was read, unreadable) is dropped and the index wants an update ([`wants_build`]), so it is found again.
pub(super) fn lookup(root: &Path, hash: &str, len: u64, reusable: &dyn Fn(&Path) -> bool, stop: &dyn Fn() -> bool) -> Option<(PathBuf, Stamp)> {
    let candidates: Vec<(PathBuf, Entry)> = with(root, |s| s.by_hash.get(hash).into_iter().flatten().filter_map(|p| s.entries.get(p).map(|e| (p.clone(), e.clone()))).collect());
    for (rel, e) in candidates {
        if e.size != len || !reusable(&rel) {
            continue;
        }
        match read_proved(&root.join(&rel), hash, len, stop) {
            Read::Proved(stamp) => {
                // the entry as the file is now (its time may differ from the listed one)
                with(root, |s| s.insert(rel.clone(), Entry { size: len, mtime: stamp.mtime_ns(), hash: hash.to_string(), at: now_secs() }));
                return Some((rel, stamp));
            }
            Read::Other(now, stamp) => with(root, |s| s.insert(rel, Entry { size: len, mtime: stamp.mtime_ns(), hash: now, at: now_secs() })),
            Read::Gone => with(root, |s| s.remove(&rel)),
            // a read that was stopped says nothing about the file: the index stays as it is
            Read::Unproved if stop() => return None,
            Read::Unproved => with(root, |s| {
                s.remove(&rel);
                s.pending = true;
            }),
        }
    }
    None
}

/// What [`set_written`] recorded for `attachment`.
pub(crate) fn written(root: &Path, attachment: &str) -> Option<Wrote> {
    with(root, |s| s.written.get(attachment).cloned())
}

/// Record the file Shale wrote for `attachment` (EXT-415); it is in the cache file at the next [`flush`].
pub(crate) fn set_written(root: &Path, attachment: String, wrote: Wrote) {
    with(root, |s| {
        if s.written.get(&attachment) != Some(&wrote) {
            s.written.insert(attachment, wrote);
            s.dirty = true;
        }
    });
}

/// The sizes of the files the index lists that `reusable` accepts: for a look that reads no file.
pub(super) fn sizes(root: &Path, reusable: &dyn Fn(&Path) -> bool) -> HashSet<u64> {
    with(root, |s| s.entries.iter().filter(|(p, _)| reusable(p)).map(|(_, e)| e.size).collect())
}

/// Add the file `rel` as it is on the disk (a file Shale has just written, IMP-100). A file below [`MIN_SIZE`], a
/// note and anything that is no plain file are not listed (IMP-106).
pub(crate) fn record(root: &Path, rel: &Path) {
    let abs = root.join(rel);
    let Ok(meta) = fs::symlink_metadata(&abs) else { return };
    if !meta.is_file() || meta.len() < MIN_SIZE || !super::is_media_path(rel) {
        return;
    }
    // listed a moment ago by the writer itself, and not changed since
    let (size, mtime) = (meta.len(), mtime_ns(&meta));
    if with(root, |s| s.entries.get(rel).is_some_and(|e| e.size == size && e.mtime == mtime && now_secs() <= e.at.saturating_add(1))) {
        return;
    }
    let Ok((hash, size)) = hash_file(&abs) else { return };
    let due = with(root, |s| {
        s.insert(rel.to_path_buf(), Entry { size, mtime, hash, at: now_secs() });
        s.flushed.is_none_or(|t| t.elapsed() >= FLUSH_EVERY)
    });
    if due {
        let _ = flush(root);
    }
}

/// The vault's scan listed `files` (with the time each was changed): entries of files that are gone are dropped, and
/// a file that is new or changed since the last scan (another program added, changed or renamed it, IMP-100) makes
/// the index want an update ([`wants_build`]).
pub(crate) fn observe<'a>(root: &Path, files: impl Iterator<Item = (&'a Path, Option<SystemTime>)>) {
    let now: HashMap<PathBuf, Option<SystemTime>> = files.filter(|(p, _)| super::is_media_path(p)).map(|(p, t)| (p.to_path_buf(), t)).collect();
    with(root, |s| {
        let gone: Vec<PathBuf> = s.entries.keys().filter(|p| !now.contains_key(*p)).cloned().collect();
        for p in &gone {
            s.remove(p);
        }
        // the first look after the start: files may have changed while Shale was closed
        let changed = match &s.seen {
            Some(before) => now.iter().any(|(p, t)| before.get(p) != Some(t)),
            None => s.complete,
        };
        if changed {
            s.pending = true;
        }
        s.seen = Some(now);
    });
}

/// Whether the index should be built or updated now: it was never completed, or the scan saw changes. False while
/// a build runs.
pub(crate) fn wants_build(root: &Path) -> bool {
    with(root, |s| !s.building && (!s.complete || s.pending))
}

/// Whether the index has been built once over the whole vault.
#[cfg(test)]
pub(crate) fn is_complete(root: &Path) -> bool {
    with(root, |s| s.complete)
}

/// What a build did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Built {
    /// the media files it looked at
    pub files: u64,
    /// the files it had to read
    pub hashed: u64,
    pub cancelled: bool,
}

/// Ends the build's claim on the index, also when the build panics.
struct Building<'a>(&'a Path);

impl Drop for Building<'_> {
    fn drop(&mut self) {
        with(self.0, |s| s.building = false);
    }
}

/// Read the media of the vault into the index (IMP-100): files that the index lists with the same size and time are
/// not read again, the entries of files that are gone are dropped. `step` is told how many files were looked at,
/// now and then. A cancelled build keeps what it has and leaves the index incomplete.
pub(crate) fn build(root: &Path, cancel: &Cancel, step: &dyn Fn(u64)) -> Built {
    with(root, |s| {
        s.building = true;
        s.pending = false;
    });
    let _claim = Building(root);
    let mut out = Built::default();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut folders = vec![root.to_path_buf()];
    'walk: while let Some(dir) = folders.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            if cancel.is_cancelled() {
                out.cancelled = true;
                break 'walk;
            }
            // hidden files and folders are no part of the vault (`.shale`, `.git`, `.trash`)
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let Ok(kind) = e.file_type() else { continue };
            let path = e.path();
            if kind.is_dir() {
                folders.push(path);
                continue;
            }
            // a link is never followed (SEC-047)
            if !kind.is_file() || !super::is_media_path(&path) {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            let Ok(rel) = path.strip_prefix(root) else { continue };
            if meta.len() < MIN_SIZE {
                continue;
            }
            out.files += 1;
            if out.files % 25 == 0 {
                step(out.files);
            }
            let rel = rel.to_path_buf();
            seen.insert(rel.clone());
            if with(root, |s| s.entries.get(&rel).is_some_and(|k| trusted(k, &meta))) {
                continue;
            }
            let Ok((hash, size)) = hash_file(&path) else { continue };
            out.hashed += 1;
            with(root, |s| s.insert(rel, Entry { size, mtime: mtime_ns(&meta), hash, at: now_secs() }));
        }
    }
    with(root, |s| {
        if !out.cancelled {
            let gone: Vec<PathBuf> = s.entries.keys().filter(|p| !seen.contains(*p)).cloned().collect();
            for p in &gone {
                s.remove(p);
            }
            s.complete = true;
        }
        s.dirty = true;
    });
    let _ = flush(root);
    out
}

/// Test helper: make the entry of `rel` look as old as it can be, so that `trusted` (the build's skip of a file with the same size and time) says yes.
#[cfg(test)]
pub(super) fn age_entry(root: &Path, rel: &Path) {
    with(root, |s| {
        if let Some(e) = s.entries.get_mut(rel) {
            e.at = u64::MAX / 2;
        }
    });
}

/// Test helper: how many entries the index holds, and how many paths its hashes list.
#[cfg(test)]
pub(super) fn counts(root: &Path) -> (usize, usize) {
    with(root, |s| (s.entries.len(), s.by_hash.values().map(Vec::len).sum()))
}
