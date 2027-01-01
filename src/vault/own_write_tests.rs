//! The stamp of an own save counts only when the file still holds what was saved (DATA-002, #1900).

use super::*;
use crate::encoding::Charset::Windows1252;
use crate::git::TreeGuard;
use shale_fsio::fault::{self, Fault, Step};

fn vault_with(tag: &str, bytes: &[u8]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("own-write-{tag}"));
    fs::write(d.join("N.md"), bytes).unwrap();
    (Vault::open(&d).unwrap(), d)
}

/// Another program writes `theirs\n` beside the note and renames it over the note, right after Shale's own replace (before the folder sync).
fn another_program_writes(d: &Path) -> fault::Armed {
    let (note, beside) = (d.join("N.md"), d.join("theirs.tmp"));
    let write = move || {
        fs::write(&beside, "theirs\n").unwrap();
        fs::rename(&beside, &note).unwrap();
    };
    fault::arm(Step::SyncDir, 0, Fault::Run(Box::new(write)))
}

/// The next scan reads the file, names the note as changed and the index holds the other program's text.
fn the_scan_takes_their_text(v: &mut Vault, d: &Path) {
    assert!(!v.note_is_as_indexed(&d.join("N.md")), "the watcher's event counts as a change (NET-023)");
    let scan = v.scan_input().run();
    assert_eq!(v.apply_scan(scan), Some(vec![PathBuf::from("N.md")]));
    assert_eq!(v.notes[Path::new("N.md")].text, "theirs\n");
}

/// The next scan reads no file and names nothing.
fn the_scan_reads_nothing(v: &mut Vault, d: &Path) {
    assert!(v.note_is_as_indexed(&d.join("N.md")));
    let scan = v.scan_input().run();
    assert!(scan.notes.is_empty());
    assert_eq!(v.apply_scan(scan), Some(Vec::new()));
}

// spec: DATA-002, NET-023
// the break: src/vault.rs, index_written: `let mtime = FileStamp::of(&abs);` (the other program's stamp is kept beside Shale's text)
#[test]
fn data_002_a_write_of_another_program_right_after_a_save_is_read_by_the_next_scan() {
    let (mut v, d) = vault_with("save", b"base\n");
    let armed = another_program_writes(&d);
    let saved = v.save_checked(TreeGuard::shared_test(), Path::new("N.md"), "mine\n", Stamp::of("base\n"));
    drop(armed);
    assert!(matches!(saved, Ok(Saved::Written(_))));
    assert_eq!(fs::read_to_string(d.join("N.md")).unwrap(), "theirs\n", "the write landed after Shale's");
    the_scan_takes_their_text(&mut v, &d);
}

// spec: DATA-002, NET-023
// the break: src/vault.rs, index_written: `let mtime = FileStamp::of(&abs);`
#[test]
fn data_002_a_write_of_another_program_right_after_a_change_of_a_closed_note_is_read_by_the_next_scan() {
    let (mut v, d) = vault_with("edit", b"base\n");
    let armed = another_program_writes(&d);
    let edited = v.edit_note(TreeGuard::shared_test(), Path::new("N.md"), |t| Some(format!("{t}mine\n")));
    drop(armed);
    assert!(edited.unwrap());
    assert_eq!(fs::read_to_string(d.join("N.md")).unwrap(), "theirs\n", "the write landed after Shale's");
    the_scan_takes_their_text(&mut v, &d);
}

// spec: DATA-002, NET-023
// the break: src/vault.rs, index_written: `let mtime = None;` (every own save is read again)
#[test]
fn data_002_a_save_with_no_other_writer_keeps_its_stamp() {
    let (mut v, d) = vault_with("plain", b"base\n");
    v.save_checked(TreeGuard::shared_test(), Path::new("N.md"), "mine\n", Stamp::of("base\n")).unwrap();
    the_scan_reads_nothing(&mut v, &d);
}

// spec: DATA-002, EDIT-315
// the break: src/vault.rs, index_written: replace `disk_note_text(&b, single, true)` by `std::str::from_utf8(&b).ok()` (a note with a byte order
// mark or in a single-byte set never keeps its stamp)
#[test]
fn data_002_a_save_of_a_note_with_a_mark_or_in_a_single_byte_set_keeps_its_stamp() {
    let single = Windows1252.encode_single("base café\n").unwrap();
    for (tag, bytes) in [("mark", b"\xef\xbb\xbfbase\n".to_vec()), ("single", single)] {
        let (mut v, d) = vault_with(tag, &bytes);
        let rel = Path::new("N.md");
        let held = v.notes[rel].text.clone();
        assert!(v.notes[rel].form.is_some(), "{tag}");
        let saved = v.save_checked(TreeGuard::shared_test(), rel, &format!("{held}more\n"), Stamp::of(&held));
        assert!(matches!(saved, Ok(Saved::Written(_))), "{tag}");
        the_scan_reads_nothing(&mut v, &d);
    }
}
