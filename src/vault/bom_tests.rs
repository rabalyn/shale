//! A note that starts with a UTF-8 byte order mark (U+FEFF, the bytes EF BB BF, #1479, DATA-026): its text has no mark, so every reader finds the front matter in
//! its first line, and every write puts the mark back and writes no second block above it. Each test says in a comment which line to take out to see it fail.

use super::*;
use crate::encoding::Charset;
use crate::properties::Value;

const MARK: &str = "\u{feff}";
const MARK_BYTES: &[u8] = &[0xEF, 0xBB, 0xBF];

/// A text that only a single-byte set holds.
const CAFE: &str = "# Café\n\nIl était “là”, 5 € – déjà.\n";

/// A note with the properties of the front matter that readers look at.
const PROPS: &str = "---\ncreated: 2020-01-02T03:04:05+00:00\nmodified: 2020-01-02T03:04:05+00:00\ntitle: Marked\naliases: [Other name]\ntags: [alpha]\nstatus: open\n---\n# Body\n\n- [ ] one\n";

/// The bytes of a note that starts with the mark.
fn marked(text: &str) -> Vec<u8> {
    [MARK_BYTES, text.as_bytes()].concat()
}

/// A vault with the files `files` (name, bytes), opened.
fn vault_of(tag: &str, files: &[(&str, Vec<u8>)]) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("bom-{tag}"));
    for (name, bytes) in files {
        fs::write(d.join(name), bytes).unwrap();
    }
    (Vault::open(&d).unwrap(), d)
}

/// `text` without its `modified:` line (a save moves it, and nothing else of the front matter).
fn without_modified(text: &str) -> String {
    text.split_inclusive('\n').filter(|l| !l.starts_with("modified:")).collect()
}

/// The file `name` of `d` as text, after one mark that must be there and must not be there twice.
fn after_the_mark(d: &Path, name: &str) -> String {
    let bytes = fs::read(d.join(name)).unwrap();
    assert!(bytes.starts_with(MARK_BYTES), "{name} starts with the mark");
    assert!(!bytes[3..].starts_with(MARK_BYTES), "{name} has one mark, not two");
    String::from_utf8(bytes[3..].to_vec()).unwrap()
}

// spec: DATA-026
#[test]
fn data_026_a_save_of_a_note_with_the_mark_writes_the_mark_and_one_block_and_keeps_created_and_every_other_byte() {
    for crlf in [false, true] {
        let original = if crlf { PROPS.replace('\n', "\r\n") } else { PROPS.to_string() };
        let (mut v, d) = vault_of(&format!("save-{crlf}"), &[("N.md", marked(&original))]);
        let rel = Path::new("N.md");
        let text = v.notes[rel].text.clone();
        assert_eq!(text, original, "the index holds the text without the mark");
        let edited = text.replace("# Body", "# Body changed");
        // the break: in `decode_note` leave the mark in the text (`Ok((text, None))` at once): the front matter is not found and a second block is written
        assert!(matches!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, &edited, Stamp::of(&text)).unwrap(), Saved::Written(_)), "crlf {crlf}");
        let disk = after_the_mark(&d, "N.md");
        assert_eq!(disk.matches("created:").count(), 1, "one block: {disk:?}");
        assert_eq!(without_modified(&disk), without_modified(&original.replace("# Body", "# Body changed")), "every other byte as it was, crlf {crlf}");
        assert_eq!(disk.matches("\r\n").count() == disk.matches('\n').count(), crlf, "the line ends stay");
        assert!(disk.contains("created: 2020-01-02T03:04:05+00:00"), "the date of the note, not another");
        assert_eq!(v.notes[rel].form, Some(NoteForm::Utf8Mark));
        assert!(!v.notes[rel].text.starts_with(MARK));
    }
}

// spec: DATA-026
#[test]
fn data_026_a_property_a_priority_a_task_and_a_link_rewrite_keep_the_mark_and_write_no_second_block() {
    let (mut v, d) = vault_of("edits", &[("N.md", marked(PROPS)), ("L.md", marked("see [[N]]\n"))]);
    let rel = Path::new("N.md");
    // the break: in `Vault::edit_note` pass `None` instead of `read.form` to `replace_note_file`: the mark is gone after the first edit
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), rel, |t| Some(crate::properties::write(t, "status", &Value::Text("done".into())))).unwrap());
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), rel, |t| Some(crate::note_props::with_priority(t, Some(crate::note_props::Priority::High)))).unwrap());
    assert!(v
        .edit_note(crate::git::TreeGuard::shared_test(), rel, |t| {
            let mut s = t.to_string();
            let at = s.find("[ ]")? + 1;
            crate::markdown::toggle_task_at(&mut s, at).then_some(s)
        })
        .unwrap());
    let disk = after_the_mark(&d, "N.md");
    assert_eq!(disk.matches("---").count(), 2, "one block: {disk:?}");
    assert!(disk.contains("status: done") && disk.contains("- [x] one"), "{disk:?}");
    assert_eq!(crate::note_props::priority(&disk), Some(crate::note_props::Priority::High), "{disk:?}");
    assert!(disk.contains("created: 2020-01-02T03:04:05+00:00\nmodified: 2020-01-02T03:04:05+00:00\n"), "an edit of the front matter moves no date: {disk:?}");
    assert_eq!(v.notes[rel].form, Some(NoteForm::Utf8Mark));
    // a rename rewrites the link of the other note, which has the mark too
    let done = v.rename(crate::git::TreeGuard::shared_test(), rel, Path::new("M.md"), true).unwrap();
    assert!(done.changed.contains(&PathBuf::from("L.md")), "{:?}", done.changed);
    assert_eq!(after_the_mark(&d, "L.md"), "see [[M]]\n");
    assert_eq!(after_the_mark(&d, "M.md"), disk, "the renamed note is the same bytes");
}

// spec: DATA-026
#[test]
fn data_026_the_bytes_of_a_note_decode_and_encode_back_byte_for_byte() {
    let cases: Vec<(Vec<u8>, &str, Option<NoteForm>)> = vec![
        (marked("abc"), "abc", Some(NoteForm::Utf8Mark)),
        (marked(PROPS), PROPS, Some(NoteForm::Utf8Mark)),
        ([MARK_BYTES, MARK_BYTES, b"x"].concat(), "\u{feff}x", Some(NoteForm::Utf8Mark)),
        (MARK_BYTES.to_vec(), "", Some(NoteForm::Utf8Mark)),
        (vec![], "", None),
        ("a\u{feff}b".as_bytes().to_vec(), "a\u{feff}b", None),
        ("plain é\n".as_bytes().to_vec(), "plain é\n", None),
    ];
    // the break: in `decode_note` return `Some(NoteForm::Utf8Mark)` without `strip_mark`, or in `encode_note` leave the mark out
    for (bytes, text, form) in cases {
        let (got, got_form) = decode_note(bytes.clone()).unwrap();
        assert_eq!((got.as_str(), got_form), (text, form), "{bytes:?}");
        assert_eq!(encode_note(&got, got_form).unwrap().as_ref(), &bytes[..], "{bytes:?} again");
    }
    // a note in a single-byte set is as before: its form is the set, and it encodes back
    let latin = Charset::Windows1252.encode_single(CAFE).unwrap();
    let (text, form) = decode_note(latin.clone()).unwrap();
    assert!(matches!(form, Some(NoteForm::Single(_))), "{form:?}");
    assert_eq!(encode_note(&text, form).unwrap().as_ref(), &latin[..]);
}

// spec: DATA-026
#[test]
fn data_026_only_a_set_is_a_charset_and_a_mark_is_utf8_already() {
    let (mut v, _d) = vault_of("charset", &[("M.md", marked("# Marked\n")), ("L.md", Charset::Windows1252.encode_single(CAFE).unwrap())]);
    assert_eq!(v.note_charset(Path::new("M.md")), None, "no banner for a mark");
    assert_eq!(v.note_charset(Path::new("L.md")), Some(Charset::Windows1252));
    let text = v.notes[Path::new("M.md")].text.clone();
    let err = v.convert_note_to_utf8(crate::git::TreeGuard::shared_test(), Path::new("M.md"), &text, Stamp::of(&text)).unwrap_err();
    assert!(err.to_string().contains("UTF-8 already"), "{err}");
}

// spec: DATA-026
#[test]
fn data_026_the_index_reads_the_title_aliases_tags_and_thread_of_a_note_with_the_mark_and_no_text_starts_with_it() {
    let thread = "---\ntitle: Re: plan\nmessage-id: <m2@example.org>\nin-reply-to: <m1@example.org>\ntags: [beta]\n---\nbody\n";
    let files = vec![
        ("N.md", marked(PROPS)),
        ("T.md", marked(thread)),
        ("Alone.md", MARK_BYTES.to_vec()),
        ("Empty.md", vec![]),
        ("Plain.md", b"---\ntitle: Plain\n---\n".to_vec()),
        ("Middle.md", "a\u{feff}b".as_bytes().to_vec()),
        ("Two.md", [MARK_BYTES, MARK_BYTES, b"x"].concat()),
    ];
    let (v, _d) = vault_of("index", &files);
    // the break: in `decode_note` do not strip the mark: the title, aliases, tags and thread are missing, and the second assertion fails
    assert_eq!(v.title_property_of(Path::new("N.md")), Some("Marked"));
    assert_eq!(v.aliases_of(Path::new("N.md")), ["Other name"]);
    assert!(v.notes[Path::new("N.md")].tags.contains(&"alpha".to_string()), "{:?}", v.notes[Path::new("N.md")].tags);
    let meta = v.notes[Path::new("T.md")].thread.as_ref().expect("the thread of the note is read");
    assert_eq!(meta.in_reply_to, "m1@example.org");
    // every line of the index text: no note text starts with the mark, but the one that has two marks (it lost one, as it will regain one)
    for (rel, n) in &v.notes {
        let name = rel.to_string_lossy();
        assert_eq!(n.text.starts_with(MARK), name == "Two.md", "{name}: {:?}", n.text);
        assert!(n.text.lines().all(|l| !l.starts_with(MARK)) || name == "Two.md", "{name}");
    }
    assert_eq!(v.notes[Path::new("Alone.md")].form, Some(NoteForm::Utf8Mark));
    assert_eq!(v.notes[Path::new("Empty.md")].form, None);
    assert_eq!(v.notes[Path::new("Middle.md")].form, None);
    assert_eq!(v.notes[Path::new("Middle.md")].text, "a\u{feff}b", "a mark in the middle is text");
}

// spec: DATA-026
#[test]
fn data_026_publish_false_and_a_private_type_of_a_note_with_the_mark_keep_it_from_being_published() {
    use crate::publish_rules::rules::{chosen_by, Candidate};
    use crate::vault_state::{PublishSettings, VaultSettings};
    let files = vec![("Hidden.md", marked("---\npublish: false\n---\nmine\n")), ("Mail.md", marked("---\ntype: email\n---\nmine\n")), ("Open.md", marked("---\ntitle: Open\n---\nfor everyone\n"))];
    let (v, _d) = vault_of("publish", &files);
    let (publish, settings) = (PublishSettings { all_notes: true, ..PublishSettings::default() }, VaultSettings::default());
    let chosen = |name: &str| {
        let rel = Path::new(name);
        let n = &v.notes[rel];
        chosen_by(&publish, &settings, &Candidate { rel, text: &n.text, tags: &n.tags }, "publish")
    };
    // the break: in `decode_note` do not strip the mark: both private notes are chosen, because their properties are not seen
    assert!(!chosen("Hidden.md"), "publish: false");
    assert!(!chosen("Mail.md"), "a private type");
    assert!(chosen("Open.md"), "a note of no rule is chosen by all notes");
}

// spec: DATA-026
#[test]
fn data_026_another_program_that_only_adds_or_takes_off_the_mark_is_no_conflict_and_is_not_undone() {
    for (before_mark, after_mark) in [(false, true), (true, false)] {
        let on_disk = |mark: bool, text: &str| if mark { marked(text) } else { text.as_bytes().to_vec() };
        let (mut v, d) = vault_of(&format!("flip-{before_mark}"), &[("N.md", on_disk(before_mark, PROPS))]);
        let rel = Path::new("N.md");
        let text = v.notes[rel].text.clone();
        // the other program saves the same text with the mark added or taken off, after the index was made
        fs::write(d.join(rel), on_disk(after_mark, PROPS)).unwrap();
        let edited = text.replace("# Body", "# Body changed");
        // the break: in `write_form` decide by `indexed` alone (`(form, _) => form`): the mark comes back or is lost again
        assert!(matches!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, &edited, Stamp::of(&text)).unwrap(), Saved::Written(_)), "no conflict, mark {before_mark} to {after_mark}");
        let bytes = fs::read(d.join(rel)).unwrap();
        assert_eq!(bytes.starts_with(MARK_BYTES), after_mark, "what is on the disk decides");
        assert_eq!(bytes.windows(3).filter(|w| *w == MARK_BYTES).count(), usize::from(after_mark));
        let names: Vec<_> = fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| !n.contains("conflict")), "{names:?}");
        assert_eq!(v.notes[rel].form, after_mark.then_some(NoteForm::Utf8Mark));
    }
}

// spec: DATA-026
#[test]
fn data_026_a_real_change_by_another_program_is_a_conflict_and_both_copies_are_right() {
    for (mine_marked, theirs_marked) in [(true, true), (true, false), (false, true)] {
        let on_disk = |mark: bool, text: &str| if mark { marked(text) } else { text.as_bytes().to_vec() };
        let (mut v, d) = vault_of(&format!("conflict-{mine_marked}-{theirs_marked}"), &[("N.md", on_disk(mine_marked, PROPS))]);
        let rel = Path::new("N.md");
        let text = v.notes[rel].text.clone();
        let theirs = PROPS.replace("status: open", "status: closed");
        fs::write(d.join(rel), on_disk(theirs_marked, &theirs)).unwrap();
        let mine = text.replace("# Body", "# Body mine");
        let Saved::Conflict { copy, theirs: seen } = v.save_checked(crate::git::TreeGuard::shared_test(), rel, &mine, Stamp::of(&text)).unwrap() else { panic!("a real change is a conflict") };
        assert_eq!(seen.as_deref(), Ok(theirs.as_str()), "their text, without the mark");
        assert_eq!(fs::read(d.join(rel)).unwrap(), on_disk(theirs_marked, &theirs), "their version stays as it is, byte for byte");
        // our text in the form of the file that is on the disk (its mark decides): the copy opens as the note would
        assert_eq!(fs::read(d.join(&copy)).unwrap(), on_disk(theirs_marked, &mine), "mine {mine_marked}, theirs {theirs_marked}");
    }
}

// spec: DATA-026
#[test]
fn data_026_a_text_with_two_marks_loses_one_and_gets_one_back_and_a_note_that_is_not_there_takes_the_form_of_the_index() {
    let (mut v, d) = vault_of("two", &[("Two.md", [MARK_BYTES, MARK_BYTES, b"x\n"].concat())]);
    let rel = Path::new("Two.md");
    let text = v.notes[rel].text.clone();
    assert_eq!(text, "\u{feff}x\n");
    // (an edit that is no save: a save would put the dates in a block above the second mark, which is a character of the text)
    assert!(v.edit_note(crate::git::TreeGuard::shared_test(), rel, |t| Some(format!("{t}more\n"))).unwrap());
    assert_eq!(fs::read(d.join(rel)).unwrap(), [MARK_BYTES, MARK_BYTES, b"x\nmore\n"].concat(), "two marks, as they were");
    // the file is gone: the form of the index is the one the new file gets
    fs::remove_file(d.join(rel)).unwrap();
    let text = "plain\n";
    v.set_note_text(rel, text);
    v.notes.get_mut(rel).map(Arc::make_mut).unwrap().form = Some(NoteForm::Utf8Mark);
    assert!(matches!(v.save_checked(crate::git::TreeGuard::shared_test(), rel, text, Stamp::of(text)).unwrap(), Saved::Written(_)));
    assert!(fs::read(d.join(rel)).unwrap().starts_with(MARK_BYTES), "the mark of the index");
}

// spec: DATA-026
#[test]
fn data_026_a_new_note_and_a_template_with_the_mark_do_not_hold_it_in_the_middle_or_above_their_dates() {
    let d = test_dir::TestDir::new("bom-new");
    let mut v = Vault::open(&d).unwrap();
    // the break: in `new_note_text` do not take the mark off: the dates are put in a block above the mark
    let rel = v.create_file(crate::git::TreeGuard::shared_test(), Path::new("A.md"), "\u{feff}---\ntitle: T\n---\nb\n").unwrap();
    let text = fs::read_to_string(d.join(&rel)).unwrap();
    assert!(text.starts_with("---\n") && !text.contains(MARK) && text.contains("title: T\n") && text.contains("created:"), "{text:?}");
    assert_eq!(text.matches("---").count(), 2, "one block: {text:?}");
    // the same for the note that `note_create` makes of a template text
    let made = crate::note_create::create_path(crate::git::TreeGuard::shared_test(), &d, Path::new(""), "B", Some("\u{feff}---\ntitle: T\n---\nb\n")).unwrap();
    assert_eq!(crate::note_props::without_new_dates(&fs::read_to_string(d.join(made)).unwrap()), "---\ntitle: T\n---\nb\n");
}
