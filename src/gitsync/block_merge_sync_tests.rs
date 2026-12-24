//! A line of a group block that two devices marked differently, in the git sync (SYNC-129): two devices over one bare remote, real git. The lines themselves are tested in
//! `block_merge`.

use super::people_sync_tests::two;
use crate::git::tests::{assert_no_markers, read, Env};
use std::path::Path;

const NOTE: &str = "Meetings/Weekly.md";

fn note(line: &str) -> String {
    format!("# Weekly\n\n> [!group] [[Team]]\n{line}\n> - [[Ben]]\n\nText.\n")
}

/// The conflict copies of the note in `dir`.
fn copies(dir: &Path) -> Vec<String> {
    let folder = dir.join("Meetings");
    let names = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned());
    names.filter(|n| n.starts_with("Weekly (conflict ")).map(|n| read(&folder, &n)).collect()
}

fn synced(env: &Env, a: &Path, b: &Path) -> String {
    env.sync(a);
    assert_eq!(read(a, NOTE), read(b, NOTE));
    for d in [a, b] {
        assert_no_markers(d);
        assert_eq!(env.git(d, &["status", "--porcelain"]), "");
    }
    read(a, NOTE)
}

// spec: SYNC-129
#[test]
fn sync_129_two_devices_that_marked_one_line_get_one_note_and_no_copy() {
    let changed = note("> - <mark style=\"background: #ffeb9c;\">[[Anna]] (changed 2026-12-14)</mark>");
    let removed = note("> - ~~[[Anna]]~~ (removed 2026-12-14)");
    let (env, _remote, a, b) = two("marked", NOTE, &note("> - [[Anna]]"), &removed, &changed);
    let r = env.sync(&b);
    assert!(r.pushed && r.conflicts.is_empty(), "{r:?}");
    assert!(copies(&b).is_empty());
    assert_eq!(synced(&env, &a, &b), removed);
}

// spec: SYNC-129, SYNC-008
#[test]
fn sync_129_a_line_that_also_differs_in_its_text_is_copied_and_nothing_is_lost() {
    let theirs = note("> - ~~[[Anna]]~~ (removed 2026-12-14)");
    let ours = note("> - ~~[[Anna]]~~ (removed 2026-12-15) sorry");
    let (env, _remote, _a, b) = two("marked-text", NOTE, &note("> - [[Anna]]"), &theirs, &ours);
    let r = env.sync(&b);
    assert_eq!(r.conflicts.len(), 1, "{r:?}");
    assert_eq!(read(&b, NOTE), theirs);
    assert_eq!(copies(&b), [ours]);
}
