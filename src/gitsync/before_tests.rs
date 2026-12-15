//! The note of the tip the sync started from (SEC-033, CHAT-449, SYNC-128): when it is kept, written, ignored and removed.

use super::before_note::{before, done};
use crate::git::tests::{read, write, Env};
use shale_fsio::fault::{self, Fault, Step};
use std::fs;
use std::path::PathBuf;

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

fn note(a: &std::path::Path) -> PathBuf {
    a.join(".git").join("shale-before.json")
}

// spec: SEC-033, SYNC-128
#[test]
fn the_note_keeps_the_first_tip_until_the_taking_in_is_done() {
    let (env, _remote, a, tip) = synced("before-keep");
    write(&a, "Other.md", "two\n");
    env.sync(&a);
    let newer = env.git(&a, &["rev-parse", "refs/remotes/origin/main"]);
    assert_ne!(tip, newer);
    // no note: it is written with the tip of the moment
    assert!(!note(&a).exists(), "a finished sync leaves none");
    assert_eq!(before(&env.git, &a, "main", Some(&tip)).unwrap(), Some(tip.clone()));
    assert!(note(&a).exists());
    // a note that fits is kept, and the tip it names is the one to judge against, not the tip of the moment
    assert_eq!(before(&env.git, &a, "main", Some(&newer)).unwrap(), Some(tip.clone()), "(the line to undo: `read` in `before`)");
    // removed when done, twice without a complaint; the next call writes one for the tip it has
    done(&env.git, &a).unwrap();
    done(&env.git, &a).unwrap();
    assert!(!note(&a).exists());
    assert_eq!(before(&env.git, &a, "main", Some(&newer)).unwrap(), Some(newer));
    // "no tip" is a tip too: the device had none, and a later try still has none
    done(&env.git, &a).unwrap();
    assert_eq!(before(&env.git, &a, "main", None).unwrap(), None);
    assert_eq!(before(&env.git, &a, "main", Some(&tip)).unwrap(), None);
}

// spec: SEC-033, SYNC-128
#[test]
fn a_note_for_another_remote_or_branch_or_an_unreadable_or_dangling_one_is_never_believed() {
    let (env, _remote, a, tip) = synced("before-ignored");
    let current = "refs/remotes/origin/main";
    let now = env.git(&a, &["rev-parse", current]);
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

fn read_note(a: &std::path::Path) -> String {
    fs::read_to_string(note(a)).unwrap()
}

// spec: SEC-033, SYNC-128
#[test]
fn a_note_that_cannot_be_written_stops_the_sync_before_it_fetches() {
    let (env, remote, a, old) = synced("before-fault");
    let b = env.vault("b", &remote);
    env.sync(&b);
    write(&a, "New.md", "from a\n");
    env.sync(&a);
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    let e = env.try_sync(&b).unwrap_err();
    assert!(fault::seen().contains(&Step::OpenTemp));
    drop(armed);
    assert!(e.contains("shale-before.json"), "the error is shown: {e}");
    assert_eq!(env.git(&b, &["rev-parse", "refs/remotes/origin/main"]), old, "nothing was fetched");
    assert!(!b.join("New.md").exists() && !note(&b).exists());
    // the next run, without the fault, goes on as always
    env.sync(&b);
    assert_eq!(read(&b, "New.md"), "from a\n");
    assert!(!note(&b).exists(), "and leaves no note");
}
