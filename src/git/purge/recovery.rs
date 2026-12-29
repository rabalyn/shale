//! The recovery note of a purge and what finishes a run that was stopped (CHAT-448, CHAT-573).
//!
//! A purge that moves refs writes a note into the git folder first (`shale-purge-recovery.json`, synced to disk before any ref moves) and removes it last. Two kinds:
//! the **synced** purge (also a note without a kind: the format of before) holds the refs as they were, so that a stop before the push is settled is rolled back; the **local** purge
//! (no remote has the commits) holds the refs old → new, so that a stop is finished: whatever state the refs are in, they end all at the new ids (when every new object is there) or
//! all at the old ones, and the clean-up of the old objects is made (steps 5 to 7 of CHAT-573) before the note goes. Both hold the ids of the old blobs that held the text, and
//! never a text.

use super::build::{clear_temp, move_refs};
use super::control::{self, Point};
use super::report::{Reason, Remain};
use super::{commit_refs, exec_ok, gc, os, Repo, APPLIED, REMOTE};
use crate::git::history::held;
use crate::git::{TreeGuard, TreeLock};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The name of the note in the git folder.
pub(super) const FILE: &str = "shale-purge-recovery.json";

/// Which purge wrote the note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    /// a purge that pushes (and the format of before, which has no kind)
    #[default]
    Synced,
    /// a purge of a history that no remote has
    Local,
}

/// The note: refs and blobs by id, names of notes as a person reads them; never a text, never an event id.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Recovery {
    #[serde(default)]
    pub kind: Kind,
    /// synced: the refs before the rewrite
    #[serde(default)]
    pub refs: Vec<(String, String)>,
    /// synced: (ref, commit) of the refs the rewrite moved, as it left them.
    #[serde(default)]
    pub moved: Vec<(String, String)>,
    /// synced: the commit of the marker, once it is made.
    #[serde(default)]
    pub marker: Option<String>,
    /// synced: the id of the rewrite in the marker (`APPLIED`) and the branch that is pushed
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    /// local: (ref, old, new)
    #[serde(default)]
    pub moves: Vec<(String, String, String)>,
    /// the old blobs that held the text: (id, the name of the note or file as a person reads it)
    #[serde(default)]
    pub blobs: Vec<(String, String)>,
    /// the clean-up is done and these old versions are still kept by git: they wait here until the report has them (`release_note`)
    #[serde(default)]
    pub kept: Option<Vec<Remain>>,
}

/// Write the note atomically and to the disk (the file and then the folder, `fsutil::write_atomic`).
pub(super) fn write_recovery(file: &Path, note: &Recovery) -> Result<(), String> {
    crate::fsutil::write_atomic(file, &serde_json::to_vec(note).map_err(|e| e.to_string())?).map_err(|e| format!("could not write {}: {e}", file.display()))
}

pub(super) fn recovery_file(repo: &Repo) -> Result<PathBuf, String> {
    Ok(PathBuf::from(repo.ok(&os(&["rev-parse", "--absolute-git-dir"]))?.text()).join(FILE))
}

/// Is the note of a stopped run there? A file test, no program is started: this is asked every time a run starts, also when nothing is queued.
pub fn note_pending(repo: &Repo) -> bool {
    pending_in(repo) || held::find(repo).is_some_and(|h| pending_in(&h))
}

fn pending_in(repo: &Repo) -> bool {
    let dir = repo.git_dir.clone().unwrap_or_else(|| repo.vault.join(".git"));
    if dir.is_dir() {
        return dir.join(FILE).exists();
    }
    recovery_file(repo).is_ok_and(|f| f.exists())
}

/// The tree lock for a step that moves refs or changes what is checked out: waits up to a minute.
pub(super) fn lock(tree: &TreeLock) -> Result<TreeGuard, String> {
    tree.hold_for(Duration::from_secs(60)).ok_or_else(|| "the vault's files are in use".to_string())
}

/// Where a ref of the note stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum At {
    Old,
    New,
    /// neither (moved by somebody else, or gone): the person's
    Other,
}

fn stands(repo: &Repo, moves: &[(String, String, String)]) -> Result<Vec<At>, String> {
    moves
        .iter()
        .map(|(name, old, new)| -> Result<At, String> {
            let cur = repo.run(&os(&["rev-parse", "--verify", "--quiet", name]))?;
            let cur = cur.ok.then(|| cur.text());
            Ok(match cur.as_deref() {
                Some(c) if c == new => At::New,
                Some(c) if c == old => At::Old,
                _ => At::Other,
            })
        })
        .collect()
}

/// Is the new history complete: `git rev-list --objects --quiet <new tips> --not <old tips>` exits 0 (it fails with 128 when an object is missing, while `update-ref` accepts a
/// ref to an object that is not there).
pub(super) fn complete_history(repo: &Repo, new_tips: &[String], old_tips: &[String]) -> Result<bool, String> {
    let mut args = os(&["rev-list", "--objects", "--quiet"]);
    args.extend(new_tips.iter().map(std::ffi::OsString::from));
    args.push("--not".into());
    args.extend(old_tips.iter().map(std::ffi::OsString::from));
    Ok(repo.run(&args)?.ok)
}

fn distinct(ids: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.filter(|i| seen.insert(i.clone())).collect()
}

/// Bring the refs of a local note into one state: all at the new ids, or all at the old ones. Some at each (the transaction was cut off) move forward when every new object is
/// there, else back; a ref that is at neither is the person's and is left. True when the refs are **moved** (no ref of the note is at its old id).
fn settle_refs(repo: &Repo, note: &Recovery) -> Result<bool, String> {
    let at = stands(repo, &note.moves)?;
    if at.contains(&At::Old) && at.contains(&At::New) {
        let new_tips = distinct(note.moves.iter().map(|(_, _, n)| n.clone()));
        let old_tips = distinct(note.moves.iter().map(|(_, o, _)| o.clone()));
        let forward = complete_history(repo, &new_tips, &old_tips)?;
        let moves: Vec<(&str, &str, Option<&str>)> = note
            .moves
            .iter()
            .zip(&at)
            .filter_map(|((name, old, new), now)| match (forward, now) {
                (true, At::Old) => Some((name.as_str(), new.as_str(), Some(old.as_str()))),
                (false, At::New) => Some((name.as_str(), old.as_str(), Some(new.as_str()))),
                _ => None,
            })
            .collect();
        move_refs(repo, &moves)?;
    }
    Ok(!stands(repo, &note.moves)?.contains(&At::Old))
}

/// Remove the temporary refs, then the note: the note goes last.
fn remove_note(repo: &Repo, file: &Path) -> Result<(), String> {
    clear_temp(repo)?;
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("the note of the purge could not be removed: {e}")),
        _ => Ok(()),
    }
}

/// The old blobs that `out` of `git cat-file --batch-check` says are there, one line for each id asked, in order, strictly: `<id> missing` or `<id> blob <size>`; anything else (another
/// object, another kind, a size that is no number, a missing, a cut or an extra line) is an error.
pub(super) fn parse_present(out: &[u8], asked: &[String]) -> Result<Vec<bool>, String> {
    let text = std::str::from_utf8(out).map_err(|_| "git cat-file gave an answer that is not text".to_string())?;
    let mut lines = text.split('\n');
    let mut there = Vec::with_capacity(asked.len());
    for q in asked {
        let head = lines.next().ok_or_else(|| "git cat-file gave fewer answers than asked".to_string())?;
        let f: Vec<&str> = head.split(' ').collect();
        let ok = |v: bool| if f[0] == q.as_str() { Ok(v) } else { Err("git cat-file answered with another object than asked for".to_string()) };
        match f.len() {
            2 if f[1] == "missing" => there.push(ok(false)?),
            3 if f[1] == "blob" && f[2].parse::<u64>().is_ok() => there.push(ok(true)?),
            _ => return Err("git cat-file gave an answer that was not expected".into()),
        }
    }
    if lines.next() != Some("") || lines.next().is_some() {
        return Err("git cat-file gave more answers than asked".into());
    }
    Ok(there)
}

/// The old blobs of `blobs` (id, name) that are still in the repository and that the history does not hold: a blob that a commit of a branch, a tag, a remote-tracking branch or a staged ref
/// reaches is held rightly (a commit that was not rewritten may have the same bytes under another name). What a stash, an annotated tag or a pack that is kept holds is not.
pub(super) fn still_there(repo: &Repo, blobs: &[(String, String)]) -> Result<Vec<(String, String)>, String> {
    if blobs.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<String> = blobs.iter().map(|(id, _)| id.clone()).collect();
    let out = exec_ok(repo, &["cat-file", "--batch-check"], &[], Some(format!("{}\n", ids.join("\n")).into_bytes()))?;
    let there: Vec<&(String, String)> = blobs.iter().zip(parse_present(&out.stdout, &ids)?).filter(|(_, t)| *t).map(|(b, _)| b).collect();
    if there.is_empty() {
        return Ok(vec![]);
    }
    let tips = super::tips(&commit_refs(repo)?);
    let mut held: HashSet<String> = HashSet::new();
    if !tips.is_empty() {
        let mut args = os(&["rev-list", "--objects"]);
        args.extend(tips.iter().map(std::ffi::OsString::from));
        held = String::from_utf8_lossy(&repo.ok(&args)?.stdout).lines().filter_map(|l| l.split(' ').next()).map(String::from).collect();
    }
    Ok(there.into_iter().filter(|(id, _)| !held.contains(id)).cloned().collect())
}

/// The remains for old blobs that git keeps: one for each note, with how many versions of it.
pub(super) fn kept_remains(left: &[(String, String)]) -> Vec<Remain> {
    let mut by: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for (_, name) in left {
        *by.entry(name.as_str()).or_default() += 1;
    }
    by.into_iter().map(|(note, versions)| Remain { note: note.to_string(), versions, reason: Reason::KeptByGit }).collect()
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis())
}

/// Wait until `now()` (milliseconds) is past `(t + 1)` seconds, at most `bound`: false when the bound was reached first (the clock was set back).
pub(crate) fn wait_past(t: i64, now: &mut dyn FnMut() -> u128, bound: Duration) -> bool {
    let began = std::time::Instant::now();
    while now() <= (t as u128 + 1) * 1000 {
        if began.elapsed() > bound {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// The time T in whole seconds, after waiting until the clock is more than a second past it: what a collection with `--prune=@T` takes is not newer than T, and a file that
/// is written after the lock is let go (the caller does that right after) is newer than T on every file system, whatever the resolution of its times. None when the clock did not get
/// there within three seconds (it was set back): the caller keeps the lock and collects as the last try does.
fn cut_time() -> Option<i64> {
    let t = (now_ms() / 1000) as i64;
    wait_past(t, &mut now_ms, Duration::from_secs(3)).then_some(t)
}

/// The old id of the branch that `HEAD` names, from `(ref, old id)` pairs.
pub(super) fn head_old(repo: &Repo, pairs: &[(String, String)]) -> Option<String> {
    let head = repo.run(&os(&["symbolic-ref", "--quiet", "HEAD"])).ok().filter(|o| o.ok)?.text();
    pairs.iter().find(|(n, _)| *n == head).map(|(_, old)| old.clone())
}

/// What a caller of [`guard_staged`] tells the person about where the run stands when it stops: the error says what is true there, not always that nothing was changed (#1483).
pub(super) mod stands {
    /// Before anything moved.
    pub const NOTHING_MOVED: &str = "Nothing was changed";
    /// The branches were moved to the cleaned history already (the clean-up of the old versions is what is left, and the note of the run stays).
    pub const MOVED: &str = "The branches have already been moved to the cleaned history and the old versions are not collected yet; the note of the run stays, and the next run finishes it";
    /// A roll back that cannot be made: the branches stay where they are now.
    pub const STAY: &str = "The branches were not put back and stay where they are now; the note of the run stays";
}

/// A version that only the staging area of the person holds (CHAT-573): in a vault's own `.git`, the paths whose index entry differs from `HEAD` (and from the commit `old`, when the
/// refs have moved already: an entry that is the old commit's is not the person's) **and** from the file on disk (a file that is gone counts). The index is made to follow the branch by
/// `git reset`, and the collection would then take that version: so nothing more moves, and the error names the files and says where the run stands (`stand`, [`stands`]: the caller knows
/// whether the branches moved already). The names are read as bytes (`-z`).
pub(super) fn guard_staged(repo: &Repo, old: Option<&str>, stand: &str) -> Result<(), String> {
    if repo.git_dir.is_some() {
        return Ok(());
    }
    let list = |args: &[&str]| -> Result<std::collections::BTreeSet<Vec<u8>>, String> { Ok(repo.ok(&os(args))?.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()).map(<[u8]>::to_vec).collect()) };
    let mut only = list(&["diff", "--cached", "--name-only", "-z", "--no-renames"])?;
    let disk = list(&["diff", "--name-only", "-z", "--no-renames"])?;
    only.retain(|p| disk.contains(p));
    if let Some(old) = old.filter(|_| !only.is_empty()) {
        let against = list(&["diff", "--cached", "--name-only", "-z", "--no-renames", old])?;
        only.retain(|p| against.contains(p));
    }
    if only.is_empty() {
        return Ok(());
    }
    let shown: Vec<String> = only.iter().take(5).map(|p| String::from_utf8_lossy(p).into_owned()).collect();
    let more = only.len().saturating_sub(5);
    let tail = if more > 0 { format!(" and {more} more") } else { String::new() };
    Err(format!(
        "{} file(s) hold a version that only git's staging area has ({}{tail}); the clean-up would take it, and unstaging them (git restore --staged) would throw that version away. {stand}. Commit those files first (git commit), and the purge goes on",
        only.len(),
        shown.join(", ")
    ))
}

/// Steps 5 to 7 of CHAT-573 for the refs `refs` (`(ref, old id)` of the ones the purge moved), holding the lock `guard`: the index follows the branch (after a look at what only the
/// staging area holds), the reflogs are expired and the left-overs removed; then the lock is let go (after the cut time T is taken and the clock is past it), the repository is collected
/// with `--prune=@T`, the old `blobs` are looked for and, when some are left, collected once more with `--prune=now` under the lock. With `throughout`, or when the clock does not get past
/// T, the lock is held to the end and the collection is `--prune=now` (the last try of a run). The remains are the old blobs that git still keeps.
pub(super) fn finish(repo: &Repo, tree: &TreeLock, guard: TreeGuard, refs: &[(String, String)], blobs: &[(String, String)], throughout: bool) -> Result<Vec<Remain>, String> {
    // the index follows the branch (the working tree stays as it is): an entry of the old index would keep an old blob alive; a version only the index holds is the person's
    guard_staged(repo, head_old(repo, refs).as_deref(), stands::MOVED)?;
    let _ = repo.run(&os(&["reset", "--quiet"]));
    let names: Vec<String> = refs.iter().map(|(n, _)| n.clone()).collect();
    super::forget_old(repo, &names)?;
    control::at(Point::Cleaned)?;
    let cut = if throughout { None } else { cut_time() };
    let left = match cut {
        None => {
            gc(repo, "now")?;
            control::at(Point::Collected)?;
            let left = still_there(repo, blobs)?;
            drop(guard);
            left
        }
        Some(cut) => {
            drop(guard);
            control::at(Point::Released)?;
            gc(repo, &format!("@{cut}"))?;
            control::at(Point::Collected)?;
            let mut left = still_there(repo, blobs)?;
            if !left.is_empty() {
                // git keeps an old packed blob when somebody wrote the same bytes meanwhile: once more, with the lock, taking everything that no ref reaches
                let again = lock(tree)?;
                gc(repo, "now")?;
                left = still_there(repo, blobs)?;
                drop(again);
            }
            left
        }
    };
    control::at(Point::Checked)?;
    Ok(kept_remains(&left))
}

/// What the note is: none (`NotFound`), readable, or there and not understood. A read error that is not `NotFound` is an error: it is never taken for "nothing to do".
enum Seen {
    None,
    Note(Box<Recovery>),
    Damaged,
}

fn read_note(file: &Path) -> Result<Seen, String> {
    match crate::fsutil::read(file) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).map_or(Seen::Damaged, |n| Seen::Note(Box::new(n)))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Seen::None),
        Err(e) => Err(format!("the note of the purge cannot be read ({e}); nothing was changed")),
    }
}

/// The note is done with: its remains (old versions that git keeps) are kept **in the note** until the caller has written them into the report and calls [`release_note`], so that a
/// stop in between loses nothing; without remains the note goes at once. The temporary refs go in both cases, the note last.
pub(super) fn settle_note(repo: &Repo, file: &Path, note: &mut Recovery, remains: &[Remain]) -> Result<(), String> {
    if remains.is_empty() {
        return remove_note(repo, file);
    }
    note.kept = Some(remains.to_vec());
    write_recovery(file, note)?;
    clear_temp(repo)
}

/// The report of the remains is written: the note of the run goes (none is fine).
pub fn release_note(repo: &Repo) -> Result<(), String> {
    if let Some(h) = held::find(repo) {
        release_in(&h)?;
    }
    release_in(repo)
}

fn release_in(repo: &Repo) -> Result<(), String> {
    if !pending_in(repo) {
        return Ok(());
    }
    remove_note(repo, &recovery_file(repo)?)
}

/// Finish what a stopped run left, at the start of every run (and of a sync, with less, see [`recover`]): the remains are the old blobs that git keeps; they stay in the note until
/// [`release_note`]. Nothing is searched before this is done. Costs a file test when there is no note.
pub fn finish_stopped(repo: &Repo, tree: &TreeLock) -> Result<Vec<Remain>, String> {
    let mut remains = finish_in(repo, tree)?;
    if let Some(h) = held::find(repo) {
        super::merge_remains(&mut remains, &finish_in(&h, tree)?);
    }
    Ok(remains)
}

fn finish_in(repo: &Repo, tree: &TreeLock) -> Result<Vec<Remain>, String> {
    if !pending_in(repo) {
        return Ok(vec![]);
    }
    let guard = lock(tree)?;
    let file = recovery_file(repo)?;
    let mut note = match read_note(&file)? {
        Seen::None => return Ok(vec![]),
        Seen::Damaged => {
            // not understood: no ref is touched; the clean-up runs with the lock held throughout, then the note goes
            let remains = finish(repo, tree, guard, &[], &[], true)?;
            let mut empty = Recovery::default();
            settle_note(repo, &file, &mut empty, &remains)?;
            return Ok(remains);
        }
        Seen::Note(n) => *n,
    };
    if let Some(kept) = note.kept.take() {
        // the clean-up was done; only the report is waiting
        return Ok(kept);
    }
    let remains = match note.kind {
        Kind::Local => finish_local(repo, tree, guard, &file, &note)?,
        Kind::Synced if pushed_through(repo, &note)? => {
            took_in(repo, &note)?;
            finish(repo, tree, guard, &note.refs, &note.blobs, false)?
        }
        Kind::Synced => {
            super::recover_synced(repo, &file, note)?;
            return Ok(vec![]);
        }
    };
    settle_note(repo, &file, &mut note, &remains)?;
    Ok(remains)
}

fn finish_local(repo: &Repo, tree: &TreeLock, guard: TreeGuard, file: &Path, note: &Recovery) -> Result<Vec<Remain>, String> {
    if !settle_refs(repo, note)? {
        // the refs were not moved (or are back): nothing of the old history is let go
        remove_note(repo, file)?;
        return Ok(vec![]);
    }
    let refs: Vec<(String, String)> = note.moves.iter().map(|(n, o, _)| (n.clone(), o.clone())).collect();
    finish(repo, tree, guard, &refs, &note.blobs, false)
}

/// A local purge whose refs could not be moved: the refs are brought to one state, and when none moved the note and the temporary refs are removed (when they did move the next run
/// finishes the purge).
pub(super) fn abandon(repo: &Repo, file: &Path, note: &Recovery) -> Result<(), String> {
    if settle_refs(repo, note)? {
        Ok(())
    } else {
        remove_note(repo, file)
    }
}

/// The sync's part, for a caller that holds **no** lock (the start of a sync, `gitsync::cycle`): it writes in the vault (refs, the index, the marker file), so it takes the lock of the
/// vault (SYNC-145). **A sync with nothing to recover takes none**: the note is looked for first, a file test, and only when it is there the lock is waited for and the note is read
/// **again under it** (it may be gone or changed meanwhile); the guard is held until the work, the removal of the note included, is done. True when it rolled back.
pub fn recover(repo: &Repo, tree: &TreeLock) -> Result<bool, String> {
    let held = match held::find(repo) {
        Some(h) => recover_in(&h, tree)?,
        None => false,
    };
    Ok(recover_in(repo, tree)? || held)
}

fn recover_in(repo: &Repo, tree: &TreeLock) -> Result<bool, String> {
    if matches!(read_note(&recovery_file(repo)?)?, Seen::None) {
        return Ok(false);
    }
    let _guard = tree.hold();
    recover_locked(repo)
}

/// The sync's part (it collects nothing): a local note is brought to one state (all refs moved, which the next run finishes, or all back, which removes the
/// note); a synced note is rolled back, or, when its push went through, is only noted as taken in (`took_in`) and left for the next run to finish; a note that is not understood or
/// waits only for its report is left. True when it rolled back. **The caller holds the lock of the vault** (`run` and `synced` do, the sync takes it in [`recover`]); the lock is not
/// re-entrant, so nothing in here takes it again.
pub(super) fn recover_locked(repo: &Repo) -> Result<bool, String> {
    let file = recovery_file(repo)?;
    let note = match read_note(&file)? {
        Seen::None | Seen::Damaged => return Ok(false),
        Seen::Note(n) => *n,
    };
    if note.kept.is_some() {
        return Ok(false);
    }
    match note.kind {
        Kind::Local if settle_refs(repo, &note)? => Ok(false),
        Kind::Local => {
            remove_note(repo, &file)?;
            Ok(true)
        }
        Kind::Synced if pushed_through(repo, &note)? => {
            took_in(repo, &note)?;
            Ok(false)
        }
        Kind::Synced => super::recover_synced(repo, &file, note),
    }
}

fn tracking(note: &Recovery) -> Option<String> {
    note.branch.as_ref().map(|b| format!("refs/remotes/{REMOTE}/{b}"))
}

/// Did the push of a synced rewrite go through while the program was cut off: the remote-tracking branch, which git sets when the remote has taken the push, holds the commit of the
/// marker (or a commit after it).
fn pushed_through(repo: &Repo, note: &Recovery) -> Result<bool, String> {
    let (Some(marker), Some(tracking)) = (&note.marker, tracking(note)) else { return Ok(false) };
    if !repo.run(&os(&["rev-parse", "--verify", "--quiet", &format!("{tracking}^{{commit}}")]))?.ok {
        return Ok(false);
    }
    Ok(repo.run(&os(&["merge-base", "--is-ancestor", marker, &tracking]))?.ok)
}

/// What the end of `synced` does after a push that went through, for a run that was cut off: the note of the tip taken in moves on to **the marker commit of the note** (never the
/// remote-tracking branch, which a fetch may have moved past commits this device has not taken in), and only while the rewrite is not recorded as applied; then it is recorded.
/// In this order: a failure of the first leaves the second undone and is tried again.
fn took_in(repo: &Repo, note: &Recovery) -> Result<(), String> {
    if let Some(id) = &note.id {
        if repo.run(&os(&["config", "--get-all", APPLIED]))?.text().lines().any(|l| l == id) {
            return Ok(());
        }
    }
    if let (Some(branch), Some(marker)) = (&note.branch, &note.marker) {
        crate::git::taken_in::moved_on(&repo.git, &repo.vault, branch, marker, true)?;
    }
    if let Some(id) = &note.id {
        repo.ok(&os(&["config", "--add", APPLIED, id]))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0123456789abcdef0123456789abcdef01234567";
    const B: &str = "fedcba9876543210fedcba9876543210fedcba98";

    fn asked() -> Vec<String> {
        vec![A.to_string(), B.to_string()]
    }

    // spec: CHAT-573
    #[test]
    fn chat_573_the_answer_about_the_old_blobs_is_read_strictly_and_missing_is_the_good_one() {
        // the break: in `parse_present` treat any line that is not `missing` as there (or accept a line of another object): a cut or foreign answer then counts as an old blob that is still there or gone
        assert_eq!(parse_present(format!("{A} missing\n{B} blob 12\n").as_bytes(), &asked()).unwrap(), vec![false, true]);
        assert_eq!(parse_present(format!("{A} missing\n{B} missing\n").as_bytes(), &asked()).unwrap(), vec![false, false]);
        for bad in [
            format!("{A} missing\n"),
            format!("{A} missing\n{B} missing\nextra\n"),
            format!("{A} missing\n{A} blob 3\n"),
            format!("{A} missing\n{B} tree 3\n"),
            format!("{A} missing\n{B} blob x\n"),
            format!("{A} missing\n{B} blob 3"),
            format!("{A} missing\n{B} garbage\n"),
        ] {
            assert!(parse_present(bad.as_bytes(), &asked()).is_err(), "{bad:?}");
        }
    }
}
