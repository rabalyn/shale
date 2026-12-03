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
    record(dir.path(), entry("z_media/a.pdf", 1, "aa")).unwrap();
    record(dir.path(), entry("z_media/b.pdf", 2, "bb")).unwrap();
    record(dir.path(), entry("z_media/a.pdf", 3, "cc")).unwrap();
    let all = load(dir.path());
    assert_eq!(all.iter().map(|o| (o.file.as_str(), o.id)).collect::<Vec<_>>(), [("z_media/b.pdf", 2), ("z_media/a.pdf", 3)]);
    let text = std::fs::read_to_string(dir.path().join(".shale").join("paperless.json")).unwrap();
    assert!(text.contains("\"version\": 1") && text.contains("\"base\": \"https://p.example\""), "{text}");
    assert!(!text.to_lowercase().contains("token"), "a record holds no secret");
    // a damaged or hostile file is an empty record, not a crash
    std::fs::write(dir.path().join(".shale").join("paperless.json"), "{ not json").unwrap();
    assert_eq!(load(dir.path()), vec![]);
    record(dir.path(), entry("z_media/c.pdf", 4, "dd")).unwrap();
    assert_eq!(load(dir.path()).len(), 1, "the next download starts a good record");
}

// spec: DMS-044
#[test]
fn dms_044_a_copy_is_found_again_only_when_id_server_and_bytes_agree_and_the_file_is_still_a_plain_file_of_the_vault() {
    let dir = test_dir::TestDir::new("dms-origin-again");
    std::fs::create_dir_all(dir.path().join("z_media")).unwrap();
    std::fs::write(dir.path().join("z_media").join("a.pdf"), b"%PDF-").unwrap();
    record(dir.path(), entry("z_media/a.pdf", 1, "aa")).unwrap();
    assert_eq!(existing(dir.path(), 1, "https://p.example", "aa").map(|o| o.file), Some("z_media/a.pdf".into()));
    assert_eq!(existing(dir.path(), 2, "https://p.example", "aa"), None, "another document");
    assert_eq!(existing(dir.path(), 1, "https://other.example", "aa"), None, "another server");
    assert_eq!(existing(dir.path(), 1, "https://p.example", "bb"), None, "other bytes: the document changed");
    std::fs::remove_file(dir.path().join("z_media").join("a.pdf")).unwrap();
    assert_eq!(existing(dir.path(), 1, "https://p.example", "aa"), None, "the file is gone");
    // a record that names a path outside the vault, or a folder, is not believed
    for bad in ["../x.pdf", "/etc/passwd", "z_media", ""] {
        record(dir.path(), entry(bad, 9, "zz")).unwrap();
        assert_eq!(existing(dir.path(), 9, "https://p.example", "zz"), None, "{bad:?}");
    }
}
