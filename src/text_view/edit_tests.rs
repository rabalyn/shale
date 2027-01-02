//! Tests of the editable text file without a window (EDIT-315): the buffer and the bytes it is written as, what stays read-only,
//! and the bibliography that follows a save.
#![cfg(test)]

use super::edit::{Eol, TextDoc, NATIVE};
use super::file::MAX_BYTES;
use crate::bibliography::resolve;
use crate::bibliography::state::BIB_READ;
use crate::bibliography::Bibliographies;
use crate::busy::Busy;
use crate::encoding::Charset;
use crate::vault::{Saved, Stamp, Vault};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// The buffer of `bytes` read as it is found.
fn doc(bytes: &[u8]) -> TextDoc {
    TextDoc::parse(bytes, None).unwrap_or_else(|e| panic!("{bytes:?}: {e}"))
}

fn written(doc: &TextDoc) -> Vec<u8> {
    doc.render().unwrap_or_else(|e| panic!("not written: {e:?}")).bytes
}

fn utf16(text: &str, le: bool) -> Vec<u8> {
    Charset::encode_utf16(text, le, true)
}

// spec: EDIT-315, VAULT-062
#[test]
fn edit_315_every_encoding_is_written_back_byte_for_byte_with_the_line_ends_and_the_mark_it_was_found_with() {
    let utf8: [&[u8]; 12] =
        [b"", b"one", b"one\n", b"a\nb\n\n", b"a\r\nb\r\n", b"a\r\nb", b"\xef\xbb\xbfa\nb\n", b"\xef\xbb\xbfa\r\nb\r\n", b"\xef\xbb\xbf", "tab\there\n".as_bytes(), "\u{fc}n\u{ef}\u{1f600}\n".as_bytes(), b"a\r\nb\nc\r\nd\r\ne\n"];
    for original in utf8 {
        let d = doc(original);
        assert_eq!(d.charset, Charset::Utf8, "{original:?}");
        assert!(!d.text.contains('\r') && !d.text.contains('\u{feff}'), "{original:?} is edited as line feeds only");
        assert_eq!(written(&d), original, "{original:?} is written back as it was");
        assert_eq!(d.file_len(), original.len());
        assert_eq!(d.base, Stamp::of_bytes(original));
    }
    for le in [true, false] {
        let original = utf16("hi \u{1f600}\r\nthere\r\n", le);
        let d = doc(&original);
        assert_eq!(d.charset, if le { Charset::Utf16Le } else { Charset::Utf16Be });
        assert_eq!(d.text, "hi \u{1f600}\nthere\n");
        assert_eq!(written(&d), original, "UTF-16 {}", if le { "LE" } else { "BE" });
    }
    // not UTF-8 and no NUL: Windows-1252, and every byte of it comes back
    let mut all: Vec<u8> = (0x20..=0xff).filter(|b| ![0x81, 0x8d, 0x8f, 0x90, 0x9d, 0x7f].contains(b)).collect();
    all.extend_from_slice(b"\r\n");
    let d = TextDoc::parse(&all, Some(Charset::Windows1252)).unwrap();
    assert_eq!(d.charset, Charset::Windows1252);
    assert_eq!(written(&d), all);
    // the character set chosen by the person
    let latin = b"caf\xe9 \xa4\n";
    for (set, text) in [(Charset::Windows1252, "caf\u{e9} \u{a4}\n"), (Charset::Latin1, "caf\u{e9} \u{a4}\n"), (Charset::Latin9, "caf\u{e9} \u{20ac}\n")] {
        let d = TextDoc::parse(latin, Some(set)).unwrap();
        assert_eq!((d.charset, d.text.as_str()), (set, text));
        assert_eq!(written(&d), latin, "{}", set.name());
    }
    assert!(TextDoc::parse(latin, Some(Charset::Utf8)).err().unwrap_or_default().contains("UTF-8"), "forced UTF-8 refuses bytes that are not");
}

// spec: EDIT-315
#[test]
fn edit_315_lines_that_are_not_changed_keep_their_own_end_and_new_or_changed_ones_get_the_most_common() {
    // CRLF is the most common: a changed line and a new line get CRLF, the last line keeps its LF
    let mut d = doc(b"a\r\nb\nc\r\nd\r\ne\n");
    d.text = "a\nB\nc\nd\nX\ne\n".into();
    assert_eq!(written(&d), b"a\r\nB\r\nc\r\nd\r\nX\r\ne\n");
    // a line inserted at the start: the lines after it are matched from the end
    let mut d = doc(b"a\nb\r\nc\nd\ne\r\n");
    d.text = "new\na\nb\nc\nd\ne\n".into();
    assert_eq!(written(&d), b"new\na\nb\r\nc\nd\ne\r\n", "LF is the most common: the new line gets it, the others keep theirs");
    // a line that is cut loose of its end: the last line has none
    let mut d = doc(b"a\r\nb\r\n");
    d.text = "a\nb".into();
    assert_eq!(written(&d), b"a\r\nb");
    // nothing changed: the same bytes, however mixed
    let mixed = b"1\r\n2\n3\r\n4\n5\r\n6\r\n";
    assert_eq!(written(&doc(mixed)), mixed);
    assert_eq!(doc(mixed).eol_words(), "mixed line ends");
    // after a save the written lines are what is matched
    let mut d = doc(b"a\nb\n");
    d.text.push_str("c\n");
    let r = d.render().unwrap();
    d.settle(&r, Stamp::of_bytes(&r.bytes));
    assert_eq!((written(&d), d.dirty), (b"a\nb\nc\n".to_vec(), false));
}

// spec: EDIT-315
#[test]
fn edit_315_the_question_to_convert_is_asked_for_ends_that_are_not_the_systems_and_a_conversion_writes_every_line() {
    let with = |end: Eol| format!("a{0}b{0}", end.chars()).into_bytes();
    let (own, foreign) = (with(NATIVE), with(if NATIVE == Eol::Lf { Eol::Crlf } else { Eol::Lf }));
    assert_eq!(doc(&own).convert_offer(), None, "the system's own ends are not asked about");
    let mut d = doc(&foreign);
    assert_eq!(d.convert_offer(), Some(NATIVE));
    assert_eq!(written(&d), foreign, "nothing is converted until the person says so");
    d.convert_to(NATIVE);
    assert!(d.dirty && d.convert_offer().is_none());
    assert_eq!(written(&d), own);
    let r = d.render().unwrap();
    d.settle(&r, Stamp::of_bytes(&r.bytes));
    assert_eq!((d.convert_offer(), written(&d)), (None, own.clone()));
    // CR is the system's on no platform: a classic Mac file is asked about everywhere, and a mixed one too
    let mac = with(Eol::Cr);
    assert_eq!(doc(&mac).convert_offer(), Some(NATIVE));
    assert_eq!(doc(&mac).foreign_kind(), Some(Eol::Cr));
    assert_eq!(doc(b"a\rb\r\nc\n").convert_offer(), Some(NATIVE));
    assert_eq!(doc(b"a\rb\r\nc\n").foreign_kind(), None, "a mixed file names no one kind");
    assert_eq!(doc(b"no end").convert_offer(), None, "a file without a line end is not asked about");
    let mut d = doc(&mac);
    d.convert_to(NATIVE);
    assert_eq!(written(&d), own);
}

// spec: EDIT-315, SEC-069
#[test]
fn edit_315_a_classic_mac_file_is_lines_of_its_own_and_is_written_back_with_cr_and_mixed_files_keep_all_three_kinds() {
    let d = doc(b"one\rtwo\rthree\r");
    assert_eq!(d.text, "one\ntwo\nthree\n", "a lone CR is a line end, no picture of a control character");
    assert_eq!((d.line_count(), d.eol_words()), (3, "CR (classic Mac)".to_string()));
    assert_eq!(written(&doc(b"one\rtwo\rthree\r")), b"one\rtwo\rthree\r");
    assert_eq!(written(&doc(b"one\rtwo\rthree")), b"one\rtwo\rthree");
    // an edit: the new and the changed lines get CR, the others keep theirs
    let mut d = doc(b"one\rtwo\rthree\r");
    d.text = "one\nTWO\nthree\nfour\n".into();
    assert_eq!(written(&d), b"one\rTWO\rthree\rfour\r");
    // all three kinds in one file: unchanged lines keep their own, a new line gets the most common (CRLF here)
    let mixed = b"a\nb\r\nc\rd\r\ne\r\nf\r";
    let mut d = doc(mixed);
    assert_eq!((d.eol_words(), written(&d)), ("mixed line ends".to_string(), mixed.to_vec()));
    d.text = "a\nb\nc\nD\nG\ne\nf\n".into();
    assert_eq!(written(&d), b"a\nb\r\nc\rD\r\nG\r\ne\r\nf\r");
    // a CR before a line feed is one CRLF, not two ends
    assert_eq!(doc(b"a\r\nb\r").text, "a\nb\n");
}

// spec: EDIT-315
#[test]
fn edit_315_a_character_the_set_cannot_hold_stops_the_save_with_its_line_and_utf8_keeps_it() {
    let mut d = doc(b"caf\xe9\n");
    d.charset = Charset::Latin1;
    d.text.push_str("a \u{20ac}\n");
    assert_eq!(d.render().err(), Some(('\u{20ac}', 2)));
    d.use_utf8();
    assert!(d.dirty);
    assert_eq!(written(&d), "caf\u{e9}\na \u{20ac}\n".as_bytes());
    // UTF-16 holds everything and keeps its mark
    let mut d = doc(&utf16("hi\n", true));
    d.text.push_str("\u{20ac}\n");
    assert_eq!(written(&d), utf16("hi\n\u{20ac}\n", true));
}

// spec: EDIT-315, EDIT-204, VAULT-062, SEC-069
#[test]
fn edit_315_what_is_over_the_limit_or_not_shown_as_it_is_stays_read_only_the_check_after_the_decoding() {
    let refused = |bytes: &[u8]| TextDoc::parse(bytes, None).err().unwrap_or_else(|| panic!("{bytes:?} is edited"));
    assert!(refused(&vec![b'x'; MAX_BYTES + 1]).contains("2 MiB"));
    assert!(TextDoc::parse(&vec![b'x'; MAX_BYTES], None).is_ok(), "a file of exactly the limit is edited");
    assert!(refused(b"a\0b").contains("NUL"));
    assert!(refused(b"\xff\xfe\0\0a\0\0\0").contains("UTF-32") && refused(b"\xfe\xff\xd8\x00a\x00").contains("UTF-16"));
    for (what, text) in [
        ("an escape", "a\u{1b}[31mb"),
        ("a delete", "a\u{7f}b"),
        ("a right-to-left override", "a\u{202e}b"),
        ("an isolate", "a\u{2066}b"),
        ("a zero-width space", "a\u{200b}b"),
        ("a byte order mark inside", "a\u{feff}b"),
        ("a line separator", "a\u{2028}b"),
        ("a C1 control", "a\u{85}b"),
    ] {
        assert!(refused(text.as_bytes()).contains("control or invisible"), "{what}");
        assert!(refused(&utf16(text, true)).contains("control or invisible"), "{what} in UTF-16");
    }
    // the same after decoding a single-byte set: a hole of Windows-1252 is a control character, a bidi mark cannot be in it
    assert!(TextDoc::parse(b"a\x81b", Some(Charset::Windows1252)).err().unwrap_or_default().contains("control or invisible"), "a hole of Windows-1252");
    assert!(TextDoc::parse(b"a\x85b", None).is_ok(), "0x85 is an ellipsis in Windows-1252");
    // a tab and what is not ASCII are text as it is shown
    assert!(TextDoc::parse("tab\t, \u{e4}, \u{65e5}\u{672c}\u{8a9e}, \u{1f600}\n".as_bytes(), None).is_ok());
}

/// Tick until the reads of `bibs` are over.
fn finish(bibs: &mut Bibliographies, vault: &Vault, busy: &Busy, wanted: &[&Path]) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        bibs.tick(vault, busy, wanted, &|| {});
        if !bibs.running() {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("the bibliography is still being read");
}

// spec: EDIT-315, EDIT-123, JOB-039
#[test]
fn edit_315_after_a_bib_is_saved_its_index_is_read_again_and_a_new_entry_can_be_cited() {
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
        let mut doc = TextDoc::open(&d.join("refs.bib"), None, None).unwrap();
        doc.text.push_str("@misc{two, title = {Two}, year = {2001}}\n");
        doc
    };
    assert!(matches!(vault.save_bytes_checked(crate::git::TreeGuard::shared_test(), &rel, &doc.render().unwrap().bytes, doc.base).unwrap(), Saved::Written(_)));
    assert_eq!(std::fs::read_to_string(d.join("refs.bib")).unwrap(), format!("{first}@misc{{two, title = {{Two}}, year = {{2001}}}}\n"), "exactly the buffer");
    bibs.tick(&vault, &busy, &[rel.as_path()], &|| {});
    assert!(bibs.running(), "the saved file is read again");
    finish(&mut bibs, &vault, &busy, &[rel.as_path()]);
    assert!(bibs.effect(&wanted).has_key("two"), "the new entry is in the index at once");
    assert!(!busy.is_running(&BIB_READ.with("refs.bib")));
}

// spec: EDIT-315, VAULT-062
#[test]
fn edit_315_a_file_of_each_encoding_is_detected_and_written_back_byte_for_byte_and_a_choice_wins_over_detection() {
    use crate::encoding::charset_tests::bytes;
    let polish = "Zażółć gęślą jaźń.\r\nWielkie żółwie łączą się w ósemki.\r\n";
    let czech = "Příliš žluťoučký kůň úpěl ďábelské ódy.\n";
    let russian = "Съешь ещё этих мягких французских булок,\nда выпей чаю.\n";
    let cases = [
        (Charset::Windows1252, "Größe, Straße: “Köln” kostet 5 € – für Äpfel.\n"),
        (Charset::Windows1252, "Où est l’œuvre de Cœur? Très bien.\n"),
        (Charset::Latin9, "Cœur de bœuf: ça coûte 5 € à Noël.\n"),
        (Charset::Latin9, "Räksmörgås kostar 5 € på Östermalm.\n"),
        (Charset::Windows1250, polish),
        (Charset::Windows1250, czech),
        (Charset::Latin2, polish),
        (Charset::Latin2, czech),
        (Charset::Windows1251, russian),
        (Charset::Koi8R, russian),
        (Charset::Utf16Le, "Größe und Übergröße\nzweite Zeile\n"),
        (Charset::Utf16Be, "Größe und Übergröße\nzweite Zeile\n"),
        (Charset::Utf8, "Größe, Привет, 日本語\n"),
    ];
    for (set, text) in cases {
        let original = bytes(set, text);
        let d = doc(&original);
        assert_eq!((d.charset, d.detected), (set, true), "{}: {text:?}", set.name());
        assert_eq!(d.text, text.replace("\r\n", "\n"), "{}", set.name());
        assert_eq!(written(&d), original, "{} is written back byte for byte", set.name());
        // a choice wins over detection: the same bytes read as another set are that set's text, and written back unchanged
        let chosen = TextDoc::parse(&original, Some(Charset::Latin1));
        if let Ok(d) = chosen {
            assert_eq!((d.charset, d.detected), (Charset::Latin1, false));
            assert_eq!(written(&d), original);
        }
    }
    // ASCII opens as UTF-8, and the choice of Windows-1251 beats the detector for it too
    let d = doc(b"plain ascii\n");
    assert_eq!((d.charset, d.detected), (Charset::Utf8, true));
    assert_eq!(TextDoc::parse(b"plain ascii\n", Some(Charset::Windows1251)).unwrap().charset, Charset::Windows1251);
    // a text in Windows-1251 read as KOI8-R by choice is that text, and not the detected one
    let r = bytes(Charset::Windows1251, russian);
    assert_ne!(TextDoc::parse(&r, Some(Charset::Koi8R)).unwrap().text, doc(&r).text);
}

// spec: DATA-008, VAULT-062, EDIT-315
#[test]
fn data_008_a_text_file_that_is_utf8_with_a_bad_byte_is_not_text_and_a_windows_1252_one_is() {
    let damaged = ["Größe, Übergröße, Äpfel ".as_bytes(), &[0xff][..], " und mehr\n".as_bytes()].concat();
    assert!(TextDoc::parse(&damaged, None).err().unwrap_or_default().contains(&format!("damaged UTF-8 (byte {})", "Größe, Übergröße, Äpfel ".len())));
    assert_eq!(super::file::decode(&damaged, damaged.len() as u64), super::file::Loaded::NotText, "the tab and the embeds do not read it");
    // the person can still choose to read it as Windows-1252
    assert!(TextDoc::parse(&damaged, Some(Charset::Windows1252)).is_ok());
    let genuine = Charset::Windows1252.encode_single("Größe, Übergröße, Äpfel und mehr\n").unwrap();
    assert_eq!(doc(&genuine).charset, Charset::Windows1252);
}

// spec: DATA-008, EDIT-315, DEV-130
#[test]
fn edit_315_a_utf8_note_costs_no_detection_and_no_encode_and_a_windows_1252_note_exactly_one_of_each() {
    use crate::encoding::{calls, reset_calls};
    let (plain, other) = (test_dir::TestDir::new("calls-utf8"), test_dir::TestDir::new("calls-1252"));
    std::fs::write(plain.join("U.md"), "# Größe\n\nÜber Äpfel\n").unwrap();
    std::fs::write(other.join("W.md"), Charset::Windows1252.encode_single("# Größe\n\nÜber Äpfel\n").unwrap()).unwrap();
    let rel = Path::new("U.md");
    // UTF-8: open, save and edit with no detection and no encoder
    reset_calls();
    let mut v = Vault::open(&plain).unwrap();
    let base = Stamp::of(&v.notes[rel].text);
    assert!(matches!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, "# Größe\n\nneu\n", base).unwrap(), Saved::Written(_)));
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), rel, |t| Some(format!("{t}mehr\n"))).unwrap());
    assert_eq!(calls(), (0, 0), "a UTF-8 note is never detected and never encoded");
    // Windows-1252: one detection when it is read, one encode when it is saved
    reset_calls();
    let mut v = Vault::open(&other).unwrap();
    let rel = Path::new("W.md");
    assert_eq!((calls(), v.note_charset(rel)), ((1, 0), Some(Charset::Windows1252)));
    let base = Stamp::of(&v.notes[rel].text);
    assert!(matches!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, "# Größe\n\nneu, Äpfel\n", base).unwrap(), Saved::Written(_)));
    assert_eq!(calls(), (1, 1), "the save does not detect again and encodes once, the stamp included");
}

// spec: EDIT-340
#[test]
fn edit_340_a_remembered_set_is_not_used_when_the_bytes_speak_against_it() {
    let utf8 = "Gr\u{f6}\u{df}e\n".as_bytes().to_vec();
    let marked = [&b"\xef\xbb\xbf"[..], b"plain\n"].concat();
    let cases: [(&[u8], Charset, Charset); 6] = [
        (&utf8, Charset::Windows1252, Charset::Utf8),
        (&utf8, Charset::Utf16Le, Charset::Utf8),
        (&marked, Charset::Latin1, Charset::Utf8),
        (&utf16("hi\n", true), Charset::Windows1252, Charset::Utf16Le),
        (b"plain text\n", Charset::Utf16Be, Charset::Utf8),
        (b"caf\xe9\n", Charset::Utf8, Charset::Windows1252),
    ];
    for (bytes, remembered, found) in cases {
        let mut d = TextDoc::parse_remembered(bytes, Some(remembered), None).unwrap();
        assert_eq!((d.charset, d.unused), (found, Some(remembered)), "{bytes:?}");
        d.use_utf8();
        d.convert_to(Eol::Crlf);
        assert!(!d.dirty, "nothing is to be written before the person chose");
        assert_eq!(written(&d), bytes, "written back as it was");
    }
}

// spec: EDIT-340
#[test]
fn edit_340_a_remembered_set_that_fits_is_used_and_a_choice_for_these_bytes_wins() {
    for (bytes, set) in [(&b"caf\xe9\n"[..], Charset::Latin1), (b"name: x\n", Charset::Latin2), (b"", Charset::Utf16Le)] {
        let d = TextDoc::parse_remembered(bytes, Some(set), None).unwrap();
        assert_eq!((d.charset, d.unused), (set, None), "{bytes:?}");
        assert_eq!(written(&d), bytes);
    }
    let utf8 = "\u{e4}\n".as_bytes();
    let d = TextDoc::parse_remembered(utf8, Some(Charset::Windows1252), Some(Stamp::of_bytes(utf8))).unwrap();
    assert_eq!((d.charset, d.unused), (Charset::Windows1252, None));
    assert_eq!(written(&d), utf8);
    // a choice made for other bytes does not count for these
    let d = TextDoc::parse_remembered(utf8, Some(Charset::Windows1252), Some(Stamp::of_bytes(b"before\n"))).unwrap();
    assert_eq!(d.unused, Some(Charset::Windows1252));
}
