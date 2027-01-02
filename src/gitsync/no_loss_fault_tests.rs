//! The write paths of the no-loss rules under failing writes and a git that refuses a command (SYNC-128, #1381, ADR-0003): everything rests on
//! "the copy is on disk before anything is undone". With the fault hook of `shale-fsio` (`fault::arm`, per thread) a write fails at the place
//! that matters; with a pretend git a command that a real git rarely refuses does. Each test checks that nothing was reset, merged or
//! rewritten, that the person's bytes are in their file, that the error is shown, and that the next run without the fault finishes with nothing lost.

use super::interrupted_tests::{cut_off, cut_off_clean, diverge};
use crate::git::history::Repo;
use crate::git::tests::{assert_no_markers, read, write, Env, STAMP};
use crate::git::{purge, Git, TreeLock};
use shale_fsio::fault::{self, Fault, Step};
use std::fs;
use std::path::{Path, PathBuf};

/// A git that refuses every command whose words contain `words` (` rebase --abort `, ` merge-tree `) and starts the real one for the others.
pub(super) fn refusing_git(env: &Env, dir: &Path, words: &str) -> Git {
    let script = dir.join(format!("refusing-git-{}", words.trim().replace([' ', '-'], "_")));
    crate::test_exec::write_script(&script, &format!("#!/bin/sh\ncase \" $* \" in\n  *\"{words}\"*) echo 'fatal: refused by the test' >&2; exit 128;;\nesac\nexec git \"$@\"\n"));
    Git { program: script, env: env.git.env.clone() }
}

fn merge_going(b: &Path) -> bool {
    b.join(".git").join("MERGE_HEAD").exists()
}

fn note_exists(b: &Path) -> bool {
    b.join(".git").join("shale-merge.json").exists()
}

fn head(env: &Env, b: &Path) -> String {
    env.git(b, &["rev-parse", "HEAD"])
}

// spec: SYNC-128, SYNC-124
#[test]
fn a_note_of_the_merge_that_cannot_be_written_stops_the_sync_before_a_merge_starts() {
    // the hook counts writes, not names: the write of the note of the merge is found by the name in the error, whatever the writes before it are
    // (the notes of the tip taken in come first, and are there or not, according to the sync before)
    let mut found = false;
    for skip in 0..8 {
        let (env, remote, b, ours, _theirs) = diverge(&format!("fault-begin-{skip}"), true);
        let armed = fault::arm(Step::OpenTemp, skip, Fault::Error);
        let res = env.try_sync(&b);
        assert!(fault::seen().contains(&Step::OpenTemp), "the write was tried");
        drop(armed);
        let Err(e) = res else { continue };
        if !e.contains("shale-merge.json") {
            continue;
        }
        found = true;
        assert!(!merge_going(&b) && !note_exists(&b), "no merge was started: {e}");
        assert_eq!(head(&env, &b), ours, "the branch is where it was");
        assert_eq!(read(&b, "Note.md"), "one\ntwo by b\nthree\n", "the person's file is as it was");
        // the next run, without the fault, finishes and loses nothing
        let r = env.sync(&b);
        assert!(r.pushed && r.conflicts.len() == 1, "{r:?}");
        assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n");
        assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "one\ntwo by b\nthree\n");
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), head(&env, &b));
        break;
    }
    assert!(found, "one of the writes of the sync is the note of the merge");
}

// spec: SYNC-128, SYNC-124
#[test]
fn a_copy_of_the_persons_text_that_cannot_be_written_stops_the_undo_of_a_cut_off_merge() {
    let (env, remote, b, ours) = cut_off_clean("fault-copy");
    write(&b, "Other.md", "typed by the person after the cut-off\n");
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    let e = env.try_sync(&b).unwrap_err();
    assert!(fault::seen().contains(&Step::OpenTemp));
    drop(armed);
    assert!(e.contains("could not keep"), "the error is shown: {e}");
    // nothing was reset: the merge is still going, the branch is where it was, the person's bytes are in their file, no copy exists
    assert!(merge_going(&b) && note_exists(&b));
    assert_eq!(head(&env, &b), ours);
    assert_eq!(read(&b, "Other.md"), "typed by the person after the cut-off\n");
    assert!(!b.join("Other (conflict 2026-11-14 1200).md").exists());
    // the next run finishes: the text is a copy, the merge is done again
    let r = env.sync(&b);
    assert_eq!(read(&b, "Other (conflict 2026-11-14 1200).md"), "typed by the person after the cut-off\n");
    assert_eq!(read(&b, "Other.md"), "other\nby a\n");
    assert_eq!(read(&b, "Mine.md"), "mine\n");
    assert!(r.pushed, "{r:?}");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), head(&env, &b));
    assert!(!note_exists(&b));
}

// spec: SYNC-128, SYNC-124
#[test]
fn text_with_markers_that_cannot_be_kept_in_the_git_folder_stops_the_undo_of_a_cut_off_merge() {
    let (env, _remote, b) = cut_off("fault-shelve");
    let marked = read(&b, "Note.md");
    assert!(marked.contains("<<<<<<<"));
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    let e = env.try_sync(&b).unwrap_err();
    assert!(fault::seen().contains(&Step::OpenTemp));
    drop(armed);
    assert!(e.contains("with its markers"), "the error is shown: {e}");
    assert!(merge_going(&b) && note_exists(&b), "nothing was undone");
    assert_eq!(read(&b, "Note.md"), marked, "the file is as it was");
    // a folder that cannot be made does the same (the `make_folder` of `shelve`): a file where the folder `shale-recovered` should be
    fs::remove_dir_all(b.join(".git").join("shale-recovered")).unwrap(); // (the failed try had made the folders before its write failed: harmless, and gone here)
    fs::write(b.join(".git").join("shale-recovered"), "in the way").unwrap();
    let e = env.try_sync(&b).unwrap_err();
    assert!(e.contains("could not make"), "{e}");
    assert!(merge_going(&b) && read(&b, "Note.md") == marked, "nothing was undone");
    fs::remove_file(b.join(".git").join("shale-recovered")).unwrap();
    let r = env.sync(&b);
    assert_eq!(r.shelved.len(), 1, "{r:?}");
    assert_eq!(fs::read_to_string(&r.shelved[0]).unwrap(), marked, "the marked text is kept");
    assert_no_markers(&b);
}

// spec: SYNC-128, SYNC-124
#[test]
fn when_the_second_of_two_files_cannot_be_kept_nothing_is_undone_and_the_next_run_keeps_both() {
    let (env, _remote, b) = cut_off("fault-second");
    let marked = read(&b, "Note.md");
    // Note.md (markers) is kept first, in the git folder; Other.md (merged cleanly, then typed on) second, as a copy
    write(&b, "Other.md", "typed on a clean file\n");
    let armed = fault::arm(Step::OpenTemp, 1, Fault::Error);
    let e = env.try_sync(&b).unwrap_err();
    assert!(fault::seen().iter().filter(|s| **s == Step::OpenTemp).count() >= 2, "both were tried");
    drop(armed);
    assert!(e.contains("could not keep"), "{e}");
    assert!(merge_going(&b), "nothing was undone");
    assert_eq!(read(&b, "Note.md"), marked);
    assert_eq!(read(&b, "Other.md"), "typed on a clean file\n");
    let r = env.sync(&b);
    assert_eq!(r.shelved.len(), 1, "the first file's kept text is used again, not kept twice: {r:?}");
    assert_eq!(read(&b, "Other (conflict 2026-11-14 1200).md"), "typed on a clean file\n");
    assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n");
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "one\ntwo by b\nthree\n");
}

// spec: SYNC-128, SYNC-121
#[test]
fn a_copy_of_an_ignored_file_that_cannot_be_written_stops_the_sync_before_the_merge() {
    let env = Env::new("fault-ignored");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Adressbuch/Max.md", "a's Max\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    write(&b, ".gitignore", "/Adressbuch/\n");
    write(&b, "Adressbuch/Max.md", "b's own Max\n");
    write(&b, "Own.md", "own\n");
    // (the first sync of a vault also notes its drives: that write is made before. Write 0 is the note of the tip the sync started from, write 1 that note moved on, write 2 the copy)
    crate::git::drives::note(&env.git, &b).unwrap();
    let armed = fault::arm(Step::OpenTemp, 2, Fault::Error);
    let e = env.try_sync(&b).unwrap_err();
    assert!(fault::seen().contains(&Step::OpenTemp));
    drop(armed);
    assert!(e.contains("could not keep"), "the error is shown: {e}");
    assert!(!merge_going(&b) && !note_exists(&b), "no merge was started");
    assert_eq!(read(&b, "Adressbuch/Max.md"), "b's own Max\n", "git never replaced the ignored file");
    let r = env.sync(&b);
    assert_eq!(read(&b, "Adressbuch/Max.md"), "a's Max\n");
    assert_eq!(read(&b, "Adressbuch/Max (conflict 2026-11-14 1200).md"), "b's own Max\n");
    assert!(r.pushed, "{r:?}");
}

// spec: SYNC-128, SYNC-011
#[test]
fn whichever_write_of_a_merge_with_a_conflict_fails_the_merge_is_undone_or_never_started_and_the_next_run_finishes() {
    // the writes of one sync with a conflict, counted: the note of the merge, the remote's text at the path, the conflict copy, and what follows
    let (env, _remote, b, _ours, _theirs) = diverge("fault-resolve-count", true);
    let armed = fault::arm(Step::OpenTemp, usize::MAX, Fault::Error);
    env.sync(&b);
    let writes = fault::seen().iter().filter(|s| **s == Step::OpenTemp).count();
    drop(armed);
    assert!(writes >= 5, "{writes} writes");
    let (mut never_started, mut undone) = (false, false);
    for skip in 0..writes {
        let (env, remote, b, ours, _theirs) = diverge(&format!("fault-resolve-{skip}"), true);
        let armed = fault::arm(Step::OpenTemp, skip, Fault::Error);
        let res = env.try_sync(&b);
        drop(armed);
        // what the write was is read from the error (the hook counts writes, not names). A failing write of the note that moves on is no error of the sync: the note
        // is removed and the sync goes on
        if let Err(e) = res {
            assert!(!e.is_empty() && !merge_going(&b), "write {skip}: the error is shown and no merge is left going: {e}");
            let started_not = e.contains("shale-before.json") || e.contains("shale-merge.json");
            if started_not || e.contains("the merge was undone") {
                // the notes, the text at the path or the conflict copy: the merge is undone (or never started), the person's text is in its file
                assert_eq!(head(&env, &b), ours, "write {skip}: the branch is where it was: {e}");
                assert_eq!(read(&b, "Note.md"), "one\ntwo by b\nthree\n", "write {skip}: the person's text is in its file");
                assert!(!note_exists(&b), "write {skip}: no note of the merge is left");
            }
            never_started |= started_not;
            undone |= e.contains("the merge was undone");
            assert!(started_not || e.contains("the merge was undone"), "write {skip}: the error says what is true: {e}");
        }
        // the next run, without the fault, finishes with nothing lost
        let r = env.sync(&b);
        assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n", "write {skip}");
        assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "one\ntwo by b\nthree\n", "write {skip}");
        assert!(r.pushed || env.git(&remote, &["rev-parse", "main"]) == head(&env, &b), "write {skip}: {r:?}");
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), head(&env, &b), "write {skip}");
        assert_no_markers(&b);
    }
    assert!(never_started && undone, "both kinds of failure were met: a merge that never started ({never_started}) and one that was undone ({undone})");
}

/// What a sync that stopped before its merge must not have changed: the files, the index, the branches and other positions, and where HEAD is.
fn state_of(env: &Env, vault: &Path) -> [String; 5] {
    let asked: [&[&str]; 4] = [&["status", "--porcelain", "-uall"], &["ls-files", "-s"], &["for-each-ref"], &["rev-parse", "HEAD"]];
    let [status, index, positions, at] = asked.map(|args| env.git(vault, args));
    [read(vault, "Note.md"), status, index, positions, at]
}

/// The merge of a sync is done and whole: what the other device sent and the own commit `ours` are both there, and nothing is left open.
fn assert_merged(env: &Env, vault: &Path, ours: &str, theirs: &str, when: &str) {
    assert_eq!((read(vault, "Note.md"), read(vault, "Own.md")), ("one\ntwo by a\n".to_string(), "mine\n".to_string()), "{when}");
    assert_eq!(env.git(vault, &["status", "--porcelain", "-uall"]), "", "{when}");
    assert!(!merge_going(vault), "{when}");
    assert_eq!(env.git(vault, &["rev-parse", "refs/remotes/origin/main"]), theirs, "{when}");
    let held = env.git(vault, &["rev-list", "HEAD"]);
    assert!(held.contains(ours) && held.contains(theirs), "{when}: {held}");
}

// A sync makes a folder for its fetch and, after the merge, one for its push: a write that fails in the first leaves the vault as it was, one in
// the second leaves the whole merge, and nothing in between.
// spec: SYNC-251, SYNC-128
#[test]
fn sync_251_a_write_that_fails_in_the_folder_of_a_transfer_stops_the_sync_before_or_after_its_merge_and_the_next_one_works() {
    let (mut failed, mut ended) = (std::collections::BTreeSet::new(), false);
    for skip in 0..64 {
        let env = Env::new(&format!("fault-transfer-{skip}"));
        let remote = env.bare();
        let a = env.vault("a", &remote);
        write(&a, "Note.md", "one\n");
        env.sync(&a);
        let b = env.vault("b", &remote);
        env.sync(&b);
        write(&a, "Note.md", "one\ntwo by a\n");
        env.sync(&a);
        // a commit of this device that was not sent yet
        write(&b, "Own.md", "mine\n");
        env.git(&b, &["add", "Own.md"]);
        env.git(&b, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", "by hand"]);
        let (ours, theirs) = (head(&env, &b), head(&env, &a));
        // (an object with a second name outside the folder is copied for the transfer, which only Windows needs)
        write(&b, ".git/an-object", "lent\n");
        let id = env.git(&b, &["hash-object", "-w", ".git/an-object"]);
        fs::hard_link(b.join(".git/objects").join(&id[..2]).join(&id[2..]), env.root.join("second-name")).unwrap();
        let before = state_of(&env, &b);

        let armed = fault::arm_everywhere(Step::OpenTemp, skip, Fault::Error);
        let result = env.try_sync(&b);
        let writes = fault::seen().iter().filter(|s| **s == Step::OpenTemp).count();
        drop(armed);
        if let Some(why) = result.err().filter(|e| e.contains("the transfer repository could not be made")) {
            let merged = state_of(&env, &b) != before;
            if merged {
                assert_merged(&env, &b, &ours, &theirs, &format!("write {skip}: {why}"));
            }
            let why = why.replace('\\', "/");
            let name = ["/r/HEAD", "/r/config", "/r/packed-refs", "/r/objects/info/alternates"].into_iter().find(|n| why.contains(n));
            failed.insert((merged, name.unwrap_or("a lent object")));
        }
        env.sync(&b);
        assert_merged(&env, &b, &ours, &head(&env, &b), &format!("write {skip}: the next sync works"));
        if writes <= skip {
            ended = true;
            break;
        }
    }
    assert!(ended, "every write of the sync was tried");
    let mut names = vec!["/r/HEAD", "/r/config", "/r/packed-refs", "/r/objects/info/alternates"];
    if cfg!(windows) {
        names.push("a lent object");
    }
    let expected: std::collections::BTreeSet<_> = [false, true].into_iter().flat_map(|merged| names.iter().map(move |n| (merged, *n))).collect();
    assert_eq!(failed, expected, "each write failed once before the merge and once after it");
}

// spec: SYNC-128, SYNC-121
#[test]
fn an_ignored_file_that_cannot_be_put_back_after_the_reset_keeps_the_note_and_the_next_run_puts_it_back() {
    let (env, _remote, b) = cut_off("fault-restore");
    // the sync had copied an ignored file aside before the merge (its note says so); the merge replaced it, and the undo takes it out of its place
    let (orig, copy) = (PathBuf::from("Gone.md"), PathBuf::from("Gone (conflict 2026-11-14 1200).md"));
    write(&b, &copy.to_string_lossy(), "the ignored text\n");
    let (ours, theirs) = (head(&env, &b), fs::read_to_string(b.join(".git").join("MERGE_HEAD")).unwrap().trim().to_string());
    super::interrupted::begin(&env.git, &b, &ours, &theirs, &[(orig.clone(), copy.clone())], &[]).unwrap();
    // writes of the undo, in order: the marked text of Note.md goes to the git folder (0), Other.md is not edited, the put back (1)
    let armed = fault::arm(Step::OpenTemp, 1, Fault::Error);
    let e = env.try_sync(&b).unwrap_err();
    assert!(fault::seen().iter().filter(|s| **s == Step::OpenTemp).count() >= 2, "{:?}", fault::seen());
    drop(armed);
    assert!(e.contains("could not put"), "the error is shown: {e}");
    assert!(!merge_going(&b), "the reset was done");
    assert!(note_exists(&b), "the note stays, so that the next run puts the file back");
    assert!(!b.join(&orig).exists());
    assert_eq!(read(&b, &copy.to_string_lossy()), "the ignored text\n", "the copy is never removed");
    let r = env.sync(&b);
    assert_eq!(read(&b, "Gone.md"), "the ignored text\n", "put back by the next run");
    assert!(!note_exists(&b));
    assert!(r.pushed, "{r:?}");
}

// spec: SYNC-128, SYNC-124
#[test]
fn a_rebase_abort_that_git_refuses_keeps_the_note_and_the_texts_and_the_next_sync_finishes_it() {
    let env = Env::new("fault-rebase-abort");
    let v = env.folder("vault");
    let commit = |why: &str| {
        env.git(&v, &["add", "-A"]);
        env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", why]);
        env.git(&v, &["rev-parse", "HEAD"])
    };
    env.git(&v, &["init", "--quiet"]);
    write(&v, "A.md", "1\n");
    commit("c1");
    write(&v, "A.md", "L\n");
    let orig = commit("local");
    env.git(&v, &["checkout", "-q", "-b", "other", "HEAD~1"]);
    write(&v, "A.md", "R\n");
    let onto = commit("remote");
    env.git(&v, &["checkout", "-q", "main"]);
    assert!(!env.git.run(&v, &[std::ffi::OsStr::new("rebase"), std::ffi::OsStr::new("other")]).unwrap().ok);
    fs::write(v.join(".git").join("shale-rebase.json"), format!("{{\"orig\":\"{orig}\",\"onto\":\"{onto}\"}}")).unwrap();
    // a typed text in a file of the rebase's tree, and the abort is refused
    write(&v, "Typed.md", "typed during the rebase\n");
    env.git(&v, &["add", "Typed.md"]);
    write(&v, "Typed.md", "typed during the rebase, and on\n");
    let scratch = env.folder("scripts");
    let refusing = refusing_git(&env, &scratch, " rebase --abort ");
    let repo = Repo { git: refusing, vault: v.clone(), git_dir: None };
    let e = purge::recover_rebase(&repo, STAMP, &TreeLock::default()).unwrap_err();
    assert!(e.contains("git rebase --abort"), "the message says what to do: {e}");
    assert!(v.join(".git").join("shale-rebase.json").exists(), "the note stays");
    assert!(v.join(".git").join("rebase-merge").exists() || v.join(".git").join("rebase-apply").exists(), "the rebase is still there, not half undone");
    assert_eq!(read(&v, "A.md"), "L\n", "the files are the local commit's, the marked text is in the git folder");
    assert!(read(&v, "Typed (conflict 2026-11-14 1200).md").contains("typed during the rebase, and on"), "the person's text is a copy");
    assert!(v.join(".git").join("shale-recovered").exists());
    // the next run, with a real git, finishes the undo
    let repo = Repo { git: env.git.clone(), vault: v.clone(), git_dir: None };
    purge::recover_rebase(&repo, STAMP, &TreeLock::default()).unwrap();
    assert_eq!(head(&env, &v), orig);
    assert_eq!(env.git(&v, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert!(!v.join(".git").join("rebase-merge").exists() && !v.join(".git").join("rebase-apply").exists());
    assert!(!v.join(".git").join("shale-rebase.json").exists());
    assert!(read(&v, "Typed (conflict 2026-11-14 1200).md").contains("typed during the rebase, and on"), "and the copy is still there");
}

// spec: SYNC-128, SYNC-124
#[test]
fn a_git_without_merge_tree_write_tree_keeps_everything_staged_and_typed() {
    // git before 2.40 cannot say what its own merge gives: nothing staged counts as known, and so everything that differs is kept
    let (mut env, _remote, b) = cut_off("old-git");
    write(&b, "Note.md", "one\ntwo, resolved by the person\nthree\n");
    env.git(&b, &["add", "Note.md"]);
    write(&b, "Note.md", "one\ntwo, resolved by the person, and edited further\nthree\n");
    write(&b, "Other.md", "typed on a clean file\n");
    let scratch = env.folder("scripts");
    env.git = refusing_git(&env, &scratch, " merge-tree ");
    let r = env.sync(&b);
    let copies: Vec<String> = fs::read_dir(&b).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains("(conflict")).collect();
    let texts: Vec<String> = copies.iter().map(|c| read(&b, c)).collect();
    for want in ["one\ntwo, resolved by the person\nthree\n", "one\ntwo, resolved by the person, and edited further\nthree\n", "typed on a clean file\n", "one\ntwo by b\nthree\n"] {
        assert!(texts.contains(&want.to_string()), "{want:?} is kept: {texts:?}");
    }
    // (the merged text of the file that merged cleanly is kept as well, as an unknown staged text: noise, never a loss)
    assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n");
    assert_eq!(read(&b, "Other.md"), "other\nby a\n");
    assert_no_markers(&b);
    assert!(r.pushed, "{r:?}");
}
