//! Area 5 of DATA-035: the restores of the history (`history_apply_restore` for an open note, a closed note and an open drawing,
//! `history_apply_restore_text` for a text file, `history_apply_restore_deleted` for a deleted note) with a failure at every step of the write.
//! The apply functions are private to `app::history`, so these tests live below it. The history is off in these windows (as in every test
//! that does not turn it on): the restore keeps nothing in it, and what the version replaces is checked in the file and in the buffer only.
//! The arming of the fault is right before the apply, on the thread of the test.

use super::*;
use crate::app::write_failure_tests::{drawing_expect, note_expect, plain, read_only_folder, text_expect, three_kinds, world, Expect, World};

fn scene(n: usize) -> crate::drawing::Scene {
    let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    s.elements.truncate(n);
    s
}

const OLD: &str = "one\n";
const VERSION: &str = "the text of the version\n";

fn make_open_note() -> (World, Expect) {
    let mut w = world("restore-open", &[("N.md", OLD.as_bytes())]);
    w.app.open(Path::new("N.md"), false);
    let mut x = note_expect("history_apply_restore of an open note", "N.md", OLD, VERSION);
    x.claims = vec!["Restored"];
    x.redo = Some(save_open_note);
    x.theirs = b"written by another program\n".to_vec();
    (w, x)
}

fn make_closed_note() -> (World, Expect) {
    let w = world("restore-closed", &[("N.md", OLD.as_bytes())]);
    let mut x = note_expect("history_apply_restore of a closed note", "N.md", OLD, VERSION);
    x.claims = vec!["Restored"];
    x.buffered = false;
    (w, x)
}

fn restore_note(w: &mut World) {
    w.app.history_apply_restore(Path::new("N.md"), "abc", VERSION.to_string());
}

fn save_open_note(w: &mut World) {
    w.app.save_note(Path::new("N.md"));
}

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore, open-note branch: remove `doc.dirty = true;` (the version is in the buffer, called clean, and never saved); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_restore_an_open_note_fails_with_an_error, data_035_restore_an_open_note_fails_with_a_full_disk, data_035_restore_an_open_note_survives_a_crash, make_open_note, restore_note);

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore, disk branch: the `Err(e)` arm of `save_checked` returns without the toast (a failed restore is not told); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_restore_a_closed_note_fails_with_an_error, data_035_restore_a_closed_note_fails_with_a_full_disk, data_035_restore_a_closed_note_survives_a_crash, make_closed_note, restore_note);

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore, open-note branch: remove `doc.dirty = true;`
#[test]
fn data_035_restore_an_open_note_in_a_read_only_folder_keeps_the_version_in_the_buffer() {
    read_only_folder(&make_open_note, &restore_note, "");
}

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore, disk branch: the `Err(e)` arm of `save_checked` returns without the toast
#[test]
fn data_035_restore_a_closed_note_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_closed_note, &restore_note, "");
}

fn make_open_drawing() -> (World, Expect) {
    let old = scene(3).to_json();
    let new = scene(1).to_json();
    let mut w = world("restore-drawing", &[("D.excalidraw", old.as_bytes())]);
    w.app.open(Path::new("D.excalidraw"), false);
    let mut x = drawing_expect("history_apply_restore of an open drawing", "D.excalidraw", &old, &new, 3, 1);
    x.claims = vec!["Restored"];
    x.redo = Some(save_open_drawing);
    (w, x)
}

fn restore_drawing(w: &mut World) {
    w.app.history_apply_restore(Path::new("D.excalidraw"), "abc", scene(1).to_json());
}

fn save_open_drawing(w: &mut World) {
    w.app.save_drawing(Path::new("D.excalidraw"));
}

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore, drawing branch: remove `doc.dirty = true;`; for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_restore_an_open_drawing_fails_with_an_error, data_035_restore_an_open_drawing_fails_with_a_full_disk, data_035_restore_an_open_drawing_survives_a_crash, make_open_drawing, restore_drawing);

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore, drawing branch: remove `doc.dirty = true;`
#[test]
fn data_035_restore_an_open_drawing_in_a_read_only_folder_keeps_the_version_in_the_buffer() {
    read_only_folder(&make_open_drawing, &restore_drawing, "");
}

const TEXT_VERSION: &[u8] = b"the bytes of the version\n";

fn make_text() -> (World, Expect) {
    let w = world("restore-text", &[("T.txt", b"one\n")]);
    let mut x = text_expect("history_apply_restore_text of a text file", "T.txt", b"one\n", TEXT_VERSION.to_vec());
    x.claims = vec!["Restored"];
    x.buffered = false;
    (w, x)
}

fn restore_text(w: &mut World) {
    w.app.history_apply_restore_text(Path::new("T.txt"), "abc", TEXT_VERSION);
}

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore_text: the `Err(e)` arm of `save_bytes_checked` returns without the toast; for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_restore_a_text_file_fails_with_an_error, data_035_restore_a_text_file_fails_with_a_full_disk, data_035_restore_a_text_file_survives_a_crash, make_text, restore_text);

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore_text: the `Err(e)` arm of `save_bytes_checked` returns without the toast
#[test]
fn data_035_restore_a_text_file_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_text, &restore_text, "");
}

const GONE: &str = "Gone.md";
const ORIGINAL: &[u8] = b"the deleted text\n";

/// A deleted note that is not at its place; the restore writes it anew.
fn make_deleted() -> (World, Expect) {
    let w = world("restore-deleted", &[("Other.md", b"other\n")]);
    let mut x = note_expect("history_apply_restore_deleted", GONE, "", "the deleted text\n");
    x.ok = vec![Vec::new(), plain(ORIGINAL)];
    x.created = true;
    x.buffered = false;
    x.claims = vec!["Restored"];
    x.reopen = restored_reopen;
    x.reopened = vec!["absent".to_string(), "the deleted text\n".to_string()];
    (w, x)
}

fn restored_reopen(app: &mut ShaleApp, rel: &Path) -> Option<String> {
    if !app.vault.as_ref().is_some_and(|v| v.abs(rel).exists()) {
        return Some("absent".to_string());
    }
    app.open(rel, false);
    app.notes.get(rel).filter(|d| d.unreadable.is_none()).map(|d| crate::note_props::unstamped(d.text.as_str()))
}

fn restore_deleted(w: &mut World) {
    let gone = Deleted { path: PathBuf::from(GONE), commit: "abc".to_string(), time: 0, meta: Default::default() };
    w.app.history_apply_restore_deleted(&gone, ORIGINAL);
}

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore_deleted: the `Err(e)` branch of `written` returns without the toast “Could not restore”; for Crash:
// src/app/history.rs, same function: write the file with `std::fs::write(&abs, original)` instead of `create_new` (the hook sees no rename, and a crash would leave half a note)
three_kinds!(data_035_restore_a_deleted_note_fails_with_an_error, data_035_restore_a_deleted_note_fails_with_a_full_disk, data_035_restore_a_deleted_note_survives_a_crash, make_deleted, restore_deleted);

// spec: DATA-035
// the break: src/app/history.rs, ShaleApp::history_apply_restore_deleted: the `Err(e)` branch of `written` returns without the toast “Could not restore”
#[test]
fn data_035_restore_a_deleted_note_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_deleted, &restore_deleted, "");
}
