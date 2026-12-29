//! The files of a merge conflict while another program saves them (SYNC-008, SYNC-009, SYNC-126, SYNC-124, #1432): `resolve` replaces a file only if it still holds the
//! bytes it read, keeps every text it did not write as a conflict copy, and leaves a merge that it could not finish, with an edit only in a file, for the next sync. Each
//! test lets "another program" save (or delete) the file in the moment between the read and the replace, with the fault hooks of `shale-fsio` (per thread).

use super::cycle::{merge_fingerprints, resolve};
use super::interrupted_tests::diverge;
use super::{sync, Report};
use crate::git::tests::{assert_no_markers, read, write, Env};
use crate::git::{identity, Git, Options, TreeLock};
use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};
use crate::vault::NOTE_TRIES;
use shale_fsio::fault::{self, Fault, Step};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// git's merge of `theirs` into `ours` in `b`, stopped with a conflict in `Note.md`, with the note of the sync's merge: the state in which `resolve` runs.
/// Returns what git left in the conflicted files, as `merge_fingerprints` takes it.
pub(super) fn merge_stopped(env: &Env, b: &Path, ours: &str, theirs: &str) -> BTreeMap<PathBuf, Option<u64>> {
    super::interrupted::begin(&env.git, b, ours, theirs, &[], &[]).unwrap();
    let words = ["-c", "user.name=t", "-c", "user.email=t@example.org", "merge", "--no-ff", "--no-edit", theirs];
    let args: Vec<&OsStr> = words.iter().map(|w| OsStr::new(*w)).collect();
    assert!(!env.git.run(b, &args).unwrap().ok, "the merge stops with a conflict");
    assert!(read(b, "Note.md").contains("<<<<<<<"));
    merge_fingerprints(&env.git, b).unwrap()
}

/// The texts of the conflict copies of `Note.md` in `b`, sorted.
pub(super) fn copies(b: &Path) -> Vec<String> {
    copies_of(b, "Note")
}

/// The texts of the conflict copies of `<stem>.md` in `b`, sorted.
pub(super) fn copies_of(b: &Path, stem: &str) -> Vec<String> {
    let mut texts: Vec<String> = fs::read_dir(b).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(&format!("{stem} (conflict "))).map(|c| read(b, &c)).collect();
    texts.sort();
    texts
}

fn exchanges(b: &Path, plain: bool) -> bool {
    plain || shale_fsio::exchange_supported(b)
}

pub(super) const OURS: &str = "one\ntwo by b\nthree\n";
pub(super) const THEIRS: &str = "one\ntwo by a\nthree\n";

// spec: SYNC-126, SYNC-008, DATA-003
#[test]
fn sync_126_a_text_saved_between_the_read_and_the_replace_of_a_conflicted_file_is_kept_as_a_copy_and_the_remote_text_is_applied() {
    for plain in [false, true] {
        let (env, _remote, b, ours, theirs) = diverge(&format!("cf-race-{plain}"), true);
        if !exchanges(&b, plain) {
            continue;
        }
        let seen = merge_stopped(&env, &b, &ours, &theirs);
        let ident = identity(&env.git, &b).unwrap();
        let mut report = Report::default();
        // the break: in `conflict_file::settle` replace the `replace_file_bytes(...)` call by `crate::fsutil::write_atomic_in(made.vault, &abs, want)` (answer `true`, the unchecked write):
        // their text is overwritten and no copy of it is made, so `copies` lacks it
        let armed = their_moments(&b.join("Note.md"), &[saves("typed meanwhile\n")], plain, 0);
        resolve(crate::git::TreeGuard::shared_test(), &env.git, &b, &env.opts("test"), &ident, &mut report, &seen).unwrap();
        drop(armed);
        assert_eq!(read(&b, "Note.md"), THEIRS, "the remote's text is at the path, plain {plain}");
        assert_eq!(copies(&b), vec![OURS.to_string(), "typed meanwhile\n".to_string()], "both the typed text and our side, plain {plain}");
        assert_eq!(report.conflicts.len(), 2, "{report:?}");
        assert!(hidden_in(&b).is_empty(), "nothing hidden is left, plain {plain}");
        assert_no_markers(&b);
        assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
    }
}

// spec: SYNC-126, DATA-003
#[test]
fn sync_126_a_conflicted_file_that_another_program_keeps_changing_is_reported_after_the_tries_with_every_text_it_read_kept_and_the_newest_in_the_file() {
    let (env, _remote, b, ours, theirs) = diverge("cf-tries", true);
    if !shale_fsio::exchange_supported(&b) {
        return;
    }
    let seen = merge_stopped(&env, &b, &ours, &theirs);
    let ident = identity(&env.git, &b).unwrap();
    let mut report = Report::default();
    let saved: Vec<Theirs> = (0..NOTE_TRIES).map(|i| saves(&format!("saved {i}\n"))).collect();
    // the break: in `conflict_file::settle` read `for _ in 0..1` instead of `for _ in 0..NOTE_TRIES` (one try: no copy of "saved 0" is made, and the error says the same), or end the loop
    // with `Ok(())` instead of the error
    let armed = their_moments(&b.join("Note.md"), &saved, false, 0);
    let e = resolve(crate::git::TreeGuard::shared_test(), &env.git, &b, &env.opts("test"), &ident, &mut report, &seen).unwrap_err();
    drop(armed);
    assert!(e.message.contains("again and again"), "{}", e.message);
    assert_eq!(e.unkept.as_deref(), Some(Path::new("Note.md")), "the newest text is only in the file");
    assert_eq!(read(&b, "Note.md"), format!("saved {}\n", NOTE_TRIES - 1), "their newest text stays whole");
    let want: Vec<String> = (0..NOTE_TRIES - 1).map(|i| format!("saved {i}\n")).collect();
    assert_eq!(copies(&b), want, "every text that was read is a copy");
    assert_eq!(report.conflicts.len(), NOTE_TRIES - 1, "{report:?}");
    assert!(hidden_in(&b).is_empty());
}

// spec: SYNC-126, SYNC-009, DATA-003
#[test]
fn sync_126_a_conflicted_file_that_another_program_deletes_between_the_read_and_the_replace_is_made_again_with_the_remote_text() {
    for plain in [false, true] {
        let (env, _remote, b, ours, theirs) = diverge(&format!("cf-gone-{plain}"), true);
        if !exchanges(&b, plain) {
            continue;
        }
        let seen = merge_stopped(&env, &b, &ours, &theirs);
        let ident = identity(&env.git, &b).unwrap();
        let mut report = Report::default();
        // the break: in `conflict_file::settle` treat the `NotFound` of the replace as success (`Err(e) if … => true`): the file stays deleted and `git add` fails, or the remote's text is missing
        let armed = their_moments(&b.join("Note.md"), &[None], plain, 0);
        resolve(crate::git::TreeGuard::shared_test(), &env.git, &b, &env.opts("test"), &ident, &mut report, &seen).unwrap();
        drop(armed);
        assert_eq!(read(&b, "Note.md"), THEIRS, "a changed version beats a deletion, plain {plain}");
        assert_eq!(copies(&b), vec![OURS.to_string()], "our side is kept, plain {plain}");
        assert!(hidden_in(&b).is_empty());
        assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
    }
}

// spec: SYNC-126, SYNC-008
#[test]
fn sync_126_the_name_of_the_copy_of_our_side_that_another_program_takes_meanwhile_is_not_overwritten_and_the_next_name_is_used() {
    let (env, _remote, b, ours, theirs) = diverge("cf-name", true);
    let seen = merge_stopped(&env, &b, &ours, &theirs);
    let ident = identity(&env.git, &b).unwrap();
    let mut report = Report::default();
    let taken = b.join("Note (conflict 2026-11-14 1200).md");
    let their = taken.clone();
    // the writes of `resolve`: the replace of the file (OpenTemp 0), the copy of our side (OpenTemp 1): the name is free when it is chosen, and taken before the copy is made
    // the break: in `conflict_file::keep_copy` treat `AlreadyExists` as an error (`Err(e) => return Err(…)` for every kind) or write the copy with `write_atomic_in`: the other
    // program's text is lost or the resolution fails
    let armed = fault::arm(Step::OpenTemp, 1, Fault::Run(Box::new(move || fs::write(&their, "someone else's\n").unwrap())));
    resolve(crate::git::TreeGuard::shared_test(), &env.git, &b, &env.opts("test"), &ident, &mut report, &seen).unwrap();
    drop(armed);
    assert_eq!(fs::read_to_string(&taken).unwrap(), "someone else's\n", "their file is untouched");
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200 2).md"), OURS, "ours is in the next free name");
    assert_eq!(report.conflicts, vec![(std::path::PathBuf::from("Note.md"), std::path::PathBuf::from("Note (conflict 2026-11-14 1200 2).md"))]);
}

// spec: SYNC-126, DATA-003
#[test]
fn sync_126_an_edit_that_cannot_be_copied_stays_in_its_file_and_the_error_says_the_merge_must_not_be_undone() {
    let (env, _remote, b, ours, theirs) = diverge("cf-copy-fails", true);
    let seen = merge_stopped(&env, &b, &ours, &theirs);
    crate::git::tests::write(&b, "Note.md", "typed by another program\n");
    let ident = identity(&env.git, &b).unwrap();
    let mut report = Report::default();
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    let e = resolve(crate::git::TreeGuard::shared_test(), &env.git, &b, &env.opts("test"), &ident, &mut report, &seen).unwrap_err();
    drop(armed);
    // the break: in `conflict_file::first_unkept` return `None` (or let `overwritable` answer `true` for a plain file of another text): `integrate` would undo the merge and
    // the typed text would go
    assert_eq!(e.unkept.as_deref(), Some(Path::new("Note.md")), "{}", e.message);
    assert_eq!(read(&b, "Note.md"), "typed by another program\n");
    assert!(report.conflicts.is_empty());
}

/// A sync of `b` whose `resolve` fails with the newest text of `Note.md` only in the file: another program saves it at every try. Checks what is left.
fn stuck_sync(tag: &str) -> Option<(Env, std::path::PathBuf)> {
    let (env, _remote, b, _ours, _theirs) = diverge(tag, true);
    if !shale_fsio::exchange_supported(&b) {
        return None;
    }
    let saved: Vec<Theirs> = (0..NOTE_TRIES).map(|i| saves(&format!("saved {i}\n"))).collect();
    let armed = their_moments(&b.join("Note.md"), &saved, false, 0);
    let e = env.try_sync(&b).unwrap_err();
    drop(armed);
    assert!(e.contains("NOT undone"), "the error says that the merge was left: {e}");
    assert!(b.join(".git").join("MERGE_HEAD").exists(), "the merge is still going");
    assert!(b.join(".git").join("shale-merge.json").exists(), "its note is still there");
    assert_eq!(read(&b, "Note.md"), format!("saved {}\n", NOTE_TRIES - 1), "the edit is in the file");
    Some((env, b))
}

/// What the next sync must have made of `stuck_sync`: the merge is done, and every text is somewhere.
fn assert_recovered(env: &Env, b: &Path, r: &Report) {
    assert_eq!(read(b, "Note.md"), THEIRS, "the remote's text at the path");
    let texts = copies(b);
    for want in (0..NOTE_TRIES).map(|i| format!("saved {i}\n")).chain([OURS.to_string()]) {
        assert!(texts.contains(&want), "{want:?} is a copy: {texts:?}");
    }
    assert!(!b.join(".git").join("MERGE_HEAD").exists() && !b.join(".git").join("shale-merge.json").exists());
    assert_no_markers(b);
    assert_eq!(env.git(b, &["status", "--porcelain"]), "");
    assert!(r.pushed, "{r:?}");
}

// spec: SYNC-126, SYNC-124, SYNC-123, SYNC-128
#[test]
fn sync_124_a_failed_resolution_with_an_edit_only_in_the_file_leaves_the_merge_and_the_next_sync_keeps_the_edit_and_finishes_it() {
    let Some((env, b)) = stuck_sync("cf-stuck-same") else { return };
    // To break both tests, make `conflict_file::overwritable` use `left.is_some()` in place of `left == Some(digest)`.
    // Both checks then allow the abort, and `stuck_sync` fails because it expected the merge to stay open.
    let r = env.sync(&b);
    assert_recovered(&env, &b, &r);
}

// spec: SYNC-126, SYNC-124, SYNC-123, SYNC-128
#[test]
fn sync_124_after_a_restart_the_next_sync_finds_the_left_merge_by_what_is_on_disk_alone() {
    let Some((env, b)) = stuck_sync("cf-stuck-restart") else { return };
    // nothing is carried over: a new git (program and environment as the program starts them), other options (another stamp), a new tree lock, a new report
    let git = Git { program: env.git.program.clone(), env: env.git.env.clone() };
    let opts = Options { stamp: "2026-11-15 0900".into(), ..env.opts("test") };
    // To break recovery alone, negate the comparison between `MERGE_HEAD` and `note.theirs` in `interrupted::recover`.
    // The first sync still leaves the merge on disk, but the new sync refuses to proceed while it is ongoing.
    let r = sync(&git, &b, &opts, &TreeLock::default()).unwrap();
    assert_eq!(read(&b, "Note.md"), THEIRS);
    let texts = copies(&b);
    for want in (0..NOTE_TRIES).map(|i| format!("saved {i}\n")).chain([OURS.to_string()]) {
        assert!(texts.contains(&want), "{want:?} is a copy: {texts:?}");
    }
    assert!(!b.join(".git").join("MERGE_HEAD").exists() && !b.join(".git").join("shale-merge.json").exists());
    assert_no_markers(&b);
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
    assert!(r.pushed, "{r:?}");
}

const OTHER_OURS: &str = "other\nby b\n";
const OTHER_THEIRS: &str = "other\nby a\n";

/// [`diverge`] with two conflicted files: a and b both changed `Note.md` and `Other.md` (`Note.md` is settled first). Returns the environment, the remote and b.
fn diverge_two(tag: &str) -> (Env, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\ntwo\nthree\n");
    write(&a, "Other.md", "other\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, "Note.md", THEIRS);
    write(&a, "Other.md", OTHER_THEIRS);
    env.sync(&a);
    write(&b, "Note.md", OURS);
    write(&b, "Other.md", OTHER_OURS);
    env.git(&b, &["add", "-A"]);
    env.git(&b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's change"]);
    env.git(&b, &["fetch", "-q", "origin"]);
    (env, remote, b)
}

/// The sync after a failed one has finished the merge of `diverge_two`: both files have the remote's text, the merge and its note are gone, the push is done.
fn assert_two_finished(env: &Env, b: &Path, r: &Report) {
    assert_eq!(read(b, "Note.md"), THEIRS);
    assert_eq!(read(b, "Other.md"), OTHER_THEIRS);
    assert!(!b.join(".git").join("MERGE_HEAD").exists() && !b.join(".git").join("shale-merge.json").exists());
    assert_no_markers(b);
    assert_eq!(env.git(b, &["status", "--porcelain"]), "");
    assert!(r.pushed, "{r:?}");
}

// spec: SYNC-124, SYNC-126, SYNC-123
#[test]
fn sync_124_an_edit_of_a_conflicted_file_that_is_not_settled_yet_stops_the_undo_when_an_earlier_file_fails_and_the_next_sync_keeps_it() {
    let (env, _remote, b) = diverge_two("cf-two-unsettled");
    if !shale_fsio::exchange_supported(&b) {
        return;
    }
    let other = b.join("Other.md");
    // the replace of `Note.md` (the first exchange of the sync) fails, and in that moment another program saves `Other.md`, which is not settled yet
    // the break: in `conflict_file::first_unkept` look only at the path that failed (`paths = [first]`) or return `None`: `git merge --abort` puts b's text over `Other.md`,
    // the error says "undone" and "typed meanwhile" is gone
    let armed = fault::arm(Step::Exchange, 0, Fault::RunThenError(Box::new(move || fs::write(&other, "typed meanwhile\n").unwrap())));
    let e = env.try_sync(&b).unwrap_err();
    drop(armed);
    assert!(e.contains("NOT undone") && e.contains("Other.md"), "the error says that the merge was left and why: {e}");
    assert!(b.join(".git").join("MERGE_HEAD").exists(), "the merge is still going");
    assert!(b.join(".git").join("shale-merge.json").exists(), "its note is still there");
    assert_eq!(read(&b, "Other.md"), "typed meanwhile\n", "the edit is in the file");
    let r = env.sync(&b);
    assert_two_finished(&env, &b, &r);
    let texts = copies_of(&b, "Other");
    assert!(texts.contains(&"typed meanwhile\n".to_string()) && texts.contains(&OTHER_OURS.to_string()), "{texts:?}");
}

// spec: SYNC-124, SYNC-126, SYNC-123
#[test]
fn sync_124_an_edit_of_a_conflicted_file_after_it_was_settled_stops_the_undo_when_a_later_file_fails_and_the_next_sync_keeps_it() {
    let (env, _remote, b) = diverge_two("cf-two-settled");
    if !shale_fsio::exchange_supported(&b) {
        return;
    }
    let note = b.join("Note.md");
    // `Note.md` is settled (the first exchange); then another program saves it, and the replace of `Other.md` (the second exchange) fails
    // the break: in `conflict_file::first_unkept` skip the paths that `made.safe` knows (`made.safe.contains_key(path)` answers `true` before the digest is looked at): the
    // abort puts b's text over `Note.md` and "typed after" is gone; or in `settle` call `made.safe_text(path, want)` with a digest of any text: the same
    let armed = fault::arm(Step::Exchange, 1, Fault::RunThenError(Box::new(move || fs::write(&note, "typed after\n").unwrap())));
    let e = env.try_sync(&b).unwrap_err();
    drop(armed);
    assert!(e.contains("NOT undone") && e.contains("Note.md"), "the error says that the merge was left and why: {e}");
    assert!(b.join(".git").join("MERGE_HEAD").exists(), "the merge is still going");
    assert_eq!(read(&b, "Note.md"), "typed after\n", "the edit is in the file");
    let r = env.sync(&b);
    assert_two_finished(&env, &b, &r);
    let texts = copies(&b);
    assert!(texts.contains(&"typed after\n".to_string()) && texts.contains(&OURS.to_string()), "{texts:?}");
}

// spec: SYNC-123, SYNC-124
#[test]
fn sync_123_a_failure_with_no_edit_in_any_conflicted_file_undoes_the_merge_whichever_file_fails() {
    for skip in [0, 1] {
        let (env, _remote, b) = diverge_two(&format!("cf-two-undone-{skip}"));
        if !shale_fsio::exchange_supported(&b) {
            return;
        }
        // the replace of the first (0) or of the second (1) file fails; nothing else is saved
        // the break: in `conflict_file::overwritable` answer `false` for a plain file whose digest is git's (`left == Some(digest) ||` removed: skip 0, the file holds git's
        // markers), or in `settle` leave out `made.safe_text(path, want)` (skip 1, the first file holds the text this run wrote): the merge is left going and "NOT undone" is said
        let armed = fault::arm(Step::Exchange, skip, Fault::Error);
        let e = env.try_sync(&b).unwrap_err();
        drop(armed);
        assert!(e.contains("the merge was undone"), "skip {skip}: {e}");
        assert!(!b.join(".git").join("MERGE_HEAD").exists() && !b.join(".git").join("shale-merge.json").exists(), "skip {skip}: nothing is left going");
        assert_eq!(read(&b, "Note.md"), OURS, "skip {skip}");
        assert_eq!(read(&b, "Other.md"), OTHER_OURS, "skip {skip}");
        let r = env.sync(&b);
        assert_two_finished(&env, &b, &r);
    }
}
