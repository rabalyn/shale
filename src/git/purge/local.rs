//! The purge of a history that no remote has, without the tree lock for its long parts (CHAT-573).
//!
//! 1. Without the lock: the list of the blocks, the search and the building of the new objects; temporary refs `refs/shale/purge/<n>` point at the new tips.
//! 2. With the lock: the refs are where the search saw them, no merge or rebase goes on, the notes that were read hold the same blocks, the new history is complete. Anything else
//!    lets the lock go and starts again, [`TRIES`] times at most; the last try holds the lock throughout.
//! 3. Still with the lock: the recovery note is written to the disk, then all refs move in one transaction, then the index, the reflogs and the left-overs are dealt with
//!    ([`recovery::finish`] goes on from there: the collection outside the lock, the check of the old blobs).
//! 4. The last look, then the temporary refs and the note are removed, the note last.
//!
//! A run that is stopped anywhere is finished by the next one (`recovery::finish_stopped`).

use super::build::{build, clear_temp, move_refs, set_temp, Built, Reuse};
use super::control::{self, crashed, unwatch, Point};
use super::earlier::{self, Expect};
use super::recovery::{abandon, complete_history, finish, guard_staged, lock, recovery_file, settle_note, stands, write_recovery, Kind, Recovery};
use super::{
    addons_of, assess_completed, commit_refs, complete_held, ensure_idle, held_sets, merge_remains, search, stashes_holding, targets, tips, unknown_of, with_in_vault, Assessment, HeldNow, MediaFolder, Outcome, Redaction, Remain, Repo,
};
use crate::git::{TreeGuard, TreeLock};
use std::collections::{BTreeSet, HashMap};

/// How often the building is made without the lock, before the last try holds the lock from the start to the end.
pub(crate) const TRIES: usize = 3;

/// Tests: the number of the try a run was at last on this thread.
#[cfg(test)]
thread_local!(pub(crate) static TRIES_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) });

/// What a try starts from: the complete list of the deletions, what the notes on disk held when it was made (`held_values`, for each deletion that takes blocks out) and the
/// look at the history.
pub(super) struct First {
    /// the refs as they were before the list was made: a commit between the list and the search is a ref that moved
    pub refs: Vec<(String, String)>,
    pub reds: Vec<Redaction>,
    pub held: Vec<Option<HeldNow>>,
    pub a: Assessment,
}

/// What a try made of the run.
enum Prep {
    /// the run is over (nothing to do, or the history became one that a remote has)
    Done((Outcome, Vec<Remain>)),
    /// something moved meanwhile: the lock is let go
    Again,
    /// everything is checked and the lock is held
    Go(Box<Go>),
}

struct Go {
    built: Built,
    guard: TreeGuard,
    reds: Vec<Redaction>,
    a: Assessment,
    throughout: bool,
    /// the messages for which no note was found: the last look says the versions that keep a draft for them (CHAT-577)
    unknown: BTreeSet<String>,
}

/// What the check under the lock found.
enum Check {
    Fine,
    /// a ref is not where the search saw it
    Moved,
    /// a note that the list of the blocks was made from holds other blocks now
    Read,
    /// an object of the new history is missing
    Missing,
    /// the set that was asked about is not the one that is there (CHAT-576)
    Differs,
}

/// The first look of a try that is not the first: the list of the blocks and the look at the history, made again.
fn first_of(repo: &Repo, reds0: &[Redaction]) -> Result<First, String> {
    let refs = commit_refs(repo)?;
    let (reds, held) = complete_held(repo, reds0)?;
    control::at(Point::Listed)?;
    let a = assess_completed(repo, &reds, &unknown_of(&reds, &held))?;
    Ok(First { refs, reds, held, a })
}

/// Run the purge of the local history of `reds0`; `first` is what the caller looked at already, `guard` is the lock when the caller holds it (then there is one try and the lock stays).
pub(super) fn run(repo: &Repo, tree: &TreeLock, reds0: &[Redaction], mut first: Option<First>, mut guard: Option<TreeGuard>, expect: Option<&Expect<'_>>) -> Result<(Outcome, Vec<Remain>), String> {
    let mut reuse: Reuse = HashMap::new();
    for attempt in 1..=TRIES + 1 {
        #[cfg(test)]
        TRIES_MADE.with(|c| c.set(attempt));
        if guard.is_none() && attempt > TRIES {
            guard = Some(cleaned(repo, lock(tree))?);
        }
        let f = match first.take() {
            Some(f) => f,
            None => cleaned(repo, first_of(repo, reds0))?,
        };
        match cleaned(repo, prepare(repo, tree, reds0, f, guard.take(), &mut reuse, expect))? {
            Prep::Done(done) => return Ok(done),
            Prep::Go(go) => return commit(repo, tree, *go),
            Prep::Again => {}
        }
    }
    Err("the history kept changing while it was rewritten".into())
}

/// An error before the note is written takes the temporary refs away again: nothing is changed (a stop that ends the run as if the program had died leaves them, as the program's end would).
fn cleaned<T>(repo: &Repo, r: Result<T, String>) -> Result<T, String> {
    if r.as_ref().is_err_and(|e| !crashed(e)) {
        let _ = clear_temp(repo);
    }
    r
}

/// Without the lock: the search and the new objects; then the lock and the check.
fn prepare(repo: &Repo, tree: &TreeLock, reds0: &[Redaction], f: First, guard: Option<TreeGuard>, reuse: &mut Reuse, expect: Option<&Expect<'_>>) -> Result<Prep, String> {
    let First { refs, reds, held, a } = f;
    let unknown = unknown_of(&reds, &held);
    // what an earlier try made, or a run that was cut off while it built, is taken away first
    clear_temp(repo)?;
    if a.commits == 0 {
        return Ok(Prep::Done((if a.unclear.is_empty() { Outcome::Clean } else { Outcome::Unclear(a.unclear) }, a.remains)));
    }
    if a.pushed {
        // a remote has the commits now: the person is asked first
        return Ok(Prep::Done((Outcome::NeedsConsent(a), vec![])));
    }
    if repo.git_dir.is_none() {
        ensure_idle(&repo.git, &repo.vault)?;
    }
    let (built, digest) = make(repo, &reds, reuse, expect.is_some())?;
    // the search of this try finds the set that was asked about, or nothing is built any further (CHAT-576)
    if let (Some(e), Some(d)) = (expect, &digest) {
        e.agrees(d)?;
    }
    let throughout = guard.is_some();
    if built.seen != refs {
        // a commit came between the list of the blocks and the search: the list does not cover it
        if throughout {
            return Err("the history changed while it was rewritten".into());
        }
        *reuse = built.reuse();
        return Ok(Prep::Again);
    }
    if built.map.is_empty() {
        return Ok(Prep::Done((Outcome::Clean, built.remains)));
    }
    set_temp(repo, &built.new_tips())?;
    control::at(Point::Built)?;
    let guard = match guard {
        Some(g) => g,
        None => lock(tree)?,
    };
    match check(repo, &built, reds0, &held, expect)? {
        Check::Fine => {}
        Check::Differs => return Err(control::DIFFERS.into()),
        _ if throughout => return Err("the history changed while it was rewritten".into()),
        found => {
            drop(guard);
            // what was built stays useful when only a ref moved; when an object is missing or the notes changed it is built again from the start
            *reuse = if matches!(found, Check::Moved) { built.reuse() } else { HashMap::new() };
            return Ok(Prep::Again);
        }
    }
    control::at(Point::Locked)?;
    Ok(Prep::Go(Box::new(Go { built, guard, reds, a, throughout, unknown })))
}

/// Without the lock: the search of the history and the new blobs, trees and commits; with `digest` also the digest of the set the search found (CHAT-576).
fn make(repo: &Repo, reds: &[Redaction], reuse: &Reuse, digest: bool) -> Result<(Built, Option<String>), String> {
    let t = targets(reds, &MediaFolder::load(&repo.vault), &addons_of(&repo.vault));
    let refs = commit_refs(repo)?;
    let scope = search::scope(repo, &t, search::Mode::Own)?;
    // every cleaned text is written as the search makes it, and none is kept
    let s = search::scan_with(repo, &t, &tips(&refs), &scope, &mut |_: &search::Visit<'_>| {}, true)?;
    control::at(Point::Searched)?;
    let found = digest.then(|| earlier::digest(&t, &s));
    Ok((build(repo, s, &refs, None, reuse, &deletions_digest(reds))?, found))
}

/// What the deletions are, as a short text: two builds of one commit are the same only for the same list.
fn deletions_digest(reds: &[Redaction]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{reds:?}").hash(&mut h);
    format!("{:x}", h.finish())
}

/// Under the lock: is everything as the search saw it, and is the new history complete?
fn check(repo: &Repo, built: &Built, reds0: &[Redaction], held: &[Option<HeldNow>], expect: Option<&Expect<'_>>) -> Result<Check, String> {
    if repo.git_dir.is_none() {
        ensure_idle(&repo.git, &repo.vault)?;
    }
    guard_staged(repo, None, stands::NOTHING_MOVED)?;
    if commit_refs(repo)? != built.seen {
        return Ok(Check::Moved);
    }
    if held_sets(repo, reds0)? != held {
        return Ok(Check::Read);
    }
    // the refs are where the search saw them, so its set is the one that was found; the messages of the asked set must still be deleted messages that nothing vouches for as typed
    if let Some(e) = expect {
        if !e.still()? {
            return Ok(Check::Differs);
        }
    }
    if !complete_history(repo, &built.new_tips(), &built.old_tips())? {
        return Ok(Check::Missing);
    }
    Ok(Check::Fine)
}

/// With the lock held and everything checked: the note, the move of the refs, the clean-up, the last look, and the removal of the temporary refs and the note.
fn commit(repo: &Repo, tree: &TreeLock, go: Go) -> Result<(Outcome, Vec<Remain>), String> {
    let Go { built, guard, reds, a, throughout, unknown } = go;
    let file = recovery_file(repo)?;
    let moves = built.moves();
    let mut note = Recovery { kind: Kind::Local, moves: moves.clone(), blobs: built.old_blobs.clone(), ..Default::default() };
    write_recovery(&file, &note)?;
    // from the note on the run cannot be stopped
    unwatch();
    control::at(Point::NoteWritten)?;
    let step: Vec<(&str, &str, Option<&str>)> = moves.iter().map(|(name, old, new)| (name.as_str(), new.as_str(), Some(old.as_str()))).collect();
    if let Err(e) = move_refs(repo, &step) {
        // the transaction did not go through (a program of the person moved a ref in this moment): the refs are as they were, or are brought to one state
        let _ = abandon(repo, &file, &note);
        return Err(e);
    }
    control::at(Point::Moved)?;
    let olds: Vec<(String, String)> = moves.iter().map(|(name, old, _)| (name.clone(), old.clone())).collect();
    let kept = finish(repo, tree, guard, &olds, &built.old_blobs, throughout)?;
    let stashes = stashes_holding(repo, &reds)?;
    // the last look: the same search on the new history
    let after = assess_completed(repo, &reds, &unknown)?;
    control::at(Point::Looked)?;
    // the note goes last; when old versions are kept it stays until the report of them is written (`release_note`)
    settle_note(repo, &file, &mut note, &kept)?;
    let mut remains = with_in_vault(after.remains, &a.remains);
    merge_remains(&mut remains, &kept);
    let outcome = if after.commits > 0 { Outcome::Incomplete { left: after.commits } } else { Outcome::Purged { commits: built.map.len(), pushed: false, stashes, unclear: a.unclear, note: None } };
    Ok((outcome, remains))
}
