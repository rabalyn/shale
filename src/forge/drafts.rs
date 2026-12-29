//! The unsent texts of the forge composer (FRG-187, owner decision of 2026-12-16): one file in Shale's own data folder on this computer, owner only from its creation
//! on (`fsutil::write_atomic_private`: a 0600 temporary file renamed over the old one, on Windows the user's own profile folder), never inside a vault, never in a
//! settings export, a sync or a sink (none of them reads this folder), and not encrypted.
//!
//! The file is the truth: every change reads it again, changes the one draft and writes it, under one lock of the process, so two windows of one process never overwrite
//! each other's drafts. Shale runs once per user (`instance`); where that lock cannot be taken a second Shale may run, and it reads the file again before each of its own writes
//! too, so what it loses is only a draft changed in the same instant. A file that cannot be read is set aside and kept (`vault_state::load`), never overwritten, and the
//! person is told; one of a newer Shale is not written to. The file is capped in drafts and bytes, and when it is full the new text is **not saved and the person is told**:
//! an older draft is never dropped. A draft carries the mark `sending since <time>` from before its write leaves until the forge's answer is known (FRG-183).
//!
//! The text of a draft is in no log line and in no `Debug` output.

use super::Act;
use crate::i18n::{tr, tr_args};
use crate::vault_state::{self, Versioned};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The most drafts the file holds.
pub const MAX_DRAFTS: usize = 60;
/// The most bytes of all drafts together.
pub const MAX_TOTAL_BYTES: usize = 2 * 1024 * 1024;

/// One unsent text with its target, as the file holds it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Draft {
    /// What the draft is for: the account, the target and the kind of write (one draft each).
    pub key: String,
    pub account: String,
    /// The write as the box would send it now; its text is what the person typed.
    pub act: Act,
    /// Seconds since 1970 of the first press of Send, while the answer is not known: a draft found with this mark is not known to have arrived (FRG-183).
    #[serde(default)]
    pub sending_since: Option<i64>,
    /// Seconds since 1970 of the first press of Send of this text, kept when the person sends it again after a look that did not find it, so that the next look still reaches back
    /// to the first write (an older file has none).
    #[serde(default)]
    pub first_press: Option<i64>,
    #[serde(default)]
    pub updated: i64,
}

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Draft({}, {}, sending: {})", self.key, self.act.name(), self.sending_since.is_some())
    }
}

impl Draft {
    fn bytes(&self) -> usize {
        serde_json::to_vec(self).map_or(usize::MAX, |v| v.len())
    }
}

#[derive(Serialize, Deserialize, Debug, Default)]
#[serde(default)]
struct File {
    version: u64,
    drafts: Vec<Draft>,
}

impl Versioned for File {
    const CURRENT: u64 = 1;
    const WHAT: &'static str = "unsent forge texts";
    fn step(_json: &mut Map<String, Value>, from: u64) {
        match from {
            // 0 → 1: the first format
            0 => {}
            _ => unreachable!("no migration from version {from}"),
        }
    }
}

/// One lock for all stores of the process: two windows never write at once.
static IO: Mutex<()> = Mutex::new(());

/// The file of drafts, or the reason why there is none. The default has no file: nothing is kept and sending is off (tests that do not care set their own).
#[derive(Default)]
pub struct Store {
    path: Option<PathBuf>,
    /// Why nothing may be written (the file would lie in the open vault).
    blocked: Option<String>,
    /// What the person is to be told about the file (a damaged one that was set aside), until the composer took it.
    problems: Mutex<Vec<String>>,
    /// What was told already: the same trouble found again on the next try is not told again.
    told: Mutex<Vec<String>>,
}

/// The folder of the drafts: its own folder, so that it can be made private.
pub fn default_path() -> Option<PathBuf> {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("forge-drafts").join("drafts.json"))
}

impl Store {
    /// The store over the file `path`.
    pub fn at(path: PathBuf) -> Store {
        Store { path: Some(path), blocked: None, problems: Mutex::default(), told: Mutex::default() }
    }

    /// Tells the store which vault is open: a file that would lie inside it is never written (the vault is synced, published and read by other programs).
    pub fn set_vault(&mut self, vault: Option<&Path>) {
        self.blocked = match (&self.path, vault) {
            (Some(path), Some(vault)) if inside(path, vault) => Some(tr("forge-drafts-in-vault")),
            _ => None,
        };
    }

    /// Whether drafts can be kept: the reason in words when not (no sending without a saved mark).
    pub fn ready(&self) -> Result<(), String> {
        match (&self.path, &self.blocked) {
            (None, _) => Err(tr("forge-drafts-nopath")),
            (_, Some(why)) => Err(why.clone()),
            _ => Ok(()),
        }
    }

    /// What the person is to be told, once.
    pub fn take_problems(&self) -> Vec<String> {
        std::mem::take(&mut *self.problems.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The file's path (for the tests that look at it).
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn locked<T>(&self, f: impl FnOnce(&Path) -> Result<T, String>) -> Result<T, String> {
        self.ready()?;
        let _io = IO.lock().unwrap_or_else(|e| e.into_inner());
        match &self.path {
            Some(path) => f(path),
            None => Err(tr("forge-drafts-nopath")),
        }
    }

    /// The file as it is now, whether it may be written, and whether it could not be read at all (it is there, and its content is not known: nothing may be taken for what it holds,
    /// and nothing written over it). A damaged file is set aside by `vault_state::load` and the person is told.
    fn read(&self, path: &Path) -> (File, bool, bool) {
        let loaded = vault_state::load::<File>(path);
        let unreadable = loaded.existed && !loaded.writable && loaded.bytes.is_none();
        if let Some(problem) = loaded.problem {
            let mut told = self.told.lock().unwrap_or_else(|e| e.into_inner());
            if !told.contains(&problem) {
                told.push(problem.clone());
                self.problems.lock().unwrap_or_else(|e| e.into_inner()).push(problem);
            }
        }
        (loaded.value, loaded.writable, unreadable)
    }

    /// The file, or the words of why it cannot be read.
    fn read_ok(&self, path: &Path) -> Result<File, String> {
        match self.read(path) {
            (_, _, true) => Err(tr("forge-drafts-unreadable")),
            (file, _, false) => Ok(file),
        }
    }

    fn write(path: &Path, mut file: File) -> Result<(), String> {
        file.version = File::CURRENT;
        if let Some(dir) = path.parent() {
            crate::fsutil::ensure_private_dir(dir).map_err(|e| tr_args("forge-drafts-write", &[("why", e.to_string().as_str())]))?;
        }
        crate::fsutil::write_atomic_private(path, &vault_state::to_bytes(&file)).map_err(|e| tr_args("forge-drafts-write", &[("why", e.to_string().as_str())]))
    }

    /// The draft `key`, if there is one.
    pub fn get(&self, key: &str) -> Result<Option<Draft>, String> {
        self.locked(|path| Ok(self.read_ok(path)?.drafts.into_iter().find(|d| d.key == key)))
    }

    /// Every draft of an account.
    pub fn of_account(&self, account: &str) -> Result<Vec<Draft>, String> {
        self.locked(|path| Ok(self.read_ok(path)?.drafts.into_iter().filter(|d| d.account == account).collect()))
    }

    /// Saves a draft (a new one, or the one with the same key replaced). Full: nothing is written and nothing older is dropped.
    pub fn put(&self, draft: Draft) -> Result<(), String> {
        self.locked(|path| {
            let (mut file, writable, _) = self.read(path);
            if !writable {
                return Err(tr("forge-drafts-readonly"));
            }
            match file.drafts.iter().position(|d| d.key == draft.key) {
                Some(i) => file.drafts[i] = draft,
                None => file.drafts.push(draft),
            }
            let total: usize = file.drafts.iter().map(Draft::bytes).sum();
            if file.drafts.len() > MAX_DRAFTS || total > MAX_TOTAL_BYTES {
                let (count, limit) = (file.drafts.len().to_string(), MAX_DRAFTS.to_string());
                return Err(tr_args("forge-drafts-full", &[("count", count.as_str()), ("limit", limit.as_str())]));
            }
            Store::write(path, file)
        })
    }

    /// Removes the draft `key` (exactly this one); nothing is written when it is not there.
    pub fn remove(&self, key: &str) -> Result<(), String> {
        self.remove_where(|d| d.key == key).map(|_| ())
    }

    /// Removes every draft of an account (it was removed, FRG-010); how many there were.
    pub fn remove_account(&self, account: &str) -> Result<usize, String> {
        self.remove_where(|d| d.account == account)
    }

    fn remove_where(&self, gone: impl Fn(&Draft) -> bool) -> Result<usize, String> {
        self.locked(|path| {
            let (mut file, writable, unreadable) = self.read(path);
            if unreadable {
                return Err(tr("forge-drafts-unreadable"));
            }
            let before = file.drafts.len();
            if !file.drafts.iter().any(&gone) {
                return Ok(0);
            }
            if !writable {
                return Err(tr("forge-drafts-readonly"));
            }
            file.drafts.retain(|d| !gone(d));
            let removed = before - file.drafts.len();
            Store::write(path, file).map(|()| removed)
        })
    }
}

/// Whether `file` lies inside the folder `vault`, both as they are on disk (links resolved, also for the part of the file's path that is not made yet).
fn inside(file: &Path, vault: &Path) -> bool {
    resolved(file).starts_with(resolved(vault))
}

/// The path with the links of its existing part resolved and the rest as it is.
fn resolved(path: &Path) -> PathBuf {
    let mut rest = Vec::new();
    let mut at = path;
    loop {
        if let Ok(real) = std::fs::canonicalize(at) {
            let mut out = crate::fsutil::plain_path(real);
            out.extend(rest.iter().rev());
            return out;
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_os_string());
                at = parent;
            }
            _ => return path.to_path_buf(),
        }
    }
}

/// The key of a draft: the account, the repository, what is written and its target.
pub fn key_of(account: &str, act: &Act) -> String {
    let target = match act {
        Act::Comment { kind, number, .. } => format!("comment|{}|{number}", kind.key_word()),
        Act::React { kind, number, comment, content, .. } => format!("react|{}|{number}|{}|{content}", kind.key_word(), comment.as_deref().unwrap_or("")),
        Act::CreateIssue { .. } => "new-issue".to_string(),
        Act::CreatePull { .. } => "new-pull".to_string(),
        Act::SetState { kind, number, .. } => format!("state|{}|{number}", kind.key_word()),
        Act::SetLabels { kind, number, .. } => format!("labels|{}|{number}", kind.key_word()),
    };
    format!("{account}|{}|{target}", act.repo())
}
