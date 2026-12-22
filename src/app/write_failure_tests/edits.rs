//! Area 4 of DATA-035: a checkbox toggled (`toggle_task`, which is `change_note`) and a property of the card set (`set_property`, which is
//! `edit_note_text`), each in a note that is open with unsaved typing in its buffer and in a note that is not open.
//!
//! Not tested: another program that saved a closed note before a toggle. By design (`change_note`) the toggle is then not made, silently, and
//! the next frame shows the file as it is; there is no text of the person in it (reported as a note, not a gap).

use super::*;
use crate::properties::Value;

const TASKS: &str = "- [ ] one\n- [ ] two\n";
const TYPED_TASKS: &str = "- [ ] one\n- [ ] two\nunsaved typed line\n";

/// The note `T.md` with two tasks. Open: its buffer holds one more typed line that is not saved yet, and the toggle saves it with the line.
fn make_toggle(open: bool) -> (World, Expect) {
    let mut w = world(if open { "toggle-open" } else { "toggle-closed" }, &[("T.md", TASKS.as_bytes())]);
    let (old, new) = if open {
        w.app.open(Path::new("T.md"), false);
        crate::app::data_tests::type_text(&mut w.app, "T.md", TYPED_TASKS);
        (TASKS, "- [x] one\n- [ ] two\nunsaved typed line\n")
    } else {
        close_all(&mut w);
        (TASKS, "- [x] one\n- [ ] two\n")
    };
    let mut x = note_expect(if open { "toggle_task in an open note" } else { "toggle_task in a closed note" }, "T.md", old, new);
    x.theirs = b"- [ ] one\nwritten by another program\n".to_vec();
    x.buffered = open;
    x.redo = Some(if open { save_toggled_buffer } else { toggle_unless_done });
    (w, x)
}

fn make_toggle_open() -> (World, Expect) {
    make_toggle(true)
}

fn make_toggle_closed() -> (World, Expect) {
    make_toggle(false)
}

fn toggle(w: &mut World) {
    w.app.toggle_task(Path::new("T.md"), 3);
}

fn save_toggled_buffer(w: &mut World) {
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("T.md"));
}

/// The same toggle again, but only where the file does not hold it yet: a toggle switches, so the second try after one that was written would undo it.
fn toggle_unless_done(w: &mut World) {
    if !crate::fsutil::read_to_string(w.dir.join("T.md")).unwrap().contains("[x]") {
        toggle(w);
    }
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::change_note, open-note branch: remove `doc.dirty = true;` (the toggled text is in the buffer, called clean, and nothing is saved); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_toggle_a_checkbox_in_an_open_note_fails_with_an_error, data_035_toggle_a_checkbox_in_an_open_note_fails_with_a_full_disk, data_035_toggle_a_checkbox_in_an_open_note_survives_a_crash, make_toggle_open, toggle);

// spec: DATA-035
// the break: src/app.rs, ShaleApp::change_note, disk branch: the `Err(e) => self.toast(...)` arm becomes `Err(_) => {}` (a failed toggle is not told); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_toggle_a_checkbox_in_a_closed_note_fails_with_an_error, data_035_toggle_a_checkbox_in_a_closed_note_fails_with_a_full_disk, data_035_toggle_a_checkbox_in_a_closed_note_survives_a_crash, make_toggle_closed, toggle);

// spec: DATA-035
// the break: src/app.rs, ShaleApp::change_note, open-note branch: remove `doc.dirty = true;`
#[test]
fn data_035_toggle_a_checkbox_in_an_open_note_in_a_read_only_folder_keeps_the_text_in_the_buffer() {
    read_only_folder(&make_toggle_open, &toggle, "");
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::change_note, disk branch: the `Err(e) => self.toast(...)` arm becomes `Err(_) => {}`
#[test]
fn data_035_toggle_a_checkbox_in_a_closed_note_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_toggle_closed, &toggle, "");
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: write with `fsutil::write_atomic(abs, bytes)?; Ok(None)` instead of `replace_if_unchanged_in` (the other program's text, written at the exchange, is overwritten)
#[test]
fn data_035_toggle_a_checkbox_in_an_open_note_while_another_program_saves_at_the_replace_loses_neither_text() {
    another_program_at_the_replace(&make_toggle_open, &toggle);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::check_conflict: `if stamp == base || same {` becomes `if true {`
#[test]
fn data_035_toggle_a_checkbox_in_an_open_note_after_another_program_saved_makes_a_conflict_copy() {
    another_program_before_the_save(&make_toggle_open, &toggle);
}

const PROPS: &str = "---\ndone: false\ntitle: Plan\n---\n\nBody\n";

/// The note `P.md` with a checkbox property. Open: its buffer holds one more typed line that is not saved yet.
fn make_property(open: bool) -> (World, Expect) {
    let mut w = world(if open { "prop-open" } else { "prop-closed" }, &[("P.md", PROPS.as_bytes())]);
    let start = if open {
        let typed = format!("{PROPS}unsaved typed line\n");
        w.app.open(Path::new("P.md"), false);
        crate::app::data_tests::type_text(&mut w.app, "P.md", &typed);
        typed
    } else {
        close_all(&mut w);
        PROPS.to_string()
    };
    // what `set_property` makes of it, without the stamps that the note gets besides (VAULT-045, EDIT-180)
    let new = crate::note_props::unstamped(&crate::properties::write(&start, "done", &Value::Checkbox(true)));
    let mut x = note_expect(if open { "set_property of an open note" } else { "set_property of a closed note" }, "P.md", PROPS, &new);
    x.theirs = b"---\ndone: false\n---\nwritten by another program\n".to_vec();
    x.buffered = open;
    if open {
        x.redo = Some(save_property_buffer);
    }
    (w, x)
}

fn make_property_open() -> (World, Expect) {
    make_property(true)
}

fn make_property_closed() -> (World, Expect) {
    make_property(false)
}

fn set_done(w: &mut World) {
    w.app.set_property(Path::new("P.md"), "done", &Value::Checkbox(true));
}

fn save_property_buffer(w: &mut World) {
    w.app.save_note(crate::git::TreeGuard::shared_test(), Path::new("P.md"));
}

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, open-note branch: remove `doc.dirty = true;`; for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_set_a_property_of_an_open_note_fails_with_an_error, data_035_set_a_property_of_an_open_note_fails_with_a_full_disk, data_035_set_a_property_of_an_open_note_survives_a_crash, make_property_open, set_done);

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, disk branch: the `Err(e)` arm returns `Ok(())` (a failed write is not told); for Crash:
// crates/shale-fsio/src/lib.rs, replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)`
three_kinds!(data_035_set_a_property_of_a_closed_note_fails_with_an_error, data_035_set_a_property_of_a_closed_note_fails_with_a_full_disk, data_035_set_a_property_of_a_closed_note_survives_a_crash, make_property_closed, set_done);

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, open-note branch: remove `doc.dirty = true;`
#[test]
fn data_035_set_a_property_of_an_open_note_in_a_read_only_folder_keeps_the_text_in_the_buffer() {
    read_only_folder(&make_property_open, &set_done, "");
}

// spec: DATA-035
// the break: src/app/boards.rs, ShaleApp::try_edit_note_text, disk branch: the `Err(e)` arm returns `Ok(())`
#[test]
fn data_035_set_a_property_of_a_closed_note_in_a_read_only_folder_tells_the_person() {
    read_only_folder(&make_property_closed, &set_done, "");
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: write with `fsutil::write_atomic(abs, bytes)?; Ok(None)` instead of `replace_if_unchanged_in`
#[test]
fn data_035_set_a_property_of_an_open_note_while_another_program_saves_at_the_replace_loses_neither_text() {
    another_program_at_the_replace(&make_property_open, &set_done);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::check_conflict: `if stamp == base || same {` becomes `if true {`
#[test]
fn data_035_set_a_property_of_an_open_note_after_another_program_saved_makes_a_conflict_copy() {
    another_program_before_the_save(&make_property_open, &set_done);
}

// spec: DATA-035
// the break: src/vault.rs, replace_note_file: replace the call of `fsutil::replace_existing_if_unchanged_in` by `fsutil::write_atomic_in(root, &abs, bytes.as_slice())` followed by `Ok(NoteWrite::Written)` (the other program's text is overwritten)
#[test]
fn data_035_set_a_property_of_a_closed_note_while_another_program_saves_at_the_replace_is_not_made_and_told() {
    another_program_at_the_replace(&make_property_closed, &set_done);
}
