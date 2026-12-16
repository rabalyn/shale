//! A merge of the sync never deletes a file of the others that this device never had, and a bad merge can never be pushed (SYNC-120, #1465): the check runs before the merge
//! is committed, and again on what is about to be pushed. Real git in a test folder, two devices; a git that says there was a foreign deletion (a script in the place of the
//! program: git's own merge cannot produce one, it was the purge's reset that did) where the test needs one. Every test names in `// the break:` the line to take out.

use super::interrupted_tests::diverge;
use crate::git::tests::{read, write, Env};
use std::fs;
use std::path::{Path, PathBuf};

/// The message of a merge of the sync, as `integrate` writes it.
const MERGE_MESSAGE: &str = "Sync from test: merge\n\nShale-Reason: merge\nShale-Device: test";
const COMMITTER: [&str; 4] = ["-c", "user.name=t", "-c", "user.email=t@example.org"];

/// The files of the remote's branch, sorted.
fn files_on(env: &Env, remote: &Path) -> Vec<String> {
    env.git(remote, &["ls-tree", "-r", "--name-only", "main"]).lines().map(str::to_string).collect()
}

fn git_as_t(env: &Env, dir: &Path, words: &[&str]) -> String {
    let all: Vec<&str> = COMMITTER.iter().copied().chain(words.iter().copied()).collect();
    env.git(dir, &all)
}

/// a and b share `Note.md`; a then adds `Theirs.md` and pushes; b has a commit of its own (`Mine.md`) and has fetched. Returns the environment, the remote, a and b.
fn two_devices(tag: &str) -> (Env, PathBuf, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, "Theirs.md", "written by another device\n");
    env.sync(&a);
    write(&b, "Mine.md", "mine\n");
    git_as_t(&env, &b, &["add", "-A"]);
    git_as_t(&env, &b, &["commit", "-q", "-m", "b's change"]);
    env.git(&b, &["fetch", "-q", "origin"]);
    (env, remote, a, b)
}

/// What an older Shale left, built with plain git only: the merge of `origin/main` into b, committed with `message`, lacking `Theirs.md` (a file that b never had, so the
/// merge deleted a file of another device). Returns the merge commit.
fn bad_merge(env: &Env, b: &Path, message: &str) -> String {
    git_as_t(env, b, &["merge", "--no-ff", "--no-commit", "--quiet", "origin/main"]);
    env.git(b, &["rm", "-f", "-q", "Theirs.md"]);
    git_as_t(env, b, &["commit", "-q", "-m", message]);
    env.git(b, &["rev-parse", "HEAD"])
}

/// The sync after which the others' file is back: pushed, in b, on the remote, and the report says so in plain words.
fn assert_repaired(env: &Env, remote: &Path, a: &Path, b: &Path, r: &super::Report) {
    assert!(r.pushed, "{r:?}");
    assert_eq!(r.brought_back, vec!["Theirs.md".to_string()], "{r:?}");
    assert!(r.summary().contains("would have deleted 1 file(s) of your other devices (for example “Theirs.md”); they were brought back"), "{}", r.summary());
    assert_eq!(read(b, "Theirs.md"), "written by another device\n");
    assert!(files_on(env, remote).contains(&"Theirs.md".to_string()), "the remote still has it");
    assert_eq!(env.git(remote, &["rev-parse", "main"]), env.git(b, &["rev-parse", "HEAD"]));
    let message = env.git(b, &["log", "-1", "--format=%B"]);
    assert!(message.contains("Sync from test: 1 file(s) of other devices brought back") && message.contains("Shale-Reason: sync"), "{message}");
    assert_eq!(env.git(b, &["status", "--porcelain"]), "");
    env.sync(a);
    assert_eq!(read(a, "Theirs.md"), "written by another device\n", "the other device keeps it");
    assert_eq!(read(a, "Mine.md"), "mine\n");
    assert!(env.sync(b).brought_back.is_empty(), "nothing is brought back a second time");
}

// spec: SYNC-120
#[test]
fn sync_120_a_bad_merge_at_head_is_repaired_before_the_push_and_the_file_of_the_other_device_comes_back() {
    let (env, remote, a, b) = two_devices("fo-head");
    bad_merge(&env, &b, MERGE_MESSAGE);
    assert!(!b.join("Theirs.md").exists(), "the merge deleted it");
    // the break: in `cycle::cycle` take the `foreign::before_push(…)` call out (the merge is pushed, the file is deleted on the remote and on every device), or in `foreign::left_over` take
    // the `Reason::Merge` comparison out and mark the merge as the person's (nothing is checked)
    let r = env.sync(&b);
    assert_repaired(&env, &remote, &a, &b, &r);
}

// spec: SYNC-120
#[test]
fn sync_120_a_bad_merge_with_a_commit_on_top_is_repaired_before_the_push() {
    let (env, remote, a, b) = two_devices("fo-on-top");
    bad_merge(&env, &b, MERGE_MESSAGE);
    write(&b, "Later.md", "later\n");
    git_as_t(&env, &b, &["add", "-A"]);
    git_as_t(&env, &b, &["commit", "-q", "-m", "later"]);
    // the break: in `foreign::left_over` look only at `HEAD` itself (`base..HEAD` is cut to the last commit): the merge below it is not seen
    let r = env.sync(&b);
    assert_repaired(&env, &remote, &a, &b, &r);
    assert!(files_on(&env, &remote).contains(&"Later.md".to_string()));
}

// spec: SYNC-120, SYNC-123
#[test]
fn sync_120_a_conflict_copy_next_to_a_bad_merge_is_kept_and_pushed_with_the_repair() {
    let (env, remote, a, b) = two_devices("fo-copy");
    // the old undo took the copies out of the index and amended the merge; its reset then failed: the copy is an untracked file next to the amended merge
    bad_merge(&env, &b, MERGE_MESSAGE);
    let copy = "Note (conflict 2026-11-14 1200).md";
    write(&b, copy, "an edit that only the copy holds\n");
    let r = env.sync(&b);
    assert_repaired(&env, &remote, &a, &b, &r);
    assert_eq!(read(&b, copy), "an edit that only the copy holds\n", "the copy is still there");
    assert!(files_on(&env, &remote).contains(&copy.to_string()), "and on the remote");
    assert_eq!(read(&a, copy), "an edit that only the copy holds\n");
}

// spec: SYNC-120
#[test]
fn sync_120_a_file_that_came_back_and_was_deleted_by_the_person_is_their_deletion() {
    let (env, remote, _a, b) = two_devices("fo-deleted-after");
    bad_merge(&env, &b, MERGE_MESSAGE);
    git_as_t(&env, &b, &["checkout", "-q", "origin/main", "--", "Theirs.md"]);
    git_as_t(&env, &b, &["commit", "-q", "-m", "brought back by hand"]);
    git_as_t(&env, &b, &["rm", "-q", "Theirs.md"]);
    git_as_t(&env, &b, &["commit", "-q", "-m", "deleted by the person"]);
    // the break: in `foreign::left_over` take the `!added.contains(&path)` condition out (the file is brought back a second time)
    let r = env.sync(&b);
    assert!(r.pushed && r.brought_back.is_empty(), "{r:?}");
    assert!(!b.join("Theirs.md").exists());
    assert_eq!(files_on(&env, &remote), vec!["Mine.md".to_string(), "Note.md".to_string()]);
}

// spec: SYNC-120
#[test]
fn sync_120_a_file_that_cannot_be_brought_back_stops_the_push_names_the_file_and_the_next_sync_tries_again() {
    let (env, remote, _a, b) = two_devices("fo-stuck");
    bad_merge(&env, &b, MERGE_MESSAGE);
    let before = env.git(&remote, &["rev-parse", "main"]);
    // a folder stands where the file belongs: the file is never written over it
    write(&b, "Theirs.md/x.md", "in the way\n");
    // the break: in `foreign::write_back` replace `create_new` by `write_atomic` (the folder's place is overwritten) or in `before_push` ignore the error of `bring_back` (the merge is pushed)
    let e = env.try_sync(&b).unwrap_err();
    assert!(e.contains("Theirs.md") && e.contains("git checkout") && e.contains("Nothing was pushed"), "{e}");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "nothing was pushed");
    assert_eq!(read(&b, "Theirs.md/x.md"), "in the way\n", "what is on the disk is untouched");
    fs::remove_dir_all(b.join("Theirs.md")).unwrap();
    let r = env.sync(&b);
    assert!(r.pushed && r.brought_back == vec!["Theirs.md".to_string()], "{r:?}");
    assert_eq!(files_on(&env, &remote), vec!["Mine.md".to_string(), "Note.md".to_string(), "Theirs.md".to_string()]);
}

// spec: SYNC-120, SYNC-005
#[test]
fn sync_120_a_merge_the_person_made_in_git_that_deletes_a_file_is_pushed_as_before() {
    let (env, remote, _a, b) = two_devices("fo-person");
    bad_merge(&env, &b, "Merge branch 'origin/main'");
    // the break: in `foreign::left_over` take the `Reason::Merge` comparison out (every merge is looked at, also the person's)
    let r = env.sync(&b);
    assert!(r.pushed && r.brought_back.is_empty(), "{r:?}");
    assert!(!b.join("Theirs.md").exists(), "their deletion stays");
    assert_eq!(files_on(&env, &remote), vec!["Mine.md".to_string(), "Note.md".to_string()]);
}

// spec: SYNC-007, SYNC-036, SYNC-120
#[test]
fn sync_007_a_sync_merge_with_and_without_a_conflict_is_pushed_with_its_message_and_trailers() {
    for conflict in [false, true] {
        let (env, remote, b, _ours, _theirs) = diverge(&format!("fo-normal-{conflict}"), conflict);
        // the break: in `cycle::merge_in` put another subject or `Reason` in the message of the commit (the trailers or the subject are gone)
        let r = env.sync(&b);
        assert!(r.pushed && r.brought_back.is_empty(), "{r:?}");
        let message = env.git(&b, &["log", "-1", "--format=%B"]);
        let subject = if conflict { "Sync from test: merge, 1 conflict copy/copies" } else { "Sync from test: merge" };
        assert_eq!(message.lines().next(), Some(subject), "{message}");
        assert!(message.contains("Shale-Reason: merge") && message.contains("Shale-Device: test"), "{message}");
        assert_eq!(env.git(&b, &["log", "-1", "--format=%P"]).split_whitespace().count(), 2, "a merge commit");
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&b, &["rev-parse", "HEAD"]));
    }
}

/// Tests with a script in the place of git (Unix only: a shell script).
#[cfg(unix)]
mod scripted {
    use super::super::conflict_file_tests::copies_of;
    use super::super::interrupted_tests::{cut_off_clean, diverge};
    use super::super::sync;
    use super::files_on;
    use crate::git::tests::{read, write, Env};
    use crate::git::{Git, TreeLock};
    use std::path::Path;

    /// A git that is the script `body`.
    fn script_git(env: &Env, name: &str, body: &str) -> Git {
        let script = env.folder("scripts").join(name);
        crate::test_exec::write_script(&script, body);
        Git { program: script, env: env.git.env.clone() }
    }

    /// A git that says that every merge deleted a file of the others that this history never had.
    const GHOST: &str = "#!/bin/sh\ncase \" $* \" in\n  *\" --diff-filter=D \"*) printf 'Ghost.md\\0'; exit 0;;\nesac\nexec git \"$@\"\n";

    /// [`GHOST`], and right before `git merge --abort` another program types into the cleanly merged `Other.md` (git then refuses the abort: the file is not up to date).
    const GHOST_AND_EDIT: &str = "#!/bin/sh\ncase \" $* \" in\n  *\" --diff-filter=D \"*) printf 'Ghost.md\\0'; exit 0;;\n  *\" merge --abort \"*)\n    dir=''\n    prev=''\n    for a in \"$@\"; do\n      [ \"$prev\" = '-C' ] && dir=\"$a\"\n      prev=\"$a\"\n    done\n    printf 'typed after the merge\\n' >> \"$dir/Other.md\"\n    exec git \"$@\";;\nesac\nexec git \"$@\"\n";

    fn sync_with(env: &Env, git: &Git, b: &Path) -> Result<super::super::Report, String> {
        sync(git, b, &env.opts("test"), &TreeLock::default())
    }

    fn merge_going(b: &Path) -> bool {
        b.join(".git").join("MERGE_HEAD").exists()
    }

    fn note_exists(b: &Path) -> bool {
        b.join(".git").join("shale-merge.json").exists()
    }

    // spec: SYNC-120, DATA-003
    #[test]
    fn sync_120_a_clean_merge_that_the_check_refuses_is_never_committed_and_nothing_is_pushed() {
        let (env, remote, b, ours, _theirs) = diverge("fo-clean-refused", false);
        let remote_before = env.git(&remote, &["rev-parse", "main"]);
        let ghost = script_git(&env, "ghost", GHOST);
        // the break: in `cycle::merge_in` take the `foreign::check_merge(…)` call out (the merge is committed and pushed), or commit first and check after it (HEAD is the merge)
        let e = sync_with(&env, &ghost, &b).unwrap_err();
        assert!(e.contains("Ghost.md") && e.contains("1 file(s)") && e.contains("the merge was undone"), "{e}");
        assert_eq!(env.git(&b, &["rev-parse", "HEAD"]), ours, "nothing was committed");
        assert!(!merge_going(&b) && !note_exists(&b));
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), remote_before, "nothing was pushed");
        assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
        assert_eq!(read(&b, "Note.md"), "one\ntwo\nthree\n", "the files are as they were");
        // the next sync, with the real git, merges and pushes
        let r = env.sync(&b);
        assert!(r.pushed, "{r:?}");
        assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n");
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&b, &["rev-parse", "HEAD"]));
    }

    // spec: SYNC-120, SYNC-124, DATA-003
    #[test]
    fn sync_120_when_the_undo_of_a_refused_clean_merge_fails_the_edit_is_kept_and_the_next_sync_finishes_with_nothing_deleted() {
        let (env, remote, b, ours, _theirs) = diverge("fo-undo-fails", false);
        let remote_before = env.git(&remote, &["rev-parse", "main"]);
        let a = env.root.join("a");
        let ghost = script_git(&env, "ghost-and-edit", GHOST_AND_EDIT);
        // the break: in `cycle::undo_failed_merge` replace `merge --abort` by `reset --hard` (the typed text is overwritten at once and exists nowhere), or in `merge_in` commit before the check (the merge commit stays at HEAD and is pushed by the next sync)
        let e = sync_with(&env, &ghost, &b).unwrap_err();
        assert!(e.contains("Ghost.md") && e.contains("could NOT be undone"), "{e}");
        assert!(merge_going(&b) && note_exists(&b), "the merge and its note stay, for the next sync");
        assert_eq!(env.git(&b, &["rev-parse", "HEAD"]), ours, "no merge commit");
        assert_eq!(read(&b, "Other.md"), "other\nby a\ntyped after the merge\n", "the edit is in its file");
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), remote_before, "nothing was pushed");
        // the next sync (real git) keeps the edit as a copy, undoes the merge, merges again and pushes
        let r = env.sync(&b);
        assert!(r.pushed && !merge_going(&b) && !note_exists(&b), "{r:?}");
        assert_eq!(copies_of(&b, "Other"), vec!["other\nby a\ntyped after the merge\n".to_string()]);
        assert_eq!(read(&b, "Other.md"), "other\nby a\n");
        assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n");
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&b, &["rev-parse", "HEAD"]));
        let on_remote = files_on(&env, &remote);
        for file in ["Mine.md", "Note.md", "Other.md", "Other (conflict 2026-11-14 1200).md"] {
            assert!(on_remote.contains(&file.to_string()), "{file} is on the remote: {on_remote:?}");
        }
        env.sync(&a);
        assert_eq!(copies_of(&a, "Other"), vec!["other\nby a\ntyped after the merge\n".to_string()], "the other device has the copy");
        assert_eq!(read(&a, "Mine.md"), "mine\n");
    }

    // spec: SYNC-124, DATA-003
    #[test]
    fn sync_124_a_clean_merge_that_was_cut_off_before_its_commit_is_undone_by_the_next_sync_and_nothing_is_lost() {
        // the state that `merge_in` leaves when the program ends after `merge --no-commit` of a merge without a conflict: the note, `MERGE_HEAD`, every file merged and staged
        let (env, remote, b, ours) = cut_off_clean("fo-cut-off-clean");
        assert!(merge_going(&b) && note_exists(&b));
        write(&b, "Other.md", "typed after the cut-off\n");
        // the break: in `interrupted::recover` call `reset --hard` before `incoming::save_edits` (the typed text is overwritten), or in `save_edits` leave the merge tree out of the known texts
        // (the merged `Note.md` is kept as a copy too: `copies_of(&b, "Note")` is not empty)
        let r = env.sync(&b);
        env.git(&b, &["merge-base", "--is-ancestor", &ours, "HEAD"]);
        assert!(r.pushed && !merge_going(&b) && !note_exists(&b), "{r:?}");
        assert_eq!(copies_of(&b, "Other"), vec!["typed after the cut-off\n".to_string()]);
        assert!(copies_of(&b, "Note").is_empty(), "a text that git's own merge gives is no loss and no copy");
        assert_eq!(read(&b, "Other.md"), "other\nby a\n");
        assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n");
        assert_eq!(read(&b, "Mine.md"), "mine\n");
        assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&b, &["rev-parse", "HEAD"]));
    }

    // spec: SYNC-120, SYNC-121, DATA-003
    #[test]
    fn sync_121_an_ignored_file_that_a_refused_merge_had_replaced_is_back_under_its_own_name() {
        let env = Env::new("fo-kept");
        let remote = env.bare();
        let a = env.vault("a", &remote);
        write(&a, "Adressbuch/Max.md", "a's Max\n");
        env.sync(&a);
        let b = env.vault("b", &remote);
        write(&b, ".gitignore", "/Adressbuch/\n");
        write(&b, "Adressbuch/Max.md", "b's own Max\n");
        write(&b, "Own.md", "b's note\n");
        let ghost = script_git(&env, "ghost-kept", GHOST);
        // the break: in `cycle::undo_failed_merge` take the `restore_kept(…)` call out (the abort deletes the file the merge brought, and b's own text is only in the conflict copy)
        let e = sync_with(&env, &ghost, &b).unwrap_err();
        assert!(e.contains("Ghost.md") && e.contains("the merge was undone"), "{e}");
        assert_eq!(read(&b, "Adressbuch/Max.md"), "b's own Max\n", "back under its own name");
        assert!(!merge_going(&b) && !note_exists(&b));
        let r = env.sync(&b);
        assert!(r.pushed, "{r:?}");
        assert_eq!(read(&b, "Adressbuch/Max.md"), "a's Max\n");
    }
}
