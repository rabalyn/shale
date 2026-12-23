//! The cache of what was indexed of diagrams, and the first step before the helper is asked (EXT-362, EXT-363, #1439). **View only; nothing here ever writes, moves or removes a file of the
//! vault**: the cache file lies in Shale's own cache folder (`<cache>/shale/diagram-index/<id of the vault>.json`, never in the vault), and deleting it only costs a new run.
//!
//! **The key (EXT-362).** The lines of a diagram's index are kept by the SHA-256 of the file's bytes **and** the id and the version of the add-on ([`TextKey`]): the same bytes under
//! another add-on or another version are asked again, and the same bytes under another name or in another folder (a rename, a move, a copy) cost no run. A file that the add-on could not
//! index is kept the same way, as [`Cached::Failed`], so it is not asked again until the file or the add-on's version changes.
//!
//! **The stamp.** A second table keeps, for each path, the size and the modification time of the file when it was hashed and the digest. A file whose size and time are as they were is
//! **not hashed again** (a start of Shale reads no diagram and starts no helper when nothing changed), unless it was changed so close to the moment of its entry that a later change could have left
//! both as they were ([`RACY_SECS`], as the hash index of the media does it, IMP-101). The cache is never trusted over the disk: a doubt is a new hash.
//!
//! **The file** is read by the first step on its own thread, never on the window's. Versioned JSON ([`VERSION`]; another version is a missing file), read with a size cap, every row checked on load (a plain path, a digest that is one, a text that
//! [`crate::diagram_links::check_text`] accepts), written atomically and owner-only from a short thread, never under the lock, with the texts nobody refers to left out and a bound on the
//! total ([`MAX_TOTAL_TEXT`]).
//!
//! **The first step ([`Prepare`]).** A thread goes through the files in the order the window wants them (open diagrams first), looks at each with a link not followed, and says, in chunks, what
//! the cache knows ([`Prepared::Known`]) and what the helper has to be asked ([`Prepared::Run`]). A file of an add-on that is off is never hashed: only what the cache holds is told. No thread is
//! started for a vault with no diagram.

use super::index_run::IndexFile;
use crate::busy::Cancel;
use crate::chat::Waker;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// The version of the cache file; another one is read as a missing file.
const VERSION: u32 = 2;
/// The most bytes of the cache file that are read.
const READ_MAX: u64 = 128 << 20;
/// The most bytes of the texts that a cache file holds; the rest is asked again.
const MAX_TOTAL_TEXT: usize = 96 << 20;
/// The most rows of each table that are read.
const MAX_ROWS: usize = 500_000;
/// A file whose modification time lies within this many seconds of the moment its entry was made is hashed again.
const RACY_SECS: u64 = 2;
/// How many files the first step looks at before it tells the window what it found.
const CHUNK: usize = 64;
/// The most characters of the reason of a failed file.
const MAX_WHY_CHARS: usize = 1000;
/// The folder below the cache folder.
const FOLDER: &str = "diagram-index";

/// What the index of one file is kept under (EXT-362).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TextKey {
    /// SHA-256 of the bytes of the file, lower case hex.
    pub digest: String,
    pub addon: String,
    pub version: String,
}

/// What is known of a file with these bytes under this add-on and version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cached {
    /// The lines of its index and the page of each ([`crate::diagram_links::index_text`]).
    Text(crate::diagram_links::PageLines),
    /// It could not be indexed, with the sentence for the person.
    Failed(String),
}

/// What was seen of a file when it was hashed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    size: u64,
    /// The modification time in nanoseconds since 1970 (0: the system gave none).
    mtime: u64,
    digest: String,
    /// When the entry was made, seconds since 1970.
    at: u64,
}

/// One row of the file: path (with `/`), size, modification time, digest, time of the entry.
#[derive(Serialize, Deserialize)]
struct PathRow(String, u64, u64, String, u64);

/// One text of the file: the key and either the lines or the reason it failed.
#[derive(Serialize, Deserialize)]
struct TextRow {
    digest: String,
    addon: String,
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    /// The id of the page of each line of `text`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pages: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failed: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Disk {
    version: u32,
    #[serde(default)]
    paths: Vec<PathRow>,
    #[serde(default)]
    texts: Vec<TextRow>,
}

/// The cache of one vault, in memory.
#[derive(Default)]
pub struct Cache {
    paths: HashMap<PathBuf, Stamp>,
    texts: HashMap<TextKey, Cached>,
    dirty: bool,
    /// The file has been read (by the first step, off the window's thread) and this is where it is; nothing is written before.
    file: Option<PathBuf>,
}

/// The cache as the window and its first step share it: the lock is held for a lookup or an insert, never over a read of a file or a write.
pub type Shared = Arc<Mutex<Cache>>;

fn lock(cache: &Shared) -> MutexGuard<'_, Cache> {
    cache.lock().unwrap_or_else(|e| e.into_inner())
}

fn is_digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn mtime_ns(meta: &std::fs::Metadata) -> u64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64)
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Where the cache file of the vault at `root` is: below the cache folder, named by a hash of the path of the vault (never in the vault).
pub fn file_for(root: &Path) -> PathBuf {
    let plain = root.canonicalize().map(crate::fsutil::plain_path).unwrap_or_else(|_| root.to_path_buf());
    let id = crate::digest::sha256_hex(plain.to_string_lossy().as_bytes());
    let base = crate::userdirs::cache_dir().unwrap_or_else(crate::userdirs::no_home_dir);
    base.join("shale").join(FOLDER).join(format!("{}.json", &id[..16]))
}

impl Cache {
    /// The cache the file holds; an empty one when it is missing, too large, of another version or damaged. Every row is checked.
    pub fn load(file: &Path) -> Cache {
        let mut cache = Cache::default();
        let Ok(bytes) = crate::limits::read_capped(file, READ_MAX) else { return cache };
        let Ok(disk) = serde_json::from_slice::<Disk>(&bytes) else { return cache };
        if disk.version != VERSION {
            return cache;
        }
        for PathRow(path, size, mtime, digest, at) in disk.paths.into_iter().take(MAX_ROWS) {
            let rel: PathBuf = path.split('/').collect();
            let plain = !rel.as_os_str().is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_)));
            if plain && is_digest(&digest) {
                cache.paths.insert(rel, Stamp { size, mtime, digest, at });
            }
        }
        for row in disk.texts.into_iter().take(MAX_ROWS) {
            let pages = row.pages;
            let cached = match (row.text, row.failed) {
                (Some(text), None) if crate::diagram_links::check_lines(&crate::diagram_links::PageLines { text: text.clone(), pages: pages.clone() }) => Cached::Text(crate::diagram_links::PageLines { text, pages }),
                (None, Some(why)) => Cached::Failed(crate::diagram_links::flat(&why, MAX_WHY_CHARS)),
                _ => continue,
            };
            if is_digest(&row.digest) && !row.addon.is_empty() && !row.version.is_empty() {
                cache.texts.insert(TextKey { digest: row.digest, addon: row.addon, version: row.version }, cached);
            }
        }
        cache
    }

    /// The digest the cache holds for the file `rel`, when its size and time are those of the entry and the entry was not made too close to the time of the file (the file is not read).
    fn trusted_digest(&self, rel: &Path, size: u64, mtime: u64) -> Option<String> {
        let stamp = self.paths.get(rel)?;
        (stamp.size == size && stamp.mtime == mtime && mtime != 0 && stamp.at > mtime / 1_000_000_000 + RACY_SECS).then(|| stamp.digest.clone())
    }

    /// What the file `rel` looked like when it was hashed.
    fn set_stamp(&mut self, rel: PathBuf, size: u64, mtime: u64, digest: String) {
        let stamp = Stamp { size, mtime, digest, at: now_secs() };
        if self.paths.get(&rel) != Some(&stamp) {
            self.paths.insert(rel, stamp);
            self.dirty = true;
        }
    }

    /// What is kept under `key`.
    pub fn text(&self, key: &TextKey) -> Option<&Cached> {
        self.texts.get(key)
    }

    /// Keeps what came of the file under `key`.
    pub fn set_text(&mut self, key: TextKey, cached: Cached) {
        if self.texts.get(&key) != Some(&cached) {
            self.texts.insert(key, cached);
            self.dirty = true;
        }
    }

    /// Forgets the paths that are not in `keep` (the candidates of the vault now): a file that was removed, or whose add-on was removed.
    pub fn retain_paths(&mut self, keep: &HashSet<PathBuf>) {
        let before = self.paths.len();
        self.paths.retain(|p, _| keep.contains(p));
        self.dirty |= before != self.paths.len();
    }

    /// The bytes of the cache file when something changed since it was made last (and the change is taken as written: [`Cache::mark_dirty`] undoes that). Only the texts that a path
    /// refers to are kept, in the order of the keys, up to [`MAX_TOTAL_TEXT`] bytes.
    pub fn take_bytes(&mut self) -> Option<Vec<u8>> {
        if !std::mem::take(&mut self.dirty) {
            return None;
        }
        let referred: HashSet<&str> = self.paths.values().map(|s| s.digest.as_str()).collect();
        let mut texts: Vec<(&TextKey, &Cached)> = self.texts.iter().filter(|(k, _)| referred.contains(k.digest.as_str())).collect();
        texts.sort_by(|a, b| (&a.0.digest, &a.0.addon, &a.0.version).cmp(&(&b.0.digest, &b.0.addon, &b.0.version)));
        let mut total = 0usize;
        let mut rows = Vec::new();
        for (key, cached) in texts {
            let (text, pages, failed) = match cached {
                Cached::Text(t) => (Some(t.text.clone()), t.pages.clone(), None),
                Cached::Failed(w) => (None, Vec::new(), Some(w.clone())),
            };
            total += text.as_deref().map_or(0, str::len) + failed.as_deref().map_or(0, str::len) + pages.iter().map(|p| p.len() + 4).sum::<usize>() + 200;
            if total > MAX_TOTAL_TEXT {
                break;
            }
            rows.push(TextRow { digest: key.digest.clone(), addon: key.addon.clone(), version: key.version.clone(), text, pages, failed });
        }
        let mut paths: Vec<PathRow> = self.paths.iter().map(|(p, s)| PathRow(crate::vault::rel_to_string(p), s.size, s.mtime, s.digest.clone(), s.at)).collect();
        paths.sort_by(|a, b| a.0.cmp(&b.0));
        serde_json::to_vec(&Disk { version: VERSION, paths, texts: rows }).ok()
    }

    /// The bytes could not be written: the change is still to be written.
    fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// How many paths and texts the cache holds, for a test.
    #[cfg(test)]
    pub fn counts(&self) -> (usize, usize) {
        (self.paths.len(), self.texts.len())
    }
}

/// A new, empty cache for a vault: the first step reads its file ([`Prepare`]), so the window's thread reads nothing.
pub fn new_shared() -> Shared {
    Arc::new(Mutex::new(Cache::default()))
}

/// Reads the cache file of the vault at `root` into `cache` unless that was done (on the thread of the caller: the file is read without the lock).
fn ensure_loaded(cache: &Shared, root: &Path) {
    if lock(cache).file.is_some() {
        return;
    }
    let file = file_for(root);
    let mut loaded = Cache::load(&file);
    loaded.file = Some(file);
    let mut held = lock(cache);
    if held.file.is_none() {
        *held = loaded;
    }
}

/// Writes the cache file from a short thread when something changed: the bytes are made under the lock (memory only) and written without it.
pub fn flush_later(cache: &Shared) {
    let cache = Arc::clone(cache);
    let _ = std::thread::Builder::new().name("diagram-cache".into()).spawn(move || {
        flush(&cache);
    });
}

/// One write of a cache file at a time: a later one waits, so that it never says "written" while an earlier one is still at work, and older bytes never land on newer ones.
static WRITING: Mutex<()> = Mutex::new(());

/// [`flush_later`] on this thread: returns whether the file is written (or there was nothing to write).
pub fn flush(cache: &Shared) -> bool {
    let _one = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (bytes, file) = {
        let mut held = lock(cache);
        (held.take_bytes(), held.file.clone())
    };
    let (Some(bytes), Some(file)) = (bytes, file) else { return true };
    let written = file.parent().is_some_and(|dir| crate::fsutil::ensure_private_dir(dir).is_ok()) && crate::fsutil::write_atomic_private(&file, &bytes).is_ok();
    if !written {
        lock(cache).mark_dirty();
    }
    written
}

/// Keeps what came of a file.
pub fn store(cache: &Shared, key: TextKey, cached: Cached) {
    lock(cache).set_text(key, cached);
}

/// A file the window wants the index of: where it is and whose it is.
#[derive(Clone, Debug)]
pub struct Want {
    pub rel: PathBuf,
    pub abs: PathBuf,
    pub addon: String,
    pub version: String,
    /// The key of the format (`<addon>/<id>`) and the suffix that matched.
    pub format: String,
    pub suffix: String,
    /// The limit of the format for a file: a larger one is failed without being read.
    pub max_bytes: u64,
    /// The add-on is on and usable: the file may be hashed and the helper asked. Otherwise only what the cache holds is told.
    pub usable: bool,
}

/// What the first step is given: the files in the order of the wishes, every candidate of the vault (the paths of the cache that are none of them are forgotten) and the vault.
#[derive(Clone, Debug)]
pub struct PrepareInput {
    pub wants: Vec<Want>,
    pub keep: HashSet<PathBuf>,
    pub root: PathBuf,
}

/// A file the helper has to be asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub rel: PathBuf,
    pub abs: PathBuf,
    pub key: TextKey,
    pub format: String,
    pub suffix: String,
    pub len: u64,
}

impl Pending {
    /// The file as a run asks for it, keyed by its digest.
    pub fn index_file(&self) -> IndexFile {
        IndexFile { key: self.key.digest.clone(), source: super::Source::Path(self.abs.clone()), suffix: self.suffix.clone(), len: self.len, digest: self.key.digest.clone() }
    }
}

/// What the first step tells the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prepared {
    /// Files whose index the cache knows (or that are too large for their format).
    Known(Vec<(PathBuf, Cached)>),
    /// Files the helper has to be asked about, in the order of the wishes.
    Run(Vec<Pending>),
    /// Every file has been looked at.
    Done,
}

/// The first step under way. Dropping it cancels it.
pub struct Prepare {
    events: Receiver<Prepared>,
    cancel: Cancel,
    /// [`Prepared::Done`] was said: nothing comes after it.
    over: bool,
}

impl Prepare {
    /// Starts the thread over the wants of `input` (in this order). The waker is called when there is something to poll.
    pub fn start(input: PrepareInput, cache: &Shared, waker: Waker) -> Prepare {
        let (tx, events) = channel();
        let cancel = Cancel::default();
        let (cache, flag) = (Arc::clone(cache), cancel.clone());
        // (a thread that cannot be started drops the sender: the first poll says it is over)
        let _ = std::thread::Builder::new().name("diagram-prepare".into()).spawn(move || go(&input, &cache, &flag, &tx, &waker));
        Prepare { events, cancel, over: false }
    }

    /// The next thing the step found; none while it is at work. A step that is over, or whose thread has gone, says [`Prepared::Done`] **once** and then nothing more, so a caller that
    /// polls until there is nothing always ends.
    pub fn poll(&mut self) -> Option<Prepared> {
        if self.over {
            return None;
        }
        let got = match self.events.try_recv() {
            Ok(p) => p,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Prepared::Done,
        };
        self.over = got == Prepared::Done;
        Some(got)
    }
}

impl Drop for Prepare {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// The thread of [`Prepare`]: a chunk of files at a time.
fn go(input: &PrepareInput, cache: &Shared, cancel: &Cancel, tx: &Sender<Prepared>, waker: &Waker) {
    ensure_loaded(cache, &input.root);
    lock(cache).retain_paths(&input.keep);
    for chunk in input.wants.chunks(CHUNK) {
        if cancel.is_cancelled() {
            return;
        }
        let (mut known, mut pending) = (Vec::new(), Vec::new());
        for want in chunk {
            match look(want, cache) {
                Look::Known(cached) => known.push((want.rel.clone(), cached)),
                Look::Ask(p) => pending.push(p),
                Look::Nothing => {}
            }
        }
        let any = !known.is_empty() || !pending.is_empty();
        if !known.is_empty() {
            let _ = tx.send(Prepared::Known(known));
        }
        if !pending.is_empty() {
            let _ = tx.send(Prepared::Run(pending));
        }
        if any {
            waker();
        }
    }
    let _ = tx.send(Prepared::Done);
    waker();
}

/// What the first step makes of one file.
enum Look {
    Known(Cached),
    Ask(Pending),
    Nothing,
}

/// One file: looked at with a link not followed, its digest from the stamp or by reading it (a file of an add-on that is off is never read), and the cache asked.
fn look(want: &Want, cache: &Shared) -> Look {
    let Ok(meta) = std::fs::symlink_metadata(&want.abs) else { return Look::Nothing };
    if !meta.is_file() {
        return Look::Nothing;
    }
    let (size, mtime) = (meta.len(), mtime_ns(&meta));
    if size > want.max_bytes {
        return Look::Known(Cached::Failed(format!("The file is {size} bytes and the limit of its format is {}.", want.max_bytes)));
    }
    let trusted = lock(cache).trusted_digest(&want.rel, size, mtime);
    let digest = match trusted {
        Some(digest) => digest,
        None if !want.usable => return Look::Nothing,
        None => {
            let Ok((digest, len)) = crate::media::dedup::hash_file(&want.abs) else { return Look::Nothing };
            lock(cache).set_stamp(want.rel.clone(), len, mtime, digest.clone());
            digest
        }
    };
    let key = TextKey { digest, addon: want.addon.clone(), version: want.version.clone() };
    let cached = lock(cache).text(&key).cloned();
    match cached {
        Some(cached) => Look::Known(cached),
        None if want.usable => Look::Ask(Pending { rel: want.rel.clone(), abs: want.abs.clone(), key, format: want.format.clone(), suffix: want.suffix.clone(), len: size }),
        None => Look::Nothing,
    }
}

#[cfg(test)]
mod tests;
