//! The versions of files that the personal-data check holds back (SYNC-245 to SYNC-249, #1688): in a vault with its own `.git` they are kept in a second history in the
//! data folder, `<data folder>/shale/held-history/<vault id>`, made like the history of a vault without `.git` and **never pushed**. The snapshot leaves them out of
//! the commit on the pushed branch; the history panel reads both.

use super::{busy, content_at_in, deleted_in, subject, trailers, versions_in, Deleted, Outcome, Reason, Repo, Request, Version};
use crate::git::{guard, held_moves, known, names, own_server, scan, seen, Options};
use std::cmp::Reverse;
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The folder beside the histories of the vaults without `.git`. Its own, so that no move of a history into a vault's `.git` (SYNC-072) takes these versions along.
pub(crate) const FOLDER: &str = "held-history";
/// The key of the repository's own configuration that names the store (`shale.heldHistoryId`, lower case as [`scan::settings`] reads it). Not a file of the vault: that
/// would travel with the sync, and two devices would fight over one ID.
const ID_KEY: &str = "shale.heldHistoryId";
/// How many earlier names of a note are looked up.
const MAX_NAMES: usize = 32;
/// Two versions of the two stores this close in time, with the same text, are one.
const SAME_MOMENT: i64 = 60;

pub(crate) fn root() -> PathBuf {
    super::default_root().with_file_name(FOLDER)
}

/// The ID that the repository of `vault` gives its store; read from the configuration file, so no git is run.
fn id_of(vault: &Path) -> Option<String> {
    let name = ID_KEY.to_ascii_lowercase();
    let found = scan::settings(&known::git_dir(vault)?).into_iter().rev().find(|s| s.name() == name)?;
    let id = found.value.to_ascii_lowercase();
    (id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())).then_some(id)
}

/// The folder of the repository's shared files: the same for every work tree of one repository.
fn common_dir(vault: &Path) -> Option<PathBuf> {
    let dir = scan::config_dirs(&known::git_dir(vault)?).into_iter().next()?;
    Some(dir.canonicalize().unwrap_or(dir))
}

/// Is the store `dir` that of another repository that is still there with this ID, so that `vault` is a copy of its folder?
fn owned_elsewhere(dir: &Path, id: &str, vault: &Path) -> bool {
    let owner = crate::fsutil::read_to_string(dir.join(super::WORKTREE_FILE)).ok().map(|s| PathBuf::from(s.trim()));
    owner.is_some_and(|o| o.is_dir() && id_of(&o).as_deref() == Some(id) && common_dir(&o) != common_dir(vault))
}

/// The folder of the store of `vault`; None when it has no ID yet, or has the ID of the folder it was copied from.
pub(crate) fn folder(vault: &Path) -> Option<PathBuf> {
    let id = id_of(vault)?;
    let dir = root().join(&id);
    (!owned_elsewhere(&dir, &id, vault)).then_some(dir)
}

/// The store of held-back files of this vault when there is one; writes nothing. None for that store itself.
pub(crate) fn find(repo: &Repo) -> Option<Repo> {
    let dir = folder(&repo.vault)?;
    if !dir.join("HEAD").exists() || repo.git_dir.as_ref() == Some(&dir) {
        return None;
    }
    Some(Repo { git: repo.git.clone(), vault: repo.vault.clone(), git_dir: Some(dir) })
}

/// The store, made when it is not there. A vault without an ID, and a copy of a folder that keeps it, gets a new one in the repository's own configuration.
fn make(repo: &Repo) -> Result<Repo, String> {
    let dir = match folder(&repo.vault) {
        Some(dir) => dir,
        None => {
            let id = super::new_id();
            repo.git.ok(&repo.vault, &["config".as_ref(), "--local".as_ref(), ID_KEY.as_ref(), id.as_ref()])?;
            root().join(id)
        }
    };
    let held = Repo { git: repo.git.clone(), vault: repo.vault.clone(), git_dir: Some(dir) };
    super::ensure(&held)?;
    Ok(held)
}

/// Does a snapshot of this repository ask the check? Its own `.git` (with or without a remote: one may be added later), unless the person switched the check off for
/// this server (SYNC-239).
pub(in crate::git) fn applies(repo: &Repo) -> bool {
    repo.git_dir.is_none() && !own_server::on_now(&repo.git, &repo.vault)
}

/// The files of the pathspecs `literal` that an ignore rule keeps out of the pushed branch (an excluded held note): their specs are taken out, `git add` would refuse
/// them. They go to the store of held-back files.
pub(in crate::git) fn ignored(repo: &Repo, literal: &mut Vec<OsString>) -> Result<Vec<PathBuf>, String> {
    if literal.is_empty() {
        return Ok(vec![]);
    }
    let mut a: Vec<OsString> = ["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--"].iter().map(OsString::from).collect();
    a.extend(literal.iter().cloned());
    let out = names::paths(&repo.ok(&a)?.stdout)?;
    literal.retain(|s| !out.iter().any(|p| *s == names::literal(p)));
    Ok(out)
}

/// Of the files a snapshot would commit, those that must not reach the pushed branch; they are taken out of the index. The check is the sync's own
/// ([`guard::findings_from`], [`held_moves::find`]) and reads only these files and the notes that changed since it looked last. When it cannot be made, all of them
/// are held.
fn withhold(repo: &Repo, opts: &Options, req: &Request, staged: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    if staged.is_empty() {
        return Ok(vec![]);
    }
    let (findings, moves) = match look(repo, opts, req, staged) {
        Ok(found) => found,
        Err(e) => {
            tracing::warn!("the personal-data check of a snapshot could not be made, so its files stay on this computer: {e}");
            let mut a: Vec<OsString> = ["reset", "--quiet", "--"].iter().map(OsString::from).collect();
            a.extend(staged.iter().map(|p| names::literal(p)));
            repo.ok(&a)?;
            return Ok(staged.to_vec());
        }
    };
    guard::hold_back(&repo.git, &repo.vault, &findings)?;
    held_moves::hold_back(&repo.git, &repo.vault, &moves)?;
    let mut out: Vec<PathBuf> = findings.into_iter().map(|f| f.at).collect();
    // (the new place is kept when it is part of this commit; one outside it is kept when its own snapshot comes)
    out.extend(moves.into_iter().flat_map(|m| [staged.contains(&m.to).then_some(m.to), Some(m.from)]).flatten());
    Ok(out)
}

fn look(repo: &Repo, opts: &Options, req: &Request, staged: &[PathBuf]) -> Result<(Vec<guard::Finding>, Vec<held_moves::HeldRemoval>), String> {
    #[cfg(test)]
    if FAIL_CHECK.with(std::cell::Cell::get) {
        return Err("the test's failing check".into());
    }
    let files: Vec<guard::Changed> = guard::staged(&repo.git, &repo.vault)?.into_iter().filter(|c| staged.contains(&c.0)).collect();
    let findings = guard::findings_from(&|vault, folders| seen::current(vault, folders, req.open.as_ref()), &repo.git, &repo.vault, &opts.private_folders, &files, false);
    let mut moves = held_moves::find(&repo.git, &repo.vault, &findings, &opts.private_folders)?;
    // (a removal of which the other half is not part of this commit at all; what the person moved to the trash in Shale is a deletion and no half of a move)
    let trashed = |p: &Path| req.reason == Reason::Delete && req.paths.iter().any(|t| p.starts_with(t));
    moves.extend(held_moves::outside_the_commit(&repo.git, &repo.vault)?.into_iter().filter(|m| !trashed(&m.from)));
    moves.retain(|m| staged.contains(&m.from));
    Ok((findings, moves))
}

#[cfg(test)]
thread_local! {
    /// Set by a test: the check of this thread cannot be made.
    static FAIL_CHECK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What [`keep`] did: the paths the store of held-back files took, and what became of its commit.
#[derive(Default)]
pub(in crate::git) struct Kept {
    pub(super) paths: Vec<PathBuf>,
    pub(in crate::git) outcome: Option<Outcome>,
}

/// Takes the files that must stay on this computer out of `staged` and keeps them in their store, `private` (ignored ones) with them. The store comes first: when that
/// fails, nothing is committed at all. Also gives the request as the message of the pushed commit may tell it: without the paths that only that store has.
pub(in crate::git) fn separate(repo: &Repo, opts: &Options, req: &Request, mut private: Vec<PathBuf>, staged: &mut Vec<PathBuf>) -> Result<(Kept, Request), String> {
    private.extend(withhold(repo, opts, req, staged)?);
    let kept = keep(repo, opts, req, &private)?;
    staged.retain(|p| !private.contains(p));
    let mut public = req.clone();
    public.paths.retain(|p| staged.iter().any(|s| s.starts_with(p)) || !private.iter().chain(&kept.paths).any(|x| x.starts_with(p)));
    Ok((kept, public))
}

/// Commits the files `private` to the store of held-back files, and what a deletion, rename or move of `req` does to the files that store follows already.
pub(super) fn keep(repo: &Repo, opts: &Options, req: &Request, private: &[PathBuf]) -> Result<Kept, String> {
    let mut paths = private.to_vec();
    if let Some(held) = find(repo) {
        followed(&held, req, &mut paths)?;
    }
    let mut seen = HashSet::new();
    paths.retain(|p| seen.insert(p.clone()));
    if paths.is_empty() {
        return Ok(Kept::default());
    }
    let held = make(repo)?;
    let outcome = commit_kept(&held, opts, req, &paths)?;
    Ok(Kept { paths, outcome: Some(outcome) })
}

fn followed(held: &Repo, req: &Request, paths: &mut Vec<PathBuf>) -> Result<(), String> {
    // (a rename names the old and the new path; the move of a whole add-on names many, none of them the place of another)
    let moving = matches!(req.reason, Reason::Rename | Reason::Move) && req.paths.len() == 2;
    for p in &req.paths {
        let to = req.paths.get(1).filter(|_| moving && req.paths.first() == Some(p));
        for old in tracked_in(held, p)? {
            if let Some(to) = to {
                paths.extend(old.strip_prefix(p).ok().map(|rest| below(to, rest)));
            }
            if !held.vault.join(&old).exists() {
                paths.push(old);
            }
        }
    }
    Ok(())
}

/// `rest` below `dir`; `dir` itself for an empty `rest` (joining nothing would add a separator).
fn below(dir: &Path, rest: &Path) -> PathBuf {
    if rest.as_os_str().is_empty() {
        dir.to_path_buf()
    } else {
        dir.join(rest)
    }
}

fn tracked_in(store: &Repo, path: &Path) -> Result<Vec<PathBuf>, String> {
    if path.as_os_str().is_empty() {
        return Ok(vec![]);
    }
    let out = store.ok(&["--literal-pathspecs".into(), "ls-files".into(), "-z".into(), "--".into(), names::arg(path)])?;
    names::paths(&out.stdout)
}

fn commit_kept(held: &Repo, opts: &Options, req: &Request, paths: &[PathBuf]) -> Result<Outcome, String> {
    let mut specs = vec![];
    for p in paths {
        let there = held.vault.join(p).symlink_metadata().is_ok_and(|m| !m.is_dir());
        if there || !tracked_in(held, p)?.is_empty() {
            specs.push(names::literal(p));
        }
    }
    if specs.is_empty() {
        return Ok(Outcome::Unchanged);
    }
    for chunk in specs.chunks(100) {
        let mut a: Vec<OsString> = ["add", "-A", "-f", "--"].iter().map(OsString::from).collect();
        a.extend(chunk.iter().cloned());
        if let Err(e) = held.ok(&a) {
            return busy(e);
        }
    }
    let staged = held.ok(&["diff".into(), "--cached".into(), "--name-only".into(), "-z".into()])?;
    if staged.stdout.is_empty() {
        return Ok(Outcome::Unchanged);
    }
    let shown: Vec<String> = req.paths.iter().map(|p| crate::vault::rel_to_string(p)).collect();
    let msg = format!("{}\n\n{}", subject(req), trailers(req.reason, &opts.host, &shown, req.restored.as_deref()));
    let mut c = held.identity()?;
    c.extend(["-c", "commit.gpgsign=false", "commit", "--quiet", "--no-verify", "-m"].iter().map(OsString::from));
    c.push(msg.into());
    if let Err(e) = held.ok(&c) {
        return busy(e);
    }
    Ok(Outcome::Committed(held.ok(&["rev-parse".into(), "HEAD".into()])?.text()))
}

/// Is the newest version the store of held-back files has of `rel` exactly `disk`?
pub(crate) fn holds(repo: &Repo, rel: &Path, disk: &[u8]) -> bool {
    find(repo).is_some_and(|held| content_at_in(&held, "HEAD", rel).is_ok_and(|head| head == disk))
}

/// The versions of both stores, newest first, without doubles. A rename that only one store recorded is found by the names in its message.
pub(super) fn versions(repo: &Repo, held: &Repo, path: &Path, limit: usize) -> Result<Vec<Version>, String> {
    let mut found: Vec<(bool, Version)> = vec![];
    // (the names of the note, each with the time until which it was the note's)
    let mut known = vec![(path.to_path_buf(), i64::MAX)];
    let mut next = 0;
    while next < known.len().min(MAX_NAMES) {
        let (name, until) = known[next].clone();
        next += 1;
        for (store, kept) in [(repo, false), (held, true)] {
            for v in versions_in(store, &name, limit)? {
                if v.time > until || found.iter().any(|(_, f)| f.commit == v.commit && f.path == v.path) {
                    continue;
                }
                if let Some(old) = moved_from(&v).filter(|old| !known.iter().any(|(n, _)| n == old)) {
                    known.push((old, v.time));
                }
                found.push((kept, v));
            }
        }
    }
    found.sort_by_key(|(_, v)| Reverse(v.time));
    let mut list = without_doubles(repo, held, found);
    list.truncate(limit);
    Ok(list)
}

fn moved_from(v: &Version) -> Option<PathBuf> {
    if !matches!(v.meta.reason, Some(Reason::Rename | Reason::Move)) {
        return None;
    }
    let [from, to, ..] = v.meta.paths.as_slice() else { return None };
    Some(below(Path::new(from), v.path.strip_prefix(to).ok()?))
}

fn without_doubles(repo: &Repo, held: &Repo, found: Vec<(bool, Version)>) -> Vec<Version> {
    let text = |kept: bool, v: &Version| content_at_in(if kept { held } else { repo }, &v.commit, &v.path).ok();
    let mut out: Vec<(bool, Version)> = vec![];
    for (kept, v) in found {
        let twin = out.iter().position(|(k, o)| *k != kept && o.time.abs_diff(v.time) <= SAME_MOMENT.unsigned_abs() && text(*k, o).is_some_and(|t| Some(t) == text(kept, &v)));
        match twin {
            // the version of the vault's own history stays
            Some(i) if !kept => out[i] = (kept, v),
            Some(_) => {}
            None => out.push((kept, v)),
        }
    }
    out.into_iter().map(|(_, v)| v).collect()
}

/// The deleted notes of both stores; of a note that both have, the deletion with the newer last text.
pub(super) fn deleted(repo: &Repo, held: &Repo, limit: usize) -> Result<Vec<Deleted>, String> {
    let mut list = deleted_in(repo, limit)?;
    for d in deleted_in(held, limit)? {
        match list.iter().position(|m| m.path == d.path) {
            None => list.push(d),
            Some(i) if last_change(held, &d) >= last_change(repo, &list[i]) => list[i] = d,
            Some(_) => {}
        }
    }
    list.sort_by_key(|d| Reverse(d.time));
    list.truncate(limit);
    Ok(list)
}

/// When the text that a deletion took away was written.
fn last_change(store: &Repo, d: &Deleted) -> i64 {
    let before = format!("{}^", d.commit);
    let a = ["--literal-pathspecs".into(), "log".into(), "-1".into(), "--format=%ct".into(), before.into(), "--".into(), names::arg(&d.path)];
    store.run(&a).ok().and_then(|o| o.text().parse().ok()).unwrap_or(0)
}

#[cfg(test)]
mod held_tests;
