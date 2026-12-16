//! The hash index and the reuse of a file (IMP-099 to IMP-107, ADR-0063): what the index lists, what it never
//! trusts over the disk, which files an import may link and how the link is written.
#![cfg(test)]

use super::index::{age_entry, counts};
use super::*;
use crate::busy::Cancel;
use std::fs;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use test_dir::TestDir;

const DATE: (i32, u32, u32) = (2026, 11, 12);

/// Bytes of a file above the 4 KiB limit; another `seed`, other bytes of the same size.
fn big(seed: u8) -> Vec<u8> {
    (0..6000u32).map(|i| (i as u8).wrapping_mul(seed.wrapping_mul(2).wrapping_add(1)).wrapping_add(seed)).collect()
}

fn vault(tag: &str) -> TestDir {
    TestDir::new(&format!("dedup-{tag}"))
}

fn put(root: &Path, rel: &str, data: &[u8]) -> PathBuf {
    let rel: PathBuf = rel.split('/').collect();
    let abs = root.join(&rel);
    fs::create_dir_all(abs.parent().unwrap()).unwrap();
    fs::write(abs, data).unwrap();
    rel
}

fn read_all(root: &Path) -> Built {
    build(root, &Cancel::default(), &|_| {})
}

fn set_mtime(root: &Path, rel: &Path, secs: u64) {
    let f = fs::OpenOptions::new().write(true).open(root.join(rel)).unwrap();
    f.set_modified(UNIX_EPOCH + Duration::from_secs(secs)).unwrap();
}

fn find_bytes(root: &Path, data: &[u8]) -> Option<PathBuf> {
    find(root, &sha256_hex(data), data.len() as u64)
}

// spec: IMP-099, IMP-100, IMP-105
#[test]
fn imp_099_the_build_lists_the_media_of_the_vault_and_no_note_and_the_cache_file_is_read_again() {
    let d = vault("build");
    let (a, b) = (big(1), big(2));
    let (first, second) = (put(d.path(), "z_media/2026/11/a.pdf", &a), put(d.path(), "addons/Mail/data/2026/11/m files/b.png", &b));
    // old files: their entries are not made in the same tick of the clock as the files, so the cheap check decides
    set_mtime(d.path(), &first, 1_700_000_000);
    set_mtime(d.path(), &second, 1_700_000_000);
    put(d.path(), "Notes/n.md", &big(3));
    put(d.path(), ".shale/hidden.bin", &big(4));
    let built = read_all(d.path());
    assert_eq!((built.files, built.hashed, built.cancelled), (2, 2, false), "the notes and hidden files are not read");
    assert!(is_complete(d.path()));
    assert_eq!(counts(d.path()), (2, 2));
    assert!(file_in(d.path()).is_file(), "the cache is a file of the vault's local folder");
    // a new process: the memory is gone, the cache file is read
    reset(d.path());
    assert!(is_complete(d.path()));
    assert_eq!(find_bytes(d.path(), &a), Some(PathBuf::from("z_media/2026/11/a.pdf")));
    // nothing changed: nothing is read again
    assert_eq!(read_all(d.path()).hashed, 0);
}

// spec: IMP-099
#[test]
fn imp_099_the_index_can_be_deleted_and_is_built_again() {
    let d = vault("rebuild");
    let a = big(1);
    put(d.path(), "z_media/a.pdf", &a);
    read_all(d.path());
    fs::remove_file(file_in(d.path())).unwrap();
    reset(d.path());
    assert!(!is_complete(d.path()) && wants_build(d.path()));
    assert_eq!(find_bytes(d.path(), &a), None, "nothing is listed while it is missing");
    read_all(d.path());
    assert_eq!(find_bytes(d.path(), &a), Some(PathBuf::from("z_media/a.pdf")));
}

// spec: IMP-100, IMP-102, IMP-104
#[test]
fn imp_100_an_import_with_no_index_writes_the_file_and_lists_it_and_the_next_import_of_the_bytes_writes_nothing() {
    let d = vault("missing");
    let data = big(5);
    assert!(!file_in(d.path()).exists());
    let first = crate::media::save_bytes_deduped(d.path(), "report.pdf", &data, DATE).unwrap();
    assert_eq!(first, Stored::New(PathBuf::from("z_media/2026/11/261112_report.pdf")), "IMP-004's naming");
    let second = crate::media::save_bytes_deduped(d.path(), "Bericht Q4.pdf", &data, DATE).unwrap();
    assert_eq!(second, Stored::Reused(PathBuf::from("z_media/2026/11/261112_report.pdf")));
    assert_eq!(fs::read_dir(d.path().join("z_media/2026/11")).unwrap().count(), 1, "no second copy");
    // other bytes of the same name are a new file
    let other = crate::media::save_bytes_deduped(d.path(), "report.pdf", &big(6), DATE).unwrap();
    assert!(matches!(other, Stored::New(_)));
}

// spec: IMP-102
#[test]
fn imp_102_a_file_that_is_copied_is_hashed_in_pieces_and_not_copied_when_the_vault_has_it() {
    let d = vault("copy");
    let outside = vault("copy-src");
    let data = big(7);
    let src = put(outside.path(), "Bericht.pdf", &data);
    let first = crate::media::import_file_deduped(d.path(), &outside.path().join(&src), DATE).unwrap();
    assert!(matches!(first, Stored::New(_)));
    let again = crate::media::import_file_deduped(d.path(), &outside.path().join(&src), DATE).unwrap();
    assert_eq!(again.rel(), first.rel());
    assert!(matches!(again, Stored::Reused(_)));
    assert_eq!(hash_file(&outside.path().join(&src)).unwrap(), (sha256_hex(&data), data.len() as u64));
}

// spec: IMP-101, CLIP-091
#[test]
fn imp_101_bytes_that_changed_between_the_index_and_the_import_are_not_linked() {
    let d = vault("changed");
    let (a, b) = (big(1), big(2));
    assert_eq!((a.len(), b.len()), (6000, 6000));
    let rel = put(d.path(), "z_media/x.bin", &a);
    record(d.path(), &rel);
    assert_eq!(find_bytes(d.path(), &a), Some(rel.clone()));
    // another program wrote other bytes of the same size
    fs::write(d.path().join(&rel), &b).unwrap();
    assert_eq!(find_bytes(d.path(), &a), None, "the stale entry is dropped");
    assert_eq!(find_bytes(d.path(), &b), Some(rel), "and the entry now says what the file holds");
}

// spec: IMP-101
#[test]
fn imp_101_size_and_time_decide_first_and_a_new_time_makes_a_new_hash() {
    let d = vault("mtime");
    let (a, b) = (big(1), big(2));
    let rel = put(d.path(), "z_media/x.bin", &a);
    set_mtime(d.path(), &rel, 1_700_000_000);
    record(d.path(), &rel);
    age_entry(d.path(), &rel);
    // size and time as listed: the entry is taken without reading the file
    assert_eq!(find_bytes(d.path(), &a), Some(rel.clone()));
    // other bytes, same size, another time: read again, not linked
    fs::write(d.path().join(&rel), &b).unwrap();
    set_mtime(d.path(), &rel, 1_700_000_500);
    assert_eq!(find_bytes(d.path(), &a), None);
}

// spec: IMP-101
#[test]
fn imp_101_a_deleted_or_renamed_file_is_not_linked_and_the_build_finds_it_again_under_its_new_name() {
    let d = vault("gone");
    let a = big(1);
    let rel = put(d.path(), "z_media/old.bin", &a);
    read_all(d.path());
    fs::remove_file(d.path().join(&rel)).unwrap();
    assert_eq!(find_bytes(d.path(), &a), None);
    assert_eq!(counts(d.path()), (0, 0), "the stale entry is gone");
    let rel = put(d.path(), "z_media/old.bin", &a);
    read_all(d.path());
    fs::rename(d.path().join(&rel), d.path().join("z_media/new.bin")).unwrap();
    assert_eq!(find_bytes(d.path(), &a), None, "the old name is dropped");
    read_all(d.path());
    assert_eq!(find_bytes(d.path(), &a), Some(PathBuf::from("z_media/new.bin")));
}

// spec: IMP-101
#[test]
fn imp_101_an_index_that_lists_a_file_twice_or_a_missing_file_or_a_path_outside_is_read_with_care() {
    let d = vault("twice");
    let a = big(1);
    let rel = put(d.path(), "z_media/a.bin", &a);
    let (h, wrong) = (sha256_hex(&a), sha256_hex(b"other"));
    let rows = serde_json::json!([["z_media/a.bin", 6000, 0, wrong, 0], ["z_media/a.bin", 6000, 0, h, 0], ["z_media/gone.bin", 6000, 0, h, 0], ["../outside.bin", 6000, 0, h, 0], ["z_media/bad.bin", 6000, 0, "not a hash", 0]]);
    let text = serde_json::json!({"version": 1, "complete": true, "entries": rows}).to_string();
    fs::create_dir_all(file_in(d.path()).parent().unwrap()).unwrap();
    fs::write(file_in(d.path()), text).unwrap();
    reset(d.path());
    assert_eq!(counts(d.path()), (2, 2), "a path holds one entry (the last), and what is no entry is left out");
    assert_eq!(find_bytes(d.path(), &a), Some(rel.clone()));
    fs::remove_file(d.path().join(&rel)).unwrap();
    assert_eq!(find_bytes(d.path(), &a), None, "both listed files are gone");
    assert_eq!(counts(d.path()), (0, 0));
}

// spec: IMP-099
#[test]
fn imp_099_a_cache_file_of_another_version_or_not_json_is_a_missing_one() {
    let d = vault("version");
    fs::create_dir_all(file_in(d.path()).parent().unwrap()).unwrap();
    for text in [r#"{"version": 99, "complete": true, "entries": []}"#, "not json"] {
        fs::write(file_in(d.path()), text).unwrap();
        reset(d.path());
        assert!(!is_complete(d.path()), "{text}");
    }
}

// spec: IMP-106
#[test]
fn imp_106_a_file_below_4_kib_is_written_as_its_source_says_and_is_not_listed() {
    let d = vault("small");
    let small = vec![9u8; 4095];
    for _ in 0..2 {
        let stored = crate::media::save_bytes_deduped(d.path(), "icon.png", &small, DATE).unwrap();
        assert!(matches!(stored, Stored::New(_)), "never looked up");
    }
    assert_eq!(fs::read_dir(d.path().join("z_media/2026/11")).unwrap().count(), 2, "two files");
    assert_eq!(counts(d.path()), (0, 0), "not listed");
    read_all(d.path());
    assert_eq!(counts(d.path()), (0, 0), "not read by the build either");
    // 4096 bytes is the first size that is shared
    let exact = vec![8u8; 4096];
    crate::media::save_bytes_deduped(d.path(), "a.bin", &exact, DATE).unwrap();
    assert!(matches!(crate::media::save_bytes_deduped(d.path(), "b.bin", &exact, DATE).unwrap(), Stored::Reused(_)));
}

// spec: IMP-107
#[test]
fn imp_107_only_a_file_below_the_media_folder_or_the_addons_folder_is_linked() {
    let d = vault("scope");
    let a = big(1);
    put(d.path(), "Projekte/Plan.pdf", &a);
    read_all(d.path());
    assert_eq!(counts(d.path()), (1, 1), "the index lists it");
    let mut wrote = false;
    let stored = store(d.path(), &a, || {
        wrote = true;
        Ok(put(d.path(), "z_media/own.pdf", &a))
    })
    .unwrap();
    assert!(wrote && stored == Stored::New(PathBuf::from("z_media/own.pdf")), "a copy in a project folder is not linked");
    // below the addons folder, and below the media folder the vault chose
    let under = vault("scope-addons");
    let rel = put(under.path(), "addons/Mail/data/2026/11/m files/a.pdf", &a);
    read_all(under.path());
    assert_eq!(find_bytes(under.path(), &a), Some(rel));
    let own = vault("scope-own");
    put(own.path(), ".shale/settings.json", br#"{"addons_folder": "Extras", "media": {"folder": "Pics", "dated": false}}"#);
    put(own.path(), "addons/x/a.pdf", &a);
    read_all(own.path());
    assert_eq!(find_bytes(own.path(), &a), None, "the folder `addons` is only a folder here");
    let kept = put(own.path(), "Extras/Mail/a.pdf", &big(2));
    let pics = put(own.path(), "Pics/p.pdf", &big(3));
    read_all(own.path());
    assert_eq!(find_bytes(own.path(), &big(2)), Some(kept));
    assert_eq!(find_bytes(own.path(), &big(3)), Some(pics));
}

// spec: IMP-100
#[test]
fn imp_100_the_scan_drops_what_is_gone_and_asks_for_an_update_when_a_file_is_new() {
    let d = vault("observe");
    let a = put(d.path(), "z_media/a.pdf", &big(1));
    read_all(d.path());
    let time = Some(SystemTime::now());
    // the first scan after the start: files may have changed while Shale was closed
    observe(d.path(), [(a.as_path(), time)].into_iter());
    assert!(wants_build(d.path()));
    read_all(d.path());
    assert!(!wants_build(d.path()));
    observe(d.path(), [(a.as_path(), time)].into_iter());
    assert!(!wants_build(d.path()), "nothing changed");
    let b = put(d.path(), "z_media/b.pdf", &big(2));
    observe(d.path(), [(a.as_path(), time), (b.as_path(), time)].into_iter());
    assert!(wants_build(d.path()), "a file another program added");
    read_all(d.path());
    assert_eq!(counts(d.path()), (2, 2));
    // a file that is gone, and a note, which is never listed
    observe(d.path(), [(b.as_path(), time), (Path::new("n.md"), time)].into_iter());
    assert_eq!(counts(d.path()), (1, 1));
}

// spec: IMP-100
#[test]
fn imp_100_a_cancelled_build_keeps_what_it_has_and_leaves_the_index_incomplete() {
    let d = vault("cancel");
    put(d.path(), "z_media/a.pdf", &big(1));
    let cancel = Cancel::default();
    cancel.cancel();
    let built = build(d.path(), &cancel, &|_| {});
    assert!(built.cancelled && !is_complete(d.path()));
    assert!(read_all(d.path()).hashed == 1 && is_complete(d.path()));
}

// spec: IMP-103
#[test]
fn imp_103_the_link_has_the_sources_file_name_as_its_text_in_the_vaults_link_style() {
    let rel = Path::new("z_media/2026/11/report.pdf");
    assert_eq!(LinkStyle::Wiki.link(rel, "Bericht Q4.pdf", true, None), "![[z_media/2026/11/report.pdf|Bericht Q4.pdf]]");
    assert_eq!(LinkStyle::Wiki.link(rel, "Bericht Q4.pdf", false, None), "[[z_media/2026/11/report.pdf|Bericht Q4.pdf]]");
    assert_eq!(LinkStyle::Wiki.link(Path::new("z_media/p.png"), "Foto.png", true, Some(200)), "![[z_media/p.png|Foto.png|200]]");
    assert_eq!(LinkStyle::Wiki.link(rel, "", false, None), "[[z_media/2026/11/report.pdf]]");
    assert_eq!(LinkStyle::Markdown.link(rel, "Bericht Q4.pdf", true, None), "![Bericht Q4.pdf](z_media/2026/11/report.pdf)");
    assert_eq!(LinkStyle::Markdown.link(rel, "Bericht Q4.pdf", false, None), "[Bericht Q4.pdf](z_media/2026/11/report.pdf)");
    assert_eq!(LinkStyle::Markdown.link(Path::new("z media/a (1).pdf"), "a.pdf", false, None), "[a.pdf](<z media/a (1).pdf>)");
    // a name that would end or split the link is made harmless
    let wiki = LinkStyle::Wiki.link(rel, "a|b]]c#d.pdf", false, None);
    assert_eq!(wiki, "[[z_media/2026/11/report.pdf|a b c d.pdf]]");
}

// spec: IMP-103, VAULT-041
#[test]
fn imp_103_the_style_is_markdown_when_the_vault_says_so() {
    let d = vault("style");
    assert_eq!(LinkStyle::of(d.path()), LinkStyle::Wiki);
    put(d.path(), ".obsidian/app.json", br#"{"useMarkdownLinks": true}"#);
    assert_eq!(LinkStyle::of(d.path()), LinkStyle::Markdown);
    put(d.path(), ".obsidian/app.json", br#"{"useMarkdownLinks": false}"#);
    assert_eq!(LinkStyle::of(d.path()), LinkStyle::Wiki);
}

/// A vault with two old media files, placed as synced (its local folder is below `base`), and the index built.
fn synced_vault(tag: &str, base: &Path) -> (TestDir, Vec<u8>) {
    let d = vault(tag);
    let a = big(1);
    let (first, second) = (put(d.path(), "z_media/a.pdf", &a), put(d.path(), "z_media/b.png", &big(2)));
    set_mtime(d.path(), &first, 1_700_000_000);
    set_mtime(d.path(), &second, 1_700_000_000);
    assert_eq!(crate::device_local::place(d.path(), true, base), None);
    (d, a)
}

// spec: IMP-099, NET-016
#[test]
fn imp_099_the_cache_of_a_synced_vault_is_written_to_the_folder_outside_it_and_read_back_without_hashing_again() {
    let base = TestDir::new("dedup-synced-base");
    let (d, a) = synced_vault("synced", base.path());
    let file = file_in(d.path());
    assert!(file.starts_with(base.path()), "the local folder is outside the vault");
    assert_eq!(read_all(d.path()).hashed, 2);
    assert!(file.is_file(), "the cache is written to the folder outside the vault");
    assert!(!d.path().join(".shale").join(file.file_name().unwrap()).exists(), "nothing of it is in the vault");
    // a new file, then a flush that has something to write
    let third = put(d.path(), "z_media/c.png", &big(3));
    // (an old file: one written this very moment is hashed again whatever the cache says)
    set_mtime(d.path(), &third, 1_700_000_000);
    record(d.path(), &third);
    assert!(flush(d.path()).is_ok());
    // a new process: the cache is read, no file is hashed again
    reset(d.path());
    assert!(is_complete(d.path()), "the index is loaded from the outside file");
    assert_eq!(find_bytes(d.path(), &a), Some(PathBuf::from("z_media/a.pdf")));
    assert_eq!(read_all(d.path()).hashed, 0, "the files are not hashed again");
    assert!(crate::device_local::place(d.path(), false, base.path()).is_none(), "the placement is undone");
}

// spec: IMP-099, NET-016
#[test]
fn imp_099_the_cache_of_a_vault_that_is_not_synced_is_written_below_its_shale_folder() {
    let d = vault("local");
    let base = TestDir::new("dedup-local-base");
    put(d.path(), "z_media/a.pdf", &big(1));
    assert!(crate::device_local::place(d.path(), false, base.path()).is_none());
    read_all(d.path());
    assert!(file_in(d.path()).starts_with(d.path().join(".shale")));
    assert!(file_in(d.path()).is_file());
}

// spec: IMP-099, SEC-079
#[cfg(unix)]
#[test]
fn imp_099_a_linked_shale_folder_is_refused_and_a_failed_write_is_tried_again_at_the_next_flush() {
    let d = vault("linked");
    let elsewhere = TestDir::new("dedup-linked-target");
    put(d.path(), "z_media/a.pdf", &big(1));
    std::os::unix::fs::symlink(elsewhere.path(), d.path().join(".shale")).unwrap();
    read_all(d.path());
    assert!(flush(d.path()).is_err(), "the build's write was refused and the index still wants to be written");
    assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0, "nothing was written behind the link");
    fs::remove_file(d.path().join(".shale")).unwrap();
    assert!(flush(d.path()).is_ok(), "nothing changed in the index, and the write is tried again");
    assert!(file_in(d.path()).is_file());
}
