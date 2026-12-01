//! The tests of the device-local state of a sync (ZAM-031, ZAM-032, ZAM-085).

use super::*;

// spec: ZAM-031
#[test]
fn zam_031_the_cursor_and_the_sync_points_are_saved_and_read_back_and_a_missing_file_is_a_seed() {
    let dir = test_dir::TestDir::new("zammad-state");
    let path = path_of(dir.path(), "Work", Path::new("/vaults/one"));
    assert_eq!(AccountState::load(&path), AccountState::default(), "no file: nothing is seeded");
    let mut s = AccountState::default();
    s.queries.insert("vpn".into(), QueryState { seeded: false, last_id: 120, last_ok: 0 });
    s.queries.insert("all".into(), QueryState { seeded: true, last_id: 0, last_ok: 1_795_000_000 });
    s.save(&path).unwrap();
    let back = AccountState::load(&path);
    assert_eq!(back.queries, s.queries);
    assert_eq!(back.version, 1, "versioned like the other files");
}

// spec: SEC-048
#[test]
fn sec_048_without_a_data_folder_the_state_folder_is_not_in_the_shared_temp_folder() {
    let none = dir_in(None);
    assert!(none.starts_with(crate::userdirs::no_home_dir()), "the folder that cannot be made: {}", none.display());
    assert!(!none.starts_with(std::env::temp_dir()), "never the shared temp folder");
    assert!(std::fs::create_dir_all(&none).is_err(), "so a run reports an error instead of writing");
    let base = test_dir::TestDir::new("zammad-state-dir");
    assert_eq!(dir_in(Some(base.path().to_path_buf())), base.path().join("shale").join("zammad"));
}

// spec: ZAM-085
#[test]
fn zam_085_the_state_of_an_account_lives_in_the_data_folder_per_vault_and_account_and_never_in_the_vault() {
    let a = path_of(Path::new("/data/shale/zammad"), "Work", Path::new("/vaults/one"));
    assert_eq!(a, path_of(Path::new("/data/shale/zammad"), "Work", Path::new("/vaults/one")));
    assert_ne!(a, path_of(Path::new("/data/shale/zammad"), "Work", Path::new("/vaults/two")), "another vault is another state");
    assert_ne!(a, path_of(Path::new("/data/shale/zammad"), "Home", Path::new("/vaults/one")));
    assert!(a.starts_with("/data/shale/zammad") && a.to_string_lossy().ends_with(".json"));
    let name = path_of(Path::new("/d"), "a/b:c", Path::new("/v")).file_name().unwrap().to_string_lossy().into_owned();
    assert!(!name.contains(['/', ':']), "{name}");
    assert!(dir().ends_with("shale/zammad"), "{}", dir().display());
}

// spec: ZAM-010
#[test]
fn zam_010_a_state_file_of_the_first_format_is_still_read_and_removed_with_exactly_its_account() {
    let dir = test_dir::TestDir::new("zammad-state-old");
    let root = Path::new("/vaults/one");
    let hash = crate::pdf::tex::archive::sha256_hex(root.to_string_lossy().as_bytes());
    let old = dir.path().join(format!("Work-{}.json", &hash[..10]));
    let mut s = AccountState::default();
    s.queries.insert("all".into(), QueryState { seeded: true, last_id: 0, last_ok: 5 });
    s.save(&old).unwrap();
    let path = path_for_run(dir.path(), "Work", root);
    assert_eq!(path, path_of(dir.path(), "Work", root));
    assert!(AccountState::load(&path).queries == s.queries, "read from the old file and kept under the new name");
    assert_eq!(path_for_run(dir.path(), "Work", root), path, "a second run uses the new file");
    let name = format!("Work-{}.json", &hash[..10]);
    assert!(is_state_of(&name, "Work") && !is_state_of(&name, "Wor"));
    assert!(!is_state_of("Work-x-0123456789.json", "Work") && !is_state_of("Work-0123456789.json.bak", "Work"));
}
