//! The single files of a run in the container of Windows (SEC-120): a small file that the program is told by its arguments or its
//! environment is given to it as a **copy in a folder of the run**, and the argument or variable names the copy. The file itself, which is
//! the person's, keeps its access list as it is, also while the program runs. On Linux and macOS a policy names the file and nothing about
//! it changes; the container of Windows can only be given a file by an entry on the file, so the copy takes the entry.
//!
//! The copy lies beside the run's lease, in a folder that only the person and the container of the run can read, and goes with the lease:
//! at the end of the run, or by the clean-up of one that was killed. A file that nothing names (the program finds it by itself), a program,
//! a file to write and a big one ([`MAX_BYTES`]: a video) are not copied and get the entry for the time of the run (SEC-108).

use super::appcontainer::{under, Grant};
use super::trampoline::resolve;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The biggest file that is copied: a picture, a document and a certificate are far below it, and a copy of it takes a moment.
pub const MAX_BYTES: u64 = 64 << 20;

/// What a start becomes when its small files are copies.
#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    /// the permissions that stay as they were
    pub grants: Vec<Grant>,
    /// each file and its copy
    pub copies: Vec<(PathBuf, PathBuf)>,
    pub args: Vec<OsString>,
    /// the variables that name a copy now
    pub env: Vec<(OsString, OsString)>,
}

/// The path that `word` names with what stands before it: the whole word, or what follows the first `=` (`--filter=C:\…`).
fn named(word: &OsStr) -> Option<(&str, PathBuf)> {
    if Path::new(word).is_absolute() {
        return Some(("", PathBuf::from(word)));
    }
    let text = word.to_str()?;
    let at = text.find('=')? + 1;
    let path = Path::new(&text[at..]);
    path.is_absolute().then(|| (&text[..at], path.to_path_buf()))
}

/// Whether the file of `grant` may be a copy: one file, no program, small, and only read. What the program writes into a copy would be
/// lost, so a file that any permission of the run lets it write, also one on a folder above it, is never one.
fn may_be_a_copy(grant: &Grant, all: &[Grant]) -> bool {
    if all.iter().any(|g| g.write && (g.path == grant.path || (g.tree && under(&grant.path, &g.path)))) {
        return false;
    }
    let program = grant.path.extension().is_some_and(|e| ["exe", "com", "dll", "bat", "cmd"].iter().any(|p| e.eq_ignore_ascii_case(p)));
    !grant.write && !grant.tree && !program && std::fs::metadata(&grant.path).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES)
}

/// The start with `args` and `env` under `grants` when the small files they name are copies below `dir` (nothing is copied here).
pub fn plan(grants: &[Grant], args: &[OsString], env: impl Iterator<Item = (OsString, OsString)>, dir: &Path) -> Plan {
    let files: Vec<&Grant> = grants.iter().filter(|g| may_be_a_copy(g, grants)).collect();
    let mut plan = Plan { grants: grants.to_vec(), args: args.to_vec(), ..Plan::default() };
    if files.is_empty() {
        return plan;
    }
    let mut copies: Vec<(PathBuf, PathBuf)> = vec![];
    let mut renamed = |word: &OsStr| -> Option<OsString> {
        let (before, path) = named(word)?;
        let real = resolve(&path)?;
        let file = files.iter().find(|g| g.path == real)?;
        let copy = match copies.iter().find(|(from, _)| *from == file.path) {
            Some((_, copy)) => copy.clone(),
            None => {
                // a folder for each, so that the copy keeps the name (a program may go by the ending, and says the name in its messages)
                let copy = dir.join(copies.len().to_string()).join(path.file_name()?);
                copies.push((file.path.clone(), copy.clone()));
                copy
            }
        };
        let mut word = OsString::from(before);
        word.push(copy);
        Some(word)
    };
    for arg in &mut plan.args {
        if let Some(new) = renamed(arg) {
            *arg = new;
        }
    }
    plan.env = env.filter_map(|(name, value)| renamed(&value).map(|new| (name, new))).collect();
    plan.grants.retain(|g| !copies.iter().any(|(from, _)| *from == g.path));
    if !copies.is_empty() {
        plan.grants.push(Grant { path: dir.to_path_buf(), write: false, tree: true });
    }
    plan.copies = copies;
    plan
}

/// Why a file could not be copied, in words for the person; the program is not started without it.
fn copy_failed(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded => "the disk is full: there is no room for the program's copy of a file it needs".into(),
        _ => format!("a file for the program could not be copied: {e}"),
    }
}

/// Make the copies of `plan` in the new folder `dir`, which only the person can read until the run's entry is added.
pub fn make(plan: &Plan, dir: &Path) -> Result<(), String> {
    if plan.copies.is_empty() {
        return Ok(());
    }
    crate::fsutil::create_private_dir_new(dir).map_err(|e| format!("the folder for the files of the run: {e}"))?;
    for (from, to) in &plan.copies {
        let folder = to.parent().ok_or("a copy without a folder")?;
        std::fs::create_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        crate::fsutil::copy_new_scratch(from, to).map_err(|e| copy_failed(&e))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "run_copies_tests.rs"]
mod tests;
