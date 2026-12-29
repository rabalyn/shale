use super::*;
use crate::extension::chat::{accounts_file, MATRIX};
use crate::extension::services::device_state::stop_after;
use shale_fsio::fault::{arm, Fault, Step};
use test_dir::TestDir;

const ACCOUNTS: &str = r#"{"accounts":[{"id":"a1","user_id":"@ada:example.org","device_id":"D1","homeserver":"https://one.example.org","method":"oauth","client_id":"C"},{"id":"a2","user_id":"@ben:example.org","device_id":"D2","homeserver":"https://two.example.org","method":"sso"}]}"#;
const CLIENTS: &str = r#"{"clients":{"https://auth.example.org/":"C"}}"#;

fn manifest() -> Manifest {
    toml::from_str(include_str!("../../crates/shale-addon-matrix/manifest.toml")).unwrap()
}

fn old_dir(d: &TestDir) -> PathBuf {
    work_dir(d, MATRIX)
}

fn document(d: &TestDir, name: &str) -> PathBuf {
    d.join("shale").join("addon-state").join(MATRIX).join("none.none").join(format!("{name}.json"))
}

fn fixture(tag: &str) -> TestDir {
    let d = TestDir::new(tag);
    let dir = old_dir(&d);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("accounts.json"), ACCOUNTS).unwrap();
    std::fs::write(dir.join("clients.json"), CLIENTS).unwrap();
    std::fs::write(dir.join("a2.remove"), "remove\n").unwrap();
    std::fs::write(dir.join("a3.remove"), "remove\n").unwrap();
    d
}

fn run(d: &TestDir) -> Result<(), String> {
    before_start(d, MATRIX, Some(&manifest()))
}

fn entries(d: &TestDir, name: &str) -> Value {
    serde_json::from_slice::<Value>(&std::fs::read(document(d, name)).unwrap()).unwrap()["entries"].clone()
}

/// The old files that are still there, by name.
fn left(d: &TestDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(old_dir(d)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

const OLD: [&str; 4] = ["a2.remove", "a3.remove", "accounts.json", "clients.json"];

fn assert_moved(d: &TestDir) {
    assert_eq!(left(d), Vec::<String>::new());
    let accounts = entries(d, "accounts");
    assert_eq!(accounts["a1"]["user_id"], "@ada:example.org");
    assert_eq!((&accounts["a1"]["client_id"], &accounts["a1"]["since"], accounts["a1"].get("remove")), (&json!("C"), &json!(0), None));
    assert_eq!((&accounts["a2"]["since"], &accounts["a2"]["remove"]), (&json!(1), &json!(true)));
    assert_eq!(accounts["a3"], json!({"id": "a3", "remove": true}));
    assert_eq!(entries(d, "clients"), json!({"https://auth.example.org/": "C"}));
}

// spec: EXT-489
#[test]
fn ext_489_the_files_of_the_older_matrix_add_on_move_into_the_store_and_the_core_reads_them_there() {
    let d = fixture("takeover-moves");
    run(&d).unwrap();
    assert_moved(&d);
    let dir = old_dir(&d);
    assert_eq!(accounts_file::records(&dir).unwrap().iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["a1", "a2"], "in order; the note of no account is not one");
    assert!(accounts_file::set_homeserver(&dir, "a1", "https://new.example.org").unwrap());
    assert_eq!(accounts_file::homeserver_of(&dir, "a1").as_deref(), Some("https://new.example.org"));
    assert_eq!(left(&d), Vec::<String>::new(), "no file of the old kind is written again");
    run(&d).unwrap();
    assert_eq!(entries(&d, "accounts")["a1"]["homeserver"], "https://new.example.org", "a later start changes nothing");
}

// spec: EXT-489
#[test]
fn ext_489_a_stop_at_any_point_loses_nothing_and_the_next_start_goes_on() {
    for point in 0..32 {
        let d = fixture("takeover-stop");
        stop_after(Some(point));
        let stopped = run(&d);
        stop_after(None);
        // every old file is still there, or the store holds what was in it
        let now = left(&d);
        for name in OLD.iter().filter(|n| !now.iter().any(|l| l == *n)) {
            match *name {
                "clients.json" => assert_eq!(entries(&d, "clients"), json!({"https://auth.example.org/": "C"}), "point {point}"),
                "accounts.json" => assert_eq!(entries(&d, "accounts")["a1"]["user_id"], "@ada:example.org", "point {point}"),
                note => assert_eq!(entries(&d, "accounts")[note.trim_end_matches(".remove")]["remove"], true, "point {point}: {note}"),
            }
        }
        run(&d).unwrap_or_else(|e| panic!("point {point}: {e}"));
        assert_moved(&d);
        // (the clients are a cache: a stop in their takeover holds nothing up)
        if stopped.is_ok() && now.is_empty() {
            assert!(point > 8, "the points were not passed: {point}");
            return;
        }
    }
    panic!("the takeover has more points than the test goes through");
}

// spec: EXT-489
#[test]
fn ext_489_a_full_disk_leaves_the_old_files_and_no_document() {
    for step in [Step::Write, Step::SyncFile, Step::Rename] {
        let d = fixture("takeover-full");
        {
            let _full = arm(step, 0, Fault::NoSpace);
            assert!(run(&d).is_err(), "{step:?}");
        }
        assert_eq!(left(&d), OLD, "{step:?}");
        assert!(!document(&d, "accounts").exists(), "{step:?}");
        run(&d).unwrap();
        assert_moved(&d);
    }
}

// spec: EXT-489
#[test]
fn ext_489_a_damaged_old_file_stays_and_nothing_starts_empty() {
    for bad in ["{ not json", r#"{"other":[]}"#, r#"{"accounts":[{"user_id":"@x:y"}]}"#, r#"{"accounts":[{"id":"a1"},{"id":"a1"}]}"#] {
        let d = fixture("takeover-damaged");
        std::fs::write(old_dir(&d).join("accounts.json"), bad).unwrap();
        assert!(run(&d).unwrap_err().contains("damaged"), "{bad}");
        assert_eq!(left(&d), OLD, "{bad}");
        assert_eq!(std::fs::read_to_string(old_dir(&d).join("accounts.json")).unwrap(), bad);
        assert!(!document(&d, "accounts").exists(), "{bad}");
    }
}

// spec: EXT-489
#[test]
fn ext_489_where_both_places_exist_and_differ_no_data_is_removed() {
    let d = fixture("takeover-both");
    run(&d).unwrap();
    let stored = std::fs::read(document(&d, "accounts")).unwrap();
    let other = ACCOUNTS.replace("@ada:example.org", "@eve:example.org");
    std::fs::write(old_dir(&d).join("accounts.json"), &other).unwrap();
    assert!(run(&d).unwrap_err().contains("differ"));
    assert_eq!(std::fs::read_to_string(old_dir(&d).join("accounts.json")).unwrap(), other);
    assert_eq!(std::fs::read(document(&d, "accounts")).unwrap(), stored);
    // the same content again: the old file is not needed any more
    std::fs::write(old_dir(&d).join("accounts.json"), ACCOUNTS).unwrap();
    // a cache that differs is made again: the new one stays and holds nothing up
    std::fs::write(old_dir(&d).join("clients.json"), r#"{"clients":{"https://auth.example.org/":"OLD"}}"#).unwrap();
    run(&d).unwrap();
    assert_eq!(left(&d), ["clients.json"]);
    assert_eq!(entries(&d, "clients"), json!({"https://auth.example.org/": "C"}));
}

// spec: EXT-489
#[cfg(unix)]
#[test]
fn ext_489_a_link_in_the_old_place_is_not_followed() {
    let d = fixture("takeover-link");
    let outside = d.join("outside.json");
    std::fs::write(&outside, ACCOUNTS).unwrap();
    let old = old_dir(&d).join("accounts.json");
    std::fs::remove_file(&old).unwrap();
    std::os::unix::fs::symlink(&outside, &old).unwrap();
    assert!(run(&d).unwrap_err().contains("not a plain file"));
    assert!(std::fs::symlink_metadata(&old).unwrap().file_type().is_symlink());
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), ACCOUNTS);
    assert!(!document(&d, "accounts").exists());
}

// spec: EXT-489
#[test]
fn ext_489_an_add_on_that_does_not_name_the_documents_is_not_started_and_nothing_moves() {
    let d = fixture("takeover-old-package");
    let mut old = manifest();
    old.state.clear();
    for package in [Some(&old), None] {
        assert!(before_start(&d, MATRIX, package).unwrap_err().contains("older"));
        assert_eq!(left(&d), OLD);
        assert!(!d.join("shale").join("addon-state").exists());
    }
}

// spec: EXT-489, EXT-487
#[test]
fn ext_489_the_folder_is_locked_for_the_whole_takeover_so_two_programs_move_it_once() {
    let d = fixture("takeover-two");
    let decls = manifest().state;
    let store = DeviceStore::new(&d, MATRIX, &decls);
    let lock = document(&d, "accounts").with_file_name(".lock");
    let what = TakeOver { account: None, vault: None, document: "accounts", old: &[old_dir(&d).join("accounts.json")] };
    store
        .take_over(&what, |found| {
            assert!(crate::fsutil::try_lock_file(&lock).unwrap().is_none(), "another program waits");
            matrix_accounts(found)
        })
        .unwrap();
    let d = fixture("takeover-both-programs");
    let programs: Vec<_> = (0..2)
        .map(|_| {
            let root = d.to_path_buf();
            std::thread::spawn(move || before_start(&root, MATRIX, Some(&manifest())))
        })
        .collect();
    programs.into_iter().for_each(|p| p.join().unwrap().unwrap());
    assert_moved(&d);
}
