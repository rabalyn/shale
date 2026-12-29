//! The tests of the record of downloaded files (DMS-042, DMS-044, DMS-047).

use super::*;

fn entry(file: &str, id: u64, sha: &str) -> Origin {
    Origin { file: file.into(), id, base: "https://p.example".into(), downloaded: 1_795_000_000, sha256: sha.into() }
}

// spec: DMS-042
#[test]
fn dms_042_the_record_is_written_below_dot_shale_and_read_back_and_an_entry_for_a_file_is_replaced() {
    let dir = test_dir::TestDir::new("dms-origin");
    assert_eq!(load(dir.path()), vec![], "no record: no entries");
    record(crate::git::TreeGuard::shared_test(), dir.path(), entry("z_media/a.pdf", 1, "aa")).unwrap();
    record(crate::git::TreeGuard::shared_test(), dir.path(), entry("z_media/b.pdf", 2, "bb")).unwrap();
    record(crate::git::TreeGuard::shared_test(), dir.path(), entry("z_media/a.pdf", 3, "cc")).unwrap();
    let all = load(dir.path());
    assert_eq!(all.iter().map(|o| (o.file.as_str(), o.id)).collect::<Vec<_>>(), [("z_media/b.pdf", 2), ("z_media/a.pdf", 3)]);
    let text = std::fs::read_to_string(dir.path().join(".shale").join("paperless.json")).unwrap();
    assert!(text.contains("\"version\": 1") && text.contains("\"base\": \"https://p.example\""), "{text}");
    assert!(!text.to_lowercase().contains("token"), "a record holds no secret");
    // a damaged or hostile file is an empty record, not a crash
    std::fs::write(dir.path().join(".shale").join("paperless.json"), "{ not json").unwrap();
    assert_eq!(load(dir.path()), vec![]);
    record(crate::git::TreeGuard::shared_test(), dir.path(), entry("z_media/c.pdf", 4, "dd")).unwrap();
    assert_eq!(load(dir.path()).len(), 1, "the next download starts a good record");
}

/// The names of the record's files in `.shale`.
fn shale_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir.join(".shale")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

// spec: DATA-032, DMS-042
#[test]
fn data_032_a_record_that_cannot_be_used_is_kept_beside_and_a_new_one_is_started() {
    let dir = test_dir::TestDir::new("dms-origin-broken");
    std::fs::create_dir_all(dir.path().join(".shale")).unwrap();
    let file = dir.path().join(".shale").join("paperless.json");
    // a record with more entries than are read, and one that is no JSON: neither is replaced
    let many = serde_json::to_string(&Store { version: 1, files: (0..MAX_ENTRIES as u64 + 1).map(|i| entry("a.pdf", i, "aa")).collect() }).unwrap();
    for (n, bad) in [many.as_str(), "{ not json"].into_iter().enumerate() {
        std::fs::write(&file, bad).unwrap();
        // the break: in `read_record` answer the broken record with `Ok((None, Vec::new()))` and no `fsutil::keep_beside` call: it is replaced and its text is gone
        record(crate::git::TreeGuard::shared_test(), dir.path(), entry("b.pdf", 7, "bb")).unwrap();
        assert_eq!(load(dir.path()).len(), 1, "a new record");
        let kept: Vec<String> = shale_files(dir.path()).into_iter().filter(|n| n.starts_with("paperless.json.broken-")).collect();
        assert_eq!(kept.len(), n + 1, "{kept:?}");
        assert!(kept.iter().any(|k| std::fs::read_to_string(dir.path().join(".shale").join(k)).unwrap() == bad), "the bad record is kept whole");
    }
}

// spec: DATA-032, DMS-042
#[test]
fn data_032_a_record_that_another_download_saves_meanwhile_keeps_its_entry_and_gets_ours() {
    use crate::vault::race_tests::{hidden_in, saves, their_moments};
    for plain in [false, true] {
        let dir = test_dir::TestDir::new(&format!("dms-origin-race-{plain}"));
        record(crate::git::TreeGuard::shared_test(), dir.path(), entry("a.pdf", 1, "aa")).unwrap();
        let folder = dir.path().join(".shale");
        if !plain && !shale_fsio::exchange_supported(&folder) {
            continue;
        }
        let file = folder.join("paperless.json");
        let theirs = serde_json::to_string(&Store { version: 1, files: vec![entry("a.pdf", 1, "aa"), entry("t.pdf", 5, "tt")] }).unwrap();
        // the break: in `record` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic_in(root, &p, &bytes)?` (the unchecked write): their entry is gone
        let armed = their_moments(&file, &[saves(&theirs)], plain, 0);
        record(crate::git::TreeGuard::shared_test(), dir.path(), entry("b.pdf", 2, "bb")).unwrap();
        drop(armed);
        assert_eq!(load(dir.path()).iter().map(|o| o.id).collect::<Vec<_>>(), [1, 5, 2], "plain {plain}");
        assert!(hidden_in(&folder).is_empty());
    }
}

// spec: DATA-032, DMS-042
#[test]
fn data_032_a_record_that_is_saved_at_every_try_or_deleted_is_not_overwritten_and_the_error_says_nothing_was_written() {
    use crate::vault::race_tests::{hidden_in, saves, their_moments, Theirs};
    let dir = test_dir::TestDir::new("dms-origin-race-tries");
    record(crate::git::TreeGuard::shared_test(), dir.path(), entry("a.pdf", 1, "aa")).unwrap();
    let folder = dir.path().join(".shale");
    if !shale_fsio::exchange_supported(&folder) {
        return;
    }
    let file = folder.join("paperless.json");
    let texts: Vec<String> = (0..crate::vault::NOTE_TRIES as u64).map(|i| serde_json::to_string(&Store { version: 1, files: vec![entry("a.pdf", 10 + i, "aa")] }).unwrap()).collect();
    let theirs: Vec<Theirs> = texts.iter().map(|t| saves(t)).collect();
    // the break: in `record` read `for _ in 0..1` (one try), or end the function with `Ok(())` after the loop
    let armed = their_moments(&file, &theirs, false, 0);
    let e = record(crate::git::TreeGuard::shared_test(), dir.path(), entry("b.pdf", 2, "bb")).unwrap_err();
    drop(armed);
    assert!(e.to_string().contains("nothing was written"), "{e}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), texts[texts.len() - 1]);
    // deleted meanwhile: not made again
    // the break: in `record` answer the `NotFound` of the replace by going on to the next try (it reads no file and makes one)
    let armed = their_moments(&file, &[None], false, 0);
    let e = record(crate::git::TreeGuard::shared_test(), dir.path(), entry("b.pdf", 2, "bb")).unwrap_err();
    drop(armed);
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound, "{e}");
    assert!(!file.exists() && hidden_in(&folder).is_empty());
}

// spec: DMS-044
#[test]
fn dms_044_a_copy_is_found_again_only_when_id_server_and_bytes_agree_and_the_file_is_still_a_plain_file_of_the_vault() {
    let dir = test_dir::TestDir::new("dms-origin-again");
    std::fs::create_dir_all(dir.path().join("z_media")).unwrap();
    std::fs::write(dir.path().join("z_media").join("a.pdf"), b"%PDF-").unwrap();
    record(crate::git::TreeGuard::shared_test(), dir.path(), entry("z_media/a.pdf", 1, "aa")).unwrap();
    assert_eq!(existing(dir.path(), 1, "https://p.example", "aa").map(|o| o.file), Some("z_media/a.pdf".into()));
    assert_eq!(existing(dir.path(), 2, "https://p.example", "aa"), None, "another document");
    assert_eq!(existing(dir.path(), 1, "https://other.example", "aa"), None, "another server");
    assert_eq!(existing(dir.path(), 1, "https://p.example", "bb"), None, "other bytes: the document changed");
    std::fs::remove_file(dir.path().join("z_media").join("a.pdf")).unwrap();
    assert_eq!(existing(dir.path(), 1, "https://p.example", "aa"), None, "the file is gone");
    // a record that names a path outside the vault, or a folder, is not believed
    for bad in ["../x.pdf", "/etc/passwd", "z_media", ""] {
        record(crate::git::TreeGuard::shared_test(), dir.path(), entry(bad, 9, "zz")).unwrap();
        assert_eq!(existing(dir.path(), 9, "https://p.example", "zz"), None, "{bad:?}");
    }
}

// spec: DATA-032, DMS-042, SEC-047
#[test]
fn data_032_a_record_that_cannot_be_used_is_not_moved_through_a_linked_dot_shale() {
    let dir = test_dir::TestDir::new("dms-origin-link");
    let behind = test_dir::TestDir::new("dms-origin-link-behind");
    std::fs::write(behind.join("paperless.json"), "{ not json").unwrap();
    if !crate::test_links::link_dir(&behind, &dir.join(".shale")) {
        return;
    }
    // the break: in `fsutil::keep_beside` delete the `ensure_no_links(root, path)?` line: the file behind the link is renamed
    assert!(record(crate::git::TreeGuard::shared_test(), dir.path(), entry("b.pdf", 7, "bb")).is_err());
    let names: Vec<String> = std::fs::read_dir(&*behind).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["paperless.json"], "nothing was moved or written behind the link");
    assert_eq!(std::fs::read_to_string(behind.join("paperless.json")).unwrap(), "{ not json");
}
