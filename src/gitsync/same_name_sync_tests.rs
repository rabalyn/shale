//! Two names that the disk of this device takes as one, in whole syncs (#1415, SYNC-142, SYNC-143), against real `git` and a local bare remote.
//!
//! A disk of Linux holds `Note.md` and `note.md` as two files, so a test makes it answer as a Mac would (`tests_disk::arm`: every two names of one key are one name) and
//! removes the one file that such a disk could not hold from the disk itself. A disk that really ignores case is a machine for the owner's list (nothing here runs on it).
//! Every test names in `// the break:` the line that makes it fail.

use super::no_loss_fault_tests::refusing_git;
use super::purge_sync_tests::{red, secret_note, NOTE, PIC};
use super::{interrupted, sync, sync_report};
use crate::git::history::{self, Outcome as Snap, Reason, Repo, Request};
use crate::git::purge::{self, Consent, Outcome};
use crate::git::same_name::tests_moment::{self, Moment};
use crate::git::same_name::{self, tests_disk};
use crate::git::tests::{read, write, Env, STAMP};
use crate::git::TreeLock;
use shale_fsio::fault::{self, Fault, Step};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A disk that takes every two names of one key as one name, as a Mac or a Windows disk does.
fn mac_disk() -> tests_disk::Armed {
    tests_disk::arm(|_, _, _| true)
}

fn head(env: &Env, dir: &Path) -> String {
    env.git(dir, &["rev-parse", "HEAD"])
}

fn names_at(env: &Env, dir: &Path, rev: &str) -> Vec<String> {
    env.git(dir, &["ls-tree", "-r", "--name-only", rev]).lines().map(str::to_string).collect()
}

/// Two devices of a disk that tells names apart, both with `Note.md` ("one"), `note.md` ("two") and `Other.md`, synced.
fn with_pair(tag: &str) -> (Env, PathBuf, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    write(&a, "note.md", "two\n");
    write(&a, "Other.md", "other\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    assert_eq!(read(&b, "note.md"), "two\n");
    (env, remote, a, b)
}

/// [`with_pair`], then a renames `note.md` to `Renamed.md` and syncs, and b's disk is the disk of a Mac: one file `Note.md` that holds `text`. b has not synced since.
fn renamed_away(tag: &str, text: &str) -> (Env, PathBuf, PathBuf, PathBuf) {
    let (env, remote, a, b) = with_pair(tag);
    fs::rename(a.join("note.md"), a.join("Renamed.md")).unwrap();
    env.sync(&a);
    fs::remove_file(b.join("note.md")).unwrap();
    write(&b, "Note.md", text);
    (env, remote, a, b)
}

/// The error of a stopped sync names both notes; nothing of this device or of the remote was changed, and the local changes are in the last commit.
fn assert_stopped(e: &str, first: &str, second: &str) {
    assert!(e.contains(first) && e.contains(second) && e.contains("as one name") && e.contains("Nothing here was changed") && e.contains("Your local changes are in the last commit"), "{e}");
    assert!(!e.contains("in no commit"), "{e}");
}

/// The error for a pair that `HEAD` holds already: the other changes are in the last commit, the one file is in no commit and stays as it is.
fn assert_stopped_old_pair(e: &str, first: &str, second: &str) {
    assert!(e.contains(first) && e.contains(second) && e.contains("as one name") && e.contains("Nothing here was changed"), "{e}");
    assert!(e.contains("Your other local changes are in the last commit") && e.contains("in no commit") && e.contains("the file was left as it is"), "{e}");
}

// spec: SYNC-143
#[test]
fn sync_143_a_second_name_that_arrives_by_a_fast_forward_stops_the_sync_and_changes_nothing() {
    let env = Env::new("sn-ff");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, "Note.md", "one\n");
    env.sync(&a);
    env.sync(&b);
    write(&a, "note.md", "second\n");
    env.sync(&a);
    let (head_b, tip) = (head(&env, &b), env.git(&remote, &["rev-parse", "main"]));
    let _disk = mac_disk();
    // the break: in `cycle::cycle` take the `same_name::refuse_result` call out: the fast-forward writes `note.md` over the one file of this disk
    let e = env.try_sync(&b).unwrap_err();
    assert_stopped(&e, "Note.md", "note.md");
    assert_eq!(head(&env, &b), head_b, "no commit moved");
    assert!(!b.join("note.md").exists());
    assert_eq!(read(&b, "Note.md"), "one\n");
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "", "nothing in the index or the tree");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip, "nothing was pushed");
}

// spec: SYNC-143
#[test]
fn sync_143_a_second_name_that_arrives_by_a_merge_stops_the_sync_after_the_local_commit_and_before_the_merge() {
    let env = Env::new("sn-merge");
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    write(&a, "Note.md", "one\n");
    env.sync(&a);
    env.sync(&b);
    write(&a, "note.md", "second\n");
    env.sync(&a);
    write(&b, "Mine.md", "mine\n");
    let tip = env.git(&remote, &["rev-parse", "main"]);
    let _disk = mac_disk();
    // the break: none of its own. It is the call of `same_name::refuse_result` in `cycle::cycle` again (the fast-forward test takes it out too); this test adds that the local
    // commit of `Mine.md` is made first and no merge is started, which no other line of the call changes
    let e = env.try_sync(&b).unwrap_err();
    assert_stopped(&e, "Note.md", "note.md");
    assert!(names_at(&env, &b, "HEAD").contains(&"Mine.md".to_string()), "the local changes are in the last commit");
    assert!(!b.join("note.md").exists() && !b.join(".git").join("MERGE_HEAD").exists(), "no merge was started");
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip, "nothing was pushed");
}

// spec: SYNC-143
#[test]
fn sync_143_a_pair_that_arrives_in_an_empty_vault_stops_the_sync_before_a_file_is_written() {
    let env = Env::new("sn-empty");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    write(&a, "note.md", "two\n");
    env.sync(&a);
    let c = env.vault("c", &remote);
    let _disk = mac_disk();
    let e = env.try_sync(&c).unwrap_err();
    assert_stopped(&e, "Note.md", "note.md");
    assert!(!c.join("Note.md").exists() && !c.join("note.md").exists());
    assert!(!env.git.run(&c, &[std::ffi::OsStr::new("rev-parse"), std::ffi::OsStr::new("--verify"), std::ffi::OsStr::new("--quiet"), std::ffi::OsStr::new("HEAD")]).unwrap().ok, "no commit");
}

/// a and b hold the secret note; a purges it from the remote's history; then a adds the pair `Pair.md` and `pair.md` (`b_has_pair` false), or (true) the pair `Note.md` and
/// `note.md` was in the history long before the secret, b holds it, and a renames `note.md` away after the purge, so that the remote's result has no pair any more. The commits
/// before the secret stay the same in the rewritten history, so b and the remote have a merge base that holds the pair. Returns the environment, the remote and b before its sync.
fn purged_remote(tag: &str, b_has_pair: bool) -> (Env, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let remote = env.bare();
    let (a, b) = (env.vault("a", &remote), env.vault("b", &remote));
    if b_has_pair {
        write(&a, "Note.md", "one\n");
        write(&a, "note.md", "two\n");
        env.sync(&a);
        env.sync(&b);
    }
    write(&a, NOTE, &secret_note());
    write(&a, PIC, "picture of a password");
    env.sync(&a);
    env.sync(&b);
    purge::scrub_tree(crate::git::TreeGuard::shared_test(), &a, &[red()]).unwrap();
    env.sync(&a);
    let repo = history::locate(&env.git, &a, &env.folder("data/history")).unwrap();
    let Outcome::NeedsConsent(ask) = purge::run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::No).unwrap() else { panic!("asks") };
    purge::run(&repo, &env.opts("laptop"), &TreeLock::default(), &[red()], &Consent::Given { tip: ask.tip.clone().unwrap() }).unwrap();
    if b_has_pair {
        fs::rename(a.join("note.md"), a.join("Renamed.md")).unwrap();
    } else {
        write(&a, "Pair.md", "1\n");
        write(&a, "pair.md", "2\n");
    }
    env.sync(&a);
    (env, remote, b)
}

// spec: SYNC-143
#[test]
fn sync_143_a_pair_that_comes_with_a_rewritten_history_stops_the_sync_before_a_file_is_scrubbed_or_a_ref_moved() {
    let (env, remote, b) = purged_remote("sn-rewrite", false);
    let head_b = head(&env, &b);
    let tip = env.git(&remote, &["rev-parse", "main"]);
    let _disk = mac_disk();
    // the break: in `purge::adopt` take the `same_name::refuse_adopt` call out: the text is scrubbed from the files first and the history is rewritten
    let e = env.try_sync(&b).unwrap_err();
    assert_stopped(&e, "Pair.md", "pair.md");
    assert!(read(&b, NOTE).contains("hunter2"), "no file was scrubbed");
    assert_eq!(head(&env, &b), head_b);
    assert!(env.git.run(&b, &[std::ffi::OsStr::new("config"), std::ffi::OsStr::new("--get-all"), std::ffi::OsStr::new("shale.rewriteApplied")]).unwrap().text().is_empty(), "the rewrite was not taken in");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip);
}

// spec: SYNC-143
#[test]
fn sync_143_a_pair_in_head_stops_a_rewrite_even_when_the_rewritten_history_has_none() {
    let (env, remote, b) = purged_remote("sn-rewrite-head", true);
    let head_b = head(&env, &b);
    let tip = env.git(&remote, &["rev-parse", "main"]);
    fs::remove_file(b.join("note.md")).unwrap();
    let _disk = mac_disk();
    // The remote's history has no pair any more (a renamed `note.md`), and the commits before the secret are the merge base, which holds the pair: base `{Note.md, note.md}`, b's
    // `HEAD` the same, theirs `{Note.md, Renamed.md}`, so `names_of_result` gives no pair and `refuse_result` alone lets the rewrite through. That is read from the code, not run;
    // it holds only while the rewrite keeps the commits before the secret (a base is found). If it did not, the union would have the pair and this test would not isolate the check.
    // the break: in `same_name::refuse_adopt` take the `if let Some(pair) = head_pairs(git, vault)?.first() { … }` block out: the text is scrubbed and the history rewritten
    let e = env.try_sync(&b).unwrap_err();
    assert_stopped_old_pair(&e, "Note.md", "note.md");
    assert!(read(&b, NOTE).contains("hunter2"), "no file was scrubbed");
    assert_eq!(head(&env, &b), head_b, "nothing was committed, nothing moved");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip);
}

// spec: SYNC-143
#[test]
fn sync_143_a_pair_in_head_with_one_file_on_disk_commits_every_other_note_and_neither_name_and_pushes_nothing() {
    let (env, remote, _a, b) = with_pair("sn-head-pair");
    let _disk = mac_disk();
    fs::remove_file(b.join("note.md")).unwrap();
    write(&b, "Note.md", "edited by the person\n");
    write(&b, "New.md", "new\n");
    let (head_b, tip) = (head(&env, &b), env.git(&remote, &["rev-parse", "main"]));
    // the break: in `cycle::cycle` take the line `add.extend(pair_names.iter().map(|p| literal_exclude(p)));` out: `Note.md` is committed as changed and `note.md` as deleted
    let e = env.try_sync(&b).unwrap_err();
    assert_stopped_old_pair(&e, "Note.md", "note.md");
    assert_ne!(head(&env, &b), head_b, "the other notes were committed");
    assert_eq!(env.git(&b, &["diff", "--name-status", "--no-renames", &head_b, "HEAD"]), "A\tNew.md", "neither name is in the commit");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), tip, "nothing was pushed");
    assert_eq!(read(&b, "Note.md"), "edited by the person\n", "the person's file is as it was");
}

// spec: SYNC-143
#[test]
fn sync_143_changes_of_the_pair_that_were_staged_by_hand_are_not_committed_either() {
    let (env, _remote, _a, b) = with_pair("sn-staged");
    let _disk = mac_disk();
    fs::remove_file(b.join("note.md")).unwrap();
    write(&b, "Note.md", "edited by the person\n");
    env.git(&b, &["add", "-A"]);
    assert_eq!(env.git(&b, &["diff", "--cached", "--name-status"]), "M\tNote.md\nD\tnote.md");
    write(&b, "New.md", "new\n");
    let head_b = head(&env, &b);
    // the break: in `cycle::cycle` take the `same_name::unstage` call out: the commit takes the whole index
    env.try_sync(&b).unwrap_err();
    assert_eq!(env.git(&b, &["diff", "--name-status", "--no-renames", &head_b, "HEAD"]), "A\tNew.md");
}

// spec: SYNC-143
#[test]
fn sync_143_without_a_remote_the_other_notes_are_committed_and_the_pair_is_said_as_an_error() {
    let env = Env::new("sn-no-remote");
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "one\n");
    write(&v, "note.md", "two\n");
    env.sync(&v);
    let _disk = mac_disk();
    fs::remove_file(v.join("note.md")).unwrap();
    write(&v, "New.md", "new\n");
    let head_v = head(&env, &v);
    // the break: in `cycle::cycle` replace `return same_name::refuse_result(git, vault, rev(git, vault, "HEAD")?.as_deref(), None);` of the no-remote branch by `return Ok(());`
    let e = env.try_sync(&v).unwrap_err();
    assert_stopped_old_pair(&e, "Note.md", "note.md");
    assert_eq!(env.git(&v, &["diff", "--name-status", "--no-renames", &head_v, "HEAD"]), "A\tNew.md");
}

// spec: SYNC-143
#[test]
fn sync_143_the_other_device_renames_one_name_away_the_edited_one_file_is_kept_as_a_copy_and_nothing_is_deleted() {
    let (env, remote, a, b) = renamed_away("sn-renamed", "edited by the person\n");
    let _disk = mac_disk();
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    // the text the person typed is in a copy, the file has what `HEAD` had, and the other note came in
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert_eq!(r.conflicts[0].0, PathBuf::from("Note.md"));
    assert_eq!(fs::read_to_string(b.join(&r.conflicts[0].1)).unwrap(), "edited by the person\n");
    // the break: in `cycle::merge_in` take the call `same_name::write_missing(git, vault, &pair_names)` after the merge out: `Note.md` is gone from the disk, and the next sync commits its deletion
    assert_eq!(read(&b, "Note.md"), "one\n");
    assert_eq!(read(&b, "Renamed.md"), "two\n");
    assert_eq!(env.git(&b, &["diff", "--name-status", "--no-renames", "HEAD^1", "HEAD"]), "A\tRenamed.md\nD\tnote.md", "the merge brings a's rename and nothing else");
    assert_eq!(env.git(&b, &["diff", "--name-status", "HEAD^2", "HEAD"]), "", "the merge is the remote's tree");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), head(&env, &b));
    // the next sync commits the copy, and no commit anywhere deletes `Note.md`
    env.sync(&b);
    env.sync(&a);
    assert_eq!(names_at(&env, &remote, "main"), vec!["Note (conflict 2026-11-14 1200).md", "Note.md", "Other.md", "Renamed.md"]);
    assert_eq!(env.git(&remote, &["log", "--no-renames", "--diff-filter=D", "--name-only", "--format=", "main"]), "note.md", "the only deletion is a's own rename of `note.md`");
    assert_eq!(read(&a, "Note.md"), "one\n");
    assert_eq!(read(&a, "Renamed.md"), "two\n");
    assert_eq!(read(&a, "Note (conflict 2026-11-14 1200).md"), "edited by the person\n", "the other device has every text");
}

// spec: SYNC-143
#[test]
fn sync_143_an_unedited_one_file_is_no_copy_whichever_name_of_the_pair_its_text_belongs_to() {
    for (tag, text) in [("sn-unedited-first", "one\n"), ("sn-unedited-second", "two\n")] {
        let (env, _remote, _a, b) = renamed_away(tag, text);
        let _disk = mac_disk();
        // the break: in `incoming::keep_unless_known` take the `known.contains(&mine)` test out: every file is kept as a copy
        let r = env.sync(&b);
        assert!(r.pushed && r.conflicts.is_empty(), "{tag}: {r:?}");
        assert_eq!(read(&b, "Note.md"), "one\n", "{tag}: the file has what HEAD had under its name");
    }
}

// spec: SYNC-143, SYNC-128
#[test]
fn sync_143_a_copy_that_cannot_be_written_stops_everything_before_the_file_is_removed_and_the_next_run_finishes() {
    let mut found = false;
    for skip in 0..12 {
        let (env, remote, _a, b) = renamed_away(&format!("sn-copy-fault-{skip}"), "edited\n");
        let _disk = mac_disk();
        let head_b = head(&env, &b);
        let armed = fault::arm(Step::OpenTemp, skip, Fault::Error);
        let res = env.try_sync(&b);
        drop(armed);
        let Err(e) = res else { continue };
        if !e.contains("could not keep") {
            continue;
        }
        found = true;
        // the break: in `same_name::release` remove each file in the loop that reads it (before the copies of the others are made)
        assert_eq!(read(&b, "Note.md"), "edited\n", "the person's file is as it was: {e}");
        assert!(!b.join(".git").join("MERGE_HEAD").exists() && !b.join(".git").join("shale-merge.json").exists(), "no merge, no note");
        assert_eq!(head(&env, &b), head_b);
        let r = env.sync(&b);
        assert!(r.pushed, "{r:?}");
        assert_eq!(read(&b, "Note.md"), "one\n");
        assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "edited\n");
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), head(&env, &b));
        break;
    }
    assert!(found, "the write of the copy was met");
}

// spec: SYNC-143, SYNC-128
#[test]
fn sync_143_a_merge_that_git_refuses_writes_the_one_file_again_and_the_next_run_finishes() {
    let (env, remote, _a, b) = renamed_away("sn-refused", "edited\n");
    let _disk = mac_disk();
    let head_b = head(&env, &b);
    let git = refusing_git(&env, &env.folder("scripts"), " merge ");
    // the break: in `cycle::merge_in` take the `same_name::write_missing(git, vault, &released)` call of the refused merge out: the file stays removed
    let e = sync(&git, &b, &env.opts("test"), &TreeLock::default()).unwrap_err();
    assert!(e.contains("refused by the test"), "{e}");
    assert_eq!(read(&b, "Note.md"), "one\n", "the file is there again");
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "edited\n", "the person's text is in its copy");
    assert!(!b.join(".git").join("shale-merge.json").exists() && !b.join(".git").join("MERGE_HEAD").exists());
    assert_eq!(head(&env, &b), head_b);
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), head(&env, &b));
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "edited\n", "never removed");
    assert_eq!(names_at(&env, &remote, "main").iter().filter(|n| n.as_str() == "Note.md").count(), 1);
}

/// What `merge_in` does up to the commit, by hand: the note, the copy, the removal and git's merge; the program ends there.
fn cut_off_before_the_commit(env: &Env, b: &Path, merge: bool) {
    env.git(b, &["fetch", "-q", "origin"]);
    let (ours, theirs) = (head(env, b), env.git(b, &["rev-parse", "refs/remotes/origin/main"]));
    let pairs = same_name::head_pairs(&env.git, b).unwrap();
    let released = same_name::present_files(b, &same_name::members(&pairs)).unwrap();
    assert_eq!(released, vec![PathBuf::from("Note.md")]);
    interrupted::begin(&env.git, b, &ours, &theirs, &[], &released).unwrap();
    same_name::release(&env.git, b, STAMP, &pairs, &released, &mut vec![]).unwrap();
    assert!(!b.join("Note.md").exists(), "the file was removed");
    if merge {
        let m = env.git.run(b, &["-c", "user.name=t", "-c", "user.email=t@example.org", "merge", "--no-ff", "--no-commit", "--no-edit", "--quiet", "-X", "no-renames", theirs.as_str()].map(std::ffi::OsStr::new)).unwrap();
        assert!(m.ok && b.join(".git").join("MERGE_HEAD").exists(), "{}", m.stderr);
    }
}

// spec: SYNC-143, SYNC-124
#[test]
fn sync_143_a_merge_cut_off_before_its_commit_loses_nothing_and_the_next_sync_finishes_it() {
    let (env, remote, _a, b) = renamed_away("sn-cut-merge", "edited\n");
    let _disk = mac_disk();
    cut_off_before_the_commit(&env, &b, true);
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    // the break: in `cycle::merge_in` take the call `same_name::write_missing(git, vault, &pair_names)` after the merge out: the sync's own merge (made again after the undo, which
    // writes both files on a disk of Linux, and `release` removes them) leaves `Note.md` missing
    assert_eq!(read(&b, "Note.md"), "one\n");
    assert_eq!(read(&b, "Renamed.md"), "two\n");
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "edited\n", "the text of the one file was copied before it was removed");
    assert!(!b.join(".git").join("shale-merge.json").exists());
    assert_eq!(env.git(&remote, &["log", "--no-renames", "--diff-filter=D", "--name-only", "--format=", "main"]), "note.md");
    env.sync(&b);
    assert!(names_at(&env, &remote, "main").contains(&"Note.md".to_string()), "no commit deleted it");
}

// spec: SYNC-143, SYNC-124
#[test]
fn sync_143_a_sync_cut_off_after_the_file_was_removed_and_before_the_merge_writes_the_file_again() {
    let (env, _remote, _a, b) = renamed_away("sn-cut-removed", "edited\n");
    let _disk = mac_disk();
    cut_off_before_the_commit(&env, &b, false);
    assert!(b.join(".git").join("shale-merge.json").exists());
    // the break: in `interrupted::recover` take the `same_name::write_missing` call of the branch "no merge going" out: the file stays removed
    super::interrupted::recover(&env.git, &b, &env.opts("test"), &TreeLock::default()).unwrap();
    assert_eq!(read(&b, "Note.md"), "one\n");
    assert!(!b.join(".git").join("shale-merge.json").exists());
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "edited\n");
}

// spec: SYNC-143
#[test]
fn sync_143_a_snapshot_and_a_move_commit_everything_but_the_names_of_the_pair() {
    let (env, _remote, _a, b) = with_pair("sn-snapshot");
    let _disk = mac_disk();
    fs::remove_file(b.join("note.md")).unwrap();
    write(&b, "Note.md", "edited by the person\n");
    write(&b, "New.md", "new\n");
    write(&b, "Moved.md", "moved\n");
    let head_b = head(&env, &b);
    let repo = Repo { git: env.git.clone(), vault: b.clone(), git_dir: None };
    let snap = |paths: &[&str]| history::snapshot(&repo, &env.opts("test"), &Request::new(Reason::Save, paths.iter().map(PathBuf::from).collect()), &TreeLock::default(), Duration::from_secs(10)).unwrap();
    // the break: in `history::commit` take the `staged.retain(…)` of the pair names out
    assert_eq!(snap(&["Note.md", "note.md"]), Snap::Unchanged, "nothing but the pair: no commit");
    assert_eq!(head(&env, &b), head_b);
    let Snap::Committed(id) = snap(&["Note.md", "note.md", "New.md"]) else { panic!("New.md is committed") };
    assert_eq!(env.git(&b, &["show", "--name-status", "--no-renames", "--format=", &id]), "A\tNew.md");
    // the move of a folder: the same
    // the break: in `git::commit_move` take the `.filter(|p| !pair_names.contains(p))` out
    let moved = crate::git::commit_move(&crate::git::TreeLock::default().hold(), &env.git, &b, &env.opts("test"), &[PathBuf::from("Note.md"), PathBuf::from("note.md"), PathBuf::from("Moved.md")]).unwrap().unwrap();
    assert_eq!(env.git(&b, &["show", "--name-status", "--no-renames", "--format=", &moved]), "A\tMoved.md");
}

// spec: SYNC-142
#[test]
fn sync_142_a_repository_that_says_the_disk_ignores_case_still_commits_a_second_note_and_a_rename_only_in_case() {
    let env = Env::new("sn-142");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    write(&a, "Other.md", "a note with some lines\nof text\nso that git sees a rename\nand not a new file\n");
    env.sync(&a);
    // a repository that was copied from a Mac says what that disk did
    env.git(&a, &["config", "core.ignorecase", "true"]);
    write(&a, "note.md", "second\n");
    // the break: in `Git::prepare` (src/git.rs) take the line `c.args(same_name::core_ignorecase(dir));` out: with `true` on this disk the second note is never committed ("nothing to commit")
    let r = env.sync(&a);
    assert!(r.pushed, "{r:?}");
    assert!(names_at(&env, &remote, "main").contains(&"note.md".to_string()), "{:?}", names_at(&env, &remote, "main"));
    // a rename only in case is a rename, not a bare deletion
    fs::rename(a.join("Other.md"), a.join("other.md")).unwrap();
    env.sync(&a);
    assert!(env.git(&a, &["show", "--name-status", "-M", "--format=", "HEAD"]).starts_with('R'), "{}", env.git(&a, &["show", "--name-status", "-M", "--format=", "HEAD"]));
    let at = names_at(&env, &remote, "main");
    assert!(at.contains(&"other.md".to_string()) && !at.contains(&"Other.md".to_string()), "{at:?}");
}

/// The texts of the files next to `Note.md` that are conflict copies of it, sorted.
fn copy_texts(dir: &Path) -> Vec<String> {
    let mut texts: Vec<String> = fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("Note (conflict")).map(|e| fs::read_to_string(e.path()).unwrap()).collect();
    texts.sort();
    texts
}

/// A save of another program, as a closure of a moment: `text` goes into `Note.md` of `dir`.
fn saves(dir: &Path, text: &'static str) -> impl FnOnce() -> Result<(), String> + 'static {
    let dir = dir.to_path_buf();
    move || {
        write(&dir, "Note.md", text);
        Ok(())
    }
}

// spec: SYNC-143, SYNC-126
#[test]
fn sync_143_a_save_just_before_the_file_is_moved_stops_the_sync_keeps_the_saved_text_and_the_next_sync_copies_it() {
    let (env, remote, _a, b) = renamed_away("sn-save-before-move", "edited\n");
    let _disk = mac_disk();
    let (head_b, tip) = (head(&env, &b), env.git(&remote, &["rev-parse", "main"]));
    let armed = tests_moment::arm(Moment::BeforeMove, saves(&b, "saved just now\n"));
    let e = env.try_sync(&b).unwrap_err();
    drop(armed);
    assert!(e.contains("changed while"), "{e}");
    assert_eq!(read(&b, "Note.md"), "saved just now\n", "the saved text is under its own name");
    assert!(!b.join(".git").join("MERGE_HEAD").exists() && !b.join(".git").join("shale-merge.json").exists(), "nothing merged, no note");
    assert_eq!((head(&env, &b), env.git(&remote, &["rev-parse", "main"])), (head_b, tip), "nothing committed on top, nothing pushed");
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(read(&b, "Note.md"), "one\n");
    // the break: in `same_name::remove_after_move` delete the moved file without reading it and comparing (`remove_file` at once): the saved text is lost
    assert_eq!(copy_texts(&b), vec!["edited\n".to_string(), "saved just now\n".to_string()]);
}

// spec: SYNC-143, SYNC-126
#[test]
fn sync_143_a_third_text_under_the_name_after_the_move_keeps_both_texts_and_the_report_names_the_moved_one() {
    let (env, _remote, _a, b) = renamed_away("sn-third-text", "edited\n");
    let _disk = mac_disk();
    let first = tests_moment::arm(Moment::BeforeMove, saves(&b, "saved just now\n"));
    let second = tests_moment::arm(Moment::BeforePutBack, saves(&b, "third text\n"));
    let failure = sync_report(&env.git, &b, &env.opts("test"), &TreeLock::default()).unwrap_err();
    drop((first, second));
    assert!(failure.error.contains("something else is under its name"), "{}", failure.error);
    // the break: in `same_name::remove_after_move` put the file back with `std::fs::rename` (replacing) instead of `rename_noreplace`: the third text is lost
    assert_eq!(read(&b, "Note.md"), "third text\n", "the new file is under its name");
    let named: Vec<&(PathBuf, PathBuf)> = failure.report.conflicts.iter().filter(|(file, _)| file == Path::new("Note.md")).collect();
    assert!(named.iter().any(|(_, copy)| fs::read_to_string(b.join(copy)).unwrap() == "saved just now\n"), "the moved text is a copy that the report names: {:?}", failure.report.conflicts);
    assert!(!b.join(".git").join("MERGE_HEAD").exists() && !b.join(".git").join("shale-merge.json").exists());
    env.sync(&b);
    assert_eq!(copy_texts(&b), vec!["edited\n".to_string(), "saved just now\n".to_string(), "third text\n".to_string()]);
}

// spec: SYNC-143, SYNC-124
#[test]
fn sync_143_a_cut_off_between_the_move_and_the_delete_leaves_the_text_in_a_visible_file_that_the_next_sync_commits() {
    let (env, remote, _a, b) = renamed_away("sn-cut-moved", "edited\n");
    let _disk = mac_disk();
    env.git(&b, &["fetch", "-q", "origin"]);
    let (ours, theirs) = (head(&env, &b), env.git(&b, &["rev-parse", "refs/remotes/origin/main"]));
    let pairs = same_name::head_pairs(&env.git, &b).unwrap();
    let released = same_name::present_files(&b, &same_name::members(&pairs)).unwrap();
    interrupted::begin(&env.git, &b, &ours, &theirs, &[], &released).unwrap();
    // a save after the bytes were read, and the program ends right after the move
    let saved = tests_moment::arm(Moment::BeforeMove, saves(&b, "saved just now\n"));
    let _end = tests_moment::arm(Moment::AfterMove, || Err("the program ends here".to_string()));
    let e = same_name::release(&env.git, &b, STAMP, &pairs, &released, &mut vec![]).unwrap_err();
    drop(saved);
    assert_eq!(e, "the program ends here");
    assert!(!b.join("Note.md").exists(), "moved, not deleted");
    assert!(copy_texts(&b).contains(&"saved just now\n".to_string()), "the text is in a visible file next to it");
    let r = env.sync(&b);
    assert!(r.pushed, "{r:?}");
    assert_eq!(read(&b, "Note.md"), "one\n");
    // the break: in `same_name::move_aside` move to a hidden `.shale-tmp-` name instead of a conflict name: the file is left out of every commit and cleaned, the text is in no committed file
    let committed: Vec<String> = names_at(&env, &remote, "main").into_iter().filter(|n| n.starts_with("Note (conflict")).collect();
    assert!(committed.iter().any(|n| env.git(&remote, &["show", &format!("main:{n}")]) == "saved just now"), "{committed:?}");
    assert_eq!(env.git(&remote, &["log", "--no-renames", "--diff-filter=D", "--name-only", "--format=", "main"]), "note.md", "no commit deletes Note.md");
}

/// A repository with `Note.md` committed and then removed from the disk.
fn removed_note(env: &Env) -> PathBuf {
    let v = env.folder("vault");
    env.git(&v, &["init", "--quiet"]);
    write(&v, "Note.md", "from the commit\n");
    env.git(&v, &["add", "-A"]);
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@x", "commit", "-q", "-m", "c"]);
    fs::remove_file(v.join("Note.md")).unwrap();
    v
}

// spec: SYNC-143
#[test]
fn sync_143_a_file_made_between_the_look_and_the_checkout_keeps_its_text_and_the_call_is_ok() {
    let env = Env::new("sn-checkout-race");
    let v = removed_note(&env);
    let _armed = tests_moment::arm(Moment::BeforeCheckout, saves(&v, "typed just now\n"));
    // the break: put `-f` back into the arguments of `checkout-index` in `same_name::write_missing`: the text of the commit replaces the typed one
    same_name::write_missing(&env.git, &v, &[PathBuf::from("Note.md")]).unwrap();
    assert_eq!(read(&v, "Note.md"), "typed just now\n");
    // a name that is missing is written from the index
    fs::remove_file(v.join("Note.md")).unwrap();
    same_name::write_missing(&env.git, &v, &[PathBuf::from("Note.md")]).unwrap();
    assert_eq!(read(&v, "Note.md"), "from the commit\n");
}

// spec: SYNC-143
#[test]
fn sync_143_a_name_that_is_still_missing_after_git_failed_is_git_s_error() {
    let env = Env::new("sn-checkout-fails");
    let v = removed_note(&env);
    let git = refusing_git(&env, &env.folder("scripts"), " checkout-index ");
    // the break: in `same_name::write_missing` take the look at the disk out of the failure (treat every failure as "it is there already")
    let e = same_name::write_missing(&git, &v, &[PathBuf::from("Note.md")]).unwrap_err();
    assert!(e.contains("refused by the test"), "{e}");
    assert!(!v.join("Note.md").exists());
}
