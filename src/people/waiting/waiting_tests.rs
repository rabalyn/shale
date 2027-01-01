//! The store and the list of what waits (PPL-060, PPL-061, PPL-065, PPL-067), without the window.

use super::store::{self, Kind, Problem, Record};
use super::{declined_hash, list, list_for, notes_of, Entry, Listing, What};
use crate::git::TreeLock;
use crate::vault::Vault;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

const BOOK: &str = "Contacts";

fn books() -> Vec<String> {
    vec![BOOK.to_string(), "Zammad".to_string()]
}

fn at(path: &str) -> PathBuf {
    path.split('/').collect()
}

fn write(d: &TestDir, rel: &str, text: &str) {
    let path = d.join(at(rel));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn vault(tag: &str, notes: &[(&str, &str)]) -> TestDir {
    let d = TestDir::new(&format!("waiting-{tag}"));
    for (rel, text) in notes {
        write(&d, rel, text);
    }
    d
}

fn listed(d: &TestDir) -> Listing {
    let v = Vault::open(d).unwrap();
    list(d, &books(), &notes_of(&v))
}

fn field(note: &str, field: &str, value: &str, against: &str) -> Record {
    Record { note: at(note), identities: vec![], field: field.into(), source: "laptop".into(), day: "2026-12-23".into(), kind: Kind::Field { value: value.into(), against: against.into() } }
}

fn add(d: &TestDir, record: &Record) -> PathBuf {
    let tree = TreeLock::default();
    store::add(&tree.hold(), d, Path::new(BOOK), record).unwrap().0
}

const ANNA: &str = "---\ntype: person\nphone: \"+49 30 1\"\n---\n\nAnna\n";
const SOURCE: &str = "---\nsource: zammad\nown-contact: \"[[Contacts/Anna|Anna]]\"\nphone: \"+49 30 2\"\nemail: anna@example.org\n---\n";

#[test]
fn ppl_060_a_field_of_two_devices_a_source_a_block_and_a_removed_person_are_listed() {
    let group =
        "---\ntype: group\nmembers: []\n---\n\n> [!group] [[Team]]\n> - ~~[[Anna]]~~ (removed 2026-12-20)\n> - <mark style=\"background: #c6efce;\">[[Ben]] (added 2026-12-21)</mark>\n> - ~~[[Cara]]~~ (removed 2026-12-19) my own words\n";
    let d = vault("kinds", &[("Contacts/Anna.md", ANNA), ("Zammad/Anna Z.md", SOURCE), ("Contacts/Team.md", group)]);
    add(&d, &field("Contacts/Anna.md", "title", "Doctor", "Professor"));
    let found = listed(&d).entries;
    let stored = found.iter().find(|e| matches!(&e.what, What::Stored { field, value, .. } if field == "title" && value == "Doctor")).unwrap();
    assert_eq!((stored.note.clone(), stored.source.as_str(), stored.day.as_str(), stored.missing), (at("Contacts/Anna.md"), "laptop", "2026-12-23", false));
    let new: Vec<_> = found
        .iter()
        .filter_map(|e| match &e.what {
            What::New { field, value, current, items, .. } => Some((field.as_str(), value.as_str(), current.as_str(), *items)),
            _ => None,
        })
        .collect();
    assert_eq!(new, [("email", "anna@example.org", "", Some(0)), ("phone", "+49 30 2", "+49 30 1", Some(1))].map(|(f, v, c, i)| (if f == "email" { "emails" } else { f }, v, c, i)));
    let block = found.iter().find(|e| matches!(e.what, What::Block { .. })).unwrap();
    assert_eq!(block.what, What::Block { group: "Team".into(), added: vec!["Ben".into()], removed: vec!["Anna".into(), "Cara".into()], nth: None });
    assert_eq!(block.day, "2026-12-21");
    let removed: Vec<&What> = found.iter().map(|e| &e.what).filter(|w| matches!(w, What::Removed { .. })).collect();
    assert_eq!(removed, [&What::Removed { group: "Team".into(), person: "Anna".into(), own_text: false, nth: None }, &What::Removed { group: "Team".into(), person: "Cara".into(), own_text: true, nth: None }]);
    assert_eq!(found.len(), 6, "{found:?}");
}

// spec: PPL-060
#[test]
fn ppl_060_the_list_for_some_notes_is_the_part_of_the_whole_list_about_them() {
    let group = "---\ntype: group\nmembers: []\n---\n\n> [!group] [[Team]]\n> - ~~[[Anna]]~~ (removed 2026-12-20)\n";
    let other = SOURCE.replace("Anna|Anna", "Ben|Ben").replace("49 30 2", "49 30 3");
    let d = vault("some", &[("Contacts/Anna.md", ANNA), ("Contacts/Ben.md", ANNA), ("Zammad/Anna Z.md", SOURCE), ("Zammad/Ben Z.md", &other), ("Contacts/Team.md", group)]);
    add(&d, &field("Contacts/Anna.md", "title", "Doctor", "Professor"));
    add(&d, &field("Contacts/Ben.md", "title", "Doctor", "Professor"));
    add(&d, &field("Contacts/Gone.md", "title", "Doctor", ""));
    let v = Vault::open(&d).unwrap();
    let all = list(&d, &books(), &notes_of(&v)).entries;
    for some in [&["Contacts/Anna.md"][..], &["Contacts/Team.md", "Contacts/Gone.md"]] {
        let paths: Vec<PathBuf> = some.iter().map(|p| at(p)).collect();
        let got = list_for(&d, &books(), &notes_of(&v), &paths.iter().map(PathBuf::as_path).collect());
        let part: Vec<Entry> = all.iter().filter(|e| paths.contains(&e.note)).cloned().collect();
        assert!(!part.is_empty() && part.len() < all.len());
        assert_eq!(got, part, "{some:?}");
    }
}

#[test]
fn ppl_060_a_vault_without_any_gives_an_empty_list_and_the_list_reads_no_note_from_disk() {
    let d = vault("none", &[("Contacts/Anna.md", ANNA)]);
    let v = Vault::open(&d).unwrap();
    let notes = notes_of(&v);
    std::fs::remove_file(d.join(at("Contacts/Anna.md"))).unwrap();
    let got = list(&d, &books(), &notes);
    assert!(got.entries.is_empty() && got.stale.is_empty() && got.problems.is_empty(), "{got:?}");
}

#[test]
fn ppl_061_a_waiting_file_lies_in_the_hidden_folder_of_the_book_and_is_no_note_of_the_vault() {
    let d = vault("store", &[("Contacts/Anna.md", ANNA)]);
    let record = field("Contacts/Anna.md", "title", "\"Doctor: retired\"", "");
    let file = add(&d, &record);
    assert!(file.starts_with(at("Contacts/.waiting")) && file.extension().is_some_and(|e| e == "json"), "{}", file.display());
    let json = std::fs::read_to_string(d.join(&file)).unwrap();
    assert!(json.contains("\"note\": \"Anna.md\"") && json.contains("\"format\": 1"), "{json}");
    let read = store::read_all(&d, &books());
    assert_eq!((read.stored.len(), &read.stored[0].record, read.problems.len()), (1, &record, 0));
    let v = Vault::open(&d).unwrap();
    assert!(v.notes.keys().all(|p| !p.to_string_lossy().contains(".waiting")));
}

#[test]
fn ppl_061_a_value_that_no_answer_may_write_is_not_kept() {
    let d = vault("unsafe", &[("Contacts/Anna.md", ANNA)]);
    let tree = TreeLock::default();
    let guard = tree.hold();
    for bad in ["a\n---\nb: c", "&anchor", "[a, b]", "| text", "x # comment", "a: b", "\"open"] {
        assert!(store::add(&guard, &d, Path::new(BOOK), &field("Contacts/Anna.md", "title", bad, "")).is_err(), "{bad}");
    }
    for name in ["identities", "a: b", "- x", ""] {
        assert!(store::add(&guard, &d, Path::new(BOOK), &field("Contacts/Anna.md", name, "x", "")).is_err(), "{name}");
    }
    assert!(!d.join(at("Contacts/.waiting")).exists());
}

#[test]
fn ppl_061_a_file_of_another_device_is_read_as_hostile_and_never_deleted() {
    let d = vault("hostile", &[("Contacts/Anna.md", ANNA)]);
    let json = |note: &str| format!("{{\"format\":1,\"kind\":\"field\",\"note\":\"{note}\",\"identities\":[],\"field\":\"title\",\"value\":\"x\",\"against\":\"\",\"source\":\"s\",\"day\":\"d\"}}");
    write(&d, "Contacts/.waiting/a.json", &json("../Secret.md"));
    write(&d, "Contacts/.waiting/b.json", &json("/etc/x.md"));
    write(&d, "Contacts/.waiting/c.json", "{not json");
    write(&d, "Contacts/.waiting/d.json", "{\"format\":2}");
    write(&d, "Contacts/.waiting/e.json", &" ".repeat(store::MAX_FILE + 1));
    write(&d, "Contacts/.waiting/f.json", &json("Anna.txt"));
    let read = store::read_all(&d, &books());
    assert!(read.stored.is_empty(), "{read:?}");
    let why: Vec<&Problem> = read.problems.iter().map(|(_, p)| p).collect();
    assert_eq!(why.len(), 6);
    assert!(matches!(why[3], Problem::Newer(2)) && matches!(why[4], Problem::TooLarge), "{why:?}");
    let got = listed(&d);
    assert_eq!((got.problems.len(), got.entries.len()), (6, 0));
    assert_eq!(std::fs::read_dir(d.join(at("Contacts/.waiting"))).unwrap().count(), 6);
}

#[cfg(unix)]
#[test]
fn ppl_061_no_link_in_the_waiting_folder_is_followed() {
    let d = vault("links", &[("Contacts/Anna.md", ANNA), ("Outside/x.json", "{}")]);
    std::fs::create_dir_all(d.join(at("Contacts/.waiting"))).unwrap();
    std::os::unix::fs::symlink(d.join(at("Outside/x.json")), d.join(at("Contacts/.waiting/a.json"))).unwrap();
    let read = store::read_all(&d, &books());
    assert!(read.stored.is_empty() && matches!(read.problems[..], [(_, Problem::Damaged(_))]), "{read:?}");
    std::fs::remove_dir_all(d.join(at("Contacts/.waiting"))).unwrap();
    std::os::unix::fs::symlink(d.join("Outside"), d.join(at("Contacts/.waiting"))).unwrap();
    // a readable waiting file behind a linked folder is not read either
    let other = vault("links-other", &[("Contacts/Anna.md", ANNA)]);
    let file = add(&other, &field("Contacts/Anna.md", "title", "x", ""));
    std::fs::copy(other.join(file), d.join("Outside/ok.json")).unwrap();
    let read = store::read_all(&d, &books());
    assert!(read.stored.is_empty() && matches!(read.problems[..], [(_, Problem::Damaged(_))]), "{read:?}");
    std::fs::remove_file(d.join("Outside/ok.json")).unwrap();
    let tree = TreeLock::default();
    assert!(store::add(&tree.hold(), &d, Path::new(BOOK), &field("Contacts/Anna.md", "title", "x", "")).is_err());
    assert_eq!(std::fs::read_dir(d.join("Outside")).unwrap().count(), 1);
    assert!(store::read_all(&d, &books()).stored.is_empty());
}

// spec: PPL-067, DATA-022
// the break: in `store::read_all` delete the look at `is_save_leftover`: the value is listed twice, and a move of the note rewrites the hidden file too
#[test]
fn ppl_067_the_hidden_file_of_an_interrupted_save_is_no_second_value_and_does_not_follow() {
    let d = vault("hidden", &[("Contacts/Anna.md", ANNA)]);
    let file = add(&d, &field("Contacts/Anna.md", "title", "Doctor", "Professor"));
    let hidden = file.with_file_name(format!(".shale-swap-1-1-0-0000000000000000-{}", file.file_name().unwrap().to_string_lossy()));
    std::fs::copy(d.join(&file), d.join(&hidden)).unwrap();
    let read = store::read_all(&d, &books());
    assert_eq!(read.stored.iter().map(|s| s.file.clone()).collect::<Vec<_>>(), std::slice::from_ref(&file));
    assert!(read.problems.is_empty(), "{read:?}");
    let follows = store::follows(&d, &books(), &at("Contacts/Anna.md"), &at("Contacts/Anne.md"));
    assert_eq!(follows.iter().map(|f| f.file.clone()).collect::<Vec<_>>(), [file]);
}

fn declined(d: &TestDir, value: &str) {
    let record = Record { kind: Kind::Declined { sha256: declined_hash("phone", value) }, source: "zammad".into(), ..field("Contacts/Anna.md", "phone", "", "") };
    add(d, &record);
}

fn phones(got: &[Entry]) -> Vec<String> {
    got.iter().filter_map(|e| if let What::New { field, value, .. } = &e.what { (field == "phone").then(|| value.clone()) } else { None }).collect()
}

#[test]
fn ppl_065_a_declined_value_stays_quiet_and_another_one_is_a_new_question() {
    let d = vault("declined", &[("Contacts/Anna.md", ANNA), ("Zammad/Anna Z.md", SOURCE)]);
    declined(&d, "+49 30 2");
    assert!(!d.join(at("Contacts/.waiting")).read_dir().unwrap().any(|e| std::fs::read_to_string(e.unwrap().path()).unwrap().contains("30 2")), "the value is not kept");
    for _ in 0..10 {
        let got = listed(&d);
        assert_eq!((phones(&got.entries), got.stale.len()), (vec![], 0));
    }
    // the same number written another way is the same value
    write(&d, "Zammad/Anna Z.md", &SOURCE.replace("+49 30 2", "+49 (30) 2"));
    assert_eq!(phones(&listed(&d).entries), Vec::<String>::new());
    write(&d, "Zammad/Anna Z.md", &SOURCE.replace("+49 30 2", "+49 30 3"));
    assert_eq!(phones(&listed(&d).entries), ["+49 30 3"]);
    // the source goes back to the person's own number: the file has done its work
    write(&d, "Zammad/Anna Z.md", &SOURCE.replace("+49 30 2", "+49 30 1"));
    let got = listed(&d);
    assert_eq!((phones(&got.entries), got.stale.len()), (vec![], 1));
}

#[test]
fn ppl_064_a_value_the_field_holds_already_is_no_question() {
    let d = vault("held", &[("Contacts/Anna.md", ANNA)]);
    add(&d, &field("Contacts/Anna.md", "phone", "\"+49 30 1\"", "+49 30 9"));
    let got = listed(&d);
    assert_eq!((got.entries.len(), got.stale.len()), (0, 1));
}

#[test]
fn ppl_067_a_rename_in_shale_or_outside_keeps_the_entry_and_a_missing_note_is_shown() {
    let anna = "---\ntype: person\nidentities:\n  - source: carddav\n    account: home\n    id: abc\n    synced: 2026-01-01\ntitle: Professor\n---\n";
    let d = vault("rename", &[("Contacts/Anna.md", anna)]);
    let record = Record { identities: store::identities(anna), ..field("Contacts/Anna.md", "title", "Doctor", "Professor") };
    assert_eq!(record.identities, ["carddav:home/abc"]);
    add(&d, &record);
    let entry = |d: &TestDir| listed(d).entries.into_iter().next().unwrap();
    // by another program: found by the identity
    std::fs::rename(d.join(at("Contacts/Anna.md")), d.join(at("Contacts/Anna Smith.md"))).unwrap();
    assert_eq!((entry(&d).note, entry(&d).missing), (at("Contacts/Anna Smith.md"), false));
    // in Shale: the path in the file changes
    let tree = TreeLock::default();
    store::rename(&tree.hold(), &d, &books(), &at("Contacts/Anna.md"), &at("Contacts/Anna Smith.md")).unwrap();
    assert_eq!(store::read_all(&d, &books()).stored[0].record.note, at("Contacts/Anna Smith.md"));
    // into another book: the file goes with the note
    std::fs::create_dir_all(d.join("Zammad")).unwrap();
    std::fs::rename(d.join(at("Contacts/Anna Smith.md")), d.join(at("Zammad/Anna Smith.md"))).unwrap();
    store::rename(&tree.hold(), &d, &books(), &at("Contacts/Anna Smith.md"), &at("Zammad/Anna Smith.md")).unwrap();
    let moved = store::read_all(&d, &books());
    assert_eq!((moved.stored.len(), moved.stored[0].book.clone()), (1, at("Zammad")));
    std::fs::remove_file(d.join(at("Zammad/Anna Smith.md"))).unwrap();
    let gone = entry(&d);
    assert!(gone.missing && matches!(&gone.what, What::Stored { value, current, .. } if value == "Doctor" && current.is_empty()), "{gone:?}");
}
