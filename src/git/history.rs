//! File history: snapshot commits of the notes, and the queries and actions that restore them
//! (SYNC-030…SYNC-046, CFG-066, ADR-0028).
//!
//! # Public API (for the history panel #472 and the sync wizard #469)
//!
//! Everything here runs `git` and belongs in a background job (JOB-001), except [`Schedule`],
//! [`HistoryConfig`], [`parse_message`], [`tracked`] and [`skipped`], which are pure.
//!
//! - [`locate`]`(git, vault, history_root) -> Result<Repo, String>`: the repository of a vault: its
//!   own `<vault>/.git`, or a separate git directory `<history_root>/<vault id>` (the vault ID is
//!   the file [`ID_FILE`], `.shale/history-id`). Nothing is written into the vault but that file.
//! - [`ensure`]`(&Repo) -> Result<bool, String>`: make a local-only repository (true: it was made).
//! - [`snapshot`]`(&Repo, &Options, &Request, &TreeLock, wait) -> Result<Outcome, String>`: commit the
//!   saved text of some paths.
//! - [`versions`]`(&Repo, &Path, limit) -> Result<Vec<Version>, String>`: the versions of a note,
//!   newest first, following renames.
//! - [`content_at`]`(&Repo, commit, &Path) -> Result<Vec<u8>, String>`: the file at a version.
//! - [`deleted`]`(&Repo, &Path /* vault */, limit) -> Result<Vec<Deleted>, String>` and
//!   [`deleted_content`]`(&Repo, &Deleted)`: the deleted notes and their last text.
//! - [`restored_name`]`(path, taken) -> PathBuf`: a free name for a restored note.
//! - The size of a local-only history is a line of Data usage (USE-025, `data_usage::scan::outside`).
//! - [`parse_message`]`(&str) -> Meta`: the trailers of a commit message ([`Reason`], device, paths).
//!
//! # Layout
//!
//! A vault without `.git` has the git directory `<data folder>/shale/history/<vault id>`: a normal
//! git directory (`HEAD` on `main`, `objects/`, `refs/`, `config` with `core.bare=false` and
//! `core.autocrlf=false`) plus a file `worktree` with the vault folder it belongs to. Git runs with
//! `--git-dir=<it> --work-tree=<vault>`.
//!
//! A vault with `.git` has a second history of that kind for the files the personal-data check holds back ([`held`], SYNC-245).

use super::{ensure_idle, names, Git, Options, Out, TreeLock};
use crate::git::TreeGuard;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// An argument list from anything that is a string or a path.
macro_rules! osv {
    ($($a:expr),* $(,)?) => { [$(OsString::from($a)),*] };
}

/// Where the histories of the vaults without `.git` live: `<data folder>/shale/history`.
pub fn default_root() -> PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("history")
}

/// The vault's ID, relative to the vault: 128 random bits in hex, one line. Synced with the vault
/// (ADR-0005), so the same vault has the same ID on every device.
pub const ID_FILE: &str = ".shale/history-id";

/// The file in a git directory that names the folder it belongs to.
pub(crate) const WORKTREE_FILE: &str = "worktree";

/// Names that no snapshot takes: Shale's temporary files and what cloud clients and network
/// shares make next to the notes (`*` is any text; compared without letter case).
const SKIPPED: &[&str] = &[".syncthing.*.tmp", ".stfolder", ".stversions", ".stignore", ".~lock.*#", "~$*", "*.tmp", "*.part", ".nfs*", ".fuse_hidden*", "*.icloud", "desktop.ini", ".ds_store", "thumbs.db"];

/// Every skipped glob: the hidden names of `shale-fsio` (`.shale-tmp-*`, `.shale-swap-*`, `.shale-case-*`, the one list that every snapshot, sync,
/// backup and export uses, DATA-021) and the names of other programs.
fn skipped_globs() -> impl Iterator<Item = &'static str> {
    shale_fsio::HIDDEN_GLOBS.iter().copied().chain(SKIPPED.iter().copied())
}

/// The history settings (CFG-066).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct HistoryConfig {
    /// Snapshots are made (SYNC-032).
    pub enabled: bool,
    /// At most one snapshot per note in this many minutes while typing (SYNC-033).
    pub coalesce_minutes: u32,
    /// A snapshot when a note had no change for this many seconds (SYNC-033).
    pub idle_seconds: u32,
    /// The history column beside a note is shown when there is room (HIST-003).
    pub show_panel: bool,
}

impl Default for HistoryConfig {
    fn default() -> Self {
        HistoryConfig { enabled: true, coalesce_minutes: 10, idle_seconds: 60, show_panel: true }
    }
}

impl HistoryConfig {
    /// The window in seconds, brought into 1 minute…1 day.
    pub fn coalesce_secs(&self) -> u64 {
        u64::from(self.coalesce_minutes.clamp(1, 1440)) * 60
    }

    /// The idle time in seconds, brought into 5 s…1 hour.
    pub fn idle_secs(&self) -> u64 {
        u64::from(self.idle_seconds.clamp(5, 3600))
    }
}

/// Why a snapshot was made (`Shale-Reason:`, SYNC-036).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Save,
    Idle,
    Close,
    Initial,
    Sync,
    Restore,
    Merge,
    Rename,
    Delete,
    /// an import wrote notes (IMP-072)
    Import,
    /// the one-time move of the source folders into the addons folder (ADDON-023)
    Move,
}

impl Reason {
    pub fn as_str(self) -> &'static str {
        match self {
            Reason::Save => "save",
            Reason::Idle => "idle",
            Reason::Close => "close",
            Reason::Initial => "initial",
            Reason::Sync => "sync",
            Reason::Restore => "restore",
            Reason::Merge => "merge",
            Reason::Rename => "rename",
            Reason::Delete => "delete",
            Reason::Import => "import",
            Reason::Move => "move",
        }
    }

    pub fn parse(s: &str) -> Option<Reason> {
        [Reason::Save, Reason::Idle, Reason::Close, Reason::Initial, Reason::Sync, Reason::Restore, Reason::Merge, Reason::Rename, Reason::Delete, Reason::Import, Reason::Move].into_iter().find(|r| r.as_str() == s.trim())
    }
}

/// What a commit message says (SYNC-036); every field but the subject is empty for a commit that
/// another program made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub subject: String,
    pub reason: Option<Reason>,
    pub device: Option<String>,
    pub paths: Vec<String>,
    /// The commit a restore went back to.
    pub restored: Option<String>,
}

/// Read the subject and the `Shale-…:` trailers of a commit message. A message without trailers
/// (made by another tool, or by an older Shale) gives its subject only.
pub fn parse_message(message: &str) -> Meta {
    let mut meta = Meta::default();
    let mut lines = message.lines();
    meta.subject = lines.next().unwrap_or("").trim().to_string();
    for line in lines {
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        match key.trim() {
            "Shale-Reason" => meta.reason = Reason::parse(value),
            "Shale-Device" if !value.is_empty() => meta.device = Some(value.to_string()),
            "Shale-Path" if !value.is_empty() => meta.paths.push(value.to_string()),
            "Shale-Restored" if !value.is_empty() => meta.restored = Some(value.to_string()),
            _ => {}
        }
    }
    meta
}

/// The trailers of a message (the paragraph after the subject).
pub(super) fn trailers(reason: Reason, device: &str, paths: &[String], restored: Option<&str>) -> String {
    let clean = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>();
    let mut out = format!("Shale-Reason: {}\nShale-Device: {}", reason.as_str(), clean(device));
    for p in paths {
        if !p.chars().any(char::is_control) {
            out.push_str(&format!("\nShale-Path: {p}"));
        }
    }
    if let Some(r) = restored {
        out.push_str(&format!("\nShale-Restored: {}", clean(r)));
    }
    out
}

/// `*` matches any text; the rest matches itself, letter case ignored.
fn glob_match(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
            Some((c, rest)) => t.first().is_some_and(|x| x == c) && go(rest, &t[1..]),
        }
    }
    let (p, t): (Vec<char>, Vec<char>) = (pattern.to_lowercase().chars().collect(), text.to_lowercase().chars().collect());
    go(&p, &t)
}

/// A path no snapshot takes: a skipped name (SYNC-034) anywhere in it, or a device-local file of
/// `.shale/` (`state.json`, `state-private.json`, `undo/`, `media-hashes.json`, `personal-scan.json`, `person-colours.json` and a copy of it).
pub fn skipped(rel: &Path) -> bool {
    let names: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if names.first().is_some_and(|n| n == ".shale")
        && names.get(1).is_some_and(|n| n == "undo" || n == "state.json" || n.starts_with("state-private") || n == "media-hashes.json" || n == "personal-scan.json" || n.starts_with("person-colours") || n.starts_with("groups-seen"))
    {
        return true;
    }
    names.iter().any(|n| skipped_globs().any(|p| glob_match(p, n)))
}

/// A path a snapshot takes: a note, a drawing (VAULT-002) or a text file (VAULT-061, [`text_wanted`]) outside hidden folders and not skipped.
pub fn tracked(rel: &Path) -> bool {
    !matches!(crate::vault::kind_of(rel), crate::vault::FileKind::Other) && !rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) && !skipped(rel)
}

// Tests: how many git programs the purge started on this thread, through `Repo::run` and its own `exec` (work, not time).
#[cfg(test)]
thread_local!(pub(crate) static GIT_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// The repository of one vault: the git to run, the vault, and the git directory when it is not
/// the vault's own `.git`.
#[derive(Clone, Debug)]
pub struct Repo {
    pub git: Git,
    pub vault: PathBuf,
    /// None: the vault's own `.git` (syncing or an existing repository).
    pub git_dir: Option<PathBuf>,
}

impl Repo {
    /// `git -C <vault> [--git-dir=… --work-tree=…] args…`, not started.
    pub(crate) fn command(&self, args: &[OsString]) -> super::GitCommand {
        let mut all: Vec<OsString> = vec![];
        if let Some(gd) = &self.git_dir {
            let mut a = OsString::from("--git-dir=");
            a.push(gd);
            let mut w = OsString::from("--work-tree=");
            w.push(&self.vault);
            all.extend([a, w]);
        }
        all.extend(args.iter().cloned());
        let refs: Vec<&OsStr> = all.iter().map(OsString::as_os_str).collect();
        self.git.command(&self.vault, &refs)
    }

    /// Run `git -C <vault> [--git-dir=… --work-tree=…] args…`.
    pub(crate) fn run(&self, args: &[OsString]) -> Result<Out, String> {
        #[cfg(test)]
        GIT_RUNS.with(|c| c.set(c.get() + 1));
        let o = self.command(args).output().map_err(|e| format!("git could not be started ({}): {e}", self.git.program.display()))?;
        Ok(Out { ok: o.status.success(), stdout: o.stdout, stderr: super::hide_passwords(String::from_utf8_lossy(&o.stderr).trim()) })
    }

    /// Tests: run git in the repository and return its stdout.
    #[cfg(test)]
    pub(crate) fn run_for_test(&self, args: &[&str]) -> String {
        let a: Vec<OsString> = args.iter().map(OsString::from).collect();
        String::from_utf8_lossy(&self.run(&a).unwrap().stdout).into_owned()
    }

    /// Run and require success; the error is git's own message.
    pub(crate) fn ok(&self, args: &[OsString]) -> Result<Out, String> {
        let o = self.run(args)?;
        if o.ok {
            Ok(o)
        } else {
            let what = args.iter().take(3).map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ");
            Err(if o.stderr.is_empty() { format!("git {what} failed") } else { format!("git {what}: {}", o.stderr) })
        }
    }

    /// `-c user.name=… -c user.email=…` when git has no identity.
    pub(crate) fn identity(&self) -> Result<Vec<OsString>, String> {
        let mut out = vec![];
        if self.run(&osv!["config", "user.name"])?.text().is_empty() {
            out.extend(osv!["-c", "user.name=Shale"]);
        }
        if self.run(&osv!["config", "user.email"])?.text().is_empty() {
            out.extend(osv!["-c", "user.email=shale@localhost"]);
        }
        Ok(out)
    }
}

/// An argument list from anything that is a string or a path.
macro_rules! osv {
    ($($a:expr),* $(,)?) => { [$(OsString::from($a)),*] };
}

/// The day of each file that the commits `from..to` changed, as the newest of them that changed it records it: the author's date in the author's own
/// time zone, so that every computer works out the same day (PPL-051). Merge commits say nothing of their own.
pub fn commit_days(git: &crate::git::Git, vault: &Path, from: &str, to: &str) -> Result<std::collections::BTreeMap<PathBuf, String>, String> {
    let range = format!("{from}..{to}");
    let log = git.ok(vault, &["log", "--no-merges", "--no-renames", "--name-only", "-z", "--date=short", "--format=%x01%ad", range.as_str()].map(OsStr::new))?;
    let (mut days, mut day) = (std::collections::BTreeMap::new(), String::new());
    for token in log.stdout.split(|b| *b == 0) {
        let mut token = token.strip_prefix(b"\n").unwrap_or(token);
        if let Some(head) = token.strip_prefix(b"\x01") {
            let end = head.iter().position(|b| *b == b'\n').unwrap_or(head.len());
            day = String::from_utf8_lossy(&head[..end]).into_owned();
            token = head.get(end + 1..).unwrap_or_default();
        }
        for path in names::paths(token)? {
            days.entry(path).or_insert_with(|| day.clone());
        }
    }
    Ok(days)
}

/// The ID of the vault, if it has one.
pub fn vault_id(vault: &Path) -> Option<String> {
    let text = crate::fsutil::read_to_string(vault.join(ID_FILE)).ok()?;
    let id = text.trim();
    (id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())).then(|| id.to_ascii_lowercase())
}

/// The ID of the vault; a vault without one gets one (written to [`ID_FILE`]). The file is
/// written under the vault's lock, taken here: a caller that holds it already uses
/// [`ensure_vault_id_held`] (the lock is not re-entrant).
pub fn ensure_vault_id(vault: &Path) -> Result<String, String> {
    match vault_id(vault) {
        Some(i) => Ok(i),
        None => ensure_vault_id_held(&id_guard(vault)?, vault),
    }
}

/// [`ensure_vault_id`] for a caller that holds the vault's lock.
pub fn ensure_vault_id_held(tree: &TreeGuard, vault: &Path) -> Result<String, String> {
    if let Some(i) = vault_id(vault) {
        return Ok(i);
    }
    let i = new_id();
    write_id(tree, vault, &i)?;
    Ok(i)
}

/// How long the writing of a vault's ID waits for the vault's lock.
const ID_WAIT: Duration = Duration::from_secs(2);

/// What the writing of a vault's ID says while another holder has the vault's lock.
pub(crate) const ID_BUSY: &str = "the vault's ID could not be written: the files of the vault are busy, try again in a moment";

fn id_guard(vault: &Path) -> Result<TreeGuard, String> {
    TreeLock::for_vault(vault).hold_for(ID_WAIT).ok_or_else(|| ID_BUSY.to_string())
}

/// [`id_guard`] for the window's thread: tried once, never waited for (PERF-027).
fn try_id_guard(vault: &Path) -> Result<TreeGuard, String> {
    TreeLock::for_vault(vault).try_hold().ok_or_else(|| ID_BUSY.to_string())
}

/// [`ensure_vault_id`] for the window's thread: it does not wait, and says [`ID_BUSY`] when the ID would have to be written while the lock is held.
pub fn try_ensure_vault_id(vault: &Path) -> Result<String, String> {
    match vault_id(vault) {
        Some(i) => Ok(i),
        None => ensure_vault_id_held(&try_id_guard(vault)?, vault),
    }
}

fn new_id() -> String {
    crate::random::random_hex(16)
}

fn same_folder(a: &Path, b: &Path) -> bool {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    canon(a) == canon(b)
}

/// The repository of `vault` (SYNC-030, SYNC-031). A vault with `.git` uses it. Otherwise the
/// repository is `<history_root>/<vault id>`; a vault without an ID gets one (written to
/// [`ID_FILE`]), and so does a copy of a vault whose original still exists with the same ID.
/// The repository itself is made by [`ensure`].
pub fn locate(git: &Git, vault: &Path, history_root: &Path) -> Result<Repo, String> {
    if super::uses_repo(vault) {
        return Ok(Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None });
    }
    Ok(Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: Some(local_git_dir(vault, history_root)?) })
}

/// [`locate`] for the window's thread: it does not wait, and says [`ID_BUSY`] when the ID would have to be written while the lock is held.
pub fn try_locate(git: &Git, vault: &Path, history_root: &Path) -> Result<Repo, String> {
    if super::uses_repo(vault) {
        return Ok(Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None });
    }
    Ok(Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: Some(try_local_git_dir(vault, history_root)?) })
}

/// [`locate`] for a caller that holds the vault's lock.
pub fn locate_held(tree: &TreeGuard, git: &Git, vault: &Path, history_root: &Path) -> Result<Repo, String> {
    if super::uses_repo(vault) {
        return Ok(Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None });
    }
    Ok(Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: Some(local_git_dir_held(tree, vault, history_root)?) })
}

/// The git directory a vault without `.git` has: `<history_root>/<vault id>` (SYNC-031). A vault
/// without an ID gets one (written to [`ID_FILE`]), and so does a copy of a vault whose original
/// still exists with the same ID. The wizard's move of a repository out of the vault (SYNC-063)
/// uses it too.
pub fn local_git_dir(vault: &Path, history_root: &Path) -> Result<PathBuf, String> {
    local_git_dir_with(vault, history_root, |id| write_id(&id_guard(vault)?, vault, id))
}

/// [`local_git_dir`] for the window's thread: it does not wait (see [`try_locate`]).
pub fn try_local_git_dir(vault: &Path, history_root: &Path) -> Result<PathBuf, String> {
    local_git_dir_with(vault, history_root, |id| write_id(&try_id_guard(vault)?, vault, id))
}

/// [`local_git_dir`] for a caller that holds the vault's lock.
pub fn local_git_dir_held(tree: &TreeGuard, vault: &Path, history_root: &Path) -> Result<PathBuf, String> {
    local_git_dir_with(vault, history_root, |id| write_id(tree, vault, id))
}

fn local_git_dir_with(vault: &Path, history_root: &Path, write: impl Fn(&str) -> Result<(), String>) -> Result<PathBuf, String> {
    let mut id = match vault_id(vault) {
        Some(i) => i,
        None => {
            let i = new_id();
            write(&i)?;
            i
        }
    };
    // a copy has the ID of a folder that is still there, and gets a new one (a new ID is not taken)
    if owned_elsewhere(history_root, &id, vault) {
        id = new_id();
        write(&id)?;
    }
    Ok(history_root.join(id))
}

/// Is `<history_root>/<id>` the history of another folder that is still there with this ID (so `vault` is a copy of it)?
fn owned_elsewhere(history_root: &Path, id: &str, vault: &Path) -> bool {
    let owner = crate::fsutil::read_to_string(history_root.join(id).join(WORKTREE_FILE)).ok().map(|s| PathBuf::from(s.trim()));
    owner.is_some_and(|o| !same_folder(&o, vault) && o.is_dir() && vault_id(&o).as_deref() == Some(id))
}

fn write_id(tree: &TreeGuard, vault: &Path, id: &str) -> Result<(), String> {
    tree.covers(vault).map_err(|e| format!("could not write {}: {e}", vault.join(ID_FILE).display()))?;
    // `.shale` as a link would send the write out of the vault (SEC-047)
    let p = crate::vault::write_path(vault, &vault.join(ID_FILE)).map_err(|e| format!("could not write {}: {e}", vault.join(ID_FILE).display()))?;
    if let Some(d) = p.parent() {
        crate::fsutil::make_dirs_in(vault, d).map_err(|e| format!("could not make {}: {e}", d.display()))?;
    }
    crate::fsutil::write_atomic_in(vault, &p, format!("{id}\n").as_bytes()).map_err(|e| format!("could not write {}: {e}", p.display()))
}

/// Make the repository of a local-only history when it is not there, and say where it works
/// (SYNC-044: the caller then makes the first snapshot). True: it was made now.
pub fn ensure(repo: &Repo) -> Result<bool, String> {
    let Some(gd) = &repo.git_dir else { return Ok(false) };
    let made = !gd.join("HEAD").exists();
    if made {
        std::fs::create_dir_all(gd).map_err(|e| format!("could not make {}: {e}", gd.display()))?;
        repo.ok(&osv!["init", "--quiet"])?;
        // a work tree is given with every command: the exact bytes of the notes, not git's line endings
        repo.ok(&osv!["config", "core.bare", "false"])?;
        repo.ok(&osv!["config", "core.autocrlf", "false"])?;
        repo.ok(&osv!["symbolic-ref", "HEAD", "refs/heads/main"])?;
    }
    let want = repo.vault.canonicalize().unwrap_or_else(|_| repo.vault.clone());
    if crate::fsutil::read_to_string(gd.join(WORKTREE_FILE)).ok().map(|s| PathBuf::from(s.trim())).as_deref() != Some(want.as_path()) {
        crate::fsutil::write_atomic_follow(&gd.join(WORKTREE_FILE), want.to_string_lossy().as_bytes()).map_err(|e| format!("could not write {}: {e}", gd.join(WORKTREE_FILE).display()))?;
    }
    Ok(made)
}

/// What to snapshot, and why.
#[derive(Clone, Debug)]
pub struct Request {
    /// Vault-relative paths (a folder stands for the notes and drawings in it); empty with
    /// [`Reason::Initial`]: every note and drawing.
    pub paths: Vec<PathBuf>,
    pub reason: Reason,
    /// The commit a restore went back to.
    pub restored: Option<String>,
    /// The notes of the open vault, for the personal-data check (SYNC-246); None: the check opens the vault itself.
    pub(crate) open: Option<crate::git::seen::OpenNotes>,
}

impl Request {
    pub fn new(reason: Reason, paths: Vec<PathBuf>) -> Request {
        Request { paths, reason, restored: None, open: None }
    }

    /// The same request, judged with the notes of the open vault.
    pub(crate) fn judged_by(mut self, open: Option<crate::git::seen::OpenNotes>) -> Request {
        self.open = open;
        self
    }
}

/// What a snapshot did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A commit with this id was made.
    Committed(String),
    /// The paths equal what is committed: no commit.
    Unchanged,
    /// Not now (the tree lock, `index.lock`, a merge or a rebase in progress, a detached HEAD):
    /// ask again later.
    Busy(String),
}

/// `*?[\` of a folder name made literal for a glob pathspec: on the bytes of the name (the escaped characters are ASCII), so a name that is not UTF-8 stays what it is (#1484).
fn glob_escape(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for b in s {
        if b"*?[\\".contains(b) {
            out.push(b'\\');
        }
        out.push(*b);
    }
    out
}

/// The pathspecs of a request: literal files, and for a folder the glob specs of the notes and
/// drawings below it (one `git add` per group, since a pathspec that matches nothing fails the whole add).
struct Plan {
    literal: Vec<OsString>,
    globs: Vec<Vec<OsString>>,
}

fn excludes() -> Vec<OsString> {
    let mut out = vec![OsString::from(":(exclude,glob)**/.*"), OsString::from(":(exclude,glob)**/.*/**")];
    for p in skipped_globs() {
        out.push(format!(":(exclude,glob,icase)**/{p}").into());
        out.push(format!(":(exclude,glob,icase)**/{p}/**").into());
    }
    out
}

/// One `git add` per kind: a pathspec that matches nothing makes git add nothing at all. `dir` is the folder (empty: the vault), as its bytes.
fn kind_globs(dir: &Path) -> Vec<Vec<OsString>> {
    let mut base = b":(icase,glob)".to_vec();
    if !dir.as_os_str().is_empty() {
        base.extend(glob_escape(&names::bytes_of(dir)));
        base.push(b'/');
    }
    ["*.md", "*.excalidraw", "*.canvas"]
        .iter()
        .map(|g| {
            let mut spec = base.clone();
            spec.extend(format!("**/{g}").bytes());
            let mut v: Vec<OsString> = vec![names::os_string(spec)];
            v.extend(excludes());
            v
        })
        .collect()
}

impl Plan {
    fn all(&self) -> Vec<OsString> {
        let mut out: Vec<OsString> = vec![];
        for s in self.literal.iter().chain(self.globs.iter().flatten()) {
            if !out.contains(s) {
                out.push(s.clone());
            }
        }
        out
    }
}

/// Is the file `p` taken by a snapshot for `reason`? A note or a drawing always; a text file (an editable one is kept like a note, EDIT-315) only
/// when it is not over the size limit and either a save of it asks or the history knows it already, so a snapshot of a rename or an import
/// never takes the text files of a vault into the history.
fn text_wanted(repo: &Repo, p: &Path, abs: &Path, reason: Reason) -> Result<bool, String> {
    if crate::vault::kind_of(p) != crate::vault::FileKind::Text {
        return Ok(true);
    }
    if abs.metadata().map_or(true, |m| m.len() > crate::limits::MAX_TEXT_FILE_BYTES as u64) {
        return Ok(false);
    }
    if matches!(reason, Reason::Save | Reason::Idle | Reason::Close | Reason::Restore) {
        return Ok(true);
    }
    let known = repo.run(&osv!["--literal-pathspecs", "ls-files", "-z", "--", names::arg(p)])?;
    Ok(known.ok && !known.stdout.is_empty())
}

/// `away`: the drives inside the vault that are not there (SYNC-264): nothing below them is taken, so their files are not deleted ones.
fn plan(repo: &Repo, req: &Request, away: &[PathBuf]) -> Result<Plan, String> {
    let mut plan = Plan { literal: vec![], globs: vec![] };
    if req.reason == Reason::Initial {
        plan.globs.extend(kind_globs(Path::new("")));
        return Ok(plan);
    }
    let mut seen = HashSet::new();
    for p in &req.paths {
        if !seen.insert(p.clone()) || p.as_os_str().is_empty() || p.is_absolute() || p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            continue;
        }
        if away.iter().any(|a| p.starts_with(a)) {
            continue;
        }
        let abs = repo.vault.join(p);
        if abs.is_dir() {
            if !skipped(p) && !p.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
                plan.globs.extend(kind_globs(p));
            }
        } else if abs.symlink_metadata().is_ok() {
            if tracked(p) && text_wanted(repo, p, &abs, req.reason)? {
                plan.literal.push(names::literal(p));
            }
        } else if !skipped(p) && !p.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) && !away.iter().any(|a| a.starts_with(p)) {
            // gone: only what the repository knows can change (a deletion or the old side of a move)
            let known = repo.run(&osv!["--literal-pathspecs", "ls-files", "-z", "--", names::arg(p)])?;
            let listed: Vec<&[u8]> = known.stdout.split(|b| *b == 0).filter(|n| !n.is_empty()).collect();
            let is_file = listed.len() == 1 && listed[0] == names::bytes_of(p).as_slice();
            if known.ok && !listed.is_empty() && (!is_file || tracked(p)) {
                plan.literal.push(names::literal(p));
            }
        }
    }
    Ok(plan)
}

fn subject(req: &Request) -> String {
    let names: Vec<String> = req.paths.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect();
    match (req.reason, names.as_slice()) {
        (Reason::Initial, _) => "Start of the history".to_string(),
        (Reason::Move, _) => crate::addons::migrate::COMMIT_SUBJECT.to_string(),
        (Reason::Rename, [a, b]) => format!("Rename {a} to {b}"),
        // the moved path first, its new place second, then the notes whose links were updated
        (Reason::Rename, [a, b, more @ ..]) => format!("Rename {a} to {b}, {} link update(s)", more.len()),
        (Reason::Rename, n) => format!("Rename {} file(s)", n.len()),
        (Reason::Delete, [a]) => format!("Delete {a}"),
        (Reason::Delete, n) => format!("Delete {} file(s)", n.len()),
        (Reason::Restore, [a]) => format!("Restore {a}"),
        (Reason::Restore, n) => format!("Restore {} file(s)", n.len()),
        (_, [a]) => format!("Snapshot of {a}"),
        (_, n) => format!("Snapshot of {} files", n.len()),
    }
}

fn busy(e: String) -> Result<Outcome, String> {
    if e.contains("index.lock") || e.contains("Unable to create") {
        Ok(Outcome::Busy(e))
    } else {
        Err(e)
    }
}

/// Commit the saved text of the paths of `req` (SYNC-033…SYNC-036): `git add -A` and a commit of
/// those paths only, so other staged changes stay as they are; no fetch, no push. Takes the tree
/// lock for the time it runs and gives up after `wait` (then [`Outcome::Busy`]). A local-only
/// repository is made first ([`ensure`]), with one [`Reason::Initial`] snapshot of the vault.
pub fn snapshot(repo: &Repo, opts: &Options, req: &Request, tree: &TreeLock, wait: Duration) -> Result<Outcome, String> {
    // SYNC-246: what the personal-data check knows of the vault is brought up to date before the files are held; under the hold it only compares stamps
    if held::applies(repo) {
        let _ = crate::git::seen::current(&repo.vault, &opts.private_folders, req.open.as_ref());
    }
    let Some(held) = tree.hold_for(wait) else { return Ok(Outcome::Busy("the vault's files are in use".into())) };
    snapshot_held(&held, repo, opts, req)
}

/// Like [`snapshot`], for a caller that holds the tree lock already (the window while it moves a
/// note to the trash).
pub fn snapshot_held(tree: &TreeGuard, repo: &Repo, opts: &Options, req: &Request) -> Result<Outcome, String> {
    let _flow = tracing::info_span!("flow.history_snapshot", peer = "git").entered();
    // SYNC-265: before anything is made or read: the files of a vault that is not there are not deleted ones
    if let Err(e) = crate::vault::place::check(&repo.vault) {
        return Ok(Outcome::Busy(e.to_string()));
    }
    let made = ensure(repo)?;
    if repo.git_dir.is_none() {
        // SYNC-200: a pull that did not finish is put right here too: with sync off no sync does it, and the history would stop without a word
        match super::interrupted::put_right_left_over(tree, &repo.git, &repo.vault, &opts.stamp) {
            Err(e) => return Ok(Outcome::Busy(format!("{e} (sync paused)"))),
            // (told once; the next try commits)
            Ok(saved) if !saved.shelved.is_empty() => return Ok(Outcome::Busy(saved.told("a pull that did not finish was put right (sync paused)".into()))),
            Ok(_) => {}
        }
        if let Err(e) = ensure_idle(&repo.git, &repo.vault) {
            return Ok(Outcome::Busy(e));
        }
    }
    if req.reason == Reason::Initial && !made {
        return Ok(Outcome::Unchanged); // the history has a start already (SYNC-044)
    }
    if made && req.reason != Reason::Initial {
        // the first snapshot of a new history is the vault as it is (SYNC-044), then this one
        let first = Request::new(Reason::Initial, vec![]);
        if let Outcome::Busy(why) = commit(tree, repo, opts, &first)? {
            return Ok(Outcome::Busy(why));
        }
    }
    let done = commit(tree, repo, opts, req)?;
    // SYNC-264: a vault that never syncs has the rule of its drives too. Only after a step that committed, or once when there is no note yet: the tracked files are
    // listed for it. A note that cannot be written takes nothing from the step
    let ended = matches!(done, Outcome::Committed(_)) || (matches!(done, Outcome::Unchanged) && !super::drives::noted(&repo.vault));
    if ended {
        if let Err(e) = super::drives::note_listed(&repo.vault, || Ok(repo.ok(&osv!["ls-files", "-z"])?.stdout)) {
            tracing::warn!("{e}");
        }
    }
    Ok(done)
}

fn commit(tree: &TreeGuard, repo: &Repo, opts: &Options, req: &Request) -> Result<Outcome, String> {
    // the whole tree is taken: a note under a hidden name of an interrupted rename would be left out and look deleted (DATA-021)
    if req.reason == Reason::Initial && repo.git_dir.is_none() {
        if let Err(e) = super::settle_hidden_names(tree, &repo.vault, &|rel| super::tracks_below(&repo.git, &repo.vault, rel)) {
            return Ok(Outcome::Busy(e));
        }
    }
    let away = match super::drives::away(&repo.vault) {
        Ok(away) => away,
        Err(e) => return Ok(Outcome::Busy(e)),
    };
    let mut plan = plan(repo, req, &away)?;
    // the holding window (CHAT-443): young chat notes and their files are not committed yet
    let mut held = opts.holding.as_ref().map(|h| super::holding::held(&repo.vault, h)).unwrap_or_default();
    held.extend(away.iter().cloned());
    if !held.is_empty() {
        let held_specs: Vec<OsString> = held.iter().map(|p| super::literal_exclude(p)).collect();
        plan.literal.retain(|s| !held.iter().any(|p| *s == names::literal(p)));
        for g in &mut plan.globs {
            g.extend(held_specs.iter().cloned());
        }
    }
    // SYNC-245: what the personal-data check holds back goes to a second history, never to the branch that is pushed
    let split = held::applies(repo);
    let private = if split { held::ignored(repo, &mut plan.literal)? } else { vec![] };
    let specs = plan.all();
    if specs.is_empty() {
        let kept = if split { held::keep(repo, opts, req, &private)? } else { held::Kept::default() };
        return Ok(kept.outcome.unwrap_or(Outcome::Unchanged));
    }
    let in_vault = repo.git_dir.is_none();
    if in_vault {
        // SYNC-153: what only the person's staging area holds, of the paths that are taken now
        let mut groups: Vec<&[OsString]> = plan.globs.iter().map(Vec::as_slice).collect();
        groups.push(&plan.literal);
        super::staged::keep(tree, &repo.git, &repo.vault, &groups)?;
    }
    if let Some(early) = add(repo, &plan)? {
        return Ok(early);
    }
    if let Some(why) = went_away(repo, &specs, &away)? {
        return Ok(Outcome::Busy(why));
    }
    let mut d = osv!["diff", "--cached", "--name-only", "--no-renames", "-z", "--"].to_vec();
    d.extend(specs);
    // (the names as git gives them, bytes; SYNC-143: in the vault's own repository the names of a pair that the disk takes as one are never committed, the one file would be committed under
    // both. The separate history store is never pushed and has no such pair to fear: it keeps what was saved)
    let mut staged: Vec<PathBuf> = names::paths(&repo.ok(&d)?.stdout)?;
    if in_vault && !staged.is_empty() {
        let pair_names = super::same_name::head_pair_names(&repo.git, &repo.vault)?;
        staged.retain(|p| !pair_names.contains(p));
    }
    let (kept, public) = if split { held::separate(repo, opts, req, private, &mut staged)? } else { (held::Kept::default(), req.clone()) };
    if staged.is_empty() || matches!(kept.outcome, Some(Outcome::Busy(_))) {
        return Ok(kept.outcome.unwrap_or(Outcome::Unchanged));
    }
    let paths: Vec<String> = if req.reason == Reason::Initial { vec![] } else { public.paths.iter().map(|p| crate::vault::rel_to_string(p)).collect() };
    let mut msg = subject(&public);
    if in_vault {
        msg = format!("{}{msg}{}", opts.commit_prefix, opts.commit_suffix);
    }
    msg.push_str("\n\n");
    msg.push_str(&trailers(req.reason, &opts.host, &paths, req.restored.as_deref()));
    let mut c = repo.identity()?;
    c.extend(osv!["-c", "commit.gpgsign=false", "commit", "--quiet", "--no-verify", "-m", msg]);
    if in_vault {
        // only these paths, never what else is staged in the repository
        c.extend(osv!["--only", "--"]);
        c.extend(staged.iter().map(|n| names::literal(n)));
    }
    if let Err(e) = repo.ok(&c) {
        return busy(e);
    }
    let head = repo.ok(&osv!["rev-parse", "HEAD"])?.text();
    Ok(Outcome::Committed(head))
}

/// The look right after `git add` and before the commit (SYNC-265): did the vault, or a drive inside it that was there when the snapshot was planned (`away` were not),
/// go meanwhile? Git staged its files as deleted then: `specs` are taken back out of the index, and the reason is returned.
fn went_away(repo: &Repo, specs: &[OsString], away: &[PathBuf]) -> Result<Option<String>, String> {
    let why = match crate::vault::place::check(&repo.vault) {
        Err(e) => e.to_string(),
        Ok(()) => {
            let went: Vec<PathBuf> = super::drives::away(&repo.vault)?.into_iter().filter(|d| !away.contains(d)).collect();
            let Some(why) = super::drives::refusal(&repo.vault, &went) else { return Ok(None) };
            why
        }
    };
    let mut reset = osv!["reset", "--quiet", "--"].to_vec();
    reset.extend(specs.iter().cloned());
    repo.ok(&reset).map_err(|e| format!("{why}. What was prepared for the history could not be taken back: {e}"))?;
    Ok(Some(why))
}

/// `git add -A` of the plan; the outcome when the snapshot ends here.
fn add(repo: &Repo, plan: &Plan) -> Result<Option<Outcome>, String> {
    if !plan.literal.is_empty() {
        let mut a = osv!["add", "-A", "--"].to_vec();
        a.extend(plan.literal.iter().cloned());
        if let Err(e) = repo.ok(&a) {
            return busy(e).map(Some);
        }
    }
    for g in &plan.globs {
        let mut a = osv!["add", "-A", "--"].to_vec();
        a.extend(g.iter().cloned());
        let o = repo.run(&a)?;
        if !o.ok && !o.stderr.contains("did not match any files") {
            return busy(format!("git add: {}", o.stderr)).map(Some);
        }
    }
    Ok(None)
}

/// One version of a note (SYNC-043).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub commit: String,
    /// Seconds since 1970 (the committer date).
    pub time: i64,
    pub meta: Meta,
    /// The note's path at this version (it differs from today's after a rename).
    pub path: PathBuf,
    /// Lines added and removed; None for a binary file (SYNC-042).
    pub lines: Option<(u32, u32)>,
    pub binary: bool,
}

const RECORD: char = '\u{1e}';
const FIELD: char = '\u{1f}';
const LOG_FORMAT: &str = "--format=%x1e%H%x1f%ct%x1f%B";

/// The header of a log record (commit, time, message) and what follows it.
fn split_records(out: &[u8]) -> Vec<(String, i64, String, Vec<u8>)> {
    let mut records = vec![];
    for chunk in out.split(|b| *b == RECORD as u8).skip(1) {
        let Some(end) = chunk.iter().position(|b| *b == 0) else { continue };
        let head = String::from_utf8_lossy(&chunk[..end]).into_owned();
        let mut f = head.splitn(3, FIELD);
        let (commit, time, message) = (f.next().unwrap_or("").to_string(), f.next().unwrap_or("0").parse().unwrap_or(0), f.next().unwrap_or("").to_string());
        let rest = chunk[end + 1..].strip_prefix(b"\n").unwrap_or(&chunk[end + 1..]).to_vec();
        records.push((commit, time, message, rest));
    }
    records
}

/// A number of lines of `--numstat` (`-` for a binary file gives None).
fn line_count(field: &[u8]) -> Option<u32> {
    std::str::from_utf8(field).ok()?.parse().ok()
}

/// The versions of `path`, newest first, at most `limit`, following renames (SYNC-041). A commit
/// that did not change the file (a merge) is not a version.
pub fn versions(repo: &Repo, path: &Path, limit: usize) -> Result<Vec<Version>, String> {
    let _flow = tracing::info_span!("flow.history_versions", peer = "git").entered();
    match held::find(repo) {
        Some(held) => held::versions(repo, &held, path, limit),
        None => versions_in(repo, path, limit),
    }
}

/// [`versions`] of this one repository.
fn versions_in(repo: &Repo, path: &Path, limit: usize) -> Result<Vec<Version>, String> {
    if repo.run(&osv!["rev-parse", "--verify", "--quiet", "HEAD"])?.stdout.is_empty() {
        return Ok(vec![]); // nothing committed yet
    }
    let mut a = osv!["--literal-pathspecs", "log", "--follow", "-z", "-M", "--numstat", LOG_FORMAT].to_vec();
    a.extend(osv!["-n", limit.to_string(), "--", names::arg(path)]);
    let out = repo.ok(&a)?;
    let mut list = vec![];
    for (commit, time, message, rest) in split_records(&out.stdout) {
        let mut tokens = rest.split(|b| *b == 0).filter(|t| !t.is_empty());
        let Some(first) = tokens.next() else { continue };
        // `added\tremoved\tname`, the name as bytes (#1484)
        let mut parts = first.splitn(3, |b| *b == b'\t');
        let (added, removed, name) = (parts.next().unwrap_or(&b"-"[..]), parts.next().unwrap_or(&b"-"[..]), parts.next().unwrap_or_default());
        let at = if name.is_empty() {
            // a rename: the old name, then the new one
            let _old = tokens.next();
            tokens.next().unwrap_or_default()
        } else {
            name
        };
        let lines = line_count(added).zip(line_count(removed));
        // a name that this system cannot hold (not UTF-8 on Windows) names no file that could be read here: that version is left out, the others are listed
        let Ok(path) = names::path_of(at) else { continue };
        list.push(Version { commit, time, meta: parse_message(&message), path, lines, binary: lines.is_none() });
    }
    Ok(list)
}

/// The file `path` as it was at `commit` (SYNC-043).
pub fn content_at(repo: &Repo, commit: &str, path: &Path) -> Result<Vec<u8>, String> {
    content_at_in(repo, commit, path).or_else(|e| held::find(repo).and_then(|held| content_at_in(&held, commit, path).ok()).ok_or(e))
}

/// [`content_at`] of this one repository.
fn content_at_in(repo: &Repo, commit: &str, path: &Path) -> Result<Vec<u8>, String> {
    if commit.starts_with('-') {
        return Err("not a commit".into());
    }
    Ok(repo.ok(&osv!["cat-file", "blob", names::rev_path(commit, path)])?.stdout)
}

/// A deleted note or drawing (SYNC-040).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Deleted {
    pub path: PathBuf,
    /// The commit that deleted it (or moved it to the trash).
    pub commit: String,
    pub time: i64,
    pub meta: Meta,
}

/// The notes and drawings that were deleted (or moved to the trash) and are not there now, newest
/// first, at most `limit`, from the last 5000 commits (SYNC-040).
pub fn deleted(repo: &Repo, limit: usize) -> Result<Vec<Deleted>, String> {
    let _flow = tracing::info_span!("flow.history_deleted", peer = "git").entered();
    match held::find(repo) {
        Some(held) => held::deleted(repo, &held, limit),
        None => deleted_in(repo, limit),
    }
}

/// [`deleted`] of this one repository.
fn deleted_in(repo: &Repo, limit: usize) -> Result<Vec<Deleted>, String> {
    if repo.run(&osv!["rev-parse", "--verify", "--quiet", "HEAD"])?.stdout.is_empty() {
        return Ok(vec![]);
    }
    let out = repo.ok(&osv!["log", "-z", "-M", "--name-status", "--diff-filter=DR", LOG_FORMAT, "-n", "5000"])?;
    let mut list: Vec<Deleted> = vec![];
    let mut seen = HashSet::new();
    for (commit, time, message, rest) in split_records(&out.stdout) {
        let meta = parse_message(&message);
        // the names as bytes, never as lossy text: two names that differ in an invalid byte are two notes (#1484)
        let mut tokens = rest.split(|b| *b == 0).filter(|t| !t.is_empty());
        while let Some(status) = tokens.next() {
            let (gone, to) = match status.first() {
                Some(b'R') => {
                    let (old, new) = (tokens.next().unwrap_or_default(), tokens.next().unwrap_or_default());
                    (old, Some(new))
                }
                _ => (tokens.next().unwrap_or_default(), None),
            };
            // a move to the trash is a deletion; any other move keeps the note
            if to.is_some_and(|n| !n.starts_with(b".trash/")) {
                continue;
            }
            // a name that this system cannot hold (not UTF-8 on Windows) cannot be restored here either: it is left out of the list
            let Ok(path) = names::path_of(gone) else { continue };
            let hidden = gone.split(|b| *b == b'/').any(|c| c.starts_with(b"."));
            if hidden || !tracked(&path) || repo.vault.join(&path).exists() || !seen.insert(path.clone()) {
                continue;
            }
            list.push(Deleted { path, commit: commit.clone(), time, meta: meta.clone() });
        }
        if list.len() >= limit {
            break;
        }
    }
    list.truncate(limit);
    Ok(list)
}

/// The last text of a deleted note: the file as it was just before the commit that deleted it.
pub fn deleted_content(repo: &Repo, d: &Deleted) -> Result<Vec<u8>, String> {
    content_at(repo, &format!("{}^", d.commit), &d.path)
}

/// `dir/Name (restored).md`, then `Name (restored 2).md` while the name is taken (SYNC-040). The bytes of a name that is not UTF-8 stay: the copy of `caf\xe9.md`
/// is `caf\xe9 (restored).md`, never a name with U+FFFD that the note did not have (SYNC-144).
pub fn restored_name(path: &Path, taken: impl Fn(&Path) -> bool) -> PathBuf {
    super::numbered_name_exact(path, "restored", taken)
}

/// When snapshots are due (SYNC-033): a pure schedule, with the time passed in (seconds, any
/// origin), so tests need no sleeps.
#[derive(Debug, Default)]
pub struct Schedule {
    /// Saved and not yet snapshotted: the time of the last save.
    pending: BTreeMap<PathBuf, u64>,
    /// When each path was last snapshotted.
    last: HashMap<PathBuf, u64>,
    /// Paths whose last tab closed.
    closed: HashSet<PathBuf>,
}

impl Schedule {
    /// A note or drawing was saved.
    pub fn saved(&mut self, path: &Path, now: u64) {
        self.pending.insert(path.to_path_buf(), now);
    }

    /// The last tab of this note closed: its saved changes are due now.
    pub fn closed(&mut self, path: &Path) {
        if self.pending.contains_key(path) {
            self.closed.insert(path.to_path_buf());
        }
    }

    #[cfg(test)]
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Take what is due now, with the reason: not snapshotted for the coalesce window (or never),
    /// or no change for the idle time (`editing` says that its buffer has unsaved changes), or
    /// closed.
    pub fn due(&mut self, now: u64, cfg: &HistoryConfig, editing: impl Fn(&Path) -> bool) -> Vec<(PathBuf, Reason)> {
        let mut out = vec![];
        for (path, saved) in &self.pending {
            let window = self.last.get(path).is_none_or(|t| now.saturating_sub(*t) >= cfg.coalesce_secs());
            let reason = if self.closed.contains(path) {
                Some(Reason::Close)
            } else if window {
                Some(Reason::Save)
            } else if !editing(path) && now.saturating_sub(*saved) >= cfg.idle_secs() {
                Some(Reason::Idle)
            } else {
                None
            };
            if let Some(r) = reason {
                out.push((path.clone(), r));
            }
        }
        for (p, _) in &out {
            self.pending.remove(p);
            self.closed.remove(p);
            self.last.insert(p.clone(), now);
        }
        out
    }

    /// A snapshot that could not run: ask for these paths again (their time of the last snapshot is undone).
    pub fn again(&mut self, paths: &[PathBuf], now: u64) {
        for p in paths {
            self.last.remove(p);
            self.pending.entry(p.clone()).or_insert(now);
        }
    }

    /// Everything that is pending, at window close.
    pub fn take_all(&mut self) -> Vec<PathBuf> {
        self.closed.clear();
        std::mem::take(&mut self.pending).into_keys().collect()
    }

    /// Take the pending paths at or below `prefix` (a note or a folder).
    pub fn take_under(&mut self, prefix: &Path) -> Vec<PathBuf> {
        let under: Vec<PathBuf> = self.pending.keys().filter(|p| p.starts_with(prefix)).cloned().collect();
        for p in &under {
            self.forget(p);
        }
        under
    }

    /// Forget one path (it was snapshotted by hand, or it is gone).
    pub fn forget(&mut self, path: &Path) {
        self.pending.remove(path);
        self.closed.remove(path);
    }

    /// Seconds until something becomes due (0: now); None: nothing is pending.
    pub fn next_in(&self, now: u64, cfg: &HistoryConfig) -> Option<u64> {
        self.pending
            .iter()
            .map(|(p, saved)| {
                if self.closed.contains(p) {
                    return 0;
                }
                let window = self.last.get(p).map_or(0, |t| (t + cfg.coalesce_secs()).saturating_sub(now));
                window.min((saved + cfg.idle_secs()).saturating_sub(now))
            })
            .min()
    }
}

pub(crate) mod held;
pub mod thin;

#[cfg(test)]
pub(crate) mod history_tests;
#[cfg(all(test, target_os = "linux"))]
mod non_utf8_tests;
