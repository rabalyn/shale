//! The automatic move of a vault from the built-in XWiki export to the add-on (EXT-141): the settings block, the keyring entries, the state and the status, and
//! the second run that changes nothing. The new keyring entries have fixed names that other tests of the process write too (the sink's cookie and
//! password), so the one test that stores a secret works on a pretend keyring of its own thread (DEV-130).

use super::{run_vault, Report, ID, SINK};
use crate::secrets::{addon_secret, isolated_keyring, raw_lookup_for_test, raw_store_for_test};
use crate::sinks::{settings, writeback};
use crate::vault_state::VaultData;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use test_dir::TestDir;

fn vault_with(tag: &str, name: &str, block: Option<Value>) -> (TestDir, PathBuf) {
    let dir = TestDir::new(tag);
    let root = dir.join(name);
    std::fs::create_dir_all(root.join(".shale")).unwrap();
    let mut file = json!({"version": 1});
    if let Some(b) = block {
        file["xwiki"] = b;
    }
    std::fs::write(root.join(".shale").join("settings.json"), serde_json::to_vec_pretty(&file).unwrap()).unwrap();
    (dir, root)
}

fn old_block(user: &str) -> Value {
    json!({"enabled": true, "url": "https://wiki.example.test/", "wiki": "w2", "home": "Work/Wiki", "space": "Main / Team X", "login": "cookie", "user": user, "rules": {"all_notes": true, "include_folders": ["Work"], "private_types": ["email"]}})
}

fn open(root: &Path) -> VaultData {
    VaultData::load(root).0
}

fn read_json(p: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

// spec: EXT-141, XWIKI-040, XWIKI-060
#[test]
fn ext_141_the_old_xwiki_block_the_keyring_entries_and_the_state_files_are_taken_over_once_and_a_second_run_changes_nothing() {
    let (_dir, root) = vault_with("move-xwiki-all", "Office", Some(old_block("move-xwiki-user")));
    let _keyring = isolated_keyring();
    assert!(raw_store_for_test("shale-xwiki", "https://wiki.example.test", "move-xwiki-user", "the-password"));
    assert!(raw_store_for_test("shale-xwiki-cookie", "https://wiki.example.test", "session", "JSESSIONID=abc"));
    let state = json!({"version": 1, "server": "https://wiki.example.test", "wiki": "w2", "pages": {"Main.Team X.A": {"version": "1.3", "hash": "h", "note": "Work/Wiki/A.md", "light": "l", "attachments": {"p.png": "x"}, "attachment_versions": {"p.png": "1.1"}}}});
    let status = json!({"at": 1_700_000_000, "entries": [{"entry": "Work/Wiki/A.md", "state": "in_sync", "sent": "l", "text": ""}]});
    std::fs::write(root.join(".shale").join("xwiki-state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    std::fs::write(root.join(".shale").join("xwiki-status.json"), serde_json::to_vec(&status).unwrap()).unwrap();

    let mut data = open(&root);
    let report = run_vault(&root, &mut data);
    assert!(report.changed && report.problems.is_empty(), "{report:?}");
    // the settings: the same keys, below `sinks.xwiki.push`, and the old block is gone
    let mine = settings::read(&data.settings, ID, SINK);
    assert!(mine.enabled && mine.rules.all_notes && mine.rules.include_folders == ["Work"] && mine.rules.private_types == ["email"], "{mine:?}");
    for (key, want) in [("url", "https://wiki.example.test/"), ("wiki", "w2"), ("home", "Work/Wiki"), ("space", "Main / Team X"), ("login", "cookie"), ("user", "move-xwiki-user")] {
        assert_eq!(mine.values.get(key), Some(&json!(want)), "{key}");
    }
    let file = read_json(&root.join(".shale").join("settings.json"));
    assert!(file.get("xwiki").is_none() && file["sinks"]["xwiki"]["push"]["url"] == "https://wiki.example.test/", "{file}");
    // the keyring: the new entries hold what the old ones held, the old ones are cleared
    assert_eq!(addon_secret(ID, SINK, "password").as_ref().map(|s| s.expose()), Some("the-password"));
    assert_eq!(addon_secret(ID, SINK, "cookie").as_ref().map(|s| s.expose()), Some("JSESSIONID=abc"));
    assert!(raw_lookup_for_test("shale-xwiki", "https://wiki.example.test", "move-xwiki-user").is_none() && raw_lookup_for_test("shale-xwiki-cookie", "https://wiki.example.test", "session").is_none());
    // the state and the status are the sink's first, and the old files stay where they are
    assert_eq!(read_json(&writeback::state_path(&root, ID, SINK)), state);
    assert_eq!(read_json(&writeback::status_path(&root, ID, SINK)), status);
    assert!(root.join(".shale").join("xwiki-state.json").is_file() && root.join(".shale").join("xwiki-status.json").is_file());

    // a second run changes nothing: not the settings, not the files, and it says nothing
    let before = std::fs::read(root.join(".shale").join("settings.json")).unwrap();
    let new_state = std::fs::read(writeback::state_path(&root, ID, SINK)).unwrap();
    let mut again = open(&root);
    assert_eq!(run_vault(&root, &mut again), Report::default());
    assert_eq!(std::fs::read(root.join(".shale").join("settings.json")).unwrap(), before);
    assert_eq!(std::fs::read(writeback::state_path(&root, ID, SINK)).unwrap(), new_state);
    // and the person's later changes to the sink are not overwritten by a state file that is still there
    std::fs::write(writeback::state_path(&root, ID, SINK), b"{\"version\": 1, \"pages\": {}}").unwrap();
    let mut third = open(&root);
    assert_eq!(run_vault(&root, &mut third), Report::default());
    assert_eq!(std::fs::read(writeback::state_path(&root, ID, SINK)).unwrap(), b"{\"version\": 1, \"pages\": {}}");
}

// spec: EXT-141
#[test]
fn ext_141_a_sink_block_that_is_there_wins_and_a_target_left_empty_stays_empty() {
    // an empty target stays empty: the helper's default is the vault's folder name (EXT-134), as before the move
    let (_d, root) = vault_with("move-xwiki-space", "Office", Some(json!({"enabled": true, "url": "https://w.example.test"})));
    let mut data = open(&root);
    run_vault(&root, &mut data);
    assert!(settings::read(&data.settings, ID, SINK).values.get("space").is_none());
    // a block of the sink made by the person is never overwritten by the old one
    let (_d3, root3) = vault_with("move-xwiki-wins", "Office", Some(old_block("move-xwiki-none")));
    let mut data3 = open(&root3);
    let mut mine = settings::SinkSettings { enabled: true, ..Default::default() };
    mine.values.insert("url".into(), json!("https://new.example.test"));
    settings::write(&mut data3.settings, ID, SINK, &mine);
    data3.save().unwrap();
    let mut data3 = open(&root3);
    run_vault(&root3, &mut data3);
    let kept = settings::read(&data3.settings, ID, SINK);
    assert_eq!(kept.values.get("url"), Some(&json!("https://new.example.test")));
    assert!(data3.settings.other.get("xwiki").is_none(), "the old block is removed all the same");
}

// spec: EXT-141
#[test]
fn ext_141_a_vault_without_the_old_block_or_files_is_not_touched_and_a_state_file_alone_is_taken_over() {
    let (_d, root) = vault_with("move-xwiki-none", "Plain", None);
    let before = std::fs::read(root.join(".shale").join("settings.json")).unwrap();
    let mut data = open(&root);
    assert_eq!(run_vault(&root, &mut data), Report::default());
    assert_eq!(std::fs::read(root.join(".shale").join("settings.json")).unwrap(), before);
    assert!(!root.join(".shale").join("sinks").exists(), "nothing is made");
    // the state file of a vault whose block is gone is still the sink's first state
    std::fs::write(root.join(".shale").join("xwiki-state.json"), b"{\"version\": 1, \"pages\": {}}").unwrap();
    let mut data = open(&root);
    let report = run_vault(&root, &mut data);
    assert!(report.problems.is_empty() && !report.changed, "{report:?}");
    assert!(writeback::state_path(&root, ID, SINK).is_file());
}

// spec: SYNC-163
#[test]
fn sync_163_the_xwiki_state_files_are_not_copied_while_the_files_are_busy_and_are_at_a_later_opening() {
    let (_dir, root) = vault_with("move-xwiki-busy", "Office", None);
    let old = root.join(".shale").join("xwiki-state.json");
    std::fs::write(&old, "{\"version\": 1}").unwrap();
    let new = writeback::state_path(&root, ID, SINK);
    let held = crate::git::TreeLock::for_vault(&root).try_hold().unwrap();
    let report = run_vault(&root, &mut open(&root));
    assert_eq!(report.problems, [crate::i18n::tr("templates-tree-busy")]);
    assert!(!new.exists() && old.is_file(), "nothing was written");
    drop(held);
    let report = run_vault(&root, &mut open(&root));
    assert!(report.problems.is_empty(), "{report:?}");
    assert!(new.is_file());
}
