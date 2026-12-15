// spec: EXT-109
//! The tests of the device-local state of a sync (ZAM-031, ZAM-032, ZAM-085, ZAM-010, EXT-103).

use super::*;

// spec: ZAM-031
#[test]
fn zam_031_the_cursor_and_the_sync_points_are_saved_and_read_back_and_a_missing_file_is_a_seed() {
    let dir = test_dir::TestDir::new("zammad-state");
    let path = path_of(dir.path(), "Work", "9f2c4a1b07");
    assert_eq!(AccountState::load(&path), AccountState::default(), "no file: nothing is seeded");
    let mut s = AccountState::default();
    s.queries.insert("vpn".into(), QueryState { seeded: false, last_id: 120, last_ok: 0, ..QueryState::default() });
    s.queries.insert("all".into(), QueryState { seeded: true, last_id: 0, last_ok: 1_795_000_000, ..QueryState::default() });
    s.save(&path).unwrap();
    let back = AccountState::load(&path);
    assert_eq!(back.queries, s.queries);
    assert_eq!(back.version, 1, "versioned like the other files");
    std::fs::write(&path, b"{ not json").unwrap();
    assert_eq!(AccountState::load(&path), AccountState::default(), "a damaged file is a seed, not a failure");
}

// spec: ZAM-125
#[test]
fn zam_125_the_text_and_the_reach_of_a_query_are_saved_and_an_old_file_has_none() {
    let dir = test_dir::TestDir::new("zammad-state-text");
    let path = path_of(dir.path(), "Work", "9f2c4a1b07");
    let mut s = AccountState::default();
    s.queries.insert("all".into(), QueryState { seeded: true, last_id: 0, last_ok: 7, text: Some("tags:vpn".into()), from: 1_790_000_000, ..QueryState::default() });
    s.save(&path).unwrap();
    assert_eq!(AccountState::load(&path).queries, s.queries, "the text and the reach are kept");
    // the file of the versions before: no text, no reach
    std::fs::write(&path, br#"{"version": 1, "queries": {"all": {"seeded": true, "last_id": 0, "last_ok": 7}}}"#).unwrap();
    let old = &AccountState::load(&path).queries["all"];
    assert_eq!((old.seeded, old.last_ok, old.text.as_deref(), old.from), (true, 7, None, 0), "an old file stores no text: the sync takes the current one as known");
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
    s.queries.insert("all".into(), QueryState { seeded: true, last_id: 0, last_ok: 5, ..QueryState::default() });
    s.save(&old).unwrap();
    let path = path_for_run(dir.path(), "Work", "9f2c4a1b07").unwrap();
    assert_eq!(path, path_of(dir.path(), "Work", "9f2c4a1b07"));
    assert!(AccountState::load(&path).queries == s.queries, "read from the old file and kept under the new name");
    assert_eq!(path_for_run(dir.path(), "Work", "9f2c4a1b07").unwrap(), path, "a second run uses the new file");
    assert!(is_state_of("Work-9f2c4a1b07.json", "Work") && !is_state_of("Work-9f2c4a1b07.json", "Wor"));
    assert!(is_state_of("Work-9f2c4a1b07.retired.json", "Work"));
    assert!(!is_state_of("Work-x-0123456789.json", "Work") && !is_state_of("Work-0123456789.json.bak", "Work") && !is_state_of("accounts.json", "accounts"));
}

// spec: ZAM-010, #1394
#[test]
fn zam_010_an_old_state_file_that_is_damaged_or_cannot_be_read_stops_the_run_and_nothing_is_written_or_moved() {
    let dir = test_dir::TestDir::new("zammad-state-old-damaged");
    let new = path_of(dir.path(), "Work", "9f2c4a1b07");
    let old = dir.path().join("Work-9f2c4a1b07.json");
    // a damaged old file: it is not taken for an empty state, the new file is not made, the old one is as it was
    std::fs::write(&old, b"{ not json").unwrap();
    let why = path_for_run(dir.path(), "Work", "9f2c4a1b07").unwrap_err();
    assert!(why.contains("damaged") && why.contains("left as it is"), "{why}");
    assert!(std::fs::symlink_metadata(&new).is_err(), "nothing was written");
    assert_eq!(std::fs::read(&old).unwrap(), b"{ not json".to_vec(), "the old file is left as it is");
    // the same again: it stops again, it is not set aside by the second run
    assert!(path_for_run(dir.path(), "Work", "9f2c4a1b07").is_err());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "nothing was renamed or made: the old file is the only one");
    // an old file that cannot be read (a folder where it should be: reading it fails and it is not a missing file)
    std::fs::remove_file(&old).unwrap();
    std::fs::create_dir_all(&old).unwrap();
    let why = path_for_run(dir.path(), "Work", "9f2c4a1b07").unwrap_err();
    assert!(why.contains("cannot be read") && why.contains("left as it is"), "{why}");
    assert!(old.is_dir() && std::fs::symlink_metadata(&new).is_err());
    // no old file and no new one: the new name, nothing written; a new file that is there is used without looking at the old one
    std::fs::remove_dir_all(&old).unwrap();
    assert_eq!(path_for_run(dir.path(), "Work", "9f2c4a1b07").unwrap(), new);
    assert!(std::fs::symlink_metadata(&new).is_err());
    std::fs::write(&old, b"{ not json").unwrap();
    AccountState::default().save(&new).unwrap();
    assert_eq!(path_for_run(dir.path(), "Work", "9f2c4a1b07").unwrap(), new, "a new file is used, a damaged old one does not matter");
}

// spec: ZAM-010, EXT-104
#[test]
fn zam_010_forgetting_an_account_removes_its_state_in_every_vault_its_retired_ids_and_its_people_and_no_other_files() {
    let dir = test_dir::TestDir::new("zammad-forget");
    let work = path_of(dir.path(), "Work", "9f2c4a1b07");
    let work2 = path_of(dir.path(), "Work", "1111111111");
    let home = path_of(dir.path(), "Home", "9f2c4a1b07");
    for p in [&work, &work2, &home] {
        AccountState::default().save(p).unwrap();
    }
    Retired { version: 1, ids: [1].into() }.save(&retired_path(&work)).unwrap();
    PeopleStore { version: 0, tickets: [("7".to_string(), TicketPeople { owner: "Julia Agent".into(), ..TicketPeople::default() })].into() }.save(&people_path(&work)).unwrap();
    PeopleStore::default().save(&people_path(&home)).unwrap();
    assert!(!files_of(dir.path(), "Work").is_empty() && files_of(dir.path(), "Nobody").is_empty());
    forget(dir.path(), "Work").unwrap();
    assert!(!work.exists() && !work2.exists() && !retired_path(&work).exists() && !people_path(&work).exists());
    assert!(home.exists() && people_path(&home).exists(), "another account keeps its state");
    assert!(files_of(dir.path(), "Work").is_empty());
    forget(dir.path(), "Work").unwrap();
}

// spec: EXT-058, ZAM-031
#[test]
fn ext_058_clearing_the_cache_removes_the_cursors_of_every_account_and_keeps_the_retired_ids_and_the_people() {
    let dir = test_dir::TestDir::new("zammad-clear");
    let work = path_of(dir.path(), "Work", "9f2c4a1b07");
    let home = path_of(dir.path(), "Home", "9f2c4a1b07");
    for p in [&work, &home] {
        AccountState::default().save(p).unwrap();
    }
    Retired { version: 1, ids: [1].into() }.save(&retired_path(&work)).unwrap();
    PeopleStore::default().save(&people_path(&home)).unwrap();
    std::fs::write(dir.path().join("notes.txt"), b"not ours").unwrap();
    let before = size_all(dir.path());
    assert!(before > 0);
    clear_cache(dir.path()).unwrap();
    assert!(!work.exists() && !home.exists(), "the next run of each account is a seed");
    assert!(retired_path(&work).exists() && people_path(&home).exists(), "data, not cache: a deleted ticket must not come back and an anonymize needs the people");
    assert!(dir.path().join("notes.txt").exists());
    assert!(size_all(dir.path()) < before);
    clear_cache(&dir.path().join("nothing-here")).unwrap();
}

// spec: ZAM-048
#[test]
fn zam_048_the_people_of_the_tickets_are_saved_next_to_the_state_and_read_back() {
    let dir = test_dir::TestDir::new("zammad-people");
    let state = path_of(dir.path(), "Work", "9f2c4a1b07");
    let path = people_path(&state);
    assert_eq!(path.file_name().unwrap().to_string_lossy(), format!("{}.people.json", state.file_stem().unwrap().to_string_lossy()));
    assert!(PeopleStore::load(&path).tickets.is_empty());
    let people = TicketPeople {
        title: "VPN".into(),
        owner: "Julia Agent".into(),
        customer: "Max Mustermann".into(),
        people: vec!["Max Mustermann".into()],
        users: Some(vec![5]),
        names: vec!["Max Mustermann".into()],
        addresses: vec!["max@kunde.example".into()],
        phones: vec!["+49 170 1234567".into()],
    };
    PeopleStore { version: 0, tickets: [("7".to_string(), people.clone())].into() }.save(&path).unwrap();
    let back = PeopleStore::load(&path);
    assert_eq!((back.version, back.tickets["7"].clone()), (1, people));
    assert!(is_state_of(path.file_name().unwrap().to_str().unwrap(), "Work") && !is_state_of(path.file_name().unwrap().to_str().unwrap(), "Wor"));
}

// spec: ZAM-047, ZAM-031, EXT-288
#[test]
fn zam_047_a_damaged_state_file_is_kept_beside_it_and_never_read_as_empty_and_written_over() {
    let dir = test_dir::TestDir::new("zammad-state-damaged");
    let path = path_of(dir.path(), "Work", "9f2c4a1b07");
    let broken = |dir: &Path| std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".broken-")).count();
    // the sync state and the people: set aside (the next run starts without them), the run says so
    for (file, set_aside) in [(path.clone(), true), (people_path(&path), true)] {
        std::fs::write(&file, b"{ not json").unwrap();
        let checked = if file == path { check::<AccountState>(&file, set_aside) } else { check::<PeopleStore>(&file, set_aside) };
        let err = checked.unwrap_err();
        assert!(err.contains("damaged") && err.contains(".broken-"), "{err}");
        assert!(!file.exists(), "the damaged file is kept beside it");
    }
    assert_eq!(broken(dir.path()), 2);
    // the retired ids: left where they are, so that nothing the retention deleted comes back
    let retired = retired_path(&path);
    std::fs::write(&retired, b"{ not json").unwrap();
    assert!(check::<Retired>(&retired, false).unwrap_err().contains("left as it is"));
    assert_eq!(std::fs::read(&retired).unwrap(), b"{ not json");
    // a save of the retired ids over a damaged file does not set it aside either: the next run would fetch the deleted tickets again
    assert!(Retired::default().save(&retired).is_err() && broken(dir.path()) == 2);
    assert_eq!(std::fs::read(&retired).unwrap(), b"{ not json");
    // the others are set aside by a save, and the next save works
    std::fs::write(&path, b"{ not json").unwrap();
    assert!(AccountState::default().save(&path).is_err() && broken(dir.path()) == 3);
    AccountState::default().save(&path).unwrap();
}

// spec: ZAM-047, ZAM-031
#[test]
fn zam_047_a_state_file_that_cannot_be_read_is_left_alone_and_a_save_does_not_replace_it() {
    let dir = test_dir::TestDir::new("zammad-state-unreadable");
    let path = path_of(dir.path(), "Work", "9f2c4a1b07");
    // (a folder where the file should be: reading it fails on every system, and it is not a missing file)
    std::fs::create_dir_all(&path).unwrap();
    assert!(check::<AccountState>(&path, true).unwrap_err().contains("cannot be read"));
    assert!(AccountState::default().save(&path).is_err());
    assert!(path.is_dir(), "left alone");
}
