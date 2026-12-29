//! A pull that cannot write every file (SYNC-200, #1582): against real `git`, a local bare remote and a second device. The write is made to fail by a filter that
//! refuses a text with `POISON` in it (it works as root too, where a folder's permissions refuse nothing).

use crate::git::history::{self, snapshot, Outcome, Reason, Repo, Request};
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
// (not on macOS: its sandbox lets the filter signal only itself, so it cannot end git)
#[cfg(all(unix, not(target_os = "macos")))]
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

/// `b` with a pull that is noted and was not finished: `a` sent changes of `NAMES`, and `mine` were written and committed on `b` only.
fn noted(tag: &str, mine: &[&str]) -> (Two, String) {
    let t = two(tag, "none", false);
    for n in mine {
        write(&t.b, n, "mine\nand more of mine\n");
    }
    t.env.git(&t.b, &["add", "-A"]);
    if !mine.is_empty() {
        t.env.git(&t.b, &["-c", "user.name=b", "-c", "user.email=b@example.com", "commit", "-q", "-m", "mine"]);
    }
    t.env.git(&t.b, &["fetch", "-q", "origin"]);
    let ours = t.env.git(&t.b, &["rev-parse", "HEAD"]);
    let theirs = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
    super::interrupted::begin(&t.env.git, &t.b, &ours, &theirs, &[], &[]).unwrap();
    (t, theirs)
}

// spec: SYNC-200
#[test]
fn sync_200_a_note_the_pull_does_not_write_keeps_what_the_person_cut_off_or_emptied() {
    let t = two("partial-own", "none", false);
    write(&t.b, "mine.md", "mine\nand more of mine\n");
    write(&t.b, "own.md", "own\n");
    write(&t.b, "a.md", "old\nand more of mine\n");
    for n in NAMES.iter().skip(1) {
        write(&t.a, n, "newer\n");
    }
    write(&t.a, "a.md", "old\n");
    t.env.sync(&t.a);
    t.env.git(&t.b, &["add", "-A"]);
    t.env.git(&t.b, &["-c", "user.name=b", "-c", "user.email=b@example.com", "commit", "-q", "-m", "mine"]);
    t.env.git(&t.b, &["fetch", "-q", "origin"]);
    let ours = t.env.git(&t.b, &["rev-parse", "HEAD"]);
    let theirs = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
    super::interrupted::begin(&t.env.git, &t.b, &ours, &theirs, &[], &[]).unwrap();
    // after the crash the person cuts the end off their notes and empties one
    write(&t.b, "mine.md", "mine\n");
    write(&t.b, "own.md", "");
    write(&t.b, "a.md", "old\n");
    t.env.sync(&t.b);
    assert_eq!((read(&t.b, "mine.md"), read(&t.b, "own.md"), read(&t.b, "a.md")), ("mine\n".into(), String::new(), "old\n".into()));
}

const ABOUT_CONFLICTS: &str = "How git marks a conflict:\n<<<<<<< ours\nmine\n=======\ntheirs\n>>>>>>> theirs\n";

// spec: SYNC-200
#[test]
fn sync_200_a_note_about_conflict_markers_typed_after_the_cut_off_stays() {
    let (t, _) = noted("partial-markers", &[]);
    // the incoming `m.md` merges cleanly: git wrote no marker there
    write(&t.b, "m.md", ABOUT_CONFLICTS);
    let r = t.env.try_sync(&t.b);
    let now = read(&t.b, "m.md");
    let kept: Vec<_> = std::fs::read_dir(&t.b).unwrap().filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok()).collect();
    assert!(now.contains("How git marks") || kept.iter().any(|k| k.contains("How git marks")), "{now} {r:?}");
    assert!(!t.b.join(".git").join("shale-recovered").exists(), "nothing was taken away: {r:?}");
}

// spec: SYNC-200
#[test]
fn sync_200_a_fast_forward_and_a_reset_leave_a_text_with_markers_alone() {
    for reset in [false, true] {
        let t = two("partial-exact", "none", false);
        t.env.git(&t.b, &["fetch", "-q", "origin"]);
        let ours = t.env.git(&t.b, &["rev-parse", "HEAD"]);
        let theirs = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
        let repo = Repo { git: t.env.git.clone(), vault: t.b.clone(), git_dir: None };
        if reset {
            crate::git::purge::note_a_reset(&repo, &theirs).unwrap();
        } else {
            super::interrupted::begin_ff(&t.env.git, &t.b, &ours, &theirs, &[]).unwrap();
        }
        write(&t.b, "m.md", ABOUT_CONFLICTS);
        let held = TreeLock::default();
        let saved = super::interrupted::put_right_left_over(&held.hold(), &t.env.git, &t.b, "2026-11-14 1200").unwrap();
        assert_eq!((read(&t.b, "m.md"), saved.shelved.len()), (ABOUT_CONFLICTS.into(), 0), "reset: {reset}");
    }
}

// spec: SYNC-200
#[test]
fn sync_200_the_person_is_told_where_a_cut_off_rebase_s_marked_text_went() {
    let t = two("partial-told", "none", false);
    write(&t.b, "m.md", "mine\n");
    t.env.git(&t.b, &["-c", "user.name=b", "-c", "user.email=b@example.com", "commit", "-q", "-am", "mine"]);
    t.env.git(&t.b, &["fetch", "-q", "origin"]);
    let theirs = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
    let repo = Repo { git: t.env.git.clone(), vault: t.b.clone(), git_dir: None };
    crate::git::purge::note_a_rebase(&repo, &theirs).unwrap();
    write(&t.b, "m.md", ABOUT_CONFLICTS);
    let saved = crate::git::purge::recover_rebase(&repo, "2026-11-14 1200", &TreeLock::default()).unwrap();
    assert_eq!(read(&t.b, "m.md"), "mine\n");
    assert_eq!(saved.shelved.len(), 1);
    assert_eq!(std::fs::read_to_string(&saved.shelved[0]).unwrap(), ABOUT_CONFLICTS);
}

// spec: SYNC-200
#[test]
fn sync_200_a_submodule_is_left_alone_and_does_not_keep_the_note() {
    let t = two("partial-sub", "none", false);
    let commit = |env: &Env, dir: &std::path::Path, text: &str| {
        write(dir, "inner.md", text);
        env.git(dir, &["add", "-A"]);
        env.git(dir, &["-c", "user.name=s", "-c", "user.email=s@example.com", "commit", "-q", "-m", "inner"]);
    };
    let sub = t.a.join("sub");
    std::fs::create_dir_all(&sub).unwrap();
    t.env.git(&sub, &["init", "-q"]);
    commit(&t.env, &sub, "one\n");
    t.env.sync(&t.a);
    t.env.sync(&t.b);
    commit(&t.env, &sub, "two\n");
    t.env.sync(&t.a);
    t.env.git(&t.b, &["fetch", "-q", "origin"]);
    let ours = t.env.git(&t.b, &["rev-parse", "HEAD"]);
    let theirs = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
    // the person's folder, with a file of its own; then a second computer where the folder is gone
    for there in [true, false] {
        super::interrupted::begin_ff(&t.env.git, &t.b, &ours, &theirs, &[]).unwrap();
        if there {
            write(&t.b, "sub/kept.md", "kept\n");
        } else {
            std::fs::remove_dir_all(t.b.join("sub")).unwrap();
        }
        let held = TreeLock::default();
        super::interrupted::put_right_left_over(&held.hold(), &t.env.git, &t.b, "2026-11-14 1200").unwrap();
        assert!(!note(&t), "the note is gone, folder there: {there}");
        assert_eq!(t.b.join("sub").join("kept.md").exists(), there);
    }
}

// spec: SYNC-200
#[test]
fn sync_200_with_sync_off_the_history_snapshot_puts_the_files_right_and_records_no_deletion() {
    let (t, theirs) = noted("partial-off", &[]);
    // git removed two files of the pull and the program ended: nothing syncs from here on
    std::fs::remove_file(t.b.join("m.md")).unwrap();
    std::fs::remove_file(t.b.join("z.md")).unwrap();
    write(&t.b, "typed.md", "typed\n");
    let repo = Repo { git: t.env.git.clone(), vault: t.b.clone(), git_dir: None };
    let req = Request::new(Reason::Save, vec![std::path::PathBuf::from("typed.md")]);
    let out = snapshot(&repo, &t.env.opts("b"), &req, &TreeLock::default(), std::time::Duration::from_secs(5)).unwrap();
    assert!(matches!(out, Outcome::Committed(_)), "{out:?} ({theirs})");
    assert_eq!((read(&t.b, "m.md"), read(&t.b, "z.md")), ("old\n".into(), "old\n".into()));
    assert_eq!(t.env.git(&t.b, &["log", "--diff-filter=D", "--name-only", "--format=", "HEAD"]), "");
    assert!(!note(&t));
}

// spec: SYNC-200, DATA-003
#[test]
fn sync_200_a_file_saved_while_an_added_one_is_taken_back_stays() {
    let t = two("partial-gap", "none", false);
    t.env.git(&t.b, &["fetch", "-q", "origin"]);
    let ours = t.env.git(&t.b, &["rev-parse", "HEAD"]);
    let theirs = t.env.git(&t.b, &["rev-parse", "refs/remotes/origin/main"]);
    super::interrupted::begin_ff(&t.env.git, &t.b, &ours, &theirs, &[]).unwrap();
    // git wrote the added file; another program saves it just as it is taken away again
    write(&t.b, "new.md", "added\n");
    let p = t.b.join("new.md");
    let armed = shale_fsio::fault::arm(shale_fsio::fault::Step::Rename, 0, shale_fsio::fault::Fault::Run(Box::new(move || std::fs::write(p, "typed\n").unwrap())));
    let held = TreeLock::default();
    super::interrupted::put_right_left_over(&held.hold(), &t.env.git, &t.b, "2026-11-14 1200").unwrap();
    drop(armed);
    assert_eq!(read(&t.b, "new.md"), "typed\n");
}

/// `a` sends a note under `name`, a name `b` cannot write; `b` syncs, syncs again and keeps a history version. Nothing of `b` may be committed as deleted.
/// `says` is what the message of the sync holds.
fn a_refused_name(tag: &str, name: &str, own: bool, says: &str) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "kept.md", "old\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    // (made in the index alone: this disk may refuse the name too)
    write(&a, "kept.md", "new\n");
    env.git(&a, &["add", "kept.md"]);
    let blob = env.git(&a, &["rev-parse", ":kept.md"]);
    env.git(&a, &["-c", "core.protectNTFS=false", "update-index", "--add", "--cacheinfo", &format!("100644,{blob},{name}")]);
    env.git(&a, &["-c", "core.protectNTFS=false", "-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-q", "-m", "refused"]);
    env.git(&a, &["push", "-q", "origin", "HEAD:main"]);
    let sent = env.git(&a, &["rev-parse", "HEAD"]);
    if own {
        write(&b, "mine.md", "mine\n");
    }
    for round in 0..2 {
        let why = format!("{:?}", env.try_sync(&b).expect_err("the sync says that it could not"));
        assert!(why.contains(says), "round {round}: {why}");
        assert_eq!(read(&b, "kept.md"), "old\n", "round {round}");
    }
    write(&b, "typed.md", "typed\n");
    let repo = Repo { git: env.git.clone(), vault: b.clone(), git_dir: None };
    let req = Request::new(Reason::Save, vec![PathBuf::from("typed.md")]);
    let out = snapshot(&repo, &env.opts("b"), &req, &TreeLock::default(), Duration::from_secs(5)).unwrap();
    assert!(matches!(out, Outcome::Committed(_)), "{out:?}");
    assert_eq!(env.git(&b, &["log", "--diff-filter=D", "--name-only", "--format=", "HEAD"]), "");
    assert!(!b.join(".git").join("shale-merge.json").exists());
    assert_eq!(env.git(&b, &["ls-remote", "origin", "refs/heads/main"]).split_whitespace().next(), Some(sent.as_str()), "nothing of b reaches the other devices");
}

// spec: SYNC-200
#[test]
fn sync_200_a_name_git_refuses_is_never_seen_as_a_deletion() {
    // `git~1` is refused by git's own check (core.protectNTFS), on every system, before a file is written
    a_refused_name("refused-git-ff", "git~1", false, "invalid path");
    a_refused_name("refused-git-merge", "git~1", true, "invalid path");
}

// spec: SYNC-200
#[test]
fn sync_200_a_name_the_disk_refuses_is_never_seen_as_a_deletion() {
    // longer than a file name may be: git finds it out only while it writes the files
    let long = format!("{}.md", "n".repeat(300));
    a_refused_name("refused-disk-ff", &long, false, &long[..40]);
    a_refused_name("refused-disk-merge", &long, true, &long[..40]);
}

// spec: SYNC-202
#[cfg(unix)]
#[test]
fn sync_202_the_sender_is_warned_once_and_the_file_is_still_sent() {
    let env = Env::new("unportable-sent");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "kept.md", "old\n");
    env.sync(&a);
    write(&a, "a: b.md", "made by another program\n");
    let sent = env.sync(&a);
    assert_eq!(sent.unportable, vec![PathBuf::from("a: b.md")]);
    assert!(sent.pushed && sent.summary().contains("a: b.md") && sent.summary().contains("not allowed on Windows"), "{}", sent.summary());
    write(&a, "a: b.md", "changed\n");
    assert_eq!(env.sync(&a).unportable, Vec::<PathBuf>::new(), "the remote has it already");
}

// spec: SYNC-202, SYNC-200
#[test]
fn sync_202_the_receiver_is_told_which_file_and_a_rename_on_the_other_device_ends_it() {
    let env = Env::new("unportable-received");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "kept.md", "old\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    let blob = env.git(&a, &["rev-parse", "HEAD:kept.md"]);
    let commit = |args: &[&str]| {
        env.git(&a, &[&["-c", "core.protectNTFS=false", "update-index"], args].concat());
        env.git(&a, &["-c", "core.protectNTFS=false", "-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-q", "-m", "x"]);
        env.git(&a, &["push", "-q", "origin", "HEAD:main"]);
    };
    commit(&["--add", "--cacheinfo", &format!("100644,{blob},git~1")]);
    let failure = env.try_sync(&b).expect_err("git refuses the name");
    let told = super::names::explain(&failure).unwrap_or_else(|| panic!("no explanation for {failure}"));
    assert!(told.contains("git~1") && told.contains("Rename it on the computer that has it"), "{told}");

    commit(&["--force-remove", "git~1"]);
    commit(&["--add", "--cacheinfo", &format!("100644,{blob},fine.md")]);
    env.sync(&b);
    assert_eq!(read(&b, "fine.md"), "old\n");
}

// spec: SYNC-202
#[test]
fn sync_202_a_name_the_disk_refuses_is_explained_with_gits_own_text() {
    let env = Env::new("unportable-long");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "kept.md", "old\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    env.sync(&b);
    let long = format!("{}.md", "n".repeat(300));
    let blob = env.git(&a, &["rev-parse", "HEAD:kept.md"]);
    env.git(&a, &["update-index", "--add", "--cacheinfo", &format!("100644,{blob},{long}")]);
    env.git(&a, &["-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "-q", "-m", "long"]);
    env.git(&a, &["push", "-q", "origin", "HEAD:main"]);
    let failure = env.try_sync(&b).expect_err("the disk refuses the name");
    assert_eq!(super::names::refused(&failure), vec![(long, true)], "{failure}");
}

// spec: SYNC-204
#[test]
fn sync_204_a_name_of_gits_own_folder_from_another_device_is_refused_before_it_is_looked_at() {
    for own in [false, true] {
        let env = Env::new(if own { "gitname-merge" } else { "gitname-ff" });
        let remote = env.bare();
        let a = env.vault("a", &remote);
        write(&a, "kept.md", "old\n");
        env.sync(&a);
        let b = env.vault("b", &remote);
        env.sync(&b);
        if own {
            write(&b, "mine.md", "mine\n");
        }
        // git's own commands do not make such a tree: its bytes are written as they are, entries in git's order
        let blob = env.git(&a, &["rev-parse", "HEAD:kept.md"]);
        let id: Vec<u8> = (0..blob.len()).step_by(2).map(|i| u8::from_str_radix(&blob[i..i + 2], 16).unwrap()).collect();
        let mut tree = Vec::new();
        for name in [".git", "kept.md"] {
            tree.extend(format!("100644 {name}\0").into_bytes());
            tree.extend(&id);
        }
        std::fs::write(a.join(".git").join("made-tree"), tree).unwrap();
        let file = a.join(".git").join("made-tree");
        let tree = env.git(&a, &["hash-object", "-t", "tree", "--literally", "-w", file.to_str().unwrap()]);
        let commit = env.git(&a, &["-c", "user.name=a", "-c", "user.email=a@example.com", "commit-tree", &tree, "-p", "HEAD", "-m", "x"]);
        env.git(&a, &["push", "-q", "origin", &format!("{commit}:refs/heads/main")]);

        let why = env.try_sync(&b).expect_err("the name is refused");
        assert!(why.contains("error: invalid path '.git'"), "{why}");
        let mut there: Vec<String> = std::fs::read_dir(&b).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        there.sort();
        let expected: &[&str] = if own { &[".git", ".gitattributes", ".gitignore", "kept.md", "mine.md"] } else { &[".git", ".gitattributes", ".gitignore", "kept.md"] };
        assert!(there.iter().all(|n| expected.contains(&n.as_str())), "nothing was made in the vault: {there:?}");
        assert_eq!(read(&b, "kept.md"), "old\n");
    }
}
