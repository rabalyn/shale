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
