//! A file that Shale itself changes on disk never replaces an open buffer that has unsaved edits (#1372, DATA-003, DATA-009, VAULT-016, VAULT-042):
//! the buffer keeps its text and its old base, so its next save finds the file changed and writes the edits to a conflict copy, and the file stays as
//! it is. No clock and no permissions are needed to make a buffer unsavable: a note in Windows-1252 that was given an `Ł`, which that set cannot hold.

use super::*;
use crate::encoding::Charset::Windows1252;
use crate::text_view::ui::Act;
use crate::ui_test_support::Headless;
use eframe::egui::PointerButton;

fn app_in(tag: &str, files: &[(&str, &[u8])]) -> (ShaleApp, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("buffers-reload-{tag}"));
    for (name, bytes) in files {
        let p = d.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&p, bytes).unwrap();
    }
    let app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
    (app, d)
}

/// `text` in Windows-1252, as a note of that set is on disk.
fn cp(text: &str) -> Vec<u8> {
    Windows1252.encode_single(text).unwrap()
}

/// Put `text` into the buffer of the note `rel` as typing does: unsaved, and due for the autosave. The index keeps what the file holds.
fn type_note(app: &mut ShaleApp, rel: &str, text: &str) {
    let doc = app.notes.get_mut(Path::new(rel)).expect("the note is open");
    doc.text = text.to_string().into();
    doc.dirty = true;
    doc.last_edit = Instant::now() - Duration::from_secs(5);
}

fn note_state(app: &ShaleApp, rel: &str) -> (String, bool) {
    let doc = &app.notes[Path::new(rel)];
    (doc.text.to_string(), doc.dirty)
}

/// The conflict copies in the folder `d`, by name.
fn copies(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| n.contains("conflict")).collect();
    v.sort();
    v
}

fn toasted(app: &ShaleApp, part: &str) -> bool {
    app.toasts.iter().any(|(t, _)| t.contains(part))
}

// spec: DATA-009, DATA-003, VAULT-016, VAULT-042
#[test]
fn data_009_a_rename_keeps_the_unsaved_note_whose_links_it_rewrote_and_the_next_save_is_a_conflict_copy_while_a_saved_note_follows_the_file() {
    let (mut app, d) = app_in("rename-note", &[("Target.md", b"target\n"), ("Old.md", &cp("see [[Target]] café\n")), ("Clean.md", b"see [[Target]]\n")]);
    app.open(Path::new("Old.md"), false);
    app.open(Path::new("Clean.md"), false);
    // Ł is not in Windows-1252: this buffer cannot be saved, so the flush of the rename leaves it as it is
    type_note(&mut app, "Old.md", "see [[Target]] café Ł\n");
    // the window refuses the move (VAULT-076); the rename that does not save first keeps the buffer
    assert!(app.rename(Path::new("Target.md"), "Ziel").unwrap_err().contains("Old.md"));
    assert!(d.join("Target.md").exists() && !d.join("Ziel.md").exists());
    app.rename_path(Path::new("Target.md"), Path::new("Ziel.md")).unwrap();
    assert_eq!(std::fs::read(d.join("Old.md")).unwrap(), cp("see [[Ziel]] café\n"), "the rename rewrote the link in the file, still in Windows-1252");
    assert_eq!(note_state(&app, "Old.md"), ("see [[Target]] café Ł\n".to_string(), true), "the unsaved buffer was not replaced by the file");
    assert_eq!(note_state(&app, "Clean.md"), ("see [[Ziel]]\n".to_string(), false), "a note without edits shows the rewritten file");
    // the person takes the Ł out: the next save finds the file changed, keeps the edits in a copy and leaves the file as the rename wrote it
    let fixed = "see [[Target]] café, typed\n";
    type_note(&mut app, "Old.md", fixed);
    app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Old.md"));
    let found = copies(&d);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(std::fs::read(d.join(&found[0])).unwrap(), cp(fixed), "the edits are in the copy");
    assert_eq!(std::fs::read(d.join("Old.md")).unwrap(), cp("see [[Ziel]] café\n"), "the file stays as the rename wrote it");
}

fn scene(n: usize) -> String {
    let mut s = crate::drawing::Scene::parse(crate::drawing::SAMPLE_SCENE).unwrap();
    s.elements.truncate(n);
    s.to_json()
}

// spec: DATA-009, DATA-003, VAULT-016, VAULT-063
#[test]
fn data_009_a_drawing_that_could_not_be_saved_is_not_replaced_when_its_file_is_rewritten_and_the_answer_makes_a_conflict_copy() {
    let (mut app, d) = app_in("rename-drawing", &[("A.md", b"![[D.excalidraw]]\n"), ("B.md", b"![[D.excalidraw]]\n"), ("D.excalidraw", scene(3).as_bytes())]);
    let mut hl = Headless::new_held();
    hl.settle(&mut app);
    let rel = Path::new("D.excalidraw");
    app.open(rel, false);
    let doc = app.drawings.get_mut(rel).unwrap();
    doc.scene.elements.truncate(1);
    doc.dirty = true;
    // two notes show it: the save waits for the answer, so the buffer is unsaved
    app.save_drawing(crate::git::TreeGuard::shared_test(), rel);
    assert!(app.shared_edit.asking.is_some(), "the question is open");
    // the file is rewritten (as the links of a rename are) and the move is followed
    std::fs::write(d.join("D.excalidraw"), scene(2)).unwrap();
    app.after_move(Path::new("Target.md"), Path::new("Moved.md"), false, &[rel.to_path_buf()]);
    let doc = &app.drawings[rel];
    assert_eq!((doc.scene.elements.len(), doc.dirty), (1, true), "the unsaved drawing was not replaced by the file");
    // "Change it for all": the save finds the file changed, keeps the edit in a copy, and the file stays
    hl.frames(&mut app, 3);
    let button = hl.find_label(&mut app, "Change it for all these notes");
    hl.click(&mut app, button.center(), PointerButton::Primary);
    hl.frames(&mut app, 2);
    assert_eq!(std::fs::read_to_string(d.join("D.excalidraw")).unwrap(), scene(2), "the rewritten file stays");
    let found = copies(&d);
    assert_eq!(found.len(), 1, "{found:?}");
    let kept = crate::drawing::Scene::parse(&std::fs::read_to_string(d.join(&found[0])).unwrap()).unwrap();
    assert_eq!(kept.elements.len(), 1, "the edit is in the copy");
    let doc = &app.drawings[rel];
    assert_eq!((doc.scene.elements.len(), doc.dirty), (2, false), "the buffer takes the file after the copy was written");
}

// spec: DATA-009, DATA-003, EDIT-315
#[test]
fn data_009_reload_buffer_keeps_a_text_buffer_that_could_not_be_saved_and_save_as_utf8_then_makes_a_conflict_copy() {
    let (mut app, d) = app_in("text", &[("T.txt", b"caf\xe9\n"), ("C.txt", b"clean\n")]);
    for rel in ["T.txt", "C.txt"] {
        app.open(Path::new(rel), false);
        let abs = d.join(rel);
        app.text_tabs.entry(PathBuf::from(rel)).or_default().take_disk(&abs);
    }
    let doc = app.text_tabs.get_mut(Path::new("T.txt")).and_then(|t| t.doc.as_mut()).unwrap();
    doc.text = "café Ł\n".into();
    doc.dirty = true;
    std::fs::write(d.join("T.txt"), b"caf\xe9 changed\n").unwrap();
    std::fs::write(d.join("C.txt"), b"clean, changed\n").unwrap();
    // break line: the early `return` on `dirty` in `TextTab::take_disk` (src/text_view/ui.rs) removed: T.txt takes the file and its unsaved text is lost
    for rel in ["T.txt", "C.txt"] {
        app.reload_buffer(Path::new(rel));
    }
    let state = |app: &ShaleApp, rel: &str| app.text_tabs[Path::new(rel)].doc.as_ref().map(|d| (d.text.to_string(), d.dirty)).unwrap();
    assert_eq!(state(&app, "T.txt"), ("café Ł\n".to_string(), true), "the unsaved text is kept");
    assert_eq!(state(&app, "C.txt"), ("clean, changed\n".to_string(), false), "a buffer without edits takes the file");
    // Save as UTF-8: the file changed since the buffer was read, so the text goes to a copy and the file stays
    app.text_act(Path::new("T.txt"), &d.join("T.txt"), Act::SaveUtf8);
    let found = copies(&d);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(std::fs::read(d.join(&found[0])).unwrap(), "café Ł\n".as_bytes(), "the edits are in the copy");
    assert_eq!(std::fs::read(d.join("T.txt")).unwrap(), b"caf\xe9 changed\n", "the other version stays in the file");
}

// spec: DATA-009, LINK-012
#[test]
fn data_009_fix_link_keeps_the_unsaved_note_and_the_next_save_is_a_conflict_copy() {
    let (mut app, d) = app_in("fix-link", &[("A/Target.md", b"a\n"), ("B/Target.md", b"b\n"), ("Moved.md", &cp("see [[Old/Target]] café\n"))]);
    app.open(Path::new("Moved.md"), false);
    assert_eq!(note_state(&app, "Moved.md").0, "see [[Old/Target]] café\n", "two candidates: not fixed by itself");
    type_note(&mut app, "Moved.md", "see [[Old/Target]] café Ł\n");
    app.fix_link(Path::new("Moved.md"), "Old/Target", Path::new("A/Target.md"));
    assert_eq!(note_state(&app, "Moved.md"), ("see [[Old/Target]] café Ł\n".to_string(), true), "the buffer was not replaced by the fixed file");
    assert_ne!(std::fs::read(d.join("Moved.md")).unwrap(), cp("see [[Old/Target]] café\n"), "the link was fixed in the file");
    let disk = std::fs::read(d.join("Moved.md")).unwrap();
    let fixed = "see [[Old/Target]] café, typed\n";
    type_note(&mut app, "Moved.md", fixed);
    app.save_note(crate::git::TreeGuard::shared_test(), Path::new("Moved.md"));
    let found = copies(&d);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(std::fs::read(d.join(&found[0])).unwrap(), cp(fixed), "the edits are in the copy");
    assert_eq!(std::fs::read(d.join("Moved.md")).unwrap(), disk, "the fixed file stays");
}

// spec: TPL-023, DATA-009
#[test]
fn tpl_023_restoring_the_original_is_refused_while_the_copy_has_unsaved_edits_and_nothing_is_dropped() {
    let (mut app, d) = app_in("template", &[("Note.md", b"x\n")]);
    let id = crate::templates::shipped().iter().flat_map(|s| s.offered()).map(|o| o.key).next().expect("a shipped template");
    app.edit_template(&id);
    let rel = crate::templates::copy_rel(&id);
    // the copy is a note in Windows-1252, and the buffer holds an Ł: it cannot be saved
    std::fs::write(d.join(&rel), cp("template café\n")).unwrap();
    app.vault.as_mut().unwrap().rescan();
    app.notes.remove(&rel);
    app.open(&rel, false);
    let name = rel_to_string(&rel);
    type_note(&mut app, &name, "template café Ł\n");
    app.restore_template(&id);
    assert!(toasted(&app, "has changes that could not be saved, so the original is not restored over it"), "{:?}", app.toasts);
    assert_eq!(note_state(&app, &name), ("template café Ł\n".to_string(), true), "the buffer is still there with its text");
    assert_eq!(std::fs::read(d.join(&rel)).unwrap(), cp("template café\n"), "the copy is not in the trash");
    assert!(app.trashed.is_empty());
}

// spec: DATA-009, BOOK-026
#[test]
fn data_009_a_failed_save_of_a_property_puts_the_text_back_and_the_buffer_is_unsaved_exactly_if_it_was() {
    let (mut app, d) = app_in("property", &[("N.md", &cp("café\n")), ("M.md", &cp("café\n"))]);
    app.open(Path::new("N.md"), false);
    app.open(Path::new("M.md"), false);
    // typed earlier and not saved (an Ł the set cannot hold): the choice is not kept, and the typing stays unsaved
    type_note(&mut app, "N.md", "café Ł\n");
    let err = app.set_note_property_checked(Path::new("N.md"), "choice", Some("true")).unwrap_err();
    assert!(err.contains("could not be saved, so the choice is not kept"), "{err}");
    assert_eq!(note_state(&app, "N.md"), ("café Ł\n".to_string(), true), "the earlier typing is unsaved, as it was");
    assert_eq!(std::fs::read(d.join("N.md")).unwrap(), cp("café\n"), "nothing was written");
    // the person takes the Ł out: the next save writes the note (the file did not change, so no conflict)
    type_note(&mut app, "N.md", "café, typed\n");
    app.save_note(crate::git::TreeGuard::shared_test(), Path::new("N.md"));
    assert!(copies(&d).is_empty() && !note_state(&app, "N.md").1, "saved in place");
    // a note without unsaved edits that cannot take the value: it stays saved and without the choice
    assert!(app.set_note_property_checked(Path::new("M.md"), "choice", Some("Ł")).is_err());
    assert_eq!(note_state(&app, "M.md"), ("café\n".to_string(), false));
    assert!(app.notes[Path::new("M.md")].save_error.is_none());
}
