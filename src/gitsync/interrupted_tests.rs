//! A merge of the sync that was cut off is undone by the next sync (SYNC-124), against real `git` and a local bare remote.

use crate::git::tests::{assert_no_markers, read, write, Env};
use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;

/// Two devices with `Note.md` and `Other.md`; both changed the note, a pushed; b has fetched and started the merge as
/// the sync does (the note of the sync's own first, then git's merge) and the program ended there.
fn cut_off(tag: &str) -> (Env, PathBuf, PathBuf) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\ntwo\nthree\n");
    write(&a, "Other.md", "other\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, "Note.md", "one\ntwo by a\nthree\n");
    env.sync(&a);
    write(&b, "Note.md", "one\ntwo by b\nthree\n");
    env.git(&b, &["add", "-A"]);
    env.git(&b, &["-c", "user.name=b", "-c", "user.email=b@x", "commit", "-q", "-m", "b's change"]);
    env.git(&b, &["fetch", "-q", "origin"]);
    let (ours, theirs) = (env.git(&b, &["rev-parse", "HEAD"]), env.git(&b, &["rev-parse", "refs/remotes/origin/main"]));
    super::interrupted::begin(&env.git, &b, &ours, &theirs).unwrap();
    let m = env.git.run(&b, &[OsStr::new("merge"), OsStr::new("--no-ff"), OsStr::new("--no-edit"), OsStr::new(&theirs)]).unwrap();
    assert!(!m.ok, "the merge stops with a conflict");
    assert!(read(&b, "Note.md").contains("<<<<<<<"), "the note shows markers");
    (env, remote, b)
}

// spec: SYNC-124
#[test]
fn a_merge_that_was_cut_off_is_undone_by_the_next_sync_and_nothing_is_lost() {
    let (env, remote, b) = cut_off("cut-off-merge");
    // the person edits another note before the next start
    write(&b, "Other.md", "edited after the cut-off\n");
    // the line to undo: the `interrupted::recover` call at the start of `cycle` (without it the sync refuses: "git is in the middle of a merge")
    let r = env.sync(&b);
    assert_no_markers(&b);
    assert_eq!(read(&b, "Note.md"), "one\ntwo by a\nthree\n", "the remote's version at its path");
    assert_eq!(read(&b, "Note (conflict 2026-11-14 1200).md"), "one\ntwo by b\nthree\n", "the local one next to it");
    assert_eq!(read(&b, "Other.md"), "edited after the cut-off\n", "what the person wrote since is kept");
    assert!(r.pushed && r.conflicts.len() == 1, "{r:?}");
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
    let m = env2.git.run(&c, &[OsStr::new("merge"), OsStr::new("--no-edit"), OsStr::new("refs/remotes/origin/main")]).unwrap();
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
