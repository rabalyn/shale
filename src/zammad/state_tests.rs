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
