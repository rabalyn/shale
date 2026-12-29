//! The tests of what happens to a downloaded file (DMS-041, DMS-042, DMS-044, DMS-046, DMS-047).

use super::*;
use crate::dms::client_tests::client_for;
use crate::dms::fake_server::{FakePaperless, Response};

const BASE: &str = "https://p.example";

fn download(fake: &FakePaperless, dir: &test_dir::TestDir, id: u64, title: &str) -> Blob {
    let (c, _) = client_for(fake, dir);
    c.download(id, title, 1 << 20).unwrap()
}

// spec: DMS-041, DMS-042, DMS-046, DMS-047
#[test]
fn dms_041_the_host_writes_the_file_into_the_media_folder_records_its_origin_and_removes_the_temporary_copy() {
    let fake = FakePaperless::start(|_| Response::bytes(200, b"%PDF-1.4 the first".to_vec()));
    let dir = test_dir::TestDir::new("dms-fetch");
    let vault = dir.path().join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let blob = download(&fake, &dir, 12, "Rechnung: März/2026");
    let temp = blob.path.clone();
    assert!(temp.exists());
    let saved = save(crate::git::TreeGuard::shared_test(), &vault, blob, BASE, 12, 1_795_000_000, (2026, 12, 2)).unwrap();
    assert!(!saved.reused);
    let rel = crate::vault::rel_to_string(&saved.rel);
    assert!(rel.starts_with("z_media/2026/12/") && rel.ends_with(".pdf"), "the media folder, dated: {rel}");
    assert!(!rel.contains(':') && rel.matches('/').count() == 3, "the file name is made from the title and has no path in it: {rel}");
    assert_eq!(std::fs::read(vault.join(&saved.rel)).unwrap(), b"%PDF-1.4 the first", "an ordinary PDF of the vault");
    assert!(!temp.exists(), "the temporary copy is removed");
    let record = origin::load(&vault);
    assert_eq!(record.len(), 1);
    assert_eq!((record[0].file.as_str(), record[0].id, record[0].base.as_str(), record[0].downloaded), (rel.as_str(), 12, BASE, 1_795_000_000));
    assert_eq!(record[0].sha256, crate::digest::sha256_hex(b"%PDF-1.4 the first"));
}

// spec: DMS-044
#[test]
fn dms_044_the_same_document_with_the_same_bytes_is_linked_again_and_other_bytes_are_a_new_file() {
    let dir = test_dir::TestDir::new("dms-fetch-twice");
    let vault = dir.path().join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let fake = FakePaperless::start(|_| Response::bytes(200, b"%PDF-1.4 same".to_vec()));
    let first = save(crate::git::TreeGuard::shared_test(), &vault, download(&fake, &dir, 5, "Brief"), BASE, 5, 1, (2026, 12, 2)).unwrap();
    let second = save(crate::git::TreeGuard::shared_test(), &vault, download(&fake, &dir, 5, "Brief"), BASE, 5, 2, (2026, 12, 2)).unwrap();
    assert_eq!((second.reused, &second.rel), (true, &first.rel), "the copy that is there is the answer");
    assert_eq!(std::fs::read_dir(vault.join("z_media/2026/12")).unwrap().count(), 1, "nothing was written twice");
    assert_eq!(origin::load(&vault).len(), 1);
    // the same document changed on the server: a file of its own
    let changed = FakePaperless::start(|_| Response::bytes(200, b"%PDF-1.4 other".to_vec()));
    let third = save(crate::git::TreeGuard::shared_test(), &vault, download(&changed, &dir, 5, "Brief"), BASE, 5, 3, (2026, 12, 2)).unwrap();
    assert!(!third.reused && third.rel != first.rel);
    assert_eq!(std::fs::read_dir(vault.join("z_media/2026/12")).unwrap().count(), 2);
    // a copy that was removed is saved again
    std::fs::remove_file(vault.join(&first.rel)).unwrap();
    std::fs::remove_file(vault.join(&third.rel)).unwrap();
    assert!(!save(crate::git::TreeGuard::shared_test(), &vault, download(&fake, &dir, 5, "Brief"), BASE, 5, 4, (2026, 12, 2)).unwrap().reused);
}

// spec: DMS-041, DMS-045
#[test]
fn dms_041_a_file_that_cannot_be_saved_leaves_no_temporary_copy_and_no_record() {
    let dir = test_dir::TestDir::new("dms-fetch-fail");
    let fake = FakePaperless::start(|_| Response::bytes(200, b"%PDF-1.4 x".to_vec()));
    let blob = download(&fake, &dir, 1, "Brief");
    let temp = blob.path.clone();
    // the "vault" is a file: nothing can be made below it
    let not_a_folder = dir.path().join("file");
    std::fs::write(&not_a_folder, "x").unwrap();
    assert!(save(crate::git::TreeGuard::shared_test(), &not_a_folder, blob, BASE, 1, 1, (2026, 12, 2)).is_err());
    assert!(!temp.exists());
    assert!(origin::load(&not_a_folder).is_empty());
}
