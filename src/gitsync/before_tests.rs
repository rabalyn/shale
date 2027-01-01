//! The note of the tip this device last finished taking in (SEC-033, CHAT-449, SYNC-128): when it is kept, written, moved on and ignored.

use crate::git::taken_in::{before, moved_on};
use crate::git::tests::{read, write, Env};
use shale_fsio::fault::{self, Fault, Step};
use std::fs;
use std::path::{Path, PathBuf};

/// A vault with a remote and one synced commit; the tip it has now.
fn synced(tag: &str) -> (Env, PathBuf, PathBuf, String) {
    let env = Env::new(tag);
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    env.sync(&a);
    let tip = env.git(&a, &["rev-parse", "refs/remotes/origin/main"]);
    (env, remote, a, tip)
}

fn note(a: &Path) -> PathBuf {
    a.join(".git").join("shale-before.json")
}

fn read_note(a: &Path) -> String {
    fs::read_to_string(note(a)).unwrap()
}

/// The tip the note names (None: the note says "none", or there is no note).
fn tip_of_note(a: &Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(&read_note(a)).ok()?;
    v["tip"].as_str().map(str::to_string)
}

// spec: SEC-033, SYNC-128
#[test]
fn the_note_is_moved_on_by_every_sync_and_by_a_push_and_a_fetch_by_hand_does_not_move_it() {
    let (env, remote, a, tip) = synced("before-moves");
    assert_eq!(tip_of_note(&a), Some(tip.clone()), "the first push moved the note on from \"none\" to the pushed tip, and the sync left it");
    // another device pushes; a `git fetch` by hand moves the remote-tracking branch and not the note
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&b, "New.md", "n\n");
    env.sync(&b);
    env.git(&a, &["fetch", "-q", "origin"]);
    let newer = env.git(&a, &["rev-parse", "refs/remotes/origin/main"]);
    assert_ne!(newer, tip);
    // (the line to undo: the note's tip is used, not the tip of the moment)
    assert_eq!(before(&env.git, &a, "main", Some(&newer)).unwrap(), Some(tip.clone()));
    assert_eq!(tip_of_note(&a), Some(tip));
    // the sync takes it in, and the note moves on
    env.sync(&a);
    assert_eq!(read(&a, "New.md"), "n\n");
    assert_eq!(tip_of_note(&a), Some(env.git(&a, &["rev-parse", "HEAD"])));
    assert_eq!(tip_of_note(&a), Some(newer));
}

// spec: SEC-033, SYNC-128
#[test]
fn no_tip_is_a_tip_too_and_the_address_is_stored_without_its_password() {
    let env = Env::new("before-none");
    let remote = env.bare();
    let c = env.vault("c", &remote);
    // a device that has none: the note says so, and a later try still has none
    assert_eq!(before(&env.git, &c, "main", None).unwrap(), None);
    assert_eq!(before(&env.git, &c, "main", Some("0123456789abcdef0123456789abcdef01234567")).unwrap(), None);
    // the address of the remote may hold a password or a token: the note holds it hidden
    env.git(&c, &["remote", "set-url", "origin", "https://me:secret@example.org/r.git"]);
    fs::remove_file(note(&c)).unwrap();
    assert_eq!(before(&env.git, &c, "main", None).unwrap(), None);
    let text = read_note(&c);
    assert!(!text.contains("secret") && text.contains("***"), "{text}");
    // (the line to undo: `hide_passwords` in `key`) and it still fits the same address
    assert_eq!(before(&env.git, &c, "main", Some("0123456789abcdef0123456789abcdef01234567")).unwrap(), None);
}

// spec: SEC-033, SYNC-128
#[test]
fn a_note_for_another_remote_or_branch_or_an_unreadable_or_dangling_one_is_never_believed() {
    let (env, _remote, a, tip) = synced("before-ignored");
    let now = tip.clone();
    assert_eq!(before(&env.git, &a, "main", Some(&tip)).unwrap(), Some(tip.clone()));
    // another branch: the tip of the moment, and the note is made new for it
    assert_eq!(before(&env.git, &a, "other", Some(&now)).unwrap(), Some(now.clone()));
    assert!(read_note(&a).contains("\"other\""));
    // another remote
    let other_remote = env.folder("other.git");
    env.git(&a, &["remote", "set-url", "origin", other_remote.to_str().unwrap()]);
    assert_eq!(before(&env.git, &a, "other", Some(&now)).unwrap(), Some(now.clone()), "a note of the old address fits no more");
    // unreadable: never a "rewrite", never an error
    fs::write(note(&a), b"\x00 not json").unwrap();
    assert_eq!(before(&env.git, &a, "other", Some(&now)).unwrap(), Some(now.clone()));
    assert!(read_note(&a).contains("\"tip\""), "and a good note replaces it");
    // dangling: the commit it names is gone
    let url = other_remote.to_str().unwrap();
    fs::write(note(&a), format!("{{\"remote\":{url:?},\"branch\":\"other\",\"tip\":\"{}\"}}", "0123456789abcdef0123456789abcdef01234567")).unwrap();
    assert_eq!(before(&env.git, &a, "other", Some(&now)).unwrap(), Some(now));
}

// spec: SEC-033, SYNC-128
#[test]
fn a_note_that_cannot_be_written_stops_the_sync_before_it_fetches() {
    let env = Env::new("before-fault");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    write(&a, "Note.md", "one\n");
    env.sync(&a);
    let b = env.vault("b", &remote);
    write(&a, "New.md", "from a\n");
    env.sync(&a);
    // (the first sync of a vault also notes its drives: that write is made before, so the counted one is the note of the tip)
    crate::git::drives::note(&env.git, &b).unwrap();
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    let e = env.try_sync(&b).unwrap_err();
    assert!(fault::seen().contains(&Step::OpenTemp));
    drop(armed);
    assert!(e.contains("shale-before.json"), "the error is shown: {e}");
    assert!(!env.git.run(&b, &[std::ffi::OsStr::new("rev-parse"), std::ffi::OsStr::new("--verify"), std::ffi::OsStr::new("--quiet"), std::ffi::OsStr::new("refs/remotes/origin/main")]).unwrap().ok, "nothing was fetched");
    assert!(!b.join("New.md").exists() && !note(&b).exists());
    // the next run, without the fault, goes on as always, and leaves the note at the tip it took in
    env.sync(&b);
    assert_eq!(read(&b, "New.md"), "from a\n");
    assert_eq!(tip_of_note(&b), Some(env.git(&b, &["rev-parse", "refs/remotes/origin/main"])));
}

// spec: SEC-033, SYNC-128
#[test]
fn a_moved_on_note_that_cannot_be_written_is_removed_and_the_sync_goes_on() {
    let (env, _remote, a, tip) = synced("before-moved-fault");
    // the note is there: the first write of the next sync is the moved-on one, and it fails; the sync goes on, and its push moves the note on again
    write(&a, "Own.md", "own\n");
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    let r = env.try_sync(&a).unwrap();
    assert!(fault::seen().contains(&Step::OpenTemp));
    drop(armed);
    assert!(r.pushed, "{r:?}");
    assert_eq!(tip_of_note(&a), Some(env.git(&a, &["rev-parse", "HEAD"])));
    // the function itself: a write that fails removes the stale note; after a rewrite, a removal that fails too is an error
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    moved_on(&env.git, &a, "main", &tip, false).unwrap();
    drop(armed);
    assert!(!note(&a).exists(), "the older tip is not left");
    fs::create_dir(note(&a)).unwrap(); // (a note that cannot be written or removed)
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    moved_on(&env.git, &a, "main", &tip, false).unwrap();
    let e = moved_on(&env.git, &a, "main", &tip, true);
    drop(armed);
    assert!(e.is_err(), "a taken-in rewrite that cannot be noted is told");
}

// spec: SEC-033, SYNC-128
#[test]
fn a_fetch_by_hand_of_a_normal_continuation_changes_nothing_and_the_note_moves_on() {
    let (env, remote, a, tip) = synced("before-hand-normal");
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&b, "New.md", "n\n");
    env.sync(&b);
    env.git(&a, &["fetch", "-q", "origin"]);
    assert_eq!(tip_of_note(&a), Some(tip));
    let r = env.sync(&a);
    assert_eq!(read(&a, "New.md"), "n\n");
    assert!(!env.git.run(&a, &[std::ffi::OsStr::new("config"), std::ffi::OsStr::new("--get-all"), std::ffi::OsStr::new("shale.rewriteApplied")]).unwrap().ok, "no rewrite was taken in");
    assert!(r.changed.contains(&PathBuf::from("New.md")), "{r:?}");
    assert_eq!(tip_of_note(&a), Some(env.git(&a, &["rev-parse", "refs/remotes/origin/main"])));
}

// spec: SEC-033, SYNC-128
#[test]
fn a_note_never_names_a_commit_the_remote_does_not_have() {
    let (env, _remote, a, tip) = synced("before-on-remote");
    // a snapshot of the file history, or a commit of the person, lands after the push and before the note is moved on
    write(&a, "Local.md", "local\n");
    env.git(&a, &["add", "-A"]);
    env.git(&a, &["-c", "user.name=a", "-c", "user.email=a@x", "commit", "-q", "-m", "after the push"]);
    let own = env.git(&a, &["rev-parse", "HEAD"]);
    // (the line to undo: the `on_remote` test of `moved_on`)
    moved_on(&env.git, &a, "main", &own, false).unwrap();
    assert_eq!(tip_of_note(&a), Some(tip.clone()), "refused: the note keeps the tip the remote has");
    moved_on(&env.git, &a, "main", &tip, false).unwrap();
    assert_eq!(tip_of_note(&a), Some(tip), "a tip the remote has is written");
}

// spec: SEC-033, SYNC-128
#[test]
fn a_note_that_could_not_be_kept_after_a_rewrite_is_not_believed_by_the_next_sync() {
    let (env, _remote, a, tip) = synced("before-stale");
    // neither written nor removed (a folder where the note should be): the configuration says so, and after a rewrite it is an error too
    fs::remove_file(note(&a)).unwrap();
    fs::create_dir(note(&a)).unwrap();
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    assert!(moved_on(&env.git, &a, "main", &tip, true).is_err(), "a rewrite taken in that cannot be noted is told");
    drop(armed);
    assert!(env.git.run(&a, &[std::ffi::OsStr::new("config"), std::ffi::OsStr::new("--get"), std::ffi::OsStr::new("shale.takenInStale")]).unwrap().ok);
    // a good note again: the stale one is not believed, the tip of the moment is used and written, and the sign is gone
    fs::remove_dir(note(&a)).unwrap();
    fs::write(note(&a), format!("{{\"remote\":{:?},\"branch\":\"main\",\"tip\":\"{tip}\"}}", crate::git::remote_url(&env.git, &a).unwrap())).unwrap();
    let current = env.git(&a, &["rev-list", "--max-parents=0", "HEAD"]);
    assert_eq!(before(&env.git, &a, "main", Some(&current)).unwrap(), Some(current.clone()), "(the line to undo: `stale` in `before`)");
    assert_eq!(tip_of_note(&a), Some(current));
    assert!(!env.git.run(&a, &[std::ffi::OsStr::new("config"), std::ffi::OsStr::new("--get"), std::ffi::OsStr::new("shale.takenInStale")]).unwrap().ok);
}
