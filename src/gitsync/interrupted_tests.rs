//! A merge of the sync that was cut off is undone by the next sync (SYNC-124), against real `git` and a local bare remote.

use crate::git::history::Repo;
use crate::git::purge;
use crate::git::tests::{assert_no_markers, read, write, Env, STAMP};
use crate::git::TreeLock;
use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

/// Two devices with `Note.md` and `Other.md`; a changed both and pushed; b changed `Note.md` in a commit of its own (`conflict`: the same
/// note as a, else `Mine.md`) and has fetched. Returns the environment, the remote, b, and b's commit and the remote's.
pub(super) fn diverge(tag: &str, conflict: bool) -> (Env, PathBuf, PathBuf, String, String) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\ntwo\nthree\n");
    write(&a, "Other.md", "other\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, "Note.md", "one\ntwo by a\nthree\n");
    write(&a, "Other.md", "other\nby a\n");
    env.sync(&a);
    if conflict {
        write(&b, "Note.md", "one\ntwo by b\nthree\n");
    } else {
        write(&b, "Mine.md", "mine\n");
    }
    env.git(&b, &["add", "-A"]);
    env.git(&b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's change"]);
    env.git(&b, &["fetch", "-q", "origin"]);
    let (ours, theirs) = (env.git(&b, &["rev-parse", "HEAD"]), env.git(&b, &["rev-parse", "refs/remotes/origin/main"]));
    (env, remote, b, ours, theirs)
}

/// The note of the sync's merge, then git's merge, and the program ends there (`--no-commit`: the merge stops before its commit even without a conflict).
fn start_merge(env: &Env, b: &std::path::Path, ours: &str, theirs: &str, kept: &[(PathBuf, PathBuf)]) -> bool {
    super::interrupted::begin(&env.git, b, ours, theirs, kept, &[]).unwrap();
    let m = env.git.run(b, &[OsStr::new("-c"), OsStr::new("user.name=t"), OsStr::new("-c"), OsStr::new("user.email=t@example.org"), OsStr::new("merge"), OsStr::new("--no-ff"), OsStr::new("--no-commit"), OsStr::new(theirs)]).unwrap();
    assert!(b.join(".git").join("MERGE_HEAD").exists(), "the merge is going: {} {}", m.stderr, m.text());
    m.ok
}

/// [`diverge`] with a conflict, then the merge cut off: the note shows markers.
pub(super) fn cut_off(tag: &str) -> (Env, PathBuf, PathBuf) {
    let (env, remote, b, ours, theirs) = diverge(tag, true);
    assert!(!start_merge(&env, &b, &ours, &theirs, &[]), "the merge stops with a conflict");
    assert!(read(&b, "Note.md").contains("<<<<<<<"), "the note shows markers");
    (env, remote, b)
}

/// [`diverge`] without a conflict, then the merge cut off before its commit: every file merged cleanly (staged), none has markers. Only the fault tests
/// use it, and they are Unix only.
#[cfg(unix)]
pub(super) fn cut_off_clean(tag: &str) -> (Env, PathBuf, PathBuf, String) {
    let (env, remote, b, ours, theirs) = diverge(tag, false);
    assert!(start_merge(&env, &b, &ours, &theirs, &[]), "the merge has no conflict");
    (env, remote, b, ours)
}

// spec: SYNC-124
#[test]
fn a_merge_that_was_cut_off_is_undone_by_the_next_sync_and_nothing_is_lost() {
    let (env, remote, b) = cut_off("cut-off-merge");
    // the person edits a note that merged cleanly (git staged it) before the next start: `merge --abort` fails on that, a reset does not
    write(&b, "Other.md", "edited after the cut-off\n");
    // the line to undo: the `interrupted::recover` call at the start of `cycle` (without it the sync refuses: "git is in the middle of a merge")
    let r = env.sync(&b);
    assert_no_markers(&b);
    assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n", "the remote's version at its path");
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "one\ntwo by b\nthree\n", "the local one next to it");
    assert_eq!(read(&b, "Other.md"), "other\nby a\n", "the merge was done again");
    assert_eq!(read(&b, "Other (conflict 2026-11-14 1200).md"), "edited after the cut-off\n", "what the person wrote since is a copy, written before anything was undone");
    assert!(r.pushed && r.conflicts.len() >= 2, "{r:?}"); // (one more with a git that cannot say what its own merge gives: the staged text is then a copy too)
    assert_eq!(r.shelved.len(), 1, "git's marker text is reported with its path: {r:?}");
    assert!(r.shelved[0].ends_with("Note.md") && r.summary().contains("shale-recovered"), "{}", r.summary());
    assert_eq!(env.git(&b, &["status", "--porcelain"]), "");
    assert_eq!(env.git(&remote, &["rev-parse", "main"]), env.git(&b, &["rev-parse", "HEAD"]));
    let note = env.git(&b, &["rev-parse", "--git-path", "shale-merge.json"]);
    assert!(!b.join(note).exists(), "the note of the merge is gone");
    // git's own text with markers is not lost either: it is kept in the git folder, outside the vault
    let kept = b.join(".git").join("shale-recovered");
    let found: Vec<PathBuf> = walk(&kept);
    assert!(found.iter().any(|p| p.ends_with("Note.md") && fs::read_to_string(p).unwrap().contains("<<<<<<<")), "{found:?}");
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let Ok(rd) = fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        if e.file_type().unwrap().is_dir() {
            out.extend(walk(&e.path()));
        } else {
            out.push(e.path());
        }
    }
    out
}

// spec: SYNC-124
#[test]
fn a_person_s_edit_of_a_conflicted_file_after_the_cut_off_becomes_a_copy_and_a_merge_of_the_person_is_left_alone() {
    let (env, _remote, b) = cut_off("cut-off-edit");
    // the person resolved the marked note by hand, in their own words
    write(&b, "Note.md", "one\ntwo, resolved by hand\nthree\n");
    env.sync(&b);
    assert_no_markers(&b);
    let copies: Vec<String> = fs::read_dir(&b).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("Note (conflict")).collect();
    let texts: Vec<String> = copies.iter().map(|c| read(&b, c)).collect();
    assert!(texts.contains(&"one\ntwo, resolved by hand\nthree\n".to_string()), "the hand-made text is a copy: {copies:?} {texts:?}");
    assert!(texts.contains(&"one\ntwo by b\nthree\n".to_string()), "and b's own version too: {texts:?}");

    // a merge the person started in git by hand has no note and is left alone, as before (SYNC-005)
    let env2 = Env::new("cut-off-foreign");
    let remote = env2.bare();
    let a = env2.vault("a", &remote);
    write(&a, "Note.md", "one\ntwo\n");
    env2.sync(&a);
    let c = env2.vault("c", &remote);
    env2.sync(&c);
    write(&a, "Note.md", "one\na\n");
    env2.sync(&a);
    write(&c, "Note.md", "one\nc\n");
    env2.git(&c, &["add", "-A"]);
    env2.git(&c, &["-c", "user.name=c", "-c", "user.email=c@x", "commit", "-q", "-m", "c"]);
    env2.git(&c, &["fetch", "-q", "origin"]);
    let m = env2.git.run(&c, &[OsStr::new("-c"), OsStr::new("user.name=t"), OsStr::new("-c"), OsStr::new("user.email=t@example.org"), OsStr::new("merge"), OsStr::new("--no-edit"), OsStr::new("refs/remotes/origin/main")]).unwrap();
    assert!(!m.ok);
    let e = env2.try_sync(&c).unwrap_err();
    assert!(e.contains("middle of a merge"), "{e}");
    assert!(read(&c, "Note.md").contains("<<<<<<<"), "their merge is untouched");
}

// spec: SYNC-124
#[test]
fn an_old_lock_file_of_git_is_named_by_the_sync_and_a_young_one_is_no_reason_to_stop() {
    let env = Env::new("old-lock");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "x\n");
    env.sync(&a);
    let lock = a.join(".git").join("index.lock");
    fs::write(&lock, b"").unwrap();
    crate::git::ensure_idle(&env.git, &a).unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options().write(true).open(&lock).unwrap().set_modified(old).unwrap();
    // the line to undo: the lock check of `ensure_idle`
    let e = crate::git::ensure_idle(&env.git, &a).unwrap_err();
    assert!(e.contains("index.lock") && e.contains("left over"), "{e}");
    assert!(env.try_sync(&a).unwrap_err().contains("index.lock"));
    assert!(lock.exists(), "the file is never deleted by the sync");
    fs::remove_file(&lock).unwrap();
    env.sync(&a);
}

// spec: SYNC-124
#[test]
fn a_crash_while_git_wrote_the_files_before_the_merge_began_restores_the_marked_files_from_the_commit() {
    let env = Env::new("cut-off-early");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\ntwo\n");
    write(&a, "Mine.md", "mine\n");
    env.sync(&a);
    write(&a, "Note.md", "one\ntwo\nthree\n");
    env.sync(&a);
    write(&a, "Note.md", "one\ntwo\n");
    env.sync(&a);
    let head = env.git(&a, &["rev-parse", "HEAD"]);
    // the commit that comes in changed the same line: git's merge of both has markers there
    env.git(&a, &["checkout", "-q", "-b", "side", "HEAD~1"]);
    write(&a, "Note.md", "one\ntwo\nfour\n");
    env.git(&a, &["-c", "user.name=s", "-c", "user.email=s@example.com", "commit", "-q", "-am", "other"]);
    let theirs = env.git(&a, &["rev-parse", "HEAD"]);
    env.git(&a, &["checkout", "-q", "main"]);
    // the note is there, `HEAD` is the note's commit, there is no MERGE_HEAD, and a file holds git's markers
    super::interrupted::begin(&env.git, &a, &head, &theirs, &[], &[]).unwrap();
    write(&a, "Note.md", "<<<<<<< HEAD\none\n=======\ntwo\n>>>>>>> origin/main\n");
    write(&a, "Mine.md", "typed after the crash\n");
    // the line to undo: the `going.is_none() && at_ours` branch of `interrupted::recover` (without it the next commit takes the marker text as the person's)
    let r = env.sync(&a);
    assert_eq!(read(&a, "Note.md"), "one\ntwo\n", "restored from the commit");
    assert_eq!(read(&a, "Mine.md"), "typed after the crash\n", "nothing else is reset: the person goes on working");
    assert_eq!(r.shelved.len(), 1, "{r:?}");
    assert!(fs::read_to_string(&r.shelved[0]).unwrap().contains("<<<<<<<"), "the marked text is kept and reported with its path");
    assert!(!env.git(&a, &["show", "HEAD:Note.md"]).contains("<<<<<<<"));
    assert_no_markers(&a);
    assert!(!a.join(env.git(&a, &["rev-parse", "--git-path", "shale-merge.json"])).exists());
}

// spec: SYNC-124
#[test]
fn a_rebase_of_the_sync_that_was_cut_off_is_recognised_kept_and_undone() {
    let env = Env::new("cut-off-rebase");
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
    let m = env.git.run(&v, &[std::ffi::OsStr::new("rebase"), std::ffi::OsStr::new("other")]).unwrap();
    assert!(!m.ok && read(&v, "A.md").contains("<<<<<<<"), "the rebase stops with a conflict");
    fs::write(v.join(".git").join("shale-rebase.json"), format!("{{\"orig\":\"{orig}\",\"onto\":\"{onto}\"}}")).unwrap();
    let repo = Repo { git: env.git.clone(), vault: v.clone(), git_dir: None };
    let saved = purge::recover_rebase(&repo, STAMP, &TreeLock::default()).unwrap();
    assert_eq!(env.git(&v, &["rev-parse", "HEAD"]), orig);
    assert_eq!(env.git(&v, &["symbolic-ref", "--short", "HEAD"]), "main", "the branch is back");
    assert_eq!(read(&v, "A.md"), "L\n");
    assert!(!v.join(".git").join("rebase-merge").exists() && !v.join(".git").join("rebase-apply").exists());
    assert_eq!(saved.shelved.len(), 1, "the marked text is kept in the git folder: {saved:?}");
    assert_eq!(purge::recover_rebase(&repo, STAMP, &TreeLock::default()).unwrap(), Default::default(), "nothing more to do");
}

// spec: SYNC-124
#[test]
fn a_resolution_the_person_staged_with_their_own_git_is_kept_as_a_copy_before_the_reset() {
    let (env, _remote, b) = cut_off("cut-off-staged");
    // the person resolves the conflict with git by hand, `git add`s it, goes on typing, and has not committed
    write(&b, "Note.md", "one\ntwo, resolved by the person\nthree\n");
    env.git(&b, &["add", "Note.md"]);
    write(&b, "Note.md", "one\ntwo, resolved by the person, and edited further\nthree\n");
    // the line to undo: the staged text of `save_edits` counted as known (`:0:`): the reset took the resolution away
    env.sync(&b);
    let copies: Vec<String> = fs::read_dir(&b).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("Note (conflict")).collect();
    let texts: Vec<String> = copies.iter().map(|c| read(&b, c)).collect();
    assert!(texts.contains(&"one\ntwo, resolved by the person\nthree\n".to_string()), "the staged text is a copy: {texts:?}");
    assert!(texts.contains(&"one\ntwo, resolved by the person, and edited further\nthree\n".to_string()), "and so is the file's: {texts:?}");
    assert_no_markers(&b);
}

// spec: SYNC-124
#[test]
fn a_rebase_the_person_started_is_left_alone_when_a_note_of_ours_was_left_over() {
    let env = Env::new("foreign-rebase");
    let v = env.folder("vault");
    let commit = |why: &str| {
        env.git(&v, &["add", "-A"]);
        env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@example.org", "commit", "-q", "-m", why]);
        env.git(&v, &["rev-parse", "HEAD"])
    };
    env.git(&v, &["init", "--quiet"]);
    write(&v, "A.md", "1\n");
    let first = commit("c1");
    write(&v, "A.md", "L\n");
    commit("local");
    env.git(&v, &["checkout", "-q", "-b", "other", "HEAD~1"]);
    write(&v, "A.md", "R\n");
    commit("remote");
    env.git(&v, &["checkout", "-q", "main"]);
    assert!(!env.git.run(&v, &[std::ffi::OsStr::new("rebase"), std::ffi::OsStr::new("other")]).unwrap().ok);
    // a note of ours from an earlier run, naming other commits than this rebase's
    fs::write(v.join(".git").join("shale-rebase.json"), format!("{{\"orig\":\"{first}\",\"onto\":\"{first}\"}}")).unwrap();
    let repo = Repo { git: env.git.clone(), vault: v.clone(), git_dir: None };
    // the line to undo: the `onto` and `orig-head` comparison in `recover_rebase`
    assert_eq!(purge::recover_rebase(&repo, STAMP, &TreeLock::default()).unwrap(), Default::default());
    assert!(v.join(".git").join("rebase-merge").exists() || v.join(".git").join("rebase-apply").exists(), "the person's rebase goes on");
    assert!(read(&v, "A.md").contains("<<<<<<<"), "its files are untouched");
    assert!(!v.join(".git").join("shale-rebase.json").exists(), "the stale note is gone");
}

// spec: SYNC-124
#[test]
fn the_text_on_disk_and_the_staged_text_of_one_file_that_both_hold_markers_are_both_kept_in_the_git_folder() {
    let (env, _remote, b) = cut_off("cut-off-two-marked");
    let (staged, typed) = ("<<<<<<< mine\nstaged\n=======\nx\n>>>>>>> theirs\n", "<<<<<<< mine\nstaged, typed on\n=======\nx\n>>>>>>> theirs\n");
    write(&b, "Note.md", staged);
    env.git(&b, &["add", "Note.md"]);
    write(&b, "Note.md", typed);
    let r = env.sync(&b);
    // the line to undo: the numbered name in `shelve` (with `write_atomic` the second text replaces the first)
    assert_eq!(r.shelved.len(), 2, "{r:?}");
    let mut texts: Vec<String> = r.shelved.iter().map(|p| fs::read_to_string(p).unwrap()).collect();
    texts.sort();
    assert!(texts.contains(&staged.to_string()) && texts.contains(&typed.to_string()), "{texts:?}");
    assert_no_markers(&b);
}
