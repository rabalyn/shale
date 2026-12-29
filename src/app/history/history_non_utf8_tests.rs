//! Files whose names are not valid UTF-8 (possible on Linux) restored from the history in the window (#1484, SYNC-144): the version and the deleted note are written to the file
//! of exactly that name, never over another file (the one that is really called with U+FFFD), a restored copy keeps the byte of the name, and a restore that could not be done says so.
//! Real git; Linux only (APFS and Windows refuse such names). Every test names in `// the break:` the line that brings the old behaviour back.

use super::history_tests::{setup, T};
use super::*;
use std::os::unix::ffi::OsStrExt;

const CAFE: &[u8] = b"caf\xe9.md";
/// The name that `CAFE` shows as: a file that is really called so is another file.
const ALIKE: &str = "caf\u{FFFD}.md";

/// The path of the bytes `name`.
fn bad(name: &[u8]) -> PathBuf {
    crate::git::names::path_of(name).unwrap()
}

fn put(vault: &Path, name: &[u8], text: &str) {
    let p = vault.join(bad(name));
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// The versions of a note as the panel reads them.
fn versions_of(t: &mut T, rel: &Path) -> Vec<Version> {
    t.app.history.panel.stale = true;
    t.app.history.panel.want = Some(rel.to_path_buf());
    t.settle();
    t.app.history.panel.versions.clone()
}

fn restores(t: &T) -> usize {
    t.reasons().iter().filter(|r| **r == Some(Reason::Restore)).count()
}

/// The names in the vault's folder, as bytes.
fn root_names(t: &T) -> Vec<Vec<u8>> {
    let mut names: Vec<Vec<u8>> = std::fs::read_dir(&t.vault).unwrap().flatten().map(|e| e.file_name().as_bytes().to_vec()).collect();
    names.sort();
    names
}

// spec: SYNC-144, SYNC-038
#[test]
fn sync_144_restoring_a_version_of_such_a_note_writes_that_file_and_leaves_the_look_alike_alone() {
    let mut t = setup("nu-restore", false);
    let odd = bad(CAFE);
    put(&t.vault, CAFE, "one\n");
    put(&t.vault, ALIKE.as_bytes(), "alike\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    put(&t.vault, CAFE, "two\n");
    t.app.history.note_saved(&odd);
    t.settle();
    let list = versions_of(&mut t, &odd);
    assert_eq!(list.len(), 2, "{list:?}");
    assert!(list.iter().all(|v| v.path == odd), "{list:?}");
    let old = list.last().unwrap().clone();
    assert_eq!(old.meta.reason, Some(Reason::Initial));
    // the text on disk now has no snapshot yet; the restore makes one first, then writes the old text
    put(&t.vault, CAFE, "three\n");
    // the break: in `history::content_at` name the file by the lossy text again (`names::rev_path(commit, path)` replaced by `format!("{commit}:{}", rel_to_string(path))`): the read finds the look-alike's text
    // (or none) and the note is restored to the text of another file, or not at all
    t.app.history_restore_version(&odd, &old);
    t.settle();
    assert_eq!(crate::note_props::unstamped(&crate::fsutil::read_to_string(t.vault.join(&odd)).unwrap()), "one\n", "the version is at the file of exactly that name");
    assert_eq!(std::fs::read_to_string(t.vault.join(ALIKE)).unwrap(), "alike\n", "the look-alike is not touched");
    assert_eq!(history::content_at(&t.repo(), "HEAD~1", &odd).unwrap(), b"three\n", "what was on disk is in the history before the restore");
    assert_eq!(t.reasons()[..2], [Some(Reason::Restore), Some(Reason::Save)]);
    let shown: Vec<Vec<u8>> = root_names(&t).into_iter().filter(|n| n.windows(3).any(|w| w == "\u{FFFD}".as_bytes())).collect();
    assert_eq!(shown, [ALIKE.as_bytes().to_vec()], "no file with U+FFFD in its name was made");
    assert!(t.toasted("Restored “caf\u{FFFD}.md”"), "{:?}", t.app.toasts);
}

// spec: SYNC-144, SYNC-040
#[test]
fn sync_144_a_deleted_such_note_is_listed_restored_at_its_exact_name_and_beside_a_taken_name_with_the_raw_byte() {
    let mut t = setup("nu-deleted", false);
    let odd = bad(CAFE);
    put(&t.vault, CAFE, "last text\n");
    put(&t.vault, ALIKE.as_bytes(), "alike\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    std::fs::remove_file(t.vault.join(&odd)).unwrap();
    t.app.vault.as_mut().unwrap().rescan();
    t.app.history_trashed(&odd);
    t.settle();
    t.app.open_history_deleted();
    t.settle();
    let list = t.app.history.deleted.list.clone();
    assert_eq!(list.iter().map(|d| d.path.clone()).collect::<Vec<_>>(), std::slice::from_ref(&odd), "listed under its bytes, though a file called with U+FFFD is there: {list:?}");
    // the break: in `history_apply_restore_deleted` write to a path made from `rel_to_string` text: the note comes back as the look-alike's name, over nothing or beside it
    t.app.history_restore_deleted(&list[0]);
    t.settle();
    assert_eq!(std::fs::read(t.vault.join(&odd)).unwrap(), b"last text\n", "written at its exact name");
    assert_eq!(std::fs::read(t.vault.join(ALIKE)).unwrap(), b"alike\n", "the look-alike is as it was");
    assert_eq!(restores(&t), 1);
    // the name is taken now: a free name, with the raw byte
    // the break: in `history::restored_name` call `super::numbered_name` (the lossy one) again: the copy is `caf\u{FFFD} (restored).md`, a name that the note never had
    t.app.history_restore_deleted(&list[0]);
    t.settle();
    assert_eq!(std::fs::read(t.vault.join(bad(b"caf\xe9 (restored).md"))).unwrap(), b"last text\n");
    assert!(!t.vault.join("caf\u{FFFD} (restored).md").exists(), "no name with U+FFFD that the note did not have");
    assert_eq!(std::fs::read(t.vault.join(&odd)).unwrap(), b"last text\n", "and the first restore is as it was");
    assert_eq!(restores(&t), 2);
}

// spec: SYNC-144, SYNC-040
#[test]
fn sync_144_a_restore_that_could_not_be_done_says_so_and_writes_nothing() {
    let mut t = setup("nu-restore-fails", false);
    let note = bad(b"d\xffr/n.md");
    put(&t.vault, b"d\xffr/n.md", "deep\n");
    t.app.vault.as_mut().unwrap().rescan();
    t.start();
    std::fs::remove_dir_all(t.vault.join(bad(b"d\xffr"))).unwrap();
    t.app.history_trashed(&note);
    t.settle();
    // a file stands where the folder was
    std::fs::write(t.vault.join(bad(b"d\xffr")), "not a folder\n").unwrap();
    t.app.open_history_deleted();
    t.settle();
    let list = t.app.history.deleted.list.clone();
    assert_eq!(list.iter().map(|d| d.path.clone()).collect::<Vec<_>>(), [note], "{list:?}");
    // the break: in `history_apply_restore_deleted` take the `self.toast(…)` out of the error branch: the button does nothing and says nothing
    t.app.history_restore_deleted(&list[0]);
    t.settle();
    assert!(t.toasted("Could not restore “d\u{FFFD}r/n.md”"), "{:?}", t.app.toasts);
    assert_eq!(std::fs::read_to_string(t.vault.join(bad(b"d\xffr"))).unwrap(), "not a folder\n", "what stands there is as it was");
    assert_eq!(restores(&t), 0, "no restore is recorded");
}
