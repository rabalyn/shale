//! A note with a NUL character is no text of a note (DATA-008, #1487): the one reader refuses it with a reason for a person, the scan keeps its bytes, no writer of Shale
//! writes one, and every entry turns U+0000 into U+FFFD. Each test says in a comment which line to take out to see it fail.

use super::*;
use crate::encoding::Charset;
use crate::remote_text::replace_nul;

/// A note of ASCII text.
const ASCII: &str = "# Title\n\nhello there\n";

/// A vault with the files `files` (name, bytes), opened.
fn vault_of(tag: &str, files: &[(&str, Vec<u8>)]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("unreadable-{tag}"));
    for (name, bytes) in files {
        fs::write(d.join(name), bytes).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

// spec: DATA-008, #1487
#[test]
fn data_008_a_note_with_a_nul_is_no_text_whatever_its_bytes_and_the_reason_says_where() {
    // UTF-16 without a mark and with ASCII text is valid UTF-8 with a NUL after every letter
    for le in [true, false] {
        let bytes = Charset::encode_utf16(ASCII, le, false);
        assert!(std::str::from_utf8(&bytes).is_ok(), "the premise: it is valid UTF-8, le {le}");
        // the break: in `decode_note` take out the `nul_reason` call at its start: the bytes come back as text with NUL characters
        let why = decode_note(bytes).unwrap_err();
        assert_eq!(why, "it is UTF-16, which Shale does not read as a note", "le {le}");
    }
    // with a mark it is UTF-16 too
    assert!(decode_note(Charset::encode_utf16(ASCII, true, true)).unwrap_err().contains("UTF-16"));
    // a NUL in a UTF-8 text, with and without the UTF-8 mark: the place is the line
    let with_nul = "one\ntwo\nthr\0ee\nfour\n";
    // the break: in `nul_reason` count the line from `at` + 1 or leave the `+ 1` out: the line is another
    assert_eq!(decode_note(with_nul.as_bytes().to_vec()).unwrap_err(), "it has a NUL character in line 3");
    assert_eq!(decode_note([&UTF8_MARK[..], with_nul.as_bytes()].concat()).unwrap_err(), "it has a NUL character in line 3");
    // far behind the first 8 KiB, where the sniff of a text file stops
    let far = format!("{}\nlast\0line\n", "a".repeat(20_000));
    assert_eq!(decode_note(far.into_bytes()).unwrap_err(), "it has a NUL character in line 2");
    // bytes that are not UTF-8: a NUL is the same reason
    let latin = [&b"Caf"[..], &[0xe9], &b"\nx\0y"[..]].concat();
    assert_eq!(decode_note(latin).unwrap_err(), "it has a NUL character in line 2");
    // what is text stays text, with the form it had
    assert_eq!(decode_note("# Größe\n".as_bytes().to_vec()).unwrap(), ("# Größe\n".to_string(), None));
    assert_eq!(decode_note(["\u{feff}", "# x\n"].concat().into_bytes()).unwrap(), ("# x\n".to_string(), Some(NoteForm::Utf8Mark)));
    let (text, form) = decode_note(Charset::Windows1252.encode_single("Größe, Café, Äpfel, Übermut – “x” 5 €\n").unwrap()).unwrap();
    assert_eq!((text.as_str(), form), ("Größe, Café, Äpfel, Übermut – “x” 5 €\n", Some(NoteForm::Single(Charset::Windows1252))));
}

// spec: DATA-008, #1487
#[test]
fn data_008_the_scan_marks_a_note_with_a_nul_unreadable_without_the_path_and_the_bytes_stay() {
    let utf16 = Charset::encode_utf16(ASCII, true, false);
    let nul = b"---\ntitle: x\n---\nline\0two\n".to_vec();
    let (mut v, d) = vault_of("scan", &[("U16.md", utf16.clone()), ("Nul.md", nul.clone()), ("Fine.md", b"fine\n".to_vec())]);
    for name in ["U16.md", "Nul.md"] {
        let n = &v.notes[Path::new(name)];
        let why = n.unreadable.as_deref().unwrap_or_else(|| panic!("{name} is unreadable"));
        // the break: in `Vault::scan` read the file with `read_note_file(&abs).map_err(|e| e.to_string())` (the old line): the reason holds the path of the file
        assert!(!why.contains(&*d.to_string_lossy()) && !why.contains(name), "{name}: the screen names the note, the reason does not: {why}");
        assert_eq!((n.text.as_str(), n.form), ("", None), "{name}: never an empty text that a save could use, and no tags, links or front matter");
    }
    assert!(v.notes[Path::new("Fine.md")].unreadable.is_none());
    // every way to change a note refuses it, and the bytes stay
    v.rescan();
    for (name, bytes) in [("U16.md", &utf16), ("Nul.md", &nul)] {
        let rel = Path::new(name);
        assert!(v.edit_note(crate::git::TreeGuard::shared_test(), rel, |_| Some("changed\n".into())).is_err(), "{name}");
        assert_eq!(&fs::read(d.join(name)).unwrap(), bytes, "{name}: the bytes are untouched");
    }
    let names: Vec<String> = fs::read_dir(&*d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    assert_eq!(names.len(), 3, "nothing else was made: {names:?}");
}

// spec: DATA-008, #1487
#[test]
fn data_008_a_save_over_a_file_that_became_a_note_with_a_nul_is_a_conflict_with_the_edits_in_the_copy() {
    let (mut v, d) = vault_of("conflict", &[("N.md", b"base\n".to_vec())]);
    let rel = Path::new("N.md");
    let base = Stamp::of("base\n");
    // another program replaces the note with UTF-16 text without a mark, which is valid UTF-8 with NUL bytes
    let theirs = Charset::encode_utf16(ASCII, true, false);
    fs::write(d.join("N.md"), &theirs).unwrap();
    // the break: in `disk_note_text` take out the first `if is_note && b.contains(&0)`: `theirs` is the text with its NUL characters, which the app would load as an editable note
    let Saved::Conflict { copy, theirs: read } = v.save_checked(crate::git::TreeGuard::shared_test(), rel, "my edits\n", base).unwrap() else { panic!("a conflict") };
    // the same reason as the index gives, without a path
    assert_eq!(read.unwrap_err(), "it is UTF-16, which Shale does not read as a note");
    assert_eq!(fs::read(d.join(&copy)).unwrap(), b"my edits\n", "the edits are in the copy");
    assert_eq!(fs::read(d.join("N.md")).unwrap(), theirs, "the file is untouched");
    // a text with a NUL that someone asks to save is refused, nothing is written, and a note that is not a note keeps its way
    fs::write(d.join("N.md"), b"base\n").unwrap();
    // the break: in `encode_saved` skip `encode_note` for a note too (`Ok(Cow::Borrowed(text.as_bytes()))` at once)
    assert!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, "a\0b\n", base).is_err());
    assert_eq!(fs::read(d.join("N.md")).unwrap(), b"base\n");
    assert!(matches!(v.save_checked(crate::git::TreeGuard::shared_test(), Path::new("data.txt"), "a\0b", Stamp::default()).unwrap(), Saved::Written(_)), "a file that is no note is written as it is");
}

// spec: DATA-008, #1487
#[test]
fn data_008_no_writer_of_a_note_writes_a_nul_and_leaves_no_file() {
    let (mut v, d) = vault_of("writers", &[("Old.md", b"old\n".to_vec())]);
    let nul = "first\nsecond \0\n";
    // the break: in `encode_note` take out `check_note_text(text)?`: the three forms come back as bytes with a NUL
    for form in [None, Some(NoteForm::Utf8Mark), Some(NoteForm::Single(Charset::Windows1252))] {
        let e = encode_note(nul, form).unwrap_err();
        assert_eq!((e.kind(), e.to_string().contains("line 2")), (io::ErrorKind::InvalidData, true), "{form:?}: {e}");
    }
    // a change of an existing note
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), Path::new("Old.md"), |_| Some(nul.to_string())).is_err());
    assert_eq!(fs::read(d.join("Old.md")).unwrap(), b"old\n");
    // the new notes: the vault's two creators, and the typed one of the file list
    // the break: in `new_note_text` take out `check_note_text(content)?`
    assert!(v.create_file(crate::git::TreeGuard::shared_test(), Path::new("A.md"), nul).is_err());
    assert!(v.create_file_private(crate::git::TreeGuard::shared_test(), Path::new("B.md"), nul).is_err());
    // the break: in `note_create::make` take out the `check_note_text` call
    assert!(crate::note_create::create_path(crate::git::TreeGuard::shared_test(), &d, Path::new(""), "C", Some(nul)).is_err());
    for name in ["A.md", "B.md", "C.md"] {
        assert!(!d.join(name).exists(), "{name} was not made");
    }
    // a file that is no note is made as it is
    v.create_file(crate::git::TreeGuard::shared_test(), Path::new("t.txt"), "a\0b").unwrap();
    assert_eq!(fs::read(d.join("t.txt")).unwrap(), b"a\0b");
}

// spec: DATA-008, #1487
#[test]
fn data_008_every_entry_turns_a_nul_into_the_replacement_character() {
    let (_v, d) = vault_of("entries", &[]);
    // the helper copies nothing when there is no NUL
    let plain = "no nul here";
    assert!(matches!(replace_nul(plain), std::borrow::Cow::Borrowed(p) if std::ptr::eq(p, plain)));
    assert_eq!(replace_nul("a\0b\0"), "a\u{fffd}b\u{fffd}");
    // remote text: mail, events, posts, the chat archive, Word files, importers
    // the break: in `remote_text::inert_lines` take out the `replace_nul` call
    assert_eq!(crate::remote_text::neutralise("a\0b\n"), "a\u{fffd}b\n");
    assert_eq!(crate::remote_text::neutralise_markdown("a\0b"), "a\u{fffd}b");
    // the values of a front matter
    // the break: in `import::yaml` take out the `'\0' => '\u{fffd}'` arm
    assert_eq!(crate::import::yaml("t\0x"), "\"t\u{fffd}x\"");
    assert_eq!(crate::addons::layout_note::scalar::scalar("a\0b"), "a\u{fffd}b");
    assert_eq!(crate::addons::layout_note::scalar::quoted("a\0b"), "\"a\u{fffd}b\"");
    // a mail with a NUL in its text becomes a note without one
    let mail = crate::mail::Mail { subject: "S".into(), text: "before\0after\n".into(), ..Default::default() };
    let note = crate::import::email_note(&mail, &[], &[], None, &[], &crate::import::EmailExtras::default());
    assert!(!note.contains('\0') && note.contains("before\u{fffd}after"), "{note}");
    // a Markdown file that is dropped or picked: the text is changed and the dialog says so
    let src = d.join("Typed.md");
    fs::write(&src, b"# T\n\nx\0y\n").unwrap();
    // the break: in `import::items_from_paths` take out the `replace_nul` of the Markdown file
    let (items, said) = crate::import::items_from_paths(&[src]);
    let crate::import::Source::Markdown { text, .. } = &items[0].source else { panic!("a Markdown note") };
    assert_eq!(text, "# T\n\nx\u{fffd}y\n");
    assert!(said.iter().any(|s| s.contains("NUL") && s.contains("Typed.md")), "{said:?}");
    // UTF-16 without a mark is refused with the reason of the vault: no item, one message, no replacement after every letter
    let wide = d.join("Wide.md");
    fs::write(&wide, Charset::encode_utf16(ASCII, true, false)).unwrap();
    // the break: in `import::items_from_paths` take out the `utf16_reason` check of the Markdown file
    let (items, said) = crate::import::items_from_paths(&[wide]);
    assert!(items.is_empty(), "no note is made of it");
    assert_eq!(said, ["Could not read “Wide.md”: it is UTF-16, which Shale does not read as a note"]);
}
