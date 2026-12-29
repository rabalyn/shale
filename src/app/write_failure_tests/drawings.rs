//! Area 1 of DATA-035: the save of a drawing (`.excalidraw`, `.excalidraw.md`, `.canvas`) and the copy of a shared drawing for one note
//! (`save_copy_for_note`, which writes with `write_copy`).

use super::*;

/// The sample scene cut down to `n` elements.
fn scene(n: usize) -> crate::drawing::Scene {
    let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    s.elements.truncate(n);
    s
}

/// Open the drawing `rel` and cut its scene down to one element, as an edit that is not saved yet; the file text it will save.
fn edit(app: &mut ShaleApp, rel: &str) -> String {
    app.open(Path::new(rel), false);
    let d = app.drawings.get_mut(Path::new(rel)).unwrap();
    d.scene.elements.truncate(1);
    d.dirty = true;
    d.last_edit = Instant::now() - Duration::from_secs(5);
    d.file_text().unwrap()
}

fn make_json() -> (World, Expect) {
    let old = scene(3).to_json();
    let mut w = world("draw-json", &[("D.excalidraw", old.as_bytes())]);
    let new = edit(&mut w.app, "D.excalidraw");
    let mut x = drawing_expect("save_drawing of a .excalidraw", "D.excalidraw", &old, &new, 3, 1);
    x.theirs = scene(2).to_json().into_bytes();
    (w, x)
}

fn make_md() -> (World, Expect) {
    let old = crate::drawing::excalidraw_md::new_file(&scene(3));
    let mut w = world("draw-md", &[("D.excalidraw.md", old.as_bytes())]);
    let new = edit(&mut w.app, "D.excalidraw.md");
    let mut x = drawing_expect("save_drawing of a .excalidraw.md", "D.excalidraw.md", &old, &new, 3, 1);
    x.theirs = crate::drawing::excalidraw_md::new_file(&scene(2)).into_bytes();
    (w, x)
}

fn save_json(w: &mut World) {
    w.app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
}

fn save_md(w: &mut World) {
    w.app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw.md"));
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::save_drawing: add `d.dirty = false;` to the `Err(e)` arm (a failed save would call the buffer clean); for Crash: crates/shale-fsio/src/lib.rs,
// replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)` (a crash at the exchange leaves no file)
three_kinds!(data_035_save_drawing_json_fails_with_an_error, data_035_save_drawing_json_fails_with_a_full_disk, data_035_save_drawing_json_survives_a_crash, make_json, save_json);

// spec: DATA-035
// the break: src/app.rs, ShaleApp::save_drawing: add `d.dirty = false;` to the `Err(e)` arm (a failed save would call the buffer clean); for Crash: crates/shale-fsio/src/lib.rs,
// replace_by_exchange: call `fs::remove_file(path)` before `exchange_files(&swap, path)` (a crash at the exchange leaves no file)
three_kinds!(data_035_save_drawing_md_fails_with_an_error, data_035_save_drawing_md_fails_with_a_full_disk, data_035_save_drawing_md_survives_a_crash, make_md, save_md);

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: replace the `fsutil::replace_if_unchanged_in(...)?` match by `Ok(None)` (nothing is written and the buffer is called clean)
#[test]
fn data_035_save_drawing_json_in_a_read_only_folder_keeps_the_buffer_and_says_so() {
    read_only_folder(&make_json, &save_json, "");
}

// spec: DATA-035
// the break: src/app.rs, ShaleApp::save_drawing: add `d.dirty = false;` to the `Err(e)` arm
#[test]
fn data_035_save_drawing_md_in_a_read_only_folder_keeps_the_buffer_and_says_so() {
    read_only_folder(&make_md, &save_md, "");
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: write with `fsutil::write_atomic(abs, bytes)?; Ok(None)` instead of `replace_if_unchanged_in` (the other program's text, written at the exchange, is overwritten)
#[test]
fn data_035_save_drawing_json_while_another_program_saves_at_the_replace_loses_neither_text() {
    another_program_at_the_replace(&make_json, &save_json);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::write_checked: write with `fsutil::write_atomic(abs, bytes)?; Ok(None)` instead of `replace_if_unchanged_in`
#[test]
fn data_035_save_drawing_md_while_another_program_saves_at_the_replace_loses_neither_text() {
    another_program_at_the_replace(&make_md, &save_md);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::check_conflict: `if stamp == base || same {` becomes `if true {` (the other program's text, saved before, is overwritten without a copy)
#[test]
fn data_035_save_drawing_json_after_another_program_saved_makes_a_conflict_copy() {
    another_program_before_the_save(&make_json, &save_json);
}

// spec: DATA-035
// the break: src/vault.rs, Vault::check_conflict: `if stamp == base || same {` becomes `if true {`
#[test]
fn data_035_save_drawing_md_after_another_program_saved_makes_a_conflict_copy() {
    another_program_before_the_save(&make_md, &save_md);
}

/// A drawing `D.excalidraw` that two notes show, edited; the copy for `A.md` is what is saved. The shared file keeps its bytes.
fn make_copy() -> (World, Expect) {
    let old = scene(3).to_json();
    let mut w = world("draw-copy", &[("A.md", b"see ![[D.excalidraw]]\n"), ("B.md", b"see ![[D.excalidraw]]\n"), ("D.excalidraw", old.as_bytes())]);
    let new = edit(&mut w.app, "D.excalidraw");
    let mut x = drawing_expect("save_copy_for_note of a shared drawing", "D.excalidraw", &old, &new, 3, 1);
    // the shared file is never written by this operation: only the old text is acceptable, and what is saved is in a new file
    x.ok = vec![old.into_bytes()];
    x.reopened = vec!["3".to_string()];
    x.in_place = false;
    x.claims = vec!["Saved a copy", "Saved the copy"];
    (w, x)
}

fn copy_for_a(w: &mut World) {
    w.app.save_copy_for_note(Path::new("D.excalidraw"), Path::new("A.md"));
}

// spec: DATA-035
// the break: src/app/shared_edit.rs, ShaleApp::write_copy: replace `crate::fsutil::create_new(&abs, text.as_bytes()).map_err(|e| e.to_string())?;` by `let _ = crate::fsutil::create_new(&abs, text.as_bytes());` (a failed copy is not told, the buffer is reloaded and the edit is gone); for Crash:
// crates/shale-fsio/src/lib.rs, create_new: write the target in place (`fs::write(path, bytes)`) instead of a temporary file and a rename (the hook sees no rename, and a crash would leave half a copy)
three_kinds!(data_035_the_copy_of_a_shared_drawing_fails_with_an_error, data_035_the_copy_of_a_shared_drawing_fails_with_a_full_disk, data_035_the_copy_of_a_shared_drawing_survives_a_crash, make_copy, copy_for_a);

// spec: DATA-035
// the break: src/app/shared_edit.rs, ShaleApp::save_copy_for_note: call `self.reload_drawing_dropping_edits(file);` before `write_copy` (the edit is dropped before the copy exists)
#[test]
fn data_035_the_copy_of_a_shared_drawing_in_a_read_only_folder_keeps_the_edit() {
    read_only_folder(&make_copy, &copy_for_a, "");
}

// spec: DATA-035
// the break: src/drawing.rs, DrawingDoc::file_text: remove the `if self.read_only.is_some() { return Err(..) }` check (a canvas, shown read-only, would be written)
#[test]
fn data_035_a_canvas_is_never_written_whatever_the_buffer_says() {
    let canvas = r#"{"nodes":[],"edges":[]}"#;
    let mut w = world("draw-canvas", &[("Plan.canvas", canvas.as_bytes())]);
    // (`open` asks to convert a canvas: the read-only view is the buffer itself)
    w.app.drawings.insert(PathBuf::from("Plan.canvas"), crate::drawing::DrawingDoc::new(PathBuf::from("Plan.canvas"), canvas));
    let d = w.app.drawings.get_mut(Path::new("Plan.canvas")).unwrap();
    assert!(d.read_only.is_some(), "a canvas is shown read-only");
    d.dirty = true;
    d.last_edit = Instant::now() - Duration::from_secs(5);
    let armed = fault::arm(Step::OpenTemp, usize::MAX, Fault::Error);
    w.app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("Plan.canvas"));
    let steps = fault::seen();
    drop(armed);
    assert!(steps.is_empty(), "no write was even tried: {steps:?}");
    assert_eq!(std::fs::read(w.dir.join("Plan.canvas")).unwrap(), canvas.as_bytes(), "the canvas is as it was");
    assert!(leftovers(&w.dir).is_empty());
    let d = &w.app.drawings[Path::new("Plan.canvas")];
    assert!(d.dirty && d.save_error.is_some(), "the person is told that it is not saved: {:?}", d.save_error);
}
