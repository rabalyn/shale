//! The conflict copies of the sync's merge survive every undo (SYNC-123, SYNC-120, SYNC-124, SYNC-126, #1432): `git merge --abort` and `git reset --keep` delete a new file that is in
//! git's index (or in the merge commit) and not in `HEAD`, which is what the copy of an edit is. Real git in a test folder, two devices; a git that fails one call on purpose
//! (a script in the place of the program, as `no_loss_fault_tests::refusing_git`: hooks are off in every git call of Shale, so a hook cannot fail a commit), and the fault hooks of
//! `shale-fsio` for the program that saves meanwhile (per thread). Every test names in `// the break:` the line to take out.

use super::conflict_file_tests::{copies, merge_stopped, OURS, THEIRS};
use super::cycle::resolve;
use super::interrupted_tests::{cut_off, diverge};
use super::{sync_report, Report, SyncFailure};
use crate::git::tests::{assert_no_markers, read, write, Env};
use crate::git::{identity, Git, TreeLock};
use crate::vault::race_tests::{saves, their_moments};
use std::fs;
use std::path::{Path, PathBuf};

const TYPED: &str = "typed meanwhile\n";
const COMMIT: &str = " commit --quiet -m ";

/// A git that is the script `body` (it starts the real one with `exec git "$@"` where it does not interfere).
fn script_git(env: &Env, name: &str, body: &str) -> Git {
    let script = env.folder("scripts").join(name);
    crate::test_exec::write_script(&script, body);
    Git { program: script, env: env.git.env.clone() }
}

/// A git that refuses every command whose words contain one of `words`, with exit 128, and starts the real one for the others.
fn refusing(env: &Env, name: &str, words: &[&str]) -> Git {
    let patterns: Vec<String> = words.iter().map(|w| format!("*\"{w}\"*")).collect();
    script_git(env, name, &format!("#!/bin/sh\ncase \" $* \" in\n  {}) echo 'fatal: refused by the test' >&2; exit 128;;\nesac\nexec git \"$@\"\n", patterns.join("|")))
}

/// The first sync of `b` with the git `failing`, in which another program saves `typed` into the conflicted `Note.md` right before `resolve` replaces it: the sync keeps it as a
/// conflict copy and its own side as another one, stages both, and then the git call that `failing` refuses fails.
fn failed_sync(env: &Env, b: &Path, failing: &Git, typed: &str) -> SyncFailure {
    let armed = their_moments(&b.join("Note.md"), &[saves(typed)], false, 0);
    let failure = sync_report(failing, b, &env.opts("test"), &TreeLock::default()).unwrap_err();
    drop(armed);
    failure
}

fn merge_going(b: &Path) -> bool {
    b.join(".git").join("MERGE_HEAD").exists()
}

fn note_exists(b: &Path) -> bool {
    b.join(".git").join("shale-merge.json").exists()
}

/// After an undo: the merge is gone, `Note.md` holds our text, the two copies (of the edit `typed` and of our side) are untracked files on the disk, in no index, and the
/// report of the failed sync names both.
fn assert_copies_kept(env: &Env, b: &Path, failure: &SyncFailure, typed: &str) {
    assert!(!merge_going(b) && !note_exists(b), "nothing is left going: {}", failure.error);
    assert_eq!(read(b, "Note.md"), OURS);
    assert_eq!(copies(b), vec![OURS.to_string(), typed.to_string()], "both copies are on the disk with their text");
    assert_eq!(failure.report.conflicts.len(), 2, "the report names both copies: {:?}", failure.report);
    for (file, copy) in &failure.report.conflicts {
        assert_eq!(file, Path::new("Note.md"));
        assert!(b.join(copy).is_file(), "{} is there", copy.display());
    }
    assert!(!env.git(b, &["ls-files"]).contains("(conflict"), "no copy is in the index");
    let status = env.git(b, &["status", "--porcelain"]);
    assert!(status.lines().count() == 2 && status.lines().all(|l| l.starts_with("??")), "the copies are untracked files: {status}");
}

/// The next sync (real git) commits the copies, makes the merge again with no second copy of either side, pushes, and the other device gets both.
fn assert_next_sync_finishes(env: &Env, remote: &Path, b: &Path, typed: &str) {
    let r = env.sync(b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(read(b, "Note.md"), THEIRS);
    // the break: in `conflict_file::keep_ours` take the `same_copy` call out (a copy of our side is made again at every try: three copies), or in `settle` copy the text of the
    // edit again although `seen` is not what is read (the edit's path holds HEAD's text again, so it must not)
    assert_eq!(copies(b), vec![OURS.to_string(), typed.to_string()], "exactly one copy of the edit and one of our side");
    assert_eq!(r.conflicts.len(), 1, "the copy of our side that was used again is reported like a new one: {r:?}");
    assert_eq!(read(b, &r.conflicts[0].1.to_string_lossy()), OURS);
    assert_no_markers(b);
    assert_eq!(env.git(b, &["status", "--porcelain"]), "");
    assert_eq!(env.git(remote, &["rev-parse", "main"]), env.git(b, &["rev-parse", "HEAD"]));
    let a = env.root.join("a");
    env.sync(&a);
    assert_eq!(read(&a, "Note.md"), THEIRS);
    assert_eq!(copies(&a), vec![OURS.to_string(), typed.to_string()], "the other device has both copies");
}

// spec: SYNC-123, SYNC-126, DATA-003
#[test]
fn sync_123_a_commit_that_fails_after_the_add_leaves_the_copy_of_an_edit_on_the_disk_and_the_next_sync_commits_it_without_a_second_copy() {
    let (env, remote, b, _ours, _theirs) = diverge("cu-commit", true);
    if !shale_fsio::exchange_supported(&b) {
        return;
    }
    let failing = refusing(&env, "commit-fails", &[COMMIT]);
    let failure = failed_sync(&env, &b, &failing, TYPED);
    // the break: in `cycle::undo_failed_merge` take the `prepare_abort(…)` call out (the abort deletes both staged copies: "typed meanwhile" exists nowhere), or in
    // `copy_undo::keep_out_of_abort` take the `take_out(…)` call out
    assert!(failure.error.contains("the merge was undone"), "{}", failure.error);
    assert_copies_kept(&env, &b, &failure, TYPED);
    assert_next_sync_finishes(&env, &remote, &b, TYPED);
}

// spec: SYNC-123, SYNC-126, DATA-003
#[test]
fn sync_123_an_add_that_stops_halfway_with_some_copies_in_the_index_leaves_them_on_the_disk() {
    let (env, remote, b, _ours, _theirs) = diverge("cu-add-halfway", true);
    if !shale_fsio::exchange_supported(&b) {
        return;
    }
    // `git add --force -- <copy of the edit> <copy of our side> Note.md` adds all but the last path and then fails
    let halfway = script_git(&env, "add-halfway", "#!/bin/sh\ncase \" $* \" in\n  *\" add --force -- \"*)\n    n=$#\n    i=0\n    for a in \"$@\"; do\n      i=$((i+1))\n      [ \"$i\" -lt \"$n\" ] && set -- \"$@\" \"$a\"\n    done\n    shift \"$n\"\n    git \"$@\"\n    echo 'fatal: stopped halfway by the test' >&2\n    exit 128;;\nesac\nexec git \"$@\"\n");
    let failure = failed_sync(&env, &b, &halfway, TYPED);
    // the break: as in the first test (`prepare_abort` or `take_out` out of the undo): the abort deletes the copies that the add did stage
    assert!(failure.error.contains("the merge was undone"), "{}", failure.error);
    assert_copies_kept(&env, &b, &failure, TYPED);
    assert_next_sync_finishes(&env, &remote, &b, TYPED);
}

// spec: SYNC-123, SYNC-124, DATA-003
#[test]
fn sync_123_when_the_copies_cannot_be_taken_out_of_the_index_nothing_is_undone_and_the_next_sync_recovers() {
    let (env, remote, b, _ours, _theirs) = diverge("cu-rm-fails", true);
    if !shale_fsio::exchange_supported(&b) {
        return;
    }
    let failing = refusing(&env, "commit-and-rm-fail", &[COMMIT, " rm --cached -f "]);
    let failure = failed_sync(&env, &b, &failing, TYPED);
    // the break: in `copy_undo::take_out` ignore the error of the `rm` (`let _ = run_ok(…)`) and in `keep_out_of_abort` leave `out_of_index` out: the abort runs and deletes the staged copies
    assert!(failure.error.contains("NOT undone"), "{}", failure.error);
    assert!(merge_going(&b) && note_exists(&b), "the merge and its note stay");
    assert_eq!(copies(&b), vec![OURS.to_string(), TYPED.to_string()], "the copies are there");
    assert_eq!(failure.report.conflicts.len(), 2, "{:?}", failure.report);
    // the next sync (real git) finds the merge going, keeps what is staged as files and finishes it
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert!(!merge_going(&b) && !note_exists(&b));
    assert_eq!(read(&b, "Note.md"), THEIRS);
    let texts = copies(&b);
    assert!(texts.contains(&TYPED.to_string()) && texts.contains(&OURS.to_string()), "both texts are files: {texts:?}");
    assert_no_markers(&b);
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&b, &["rev-parse", "HEAD"]));
}

// spec: SYNC-123, SYNC-126, DATA-003
#[test]
fn sync_123_a_copy_that_another_program_edits_after_the_add_survives_the_undo_with_its_newer_text() {
    let (env, remote, b, _ours, _theirs) = diverge("cu-edited-after", true);
    if !shale_fsio::exchange_supported(&b) {
        return;
    }
    // the commit fails, and right before it fails another program appends to the copy of the edit (`git rm --cached` without `-f` refuses a file that differs from the index)
    let later = "typed meanwhile\nand on\n";
    let failing = script_git(&env, "edit-then-fail", &format!("#!/bin/sh\ncase \" $* \" in\n  *\"{COMMIT}\"*)\n    dir=''\n    prev=''\n    for a in \"$@\"; do\n      [ \"$prev\" = '-C' ] && dir=\"$a\"\n      prev=\"$a\"\n    done\n    printf 'and on\\n' >> \"$dir/Note (conflict 2026-11-14 1200).md\"\n    echo 'fatal: refused by the test' >&2\n    exit 128;;\nesac\nexec git \"$@\"\n"));
    let failure = failed_sync(&env, &b, &failing, TYPED);
    // the break: in `copy_undo::take_out` take `-f` out of the arguments of `rm` (git refuses, nothing is undone, the message says NOT undone) or replace `rm --cached` by `reset -q --`
    // (a copy that is edited after the add is then "changed" and the abort puts HEAD's text, nothing, over it)
    assert!(failure.error.contains("the merge was undone"), "{}", failure.error);
    assert_copies_kept(&env, &b, &failure, later);
    assert_next_sync_finishes(&env, &remote, &b, later);
}

// spec: SYNC-120, SYNC-123, DATA-003
#[test]
fn sync_120_the_copy_of_an_edit_survives_the_undo_of_a_merge_that_the_check_refuses() {
    let (env, remote, b, ours, _theirs) = diverge("cu-refused", true);
    if !shale_fsio::exchange_supported(&b) {
        return;
    }
    let remote_before = env.git(&remote, &["rev-parse", "main"]);
    // a git that says that the merge deleted a file of the others that this history never had (the check of SYNC-120 then refuses the merge before its commit), though the merge itself is right
    let ghost = script_git(&env, "ghost-deletion", "#!/bin/sh\ncase \" $* \" in\n  *\" --diff-filter=D \"*) printf 'Ghost.md\\0'; exit 0;;\nesac\nexec git \"$@\"\n");
    let failure = failed_sync(&env, &b, &ghost, TYPED);
    // the break: in `cycle::undo_failed_merge` take the `prepare_abort(…)` call out (the abort deletes both staged copies: "typed meanwhile" exists nowhere), or in `cycle::settle_all` take the
    // `foreign::check_merge(…)` call out (the merge is committed and nothing is refused: the error is gone)
    assert!(failure.error.contains("the merge was undone") && failure.error.contains("Ghost.md") && failure.error.contains("nothing was pushed"), "{}", failure.error);
    assert_eq!(env.git(&b, &["rev-parse", "HEAD"]), ours, "the branch is where it was: no merge commit was made");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), remote_before, "nothing was pushed");
    assert_copies_kept(&env, &b, &failure, TYPED);
    assert_next_sync_finishes(&env, &remote, &b, TYPED);
}

// spec: SYNC-126, SYNC-008
#[test]
fn sync_126_a_copy_of_our_side_that_an_earlier_try_made_is_used_again_and_reported_but_never_a_copy_of_an_edit_or_a_conflicted_path() {
    let (env, _remote, b, ours, theirs) = diverge("cu-reuse", true);
    let seen = merge_stopped(&env, &b, &ours, &theirs);
    let old = "Note (conflict 2026-11-01 0800).md";
    write(&b, old, OURS);
    let ident = identity(&env.git, &b).unwrap();
    let mut report = Report::default();
    // the break: in `conflict_file::keep_ours` take the `same_copy` call out (a second copy of our side is made: `copies` has two entries)
    resolve(crate::git::TreeGuard::shared_test(), &env.git, &b, &env.opts("test"), &ident, &mut report, &seen).unwrap();
    assert_eq!(report.conflicts, vec![(PathBuf::from("Note.md"), PathBuf::from(old))], "the old copy is named like a new one");
    assert_eq!(copies(&b), vec![OURS.to_string()], "no second copy");
    assert_eq!(read(&b, "Note.md"), THEIRS);
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "", "it is in the merge commit");
}

/// The files that git does not track, as text: is there one that holds exactly `text`?
fn assert_text_untracked(env: &Env, b: &Path, text: &str) {
    let others = env.git(b, &["ls-files", "--others", "--exclude-standard", "-z"]);
    let found = others.split('\0').filter(|n| !n.is_empty()).any(|n| fs::read_to_string(b.join(n)).is_ok_and(|t| t == text));
    assert!(found, "{text:?} is in an untracked file; the untracked files are {others:?}");
}

fn recover(env: &Env, b: &Path) {
    super::interrupted::recover(&env.git, b, &env.opts("test"), &TreeLock::default()).unwrap();
}

// spec: SYNC-124, DATA-003
#[test]
fn sync_124_a_staged_conflict_copy_with_an_edit_is_a_file_on_the_disk_after_a_left_merge_is_undone() {
    let (env, _remote, b) = cut_off("cu-staged-copy");
    let name = "Note (conflict 2026-11-10 0900).md";
    let text = "an edit that only the staged copy holds\n";
    write(&b, name, text);
    env.git(&b, &["add", name]);
    // the break: in `interrupted::recover` call `reset --hard` before `incoming::save_edits` (the staged copy is deleted by the reset, its text is gone)
    recover(&env, &b);
    assert_text_untracked(&env, &b, text);
    assert!(!merge_going(&b) && !note_exists(&b));
}

// spec: SYNC-124, DATA-003
#[test]
fn sync_124_a_conflicted_file_that_holds_the_text_of_a_staged_copy_does_not_count_that_copy_as_its_place() {
    for in_theirs in [false, true] {
        let (env, _remote, b, ours, mut theirs) = diverge(&format!("cu-same-text-{in_theirs}"), true);
        let name = "Note (conflict 2026-11-10 0900).md";
        let text = "one text, in the conflicted file and in a staged copy\n";
        if in_theirs {
            // the other device has this copy: the merge stages it as a new file and its text counts as known (it is the remote's)
            let a = env.root.join("a");
            write(&a, name, text);
            env.sync(&a);
            env.git(&b, &["fetch", "-q", "origin"]);
            theirs = env.git(&b, &["rev-parse", "refs/remotes/origin/main"]);
        }
        merge_stopped(&env, &b, &ours, &theirs);
        if !in_theirs {
            write(&b, name, text);
            env.git(&b, &["add", name]);
        }
        // the person typed the same text into the conflicted file
        write(&b, "Note.md", text);
        // the break: in `incoming::save_edits` call `place_copy` in the place of `place_copy_except(…, &is_candidate)` (the staged copy is "already there", the reset deletes it, and with
        // `in_theirs` the text exists on the disk nowhere)
        recover(&env, &b);
        assert_text_untracked(&env, &b, text);
        assert_eq!(read(&b, "Note.md"), OURS, "in_theirs {in_theirs}");
    }
}
