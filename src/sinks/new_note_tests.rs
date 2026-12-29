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
    let top = note_create::create(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), Some("In")).unwrap();
    let sub = note_create::create(crate::git::TreeGuard::shared_test(), &dir, &Path::new("Work").join("Sub"), Some("Deep")).unwrap();
    let typed = note_create::create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new(""), "Work/Typed", Some("body\n")).unwrap();
    assert_eq!(read(&dir, &top), "---\nwiki: true\n---\n");
    assert_eq!(read(&dir, &sub), "---\nwiki: true\n---\n");
    assert_eq!(crate::note_props::without_new_dates(&read(&dir, &typed)), "---\nwiki: true\n---\nbody\n", "a note made with a text and a typed folder too");
}

// spec: XWIKI-148
#[test]
fn xwiki_148_a_note_elsewhere_or_with_the_home_at_the_top_gets_nothing() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = vault_with_home("new-note-elsewhere", "Work");
    for folder in ["", "Else", "Workshop"] {
        let rel = note_create::create(crate::git::TreeGuard::shared_test(), &dir, Path::new(folder), Some("Out")).unwrap();
        assert_eq!(read(&dir, &rel), "", "{folder:?}: not in the home");
    }
    let drawing = note_create::create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), "Pic.excalidraw", Some("{}")).unwrap();
    assert_eq!(read(&dir, &drawing), "{}", "a drawing is no note");
    // the home at the top of the vault, and a sink that is off
    for (tag, home, on) in [("top", "", true), ("slash", "/", true), ("off", "Work", false)] {
        let dir = TestDir::new(&format!("new-note-nothing-{tag}"));
        std::fs::create_dir_all(dir.join(".shale")).unwrap();
        std::fs::write(VaultData::settings_path(&dir), vault_state::to_bytes(&sink_settings(home, on))).unwrap();
        let rel = note_create::create(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), Some("N")).unwrap();
        assert_eq!(read(&dir, &rel), "", "{tag}");
    }
    assert!(homes(&VaultSettings::default(), &known_one()).is_empty(), "no setting at all");
}

// spec: XWIKI-148
#[test]
fn xwiki_148_a_templates_front_matter_is_kept_and_its_xwiki_false_wins() {
    let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
    let dir = vault_with_home("new-note-template", "Work");
    let kept = note_create::create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), "A", Some("---\ntitle: T\n---\nb\n")).unwrap();
    assert_eq!(crate::note_props::without_new_dates(&read(&dir, &kept)), "---\ntitle: T\nwiki: true\n---\nb\n", "added to what the note has");
    let own = note_create::create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), "B", Some("---\nwiki: false\ntitle: T\n---\nb\n")).unwrap();
    assert_eq!(crate::note_props::without_new_dates(&read(&dir, &own)), "---\nwiki: false\ntitle: T\n---\nb\n", "the template's false wins");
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

// ----- another program saves the new note between its making and the hook (DATA-003, XWIKI-148, #1432) -----

#[cfg(unix)]
mod race {
    use super::*;
    use crate::vault::race_tests::{saves, their_moments, Theirs};

    const MADE: &str = "---\ntitle: T\n---\nbody\n";

    // spec: XWIKI-148, DATA-003
    #[test]
    fn xwiki_148_a_new_note_that_another_program_saves_before_the_hook_replaces_it_keeps_that_text_and_gets_the_property() {
        let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
        for plain in [false, true] {
            let dir = vault_with_home(&format!("new-note-race-{plain}"), "Work");
            std::fs::create_dir_all(dir.join("Work")).unwrap();
            if !plain && !shale_fsio::exchange_supported(&dir.join("Work")) {
                continue;
            }
            // (plain: the note is made first, which is the first read-back; the replace of the hook is the second)
            // the break: in `mark_note` replace the `replace_file_bytes(...)` call by `fsutil::write_atomic_in(root, file, new.as_bytes())?` (the unchecked write): their text is overwritten
            let armed = their_moments(&dir.join("Work/A.md"), &[saves("---\ntitle: T\n---\nbody typed meanwhile\n")], plain, 1);
            let rel = note_create::create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), "A", Some(MADE)).unwrap();
            drop(armed);
            assert_eq!(rel, Path::new("Work/A.md"));
            assert_eq!(read(&dir, &rel), "---\ntitle: T\nwiki: true\n---\nbody typed meanwhile\n", "their text, with the property, plain {plain}");
        }
    }

    // spec: XWIKI-148, DATA-003, DATA-026
    #[test]
    fn data_026_a_new_note_that_another_program_saves_with_a_byte_order_mark_keeps_their_text_has_one_block_and_the_mark_once() {
        let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
        // (their text, what the file holds after the hook): with a block of their own, and without one (the property gets a block of its own, below the mark)
        let cases = [("\u{feff}---\ntitle: T\n---\nbody typed meanwhile\n", "\u{feff}---\ntitle: T\nwiki: true\n---\nbody typed meanwhile\n"), ("\u{feff}only their words\n", "\u{feff}---\nwiki: true\n---\nonly their words\n")];
        for plain in [false, true] {
            for (i, (theirs, expected)) in cases.iter().enumerate() {
                let dir = vault_with_home(&format!("new-note-race-mark-{plain}-{i}"), "Work");
                std::fs::create_dir_all(dir.join("Work")).unwrap();
                if !plain && !shale_fsio::exchange_supported(&dir.join("Work")) {
                    continue;
                }
                // the first try is overtaken (the program saves with the mark), the second reads the marked bytes and replaces them with no race: that read is the case of a note that holds a mark already
                // the break: in `mark_note` give `encode_note` the form `None` instead of `form` (the mark is lost), or `strip_mark` in `decode_note` (the property is put above the mark, in a block of its own)
                let armed = their_moments(&dir.join("Work/A.md"), &[saves(theirs)], plain, 1);
                let rel = note_create::create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), "A", Some(MADE)).unwrap();
                drop(armed);
                let bytes = std::fs::read(dir.join(&rel)).unwrap();
                assert_eq!(String::from_utf8(bytes.clone()).unwrap(), *expected, "plain {plain}, case {i}");
                assert!(bytes.starts_with("\u{feff}".as_bytes()) && !bytes[3..].starts_with("\u{feff}".as_bytes()), "one mark, plain {plain}, case {i}");
                assert_eq!(String::from_utf8(bytes).unwrap().matches("wiki: true").count(), 1, "the property once, plain {plain}, case {i}");
                assert!(crate::vault::race_tests::hidden_in(&dir.join("Work")).is_empty(), "no hidden file, plain {plain}, case {i}");
            }
        }
    }

    // spec: XWIKI-148, DATA-003
    #[test]
    fn xwiki_148_a_new_note_that_is_saved_at_every_try_is_left_as_that_program_saved_it_and_is_not_removed() {
        let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let dir = vault_with_home("new-note-race-tries", "Work");
        std::fs::create_dir_all(dir.join("Work")).unwrap();
        if !shale_fsio::exchange_supported(&dir.join("Work")) {
            return;
        }
        let theirs: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| saves(&format!("---\ntitle: T\n---\nsaved {i}\n"))).collect();
        // the break: in `mark_note` read `for _ in 0..1` (the last text is not theirs), or remove the note when the hook fails
        let armed = their_moments(&dir.join("Work/A.md"), &theirs, false, 0);
        let rel = note_create::create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), "A", Some(MADE)).unwrap();
        drop(armed);
        assert_eq!(read(&dir, &rel), format!("---\ntitle: T\n---\nsaved {}\n", crate::vault::NOTE_TRIES - 1), "the note stays, as saved");
    }

    // spec: XWIKI-148, DATA-003
    #[test]
    fn xwiki_148_a_new_note_that_another_program_deletes_before_the_hook_replaces_it_is_not_made_again() {
        let _turn = TEST_TURN.lock().unwrap_or_else(|e| e.into_inner());
        for plain in [false, true] {
            let dir = vault_with_home(&format!("new-note-race-gone-{plain}"), "Work");
            std::fs::create_dir_all(dir.join("Work")).unwrap();
            if !plain && !shale_fsio::exchange_supported(&dir.join("Work")) {
                continue;
            }
            // the break: in `mark_note` answer the `NotFound` of the replace with the unchecked write: the deleted note is back
            let armed = their_moments(&dir.join("Work/A.md"), &[None], plain, 1);
            let rel = note_create::create_path(crate::git::TreeGuard::shared_test(), &dir, Path::new("Work"), "A", Some(MADE)).unwrap();
            drop(armed);
            assert!(!dir.join(&rel).exists(), "plain {plain}");
        }
    }
}
