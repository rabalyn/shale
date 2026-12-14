//! Tests of the editable text file without a window (EDIT-308): the buffer and the bytes it is written as, what stays read-only,
//! and the bibliography that follows a save.
#![cfg(test)]

use super::edit::TextDoc;
use super::file::MAX_BYTES;
use crate::bibliography::resolve;
use crate::bibliography::state::BIB_READ;
use crate::bibliography::Bibliographies;
use crate::busy::Busy;
use crate::vault::{Saved, Stamp, Vault};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

// spec: EDIT-308
#[test]
fn edit_308_the_buffer_is_written_back_with_the_line_ends_and_the_mark_it_was_found_with() {
    for original in ["", "one", "one\n", "a\nb\n\n", "a\r\nb\r\n", "a\r\nb", "\u{feff}a\nb\n", "\u{feff}a\r\nb\r\n", "\u{feff}", "tab\there\n", "ünï\u{1f600}\n"] {
        let doc = TextDoc::parse(original.as_bytes()).unwrap_or_else(|e| panic!("{original:?}: {e}"));
        assert!(!doc.text.contains('\r') && !doc.text.contains('\u{feff}'), "{original:?} is edited as line feeds only");
        assert_eq!(doc.file_text(), original, "{original:?} is written back as it was");
        assert_eq!(doc.file_len(), original.len(), "{original:?}");
        assert_eq!(doc.base, Stamp::of(original), "{original:?}: the base is what is on disk");
    }
    let mut doc = TextDoc::parse(b"\xef\xbb\xbfa\r\nb\r\n").unwrap();
    doc.text.push_str("c\n");
    assert_eq!(doc.file_text().as_bytes(), b"\xef\xbb\xbfa\r\nb\r\nc\r\n");
    assert_eq!(doc.line_count(), 3);
}

// spec: EDIT-308, EDIT-204, VAULT-062, SEC-069
#[test]
fn edit_308_what_is_over_the_limit_utf16_mixed_or_not_shown_as_it_is_stays_read_only() {
    let refused = |bytes: &[u8]| TextDoc::parse(bytes).err().unwrap_or_else(|| panic!("{bytes:?} is edited"));
    assert!(refused(&vec![b'x'; MAX_BYTES + 1]).contains("2 MiB"));
    assert!(TextDoc::parse(&vec![b'x'; MAX_BYTES]).is_ok(), "a file of exactly the limit is edited");
    assert!(refused(b"\xff\xfeh\0i\0").contains("UTF-16") && refused(b"\xfe\xff\0h\0i").contains("UTF-16"));
    assert!(refused(b"caf\xe9\n").contains("UTF-8"));
    assert!(refused(b"a\r\nb\nc\r\n").contains("mixed"));
    for (what, text) in [
        ("an escape", "a\u{1b}[31mb"),
        ("a NUL", "a\0b"),
        ("a lone carriage return", "a\rb"),
        ("a delete", "a\u{7f}b"),
        ("a right-to-left override", "a\u{202e}b"),
        ("an isolate", "a\u{2066}b"),
        ("a zero-width space", "a\u{200b}b"),
        ("a byte order mark inside", "a\u{feff}b"),
        ("a line separator", "a\u{2028}b"),
        ("a C1 control", "a\u{85}b"),
    ] {
        assert!(refused(text.as_bytes()).contains("control or invisible"), "{what}");
    }
    // a tab and what is not ASCII are text as it is shown
    assert!(TextDoc::parse("tab\t, ä, 日本語, 😀\n".as_bytes()).is_ok());
}

/// Tick until the reads of `bibs` are over.
fn finish(bibs: &mut Bibliographies, vault: &Vault, busy: &Busy, wanted: &[&Path]) {
    for _ in 0..1000 {
        bibs.tick(vault, busy, wanted, &|| {});
        if !bibs.running() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the bibliography is still being read");
}

// spec: EDIT-308, EDIT-123, JOB-039
#[test]
fn edit_308_after_a_bib_is_saved_its_index_is_read_again_and_a_new_entry_can_be_cited() {
    let d = test_dir::TestDir::new("edit-bib");
    let first = "@misc{one, title = {One}, year = {2000}}\n";
    std::fs::write(d.join("refs.bib"), first).unwrap();
    // the file is old, so a save moves its modified time whatever the clock's grain
    std::fs::File::options().write(true).open(d.join("refs.bib")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(3600)).unwrap();
    let mut vault = Vault::open(&d).unwrap();
    let (busy, mut bibs) = (Busy::default(), Bibliographies::default());
    let rel = PathBuf::from("refs.bib");
    let wanted = resolve::wanted(&vault, None, "refs.bib");
    finish(&mut bibs, &vault, &busy, &[rel.as_path()]);
    assert!(bibs.effect(&wanted).has_key("one") && !bibs.effect(&wanted).has_key("two"));
    bibs.tick(&vault, &busy, &[rel.as_path()], &|| {});
    assert!(!bibs.running(), "nothing changed: no read");
    // the save of the text file
    let doc = {
        let mut doc = TextDoc::open(&d.join("refs.bib")).unwrap();
        doc.text.push_str("@misc{two, title = {Two}, year = {2001}}\n");
        doc
    };
    assert!(matches!(vault.save_checked(&rel, &doc.file_text(), doc.base).unwrap(), Saved::Written(_)));
    assert_eq!(std::fs::read_to_string(d.join("refs.bib")).unwrap(), format!("{first}@misc{{two, title = {{Two}}, year = {{2001}}}}\n"), "exactly the buffer");
    bibs.tick(&vault, &busy, &[rel.as_path()], &|| {});
    assert!(bibs.running(), "the saved file is read again");
    finish(&mut bibs, &vault, &busy, &[rel.as_path()]);
    assert!(bibs.effect(&wanted).has_key("two"), "the new entry is in the index at once");
    assert!(!busy.is_running(&BIB_READ.with("refs.bib")));
}
