//! The text box of a drawing that is open (DATA-031, DATA-001, DATA-003, DATA-009, DATA-011, #1468): what is typed into it is an unsaved edit from the first key
//! on, so the autosave (the rest and the limit), the exit, the rescue, the conflict check and the reload after an outside change all treat the drawing as
//! changed, and what they write has the typed text while the box stays open. Every test holds the clock of the due times (DEV-130).

use super::*;
use crate::drawing::{DrawingDoc, Scene, SAMPLE_SCENE};
use crate::scheduler;
use crate::ui_test_support::HeldClock;

const REL: &str = "D.excalidraw";
const TYPED: &str = "typed into a box that is still open";

/// A window with the sample drawing open and the recovery folder inside the test folder.
fn window(tag: &str) -> (ShaleApp, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("drawtext-{tag}"));
    crate::fsutil::write_atomic(&d.join(REL), SAMPLE_SCENE.as_bytes()).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    app.recovery.root = d.join("recovery-root");
    app.open(Path::new(REL), false);
    (app, d)
}

fn doc(app: &mut ShaleApp) -> &mut DrawingDoc {
    app.drawings.get_mut(Path::new(REL)).expect("the drawing is open")
}

/// Type `text` into the box of the free text "s5" (opened when it is not).
fn type_in_box(app: &mut ShaleApp, text: &str) {
    let d = doc(app);
    if !d.box_is_open() {
        d.edit_text_for_test("s5");
    }
    d.type_in_box_for_test(text);
}

/// The text of the live element "s5" in the file at `path`.
fn s5_in(path: &Path) -> Option<String> {
    let scene = Scene::from_file_text(path, &crate::fsutil::read_to_string(path).unwrap()).unwrap();
    let text = scene.live().find(|e| e.id == "s5").and_then(|e| e.text.clone());
    text
}

fn s5_on_disk(d: &Path) -> Option<String> {
    s5_in(&d.join(REL))
}

/// Move the clock of the due times by `by`.
fn pass(by: Duration) {
    scheduler::advance(by);
}

// spec: DATA-031, DATA-001
#[test]
fn data_031_a_typed_open_box_is_saved_after_the_rest_and_stays_open() {
    let _held = HeldClock::new();
    let (mut app, d) = window("rest");
    type_in_box(&mut app, TYPED);
    assert!(doc(&mut app).dirty, "the first key is an unsaved edit");
    pass(autosave_wait() - Duration::from_millis(1));
    app.autosave();
    assert_eq!(s5_on_disk(&d).as_deref(), Some("Note"), "not before the rest is over");
    pass(Duration::from_millis(1));
    app.autosave();
    assert_eq!(s5_on_disk(&d).as_deref(), Some(TYPED), "the typed text is in the file");
    let open = doc(&mut app);
    assert!(!open.dirty && open.box_is_open() && open.edited_text() == Some(TYPED), "the box stays open with its text");
    assert_eq!(open.scene.live().find(|e| e.id == "s5").and_then(|e| e.text.as_deref()), Some("Note"), "writing did not close it: the scene is as it was");
    // the next key is a new edit
    type_in_box(&mut app, &format!("{TYPED}!"));
    assert!(doc(&mut app).dirty);
}

// spec: DATA-031, DATA-001, PERF-021
#[test]
fn data_031_steady_typing_in_an_open_box_is_saved_at_the_limit() {
    let _held = HeldClock::new();
    let (mut app, d) = window("limit");
    let (limit, start) = (autosave_limit(), scheduler::now());
    let step = limit / 10;
    assert!(step < autosave_wait(), "a key comes before the rest is over");
    for i in 0..12u32 {
        pass((start + step * i).saturating_duration_since(scheduler::now()));
        app.autosave();
        let on_disk = s5_on_disk(&d);
        if i < 10 {
            assert_eq!(on_disk.as_deref(), Some("Note"), "key {i}: nothing is written before the limit");
        } else {
            assert_eq!(on_disk, Some(format!("{TYPED} 9")), "key {i}: the limit wrote every key up to the tenth");
        }
        type_in_box(&mut app, &format!("{TYPED} {i}"));
    }
}

// spec: DATA-031, DATA-001
#[test]
fn data_031_the_exit_saves_the_text_of_an_open_box() {
    let _held = HeldClock::new();
    let (mut app, d) = window("exit");
    type_in_box(&mut app, TYPED);
    eframe::App::on_exit(&mut app);
    assert_eq!(s5_on_disk(&d).as_deref(), Some(TYPED));
    assert!(!d.join("recovery-root").exists(), "saved, so nothing is rescued");
}

// spec: DATA-031, DATA-011
#[test]
fn data_031_the_rescue_has_the_text_of_an_open_box_while_a_sync_holds_the_tree() {
    let _held = HeldClock::new();
    let (mut app, d) = window("rescue");
    type_in_box(&mut app, TYPED);
    let tree = app.sync.tree.try_hold().expect("the tree is free");
    let (items, problems) = app.buffers_to_rescue();
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(items.len(), 1, "the drawing is rescued");
    assert_eq!(items[0].0, Path::new(REL));
    let rescued = Scene::from_file_text(Path::new(REL), &String::from_utf8(items[0].1.clone()).unwrap()).unwrap();
    assert_eq!(rescued.live().find(|e| e.id == "s5").and_then(|e| e.text.as_deref()), Some(TYPED));
    let (paths, _) = app.rescue_unsaved();
    assert_eq!(paths.len(), 1);
    assert_eq!(s5_in(&paths[0]).as_deref(), Some(TYPED), "the file in the recovery folder has it");
    assert_eq!(s5_on_disk(&d).as_deref(), Some("Note"), "the vault was not written under the held tree");
    drop(tree);
}

/// The sample drawing with only its first `n` elements, as another program would write it.
fn outside_version(n: usize) -> String {
    let mut s = Scene::parse(SAMPLE_SCENE).unwrap();
    s.elements.truncate(n);
    s.to_json()
}

/// Files of the folder whose name starts with `prefix`.
fn names(dir: &Path, prefix: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(prefix)).collect();
    v.sort();
    v
}

// spec: DATA-009, DATA-031, DATA-002, DATA-003
#[test]
fn data_031_an_outside_change_does_not_reload_a_drawing_with_a_typed_box_and_the_save_makes_a_conflict_copy_with_the_text() {
    let _held = HeldClock::new();
    let (mut app, d) = window("outside");
    type_in_box(&mut app, TYPED);
    crate::fsutil::write_atomic(&d.join(REL), outside_version(3).as_bytes()).unwrap();
    app.rescan();
    let open = doc(&mut app);
    assert!(open.dirty && open.box_is_open() && open.edited_text() == Some(TYPED), "the drawing and its box were not replaced");
    assert_eq!(open.scene.elements.len(), 5);
    pass(autosave_wait());
    app.autosave();
    let copies = names(&d, "D (conflict ");
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert_eq!(s5_in(&d.join(&copies[0])).as_deref(), Some(TYPED), "the typed text is in the conflict copy");
    assert_eq!(Scene::parse(&crate::fsutil::read_to_string(d.join(REL)).unwrap()).unwrap().elements.len(), 3, "the other program's version stays");
    let open = doc(&mut app);
    assert!(!open.dirty && !open.box_is_open() && open.scene.elements.len() == 3, "the drawing takes the other version and the box is closed, not pointing at another element");
}

// spec: DATA-031, DATA-001
#[test]
fn data_031_a_box_that_was_opened_and_not_changed_writes_nothing() {
    let _held = HeldClock::new();
    let (mut app, d) = window("unchanged");
    let before = crate::fsutil::read_to_string(d.join(REL)).unwrap();
    type_in_box(&mut app, "Note");
    assert!(!doc(&mut app).dirty && app.autosave_due().is_none(), "nothing is unsaved");
    pass(autosave_limit() * 2);
    app.autosave();
    eframe::App::on_exit(&mut app);
    assert_eq!(crate::fsutil::read_to_string(d.join(REL)).unwrap(), before, "the file is byte for byte as it was");
    assert!(!d.join("recovery-root").exists());
}

// spec: DATA-031
#[test]
fn data_031_a_box_that_was_emptied_is_saved_as_closing_it_would_and_typing_on_is_saved_again() {
    let _held = HeldClock::new();
    let (mut app, d) = window("emptied");
    type_in_box(&mut app, "");
    assert!(doc(&mut app).dirty);
    pass(autosave_wait());
    app.autosave();
    assert_eq!(s5_on_disk(&d), None, "the text is deleted in the file, as closing an empty box does");
    assert!(doc(&mut app).box_is_open(), "the box is still open");
    type_in_box(&mut app, "again");
    pass(autosave_wait());
    app.autosave();
    assert_eq!(s5_on_disk(&d).as_deref(), Some("again"));
}

// spec: DATA-031
#[test]
fn data_031_the_text_box_of_an_obsidian_plugin_drawing_is_saved_in_its_layout() {
    let _held = HeldClock::new();
    let d = test_dir::TestDir::new("drawtext-plugin");
    let rel = Path::new("P.excalidraw.md");
    crate::fsutil::write_atomic(&d.join(rel), include_str!("../testdata/plugin-drawing.excalidraw.md").as_bytes()).unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    app.open(rel, false);
    let open = app.drawings.get_mut(rel).expect("the plugin drawing is open as a drawing");
    let id = open.scene.live().find(|e| e.text.as_deref() == Some("circle")).unwrap().id.clone();
    open.edit_text_for_test(&id);
    open.type_in_box_for_test("Kreis box");
    pass(autosave_wait());
    app.autosave();
    let saved = crate::fsutil::read_to_string(d.join(rel)).unwrap();
    assert!(saved.contains("Kreis box ^") && saved.starts_with("---\n\nexcalidraw-plugin: parsed"), "{saved}");
    assert!(app.drawings[rel].box_is_open());
}

// spec: DRAW-003, DRAW-009
#[test]
fn draw_003_the_autosave_after_an_edit_keeps_every_arrow_of_the_file() {
    use crate::drawing::keep_tests::{assert_kept, files, show_and_edit_elsewhere};
    let _held = HeldClock::new();
    for (name, text) in files() {
        let d = test_dir::TestDir::new("drawkeep-save");
        crate::fsutil::write_atomic(&d.join(name), text.as_bytes()).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
        app.recovery.root = d.join("recovery-root");
        app.open(Path::new(name), false);
        show_and_edit_elsewhere(app.drawings.get_mut(Path::new(name)).expect("the drawing is open"));
        app.autosave();
        pass(autosave_wait());
        app.autosave();
        let on_disk = crate::fsutil::read_to_string(&d.join(name)).unwrap();
        assert_ne!(on_disk, text, "{name}: the edit is saved");
        assert_kept(name, &text, &on_disk);
    }
}
