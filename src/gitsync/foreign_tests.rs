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
    two_devices_with(tag, &["Theirs.md"])
}

/// [`two_devices`] with the files that a adds (each holds "written by another device").
fn two_devices_with(tag: &str, theirs: &[&str]) -> (Env, PathBuf, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    for path in theirs {
        write(&a, path, "written by another device\n");
    }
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
    bad_merge_of(env, b, message, &["Theirs.md"])
}

/// [`bad_merge`] that deletes the files `paths`.
fn bad_merge_of(env: &Env, b: &Path, message: &str, paths: &[&str]) -> String {
    git_as_t(env, b, &["merge", "--no-ff", "--no-commit", "--quiet", "origin/main"]);
    for path in paths {
        env.git(b, &["rm", "-f", "-q", path]);
    }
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
fn sync_120_a_folder_in_the_place_of_the_file_stops_the_push_without_advising_an_overwrite_and_the_next_sync_tries_again() {
    let (env, remote, _a, b) = two_devices("fo-stuck");
    bad_merge(&env, &b, MERGE_MESSAGE);
    let before = env.git(&remote, &["rev-parse", "main"]);
    // a folder stands where the file belongs: the file is never written over it
    write(&b, "Theirs.md/x.md", "in the way\n");
    // the break: in `foreign::write_back` take the `in_the_way` look out and replace `create_new` by `write_atomic` (the folder's place is overwritten), or in `before_push` ignore the error of `bring_back` (the merge is pushed)
    let e = env.try_sync(&b).unwrap_err();
    assert!(e.contains("something of yours is at “Theirs.md”") && e.contains("rename it or move it away") && e.contains("Nothing was pushed"), "{e}");
    assert!(!e.contains("git checkout"), "no command that would overwrite what stands there: {e}");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "nothing was pushed");
    assert_eq!(read(&b, "Theirs.md/x.md"), "in the way\n", "what is on the disk is untouched");
    fs::remove_dir_all(b.join("Theirs.md")).unwrap();
    let r = env.sync(&b);
    assert!(r.pushed && r.brought_back == vec!["Theirs.md".to_string()], "{r:?}");
    assert_eq!(files_on(&env, &remote), vec!["Mine.md".to_string(), "Note.md".to_string(), "Theirs.md".to_string()]);
}

/// b ignores `Theirs.md` (a rule that its next sync commits), so `git add -A` never takes a file at that path.
fn ignore_theirs(b: &Path) {
    write(b, ".gitignore", "/Theirs.md\n");
}

// spec: SYNC-120, DATA-003
#[test]
fn sync_120_an_ignored_file_of_the_person_in_the_place_is_never_overwritten_or_advised_over_and_after_it_is_renamed_the_file_comes_back() {
    let (env, remote, _a, b) = two_devices("fo-own-ignored");
    bad_merge(&env, &b, MERGE_MESSAGE);
    ignore_theirs(&b);
    write(&b, "Theirs.md", "my own text, ignored and in no commit\n");
    let before = env.git(&remote, &["rev-parse", "main"]);
    // the break: in `foreign::write_back` write over the file (`write_atomic`), or in `foreign::stuck` advise `git checkout` also when `command` is false
    let e = env.try_sync(&b).unwrap_err();
    assert!(e.contains("something of yours is at “Theirs.md”") && e.contains("Nothing was pushed") && !e.contains("git checkout"), "{e}");
    assert_eq!(read(&b, "Theirs.md"), "my own text, ignored and in no commit\n", "its bytes are unchanged");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "nothing was pushed");
    fs::rename(b.join("Theirs.md"), b.join("My own.md")).unwrap();
    let r = env.sync(&b);
    assert!(r.pushed && r.brought_back == vec!["Theirs.md".to_string()], "{r:?}");
    assert_eq!(read(&b, "Theirs.md"), "written by another device\n");
    assert_eq!(read(&b, "My own.md"), "my own text, ignored and in no commit\n");
    assert!(files_on(&env, &remote).contains(&"Theirs.md".to_string()));
}

// spec: SYNC-120, DATA-003
#[test]
fn sync_120_a_file_in_the_place_of_a_folder_of_the_missing_file_is_never_overwritten() {
    let (env, remote, _a, b) = two_devices_with("fo-parent-file", &["Folder/Theirs.md"]);
    bad_merge_of(&env, &b, MERGE_MESSAGE, &["Folder/Theirs.md"]);
    write(&b, "Folder", "my own file, where the folder belongs\n");
    let before = env.git(&remote, &["rev-parse", "main"]);
    // the break: in `foreign::in_the_way` look only at the last part of the path (the folder is then made over the file: `create_dir_all` fails, or the text advises a command)
    let e = env.try_sync(&b).unwrap_err();
    assert!(e.contains("something of yours is at “Folder”, where the folder of “Folder/Theirs.md” belongs") && !e.contains("git checkout"), "{e}");
    assert_eq!(read(&b, "Folder"), "my own file, where the folder belongs\n");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "nothing was pushed");
}

// spec: SYNC-120
#[test]
fn sync_120_a_file_that_another_device_deleted_on_purpose_since_is_not_brought_back() {
    let (env, remote, a, b) = two_devices("fo-deleted-meanwhile");
    bad_merge(&env, &b, MERGE_MESSAGE);
    fs::remove_file(a.join("Theirs.md")).unwrap();
    env.sync(&a);
    // the break: in `foreign::left_over` take the `at_base.get(&path)` filter out (the file is written again from the merge's second parent, and the deletion of the other device is undone)
    let r = env.sync(&b);
    assert!(r.pushed && r.brought_back.is_empty(), "{r:?}");
    assert!(!b.join("Theirs.md").exists());
    assert_eq!(files_on(&env, &remote), vec!["Mine.md".to_string(), "Note.md".to_string()]);
}

// spec: SYNC-120, DATA-003
#[test]
fn sync_120_an_ignored_path_that_already_holds_the_bytes_counts_as_written_and_is_staged_and_pushed() {
    let (env, remote, a, b) = two_devices("fo-ignored-same");
    bad_merge(&env, &b, MERGE_MESSAGE);
    // a crash after the write and before the commit: the file is there, `add -A` did not take it (ignored), and so nothing has it
    ignore_theirs(&b);
    write(&b, "Theirs.md", "written by another device\n");
    // the break: in `foreign::write_back` answer `occupied` also for a plain file with exactly the bytes (the sync is stuck for good)
    let r = env.sync(&b);
    assert_repaired(&env, &remote, &a, &b, &r);
}

// spec: SYNC-120, DATA-003
#[test]
fn sync_120_one_file_that_cannot_be_brought_back_does_not_keep_the_others_away() {
    let (env, remote, _a, b) = two_devices_with("fo-two-one-stuck", &["Aaa.md", "Theirs.md"]);
    bad_merge_of(&env, &b, MERGE_MESSAGE, &["Aaa.md", "Theirs.md"]);
    write(&b, "Aaa.md/x.md", "in the way\n");
    let before = env.git(&remote, &["rev-parse", "main"]);
    // the break: in `foreign::bring_back` return at the first failure (`?` on `write_back`): Theirs.md is not written or committed
    let failure = super::sync_report(&env.git, &b, &env.opts("test"), &crate::git::TreeLock::default()).unwrap_err();
    assert!(failure.error.contains("1 of them were brought back and 1 could not be, the first is “Aaa.md”"), "{}", failure.error);
    assert_eq!(failure.report.brought_back, vec!["Theirs.md".to_string()], "the report names what was brought back");
    assert_eq!(env.git(&b, &["ls-tree", "-r", "--name-only", "HEAD"]).lines().filter(|n| *n == "Theirs.md").count(), 1, "it is committed");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "nothing was pushed");
    fs::remove_dir_all(b.join("Aaa.md")).unwrap();
    let r = env.sync(&b);
    assert!(r.pushed && r.brought_back == vec!["Aaa.md".to_string()], "{r:?}");
    assert_eq!(files_on(&env, &remote), vec!["Aaa.md".to_string(), "Mine.md".to_string(), "Note.md".to_string(), "Theirs.md".to_string()]);
}

// spec: SYNC-120
#[test]
fn sync_120_the_summary_of_a_repair_does_not_claim_a_push() {
    let report = super::Report { remote: true, brought_back: vec!["Theirs.md".into()], ..Default::default() };
    // the break: put " and pushed again" back at the end of the sentence in `Report::summary`
    assert_eq!(report.summary(), "a merge that was left over from before would have deleted 1 file(s) of your other devices (for example “Theirs.md”); they were brought back from the remote's version");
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

// spec: SYNC-140, SYNC-120
#[cfg(target_os = "linux")]
#[test]
fn sync_140_an_old_bad_merge_that_deleted_a_file_with_such_a_name_is_repaired_under_its_bytes() {
    use std::ffi::OsStr;
    let (env, remote, a, b) = two_devices_with("fo-bad-name", &[]);
    let name = crate::git::names::path_of(b"caf\xe9.md").unwrap();
    fs::write(a.join(&name), "written by another device\n").unwrap();
    env.sync(&a);
    env.git(&b, &["fetch", "-q", "origin"]);
    // what an older Shale left: the merge without the file of the other device
    git_as_t(&env, &b, &["merge", "--no-ff", "--no-commit", "--quiet", "origin/main"]);
    env.git.ok(&b, &[OsStr::new("rm"), OsStr::new("-f"), OsStr::new("-q"), OsStr::new("--"), crate::git::names::literal(&name).as_os_str()]).unwrap();
    git_as_t(&env, &b, &["commit", "-q", "-m", MERGE_MESSAGE]);
    // the break: in `foreign::left_over` read the names of `foreign_deletions` / `tree_entries` as lossy text again (the file is not found at the remote's tip and is never brought back, so the push deletes it)
    let r = env.sync(&b);
    assert!(r.pushed && r.brought_back.len() == 1, "{r:?}");
    assert_eq!(fs::read_to_string(b.join(&name)).unwrap(), "written by another device\n", "it is back under its bytes");
    let listed = env.git.ok(&remote, &[OsStr::new("ls-tree"), OsStr::new("-r"), OsStr::new("--name-only"), OsStr::new("-z"), OsStr::new("main")]).unwrap().stdout;
    assert!(listed.split(|c| *c == 0).any(|n| n == b"caf\xe9.md"), "the remote still has it");
}

// spec: SYNC-120
#[test]
fn a_name_from_the_remote_is_written_only_when_it_is_safe() {
    use super::foreign::safe_name;
    // the break: in `safe_name` take the `.git` / `git~1` comparison out, or drop the `cfg!(windows)` condition ("Meeting 10:30.md" is refused on Linux and macOS), or drop the colon and backslash check (refused nowhere)
    for bad in ["", ".git/config", "a/.GIT/x", "a/.git./x", "a/.git /x", "GIT~1/x", "a/../b", "./a", "a//b", "/a", "a/b/", "..", "sub/.Git..."] {
        assert!(!safe_name(Path::new(bad)), "{bad:?} is refused");
    }
    for good in ["Note.md", "a/b/Note (conflict 2026-11-14 1200).md", ".shale/settings.json", "Adressbuch/Max.md", ".gitignore", "x/.github/y.md"] {
        assert!(safe_name(Path::new(good)), "{good:?} is written");
    }
    // a backslash and a colon are refused exactly on Windows
    for name in ["a\\b", "C:/x", "Meeting 10:30.md"] {
        assert_eq!(safe_name(Path::new(name)), !cfg!(windows), "{name:?}");
    }
}

// spec: SYNC-120
#[test]
fn a_name_is_shown_in_a_command_only_when_it_is_plain() {
    use super::foreign::shell_safe_name;
    // the break: in `shell_safe_name` allow every character (a crafted name runs as a shell command in the person's terminal), or take the leading `-` check out
    for good in ["Note.md", "Ordner/Grüße 2.md", "a_b-c/d.e"] {
        assert!(shell_safe_name(good), "{good:?} may be shown");
    }
    for bad in ["a\"b.md", "a$(x).md", "a`x`.md", "a\nb.md", "a\tb.md", "a;b.md", "a&b.md", "a\\b.md", "-rf.md", "", "a'b.md", "a|b", "a>b", "a\u{a0}b.md"] {
        assert!(!shell_safe_name(bad), "{bad:?} is never shown in a command");
    }
}

/// A bad merge that deletes the symbolic link `name` of the other device (mode 120000), which the repair cannot write back.
#[cfg(unix)]
fn bad_merge_of_a_link(tag: &str, name: &str) -> (Env, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    std::os::unix::fs::symlink("Note.md", a.join(name)).unwrap();
    env.sync(&a);
    write(&b, "Mine.md", "mine\n");
    git_as_t(&env, &b, &["add", "-A"]);
    git_as_t(&env, &b, &["commit", "-q", "-m", "b's change"]);
    env.git(&b, &["fetch", "-q", "origin"]);
    bad_merge_of(&env, &b, MERGE_MESSAGE, &[name]);
    (env, remote, b)
}

// spec: SYNC-120
#[cfg(unix)]
#[test]
fn sync_120_a_link_with_a_plain_name_that_cannot_be_brought_back_gets_the_command() {
    // (a link is no file the repair writes: it stays a thing for the person)
    let (env, remote, b) = bad_merge_of_a_link("fo-link-plain", "Link.md");
    let before = env.git(&remote, &["rev-parse", "main"]);
    // the break: in `foreign::short_advice` return an empty text for a plain name (the person has no way on)
    let e = env.try_sync(&b).unwrap_err();
    assert!(e.contains("Link.md") && e.contains("a link or a submodule") && e.contains("Nothing was pushed") && e.contains("git checkout"), "{e}");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "nothing was pushed");
}

// spec: SYNC-120
#[cfg(unix)]
#[test]
fn sync_120_a_link_with_a_crafted_name_is_named_but_never_put_into_a_command() {
    let name = "a\"$(touch x)\".md";
    let (env, remote, b) = bad_merge_of_a_link("fo-link-crafted", name);
    let before = env.git(&remote, &["rev-parse", "main"]);
    // the break: in `foreign::short_advice` drop the `shell_safe_name` check (the name is put into the command)
    let e = env.try_sync(&b).unwrap_err();
    assert!(e.contains(name) && e.contains("Nothing was pushed") && !e.contains("git checkout") && e.contains("ask whoever added it to rename it"), "{e}");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), before, "nothing was pushed");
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

// spec: SYNC-092, SYNC-120, #1476
#[test]
fn sync_092_a_private_note_that_the_remotes_tip_holds_is_not_asked_about_when_a_bad_merge_is_repaired() {
    let env = Env::new("fo-tip-private");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    // the other device has the private note on the remote (put there by hand: its own check is not what this test is about)
    let secret = "---\ntype: email\n---\nprivate offer\n";
    write(&a, "Secret.md", secret);
    git_as_t(&env, &a, &["add", "-A"]);
    git_as_t(&env, &a, &["commit", "-q", "-m", "the private note"]);
    env.git(&a, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    let blob = env.git(&a, &["rev-parse", "HEAD:Secret.md"]);
    // b has a commit of its own and a bad merge of an older Shale that deleted the note b never had
    write(&b, "Mine.md", "mine\n");
    git_as_t(&env, &b, &["add", "-A"]);
    git_as_t(&env, &b, &["commit", "-q", "-m", "b's change"]);
    env.git(&b, &["fetch", "-q", "origin"]);
    bad_merge_of(&env, &b, MERGE_MESSAGE, &["Secret.md"]);
    // b has not checked it at the tip's version: the list of checked files is empty (the person's check is not what lets the push through)
    assert!(!crate::git::guard::Checked::load(&b).has("Secret.md", &blob), "b has no approval of the note");
    // the break: in `guard::unpushed` take the `retain` out: the note that the repair writes again is held as a note of a private type, and nothing is pushed
    let r = env.sync(&b);
    assert!(r.blocked.is_empty(), "{:?}", r.blocked);
    assert!(r.pushed, "{r:?}");
    assert_eq!(r.brought_back, vec!["Secret.md".to_string()], "{r:?}");
    assert_eq!(read(&b, "Secret.md"), secret);
    assert!(files_on(&env, &remote).contains(&"Secret.md".to_string()), "the remote still has it");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&b, &["rev-parse", "HEAD"]));
    assert!(!crate::git::guard::Checked::load(&b).has("Secret.md", &blob), "it went through without an approval");
}
