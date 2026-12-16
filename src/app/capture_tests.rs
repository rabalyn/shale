//! A capture says "Captured" only when the text is in the note (DATA-018, #1373), and an import that holds the tree lock
//! adds its links without taking the lock again (DATA-018).

use super::*;
use crate::app::Options;
use crate::templates::capture::Back;
use std::time::Duration;

fn app_on(root: &Path) -> ShaleApp {
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false);
    app.cfg.date_prefix_new_notes = false;
    // the wait for the tree lock is short: the lock is held by the test for the whole time
    app.sync.tree_wait = Some(Duration::from_millis(5));
    app
}

fn window(rel: &Path, text: &str) -> Window {
    let dest = Dest::Note { rel: rel.to_path_buf(), spot: Spot::Heading { path: vec!["Inbox".to_string()], prepend: false } };
    Window::new("Todo".to_string(), dest, text.to_string(), 0, Back { pane: 0, tab: 0, note: None, cursor: None })
}

// spec: DATA-018
#[test]
fn data_018_a_capture_into_an_open_note_that_could_not_be_written_is_an_error_and_keeps_the_text() {
    let root = test_dir::TestDir::new("capture-lock");
    crate::fsutil::write_atomic(&root.join("Tasks.md"), b"# Inbox\n").unwrap();
    let mut app = app_on(&root);
    app.open(Path::new("Tasks.md"), false);
    let rel = Path::new("Tasks.md");
    let w = window(rel, "buy milk");
    let before = app.notes[rel].text.to_string();
    {
        // the sync is changing files: the window cannot write
        let _held = app.sync.tree.try_hold().expect("the lock is free");
        let got = app.capture_write(&w);
        assert!(got.is_err(), "nothing was written, so the capture is no success: {got:?}");
        assert_eq!(app.notes[rel].text.to_string(), before, "the buffer is untouched");
    }
    // the window kept its text: Done once more writes it
    assert_eq!(w.text, "buy milk");
    let got = app.capture_write(&w);
    assert!(got.is_ok(), "{got:?}");
    assert!(app.notes[rel].text.contains("buy milk"), "{}", app.notes[rel].text);
}

// spec: DATA-018
#[test]
fn data_018_a_capture_into_a_note_that_cannot_be_read_is_an_error() {
    let root = test_dir::TestDir::new("capture-unreadable");
    crate::fsutil::write_atomic(&root.join("Tasks.md"), b"# Inbox\n").unwrap();
    let mut app = app_on(&root);
    app.open(Path::new("Tasks.md"), false);
    let rel = Path::new("Tasks.md");
    app.notes.get_mut(rel).unwrap().unreadable = Some("not text".to_string());
    assert!(app.capture_write(&window(rel, "x")).is_err());
}

/// The bytes of `Tasks.md` of `root`: one byte order mark at the start and not a second one, and the text after it.
fn marked_text_of_tasks(root: &Path) -> String {
    let bytes = std::fs::read(root.join("Tasks.md")).unwrap();
    assert!(bytes.starts_with("\u{feff}".as_bytes()) && !bytes[3..].starts_with("\u{feff}".as_bytes()), "one mark at the start: {:?}", String::from_utf8_lossy(&bytes));
    String::from_utf8(bytes[3..].to_vec()).unwrap()
}

// spec: DATA-018, DATA-026
#[test]
fn data_026_a_capture_into_a_closed_note_with_a_byte_order_mark_adds_the_text_and_keeps_the_mark_once() {
    let root = test_dir::TestDir::new("capture-mark-closed");
    // (the window opens `Welcome.md` at its start, so `Tasks.md` stays closed)
    crate::fsutil::write_atomic(&root.join("Welcome.md"), b"# Welcome\n").unwrap();
    crate::fsutil::write_atomic(&root.join("Tasks.md"), "\u{feff}# Inbox\n- old\n".as_bytes()).unwrap();
    let mut app = app_on(&root);
    let rel = Path::new("Tasks.md");
    assert!(!app.notes.contains_key(rel), "the test needs a note that is not open");
    // the break: in `capture_into` (closed note) let `edit_note` write with the form `None` (`vault.rs`, `edit_note`: `read.form` replaced), the mark is lost; or read the text with `fsutil::read_to_string`: the heading is not found at its place
    app.capture_write(&window(rel, "buy milk")).unwrap();
    let text = marked_text_of_tasks(&root);
    assert!(text.contains("# Inbox\n") && text.contains("buy milk") && text.contains("- old\n"), "{text:?}");
}

// spec: DATA-018, DATA-026
#[test]
fn data_026_a_capture_into_an_open_note_with_a_byte_order_mark_adds_the_text_and_the_saved_file_keeps_the_mark_once() {
    let root = test_dir::TestDir::new("capture-mark-open");
    crate::fsutil::write_atomic(&root.join("Tasks.md"), "\u{feff}# Inbox\n- old\n".as_bytes()).unwrap();
    let mut app = app_on(&root);
    let rel = Path::new("Tasks.md");
    app.open(rel, false);
    assert!(!app.notes[rel].text.contains('\u{feff}'), "the buffer holds no mark");
    // the break: the save of the buffer (`save_checked`, `write_form`) uses no mark: the saved file has none
    app.capture_write(&window(rel, "buy milk")).unwrap();
    app.flush_all();
    assert!(app.notes[rel].text.contains("buy milk") && !app.notes[rel].dirty);
    let text = marked_text_of_tasks(&root);
    assert!(text.contains("# Inbox\n") && text.contains("buy milk") && text.contains("- old\n"), "{text:?}");
}

/// A vault with a note `Welcome.md`, which the window opens at its start, and the note `Index.md`, which stays closed.
fn vault_with_a_closed_note(tag: &str) -> (test_dir::TestDir, ShaleApp) {
    let root = test_dir::TestDir::new(tag);
    crate::fsutil::write_atomic(&root.join("Welcome.md"), b"# Welcome\n").unwrap();
    crate::fsutil::write_atomic(&root.join("Index.md"), b"# Index\n").unwrap();
    let app = app_on(&root);
    assert!(!app.notes.contains_key(Path::new("Index.md")), "the test needs a note that is not open");
    (root, app)
}

// spec: DATA-018
#[test]
fn data_018_the_links_of_an_import_that_holds_the_tree_lock_are_added_to_a_closed_note() {
    let (root, mut app) = vault_with_a_closed_note("capture-links-held");
    // the import holds the lock (a mail in a thread, a re-import) and passes its guard on
    let held = app.sync.tree.try_hold().expect("the lock is free");
    app.add_links(Path::new("Index.md"), &[PathBuf::from("New.md")], &[], &[], &[], Some(&held));
    drop(held);
    let text = crate::fsutil::read_to_string(root.join("Index.md")).unwrap();
    assert!(text.contains("- [[New]]\n"), "{text}");
}

// spec: DATA-018
#[test]
fn data_018_links_that_wait_for_the_tree_lock_go_into_a_buffer_and_are_saved_when_it_is_free() {
    let (root, mut app) = vault_with_a_closed_note("capture-links-wait");
    let index = Path::new("Index.md");
    // a sync has the lock and the import has no guard: the file stays as it is, the links wait in a buffer
    let other = app.sync.tree.try_hold().expect("the lock is free");
    app.add_links(index, &[PathBuf::from("Other.md")], &[], &[], &[], None);
    assert!(!crate::fsutil::read_to_string(root.join("Index.md")).unwrap().contains("[[Other]]"));
    assert!(app.notes[index].dirty && app.notes[index].text.contains("- [[Other]]\n"), "the links are kept, not dropped");
    // the lock is free again: the autosave writes what waits
    drop(other);
    app.autosave();
    assert!(crate::fsutil::read_to_string(root.join("Index.md")).unwrap().contains("- [[Other]]\n"));
}

/// A move of `name` into the addons folder that has ended and that the window has not followed.
fn move_ended(app: &mut ShaleApp, root: &Path, name: &str) -> crate::app::addons_move::MoveGates {
    let to = PathBuf::from("addons").join(name);
    let gates = app.addons_move_test_job(crate::addons::migrate::Report { moves: vec![(PathBuf::from(name), to.clone())], ..Default::default() });
    gates.run_to_the_end(|| {
        std::fs::create_dir_all(root.join("addons")).unwrap();
        std::fs::rename(root.join(name), root.join(&to)).unwrap();
    });
    gates
}

// spec: DATA-018, ADDON-023
#[test]
fn data_018_links_to_a_note_that_a_followed_move_put_a_buffer_at_go_into_that_buffer_and_keep_its_text() {
    let _cfg = crate::config::testing::TestConfig::new("capture-links-followed-buffer");
    let root = test_dir::TestDir::new("capture-links-followed-buffer");
    crate::fsutil::write_atomic(&root.join("N.md"), b"base\n").unwrap();
    let mut app = app_on(&root);
    app.open(Path::new("N.md"), false);
    let doc = app.notes.get_mut(Path::new("N.md")).unwrap();
    doc.text = "base\ntyped\n".to_string().into();
    doc.dirty = true;
    let _gates = move_ended(&mut app, &root, "N.md");
    // the import names the note by the place it has after the move; there is no buffer there yet, the follow makes one by renaming the typed one
    let new = Path::new("addons").join("N.md");
    assert!(!app.notes.contains_key(&new));
    app.add_links(&new, &[PathBuf::from("New.md")], &[], &[], &[], None);
    let doc = app.notes.get(&new).expect("the buffer is at the new place");
    assert!(doc.text.contains("typed\n") && doc.text.contains("- [[New]]\n"), "the typed text stays and the links are added: {}", doc.text);
    assert!(doc.dirty);
    assert!(!app.toasts.iter().any(|(t, _)| t.contains("NOT added")), "{:?}", app.toasts);
}

// spec: DATA-018, ADDON-023
#[test]
fn data_018_links_to_a_note_that_a_followed_move_took_away_say_that_they_were_not_added() {
    let _cfg = crate::config::testing::TestConfig::new("capture-links-followed-gone");
    let (root, mut app) = vault_with_a_closed_note("capture-links-followed-gone");
    let _gates = move_ended(&mut app, &root, "Index.md");
    app.add_links(Path::new("Index.md"), &[PathBuf::from("New.md")], &[], &[], &[], None);
    let said = app.toasts.iter().map(|(t, _)| t.clone()).find(|t| t.contains("NOT added")).expect("the person is told");
    assert!(said.contains("Index.md") && said.contains("do not import again"), "{said}");
    assert!(!app.toasts.iter().any(|(t, _)| t.contains("try again")), "no general 'try again', which would import twice: {:?}", app.toasts);
    assert!(!app.notes.contains_key(Path::new("Index.md")), "no buffer of a note that is not there");
    assert_eq!(crate::fsutil::read_to_string(root.join("addons").join("Index.md")).unwrap(), "# Index\n", "the moved note is untouched");
}
