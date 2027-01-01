//! The tests of the matching with the own address book (ZAM-063 to ZAM-065). The sync that calls it is tested in
//! `sync_tests.rs`, what the views show of it in `contact_view_tests.rs`.

use super::*;
use crate::contacts::matching::{decide, parse_link, Decision};
use std::path::PathBuf;

fn own(notes: &[(&str, &str)]) -> Own {
    Own::new(notes.iter().filter_map(|(p, t)| OwnNote::from_text(p, t, "personalnummer")).collect())
}

fn who(name: &str, emails: &[&str], id: &str) -> Wanted {
    Wanted { name: name.into(), emails: emails.iter().map(|e| e.to_string()).collect(), org_id: id.into() }
}

fn linked(path: &str, how: How) -> Found {
    Found::Linked(path.into(), how)
}

const ZAMMAD: &str = "---\ntype: person\nsource: zammad\nzammad-account: Work\nzammad-user-id: 77\nname: Max Mustermann\nemail: max@kunde.example\nemails: [max@kunde.example, m.mustermann@kunde.example]\norg-user-id: P-4711\n---\n\n# Max Mustermann\n\n## My notes\nMeine Notiz.\n";

// spec: ZAM-063
#[test]
fn zam_063_the_user_id_comes_first_then_any_address_then_the_name_and_case_is_ignored() {
    let book = own(&[
        ("Adressbuch/Hans Meier", "---\ntype: person\npersonalnummer: p-4711\n---\n\n# Hans Meier\n"),
        ("Adressbuch/Max Mustermann", "---\ntype: person\nemail: Max@Kunde.example\n---\n\n# Max Mustermann\n"),
        ("Adressbuch/M. Mustermann", "# M.\n\nPrivat: m.mustermann@kunde.example\n"),
        ("Adressbuch/Erika", "---\nname: \"Mustermann, Erika\"\n---\n"),
    ]);
    // (1) the ID, although the address and the name fit other notes
    assert_eq!(book.find(&who("Max Mustermann", &["max@kunde.example"], "P-4711"), 1), linked("Adressbuch/Hans Meier", How::Id));
    // no ID configured or none in the note: (2) the address, in any case
    assert_eq!(book.find(&who("Max Mustermann", &["max@kunde.example"], ""), 1), linked("Adressbuch/Max Mustermann", How::Email));
    // the second address of the contact is as good as the first
    assert_eq!(book.find(&who("Someone", &["x@x.example", "M.Mustermann@kunde.example"], ""), 1), linked("Adressbuch/M. Mustermann", How::Email));
    // an ID that no own note has goes on to the address
    assert_eq!(book.find(&who("Max Mustermann", &["max@kunde.example"], "P-1"), 1), linked("Adressbuch/Max Mustermann", How::Email));
    // (3) the normalised name: the file name, or the `name` property, `Last, First` read as `First Last`, case ignored
    assert_eq!(book.find(&who("hans MEIER", &[], ""), 1), linked("Adressbuch/Hans Meier", How::Name));
    assert_eq!(book.find(&who("Erika Mustermann", &[], ""), 1), linked("Adressbuch/Erika", How::Name));
    // nothing fits
    assert_eq!(book.find(&who("Nobody Here", &["n@n.example"], "P-9"), 1), Found::Nothing);
}

// spec: ZAM-064
#[test]
fn zam_064_an_id_or_address_that_fits_two_notes_and_a_name_that_is_not_unique_are_possible_matches_not_links() {
    let book = own(&[
        ("A/Hans Meier", "---\npersonalnummer: 7\n---\nhans@x.example\n"),
        ("B/Hans Meier", "---\npersonalnummer: 7\n---\nhans@x.example\n"),
        ("A/Erika Muster", "# Erika\n"),
        ("A/Otto Normal", "# Otto\n"),
        ("B/Otto Normal", "# Otto\n"),
    ]);
    let two = Found::Possible(vec!["A/Hans Meier".into(), "B/Hans Meier".into()]);
    // the ID and the address each fit two notes: not linked, and the step does not go on to the next one
    assert_eq!(book.find(&who("Other Name", &["x@y.example"], "7"), 1), two);
    assert_eq!(book.find(&who("Other Name", &["hans@x.example"], ""), 1), two);
    // a name of two own notes
    assert_eq!(book.find(&who("Otto Normal", &[], ""), 1), Found::Possible(vec!["A/Otto Normal".into(), "B/Otto Normal".into()]));
    // a name of one own note that two Zammad contacts have: unique on one side only
    assert_eq!(book.find(&who("Erika Muster", &[], ""), 2), Found::Possible(vec!["A/Erika Muster".into()]));
    // unique on both sides: linked
    assert_eq!(book.find(&who("Erika Muster", &[], ""), 1), linked("A/Erika Muster", How::Name));
}

// spec: ZAM-063
#[test]
fn zam_063_the_zammad_note_says_name_addresses_and_id_and_a_note_of_the_sync_is_no_own_contact() {
    let w = Wanted::from_text(ZAMMAD);
    assert_eq!(w, who("Max Mustermann", &["max@kunde.example", "m.mustermann@kunde.example"], "P-4711"));
    assert!(OwnNote::from_text("addons/Zammad-Kontakte/Max", ZAMMAD, "").is_none(), "a note of the sync is not in the own address book");
    let n = OwnNote::from_text("Adressbuch/Max", "---\nPersonalNummer: \" X-1 \"\n---\n", " PersonalNummer ").unwrap();
    assert_eq!(n.id, "x-1", "the property name and the value are compared in lower case, trimmed");
    assert_eq!(OwnNote::from_text("Adressbuch/Max", "---\npersonalnummer: 5\n---\n", "").unwrap().id, "", "no property named: no ID");
}

// spec: ZAM-065
#[test]
fn zam_065_the_result_is_written_as_own_contact_and_how_it_was_found_and_a_run_again_changes_nothing() {
    let found = linked("Adressbuch/Max Mustermann", How::Email);
    let once = apply(ZAMMAD, &found);
    assert!(once.contains("org-user-id: P-4711\nown-contact: \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\nown-contact-match: email\n---\n"), "{once}");
    assert!(once.ends_with("## My notes\nMeine Notiz.\n"), "the text stays");
    assert_eq!(apply(&once, &found), once, "the same result is the same text");
    // a better match replaces the link and says how
    let by_id = apply(&once, &linked("Adressbuch/Hans Meier", How::Id));
    assert!(by_id.contains("own-contact: \"[[Adressbuch/Hans Meier|Hans Meier]]\"\nown-contact-match: id\n") && !by_id.contains("Max Mustermann|"), "{by_id}");
    // an own note that is gone or no longer fits: the keys leave
    assert_eq!(apply(&by_id, &Found::Nothing), ZAMMAD);
    // a possible match: no link, a list of links
    let possible = apply(&once, &Found::Possible(vec!["A/Hans Meier".into(), "B/Hans Meier".into()]));
    assert!(possible.contains("own-contact-possible:\n  - \"[[A/Hans Meier|Hans Meier]]\"\n  - \"[[B/Hans Meier|Hans Meier]]\"\n") && !possible.contains("own-contact:") && !possible.contains("own-contact-match"), "{possible}");
    // ... and a clear match takes the possible ones away
    assert_eq!(apply(&possible, &found), once);
}

// spec: ZAM-065, ZAM-064
#[test]
fn zam_065_a_link_made_by_hand_or_a_rejected_match_is_never_changed_by_a_run() {
    let manual = decide(ZAMMAD, &Decision::Confirm("B/Hans Meier".into()));
    assert!(manual.contains("own-contact: \"[[B/Hans Meier|Hans Meier]]\"\nown-contact-match: manual\n"), "{manual}");
    for f in [Found::Nothing, linked("Adressbuch/Max Mustermann", How::Id), Found::Possible(vec!["A/x".into()])] {
        assert_eq!(apply(&manual, &f), manual, "{f:?}");
    }
    let none = decide(&apply(ZAMMAD, &Found::Possible(vec!["A/x".into(), "B/x".into()])), &Decision::Reject);
    assert!(none.contains("own-contact: none\n") && !none.contains("own-contact-match") && !none.contains("own-contact-possible"), "{none}");
    for f in [Found::Nothing, linked("Adressbuch/Max Mustermann", How::Name)] {
        assert_eq!(apply(&none, &f), none, "{f:?}");
    }
    // rejecting a link a run made cuts it; confirming a possible match makes it `manual`
    let cut = decide(&apply(ZAMMAD, &linked("A/x", How::Email)), &Decision::Reject);
    assert!(cut.contains("own-contact: none\n") && !cut.contains("own-contact-match"), "{cut}");
    let confirmed = decide(&apply(ZAMMAD, &Found::Possible(vec!["A/x".into(), "B/x".into()])), &Decision::Confirm("A/x".into()));
    assert!(confirmed.contains("own-contact: \"[[A/x|x]]\"\nown-contact-match: manual\n") && !confirmed.contains("possible"), "{confirmed}");
}

// spec: ZAM-065
#[test]
fn zam_065_links_are_read_back_with_and_without_a_name() {
    assert_eq!(parse_link("[[Adressbuch/Hans Meier|Hans]]"), Some(("Adressbuch/Hans Meier".into(), "Hans".into())));
    assert_eq!(parse_link(" [[Adressbuch/Hans Meier.md]] "), Some(("Adressbuch/Hans Meier".into(), "Hans Meier".into())));
    assert_eq!(parse_link("[[A/B#Heading|x]]").unwrap().0, "A/B");
    assert_eq!((parse_link("none"), parse_link("[[]]"), parse_link("[[|x]]")), (None, None, None));
    assert_eq!(link_to("Adressbuch/Hans Meier"), "[[Adressbuch/Hans Meier|Hans Meier]]");
    assert_eq!(link_to("Adressbuch/Hans|Meier"), "[[Adressbuch/Hans|Meier|Hans Meier]]", "the name of a link has none of the characters [ ] |");
}

fn disk(tag: &str) -> (test_dir::TestDir, PathBuf) {
    let dir = test_dir::TestDir::new(tag);
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join("Adressbuch/Kunden")).unwrap();
    std::fs::create_dir_all(root.join("addons/Zammad-Kontakte/2026/10")).unwrap();
    (dir, root)
}

fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut files = Vec::new();
    notes_below(dir, 0, &mut files);
    files.into_iter().map(|p| (p.clone(), std::fs::read(&p).unwrap())).collect()
}

// spec: ZAM-064, DATA-022
// the break: in `notes_below` delete the look at `is_save_leftover`
#[test]
fn zam_064_the_hidden_file_of_an_interrupted_save_is_no_second_person() {
    let (_d, root) = disk("contacts-hidden");
    let (book, hidden) = (root.join("Adressbuch"), ".shale-swap-1-1-0-0000000000000000-Hans Meier.md");
    std::fs::write(book.join("Hans Meier.md"), "# Hans Meier\n").unwrap();
    std::fs::write(book.join(hidden), "# Hans Meier\n").unwrap();
    let files: Vec<PathBuf> = snapshot(&book).into_iter().map(|(p, _)| p).collect();
    assert_eq!(files, [book.join("Hans Meier.md")]);
}

// spec: ZAM-065, ZAM-063, ZAM-067
#[test]
fn zam_065_a_run_writes_only_the_zammad_notes_follows_a_changed_own_note_and_keeps_a_decision() {
    let (_d, root) = disk("zammad-matching");
    let book = root.join("addons/Zammad-Kontakte/2026/10");
    let max = book.join("Max Mustermann.md");
    let lena = book.join("Lena Support.md");
    std::fs::write(&max, ZAMMAD).unwrap();
    std::fs::write(&lena, ZAMMAD.replace("Max Mustermann", "Lena Support").replace("max@kunde.example", "lena@example.com").replace("org-user-id: P-4711\n", "")).unwrap();
    let hans = root.join("Adressbuch/Kunden/Hans Meier.md");
    std::fs::write(&hans, "---\ntype: person\npersonalnummer: P-4711\n---\n\n# Hans Meier\n").unwrap();
    std::fs::write(root.join("Adressbuch/Lena Support.md"), "# Lena\n\nlena@example.com\n").unwrap();
    let before = snapshot(&root.join("Adressbuch"));
    let with_id = |id: &str| vec![OwnBook { folder: "Adressbuch".into(), id_property: id.into() }];
    let contacts = [lena.clone(), max.clone()];
    let read = |p: &Path| std::fs::read_to_string(p).unwrap();
    // the ID of Max fits Hans (below the book folder), the address of Lena fits her note
    assert_eq!(run(crate::git::TreeGuard::shared_test(), &root, &read_own(&root, &with_id("personalnummer")), &contacts, &Default::default()).unwrap(), 2);
    assert!(read(&max).contains("own-contact: \"[[Adressbuch/Kunden/Hans Meier|Hans Meier]]\"\nown-contact-match: id\n"), "{}", read(&max));
    assert!(read(&lena).contains("own-contact: \"[[Adressbuch/Lena Support|Lena Support]]\"\nown-contact-match: email\n"), "{}", read(&lena));
    assert_eq!(snapshot(&root.join("Adressbuch")), before, "no own note was written (ZAM-067)");
    // a run again writes nothing
    assert_eq!(run(crate::git::TreeGuard::shared_test(), &root, &read_own(&root, &with_id("personalnummer")), &contacts, &Default::default()).unwrap(), 0);
    // the setting is off: the ID is not used, the address of Max fits nobody, his name fits no note
    assert_eq!(run(crate::git::TreeGuard::shared_test(), &root, &read_own(&root, &with_id("")), &contacts, &Default::default()).unwrap(), 1);
    assert!(!read(&max).contains("own-contact"), "the link that fits no more is taken away:\n{}", read(&max));
    // the person decides about Lena: a run keeps it, although her own note is gone
    std::fs::write(&lena, decide(&read(&lena), &Decision::Reject)).unwrap();
    std::fs::remove_file(root.join("Adressbuch/Lena Support.md")).unwrap();
    std::fs::write(root.join("Adressbuch/Lena Support Neu.md"), "lena@example.com\n").unwrap();
    assert_eq!(run(crate::git::TreeGuard::shared_test(), &root, &read_own(&root, &with_id("personalnummer")), &contacts, &Default::default()).unwrap(), 1, "only Max, the link by ID, is back");
    assert!(read(&lena).contains("own-contact: none\n") && !read(&lena).contains("own-contact-match"), "{}", read(&lena));
}

// spec: ZAM-064, ZAM-065
#[test]
fn zam_064_two_zammad_contacts_with_one_name_are_possible_matches_of_the_one_own_note() {
    let (_d, root) = disk("zammad-matching-name");
    let book = root.join("addons/Zammad-Kontakte/2026/10");
    let note = |id: u64| {
        ZAMMAD.replace("zammad-user-id: 77", &format!("zammad-user-id: {id}")).replace("max@kunde.example", &format!("m{id}@x.example")).replace("m.mustermann@kunde.example", &format!("n{id}@x.example")).replace("org-user-id: P-4711\n", "")
    };
    let (a, b) = (book.join("Max Mustermann.md"), book.join("Max Mustermann 2.md"));
    std::fs::write(&a, note(1)).unwrap();
    std::fs::write(&b, note(2)).unwrap();
    std::fs::write(root.join("Adressbuch/Max Mustermann.md"), "# Max\n").unwrap();
    let own = read_own(&root, &[OwnBook { folder: "Adressbuch".into(), id_property: String::new() }]);
    assert_eq!(run(crate::git::TreeGuard::shared_test(), &root, &own, &[a.clone(), b.clone()], &Default::default()).unwrap(), 2);
    for p in [&a, &b] {
        let t = std::fs::read_to_string(p).unwrap();
        assert!(t.contains("own-contact-possible:\n  - \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\n") && !t.contains("own-contact:"), "{t}");
    }
}

// spec: ZAM-063, ZAM-065, OWN-017
#[test]
fn zam_063_a_copy_beside_a_contact_note_is_no_contact_so_the_name_still_matches_and_the_copy_stays_as_it_was() {
    let (_d, root) = disk("zammad-matching-copy");
    let book = root.join("addons/Zammad-Kontakte/2026/10");
    let (note, copy, my_edit) = (book.join("Max Mustermann.md"), book.join("Max Mustermann (conflict 2026-12-15 1000).md"), book.join("Max Mustermann (my edit 2026-12-15).md"));
    for p in [&note, &copy, &my_edit] {
        std::fs::write(p, ZAMMAD).unwrap();
    }
    std::fs::write(root.join("Adressbuch/Max Mustermann.md"), "# Max\n").unwrap();
    let found = family_notes(&root, Path::new("addons"), &["zammad-user-id".to_string()]);
    assert_eq!(found, vec![note.clone()], "only the note is a contact of the family");
    let own = read_own(&root, &[OwnBook { folder: "Adressbuch".into(), id_property: String::new() }]);
    assert_eq!(run(crate::git::TreeGuard::shared_test(), &root, &own, &found, &Default::default()).unwrap(), 1);
    let read = |p: &Path| std::fs::read_to_string(p).unwrap();
    assert!(read(&note).contains("own-contact: \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\nown-contact-match: name\n"), "matched by name, not unclear: {}", read(&note));
    assert_eq!((read(&copy), read(&my_edit)), (ZAMMAD.to_string(), ZAMMAD.to_string()), "the copies are byte for byte what they were");
}

// spec: ZAM-063
#[test]
fn zam_063_only_folders_inside_the_vault_are_read_and_the_own_books_are_the_folders_of_kind_own() {
    let (_d, root) = disk("zammad-matching-folders");
    std::fs::write(root.join("Adressbuch/Hans.md"), "# Hans\n").unwrap();
    std::fs::write(root.join("Adressbuch/Kunden/Eva.md"), "# Eva\n").unwrap();
    std::fs::write(root.join("Adressbuch/readme.txt"), "x").unwrap();
    std::fs::write(root.join("Outside.md"), "# Outside\n").unwrap();
    let all = |folders: &[&str]| {
        let own = read_own(&root, &folders.iter().map(|f| OwnBook { folder: f.to_string(), id_property: String::new() }).collect::<Vec<_>>());
        own.notes.iter().map(|n| n.path.clone()).collect::<Vec<_>>()
    };
    assert_eq!(all(&["Adressbuch"]), ["Adressbuch/Hans", "Adressbuch/Kunden/Eva"], "the folder and below it, notes only");
    assert_eq!(all(&["/Adressbuch/", "Adressbuch"]), ["Adressbuch/Hans", "Adressbuch/Kunden/Eva"], "a folder twice is read once");
    assert!(all(&["..", "../x", "", "/"]).is_empty(), "a folder that leaves the vault, or is none, is not read");
    let settings = crate::vault_state::VaultSettings {
        address_books: vec![
            crate::vault_state::AddressBook { name: "Mine".into(), folder: "Adressbuch/".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() },
            crate::vault_state::AddressBook { name: "Zammad".into(), folder: "Zammad-Kontakte".into(), kind: crate::vault_state::BookKind::Zammad, ..Default::default() },
            crate::vault_state::AddressBook { name: "Other".into(), folder: "Kontakte".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() },
        ],
        ..Default::default()
    };
    assert_eq!(own_books(&settings).iter().map(|b| b.folder.as_str()).collect::<Vec<_>>(), ["Adressbuch", "Kontakte"]);
}

// spec: ZAM-065, DATA-026
#[test]
fn data_026_a_contact_note_with_a_byte_order_mark_is_found_matched_and_written_with_its_mark_and_one_block() {
    let (_d, root) = disk("zammad-matching-mark");
    let book = root.join("addons/Zammad-Kontakte/2026/10");
    let note = book.join("Max Mustermann.md");
    std::fs::write(&note, format!("\u{feff}{ZAMMAD}")).unwrap();
    std::fs::write(root.join("Adressbuch/Max Mustermann.md"), format!("\u{feff}{}", "---\ntype: person\nemail: max@kunde.example\n---\n\n# Max\n")).unwrap();
    // the break: in `family_notes` and `run` read the text lossily or with `fsutil::read_to_string` without taking the mark off: the front matter is not seen, the note is no contact
    let found = family_notes(&root, Path::new("addons"), &["zammad-user-id".to_string()]);
    assert_eq!(found, vec![note.clone()], "the note is a contact of the family");
    let own = read_own(&root, &[OwnBook { folder: "Adressbuch".into(), id_property: String::new() }]);
    assert_eq!(run(crate::git::TreeGuard::shared_test(), &root, &own, &found, &Default::default()).unwrap(), 1);
    let bytes = std::fs::read(&note).unwrap();
    assert!(bytes.starts_with("\u{feff}".as_bytes()) && !bytes[3..].starts_with("\u{feff}".as_bytes()), "one mark");
    let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
    assert!(text.starts_with("---\ntype: person\n") && text.matches("\n---\n").count() == 1, "one block: {text}");
    assert!(text.contains("own-contact: \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\nown-contact-match: email\n"), "matched by the address of the own note, which has a mark too: {text}");
    assert_eq!(run(crate::git::TreeGuard::shared_test(), &root, &own, &found, &Default::default()).unwrap(), 0, "a run again writes nothing");
}

// spec: SYNC-133
#[test]
fn sync_133_a_conflict_copy_of_an_own_note_is_no_second_person_for_the_matching() {
    let (_d, root) = disk("matching-conflict-copy");
    let contact = root.join("addons/Zammad-Kontakte/2026/10/Max Mustermann.md");
    std::fs::write(&contact, ZAMMAD).unwrap();
    for name in ["Max Mustermann.md", "Max Mustermann (conflict 2026-11-14 1200).md"] {
        std::fs::write(root.join("Adressbuch").join(name), "max@kunde.example\n").unwrap();
    }
    let own = read_own(&root, &[OwnBook { folder: "Adressbuch".into(), id_property: String::new() }]);
    run(crate::git::TreeGuard::shared_test(), &root, &own, std::slice::from_ref(&contact), &Default::default()).unwrap();
    let text = std::fs::read_to_string(&contact).unwrap();
    assert!(text.contains("own-contact: \"[[Adressbuch/Max Mustermann|Max Mustermann]]\"\n"), "{text}");
}

// spec: DATA-034, ZAM-065
#[test]
fn data_034_a_contact_note_whose_reading_failed_keeps_its_bytes_and_the_other_note_is_still_matched() {
    let (_d, root) = disk("matching-read-failed");
    let book = root.join("addons/Zammad-Kontakte/2026/10");
    let (anna, ben) = (book.join("Anna.md"), book.join("Ben.md"));
    let contact = |name: &str, more: &str| format!("---\ntype: person\nname: {name}\n---\n\n# {name}\n{more}");
    // (a byte order mark: the stamp is of the text without it)
    let bad = format!("\u{feff}{}", contact("Anna", &format!("{}\n", crate::vault::PANIC_MARKER)));
    std::fs::write(&anna, &bad).unwrap();
    std::fs::write(&ben, contact("Ben", "")).unwrap();
    std::fs::write(root.join("Adressbuch/Anna.md"), "# Anna\n").unwrap();
    std::fs::write(root.join("Adressbuch/Ben.md"), "# Ben\n").unwrap();
    let vault = crate::vault::Vault::open(&root).unwrap();
    let own = read_own(&root, &[OwnBook { folder: "Adressbuch".into(), id_property: String::new() }]);
    // the break: in `settle_note` leave out the `failed.refuse` check: Anna's note is written and the run is `Ok(2)`; or return its error with `?` in `run`'s place of `Settled::Refused`: Ben's note is not written
    let (changed, why) = run(crate::git::TreeGuard::shared_test(), &root, &own, &[anna.clone(), ben.clone()], &vault.failed_texts()).unwrap_err();
    assert_eq!(changed, 1);
    assert!(why.contains("addons/Zammad-Kontakte/2026/10/Anna.md") && why.contains("error in Shale"), "{why}");
    assert_eq!(std::fs::read(&anna).unwrap(), bad.as_bytes(), "byte for byte");
    assert!(std::fs::read_to_string(&ben).unwrap().contains("own-contact: \"[[Adressbuch/Ben|Ben]]\""));
}
