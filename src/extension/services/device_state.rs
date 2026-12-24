//! `device/state` (EXT-485 to EXT-488, ADR-0087): what an add-on keeps on this computer, written by the core to
//! `<data>/shale/addon-state/<id>/<account>-<vault>/<document>.json`. A file is written whole or not at all, is the
//! owner's only, and the answer to a `write` comes after it. A damaged file is kept as `<name>.broken-<seconds>` and is
//! never read as empty: a `cache` starts again, a `data` document answers [`STATE_DAMAGED`] until the person removes the
//! kept file or puts the document back. A file of a newer format is left where it is. No helper's policy names the folder.

use crate::fsutil;
use serde_json::{Map, Value};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR, INVALID_PARAMS, MAX_LINE, METHOD_NOT_FOUND, STATE_DAMAGED};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{DeviceState, DeviceStateReply, StateDecl, StateKind, STATE_PAGE};
use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// The most a page takes of a message line, which the rest of the reply shares.
const PAGE_LINE: usize = MAX_LINE / 4 * 3;
/// The version of the files this module writes.
const FORMAT: u64 = 1;
/// The folder below `shale` in the data folder.
const FOLDER: &str = "addon-state";
/// The tries to take the lock of a folder, and the pause between them.
const LOCK_TRIES: u32 = 200;
const LOCK_PAUSE: Duration = Duration::from_millis(25);
/// The start of the name of the note that an account was forgotten while its old files could not be removed.
const FORGOTTEN: &str = "forgotten.";
/// The account was removed while its add-on could not be told: its documents go too.
const REMOVED: &str = "removed.";
/// The part of a folder's name for a document that belongs to no account or no vault.
const NONE: &str = "none";

/// The files an older version of an add-on wrote itself, taken over at the first use of a document (EXT-489).
pub trait OldFiles: std::fmt::Debug + Send + Sync {
    /// Takes the old files of `document` of this account and vault over, when there are any. An error says why the document
    /// must not be used: the old files are as they were, or their content is in the document.
    fn take_over(&self, store: &DeviceStore, account: &str, vault: &str, document: &str) -> Result<(), String>;
    /// The old files of the account, in every vault. An error when they cannot be listed: none is only what is not there.
    fn of_account(&self, account: &str) -> Result<Vec<PathBuf>, String>;
    /// The old files that were a cache.
    fn caches(&self) -> Result<Vec<PathBuf>, String>;
    /// Every old file that is still there.
    fn all(&self) -> Result<Vec<PathBuf>, String>;
}

/// The documents of one add-on.
pub struct DeviceStore {
    old: Option<Arc<dyn OldFiles>>,
    data_root: PathBuf,
    decls: Vec<StateDecl>,
    dir: PathBuf,
    /// How often a held lock is tried.
    tries: u32,
}

// How often this thread paused for a held lock: a test of the window's calls counts none.
#[cfg(test)]
thread_local!(pub static LOCK_PAUSES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });

type Entries = Map<String, Value>;

fn internal(what: &str, path: &Path, e: &dyn std::fmt::Display) -> RpcError {
    RpcError::new(INTERNAL_ERROR, format!("{what} {}: {e}", path.display()))
}

fn damaged(path: &Path, why: &str) -> RpcError {
    RpcError::new(STATE_DAMAGED, format!("{} {why}; it is kept and nothing is overwritten", path.display()))
}

/// `<portable name>-<16 hex of the exact name>`, so two names that are made portable alike still get two folders.
fn part(name: Option<&str>) -> String {
    match name {
        Some(n) => format!("{}-{}", fsutil::portable_name(n, 40), &crate::digest::sha256_hex(n.as_bytes())[..16]),
        None => NONE.to_string(),
    }
}

/// The name of the folder of an account and a vault; both parts end in a hash (or are `none`).
fn folder_name(account: Option<&str>, vault: Option<&str>) -> String {
    format!("{}.{}", part(account), part(vault))
}

impl DeviceStore {
    pub fn new(data_root: &Path, id: &str, decls: &[StateDecl]) -> DeviceStore {
        DeviceStore { old: None, data_root: data_root.to_path_buf(), decls: decls.to_vec(), dir: data_root.join("shale").join(FOLDER).join(id), tries: LOCK_TRIES }
    }

    pub fn with_old_files(self, old: Arc<dyn OldFiles>) -> DeviceStore {
        DeviceStore { old: Some(old), ..self }
    }

    /// A store that says at once that another one holds a folder: for the window's thread, which waits for nothing.
    pub fn without_waiting(self) -> DeviceStore {
        DeviceStore { tries: 1, ..self }
    }

    /// Takes the old files of the document over before it is read or written.
    fn taken_over(&self, account: Option<&str>, vault: Option<&str>, document: &str) -> Result<(), RpcError> {
        match (&self.old, account, vault) {
            (Some(old), Some(account), Some(vault)) => {
                // a forgotten account's files are removed, never taken over
                self.finish_forgetting(account).map_err(|e| RpcError::new(STATE_DAMAGED, e.message))?;
                old.take_over(self, account, vault, document).map_err(|m| RpcError::new(STATE_DAMAGED, m))
            }
            _ => Ok(()),
        }
    }

    pub fn handle(&self, params: &Value) -> Result<Value, RpcError> {
        let op: DeviceState = serde_json::from_value(params.clone()).map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
        op.validate().map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
        let reply = match op {
            DeviceState::Read { account, vault, document, after } => {
                self.taken_over(account.as_deref(), vault.as_deref(), &document)?;
                self.read(&folder_name(account.as_deref(), vault.as_deref()), self.decl(&document)?, after.as_deref())?
            }
            DeviceState::Write { account, vault, document, set, remove } => {
                self.taken_over(account.as_deref(), vault.as_deref(), &document)?;
                self.write(&folder_name(account.as_deref(), vault.as_deref()), self.decl(&document)?, set, &remove)?;
                DeviceStateReply::default()
            }
            DeviceState::Forget { account } => {
                self.forget(&account)?;
                DeviceStateReply::default()
            }
            DeviceState::ClearCache => {
                self.clear_cache()?;
                DeviceStateReply::default()
            }
            DeviceState::Size => DeviceStateReply { bytes: Some(self.size()?), ..DeviceStateReply::default() },
            DeviceState::Unknown => return Err(RpcError::new(METHOD_NOT_FOUND, "not an operation of this protocol version")),
        };
        serde_json::to_value(reply).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))
    }

    fn decl(&self, document: &str) -> Result<&StateDecl, RpcError> {
        self.decls.iter().find(|d| d.id == document).ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("{document:?} is not a document the manifest declares")))
    }

    /// Makes the folder `name` (owner only, no link on the way) and holds its lock.
    fn lock(&self, name: &str) -> Result<(PathBuf, fsutil::FileLock), RpcError> {
        let dir = self.dir.join(name);
        let top = self.data_root.join("shale");
        std::fs::create_dir_all(&top).map_err(|e| internal("could not make", &top, &e))?;
        fsutil::ensure_no_links(&top, &dir).map_err(|e| internal("could not use", &dir, &e))?;
        let fresh = !dir.is_dir();
        for d in [top.join(FOLDER), self.dir.clone(), dir.clone()] {
            fsutil::ensure_private_dir(&d).map_err(|e| internal("could not make", &d, &e))?;
        }
        // a new folder is on the disk only when the folders above it are: a later removal of an old file counts on it
        if fresh {
            for d in [&self.data_root, &top, &top.join(FOLDER), &self.dir] {
                fsutil::sync_folder(d);
            }
        }
        let lock = dir.join(".lock");
        for n in 0..self.tries {
            if n > 0 {
                #[cfg(test)]
                LOCK_PAUSES.set(LOCK_PAUSES.get() + 1);
                std::thread::sleep(LOCK_PAUSE);
            }
            if let Some(l) = fsutil::try_lock_file(&lock).map_err(|e| internal("could not lock", &lock, &e))? {
                return Ok((dir, l));
            }
        }
        Err(internal("could not lock", &lock, &"another Shale holds it"))
    }

    fn read(&self, folder: &str, decl: &StateDecl, after: Option<&str>) -> Result<DeviceStateReply, RpcError> {
        let (dir, _lock) = self.lock(folder)?;
        let (entries, _) = load(&dir, decl)?;
        let mut sorted: Vec<(String, Value)> = entries.into_iter().filter(|(k, _)| after.is_none_or(|a| k.as_str() > a)).collect();
        sorted.sort_by(|a, b| a.0.cmp(&b.0));
        let mut reply = DeviceStateReply::default();
        let mut size = 0;
        let mut rest = sorted.into_iter().peekable();
        while let Some((key, value)) = rest.next() {
            let more = Value::from(key.as_str()).to_string().len() + value.to_string().len() + 2;
            // a large entry after many small ones starts a page of its own: the reply is one message line
            if size + more > PAGE_LINE {
                if let Some((last, _)) = reply.entries.last_key_value() {
                    reply.next = Some(last.clone());
                    break;
                }
            }
            size += more;
            reply.entries.insert(key.clone(), value);
            if size >= STATE_PAGE && rest.peek().is_some() {
                reply.next = Some(key);
                break;
            }
        }
        Ok(reply)
    }

    /// The new document is the old one with `set` put and `remove` taken out.
    fn write(&self, folder: &str, decl: &StateDecl, set: BTreeMap<String, Value>, remove: &[String]) -> Result<(), RpcError> {
        let (dir, _lock) = self.lock(folder)?;
        let path = file_of(&dir, decl);
        let (mut entries, existed) = load(&dir, decl)?;
        let before = entries.clone();
        for key in remove {
            entries.remove(key);
        }
        entries.extend(set);
        if existed && entries == before {
            return Ok(());
        }
        store(&path, decl, &entries)
    }

    /// The entries of a document of no account and no vault, as the core itself reads it: `None` when it has none yet. It
    /// takes no lock and makes nothing, as a file is written whole or not at all; a damaged one is left for the add-on's read.
    pub fn document(&self, document: &str) -> Result<Option<Entries>, RpcError> {
        let decl = self.decl(document)?;
        let dir = self.dir.join(folder_name(None, None));
        match std::fs::symlink_metadata(&dir) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(internal("could not look at", &dir, &e)),
            Ok(_) => fsutil::ensure_no_links(&self.data_root.join("shale"), &dir).map_err(|e| internal("could not use", &dir, &e))?,
        }
        match look(&dir, decl)? {
            Ok((entries, existed)) => Ok(existed.then_some(entries)),
            Err(why) => Err(damaged(&file_of(&dir, decl), &why)),
        }
    }

    /// Changes a document of no account and no vault while its folder is locked, without waiting for it. `change` gets the
    /// document (`None` while there is none) and gives the entries to put.
    pub fn change_now(self, document: &str, change: impl FnOnce(Option<Entries>) -> Result<Entries, String>) -> Result<(), String> {
        let store_now = self.without_waiting();
        let decl = store_now.decl(document).map_err(|e| e.message)?;
        let (dir, _lock) = store_now.lock(&folder_name(None, None)).map_err(|e| e.message)?;
        let (mut entries, existed) = load(&dir, decl).map_err(|e| e.message)?;
        let put = change(existed.then(|| entries.clone()))?;
        if put.is_empty() {
            return Ok(());
        }
        entries.extend(put);
        store(&file_of(&dir, decl), decl, &entries).map_err(|e| e.message)
    }

    /// The folders of the add-on, with their names.
    fn folders(&self) -> Result<Vec<(String, PathBuf)>, RpcError> {
        let rd = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(internal("could not list", &self.dir, &e)),
        };
        let mut out = Vec::new();
        for entry in rd {
            let entry = entry.map_err(|e| internal("could not list", &self.dir, &e))?;
            if let (Ok(kind), Some(name)) = (entry.file_type(), entry.file_name().to_str()) {
                if kind.is_dir() {
                    out.push((name.to_string(), entry.path()));
                }
            }
        }
        Ok(out)
    }

    /// Removes the files of the account's folders that `of` takes; the folders and their locks stay.
    fn remove_files(&self, folders: Vec<(String, PathBuf)>, of: impl Fn(&str) -> bool) -> Result<(), RpcError> {
        for (name, dir) in folders {
            let (_, lock) = self.lock(&name)?;
            let rd = std::fs::read_dir(&dir).map_err(|e| internal("could not list", &dir, &e))?;
            for entry in rd.flatten() {
                if entry.file_name().to_str().is_some_and(&of) {
                    std::fs::remove_file(entry.path()).map_err(|e| internal("could not remove", &entry.path(), &e))?;
                }
            }
            drop(lock);
        }
        Ok(())
    }

    /// Every document of the account, in every vault, with what was kept of damaged ones.
    fn forget(&self, account: &str) -> Result<(), RpcError> {
        // the old files first: one that stayed would be taken over again, so it is noted that the account is forgotten
        let old = self.remove_old(|old| old.of_account(account));
        match &old {
            Ok(()) => self.drop_mark(FORGOTTEN, account)?,
            Err(_) => self.note(FORGOTTEN, account)?,
        }
        let start = format!("{}.", part(Some(account)));
        let mine = self.folders()?.into_iter().filter(|(n, _)| n.starts_with(&start)).collect();
        self.remove_files(mine, |f| f != ".lock")?;
        self.drop_mark(REMOVED, account)?;
        old
    }

    fn mark(&self, kind: &str, account: &str) -> PathBuf {
        self.dir.join(format!("{kind}{}", part(Some(account))))
    }

    fn marked(&self, kind: &str, account: &str) -> bool {
        !matches!(std::fs::symlink_metadata(self.mark(kind, account)), Err(e) if e.kind() == ErrorKind::NotFound)
    }

    /// Whether the account is noted as removed and not yet forgotten.
    pub fn is_removed(&self, account: &str) -> bool {
        self.marked(REMOVED, account)
    }

    /// Notes a removed account that is forgotten later (EXT-489). It takes no lock.
    pub fn note_removed(&self, account: &str) -> Result<(), RpcError> {
        self.note(REMOVED, account)
    }

    /// Whether some account waits to be forgotten. In doubt one does.
    pub fn has_notes(&self) -> bool {
        match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries.into_iter().any(|e| e.map_or(true, |e| e.file_name().to_str().is_none_or(|n| n.starts_with(FORGOTTEN) || n.starts_with(REMOVED)))),
            Err(e) => e.kind() != ErrorKind::NotFound,
        }
    }

    /// Whether the account was forgotten and some of its old files may still be there.
    pub fn is_forgotten(&self, account: &str) -> bool {
        self.marked(FORGOTTEN, account)
    }

    fn note(&self, kind: &str, account: &str) -> Result<(), RpcError> {
        let top = self.data_root.join("shale");
        for dir in [top.clone(), top.join(FOLDER), self.dir.clone()] {
            std::fs::create_dir_all(&dir).map_err(|e| internal("could not make", &dir, &e))?;
        }
        fsutil::ensure_no_links(&top, &self.dir).map_err(|e| internal("could not use", &self.dir, &e))?;
        let note = self.mark(kind, account);
        fsutil::write_atomic_private(&note, account.as_bytes()).map_err(|e| internal("could not write", &note, &e))
    }

    fn drop_mark(&self, kind: &str, account: &str) -> Result<(), RpcError> {
        let note = self.mark(kind, account);
        match std::fs::remove_file(&note) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(internal("could not remove", &note, &e)),
            _ => Ok(()),
        }
    }

    /// Removes the old files of an account that was forgotten while they could not be removed.
    fn finish_forgetting(&self, account: &str) -> Result<(), RpcError> {
        if self.is_removed(account) {
            return self.forget(account);
        }
        if !self.is_forgotten(account) {
            return Ok(());
        }
        self.remove_old(|old| old.of_account(account))?;
        self.drop_mark(FORGOTTEN, account)
    }

    /// Tries again for every account that was forgotten while its old files stayed; what fails is logged and tried later.
    pub fn retry_forgotten(&self) {
        let rd = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == ErrorKind::NotFound => return,
            Err(e) => return tracing::warn!("could not list {}: {e}", self.dir.display()),
        };
        let notes = rd.flatten().filter(|e| e.file_name().to_str().is_some_and(|n| n.starts_with(FORGOTTEN) || n.starts_with(REMOVED)));
        for account in notes.filter_map(|e| fsutil::read_to_string(e.path()).ok()) {
            if let Err(e) = self.finish_forgetting(&account) {
                tracing::warn!("the old files of a removed account: {}", e.message);
            }
        }
    }

    /// Every `cache` document, with what was kept of damaged ones. `data` stays.
    fn clear_cache(&self) -> Result<(), RpcError> {
        self.remove_old(|old| old.caches())?;
        let caches: Vec<String> = self.decls.iter().filter(|d| d.kind == StateKind::Cache).map(|d| format!("{}.json", d.id)).collect();
        self.remove_files(self.folders()?, |f| caches.iter().any(|c| f == c || f.strip_prefix(c.as_str()).is_some_and(|r| r.starts_with(".broken-"))))
    }

    fn size(&self) -> Result<u64, RpcError> {
        let folders = self.folders().unwrap_or_default();
        let kept: u64 = folders.iter().filter_map(|(_, d)| std::fs::read_dir(d).ok()).flat_map(|rd| rd.flatten()).filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
        let old = self.old.as_ref().map(|old| old.all()).transpose().map_err(|m| RpcError::new(INTERNAL_ERROR, m))?.unwrap_or_default();
        Ok(kept + old.iter().filter_map(|p| std::fs::symlink_metadata(p).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum::<u64>())
    }

    fn remove_old(&self, of: impl Fn(&dyn OldFiles) -> Result<Vec<PathBuf>, String>) -> Result<(), RpcError> {
        for path in self.old.as_deref().map(of).transpose().map_err(|m| RpcError::new(INTERNAL_ERROR, m))?.unwrap_or_default() {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(internal("could not remove", &path, &e)),
            }
        }
        Ok(())
    }
}

/// Writes the whole file of a document, when it is within its size.
fn store(path: &Path, decl: &StateDecl, entries: &Entries) -> Result<(), RpcError> {
    let bytes = serde_json::to_vec(&serde_json::json!({ "format": FORMAT, "entries": entries })).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
    if bytes.len() as u64 > decl.max_size {
        return Err(RpcError::new(INVALID_PARAMS, format!("{:?} would have {} bytes, more than the {} the manifest declares: nothing was written", decl.id, bytes.len(), decl.max_size)));
    }
    fsutil::refuse_link_at(path).and_then(|()| fsutil::write_atomic_private(path, &bytes)).map_err(|e| internal("could not write", path, &e))
}

fn file_of(dir: &Path, decl: &StateDecl) -> PathBuf {
    dir.join(format!("{}.json", decl.id))
}

/// Whether a damaged file of this document was kept in `dir`.
fn was_set_aside(dir: &Path, decl: &StateDecl) -> Result<Option<PathBuf>, RpcError> {
    let start = format!("{}.json.broken-", decl.id);
    let rd = std::fs::read_dir(dir).map_err(|e| internal("could not list", dir, &e))?;
    for entry in rd {
        let entry = entry.map_err(|e| internal("could not list", dir, &e))?;
        if entry.file_name().to_str().is_some_and(|n| n.starts_with(&start)) {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Keeps a damaged file beside its place, never over another one.
fn set_aside(path: &Path, why: &str) -> Result<PathBuf, RpcError> {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for n in 0..100 {
        let kept = path.with_file_name(format!("{name}.broken-{secs}-{n}"));
        match fsutil::rename_noreplace(path, &kept) {
            Ok(()) => return Ok(kept),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(damaged(path, &format!("{why} and could not be set aside ({e})"))),
        }
    }
    Err(damaged(path, why))
}

/// The entries of the document, and whether its file is there. No file is empty, unless a damaged one was set aside
/// (EXT-488); a file that cannot be read, is a link or is too big is left alone and says so. What the file holds may be
/// damaged: then why, and nothing is moved.
fn look(dir: &Path, decl: &StateDecl) -> Result<Result<(Entries, bool), String>, RpcError> {
    let path = file_of(dir, decl);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if decl.kind == StateKind::Data {
                if let Some(kept) = was_set_aside(dir, decl)? {
                    return Err(damaged(&kept, "is a damaged document that waits for the person"));
                }
            }
            return Ok(Ok((Entries::new(), false)));
        }
        Err(e) => return Err(internal("could not look at", &path, &e)),
    };
    if !meta.is_file() {
        return Err(damaged(&path, "is not a file"));
    }
    if meta.len() > decl.max_size {
        return Err(damaged(&path, "is bigger than the manifest declares"));
    }
    let bytes = fsutil::read(&path).map_err(|e| internal("could not read", &path, &e))?;
    let why = match serde_json::from_slice::<Value>(&bytes) {
        Ok(Value::Object(mut file)) => match file.get("format").and_then(Value::as_u64) {
            Some(f) if f > FORMAT => return Err(damaged(&path, "was written by a newer Shale")),
            Some(FORMAT) => match file.remove("entries") {
                Some(Value::Object(entries)) => return Ok(Ok((entries, true))),
                _ => "has no entries".to_string(),
            },
            _ => "names no format".to_string(),
        },
        Ok(_) => "is not an object".to_string(),
        Err(e) => format!("is not JSON ({e})"),
    };
    Ok(Err(why))
}

/// [`look`] under the folder's lock: a damaged file is set aside.
fn load(dir: &Path, decl: &StateDecl) -> Result<(Entries, bool), RpcError> {
    let why = match look(dir, decl)? {
        Ok(found) => return Ok(found),
        Err(why) => why,
    };
    let path = file_of(dir, decl);
    let kept = set_aside(&path, &why)?;
    match decl.kind {
        StateKind::Cache => {
            tracing::warn!("{} {why}: it is kept as {} and the cache starts empty", path.display(), kept.display());
            Ok((Entries::new(), false))
        }
        StateKind::Data => Err(damaged(&kept, &why)),
    }
}

#[path = "device_state_takeover.rs"]
mod takeover;
#[cfg(test)]
pub use takeover::stop_after;
pub use takeover::TakeOver;

#[cfg(test)]
#[path = "device_state_tests.rs"]
mod tests;
