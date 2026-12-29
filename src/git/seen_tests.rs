//! The check opens the vault only when something it is made from changed, and every such change is seen (SYNC-244). Work is counted, never timed.

use super::seen::WORK;
use super::*;
use crate::git::tests::write;
use std::path::{Path, PathBuf};

/// A vault folder with a note that names nobody yet known.
fn vault(tag: &str) -> test_dir::TestDir {
    let d = test_dir::TestDir::new(&format!("seen-{tag}"));
    write(&d, "Held.md", "---\ntype: email\n---\nhi\n");
    write(&d, "Meeting.md", "Met Grace Hopper today.\n");
    d
}

/// The check of these files, and (opens of the vault, notes read by those opens).
fn check(v: &Path, folders: &[&str], files: &[&str]) -> (Vec<(String, guard::Why)>, (usize, usize)) {
    let folders: Vec<String> = folders.iter().map(|f| f.to_string()).collect();
    let files: Vec<guard::Changed> = files.iter().map(|f| (PathBuf::from(f), "blob".to_string(), true)).collect();
    let before = WORK.get();
    let found = guard::findings(&Git::default(), v, &folders, &files, false);
    let after = WORK.get();
    (found.into_iter().map(|f| (f.path, f.why)).collect(), (after.0 - before.0, after.1 - before.1))
}

fn why(found: &[(String, guard::Why)], path: &str) -> Option<guard::Why> {
    found.iter().find(|(p, _)| p == path).map(|(_, w)| w.clone())
}

/// What an unchanged vault costs: nothing on Unix; elsewhere a stamp cannot vouch for a file, so it is opened again.
fn unchanged() -> usize {
    usize::from(!cfg!(unix))
}

// spec: SYNC-244
#[test]
fn sync_244_a_second_check_of_an_unchanged_vault_does_not_open_it_and_writes_nothing() {
    let v = vault("same");
    let (first, work) = check(&v, &[], &["Held.md", "Meeting.md"]);
    assert_eq!(work, (1, 2));
    let names = |d: &Path| std::fs::read_dir(d).unwrap().count();
    let entries = names(&v);
    let (second, work) = check(&v, &[], &["Held.md", "Meeting.md"]);
    assert_eq!(work.0, unchanged());
    assert_eq!(first, second);
    assert_eq!(why(&second, "Held.md"), Some(guard::Why::Kind("email".into())));
    assert_eq!(names(&v), entries, "nothing is kept in the vault");
}

// spec: SYNC-244
#[test]
fn sync_244_the_contacts_and_the_linked_files_come_from_one_opening() {
    let v = vault("one");
    write(&v, "Mail.md", "---\ntype: email\n---\n![[scan.png]]\n");
    write(&v, "scan.png", "x");
    let (found, work) = check(&v, &[], &["Meeting.md", "scan.png"]);
    assert_eq!(work.0, 1);
    assert_eq!(why(&found, "scan.png"), Some(guard::Why::Linked));
}

// spec: SYNC-244
#[test]
fn sync_244_the_content_of_the_judged_file_is_read_each_time() {
    let v = vault("content");
    write(&v, "list.csv", "a,b\n");
    assert_eq!(check(&v, &[], &["list.csv"]).0, []);
    write(&v, "list.csv", "a,ada@example.org\n");
    let (found, work) = check(&v, &[], &["list.csv"]);
    assert_eq!(work.0, unchanged(), "a file that is no note is no part of the list");
    assert!(matches!(why(&found, "list.csv"), Some(guard::Why::Found(crate::personal_data::Kind::Email, 1))));
}

// spec: SYNC-244
#[test]
fn sync_244_a_new_contact_note_is_seen() {
    let v = vault("new-contact");
    assert_eq!(why(&check(&v, &[], &["Meeting.md"]).0, "Meeting.md"), None);
    write(&v, "People/Grace Hopper.md", "---\ntype: person\n---\n");
    let (found, work) = check(&v, &[], &["Meeting.md"]);
    assert_eq!(work.0, 1);
    assert!(matches!(why(&found, "Meeting.md"), Some(guard::Why::Found(crate::personal_data::Kind::KnownContact, 1))));
}

// spec: SYNC-244
#[test]
fn sync_244_a_changed_contact_note_of_the_same_length_is_seen() {
    let v = vault("changed-contact");
    write(&v, "Contact.md", "---\ntype: person\nname: Grace Hoppes\n---\n");
    assert_eq!(why(&check(&v, &[], &["Meeting.md"]).0, "Meeting.md"), None);
    // written in place, at once: the same length, the same file
    std::fs::write(v.join("Contact.md"), "---\ntype: person\nname: Grace Hopper\n---\n").unwrap();
    let (found, work) = check(&v, &[], &["Meeting.md"]);
    assert_eq!(work.0, 1);
    assert!(why(&found, "Meeting.md").is_some());
}

// spec: SYNC-244
#[test]
fn sync_244_a_note_that_is_newly_private_holds_what_it_links() {
    let v = vault("mark");
    write(&v, "Plain.md", "![[scan.png]]\n");
    write(&v, "scan.png", "x");
    assert_eq!(check(&v, &[], &["scan.png"]).0, []);
    write(&v, "Plain.md", "---\ntype: email\n---\n![[scan.png]]\n");
    let (found, work) = check(&v, &[], &["scan.png"]);
    assert_eq!(work.0, 1);
    assert_eq!(why(&found, "scan.png"), Some(guard::Why::Linked));
}

// spec: SYNC-244
#[test]
fn sync_244_other_folders_of_the_rules_are_another_list() {
    let v = vault("rules");
    write(&v, "Secret/Plain.md", "![[scan.png]]\n");
    write(&v, "scan.png", "x");
    assert_eq!(check(&v, &[], &["scan.png"]).0, []);
    let (found, work) = check(&v, &["Secret"], &["scan.png"]);
    assert_eq!(work.0, 1);
    assert_eq!(why(&found, "scan.png"), Some(guard::Why::Linked));
}

// spec: SYNC-244
#[test]
fn sync_244_another_address_book_folder_in_the_settings_is_another_list() {
    let v = vault("settings");
    write(&v, "Kontakte/Grace Hopper.md", "no type\n");
    assert_eq!(why(&check(&v, &[], &["Meeting.md"]).0, "Meeting.md"), None);
    // (the settings lie in a hidden folder: no walk of the vault sees them)
    write(&v, ".shale/settings.json", r#"{"version": 1, "people_dir": "Kontakte"}"#);
    let (found, work) = check(&v, &[], &["Meeting.md"]);
    assert_eq!(work.0, 1);
    assert!(why(&found, "Meeting.md").is_some());
}

// spec: SYNC-244
#[test]
fn sync_244_a_renamed_contact_note_is_seen() {
    let v = vault("renamed");
    write(&v, "Contact.md", "---\ntype: person\n---\n");
    assert_eq!(why(&check(&v, &[], &["Meeting.md"]).0, "Meeting.md"), None);
    std::fs::rename(v.join("Contact.md"), v.join("Grace Hopper.md")).unwrap();
    let (found, work) = check(&v, &[], &["Meeting.md"]);
    assert_eq!(work.0, 1);
    assert!(why(&found, "Meeting.md").is_some());
}

// spec: SYNC-244
#[cfg(unix)]
#[test]
fn sync_244_a_contact_note_changed_under_an_old_time_of_change_is_seen() {
    let v = vault("old-time");
    write(&v, "Contact.md", "---\ntype: person\nname: Grace Hoppes\n---\n");
    let at = v.join("Contact.md");
    let then = std::fs::metadata(&at).unwrap().modified().unwrap();
    assert_eq!(why(&check(&v, &[], &["Meeting.md"]).0, "Meeting.md"), None);
    std::fs::write(&at, "---\ntype: person\nname: Grace Hopper\n---\n").unwrap();
    std::fs::File::options().write(true).open(&at).unwrap().set_modified(then).unwrap();
    assert!(why(&check(&v, &[], &["Meeting.md"]).0, "Meeting.md").is_some());
}
