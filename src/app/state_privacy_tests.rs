//! The private part of the session state (SYNC-230 to SYNC-235).

use super::ShaleApp;
use crate::git::guard;
use crate::git::Git;
use crate::vault_state::{NothingPrivate, Privacy, VaultData};
use std::path::{Path, PathBuf};

const CONTACT: &str = "Crew/Ada Lovelace.md";
const HARMLESS: &str = "Work/Plan.md";

fn vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("state-privacy-{tag}"));
    for (name, text) in [(CONTACT, "---\ntype: person\n---\n# Met\n\nat work\n"), (HARMLESS, "# Plan\n\nsteps\n"), ("Work/Second.md", "# Second\n")] {
        std::fs::create_dir_all(d.join(name).parent().unwrap()).unwrap();
        crate::fsutil::write_atomic(&d.join(name), text.as_bytes()).unwrap();
    }
    d
}

fn app_on(root: &Path) -> ShaleApp {
    ShaleApp::build(crate::app::Options { screenshot: None, vault: Some(root.to_path_buf()), view: None, keys: None }, false)
}

/// Open the harmless note, the contact's note (the tab in front) and a second note; fold, and keep an encoding for two of them.
fn open_all(app: &mut ShaleApp) {
    app.open(Path::new(HARMLESS), false);
    app.open(Path::new(CONTACT), true);
    app.open(Path::new("Work/Second.md"), true);
    app.open(Path::new(CONTACT), false);
    app.remember_open_files();
    let state = &mut app.vdata.state;
    for note in [CONTACT, HARMLESS] {
        state.text_charsets.insert(note.to_string(), "windows-1252".to_string());
        state.keep_encoding.push(note.to_string());
        state.keep_line_ends.push(note.to_string());
        state.folds.insert(note.to_string(), Vec::new());
    }
    state.tree_filters.insert("files".to_string(), vec!["Ada Lovelace".to_string(), "open".to_string()]);
}

fn shared_text(root: &Path) -> String {
    crate::fsutil::read_to_string(VaultData::state_path(root)).unwrap()
}

fn device_text(root: &Path) -> String {
    crate::fsutil::read_to_string(VaultData::private_state_path(root)).unwrap()
}

/// The open tabs, pane by pane.
fn tabs(data: &VaultData) -> Vec<Vec<String>> {
    data.state.panes.iter().map(|p| p.tabs.iter().filter_map(|t| t.file.clone()).collect()).collect()
}

fn assert_nothing_named(text: &str) {
    assert!(!text.contains("Ada") && !text.contains("Lovelace"), "{text}");
}

// spec: SYNC-230, SYNC-231, SYNC-234
#[test]
fn sync_230_a_contacts_note_stays_on_this_device_and_opens_again_at_its_place() {
    let root = vault("contact");
    let mut app = app_on(&root);
    open_all(&mut app);
    app.save_vault_state().unwrap();
    let shared = shared_text(&root);
    assert_nothing_named(&shared);
    assert!(shared.contains(HARMLESS) && shared.contains("Work/Second.md") && shared.contains("\"open\""), "{shared}");
    assert!(device_text(&root).contains(CONTACT), "kept here");
    // the check of the push holds nothing of the written file
    let files = [(PathBuf::from(".shale/state.json"), "0".repeat(40), false)];
    assert_eq!(guard::findings(&Git::default(), &root, &[], &files, false), [], "{shared}");
    let before = app.vdata.state.clone();
    drop(app);
    let again = app_on(&root);
    assert_eq!(tabs(&again.vdata), before.panes.iter().map(|p| p.tabs.iter().filter_map(|t| t.file.clone()).collect::<Vec<_>>()).collect::<Vec<_>>());
    assert_eq!(again.current_path().as_deref(), Some(Path::new(CONTACT)), "the tab in front is in front again");
    assert_eq!(again.vdata.state.text_charsets, before.text_charsets);
    assert_eq!(again.vdata.state.keep_encoding, before.keep_encoding);
    assert_eq!(again.vdata.state.keep_line_ends, before.keep_line_ends);
    assert_eq!(again.vdata.state.tree_filters, before.tree_filters);
}

// spec: SYNC-233, SYNC-234
#[test]
fn sync_233_a_cut_between_the_two_writes_loses_nothing() {
    let root = vault("cut");
    let mut app = app_on(&root);
    open_all(&mut app);
    app.save_vault_state().unwrap();
    let old = crate::fsutil::read(VaultData::state_path(&root)).unwrap();
    app.vdata.state.text_charsets.insert("Work/Second.md".to_string(), "windows-1250".to_string());
    app.vdata.state.keep_encoding.push("Work/Second.md".to_string());
    app.save_vault_state().unwrap();
    // as if the program ended after the file of this device and before `state.json`
    crate::fsutil::write_atomic(&VaultData::state_path(&root), &old).unwrap();
    let (data, problems) = VaultData::load(&root);
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(data.state, app.vdata.state);
}

// spec: SYNC-234
#[test]
fn sync_234_a_state_file_another_program_changed_is_taken_with_the_private_entries_of_this_device() {
    let root = vault("other");
    let mut app = app_on(&root);
    open_all(&mut app);
    app.save_vault_state().unwrap();
    // another device: one note open, and the encoding of the harmless note forgotten
    let theirs = r#"{"version": 2, "panes": [{"tabs": [{"file": "Work/Second.md"}], "active": 0}], "tabs": [{"file": "Work/Second.md"}]}"#;
    crate::fsutil::write_atomic(&VaultData::state_path(&root), theirs.as_bytes()).unwrap();
    let (data, _) = VaultData::load(&root);
    let open: Vec<String> = tabs(&data).concat();
    assert_eq!(open.len(), 2, "{open:?}");
    assert!(open.contains(&CONTACT.to_string()) && open.contains(&"Work/Second.md".to_string()), "{open:?}");
    assert_eq!(data.state.keep_encoding, [CONTACT], "the private entry stays, the other device's removal of a shared one holds");
    assert_eq!(data.state.text_charsets.keys().collect::<Vec<_>>(), [CONTACT]);
}

// spec: SYNC-234
#[test]
fn sync_234_a_damaged_or_missing_file_of_this_device_leaves_the_synced_state() {
    let root = vault("damaged");
    let mut app = app_on(&root);
    open_all(&mut app);
    app.save_vault_state().unwrap();
    crate::fsutil::write_atomic(&VaultData::private_state_path(&root), b"{ not json").unwrap();
    let (data, problems) = VaultData::load(&root);
    assert_eq!(problems.len(), 1, "told: {problems:?}");
    assert_eq!(data.state.keep_encoding, [HARMLESS]);
    assert!(data.writable());
    let kept: Vec<String> = std::fs::read_dir(root.join(".shale")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with("state-private") && n.contains(".broken-")).collect();
    assert_eq!(kept.len(), 1, "the damaged file is kept: {kept:?}");
    // none at all: the same, without a word
    let (data, problems) = VaultData::load(&root);
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(data.state.text_charsets.keys().collect::<Vec<_>>(), [HARMLESS]);
}

// spec: SYNC-232
#[test]
fn sync_232_without_a_vault_to_judge_by_the_synced_file_is_not_written() {
    let root = vault("unjudged");
    let mut data = VaultData::load(&root).0;
    data.state.recent_tags = vec!["plan".to_string()];
    data.save_state_checked(&NothingPrivate).unwrap();
    let before = shared_text(&root);
    data.state.text_charsets.insert(CONTACT.to_string(), "windows-1252".to_string());
    data.save().unwrap();
    assert_eq!(shared_text(&root), before);
    assert_eq!(VaultData::load(&root).0.state, data.state);
}

// spec: SYNC-230
#[test]
fn sync_230_an_old_state_file_gives_up_its_private_entries_at_the_first_save() {
    let root = vault("old");
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    let old = format!("{{\"version\": 2, \"tabs\": [{{\"file\": \"{HARMLESS}\"}}, {{\"file\": \"{CONTACT}\"}}], \"text_charsets\": {{\"{CONTACT}\": \"windows-1252\"}}, \"someday\": \"Ada Lovelace\"}}");
    crate::fsutil::write_atomic(&VaultData::state_path(&root), old.as_bytes()).unwrap();
    let mut app = app_on(&root);
    app.remember_open_files();
    app.save_vault_state().unwrap();
    assert_nothing_named(&shared_text(&root));
    assert!(shared_text(&root).contains(HARMLESS));
    let (data, _) = VaultData::load(&root);
    assert!(tabs(&data).concat().contains(&CONTACT.to_string()));
    assert_eq!(data.state.text_charsets.get(CONTACT).map(String::as_str), Some("windows-1252"));
    assert_eq!(data.state.other.get("someday").and_then(|v| v.as_str()), Some("Ada Lovelace"), "a field of a newer version is kept here");
}

// spec: SYNC-230
#[test]
fn sync_230_a_renamed_private_note_is_renamed_on_this_device_only() {
    let root = vault("rename");
    let mut app = app_on(&root);
    open_all(&mut app);
    app.save_vault_state().unwrap();
    app.rename(Path::new(CONTACT), "Ada King").unwrap();
    app.remember_open_files();
    app.save_vault_state().unwrap();
    let shared = shared_text(&root);
    assert!(!shared.contains("Ada"), "{shared}");
    let device = device_text(&root);
    assert!(device.contains("Crew/Ada King.md") && !device.contains("Lovelace.md"), "{device}");
}

/// A state with the contact's name as free text, saved once; the app on it.
fn with_the_name_as_text(root: &Path) -> ShaleApp {
    let mut app = app_on(root);
    open_all(&mut app);
    app.vdata.state.recent_tags = vec!["Ada Lovelace".to_string(), "plan".to_string()];
    app.save_vault_state().unwrap();
    assert_nothing_named(&shared_text(root));
    app
}

/// The name is still nowhere in the synced file, at this save and at the next start, and still here.
fn assert_stays_kept_back(mut app: ShaleApp, root: &Path) {
    app.save_vault_state().unwrap();
    let shared = shared_text(root);
    assert!(!shared.contains("\"Ada Lovelace\""), "{shared}");
    assert!(shared.contains("\"open\"") && shared.contains("\"plan\""), "{shared}");
    drop(app);
    let mut again = app_on(root);
    assert_eq!(again.vdata.state.tree_filters["files"], ["Ada Lovelace", "open"]);
    assert_eq!(again.vdata.state.recent_tags, ["Ada Lovelace", "plan"]);
    again.save_vault_state().unwrap();
    let shared = shared_text(root);
    assert!(!shared.contains("\"Ada Lovelace\""), "{shared}");
    // another device wrote the synced file: what is put back beside it is still held
    crate::fsutil::write_atomic(&VaultData::state_path(root), br#"{"version": 2, "recent_tags": ["other"]}"#).unwrap();
    drop(again);
    let mut third = app_on(root);
    assert!(third.vdata.state.recent_tags.contains(&"Ada Lovelace".to_string()));
    third.save_vault_state().unwrap();
    let shared = shared_text(root);
    assert!(!shared.contains("\"Ada Lovelace\"") && shared.contains("\"other\""), "{shared}");
}

// spec: SYNC-239
#[test]
fn sync_239_what_named_a_contact_stays_kept_back_when_the_contact_is_renamed() {
    let root = vault("held-rename");
    let mut app = with_the_name_as_text(&root);
    app.rename(Path::new(CONTACT), "Ada King").unwrap();
    app.remember_open_files();
    assert_stays_kept_back(app, &root);
}

// spec: SYNC-239
#[test]
fn sync_239_what_named_a_contact_stays_kept_back_when_the_contact_is_deleted() {
    let root = vault("held-delete");
    let mut app = with_the_name_as_text(&root);
    std::fs::remove_file(root.join(CONTACT)).unwrap();
    app.vault.as_mut().unwrap().rescan();
    assert_stays_kept_back(app, &root);
}

// spec: SYNC-239
#[test]
fn sync_239_what_named_a_contact_stays_kept_back_when_the_type_of_the_contact_is_removed() {
    let root = vault("held-type");
    let mut app = with_the_name_as_text(&root);
    crate::fsutil::write_atomic(&root.join(CONTACT), b"# Met\n\nat work\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    assert_stays_kept_back(app, &root);
}

// spec: SYNC-239
#[test]
fn sync_239_a_path_that_was_kept_back_is_let_go_only_for_a_note_that_is_there_and_not_private() {
    let root = vault("held-path");
    let mut app = app_on(&root);
    app.vdata.state.keep_encoding = vec![CONTACT.to_string()];
    app.save_vault_state().unwrap();
    assert_nothing_named(&shared_text(&root));
    crate::fsutil::write_atomic(&root.join(CONTACT), b"# Met\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    app.save_vault_state().unwrap();
    assert!(shared_text(&root).contains(CONTACT), "the note is there and is private no more");
}

// spec: SYNC-231
#[test]
fn sync_231_the_list_of_contacts_is_built_again_only_when_a_contact_note_changes() {
    let root = vault("cost");
    let mut app = app_on(&root);
    app.save_vault_state().unwrap();
    app.save_vault_state().unwrap();
    assert_eq!(app.sync.privacy.builds, 1);
    crate::fsutil::write_atomic(&root.join("Work/New.md"), b"new\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    app.save_vault_state().unwrap();
    assert_eq!(app.sync.privacy.builds, 1, "no contact note changed");
    crate::fsutil::write_atomic(&root.join("Crew/Grace Hopper.md"), b"---\ntype: person\n---\n").unwrap();
    app.vault.as_mut().unwrap().rescan();
    app.save_vault_state().unwrap();
    assert_eq!(app.sync.privacy.builds, 2);
}

/// Everything is private.
struct AllPrivate;

impl Privacy for AllPrivate {
    fn file(&self, _: &str) -> bool {
        true
    }
    fn text(&self, _: &str) -> bool {
        false
    }
    fn addons(&self) -> bool {
        true
    }
    fn holds(&self, _: &str) -> bool {
        true
    }
}

// spec: SYNC-235
#[test]
fn sync_235_the_private_file_is_excluded_when_it_is_written_and_an_exclude_that_cannot_be_written_does_not_stop_the_save() {
    for unwritable in [false, true] {
        let root = vault(if unwritable { "exclude-no" } else { "exclude" });
        // the least that makes a folder a git folder for this
        std::fs::create_dir_all(root.join(".git/info")).unwrap();
        crate::fsutil::write_atomic(&root.join(".git/HEAD"), b"ref: refs/heads/main\n").unwrap();
        let exclude = root.join(".git/info/exclude");
        if unwritable {
            std::fs::create_dir(&exclude).unwrap();
        }
        let mut data = VaultData::load(&root).0;
        data.state.keep_encoding = vec![CONTACT.to_string()];
        data.save_state_checked(&AllPrivate).unwrap();
        assert!(device_text(&root).contains(CONTACT));
        assert_eq!(crate::fsutil::read_to_string(&exclude).is_ok_and(|t| t.contains("**/.shale/state-private*")), !unwritable);
    }
}
