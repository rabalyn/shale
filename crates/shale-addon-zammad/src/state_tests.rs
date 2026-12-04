//! The tests of the device-local state of a sync (ZAM-031, ZAM-032, ZAM-085, ZAM-010, EXT-103).

use super::*;

// spec: ZAM-031
#[test]
fn zam_031_the_cursor_and_the_sync_points_are_saved_and_read_back_and_a_missing_file_is_a_seed() {
    let dir = test_dir::TestDir::new("zammad-state");
    let path = path_of(dir.path(), "Work", "9f2c4a1b07");
    assert_eq!(AccountState::load(&path), AccountState::default(), "no file: nothing is seeded");
    let mut s = AccountState::default();
    s.queries.insert("vpn".into(), QueryState { seeded: false, last_id: 120, last_ok: 0 });
    s.queries.insert("all".into(), QueryState { seeded: true, last_id: 0, last_ok: 1_795_000_000 });
    s.save(&path).unwrap();
    let back = AccountState::load(&path);
    assert_eq!(back.queries, s.queries);
    assert_eq!(back.version, 1, "versioned like the other files");
    std::fs::write(&path, b"{ not json").unwrap();
    assert_eq!(AccountState::load(&path), AccountState::default(), "a damaged file is a seed, not a failure");
}

// spec: ZAM-047
#[test]
fn zam_047_the_retired_ids_are_saved_next_to_the_state_and_read_back() {
    let dir = test_dir::TestDir::new("zammad-retired");
    let state = path_of(dir.path(), "Work", "9f2c4a1b07");
    let path = retired_path(&state);
    assert_eq!(path.file_name().unwrap().to_string_lossy(), format!("{}.retired.json", state.file_stem().unwrap().to_string_lossy()));
    assert!(Retired::load(&path).ids.is_empty());
    Retired { version: 0, ids: [7, 3, 7].into() }.save(&path).unwrap();
    assert_eq!(Retired::load(&path).ids.into_iter().collect::<Vec<_>>(), [3, 7]);
}

// spec: ZAM-085, EXT-103
#[test]
fn zam_085_the_state_of_an_account_lives_in_the_data_folder_per_vault_id_and_account_and_never_names_a_path() {
    let dir = Path::new("data");
    let a = path_of(dir, "Work", "9f2c4a1b07");
    assert_eq!(a, path_of(dir, "Work", "9f2c4a1b07"));
    assert_ne!(a, path_of(dir, "Work", "0000000000"), "another vault is another state");
    assert_ne!(a, path_of(dir, "Home", "9f2c4a1b07"));
    assert!(a.starts_with(dir) && a.to_string_lossy().ends_with("-9f2c4a1b07.json"), "{}", a.display());
    let name = path_of(Path::new("d"), "a/b:c", "v").file_name().unwrap().to_string_lossy().into_owned();
    assert!(!name.contains(['/', ':']), "{name}");
    // a vault id that is no plain name cannot make a path out of the data folder
    let odd = path_of(Path::new("d"), "a", "../../x").file_name().unwrap().to_string_lossy().into_owned();
    assert!(!odd.contains(['/', '\\']), "{odd}");
    // the file name is as it was before the move, so an install keeps its state (the hash of the account name is SHA-256)
    assert_eq!(a.file_name().unwrap().to_string_lossy(), format!("Work-{}-9f2c4a1b07.json", &sha256_hex("Work")[..8]));
    assert_eq!(sha256_hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

// spec: ZAM-010
#[test]
fn zam_010_a_state_file_of_the_first_format_is_still_read_and_removed_with_exactly_its_account() {
    let dir = test_dir::TestDir::new("zammad-state-old");
    let old = dir.path().join("Work-9f2c4a1b07.json");
    let mut s = AccountState::default();
    s.queries.insert("all".into(), QueryState { seeded: true, last_id: 0, last_ok: 5 });
    s.save(&old).unwrap();
    let path = path_for_run(dir.path(), "Work", "9f2c4a1b07");
    assert_eq!(path, path_of(dir.path(), "Work", "9f2c4a1b07"));
    assert!(AccountState::load(&path).queries == s.queries, "read from the old file and kept under the new name");
    assert_eq!(path_for_run(dir.path(), "Work", "9f2c4a1b07"), path, "a second run uses the new file");
    assert!(is_state_of("Work-9f2c4a1b07.json", "Work") && !is_state_of("Work-9f2c4a1b07.json", "Wor"));
    assert!(is_state_of("Work-9f2c4a1b07.retired.json", "Work"));
    assert!(!is_state_of("Work-x-0123456789.json", "Work") && !is_state_of("Work-0123456789.json.bak", "Work") && !is_state_of("accounts.json", "accounts"));
}

// spec: ZAM-010
#[test]
fn zam_010_forgetting_an_account_removes_its_state_in_every_vault_and_its_retired_ids_and_no_other_files() {
    let dir = test_dir::TestDir::new("zammad-forget");
    let work = path_of(dir.path(), "Work", "9f2c4a1b07");
    let work2 = path_of(dir.path(), "Work", "1111111111");
    let home = path_of(dir.path(), "Home", "9f2c4a1b07");
    for p in [&work, &work2, &home] {
        AccountState::default().save(p).unwrap();
    }
    Retired { version: 1, ids: [1].into() }.save(&retired_path(&work)).unwrap();
    Accounts::remember(dir.path(), "Work", &AccountConfig::default(), "9f2c4a1b07").unwrap();
    Accounts::remember(dir.path(), "Home", &AccountConfig::default(), "9f2c4a1b07").unwrap();
    assert!(size_of(dir.path(), "Work") > 0 && size_of(dir.path(), "Nobody") == 0);
    forget(dir.path(), "Work").unwrap();
    assert!(!work.exists() && !work2.exists() && !retired_path(&work).exists());
    assert!(home.exists(), "another account keeps its state");
    assert_eq!(size_of(dir.path(), "Work"), 0);
    assert_eq!(Accounts::read(dir.path()).accounts.keys().collect::<Vec<_>>(), ["Home"]);
    forget(dir.path(), "Work").unwrap();
}

// spec: EXT-103
#[test]
fn ext_103_the_accounts_served_are_remembered_with_their_settings_and_vault() {
    let dir = test_dir::TestDir::new("zammad-accounts");
    assert!(Accounts::read(dir.path()).accounts.is_empty());
    let settings = AccountConfig { url: "https://zammad.example".into(), ..AccountConfig::default() };
    Accounts::remember(dir.path(), "Work", &settings, "9f2c4a1b07").unwrap();
    Accounts::remember(dir.path(), "Work", &settings, "9f2c4a1b07").unwrap();
    let got = Accounts::read(dir.path());
    assert_eq!(got.accounts["Work"], Remembered { settings, vault: "9f2c4a1b07".into() });
    assert_eq!(got.version, 1);
}
