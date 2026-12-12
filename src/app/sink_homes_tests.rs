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
