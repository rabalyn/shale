//! A note moved into the home folder of a sink gets its note property `false` (XWIKI-148, #1194, owner decision 2026-12-11).

use super::*;
use crate::app::Options;
use crate::sinks::new_note::{self, Known, TEST_TURN};
use crate::sinks::settings::{self, SinkSettings};

fn read(dir: &test_dir::TestDir, rel: &str) -> String {
    std::fs::read_to_string(dir.join(Path::new(rel))).unwrap()
}

// spec: XWIKI-148
#[test]
fn xwiki_148_a_note_moved_into_the_home_gets_false_and_one_with_the_key_keeps_it_through_the_file_list() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = test_dir::TestDir::new("sink-home-move");
    for (name, text) in [("Work/Old.md", "w\n"), ("Out/Plain.md", "plain\n"), ("Out/Keyed.md", "---\nmoved-prop: true\n---\nk\n"), ("Out/Sub/Deep.md", "deep\n"), ("Out/Pic.png", "png")] {
        let file = dir.join(Path::new(name));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    let mut mine = SinkSettings { enabled: true, ..SinkSettings::default() };
    mine.values.insert("home".into(), "Work".into());
    settings::write(&mut app.vdata.settings, "moved-addon", "push", &mine);
    new_note::set_known(vec![Known { addon: "moved-addon".into(), sink: "push".into(), property: "moved-prop".into(), home_keys: None }]);
    app.vault.as_mut().unwrap().rescan();
    let work = Path::new("Work");
    app.move_into(Path::new("Out/Plain.md"), work).unwrap();
    let plain = read(&dir, "Work/Plain.md");
    assert!(plain.starts_with("---\nmoved-prop: false\n") && plain.ends_with("---\nplain\n"), "no key: not published until it is ticked: {plain:?}");
    app.move_into(Path::new("Out/Keyed.md"), work).unwrap();
    assert_eq!(read(&dir, "Work/Keyed.md"), "---\nmoved-prop: true\n---\nk\n", "the key stays as it is");
    app.move_into(Path::new("Out/Sub"), work).unwrap();
    assert!(read(&dir, "Work/Sub/Deep.md").starts_with("---\nmoved-prop: false\n"), "the notes of a moved folder too");
    app.move_into(Path::new("Out/Pic.png"), work).unwrap();
    assert_eq!(read(&dir, "Work/Pic.png"), "png", "a file that is no note is left alone");
    // a move inside the home and one out of it change nothing
    app.move_into(Path::new("Work/Old.md"), &work.join("Sub")).unwrap();
    assert_eq!(read(&dir, "Work/Sub/Old.md"), "w\n");
    app.move_into(Path::new("Work/Plain.md"), Path::new("Out")).unwrap();
    assert!(read(&dir, "Out/Plain.md").starts_with("---\nmoved-prop: false\n"), "it keeps the key out of the home");
    new_note::set_known(vec![]);
}

// spec: XWIKI-148, DATA-026
#[test]
fn data_026_a_marked_note_moved_into_the_home_gets_false_in_its_one_block_and_a_marked_one_with_the_key_keeps_it() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = test_dir::TestDir::new("sink-home-move-mark");
    for (name, text) in [("Work/Old.md", "w\n"), ("Out/Plain.md", "\u{feff}plain\n"), ("Out/Keyed.md", "\u{feff}---\nmoved-prop: true\n---\nk\n"), ("Out/Blocked.md", "\u{feff}---\ntitle: T\n---\nb\n")] {
        let file = dir.join(Path::new(name));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    let mut mine = SinkSettings { enabled: true, ..SinkSettings::default() };
    mine.values.insert("home".into(), "Work".into());
    settings::write(&mut app.vdata.settings, "moved-addon", "push", &mine);
    new_note::set_known(vec![Known { addon: "moved-addon".into(), sink: "push".into(), property: "moved-prop".into(), home_keys: None }]);
    app.vault.as_mut().unwrap().rescan();
    let work = Path::new("Work");
    // the break: in `mark_moved_into_homes` take the text for the `has_key` check from `fsutil::read_to_string` (the mark hides the block: the key of a marked note is not seen and its `true` is overwritten); or `write_form` of `save_checked` without the file's mark
    for name in ["Plain", "Keyed", "Blocked"] {
        app.move_into(&Path::new("Out").join(format!("{name}.md")), work).unwrap();
    }
    let bytes = |name: &str| std::fs::read_to_string(dir.join(Path::new("Work").join(format!("{name}.md")))).unwrap();
    assert_eq!(bytes("Keyed"), "\u{feff}---\nmoved-prop: true\n---\nk\n", "the key and the mark stay as they are");
    for (name, rest) in [("Plain", "plain\n"), ("Blocked", "title: T\n")] {
        let text = bytes(name);
        assert_eq!(text.matches('\u{feff}').count(), 1, "one mark: {name}: {text:?}");
        assert!(text.starts_with("\u{feff}---\n") && text.contains("moved-prop: false\n"), "{name}: {text:?}");
        assert_eq!(text.matches("---\n").count(), 2, "one block: {name}: {text:?}");
        assert!(text.contains(rest.trim_end()), "their words stay: {name}: {text:?}");
    }
    new_note::set_known(vec![]);
}

/// What the vault's files hold: every file below `dir` that is no hidden folder's, by its path below it, with its bytes.
fn folder_tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(root: &Path, at: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        for e in std::fs::read_dir(at).unwrap().flatten() {
            let path = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                out.push((path.strip_prefix(root).unwrap().to_path_buf(), std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// A window on a vault with the home `Work` of a sink with the note property `moved-prop`.
fn home_window(dir: &test_dir::TestDir) -> ShaleApp {
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    let mut mine = SinkSettings { enabled: true, ..SinkSettings::default() };
    mine.values.insert("home".into(), "Work".into());
    settings::write(&mut app.vdata.settings, "moved-addon", "push", &mine);
    new_note::set_known(vec![Known { addon: "moved-addon".into(), sink: "push".into(), property: "moved-prop".into(), home_keys: None }]);
    app.vault.as_mut().unwrap().rescan();
    // a window that waits for itself would hang: it gives up at once, and the test says that it waited (the lock is held by no other thread here)
    app.sync.tree_wait = Some(std::time::Duration::from_millis(50));
    app
}

// spec: XWIKI-148, SYNC-145
#[test]
fn xwiki_148_an_open_note_moved_or_renamed_into_the_home_gets_false_in_the_file_and_the_buffer_and_the_window_waits_for_no_lock() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = test_dir::TestDir::new("sink-home-open");
    for (name, text) in [("Work/Old.md", "w\n"), ("Out/Moved.md", "moved\n"), ("Out/Renamed.md", "renamed\n"), ("Out/Typed.md", "typed\n"), ("Out/Dir/A.md", "a\n"), ("Out/Dir/B.md", "b\n")] {
        let file = dir.join(Path::new(name));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }
    let mut app = home_window(&dir);
    for open in ["Out/Moved.md", "Out/Renamed.md", "Out/Typed.md", "Out/Dir/A.md"] {
        app.open(Path::new(open), false);
    }
    // text that was typed and not saved yet is saved by the move, and stays
    let doc = app.notes.get_mut(Path::new("Out/Typed.md")).unwrap();
    doc.text = "typed\nmore words\n".into();
    doc.dirty = true;
    let (work, takes) = (Path::new("Work"), app.sync.tree.takes());
    // the break: in `set_note_value_held` call `self.try_edit_note_text(rel, &seen, |t| Some(change(t)))` (it takes the lock) in place of `self.edit_note_text_held(tree, ...)`
    app.move_into(Path::new("Out/Moved.md"), work).unwrap();
    app.rename_path(Path::new("Out/Renamed.md"), &work.join("Renamed Now.md")).unwrap();
    app.move_into(Path::new("Out/Typed.md"), work).unwrap();
    app.move_into(Path::new("Out/Dir"), work).unwrap();
    for (rel, words) in [("Work/Moved.md", "moved"), ("Work/Renamed Now.md", "renamed"), ("Work/Typed.md", "more words"), ("Work/Dir/A.md", "a"), ("Work/Dir/B.md", "b")] {
        let file = read(&dir, rel);
        assert!(file.contains("moved-prop: false") && file.contains(words), "{rel}: {file:?}");
        // the open ones: the buffer has the property too, and nothing is left unsaved
        if let Some(doc) = app.notes.get(Path::new(rel)) {
            assert!(doc.text.contains("moved-prop: false") && doc.text.contains(words) && !doc.dirty, "{rel}: {:?}", doc.text);
        }
    }
    for open in ["Work/Moved.md", "Work/Renamed Now.md", "Work/Typed.md", "Work/Dir/A.md"] {
        assert!(app.notes.contains_key(Path::new(open)), "{open} is still open, at its new place");
    }
    assert_eq!(app.sync.tree.waits_here(), 0, "the window waited for no lock");
    assert_eq!(app.sync.tree.takes() - takes, 4, "one hold for each move and rename");
    new_note::set_known(vec![]);
}

// spec: XWIKI-148, SYNC-145
#[test]
fn xwiki_148_a_property_of_a_closed_note_is_not_written_while_another_holds_the_lock_and_is_written_once_when_it_is_let_go() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = test_dir::TestDir::new("sink-home-busy");
    std::fs::write(dir.join("Closed.md"), "closed\n").unwrap();
    // (the window opens the first note of the vault: that is this one, so the note of the test stays closed)
    std::fs::write(dir.join("A first.md"), "first\n").unwrap();
    let mut app = home_window(&dir);
    assert!(!app.notes.contains_key(Path::new("Closed.md")), "the note of the test is closed");
    app.sync.tree_wait = Some(std::time::Duration::ZERO);
    let before = folder_tree(&dir);
    let sync = app.sync.tree.try_hold().expect("the lock is free");
    // the break: in `set_note_value_checked` take no lock for a closed note (call `set_note_value_held` with a guard of a lock of its own), or use `hold_sync_tree` for it (the window then waits: `waits()` is 1)
    let busy = app.set_note_property_checked(Path::new("Closed.md"), "moved-prop", Some("false"));
    assert!(busy.unwrap_err().contains("so the choice is not kept"));
    assert_eq!(app.sync.tree.waits_here(), 0, "a closed note does not make the window wait");
    assert_eq!(folder_tree(&dir), before, "nothing was written while the sync held the lock");
    drop(sync);
    app.set_note_property_checked(Path::new("Closed.md"), "moved-prop", Some("false")).unwrap();
    let text = read(&dir, "Closed.md");
    assert_eq!(text.matches("moved-prop: false").count(), 1, "{text:?}");
    new_note::set_known(vec![]);
}
