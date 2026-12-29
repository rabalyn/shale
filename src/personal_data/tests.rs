//! The scan and the memory of the personal-data check (SITE-090, SITE-093), with invented data.

#![cfg(test)]

use super::{file_text, list_findings, month_folder_root, scan_files, scan_files_with, scan_vault, Finding, Kind, Known, KnownSource, Memory, ScanFile};
use std::path::Path;

fn kinds(findings: &[Finding]) -> Vec<(&str, Kind)> {
    findings.iter().map(|f| (f.path.as_str(), f.kind)).collect()
}

// spec: SITE-090
#[test]
fn site_090_planted_personal_data_is_found_with_its_line_and_a_preview() {
    let note = "Meeting notes\nWrite to ada.lovelace@example.org about it.\nPhone +49 30 1234567.\nBank DE89 3704 0044 0532 0130 00\nBeispielstraße 12, 12345 Musterstadt\nNothing here.\n";
    let found = scan_files(&[ScanFile::text("Notes/Meeting.md", note.into())], &[]);
    let got: Vec<(Kind, usize)> = found.iter().map(|f| (f.kind, f.line)).collect();
    assert_eq!(got, [(Kind::Email, 2), (Kind::Phone, 3), (Kind::Iban, 4), (Kind::Address, 5)]);
    assert!(found[0].preview.contains("ada.lovelace@example.org") && found[0].path == "Notes/Meeting.md");
    assert!(found[0].words().starts_with("Notes/Meeting.md: e-mail address, line 2: "), "{}", found[0].words());
    // a note without personal data has no finding
    assert!(scan_files(&[ScanFile::text("A.md", "Just a recipe with 200 g of flour on 2026-11-28.\n".into())], &[]).is_empty());
}

// spec: SITE-090, ZAM-083
#[test]
fn site_090_a_contact_note_an_imported_note_and_the_attachments_next_to_it_are_findings() {
    let files = [
        ScanFile::text("People/Ada.md", "---\ntype: person\nname: Ada Example\n---\nNo more here.\n".into()),
        ScanFile::text("Notes/Card.md", "---\nemail: a@example.org\nphone: 123\n---\n".into()),
        ScanFile::text("Mail/2026/Hello.md", "---\ntype: email\n---\nhi\n".into()),
        ScanFile::other("Mail/2026/Hello files/scan.pdf", 1200),
        ScanFile::other("Other/picture.png", 900),
        ScanFile::other("People/photo.jpg", 400),
    ];
    let found = scan_files(&files, &["People".to_string()]);
    assert_eq!(
        kinds(&found),
        [
            ("People/Ada.md", Kind::ImportedNote),
            ("People/Ada.md", Kind::Contact),
            ("Notes/Card.md", Kind::Contact),
            ("Notes/Card.md", Kind::Email),
            ("Mail/2026/Hello.md", Kind::ImportedNote),
            ("Mail/2026/Hello files/scan.pdf", Kind::Attachment),
            ("People/photo.jpg", Kind::Attachment),
        ]
    );
    assert!(found.iter().all(|f| f.kind != Kind::Attachment || f.line == 0));
}

// spec: ZAM-083
#[test]
fn zam_083_the_files_of_a_zammad_folder_are_attachments_of_personal_data_whatever_month_they_are_in() {
    let files = [
        ScanFile::text("Tickets/Work/2026/11/10001 A.md", "---\ntype: zammad-ticket\n---\nhi\n".into()),
        ScanFile::other("Tickets/Work/data/2026/11/10001 files/1-2-shot.png", 900),
        ScanFile::other("Tickets/Work/data/2025/03/10002 files/1-2-scan.pdf", 900),
        ScanFile::other("Tickets/Other/data/2026/11/10003 files/x.png", 900),
        ScanFile::other("Plain/2026/11/pic.png", 900),
    ];
    let scanned = scan_files(&files, &[]);
    assert_eq!(kinds(&scanned), [("Tickets/Work/2026/11/10001 A.md", Kind::ImportedNote), ("Tickets/Work/data/2026/11/10001 files/1-2-shot.png", Kind::Attachment), ("Tickets/Work/data/2025/03/10002 files/1-2-scan.pdf", Kind::Attachment)]);
    assert_eq!(month_folder_root("Tickets/Work/2026/11"), Some("Tickets/Work"));
    assert_eq!((month_folder_root("2026/11"), month_folder_root("Tickets/x/11"), month_folder_root("Tickets/20a6/11")), (None, None, None));
}

// spec: SITE-090
#[test]
fn site_090_scan_vault_reads_text_files_from_disk_and_looks_at_the_others_by_their_place() {
    let dir = test_dir::TestDir::new("personal-scan");
    std::fs::create_dir_all(dir.join("Mail")).unwrap();
    crate::fsutil::write_atomic(&dir.join("Plan.md"), "call 0170/1234567\n".as_bytes()).unwrap();
    crate::fsutil::write_atomic(&dir.join("list.csv"), "name,mail\nAda,ada@example.org\n".as_bytes()).unwrap();
    crate::fsutil::write_atomic(&dir.join("Mail/Hi.md"), "---\ntype: email\n---\n".as_bytes()).unwrap();
    crate::fsutil::write_atomic(&dir.join("Mail/scan.pdf"), b"%PDF").unwrap();
    let rels = ["Plan.md", "list.csv", "Mail/Hi.md", "Mail/scan.pdf", "Missing.md"];
    let found = scan_vault(&dir, &rels.map(Path::new), &[], &Known::default(), true, &mut |_, _| true).unwrap();
    assert_eq!(kinds(&found), [("Plan.md", Kind::Phone), ("list.csv", Kind::Email), ("Mail/Hi.md", Kind::ImportedNote), ("Mail/scan.pdf", Kind::Attachment)]);
}

// spec: SITE-093
#[test]
fn site_093_a_decision_is_remembered_per_file_and_finding_until_the_file_changes() {
    let dir = test_dir::TestDir::new("personal-memory");
    let note = |text: &str| scan_files(&[ScanFile::text("A.md", text.into())], &[]);
    let first = note("mail ada@example.org\n");
    assert_eq!(first.len(), 1);
    let mut memory = Memory::load(&dir);
    assert_eq!(memory.open("publish", first.clone()), first, "nothing was decided yet");
    memory.allow("publish", &first);
    memory.save(crate::git::TreeGuard::shared_test(), &dir).unwrap();
    // read back from the disk
    let memory = Memory::load(&dir);
    assert!(memory.open("publish", first.clone()).is_empty(), "the same file, the same finding: allowed");
    assert_eq!(memory.open("push", first.clone()), first, "a decision is for one purpose");
    // the same finding in a file that changed is asked again
    let changed = note("mail ada@example.org\nand one more line\n");
    assert_eq!(memory.open("publish", changed.clone()), changed);
    // another finding in the same file is asked about, and an old decision about a changed file is dropped
    let mut memory = memory;
    memory.allow("publish", &changed);
    assert!(!memory.allowed("publish", &first[0]), "the old file is gone");
    assert!(memory.allowed("publish", &changed[0]));
    // a damaged file is no decision
    crate::fsutil::write_atomic(&dir.join(".shale/personal-data.json"), "{ not json".as_bytes()).unwrap();
    assert_eq!(Memory::load(&dir), Memory::default());
}

// spec: SITE-090, ZAM-083, ADDON-019, ADDON-025
#[test]
fn addon_019_a_file_below_the_addons_folder_is_personal_and_a_note_taken_out_stays_one_by_its_type() {
    let settings = crate::vault_state::VaultSettings::default();
    let folders: Vec<String> = crate::publish_rules::rules::private_folders(&settings).into_iter().map(|(d, _)| d).collect();
    let files = [
        ScanFile::text("addons/Clips/2026/12/Clip.md", "A clip.\n".into()),
        ScanFile::other("addons/Zammad-Tickets/data/2026/12/7 files/scan.pdf", 10),
        ScanFile::text("Dragged out.md", "---\ntype: email\n---\nhi\n".into()),
        ScanFile::text("Own.md", "mine\n".into()),
    ];
    assert_eq!(kinds(&scan_files(&files, &folders)), [("addons/Clips/2026/12/Clip.md", Kind::ImportedNote), ("addons/Zammad-Tickets/data/2026/12/7 files/scan.pdf", Kind::Attachment), ("Dragged out.md", Kind::ImportedNote)]);
}

fn known() -> Known {
    let ada = "---\nname: Ada Lovelace\naddress: Beispielstraße 12, 12345 Musterstadt\n---\nFriend.\n";
    let hans = "---\ntype: contact\nname: \"Müller, Hans\"\n---\n";
    let notes = [("People/Ada Lovelace.md".to_string(), ada), ("Other/Hans.md".to_string(), hans), ("Notes/Plain.md".to_string(), "Grace Hopper wrote a compiler.\n")];
    Known::from_notes(notes, &["People".to_string()])
}

// spec: SITE-100
#[test]
fn site_100_the_names_and_addresses_of_known_contacts_are_found_and_near_misses_are_not() {
    let text = "Met Ada Lovelace yesterday.\nHans Müller called.\nLovelace, Ada wrote again.\nOnly Ada here, and Adam Lovelace too.\nShe lives in beispielstraße 12.\nGrace Hopper is no contact.\n";
    let found = scan_files_with(&[ScanFile::text("Notes/Meeting.md", text.into())], &[], &known(), &mut |_| true).unwrap();
    let lines: Vec<usize> = found.iter().filter(|f| f.kind == Kind::KnownContact).map(|f| f.line).collect();
    assert_eq!(lines, [1, 2, 3, 5], "{found:?}");
    // a finding names no one: the id is a hash
    assert!(found.iter().all(|f| !f.id.to_lowercase().contains("lovelace") && !f.id.to_lowercase().contains("müller")), "{found:?}");
    // the file name counts too, also of a file that is not text
    let named = scan_files_with(&[ScanFile::other("Docs/Ada Lovelace contract.pdf", 10), ScanFile::other("Docs/contract.pdf", 10)], &[], &known(), &mut |_| true).unwrap();
    assert_eq!(named.iter().map(|f| (f.path.as_str(), f.kind, f.line)).collect::<Vec<_>>(), [("Docs/Ada Lovelace contract.pdf", Kind::KnownContact, 0)]);
    // no known contacts, no such findings
    assert!(scan_files(&[ScanFile::text("Notes/Meeting.md", text.into())], &[]).iter().all(|f| f.kind != Kind::KnownContact));
    assert!(Known::default().is_empty() && !known().is_empty());
}

// spec: SITE-100
#[test]
fn site_100_contacts_come_from_the_address_books_and_notes_of_the_type_person_or_contact_only() {
    let k = Known::from_notes([("Notes/Plain.md".to_string(), "---\nname: Grace Hopper\n---\n")], &["People".to_string()]);
    assert!(k.is_empty(), "a note of no address book and no contact type holds no contact");
    let k = Known::from_notes([("People/Linus Torvalds.md".to_string(), "no front matter\n"), ("People/Single.md".to_string(), "x\n")], &["People".to_string()]);
    assert_eq!(k.find("mail from Linus Torvalds today").len(), 1, "the file name is the name when there is no name property");
    assert!(k.find("Single").is_empty(), "a name of one word is not looked for");
    assert_ne!(k.print(), known().print());
}

// spec: SITE-099
#[test]
fn site_099_a_hostile_text_is_cut_into_pieces_and_a_file_full_of_findings_is_listed_only_so_far() {
    let long = "a".repeat(400_000);
    assert!(scan_files(&[ScanFile::text("Long.md", format!("{long} ada@example.org {long}\n"))], &[]).iter().any(|f| f.kind == Kind::Email));
    let many = "ada@example.org\n".repeat(5_000);
    let found = scan_files(&[ScanFile::text("Many.md", many)], &[]);
    // the same finding on every line: at most the limit, and a last one that says the rest was not listed
    assert!(found.len() <= crate::limits::MAX_PERSONAL_FINDINGS_PER_FILE + 1, "{}", found.len());
    assert_eq!(found.last().map(|f| f.kind), Some(Kind::Unread));
}

// spec: SITE-099
#[test]
fn site_099_attachments_are_read_when_they_are_text_and_looked_at_by_name_when_they_are_not() {
    let files = [ScanFile::text("Files/list.csv", "name,mail\nAda,ada@example.org\n".into()), ScanFile::other("Files/ada@example.org scan.pdf", 10), ScanFile::other("Files/picture.png", 10)];
    let found = scan_files(&files, &[]);
    assert_eq!(found.iter().map(|f| (f.path.as_str(), f.kind, f.line)).collect::<Vec<_>>(), [("Files/list.csv", Kind::Email, 2), ("Files/ada@example.org scan.pdf", Kind::Email, 0)]);
}

// spec: SITE-099
#[test]
fn site_099_a_clean_note_is_skipped_until_it_changes_and_a_big_or_stopped_check_is_said() {
    let dir = test_dir::TestDir::new("personal-clean");
    crate::fsutil::write_atomic(&dir.join("Clean.md"), b"nothing here\n").unwrap();
    crate::fsutil::write_atomic(&dir.join("Dirty.md"), b"ada@example.org\n").unwrap();
    let rels = [Path::new("Clean.md"), Path::new("Dirty.md")];
    let found = scan_vault(&dir, &rels, &[], &Known::default(), true, &mut |_, _| true).unwrap();
    assert_eq!(kinds(&found), [("Dirty.md", Kind::Email)]);
    // what is kept is a path and a hash, no text
    let stored = crate::fsutil::read_to_string(dir.join(".shale/personal-scan.json")).unwrap();
    assert!(stored.contains("Clean.md") && !stored.contains("nothing here") && !stored.contains("ada@example.org") && !stored.contains("Dirty.md"), "{stored}");
    let rules = super::clean::rules_key(Known::default().print(), &[]);
    let hash = |t: &str| crate::digest::sha256_hex(t.as_bytes());
    assert!(super::clean::Clean::load(&dir, &rules).is_clean("Clean.md", &hash("nothing here\n")));
    assert!(!super::clean::Clean::load(&dir, &rules).is_clean("Clean.md", &hash("changed\n")));
    assert!(!super::clean::Clean::load(&dir, "other rules").is_clean("Clean.md", &hash("nothing here\n")), "a result of other rules is not used");
    // a note that is marked clean by its hash is not read again ...
    let mut clean = super::clean::Clean::load(&dir, &rules);
    clean.set("Dirty.md", &hash("ada@example.org\n"));
    clean.save(&dir);
    assert!(scan_vault(&dir, &rels, &[], &Known::default(), true, &mut |_, _| true).unwrap().is_empty());
    // ... until it changes
    crate::fsutil::write_atomic(&dir.join("Dirty.md"), b"ada@example.org\nand more\n").unwrap();
    assert_eq!(kinds(&scan_vault(&dir, &rels, &[], &Known::default(), true, &mut |_, _| true).unwrap()), [("Dirty.md", Kind::Email)]);
    // the person can stop it
    assert!(scan_vault(&dir, &rels, &[], &Known::default(), true, &mut |_, _| false).is_none());
    let mut calls = Vec::new();
    scan_vault(&dir, &rels, &[], &Known::default(), true, &mut |done, total| {
        calls.push((done, total));
        true
    });
    assert!(calls.first() == Some(&(0, 4)) && calls.windows(2).all(|w| w[0].0 <= w[1].0), "{calls:?}");
    // a text file that is too big was not looked into, and the check says so
    let big = vec![b'a'; crate::limits::MAX_PERSONAL_FILE_BYTES as usize + 1];
    crate::fsutil::write_atomic(&dir.join("Big.csv"), &big).unwrap();
    let found = scan_vault(&dir, &[Path::new("Big.csv")], &[], &Known::default(), true, &mut |_, _| true).unwrap();
    assert_eq!(kinds(&found), [("Big.csv", Kind::Unread)]);
}

// spec: SITE-099
#[test]
fn site_099_a_finding_across_the_cut_of_a_long_line_is_found_and_listed_once() {
    let max = crate::limits::MAX_PERSONAL_LINE_BYTES;
    let id = format!("email:{}", super::digest("ada@example.org"));
    // the address starts a few bytes before the cut, so the cut is inside it; and one lies wholly in the overlap of two pieces
    for before_the_cut in [1usize, 5, 10, 14, 1500] {
        let line = format!("{} ada@example.org {}", "a".repeat(max - before_the_cut - 1), "b".repeat(300));
        let found = scan_files(&[ScanFile::text("Long.json", line)], &[]);
        assert_eq!(found.iter().filter(|f| f.kind == Kind::Email && f.id == id).count(), 1, "{before_the_cut}: {found:?}");
    }
    // a street on a cut line with its city on the next line
    let line = format!("{} Beispielstraße 12\n12345 Musterstadt\n", "a".repeat(max));
    let found = scan_files(&[ScanFile::text("Long.md", line)], &[]);
    assert!(found.iter().any(|f| f.kind == Kind::Address && f.line == 1), "{found:?}");
    // a name across the cut
    let long_known = Known::from_notes([("People/Ada Lovelace.md".to_string(), "x\n")], &["People".to_string()]);
    let line = format!("{} Ada Lovelace {}", "a".repeat(max - 6), "b".repeat(300));
    let found = scan_files_with(&[ScanFile::text("Long.txt", line)], &[], &long_known, &mut |_| true).unwrap();
    assert_eq!(found.iter().filter(|f| f.kind == Kind::KnownContact).count(), 1, "{found:?}");
}

// spec: SITE-100
#[test]
fn site_100_names_match_whether_they_are_written_with_composed_or_decomposed_letters() {
    let composed = "Müller";
    let decomposed = "Mu\u{308}ller";
    let note = |name: &str| format!("---\nname: Hans {name}\n---\n");
    let from = |name: &str| Known::from_notes([("People/x.md".to_string(), note(name).as_str())], &["People".to_string()]);
    assert_eq!(from(composed).find(&format!("call Hans {decomposed} today")).len(), 1);
    assert_eq!(from(decomposed).find(&format!("call Hans {composed} today")).len(), 1);
    // also in a file name, and a street
    let named = scan_files_with(&[ScanFile::other(&format!("Docs/Hans {decomposed}.pdf"), 5)], &[], &from(composed), &mut |_| true).unwrap();
    assert_eq!(named.iter().map(|f| (f.kind, f.line)).collect::<Vec<_>>(), [(Kind::KnownContact, 0)]);
    let street = scan_files(&[ScanFile::text("A.md", "Mu\u{308}llerstraße 12, 12345 Musterstadt\n".to_string())], &[]);
    assert!(street.iter().any(|f| f.kind == Kind::Address), "{street:?}");
}

// spec: SITE-100, SITE-099
#[test]
fn site_100_a_contact_list_that_was_cut_at_its_limit_is_a_finding_and_a_scan_that_does_not_save_writes_nothing() {
    // the limit is a parameter: a few notes are enough to reach it (every note has three phrases)
    let notes: Vec<(String, String)> = (0..12).map(|i| (format!("People/c{i}.md"), format!("---\nname: Anna{i} Maria Bertha{i}\n---\n"))).collect();
    let big = Known::from_notes_limited(notes.iter().map(|(p, t)| (p.clone(), t.as_str())), &["People".to_string()], 10);
    assert_eq!(big.len(), 10, "the cut happens at the limit");
    let all = Known::from_notes_limited(notes.iter().map(|(p, t)| (p.clone(), t.as_str())), &["People".to_string()], 1000);
    assert!(!all.truncated && all.len() == 36, "under the limit nothing is cut");
    assert!(big.truncated);
    let dir = test_dir::TestDir::new("personal-truncated");
    crate::fsutil::write_atomic(&dir.join("Clean.md"), b"nothing\n").unwrap();
    let found = scan_vault(&dir, &[Path::new("Clean.md")], &[], &big, true, &mut |_, _| true).unwrap();
    assert_eq!(found.iter().map(|f| (f.path.as_str(), f.kind)).collect::<Vec<_>>(), [(super::VAULT_WIDE, Kind::Unread)]);
    // a scan that is told not to save (a dry run) leaves the vault as it was
    let other = test_dir::TestDir::new("personal-nosave");
    crate::fsutil::write_atomic(&other.join("Clean.md"), b"nothing\n").unwrap();
    super::scan_vault(&other, &[Path::new("Clean.md")], &[], &Known::default(), false, &mut |_, _| true).unwrap();
    assert!(!other.join(".shale").exists());
}

/// A contact note that the vault cannot read: damaged UTF-8 (DATA-034).
const DAMAGED_CONTACT: &[u8] = b"---\nname: Anna Schmidt\n---\nGr\xc3\xbc\xc3\x9fe \xff Byte\n";

/// A vault on disk with these files, and the list of its contacts: the folder `People` is an address book.
fn contacts_source(tag: &str, files: &[(&str, &[u8])]) -> (test_dir::TestDir, KnownSource) {
    let dir = test_dir::TestDir::new(tag);
    for (rel, bytes) in files {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    let source = source_of(dir.path());
    (dir, source)
}

/// The list of contacts of the vault at `root`, as it is now (the vault is opened again).
fn source_of(root: &Path) -> KnownSource {
    let vault = crate::vault::Vault::open(root).unwrap();
    let book = crate::vault_state::AddressBook { name: "Book".into(), folder: "People".into(), kind: crate::vault_state::BookKind::Own, ..Default::default() };
    KnownSource::of_vault(&vault, &crate::vault_state::VaultSettings { address_books: vec![book], ..Default::default() })
}

fn list_ids(known: &Known) -> Vec<String> {
    list_findings(known).into_iter().map(|f| f.id).collect()
}

// spec: SITE-100
#[test]
fn site_100_a_contact_note_that_cannot_be_read_is_a_finding_and_its_file_name_is_still_looked_for() {
    let panic = format!("{}\n", crate::vault::PANIC_MARKER);
    let (_dir, source) =
        contacts_source("personal-unread", &[("People/Anna Schmidt.md", DAMAGED_CONTACT), ("People/Bernd Vogel.md", panic.as_bytes()), ("People/Carla Weiss.md", b"---\nname: Carla Weiss\n---\n"), ("Clean.md", b"nothing\n")]);
    let known = source.read();
    // the break: in `KnownSource::read` leave `unread` empty: no finding for a note that cannot be read (damaged text and a failed reading both)
    assert_eq!(known.unread, ["People/Anna Schmidt.md", "People/Bernd Vogel.md"]);
    let found = list_findings(&known);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!((found[0].path.as_str(), found[0].kind, found[0].id.as_str()) == (super::VAULT_WIDE, Kind::Unread, "unread-contacts"), "{found:?}");
    assert!(found[0].preview.starts_with("2 contact notes cannot be read (People/Anna Schmidt.md, People/Bernd Vogel.md): their names and addresses were not looked for"), "{}", found[0].preview);
    // the file name of such a note still gives its name, and a readable note its own
    let text = "lunch with Anna Schmidt and Bernd Vogel and Carla Weiss\n";
    let hits = scan_files_with(&[ScanFile::text("Notes/Plan.md", text.into())], &[], &known, &mut |_| true).unwrap();
    assert_eq!(hits.iter().filter(|f| f.kind == Kind::KnownContact).count(), 3, "{hits:?}");
    // a list of more than three notes names three and counts the rest
    let many: Vec<String> = (1..=5).map(|i| format!("People/N{i}.md")).collect();
    let words = super::unread_contacts_words(&many);
    assert_eq!(words, "5 contact notes cannot be read (People/N1.md, People/N2.md, People/N3.md and 2 more): their names and addresses were not looked for");
}

// spec: SITE-100
#[test]
fn site_100_a_note_that_cannot_be_read_outside_the_address_books_is_no_contact_and_a_readable_book_has_no_finding() {
    let (_dir, source) = contacts_source("personal-unread-outside", &[("Other/Damaged.md", DAMAGED_CONTACT), ("People/Anna Schmidt.md", b"---\nname: Anna Schmidt\n---\n")]);
    let known = source.read();
    // the break: take out the test of the book folders in `KnownSource::read`: every unreadable note counts, and its type is not known
    assert!(known.unread.is_empty() && list_findings(&known).is_empty(), "{:?}", known.unread);
    // a list that is cut and has unread contacts gives both findings, the cut one first
    let (_dir, source) = contacts_source("personal-unread-cut", &[("People/Anna Schmidt.md", DAMAGED_CONTACT), ("People/Bernd Vogel.md", b"---\nname: Bernd Vogel\n---\n")]);
    let both = source.with_limit(1).read();
    assert_eq!(list_ids(&both), ["unread", "unread-contacts"]);
}

// spec: SITE-100, SITE-093
#[test]
fn site_100_the_decision_about_unread_contacts_holds_until_a_file_or_the_set_changes() {
    let (dir, source) = contacts_source("personal-unread-memory", &[("People/Anna Schmidt.md", DAMAGED_CONTACT), ("Clean.md", b"nothing\n")]);
    let known = source.read();
    // the scan of the publish carries the finding
    let found = scan_vault(dir.path(), &[Path::new("Clean.md")], &[], &known, false, &mut |_, _| true).unwrap();
    assert_eq!(found.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(), ["unread-contacts"], "{found:?}");
    let mut memory = Memory::load(dir.path());
    assert_eq!(memory.open("publish", found.clone()), found);
    memory.allow("publish", &found);
    memory.save(crate::git::TreeGuard::shared_test(), dir.path()).unwrap();
    // nothing changed: not asked again, also when the vault is read again
    let memory = Memory::load(dir.path());
    let again = list_findings(&source_of(dir.path()).read());
    assert!(memory.open("publish", again).is_empty());
    // the break: let the stamp of `unread-contacts` be a constant: a changed note is not asked about again
    std::fs::write(dir.path().join("People/Anna Schmidt.md"), [DAMAGED_CONTACT, b"and \xff more\n"].concat()).unwrap();
    let changed = list_findings(&source_of(dir.path()).read());
    assert_eq!(memory.open("publish", changed.clone()), changed, "the file changed, and is still damaged");
    // the cut finding has a decision of its own: allowing one does not take the other
    let mut memory = memory;
    memory.allow("publish", &changed);
    let (_other, cut_source) = contacts_source("personal-unread-two", &[("People/Anna Schmidt.md", DAMAGED_CONTACT), ("People/Bernd Vogel.md", b"---\nname: Bernd Vogel\n---\n")]);
    let both = list_findings(&cut_source.with_limit(1).read());
    assert_eq!(both.len(), 2);
    memory.allow("publish", &both[..1]);
    memory.allow("publish", &both[1..]);
    assert!(memory.allowed("publish", &both[0]) && memory.allowed("publish", &both[1]), "a decision about the second does not drop the first: {both:?}");
}

// spec: SITE-090, DATA-026
#[test]
fn data_026_a_note_with_a_byte_order_mark_is_found_as_a_contact_and_an_imported_note_and_its_stamp_is_of_the_text_without_it() {
    let (plain, marked) = ("---\ntype: person\nname: Ada Example\n---\nNo more here.\n", "\u{feff}---\ntype: person\nname: Ada Example\n---\nNo more here.\n");
    // the break: in `ScanFile::text` take out `strip_mark`: `contact` reads the front matter of that text itself, so the `Contact` finding and the stamp check fail (`ImportedNote` alone would survive, `type_value` strips the mark too)
    let found = scan_files(&[ScanFile::text("People/Ada.md", marked.into())], &["People".to_string()]);
    assert_eq!(kinds(&found), [("People/Ada.md", Kind::ImportedNote), ("People/Ada.md", Kind::Contact)]);
    assert_eq!(ScanFile::text("A.md", marked.into()).stamp, ScanFile::text("A.md", plain.into()).stamp, "one text, one stamp");
    let dir = test_dir::TestDir::new("personal-mark");
    std::fs::create_dir_all(dir.join("Notes")).unwrap();
    std::fs::write(dir.join("Notes/Ada.md"), marked).unwrap();
    let found = scan_vault(&dir, &[Path::new("Notes/Ada.md")], &[], &Known::default(), false, &mut |_, _| true).unwrap();
    assert!(found.iter().any(|f| f.kind == Kind::Contact), "{found:?}");
}

fn utf16(text: &str, le: bool, bom: bool) -> Vec<u8> {
    crate::encoding::Charset::encode_utf16(text, le, bom)
}

fn scan_one(dir: &Path, rels: &[&str], known: &Known) -> Vec<Finding> {
    let rels: Vec<&Path> = rels.iter().map(Path::new).collect();
    scan_vault(dir, &rels, &[], known, true, &mut |_, _| true).unwrap()
}

// spec: SITE-099, SITE-100, SITE-105, #1487
#[test]
fn site_105_names_and_text_in_windows_1252_and_utf16_files_are_found_as_the_vault_reads_them() {
    let dir = test_dir::TestDir::new("personal-1252");
    std::fs::create_dir_all(dir.join("Notes")).unwrap();
    // "Hans Müller" with the single byte 0xFC of Windows-1252
    crate::fsutil::write_atomic(&dir.join("Notes/Brief.md"), b"Hans M\xfcller rief an.\n").unwrap();
    crate::fsutil::write_atomic(&dir.join("list.csv"), b"name\nHans M\xfcller\n").unwrap();
    crate::fsutil::write_atomic(&dir.join("wide.csv"), &utf16("mail,ada@example.org\n", true, true)).unwrap();
    // the break: in `scan_vault` read the text with `String::from_utf8_lossy` again: the umlaut is U+FFFD and no name is found, and the UTF-16 file is garbage
    let found = scan_one(&dir, &["Notes/Brief.md", "list.csv", "wide.csv"], &known());
    assert_eq!(kinds(&found), [("Notes/Brief.md", Kind::KnownContact), ("list.csv", Kind::KnownContact), ("wide.csv", Kind::Email)], "{found:?}");
    // what was read and had findings is not clean; a note with nothing in it is remembered as clean
    crate::fsutil::write_atomic(&dir.join("Plain.md"), b"Gr\xfc\xdfe aus K\xf6ln\n").unwrap();
    assert!(scan_one(&dir, &["Plain.md"], &known()).is_empty());
    let rules = super::clean::rules_key(known().print(), &[]);
    let clean = super::clean::Clean::load(&dir, &rules);
    assert!(clean.is_clean("Plain.md", &crate::digest::sha256_hex(b"Gr\xfc\xdfe aus K\xf6ln\n")));
}

// spec: SITE-099, SITE-105, #1487
#[test]
fn site_105_a_file_that_cannot_be_read_as_text_is_not_looked_into_never_clean_and_an_allowed_one_asks_again_when_it_changes() {
    let dir = test_dir::TestDir::new("personal-unread");
    let text = "Beispielstra\u{df}e 12, 12345 Musterstadt\n";
    // damaged UTF-8: a few bad bytes in a text with umlauts; the second is the same length
    let damaged = b"Gr\xc3\xbc\xc3\x9fe aus K\xc3\xb6ln, ein \xff Byte\n".to_vec();
    let mut other = damaged.clone();
    let at = other.iter().position(|b| *b == 0xff).unwrap();
    other[at] = 0xfe;
    let files: [(&str, Vec<u8>); 5] = [("Le.md", utf16(text, true, true)), ("LeNoMark.md", utf16(text, true, false)), ("Be.md", utf16(text, false, true)), ("BeNoMark.md", utf16(text, false, false)), ("Damaged.md", damaged.clone())];
    for (name, bytes) in &files {
        crate::fsutil::write_atomic(&dir.join(name), bytes).unwrap();
    }
    let rels: Vec<&str> = files.iter().map(|(n, _)| *n).collect();
    // the break: in `scan_vault` drop the `Err(why)` arm of `file_text` (read lossy instead): the files are then read as garbage, found clean and remembered
    let found = scan_one(&dir, &rels, &Known::default());
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found.iter().all(|f| f.kind == Kind::Unread && f.preview.contains("not looked into") && f.preview.contains("cannot be read as text")), "{found:?}");
    assert!(found.iter().find(|f| f.path == "Damaged.md").unwrap().preview.contains("damaged UTF-8"));
    // not remembered as clean: not in the list, so the next check looks at them again
    let rules = super::clean::rules_key(Known::default().print(), &[]);
    let clean = super::clean::Clean::load(&dir, &rules);
    for (name, bytes) in &files {
        assert!(!clean.is_clean(name, &crate::digest::sha256_hex(bytes)), "{name}");
    }
    assert_eq!(scan_one(&dir, &rels, &Known::default()).len(), 5);
    // the person allows them; the same files are not asked about again
    let mut memory = Memory::load(&dir);
    memory.allow("publish", &found);
    memory.save(crate::git::TreeGuard::shared_test(), &dir).unwrap();
    let again = scan_one(&dir, &rels, &Known::default());
    assert!(Memory::load(&dir).open("publish", again).is_empty());
    // the break: let `bytes_stamp` return the length: a changed file of the same length is then still allowed
    crate::fsutil::write_atomic(&dir.join("Damaged.md"), &other).unwrap();
    let changed = scan_one(&dir, &["Damaged.md"], &Known::default());
    assert_eq!(Memory::load(&dir).open("publish", changed.clone()), changed);
    assert_eq!(changed.len(), 1);
    // the same file without a change is allowed
    crate::fsutil::write_atomic(&dir.join("Damaged.md"), &damaged).unwrap();
    assert!(Memory::load(&dir).open("publish", scan_one(&dir, &["Damaged.md"], &Known::default())).is_empty());
}

// spec: SITE-099, SITE-105, #1487
#[test]
fn site_105_a_result_stored_with_the_older_detectors_is_not_used() {
    let dir = test_dir::TestDir::new("personal-old-detectors");
    let bytes: &[u8] = b"Hans M\xfcller rief an.\n";
    crate::fsutil::write_atomic(&dir.join("Brief.md"), bytes).unwrap();
    // a list as the version before wrote it: made with the detectors 2, it holds the file as clean
    let old_rules = crate::digest::sha256_hex(format!("2\u{1f}{}\u{1f}", known().print()).as_bytes());
    let stored = serde_json::json!({ "rules": old_rules, "files": { "Brief.md": crate::digest::sha256_hex(bytes) } });
    std::fs::create_dir_all(dir.join(".shale")).unwrap();
    crate::fsutil::write_atomic(&dir.join(".shale/personal-scan.json"), stored.to_string().as_bytes()).unwrap();
    // the break: set `DETECTORS` back to 2 in `personal_data/clean.rs`: the stored result is used and the note is skipped
    assert_eq!(kinds(&scan_one(&dir, &["Brief.md"], &known())), [("Brief.md", Kind::KnownContact)]);
}

// spec: SITE-099, SITE-105, #1487
#[test]
fn site_105_other_text_files_are_read_as_utf8_utf16_or_a_single_byte_set_and_nothing_else() {
    assert_eq!(file_text("a.csv", "Grüße\n".as_bytes()).unwrap(), "Grüße\n");
    assert_eq!(file_text("a.csv", b"Gr\xfc\xdfe\n").unwrap(), "Grüße\n");
    assert_eq!(file_text("a.csv", &utf16("Grüße\n", true, true)).unwrap(), "Grüße\n");
    assert_eq!(file_text("a.csv", &utf16("Grüße\n", false, false)).unwrap(), "Grüße\n");
    // damaged UTF-8, a NUL byte and a lone surrogate are no text
    assert!(file_text("a.csv", b"Gr\xc3\xbc\xc3\x9fe aus K\xc3\xb6ln, ein \xff Byte\n").unwrap_err().contains("damaged UTF-8"));
    assert!(file_text("a.csv", b"a\0b\n").is_err());
    assert!(file_text("a.csv", &[0xff, 0xfe, 0x00, 0xd8, 0x41, 0x00]).is_err());
    assert!(file_text("a.csv", &vec![b'a'; super::MAX_TEXT as usize + 1]).is_err());
}

// spec: SITE-099, #1487
#[test]
fn site_105_a_note_with_a_nul_byte_is_not_looked_into() {
    // needs `decode_note` to refuse every NUL (#1487): `file_text` adds no second check for a note
    assert!(file_text("a.md", b"valid\0utf8\n").is_err());
    let dir = test_dir::TestDir::new("personal-nul");
    crate::fsutil::write_atomic(&dir.join("Nul.md"), b"valid\0utf8\n").unwrap();
    assert_eq!(kinds(&scan_one(&dir, &["Nul.md"], &Known::default())), [("Nul.md", Kind::Unread)]);
}
