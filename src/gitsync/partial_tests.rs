//! A pull that cannot write every file (SYNC-200, #1582): against real `git`, a local bare remote and a second device. The write is made to fail by a filter that
//! refuses a text with `POISON` in it (it works as root too, where a folder's permissions refuse nothing).

use crate::git::history::{self, Repo, Request};
use crate::git::tests::{read, write, Env};
use crate::git::TreeLock;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

const NAMES: [&str; 3] = ["a.md", "m.md", "z.md"];
const FAIL: &str = r#"d=$(cat); case "$d" in *POISON*) exit 1;; esac; printf '%s\n' "$d""#;

type GitEnv = Vec<(OsString, OsString)>;

/// The git of `env` with a smudge filter `smudge` for every note; what it returns takes it away again ([`unfilter`]).
fn filter(env: &mut Env, b: &Path, smudge: &str) -> GitEnv {
    let before = env.git.env.clone();
    let info = b.join(".git").join("info");
    std::fs::create_dir_all(&info).unwrap();
    std::fs::write(info.join("attributes"), "*.md filter=lfs\n").unwrap();
    let count = before.iter().rev().find(|(k, _)| k == "GIT_CONFIG_COUNT").and_then(|(_, v)| v.to_string_lossy().parse::<usize>().ok()).unwrap_or(0);
    let pairs = [("filter.lfs.smudge", smudge), ("filter.lfs.clean", "cat"), ("filter.lfs.required", "true")];
    for (i, (key, value)) in pairs.iter().enumerate() {
        env.git.env.push((format!("GIT_CONFIG_KEY_{}", count + i).into(), (*key).into()));
        env.git.env.push((format!("GIT_CONFIG_VALUE_{}", count + i).into(), (*value).into()));
    }
    env.git.env.push(("GIT_CONFIG_COUNT".into(), (count + pairs.len()).to_string().into()));
    before
}

fn unfilter(env: &mut Env, b: &Path, before: GitEnv) {
    env.git.env = before;
    std::fs::remove_file(b.join(".git").join("info").join("attributes")).unwrap();
}

struct Two {
    env: Env,
    a: PathBuf,
    b: PathBuf,
}

/// Device a changed `a.md`, `m.md` and `z.md`, added `new.md` and deleted `del.md`; the text of `poisoned` has `POISON`. With `own`, b has a change of its own,
/// so that b's pull is a merge, not a fast-forward.
fn two(tag: &str, poisoned: &str, own: bool) -> Two {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    for n in NAMES.iter().chain(&["del.md"]) {
        write(&a, n, "old\n");
    }
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    for n in NAMES {
        write(&a, n, if n == poisoned { "new POISON\n" } else { "new\n" });
    }
    write(&a, "new.md", "added\n");
    std::fs::remove_file(a.join("del.md")).unwrap();
    env.sync(&a);
    if own {
        write(&b, "mine.md", "mine\n");
    }
    Two { env, a, b }
}

fn note(t: &Two) -> bool {
    t.b.join(".git").join("shale-merge.json").exists()
}

fn head_has(t: &Two, name: &str) -> String {
    t.env.git(&t.b, &["show", &format!("HEAD:{name}")])
}

/// Nothing is committed that b did not write: every file of b is what it was, and the history has no deletion.
fn assert_untouched(t: &Two) {
    for n in NAMES.iter().chain(&["del.md"]) {
        assert_eq!(read(&t.b, n), "old\n", "{n}");
    }
    assert!(!t.b.join("new.md").exists(), "new.md is gone again");
    assert_eq!(t.env.git(&t.b, &["log", "--diff-filter=D", "--name-only", "--format=", "HEAD"]), "");
    assert!(!note(t), "the note of the pull is gone once the files are right");
    assert_eq!(t.env.git(&t.b, &["status", "--porcelain"]), "");
}

/// Both devices sync and hold the same notes, `deleted` of b excepted.
fn assert_all_arrive(t: &Two, gone: &[&str]) {
    t.env.sync(&t.b);
    t.env.sync(&t.a);
    for n in NAMES.iter().chain(&["new.md"]) {
        if gone.contains(n) {
            assert!(!t.a.join(n).exists() && !t.b.join(n).exists(), "{n} stays deleted");
        } else {
            assert_eq!(read(&t.a, n), read(&t.b, n), "{n}");
        }
    }
    assert!(!t.a.join("del.md").exists() && !t.b.join("del.md").exists());
}

fn fails_at_each_file(tag: &str, own: bool) {
    for poisoned in NAMES {
        let mut t = two(&format!("{tag}-{}", &poisoned[..1]), poisoned, own);
        let plain = filter(&mut t.env, &t.b, FAIL);
        let why = t.env.try_sync(&t.b).expect_err("the pull cannot write every file");
        assert!(why.contains("smudge") || why.contains("filter"), "{why}");
        assert_untouched(&t);
        // again, and again: still nothing is lost and nothing is committed
        assert!(t.env.try_sync(&t.b).is_err());
        assert_untouched(&t);
        unfilter(&mut t.env, &t.b, plain);
        assert_all_arrive(&t, &[]);
        assert_eq!(read(&t.b, poisoned), "new POISON\n");
    }
}

// spec: SYNC-200
#[test]
fn sync_200_a_fast_forward_that_fails_at_the_first_a_middle_or_the_last_file_is_put_back_and_commits_no_deletion() {
    fails_at_each_file("partial-ff", false);
}

// spec: SYNC-200
#[test]
fn sync_200_a_merge_that_fails_at_the_first_a_middle_or_the_last_file_is_put_back_and_commits_no_deletion() {
    fails_at_each_file("partial-merge", true);
}

/// b has `m.md` with `POISON` in its own `HEAD` too, so git removes it and nothing can write it, neither the pull nor the way back.
fn stuck(tag: &str) -> (Two, GitEnv) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    for n in NAMES.iter().chain(&["del.md"]) {
        write(&a, n, if *n == "m.md" { "old POISON\n" } else { "old\n" });
    }
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    for n in NAMES {
        write(&a, n, if n == "m.md" { "new POISON\n" } else { "new\n" });
    }
    write(&a, "new.md", "added\n");
    std::fs::remove_file(a.join("del.md")).unwrap();
    env.sync(&a);
    let mut t = Two { env, a, b };
    let plain = filter(&mut t.env, &t.b, FAIL);
    (t, plain)
}

// spec: SYNC-200
#[test]
fn sync_200_a_file_that_git_removed_and_cannot_write_back_stops_every_commit_until_it_can() {
    let (mut t, plain) = stuck("partial-stuck");
    let why = t.env.try_sync(&t.b).expect_err("the pull fails");
    assert!(why.contains("m.md") && why.contains("could not be put back"), "{why}");
    assert!(!t.b.join("m.md").exists() && note(&t));
    let head = t.env.git(&t.b, &["rev-parse", "HEAD"]);
    let remote_tip = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
    // the history snapshot of a saved note does not commit either
    write(&t.b, "a.md", "typed in between\n");
    let repo = Repo { git: t.env.git.clone(), vault: t.b.clone(), git_dir: None };
    let request = Request::new(history::Reason::Save, vec![PathBuf::from("a.md")]);
    let done = history::snapshot(&repo, &t.env.opts("b"), &request, &TreeLock::default(), Duration::from_secs(1)).unwrap();
    assert!(matches!(done, history::Outcome::Busy(_)), "{done:?}");
    // the person deletes a note that had been put back
    std::fs::remove_file(t.b.join("z.md")).unwrap();
    for _ in 0..3 {
        assert!(t.env.try_sync(&t.b).is_err());
        assert_eq!(t.env.git(&t.b, &["rev-parse", "HEAD"]), head, "nothing is committed");
        assert_eq!(t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]), remote_tip, "nothing is pushed");
        assert!(!t.b.join("z.md").exists(), "the person's deletion is not undone");
    }
    unfilter(&mut t.env, &t.b, plain);
    // the person's edit stays, their deletion stays (z.md was changed by a: a conflict keeps a's text), and m.md is back with everything
    t.env.sync(&t.b);
    t.env.sync(&t.a);
    assert_eq!(read(&t.a, "m.md"), "new POISON\n");
    assert_eq!(read(&t.a, "new.md"), "added\n");
    let all: String = std::fs::read_dir(&t.a).unwrap().filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok()).collect();
    assert!(all.contains("typed in between"), "{all}");
    assert_eq!(read(&t.a, "m.md"), read(&t.b, "m.md"));
}

// spec: SYNC-200
#[test]
fn sync_200_a_pull_that_shale_did_not_live_to_see_is_put_right_by_the_next_sync_and_an_edit_in_between_is_kept() {
    let mut t = two("partial-note", "m.md", false);
    t.env.git(&t.b, &["fetch", "-q", "origin"]);
    let ours = t.env.git(&t.b, &["rev-parse", "HEAD"]);
    let theirs = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
    let plain = filter(&mut t.env, &t.b, FAIL);
    super::interrupted::begin(&t.env.git, &t.b, &ours, &theirs, &[], &[]).unwrap();
    let m = t.env.git.run(&t.b, &["merge", "--ff-only", "--quiet", &theirs].map(std::ffi::OsStr::new)).unwrap();
    assert!(!m.ok && !t.b.join("m.md").exists(), "git removed it: {}", m.stderr);
    unfilter(&mut t.env, &t.b, plain);
    // the person works on: an edit of a note git had written
    write(&t.b, "a.md", "edited by the person\n");
    let r = t.env.sync(&t.b);
    assert_eq!(read(&t.b, "m.md"), "new POISON\n", "put back and then pulled: {r:?}");
    assert_eq!(t.env.git(&t.b, &["log", "--diff-filter=D", "--name-only", "--format=", "HEAD"]), "del.md", "only the deletion that a made");
    t.env.sync(&t.a);
    let all: String = std::fs::read_dir(&t.a).unwrap().filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok()).collect();
    assert!(all.contains("edited by the person"), "{all}");
    assert_eq!(read(&t.a, "m.md"), "new POISON\n");
    assert_eq!(head_has(&t, "z.md"), "new");
}

// spec: SYNC-200
#[cfg(unix)]
#[test]
fn sync_200_git_ended_in_the_middle_of_writing_leaves_no_deletion() {
    let mut t = two("partial-kill", "m.md", false);
    let plain = filter(&mut t.env, &t.b, r#"d=$(cat); case "$d" in *POISON*) kill -9 $PPID;; esac; printf '%s\n' "$d""#);
    assert!(t.env.try_sync(&t.b).is_err());
    assert_eq!(read(&t.b, "m.md"), "old\n", "put back at once");
    assert_eq!(t.env.git(&t.b, &["log", "--diff-filter=D", "--name-only", "--format=", "HEAD"]), "");
    unfilter(&mut t.env, &t.b, plain);
    // the lock file that the killed git left is the person's to delete
    let _ = std::fs::remove_file(t.b.join(".git").join("index.lock"));
    assert_all_arrive(&t, &[]);
    assert_eq!(read(&t.a, "m.md"), "new POISON\n");
}

// spec: SYNC-200
#[test]
fn sync_200_a_reset_of_a_rewrite_that_cannot_write_every_file_is_put_right_before_anything_is_committed() {
    let mut t = two("partial-reset", "m.md", false);
    t.env.git(&t.b, &["fetch", "-q", "origin"]);
    let theirs = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
    let plain = filter(&mut t.env, &t.b, FAIL);
    let repo = Repo { git: t.env.git.clone(), vault: t.b.clone(), git_dir: None };
    crate::git::purge::note_a_reset(&repo, &theirs).unwrap();
    let m = t.env.git.run(&t.b, &["reset", "--hard", "--quiet", &theirs].map(std::ffi::OsStr::new)).unwrap();
    assert!(!m.ok && !t.b.join("m.md").exists(), "git removed it: {}", m.stderr);
    assert!(crate::git::ensure_idle(&t.env.git, &t.b).unwrap_err().contains("did not finish"));
    crate::git::purge::recover_rebase(&repo, "2026-11-14 1200", &TreeLock::default()).unwrap();
    unfilter(&mut t.env, &t.b, plain);
    assert_untouched(&t);
    assert_all_arrive(&t, &[]);
}
