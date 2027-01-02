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

/// A note that cannot be read (not UTF-8) with `body` after its damaged line.
fn damaged(v: &Path, rel: &str, body: &str) {
    std::fs::create_dir_all(v.join(rel).parent().unwrap()).unwrap();
    std::fs::write(v.join(rel), [&b"Gr\xc3\xbc\xc3\x9fe aus K\xc3\xb6ln, ein \xff Byte\n"[..], body.as_bytes()].concat()).unwrap();
}

/// How many note files `run` read to look for what they may link.
fn link_reads<T>(run: impl FnOnce() -> T) -> (T, usize) {
    use crate::vault::unread_links::READS;
    let before = READS.get();
    let out = run();
    (out, READS.get() - before)
}

fn unknown(note: &str) -> Option<guard::Why> {
    Some(guard::Why::LinkedUnknown(note.into()))
}

// spec: SYNC-141, #1823
#[test]
fn sync_141_each_unreadable_note_is_read_once_and_none_when_every_note_can_be_read() {
    let v = vault("reads");
    let files = ["a.png", "b.png", "c.png", "d.png"];
    for f in files {
        write(&v, f, "x");
    }
    assert_eq!(link_reads(|| check(&v, &[], &files).0), (vec![], 0));
    damaged(&v, "One.md", "![[a.png]]\n");
    damaged(&v, "Two.md", "![[b.png]]\n");
    let (found, reads) = link_reads(|| check(&v, &[], &files).0);
    assert_eq!(reads, 2, "each note once, not once for each file");
    assert_eq!((why(&found, "a.png"), why(&found, "b.png"), why(&found, "c.png")), (unknown("One.md"), unknown("Two.md"), None));
    // a note and no file that is none: nothing is read
    assert_eq!(link_reads(|| check(&v, &[], &["Meeting.md"]).0).1, 0);
}

// spec: SYNC-141, SYNC-244, #1823
#[test]
fn sync_244_the_kept_list_follows_the_bytes_of_an_unreadable_note_and_its_becoming_readable() {
    let v = vault("follows");
    damaged(&v, "Bad.md", "![[a.png]]\n");
    assert_eq!(why(&check(&v, &[], &["a.png"]).0, "a.png"), unknown("Bad.md"), "a file that is not there, by its name");
    assert_eq!(why(&check(&v, &[], &["b.png"]).0, "b.png"), None);
    damaged(&v, "Bad.md", "![[b.png]]\n");
    assert_eq!(why(&check(&v, &[], &["b.png"]).0, "b.png"), unknown("Bad.md"));
    write(&v, "b.png", "appears");
    assert_eq!(why(&check(&v, &[], &["b.png"]).0, "b.png"), unknown("Bad.md"));
    write(&v, "Bad.md", "readable now\n");
    assert_eq!(why(&check(&v, &[], &["b.png"]).0, "b.png"), None);
}

/// The check of a snapshot of these files (SYNC-246), with the notes of `open`; `new` as given.
fn snapshot_check(open: &crate::vault::Vault, files: &[(&str, bool)]) -> Vec<(String, guard::Why)> {
    let notes = super::seen::OpenNotes::of(open, &crate::vault_state::VaultSettings::default());
    let files: Vec<guard::Changed> = files.iter().map(|(f, new)| (PathBuf::from(f), "blob".to_string(), *new)).collect();
    let source = |v: &Path, folders: &[String]| super::seen::current(v, folders, Some(&notes));
    let found = guard::findings_from(&source, &Git::default(), &open.root, &[], &files, false);
    found.into_iter().map(|f| (f.path, f.why)).collect()
}

// spec: SYNC-141, SYNC-246, #1823
#[test]
fn sync_141_a_note_that_cannot_be_opened_holds_every_picture_and_one_that_is_gone_holds_none() {
    let v = vault("unopened");
    damaged(&v, "Garden/Bad.md", "no names here\n");
    let open = crate::vault::Vault::open(&v).unwrap();
    let files = [("z_media/new.png", true), ("z_media/changed.png", false), (".hidden/pic.png", true)];
    assert_eq!(snapshot_check(&open, &files), []);
    // a folder stands where the note was: it cannot be read at all (also as root and on Windows)
    std::fs::remove_file(v.join("Garden/Bad.md")).unwrap();
    std::fs::create_dir(v.join("Garden/Bad.md")).unwrap();
    let found = snapshot_check(&open, &files);
    assert_eq!((why(&found, "z_media/new.png"), why(&found, "z_media/changed.png"), why(&found, ".hidden/pic.png")), (unknown("Garden/Bad.md"), unknown("Garden/Bad.md"), None));
    std::fs::remove_dir(v.join("Garden/Bad.md")).unwrap();
    assert_eq!(snapshot_check(&open, &files), [], "a note that is gone links nothing");
}

// spec: SYNC-141, SYNC-246, #1823
#[test]
fn sync_141_a_snapshot_says_of_an_unreadable_note_what_the_sync_says() {
    let v = vault("agree");
    damaged(&v, "Garden/Bad.md", "![[a.png]]\n");
    write(&v, "a.png", "x");
    write(&v, "b.png", "x");
    let open = crate::vault::Vault::open(&v).unwrap();
    let sync = check(&v, &[], &["a.png", "b.png"]).0;
    assert_eq!(sync, snapshot_check(&open, &[("a.png", true), ("b.png", true)]));
    assert_eq!(sync, [("a.png".to_string(), guard::Why::LinkedUnknown("Garden/Bad.md".into()))]);
}
