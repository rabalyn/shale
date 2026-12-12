//! The note property of a sink on the notes made in, or moved into, its home folder (XWIKI-148, PAL-026, TPL-062). The sink is a made-up add-on:
//! the host knows no real one.

use super::new_note::*;
use super::settings::{self, SinkSettings};
use crate::note_create;
use crate::vault_state::{self, VaultData, VaultSettings};
use std::path::{Path, PathBuf};
use test_dir::TestDir;

fn sink_settings(home: &str, enabled: bool) -> VaultSettings {
    let mut s = VaultSettings::default();
    let mut mine = SinkSettings { enabled, ..SinkSettings::default() };
    mine.values.insert("home".into(), home.into());
    settings::write(&mut s, "wiki-addon", "push", &mine);
    s
}

fn known_one() -> Vec<Known> {
    vec![Known { addon: "wiki-addon".into(), sink: "push".into(), property: "wiki".into(), home_keys: None }]
}

/// A vault folder whose settings file has the sink `home`, with the sink known and the hook registered.
fn vault_with_home(tag: &str, home: &str) -> TestDir {
    let dir = TestDir::new(tag);
    std::fs::create_dir_all(dir.join(".shale")).unwrap();
    std::fs::write(VaultData::settings_path(&dir), vault_state::to_bytes(&sink_settings(home, true))).unwrap();
    set_known(known_one());
    register();
    dir
}

fn read(dir: &TestDir, rel: &Path) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

// spec: XWIKI-148
#[test]
fn xwiki_148_a_new_note_in_the_home_folder_and_in_a_sub_folder_gets_the_property() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = vault_with_home("new-note-home", "/Work/");
    let top = note_create::create(&dir, Path::new("Work"), Some("In")).unwrap();
    let sub = note_create::create(&dir, &Path::new("Work").join("Sub"), Some("Deep")).unwrap();
    let typed = note_create::create_path(&dir, Path::new(""), "Work/Typed", Some("body\n")).unwrap();
    assert_eq!(read(&dir, &top), "---\nwiki: true\n---\n");
    assert_eq!(read(&dir, &sub), "---\nwiki: true\n---\n");
    assert_eq!(read(&dir, &typed), "---\nwiki: true\n---\nbody\n", "a note made with a text and a typed folder too");
}

// spec: XWIKI-148
#[test]
fn xwiki_148_a_note_elsewhere_or_with_the_home_at_the_top_gets_nothing() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = vault_with_home("new-note-elsewhere", "Work");
    for folder in ["", "Else", "Workshop"] {
        let rel = note_create::create(&dir, Path::new(folder), Some("Out")).unwrap();
        assert_eq!(read(&dir, &rel), "", "{folder:?}: not in the home");
    }
    let drawing = note_create::create_path(&dir, Path::new("Work"), "Pic.excalidraw", Some("{}")).unwrap();
    assert_eq!(read(&dir, &drawing), "{}", "a drawing is no note");
    // the home at the top of the vault, and a sink that is off
    for (tag, home, on) in [("top", "", true), ("slash", "/", true), ("off", "Work", false)] {
        let dir = TestDir::new(&format!("new-note-nothing-{tag}"));
        std::fs::create_dir_all(dir.join(".shale")).unwrap();
        std::fs::write(VaultData::settings_path(&dir), vault_state::to_bytes(&sink_settings(home, on))).unwrap();
        let rel = note_create::create(&dir, Path::new("Work"), Some("N")).unwrap();
        assert_eq!(read(&dir, &rel), "", "{tag}");
    }
    assert!(homes(&VaultSettings::default(), &known_one()).is_empty(), "no setting at all");
}

// spec: XWIKI-148
#[test]
fn xwiki_148_a_templates_front_matter_is_kept_and_its_xwiki_false_wins() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = vault_with_home("new-note-template", "Work");
    let kept = note_create::create_path(&dir, Path::new("Work"), "A", Some("---\ntitle: T\n---\nb\n")).unwrap();
    assert_eq!(read(&dir, &kept), "---\ntitle: T\nwiki: true\n---\nb\n", "added to what the note has");
    let own = note_create::create_path(&dir, Path::new("Work"), "B", Some("---\nwiki: false\ntitle: T\n---\nb\n")).unwrap();
    assert_eq!(read(&dir, &own), "---\nwiki: false\ntitle: T\n---\nb\n", "the template's false wins");
}

// spec: XWIKI-148
#[test]
fn xwiki_148_a_note_moved_into_the_home_gets_false_and_one_with_the_key_keeps_it() {
    let homes = homes(&sink_settings("Work", true), &known_one());
    let moved = |from: &str, to: &str| moved_into(&homes, Path::new(from), Path::new(to));
    assert_eq!(moved("Other/A.md", "Work/A.md"), ["wiki"]);
    assert_eq!(moved("A.md", "Work/Sub/A.md"), ["wiki"]);
    assert!(moved("Work/A.md", "Work/Sub/A.md").is_empty(), "inside the home");
    assert!(moved("Work/A.md", "Other/A.md").is_empty(), "out of the home");
    assert!(has_key("---\nwiki: true\n---\n", "wiki") && has_key("---\nWiki: x\n---\n", "wiki"), "a note with the key keeps it");
    assert!(!has_key("---\ntitle: x\n---\nwiki: true\n", "wiki") && !has_key("", "wiki"));
}

// spec: XWIKI-160
#[test]
fn xwiki_160_a_note_in_any_of_the_homes_gets_the_property_and_a_move_between_homes_changes_nothing() {
    let rows = |homes: serde_json::Value| {
        let mut s = VaultSettings::default();
        let mut mine = SinkSettings { enabled: true, ..SinkSettings::default() };
        mine.values.insert("homes".into(), homes);
        settings::write(&mut s, "wiki-addon", "push", &mine);
        s
    };
    let known = vec![Known { addon: "wiki-addon".into(), sink: "push".into(), property: "wiki".into(), home_keys: Some("homes[].home".into()) }];
    let list = homes(&rows(serde_json::json!([{ "home": "Team A", "space": "A" }, { "home": "/Team B/", "space": "B" }])), &known);
    assert_eq!(list, [("wiki".to_string(), PathBuf::from("Team A")), ("wiki".to_string(), PathBuf::from("Team B"))]);
    assert_eq!(with_properties(Path::new("Team B/Sub/N.md"), "x\n", &list), "---\nwiki: true\n---\nx\n", "a note in the second home");
    assert_eq!(with_properties(Path::new("Team C/N.md"), "x\n", &list), "x\n", "a note in no home");
    let moved = |from: &str, to: &str| moved_into(&list, Path::new(from), Path::new(to));
    assert_eq!(moved("Out/N.md", "Team B/N.md"), ["wiki"], "into any home, the property once");
    assert!(moved("Team A/N.md", "Team B/N.md").is_empty(), "from one home to another of the same sink");
    assert!(moved("Team B/N.md", "Out/N.md").is_empty());
    // a row that is the whole vault: nothing is added; the old plain `home` is one row while there is no row
    assert!(homes(&rows(serde_json::json!([{ "home": "", "space": "A" }])), &known).is_empty());
    let mut old = VaultSettings::default();
    let mut mine = SinkSettings { enabled: true, ..SinkSettings::default() };
    mine.values.insert("home".into(), "Work".into());
    settings::write(&mut old, "wiki-addon", "push", &mine);
    assert_eq!(homes(&old, &known), [("wiki".to_string(), PathBuf::from("Work"))], "the old single home");
}

// spec: TPL-062
#[test]
fn tpl_062_the_properties_are_those_of_the_known_sinks_each_once() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    set_known(vec![
        Known { addon: "a".into(), sink: "x".into(), property: "p2".into(), home_keys: None },
        Known { addon: "b".into(), sink: "y".into(), property: "p1".into(), home_keys: None },
        Known { addon: "c".into(), sink: "z".into(), property: "p2".into(), home_keys: None },
    ]);
    assert_eq!(properties(), ["p1", "p2"]);
    set_known(vec![]);
    assert!(properties().is_empty());
}
