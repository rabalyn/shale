//! The scan and the memory of the personal-data check (SITE-090, SITE-093), with invented data.

use super::{month_folder_root, scan_files, scan_vault, Finding, Kind, Memory, ScanFile};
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
    let found = scan_vault(&dir, &rels.map(Path::new), &[]);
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
    memory.save(&dir).unwrap();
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
