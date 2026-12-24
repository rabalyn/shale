use super::*;
use crate::extension::services::device_state::stop_after;
use crate::extension::takeover::{before_start, with_old_files};
use serde_json::json;
use shale_fsio::fault::{arm, Fault, Step};
use shale_source_protocol::framing::{RpcError, STATE_DAMAGED};
use shale_source_protocol::Manifest;
use test_dir::TestDir;

const VAULT: &str = "9f2c4a1b07";
/// The names the older add-on gave the files of the account `Work`: written out, so that a change of how a name is made shows.
const CURSORS: &str = "Work-104ab921-9f2c4a1b07.json";
const PEOPLE: &str = "Work-104ab921-9f2c4a1b07.people.json";
const RETIRED: &str = "Work-104ab921-9f2c4a1b07.retired.json";
const FIRST_FORMAT: &str = "Work-9f2c4a1b07.json";
const DOCUMENTS: [(&str, &str); 3] = [("cursors", CURSORS), ("people", PEOPLE), ("retired", RETIRED)];

fn manifest() -> Manifest {
    toml::from_str(include_str!("../../crates/shale-addon-zammad/manifest.toml")).unwrap()
}

fn text(document: &str) -> &'static str {
    match document {
        "cursors" => r#"{"version":1,"queries":{"all":{"seeded":true,"last_id":0,"last_ok":7}},"contacts_ok":3}"#,
        "people" => r#"{"version":1,"tickets":{"7":{"title":"Printer","names":["Max Mustermann"]}}}"#,
        _ => r#"{"version":1,"ids":[3,9]}"#,
    }
}

fn expected(document: &str) -> Value {
    match document {
        "cursors" => json!({"state": {"queries": {"all": {"seeded": true, "last_id": 0, "last_ok": 7}}, "contacts_ok": 3}}),
        "people" => json!({"7": {"title": "Printer", "names": ["Max Mustermann"]}}),
        _ => json!({"3": true, "9": true}),
    }
}

fn old_dir(d: &TestDir) -> PathBuf {
    crate::extension::launch::work_dir(d, "zammad")
}

fn fixture(tag: &str) -> TestDir {
    let d = TestDir::new(tag);
    std::fs::create_dir_all(old_dir(&d)).unwrap();
    for (document, file) in DOCUMENTS {
        std::fs::write(old_dir(&d).join(file), text(document)).unwrap();
    }
    d
}

fn store(d: &TestDir) -> DeviceStore {
    with_old_files(d, "zammad", DeviceStore::new(d, "zammad", &manifest().state))
}

/// What the add-on gets when it asks for the document.
fn read(d: &TestDir, document: &str) -> Result<Value, RpcError> {
    let reply = store(d).handle(&json!({"op": "read", "account": "Work", "vault": VAULT, "document": document}))?;
    Ok(reply.get("entries").cloned().unwrap_or_else(|| json!({})))
}

fn write(d: &TestDir, document: &str) -> Result<Value, RpcError> {
    store(d).handle(&json!({"op": "write", "account": "Work", "vault": VAULT, "document": document, "set": {"100": true}}))
}

/// The document's file, when there is one.
fn kept(d: &TestDir, document: &str) -> Option<PathBuf> {
    let root = d.join("shale").join("addon-state").join("zammad");
    let folders = std::fs::read_dir(root).ok()?;
    folders.flatten().map(|f| f.path().join(format!("{document}.json"))).find(|p| p.exists())
}

fn left(d: &TestDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(old_dir(d)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

// spec: EXT-489, ZAM-031, ZAM-047, ZAM-048
#[test]
fn ext_489_each_file_of_the_older_zammad_add_on_moves_into_its_document_when_that_is_first_used() {
    let d = fixture("takeover-zammad-moves");
    before_start(&d, "zammad", Some(&manifest())).unwrap();
    assert_eq!(left(&d), [CURSORS, PEOPLE, RETIRED], "nothing moves before it is used");
    for (document, file) in DOCUMENTS {
        assert_eq!(read(&d, document).unwrap(), expected(document));
        assert!(!old_dir(&d).join(file).exists(), "{file}");
    }
    assert_eq!(left(&d), Vec::<String>::new());
    for (document, _) in DOCUMENTS {
        assert_eq!(read(&d, document).unwrap(), expected(document), "and stays");
    }
}

// spec: EXT-489
#[test]
fn ext_489_a_stop_at_any_point_of_a_zammad_takeover_loses_nothing() {
    for (document, file) in DOCUMENTS {
        let mut passed = false;
        for point in 0..12 {
            let d = fixture("takeover-zammad-stop");
            stop_after(Some(point));
            let stopped = read(&d, document);
            stop_after(None);
            if stopped.is_ok() {
                passed = true;
                break;
            }
            assert!(old_dir(&d).join(file).exists() || kept(&d, document).is_some(), "{document}, point {point}");
            assert_eq!(read(&d, document).unwrap(), expected(document), "{document}, point {point}");
            assert!(!old_dir(&d).join(file).exists(), "{document}, point {point}");
        }
        assert!(passed, "the takeover has more points than the test goes through");
    }
}

// spec: EXT-489
#[test]
fn ext_489_a_full_disk_leaves_the_zammad_file_and_answers_no_empty_document() {
    for step in [Step::Write, Step::SyncFile, Step::Rename] {
        for (document, file) in DOCUMENTS {
            let d = fixture("takeover-zammad-full");
            {
                let _full = arm(step, 0, Fault::NoSpace);
                assert_eq!(read(&d, document).unwrap_err().code, STATE_DAMAGED, "{step:?} {document}");
            }
            assert_eq!(std::fs::read_to_string(old_dir(&d).join(file)).unwrap(), text(document), "{step:?} {document}");
            assert!(kept(&d, document).is_none(), "{step:?} {document}");
            assert_eq!(read(&d, document).unwrap(), expected(document));
        }
    }
}

// spec: EXT-489, EXT-488, EXT-288
#[test]
fn ext_489_a_damaged_zammad_file_stays_and_refuses_the_read_and_the_write() {
    let bad = [
        ("cursors", "{ not json"),
        ("cursors", r#"{"version":2,"queries":{}}"#),
        ("people", r#"{"version":1,"tickets":[1]}"#),
        ("people", r#"{"version":"1","tickets":{}}"#),
        ("retired", r#"{"version":1,"ids":{"3":true}}"#),
        ("retired", r#"{"version":1,"ids":[3,"nine"]}"#),
    ];
    for (document, content) in bad {
        let d = fixture("takeover-zammad-damaged");
        let file = DOCUMENTS.iter().find(|x| x.0 == document).map(|x| x.1).unwrap();
        std::fs::write(old_dir(&d).join(file), content).unwrap();
        for answer in [read(&d, document), write(&d, document)] {
            let e = answer.unwrap_err();
            assert_eq!(e.code, STATE_DAMAGED, "{content}");
            assert!(e.message.contains("damaged"), "{e}");
        }
        assert_eq!(std::fs::read_to_string(old_dir(&d).join(file)).unwrap(), content);
        assert!(kept(&d, document).is_none(), "{content}");
    }
}

// spec: EXT-489
#[test]
fn ext_489_where_a_zammad_file_and_its_document_differ_data_waits_and_a_cache_uses_the_new_one() {
    let d = fixture("takeover-zammad-both");
    for (document, _) in DOCUMENTS {
        read(&d, document).unwrap();
    }
    // an older Shale ran again and wrote its files anew
    std::fs::write(old_dir(&d).join(RETIRED), r#"{"version":1,"ids":[11]}"#).unwrap();
    std::fs::write(old_dir(&d).join(CURSORS), r#"{"version":1,"queries":{}}"#).unwrap();
    let e = read(&d, "retired").unwrap_err();
    assert!(e.code == STATE_DAMAGED && e.message.contains("differ"), "{e}");
    assert_eq!(write(&d, "retired").unwrap_err().code, STATE_DAMAGED);
    assert!(old_dir(&d).join(RETIRED).exists());
    assert_eq!(read(&d, "cursors").unwrap(), expected("cursors"), "the cursors are a cache: the new ones are used");
    assert!(old_dir(&d).join(CURSORS).exists(), "and the old file is not removed");
}

// spec: EXT-489, ZAM-010
#[test]
fn ext_489_the_first_format_is_taken_over_only_while_there_is_no_later_file() {
    let d = fixture("takeover-zammad-first");
    std::fs::write(old_dir(&d).join(FIRST_FORMAT), r#"{"version":1,"queries":{}}"#).unwrap();
    assert_eq!(read(&d, "cursors").unwrap(), expected("cursors"), "the later file");
    assert!(old_dir(&d).join(FIRST_FORMAT).exists());
    let d = fixture("takeover-zammad-first-only");
    std::fs::rename(old_dir(&d).join(CURSORS), old_dir(&d).join(FIRST_FORMAT)).unwrap();
    assert_eq!(read(&d, "cursors").unwrap(), expected("cursors"));
    assert!(!old_dir(&d).join(FIRST_FORMAT).exists());
}

// spec: EXT-489
#[cfg(unix)]
#[test]
fn ext_489_a_link_in_the_place_of_a_zammad_file_is_not_followed() {
    for (document, file) in DOCUMENTS {
        let d = fixture("takeover-zammad-link");
        let outside = d.join("outside.json");
        std::fs::write(&outside, text(document)).unwrap();
        let old = old_dir(&d).join(file);
        std::fs::remove_file(&old).unwrap();
        std::os::unix::fs::symlink(&outside, &old).unwrap();
        assert!(read(&d, document).unwrap_err().message.contains("not a plain file"));
        assert!(std::fs::symlink_metadata(&old).unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), text(document));
        assert!(kept(&d, document).is_none());
    }
}

// spec: EXT-489
#[test]
fn ext_489_an_older_zammad_package_is_not_started_while_its_folder_is_there() {
    let d = fixture("takeover-zammad-package");
    let mut old = manifest();
    old.state.pop();
    for package in [Some(&old), None] {
        assert!(before_start(&d, "zammad", package).unwrap_err().contains("older"));
        assert_eq!(left(&d), [CURSORS, PEOPLE, RETIRED]);
    }
    before_start(&TestDir::new("takeover-zammad-none"), "zammad", None).unwrap();
}

// spec: EXT-489, EXT-487
#[test]
fn ext_489_two_programs_take_the_zammad_files_over_once() {
    let d = fixture("takeover-zammad-two");
    let programs: Vec<_> = (0..2)
        .map(|_| {
            let root = d.to_path_buf();
            std::thread::spawn(move || {
                let store = with_old_files(&root, "zammad", DeviceStore::new(&root, "zammad", &manifest().state));
                DOCUMENTS.map(|(document, _)| store.handle(&json!({"op": "read", "account": "Work", "vault": VAULT, "document": document})).unwrap()["entries"].clone())
            })
        })
        .collect();
    for program in programs {
        assert_eq!(program.join().unwrap(), DOCUMENTS.map(|(document, _)| expected(document)));
    }
    assert_eq!(left(&d), Vec::<String>::new());
}

// spec: ZAM-010, EXT-058, EXT-489
#[test]
fn ext_489_the_old_files_count_and_go_with_the_account_and_with_the_cache() {
    let d = fixture("takeover-zammad-drop");
    let other = "Work-b-0123456789-9f2c4a1b07.json";
    std::fs::write(old_dir(&d).join(other), "{}").unwrap();
    let size = |d: &TestDir| store(d).handle(&json!({"op": "size"})).unwrap()["bytes"].as_u64().unwrap();
    assert!(size(&d) > 0);
    store(&d).handle(&json!({"op": "clear_cache"})).unwrap();
    assert_eq!(left(&d), [PEOPLE, RETIRED], "every cursor file is the cache");
    store(&d).handle(&json!({"op": "forget", "account": "Work"})).unwrap();
    assert_eq!(left(&d), Vec::<String>::new());
    assert!(DOCUMENTS.iter().all(|(document, _)| read(&d, document).unwrap() == json!({})), "a removed account has nothing to take over");
    let d = fixture("takeover-zammad-keep");
    std::fs::write(old_dir(&d).join(other), "{}").unwrap();
    store(&d).handle(&json!({"op": "forget", "account": "Work"})).unwrap();
    assert_eq!(left(&d), [other], "another account's file is not this one's");
}

/// A file in the place of the old folder: it cannot be listed, on every system.
fn unlistable(d: &TestDir) {
    std::fs::create_dir_all(old_dir(d).parent().unwrap()).unwrap();
    std::fs::write(old_dir(d), "not a folder").unwrap();
}

// spec: EXT-489, EXT-058
#[test]
fn ext_489_an_old_folder_that_cannot_be_listed_is_an_error_and_never_an_empty_one() {
    let d = TestDir::new("takeover-zammad-unlistable");
    unlistable(&d);
    for op in [json!({"op": "forget", "account": "Work"}), json!({"op": "clear_cache"}), json!({"op": "size"})] {
        let e = store(&d).handle(&op).unwrap_err();
        assert!(e.message.contains("cannot be listed"), "{op}: {e}");
    }
    assert!(store(&d).is_forgotten("Work"));
}

// spec: EXT-489, ZAM-010
#[test]
fn ext_489_a_forgotten_account_whose_old_files_stayed_has_them_removed_and_never_taken_over() {
    for by_start in [true, false] {
        let d = TestDir::new("takeover-zammad-forgotten");
        unlistable(&d);
        store(&d).handle(&json!({"op": "forget", "account": "Work"})).unwrap_err();
        // (the folder is readable again)
        std::fs::remove_file(old_dir(&d)).unwrap();
        std::fs::create_dir_all(old_dir(&d)).unwrap();
        for (document, file) in DOCUMENTS {
            std::fs::write(old_dir(&d).join(file), text(document)).unwrap();
        }
        if by_start {
            before_start(&d, "zammad", Some(&manifest())).unwrap();
            assert_eq!(left(&d), Vec::<String>::new());
        }
        for (document, _) in DOCUMENTS {
            assert_eq!(read(&d, document).unwrap(), json!({}), "{document}, by_start {by_start}");
            assert!(kept(&d, document).is_none());
        }
        assert_eq!(left(&d), Vec::<String>::new());
        assert!(!store(&d).is_forgotten("Work"));
    }
}
