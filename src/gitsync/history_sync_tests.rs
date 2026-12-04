//! The file history together with the sync cycle: what a sync does to the snapshots and the other way round.

use crate::git::history::history_tests::{committed, H};
use crate::git::history::*;
use crate::git::tests::{read, write, Env};
use crate::git::*;
use crate::gitsync::sync;
use std::fs;
use std::path::Path;

// spec: SYNC-036, SYNC-006
#[test]
fn the_syncs_own_commits_carry_trailers_after_prefix_and_suffix() {
    let env = Env::new("hist-sync-trailers");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let b = env.vault("b", &remote);
    write(&a, "N.md", "one\n");
    let opts = Options { commit_prefix: "[n] ".into(), commit_suffix: " (auto)".into(), ..env.opts("laptop") };
    sync(&env.git, &a, &opts, &TreeLock::default()).unwrap();
    let msg = env.git(&a, &["log", "-1", "--format=%B"]);
    let meta = parse_message(&msg);
    assert_eq!(meta.subject, "[n] Sync from laptop: 1 file(s) (auto)");
    assert_eq!((meta.reason, meta.device.as_deref()), (Some(Reason::Sync), Some("laptop")));
    // a merge
    write(&b, "N.md", "two\n");
    write(&a, "M.md", "m\n");
    env.sync(&b);
    sync(&env.git, &a, &opts, &TreeLock::default()).unwrap();
    let merge = env.git(&a, &["log", "-1", "--merges", "--format=%B"]);
    assert_eq!(parse_message(&merge).reason, Some(Reason::Merge), "{merge}");
}

// spec: SYNC-037, SYNC-012
#[test]
fn the_sync_pushes_snapshots_as_they_are() {
    let env = Env::new("hist-push");
    let remote = env.bare();
    let a = env.vault("a", &remote);
    let b = env.vault("b", &remote);
    let h = H { vault: a.clone(), root: env.folder("data/history"), env };
    write(&a, "N.md", "one\n");
    let repo = h.repo();
    assert!(repo.git_dir.is_none());
    let first = committed(h.snap(&repo, Reason::Save, &["N.md"]));
    write(&a, "N.md", "two\n");
    let second = committed(h.snap(&repo, Reason::Idle, &["N.md"]));
    write(&a, "N.md", "three\n");
    h.env.sync(&a);
    // the remote has both snapshots, with their ids and messages, and the sync's own commit on top
    let log = h.env.git(&remote, &["log", "--format=%H", "main"]);
    let ids: Vec<&str> = log.lines().collect();
    assert_eq!(ids.len(), 3, "{ids:?}");
    assert_eq!(&ids[1..], [second.as_str(), first.as_str()]);
    // another device sees the versions
    h.env.sync(&b);
    let theirs = locate(&h.env.git, &b, &h.root).unwrap();
    let versions = versions(&theirs, Path::new("N.md"), 10).unwrap();
    assert_eq!(versions.iter().map(|v| v.meta.reason).collect::<Vec<_>>(), [Some(Reason::Sync), Some(Reason::Idle), Some(Reason::Save)]);
    assert_eq!(read(&b, "N.md"), "three\n");
}

// spec: SYNC-040
#[test]
fn a_note_moved_to_the_trash_by_the_sync_is_a_deletion_too() {
    let env = Env::new("hist-trash-sync");
    let remote = env.bare();
    let v = env.vault("v", &remote);
    write(&v, "T.md", "text\n");
    env.sync(&v);
    fs::create_dir_all(v.join(".trash")).unwrap();
    fs::rename(v.join("T.md"), v.join(".trash/T.md")).unwrap();
    env.sync(&v);
    let repo = locate(&env.git, &v, &env.root).unwrap();
    let list = deleted(&repo, 10).unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].path, Path::new("T.md"));
    assert_eq!(list[0].meta.reason, Some(Reason::Sync));
    assert_eq!(deleted_content(&repo, &list[0]).unwrap(), b"text\n");
}
