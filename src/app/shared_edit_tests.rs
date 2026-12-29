//! The question before a shared file is changed or deleted, driven in the real window (VAULT-063
//! to VAULT-066, ADR-0063 §5, #999): the drawing editor's save, the dialog's buttons and the
//! trash dialog.

use super::*;
use crate::ui_test_support::Headless;
use eframe::egui::{Event, Key, Modifiers, PointerButton};

const ALL: &str = "Change it for all these notes";
const COPY: &str = "Make a copy for this note";

fn scene(n: usize) -> String {
    let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    s.elements.truncate(n);
    s.to_json()
}

/// A vault with these files and the window on it.
fn window(tag: &str, files: &[(&str, &str)]) -> (ShaleApp, Headless, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("shared-edit-app-{tag}"));
    for (name, text) in files {
        let p = d.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, text.as_bytes()).unwrap();
    }
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    let mut hl = Headless::new_held();
    hl.settle(&mut app);
    (app, hl, d)
}

/// The open drawing `rel` with an edit (fewer elements) that is not saved yet.
fn edit(app: &mut ShaleApp, rel: &str) {
    app.open(Path::new(rel), false);
    let doc = app.drawings.get_mut(Path::new(rel)).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
}

fn on_disk(d: &Path, rel: &str) -> String {
    crate::fsutil::read_to_string(d.join(rel)).unwrap()
}

fn click(app: &mut ShaleApp, hl: &mut Headless, label: &str) {
    let r = hl.find_label(app, label);
    hl.click(app, r.center(), PointerButton::Primary);
}

fn shown(app: &mut ShaleApp, hl: &mut Headless, label: &str) -> bool {
    hl.try_label(app, label).is_some()
}

fn key(hl: &mut Headless, app: &mut ShaleApp, key: Key) {
    hl.frame(app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    hl.frame(app, vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
}

/// Two notes that show `D.excalidraw` and two that show `E.excalidraw`.
fn four_notes(scene_text: &str) -> Vec<(&'static str, String)> {
    vec![
        ("A.md", "A shows ![[D.excalidraw]]\n".into()),
        ("B.md", "B shows ![[D.excalidraw]]\n".into()),
        ("A2.md", "![[E.excalidraw]]\n".into()),
        ("B2.md", "![[E.excalidraw]]\n".into()),
        ("D.excalidraw", scene_text.into()),
        ("E.excalidraw", scene_text.into()),
    ]
}

fn borrowed<'a>(v: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    v.iter().map(|(n, t)| (*n, t.as_str())).collect()
}

// spec: VAULT-063
#[test]
fn vault_063_a_drawing_that_two_notes_link_is_not_written_before_the_answer_and_lists_both() {
    let f = four_notes(&scene(3));
    let (mut app, mut hl, d) = window("ask", &borrowed(&f));
    let before = on_disk(&d, "D.excalidraw");
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    assert_eq!(on_disk(&d, "D.excalidraw"), before, "nothing is written before the answer");
    let q = app.shared_edit.asking.clone().expect("the question is open");
    assert_eq!(q.linkers, [PathBuf::from("A.md"), PathBuf::from("B.md")]);
    hl.frames(&mut app, 3);
    assert!(shown(&mut app, &mut hl, ALL) && shown(&mut app, &mut hl, "Cancel"));
    assert!(hl.text.iter().any(|(t, _)| t == "A.md") && hl.text.iter().any(|(t, _)| t == "B.md"), "every linking note is listed");
    // a save while the question is open still writes nothing
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    assert_eq!(on_disk(&d, "D.excalidraw"), before);
}

// spec: VAULT-063
#[test]
fn vault_063_a_drawing_that_one_note_links_is_saved_without_a_question() {
    let (mut app, _hl, d) = window("one", &[("A.md", "![[D.excalidraw]]\n"), ("D.excalidraw", &scene(3))]);
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    assert!(app.shared_edit.asking.is_none());
    assert_ne!(on_disk(&d, "D.excalidraw"), scene(3), "written");
}

// spec: VAULT-063
#[test]
fn vault_063_change_it_for_all_writes_the_file_in_place_and_does_not_ask_again_while_it_is_open() {
    let f = four_notes(&scene(3));
    let (mut app, mut hl, d) = window("all", &borrowed(&f));
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    hl.frames(&mut app, 3);
    click(&mut app, &mut hl, ALL);
    hl.frames(&mut app, 2);
    assert!(app.shared_edit.asking.is_none());
    assert_ne!(on_disk(&d, "D.excalidraw"), scene(3), "the file changed in place");
    assert_eq!(on_disk(&d, "A.md"), "A shows ![[D.excalidraw]]\n");
    // the next save of the same open drawing writes at once
    let doc = app.drawings.get_mut(Path::new("D.excalidraw")).unwrap();
    doc.scene.elements.clear();
    doc.dirty = true;
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    assert!(app.shared_edit.asking.is_none());
    assert!(!app.drawings[Path::new("D.excalidraw")].dirty);
}

// spec: VAULT-063
#[test]
fn vault_063_cancel_and_escape_keep_the_file_as_it_was() {
    let f = four_notes(&scene(3));
    let (mut app, mut hl, d) = window("cancel", &borrowed(&f));
    let before = on_disk(&d, "D.excalidraw");
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    hl.frames(&mut app, 3);
    click(&mut app, &mut hl, "Cancel");
    hl.frames(&mut app, 2);
    assert!(app.shared_edit.asking.is_none());
    assert_eq!(on_disk(&d, "D.excalidraw"), before);
    assert!(!app.drawings[Path::new("D.excalidraw")].dirty, "the buffer shows the file again, so the autosave does not ask in a loop");
    // Esc is Cancel too
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    hl.frames(&mut app, 3);
    key(&mut hl, &mut app, Key::Escape);
    hl.frames(&mut app, 2);
    assert!(app.shared_edit.asking.is_none());
    assert_eq!(on_disk(&d, "D.excalidraw"), before);
}

// spec: VAULT-066
#[test]
fn vault_066_enter_does_not_answer_the_question() {
    let f = four_notes(&scene(3));
    let (mut app, mut hl, d) = window("enter", &borrowed(&f));
    let before = on_disk(&d, "D.excalidraw");
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    hl.frames(&mut app, 3);
    key(&mut hl, &mut app, Key::Enter);
    hl.frames(&mut app, 2);
    assert!(app.shared_edit.asking.is_some(), "the question is still open");
    assert_eq!(on_disk(&d, "D.excalidraw"), before);
}

// spec: VAULT-064
#[test]
fn vault_064_make_a_copy_saves_a_new_file_and_rewrites_only_this_notes_link() {
    let f = four_notes(&scene(3));
    let (mut app, mut hl, d) = window("copy", &borrowed(&f));
    let before = on_disk(&d, "D.excalidraw");
    // the drawing is opened from note B: the copy is for B
    app.open(Path::new("B.md"), false);
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    assert_eq!(app.shared_edit.asking.as_ref().and_then(|q| q.context.clone()), Some(PathBuf::from("B.md")));
    hl.frames(&mut app, 3);
    click(&mut app, &mut hl, COPY);
    hl.frames(&mut app, 2);
    assert_eq!(on_disk(&d, "D.excalidraw"), before, "the shared file keeps its bytes");
    assert_eq!(on_disk(&d, "A.md"), "A shows ![[D.excalidraw]]\n", "the other note keeps the old file");
    let b = on_disk(&d, "B.md");
    assert!(b.contains("B shows ![[z_media/") && b.contains("D.excalidraw]]"), "B's link follows the copy: {b}");
    let copy = app.vault.as_ref().unwrap().files.iter().map(|f| f.rel.clone()).find(|r| r.starts_with("z_media") && r.to_string_lossy().ends_with(".excalidraw")).expect("the copy is in the media folder");
    assert_ne!(on_disk(&d, &crate::vault::rel_to_string(&copy)), before, "the edit is in the copy");
    assert!(!app.drawings[Path::new("D.excalidraw")].dirty, "the shared file's buffer shows the file again");
}

// spec: VAULT-066
#[test]
fn vault_066_a_batch_offers_the_same_for_the_rest_and_remembers_the_tick_for_the_next_files() {
    let f = four_notes(&scene(3));
    let (mut app, mut hl, d) = window("batch", &borrowed(&f));
    app.begin_shared_batch();
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    hl.frames(&mut app, 3);
    assert!(shown(&mut app, &mut hl, "The same for the rest of this batch"), "a batch offers the tick");
    assert!(!app.shared_edit.asking.as_ref().unwrap().remember, "not ticked by default");
    click(&mut app, &mut hl, "The same for the rest of this batch");
    click(&mut app, &mut hl, ALL);
    hl.frames(&mut app, 2);
    assert_ne!(on_disk(&d, "D.excalidraw"), scene(3));
    // the next shared file of the batch is written without a question
    edit(&mut app, "E.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("E.excalidraw"));
    assert!(app.shared_edit.asking.is_none());
    assert_ne!(on_disk(&d, "E.excalidraw"), scene(3));
}

// spec: VAULT-066
#[test]
fn vault_066_cancel_stops_the_batch_and_keeps_the_files_done_so_far() {
    let f = four_notes(&scene(3));
    let (mut app, mut hl, d) = window("batch-cancel", &borrowed(&f));
    app.begin_shared_batch();
    // the first file is answered, without the tick
    edit(&mut app, "D.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    hl.frames(&mut app, 3);
    click(&mut app, &mut hl, ALL);
    hl.frames(&mut app, 2);
    let done = on_disk(&d, "D.excalidraw");
    assert_ne!(done, scene(3));
    // the second asks again, and Cancel stops the batch
    edit(&mut app, "E.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("E.excalidraw"));
    hl.frames(&mut app, 3);
    assert!(app.shared_edit.asking.is_some(), "an answer without the tick is for one file");
    click(&mut app, &mut hl, "Cancel");
    hl.frames(&mut app, 2);
    assert_eq!(on_disk(&d, "E.excalidraw"), scene(3));
    assert_eq!(on_disk(&d, "D.excalidraw"), done, "the file done so far is kept");
    // nothing more is written or asked in the stopped batch
    edit(&mut app, "E.excalidraw");
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("E.excalidraw"));
    hl.frames(&mut app, 2);
    assert!(app.shared_edit.asking.is_none());
    assert_eq!(on_disk(&d, "E.excalidraw"), scene(3));
}

// spec: VAULT-065
#[test]
fn vault_065_the_trash_dialog_names_the_notes_that_link_the_file_and_cancel_keeps_it() {
    let (mut app, mut hl, d) = window("trash", &[("A.md", "![[pic.png]]\n"), ("B.md", "[[pic.png]]\n"), ("pic.png", "x"), ("lone.png", "y")]);
    app.modal = Some(Modal::ConfirmTrash { rel: PathBuf::from("pic.png") });
    hl.frames(&mut app, 3);
    assert!(hl.text.iter().any(|(t, _)| t.starts_with("These notes link this file")), "{:?}", hl.text);
    assert!(hl.text.iter().any(|(t, _)| t == "A.md") && hl.text.iter().any(|(t, _)| t == "B.md"));
    click(&mut app, &mut hl, "Cancel");
    assert!(app.modal.is_none() && d.join("pic.png").exists(), "Cancel keeps the file");
    // a file no note links to goes as before, with no list
    app.modal = Some(Modal::ConfirmTrash { rel: PathBuf::from("lone.png") });
    hl.frames(&mut app, 3);
    assert!(!hl.text.iter().any(|(t, _)| t.contains("link this file")), "{:?}", hl.text);
    click(&mut app, &mut hl, "Move to trash");
    app.finish_move_job();
    assert!(!d.join("lone.png").exists());
}

// spec: SYNC-161
#[test]
fn sync_161_a_copy_for_one_note_is_not_made_while_the_files_are_busy_and_the_edit_stays() {
    let text = scene(3);
    let (mut app, _hl, d) = window("busy-copy", &[("D.excalidraw", &text), ("A.md", "![[D.excalidraw]]\n"), ("B.md", "![[D.excalidraw]]\n")]);
    app.sync.tree_wait = Some(std::time::Duration::from_millis(50));
    edit(&mut app, "D.excalidraw");
    let files = || std::fs::read_dir(&*d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".excalidraw")).count();
    let lock = app.sync.tree.try_hold().expect("the files are free");
    app.save_copy_for_note(Path::new("D.excalidraw"), Path::new("A.md"));
    assert_eq!(files(), 1, "no copy was made");
    assert_eq!(on_disk(&d, "A.md"), "![[D.excalidraw]]\n");
    assert_eq!(on_disk(&d, "D.excalidraw"), text, "the shared file is not changed");
    assert!(app.drawings[Path::new("D.excalidraw")].dirty, "the edit is still to be saved");
    drop(lock);
    app.save_copy_for_note(Path::new("D.excalidraw"), Path::new("A.md"));
    assert_ne!(on_disk(&d, "A.md"), "![[D.excalidraw]]\n", "the note's link follows the copy: {:?}", app.toasts);
    assert_eq!(on_disk(&d, "D.excalidraw"), text);
}

// spec: SYNC-161, VAULT-063
#[test]
fn sync_161_change_it_for_all_while_the_files_are_busy_keeps_the_edit_and_saves_it_later_without_asking_again() {
    let text = scene(3);
    let (mut app, _hl, d) = window("busy-all", &[("D.excalidraw", &text), ("A.md", "![[D.excalidraw]]\n"), ("B.md", "![[D.excalidraw]]\n")]);
    edit(&mut app, "D.excalidraw");
    let lock = app.sync.tree.try_hold().expect("the files are free");
    app.finish_shared_edit(Path::new("D.excalidraw"), crate::media::shared_edit::Reply::All);
    assert_eq!(on_disk(&d, "D.excalidraw"), text, "nothing was written");
    assert!(app.drawings[Path::new("D.excalidraw")].dirty, "the edit is still to be saved");
    drop(lock);
    app.save_drawing(crate::git::TreeGuard::shared_test(), Path::new("D.excalidraw"));
    assert!(app.shared_edit.asking.is_none(), "the answer is remembered");
    assert_ne!(on_disk(&d, "D.excalidraw"), text);
    assert!(!app.drawings[Path::new("D.excalidraw")].dirty);
}
