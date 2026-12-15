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

// spec: DATA-018
#[test]
fn data_018_the_links_of_an_import_that_holds_the_tree_lock_are_added_to_a_closed_note() {
    let root = test_dir::TestDir::new("capture-links-held");
    crate::fsutil::write_atomic(&root.join("Index.md"), b"# Index\n").unwrap();
    let mut app = app_on(&root);
    // the import holds the lock (a mail in a thread, a re-import) and passes its guard on
    let held = app.sync.tree.try_hold().expect("the lock is free");
    app.add_links(Path::new("Index.md"), &[PathBuf::from("New.md")], &[], &[], &[], Some(&held));
    drop(held);
    let text = crate::fsutil::read_to_string(root.join("Index.md")).unwrap();
    assert!(text.contains("- [[New]]\n"), "{text}");
    // without a guard and with the lock held elsewhere nothing is added (and nothing is lost)
    let _other = app.sync.tree.try_hold().expect("the lock is free again");
    app.add_links(Path::new("Index.md"), &[PathBuf::from("Other.md")], &[], &[], &[], None);
    assert!(!crate::fsutil::read_to_string(root.join("Index.md")).unwrap().contains("[[Other]]"));
}
