//! A version that only git's staging area holds, in a vault's **own** repository, is kept as a commit
//! under `refs/shale/staged/<time>` before Shale replaces it (SYNC-153, rabalyn/shale#1528).
//!
//! Such a version is in no commit and no file: the person ran `git add` and then edited the file
//! again. [`keep`] is called before every `git add` or `git reset` of Shale in that repository. It
//! changes nothing of the person's: the tree is built in an index file of its own.

use super::history::Repo;
use super::purge::{exec, STAGED};
use super::{Git, Out, TreeGuard};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What was kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub vault: PathBuf,
    /// The ref of the new commit.
    pub reference: String,
    /// How many files of it would have been lost.
    pub files: usize,
    /// The repository when it is not the vault's own any more (it moved out of the vault).
    pub git_dir: Option<PathBuf>,
}

impl Kept {
    /// The notice for a window that shows the vault `open`: [`words`](Self::words), with the vault named when it is another one (the window left it, or
    /// closed it, while the sync that kept the version still ran). The command to get a file back works in that vault's folder only.
    pub fn words_for(&self, open: Option<&Path>) -> String {
        let shown = open.is_some_and(|o| crate::known_vaults::canonical(o) == crate::known_vaults::canonical(&self.vault));
        if shown {
            return self.words();
        }
        crate::i18n::tr_args("staged-kept-vault", &[("vault", &self.vault.display().to_string()), ("message", &self.words())])
    }

    /// The message for the person, in the language of this thread. No file name, no content.
    pub fn words(&self) -> String {
        let files = self.files.to_string();
        match &self.git_dir {
            None => crate::i18n::tr_args("staged-kept", &[("files", &files), ("ref", &self.reference)]),
            Some(dir) => crate::i18n::tr_args("staged-kept-moved", &[("files", &files), ("ref", &self.reference), ("dir", &dir.display().to_string())]),
        }
    }
}

/// What was kept and not said yet.
static TOLD: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

/// Say `kept` to the person: the window shows it at its next frame.
pub(crate) fn tell(kept: Kept) {
    tracing::warn!("kept a staged version of {} file(s) as {}", kept.files, kept.reference);
    TOLD.lock().unwrap_or_else(|e| e.into_inner()).push(kept);
    crate::jobs::wake_window();
}

/// What was kept since the last call, for the window, which shows the vault `open`. A process of Shale has one window, so all of it
/// is that window's, also what was kept in a vault it has left. The tests run many windows in one process: there a window takes only
/// what is of its own vault, so that it cannot take what another test waits for.
pub fn take(open: Option<&Path>) -> Vec<Kept> {
    if cfg!(test) {
        return open.map(take_for).unwrap_or_default();
    }
    std::mem::take(&mut *TOLD.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What was kept for `vault` since the last call, for a command in a process of its own.
pub fn take_for(vault: &Path) -> Vec<Kept> {
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let (mine, others) = std::mem::take(&mut *told).into_iter().partition(|k| k.vault == vault);
    *told = others;
    mine
}

// Tests: how many git programs `keep` started on this thread (work, not time).
#[cfg(test)]
thread_local!(pub(crate) static KEEP_RUNS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// Before Shale adds or resets in the vault's own repository: keep what only the staging area holds
/// and say so. `groups` are the pathspec lists of the adds that follow; empty: every path.
/// An error means the version is not kept, so the caller must not go on. `tree` is the held lock of
/// the vault: the caller holds it over this and the add or reset (SYNC-160).
pub fn keep(tree: &TreeGuard, git: &Git, vault: &Path, groups: &[&[OsString]]) -> Result<(), String> {
    if let Some(kept) = make(tree, git, vault, groups)? {
        tell(kept);
    }
    Ok(())
}

/// [`keep`] without telling the person.
pub(crate) fn make(tree: &TreeGuard, git: &Git, vault: &Path, groups: &[&[OsString]]) -> Result<Option<Kept>, String> {
    tree.covers(vault).map_err(|e| e.to_string())?;
    let repo = Repo { git: git.clone(), vault: vault.to_path_buf(), git_dir: None };
    keep_in(&repo, groups).map_err(|e| format!("A version that only git's staging area holds could not be kept, so nothing was added or reset ({e})"))
}

/// One entry of the index that differs from `HEAD`: its mode and object, and its path as bytes.
struct Entry {
    mode: Vec<u8>,
    object: Vec<u8>,
    path: Vec<u8>,
    deleted: bool,
}

const CACHED: [&str; 6] = ["--no-optional-locks", "diff", "--cached", "-z", "--no-renames", "--no-relative"];

fn keep_in(repo: &Repo, groups: &[&[OsString]]) -> Result<Option<Kept>, String> {
    // 1. what is staged: the only command when nothing is
    let raw = run(repo, &args(&CACHED, &["--raw", "--no-abbrev", "--ita-invisible-in-index", "--ignore-submodules=none"]), &[], None)?;
    let entries = entries(&raw.stdout)?;
    let mut only: BTreeSet<Vec<u8>> = entries.iter().filter(|e| !e.deleted).map(|e| e.path.clone()).collect();
    if only.is_empty() {
        return Ok(None);
    }
    // 2. of these, what the coming adds take
    if !groups.is_empty() {
        let mut taken = BTreeSet::new();
        for g in groups.iter().filter(|g| !g.is_empty()) {
            let mut a = args(&CACHED, &["--name-only", "--ignore-submodules=none", "--"]);
            a.extend(g.iter().cloned());
            taken.extend(names(&run(repo, &a, &[], None)?.stdout));
        }
        only.retain(|p| taken.contains(p));
    }
    // 3. of these, what differs from the file on disk
    if !only.is_empty() {
        let disk = run(repo, &args(&["--no-optional-locks", "diff", "-z", "--no-renames", "--no-relative"], &["--name-only", "--ignore-submodules=dirty"]), &[], None)?;
        let disk: BTreeSet<Vec<u8>> = names(&disk.stdout).collect();
        only.retain(|p| disk.contains(p));
    }
    // 4. of these, what no kept commit holds already
    if !only.is_empty() {
        let refs = run(repo, &args(&["for-each-ref", "--format=%(refname)"], &[STAGED]), &[], None)?;
        for r in String::from_utf8_lossy(&refs.stdout).lines() {
            let differ = run(repo, &args(&CACHED, &["--name-only", "--ignore-submodules=none", r, "--"]), &[], None)?;
            let differ: BTreeSet<Vec<u8>> = names(&differ.stdout).collect();
            only.retain(|p| differ.contains(p));
            if only.is_empty() {
                break;
            }
        }
    }
    if only.is_empty() {
        return Ok(None);
    }
    let reference = commit(repo, &entries)?;
    Ok(Some(Kept { vault: repo.vault.clone(), reference, files: only.len(), git_dir: None }))
}

/// Make the commit of the index as it is and its ref. Returns the ref.
fn commit(repo: &Repo, entries: &[Entry]) -> Result<String, String> {
    let head = run_any(repo, &args(&["rev-parse"], &["--quiet", "--verify", "HEAD^{commit}"]), &[], None)?;
    let head = head.ok.then(|| head.text());
    let git_dir = run(repo, &args(&["rev-parse"], &["--absolute-git-dir"]), &[], None)?.text();
    let index = TempIndex(PathBuf::from(git_dir).join(format!("shale-staged-{}.index", crate::random::random_hex(8))));
    let env = [("GIT_INDEX_FILE", index.0.to_string_lossy().into_owned())];
    if let Some(h) = &head {
        run(repo, &args(&["read-tree"], &[h]), &env, None)?;
    }
    // (deletions first, so that a file that is a folder now, and the other way round, has room)
    let mut input = vec![];
    for e in entries.iter().filter(|e| e.deleted).chain(entries.iter().filter(|e| !e.deleted)) {
        input.extend_from_slice(&e.mode);
        input.push(b' ');
        input.extend_from_slice(&e.object);
        input.push(b'\t');
        input.extend_from_slice(&e.path);
        input.push(0);
    }
    run(repo, &args(&["update-index"], &["-z", "--index-info"]), &env, Some(input))?;
    let tree = run(repo, &args(&["write-tree"], &[]), &env, None)?.text();
    let mut a = repo.identity()?;
    a.extend(args(&["-c", "commit.gpgsign=false", "commit-tree"], &[&tree, "-m", "Shale: a version that only the staging area held"]));
    if let Some(h) = &head {
        a.extend(args(&["-p"], &[h]));
    }
    let commit = run(repo, &a, &[], None)?.text();
    let (days, sod) = crate::time::utc_to_local(crate::time::now());
    let (y, m, d) = crate::time::civil_from_days(days);
    let base = format!("{STAGED}/{y:04}-{m:02}-{d:02}-{:02}{:02}{:02}", sod / 3600, sod % 3600 / 60, sod % 60);
    let mut name = base.clone();
    let mut n = 1;
    loop {
        // (an empty old value: the ref must not exist)
        let o = run_any(repo, &args(&["update-ref"], &[&name, &commit, ""]), &[], None)?;
        if o.ok {
            return Ok(name);
        }
        let taken = run_any(repo, &args(&["rev-parse"], &["--quiet", "--verify", &name]), &[], None)?.ok;
        if !taken || n >= 100 {
            return Err(format!("git update-ref: {}", o.stderr));
        }
        n += 1;
        name = format!("{base}-{n}");
    }
}

/// The index file the tree is built in, removed with its lock.
struct TempIndex(PathBuf);

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let mut lock = self.0.clone().into_os_string();
        lock.push(".lock");
        let _ = std::fs::remove_file(lock);
    }
}

fn args(first: &[&str], then: &[&str]) -> Vec<OsString> {
    first.iter().chain(then).map(OsString::from).collect()
}

fn run_any(repo: &Repo, args: &[OsString], env: &[(&str, String)], input: Option<Vec<u8>>) -> Result<Out, String> {
    #[cfg(test)]
    KEEP_RUNS.with(|c| c.set(c.get() + 1));
    exec(repo.command(args), env, input)
}

fn run(repo: &Repo, args: &[OsString], env: &[(&str, String)], input: Option<Vec<u8>>) -> Result<Out, String> {
    let o = run_any(repo, args, env, input)?;
    if o.ok {
        return Ok(o);
    }
    let what = args.iter().map(|a| a.to_string_lossy()).find(|a| !a.starts_with('-') && !a.contains('=')).unwrap_or_default();
    Err(format!("git {what}: {}", super::hide_passwords(&o.stderr)))
}

fn names(out: &[u8]) -> impl Iterator<Item = Vec<u8>> + '_ {
    out.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec)
}

/// The records of `git diff --cached --raw -z`: `:<mode> <mode> <object> <object> <status>` NUL `<path>` NUL.
/// Unmerged paths are left out: their versions are those of the two commits.
fn entries(raw: &[u8]) -> Result<Vec<Entry>, String> {
    let mut fields = raw.split(|b| *b == 0).filter(|f| !f.is_empty());
    let mut out = vec![];
    while let Some(head) = fields.next() {
        let parts: Vec<&[u8]> = head.strip_prefix(b":").unwrap_or_default().split(|b| *b == b' ').collect();
        let (Ok([_, mode, _, object, status]), Some(path)) = (<[&[u8]; 5]>::try_from(parts), fields.next()) else {
            return Err("git described the staging area in a way Shale does not know".into());
        };
        if status != b"U" {
            out.push(Entry { mode: mode.to_vec(), object: object.to_vec(), path: path.to_vec(), deleted: status == b"D" });
        }
    }
    Ok(out)
}
