//! The answers: the exact text of the note after each one on each kind (PPL-063), the safe write (PPL-064) and the undo (PPL-068).

use super::answer::*;
use super::{list, notes_of, Entry, What};
use crate::git::{TreeGuard, TreeLock};
use crate::vault::Vault;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

const ANNA: &str = "Book/Anna.md";

fn books() -> Vec<String> {
    vec!["Book".to_string()]
}

fn put(root: &Path, rel: &str, text: &str) {
    let abs = root.join(rel);
    std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
    std::fs::write(abs, text).unwrap();
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap()
}

/// The list of the vault at `root` as it is on disk.
fn listed(root: &Path) -> Vec<Entry> {
    list(root, &books(), &notes_of(&Vault::open(root).unwrap())).entries
}

/// Writes the files directly, as a closed note is written.
struct Disk<'a>(&'a Path);

impl Notes for Disk<'_> {
    fn change(&mut self, _: &TreeGuard, rel: &Path, change: &dyn Fn(&str) -> Option<String>) -> Result<Option<(String, String)>, String> {
        let before = std::fs::read_to_string(self.0.join(rel)).map_err(|e| e.to_string())?;
        let Some(after) = change(&before) else { return Ok(None) };
        std::fs::write(self.0.join(rel), &after).map_err(|e| e.to_string())?;
        Ok(Some((before, after)))
    }
}

fn keep(root: &Path, field: &str, value: &str) -> PathBuf {
    let record = super::store::Record { note: PathBuf::from(ANNA), identities: vec![], field: field.into(), source: "laptop".into(), day: "2026-12-01".into(), kind: super::store::Kind::Field { value: value.into(), against: "x".into() } };
    super::store::add(&TreeLock::default().hold(), root, Path::new("Book"), &record).unwrap().0
}

fn give(root: &Path, entry: &Entry, a: Answer) -> Result<Undo, Refused> {
    answer(&TreeLock::default().hold(), root, Path::new("Book"), &listed(root), entry, a, &mut Disk(root))
}

// spec: PPL-063, PPL-068
#[test]
fn ppl_063_each_answer_to_a_field_gives_the_exact_note_and_its_undo_every_byte() {
    let person = "---\ncity: Kiel\nphones: \"1\"\n---\nText.\n";
    for (field, value, a, want) in [
        ("city", "Bonn", Answer::Take, "---\ncity: Bonn\nphones: \"1\"\n---\nText.\n"),
        ("city", "Bonn", Answer::Keep, person),
        ("phones", "\"2\"", Answer::Take, "---\ncity: Kiel\nphones: \"2\"\n---\nText.\n"),
        ("phones", "\"2\"", Answer::Add, "---\ncity: Kiel\nphones:\n  - \"1\"\n  - \"2\"\n---\nText.\n"),
    ] {
        let dir = TestDir::new("answer-field");
        let root: &Path = &dir;
        put(root, ANNA, person);
        let file = keep(root, field, value);
        let bytes = std::fs::read(root.join(&file)).unwrap();
        let entry = listed(root).remove(0);
        let undone = give(root, &entry, a).unwrap();
        assert_eq!(read(root, ANNA), want, "{field} {a:?}");
        assert!(!root.join(&file).exists() && listed(root).is_empty(), "{field} {a:?}");
        assert!(undo(&TreeLock::default().hold(), root, &undone, &mut Disk(root)).unwrap(), "{field} {a:?}");
        assert_eq!(read(root, ANNA), person, "{field} {a:?}");
        assert_eq!(std::fs::read(root.join(&file)).unwrap(), bytes, "{field} {a:?}");
        assert_eq!(listed(root), [entry], "{field} {a:?}");
    }
}

// spec: PPL-063, PPL-065
#[test]
fn ppl_063_a_value_of_a_source_is_taken_added_or_declined() {
    let person = "---\nemails:\n  - a@example.org\n---\n";
    let source = "---\nown-contact: \"[[Book/Anna]]\"\nsource: ldap\nemail: b@example.org\n---\n";
    let ldap = "Book/Anna ldap.md";
    for (a, want) in [(Answer::Take, "---\nemails: b@example.org\n---\n"), (Answer::Add, "---\nemails:\n  - a@example.org\n  - b@example.org\n---\n"), (Answer::Keep, person)] {
        let dir = TestDir::new("answer-source");
        let root: &Path = &dir;
        put(root, ANNA, person);
        put(root, ldap, source);
        let entry = listed(root).remove(0);
        assert!(matches!(entry.what, What::New { .. }), "{entry:?}");
        let undone = give(root, &entry, a).unwrap();
        assert_eq!(read(root, ANNA), want, "{a:?}");
        assert_eq!(read(root, ldap), source, "{a:?}");
        assert!(listed(root).is_empty(), "{a:?}");
        assert!(undo(&TreeLock::default().hold(), root, &undone, &mut Disk(root)).unwrap(), "{a:?}");
        assert_eq!(read(root, ANNA), person, "{a:?}");
        assert_eq!(listed(root), [entry], "{a:?}");
    }
}

// spec: PPL-063, PPL-045
#[test]
fn ppl_063_each_answer_to_a_group_block_gives_the_exact_note() {
    let block = |lines: &str| format!("# Choir\n\n> [!group] [[Choir]]\n{lines}\nAfter.\n");
    let green = "> - <mark style=\"background: #c6efce;\">[[Ben]] (added 2026-12-14)</mark>\n";
    let gone = "> - ~~[[Cara]]~~ (removed 2026-12-14)\n";
    let note = block(&format!("> - [[Anna]]\n{gone}{green}"));
    let entry_of = |root: &Path, removed: bool| listed(root).into_iter().find(|e| matches!(e.what, What::Removed { .. }) == removed).unwrap();
    for (removed, a, want) in [
        (false, Answer::UpdateList, block("> - [[Anna]]\n> - [[Ben]]\n")),
        (false, Answer::KeepList, block("> - [[Anna]]\n> - [[Cara]]\n> - [[Ben]]\n")),
        (true, Answer::RemoveHere, block(&format!("> - [[Anna]]\n{green}"))),
        (true, Answer::KeepPerson, block(&format!("> - [[Anna]]\n> - [[Cara]]\n{green}"))),
    ] {
        let dir = TestDir::new("answer-block");
        let root: &Path = &dir;
        put(root, "Book/Choir list.md", &note);
        let entry = entry_of(root, removed);
        let undone = give(root, &entry, a).unwrap();
        assert_eq!(read(root, "Book/Choir list.md"), want, "{a:?}");
        assert!(undo(&TreeLock::default().hold(), root, &undone, &mut Disk(root)).unwrap(), "{a:?}");
        assert_eq!(read(root, "Book/Choir list.md"), note, "{a:?}");
    }
}

// spec: PPL-064, PPL-045
#[test]
fn ppl_064_a_line_with_the_persons_own_text_is_never_removed() {
    let note = "> [!group] [[Choir]]\n> - ~~[[Cara]]~~ (removed 2026-12-14) owes me a book\n";
    let dir = TestDir::new("answer-own");
    let root: &Path = &dir;
    put(root, "Book/List.md", note);
    let entries = listed(root);
    let person = entries.iter().find(|e| matches!(e.what, What::Removed { own_text: true, .. })).unwrap();
    assert_eq!(offered(person), [Answer::KeepPerson]);
    assert_eq!(give(root, person, Answer::RemoveHere), Err(Refused::NotOffered));
    let all = entries.iter().find(|e| matches!(e.what, What::Block { .. })).unwrap();
    assert_eq!(give(root, all, Answer::UpdateList), Err(Refused::Changed), "nothing to change");
    assert_eq!(read(root, "Book/List.md"), note);
}

// spec: PPL-064
#[test]
fn ppl_064_a_note_or_a_waiting_value_changed_since_the_list_is_not_written() {
    let dir = TestDir::new("answer-changed");
    let root: &Path = &dir;
    put(root, ANNA, "---\ncity: Kiel\n---\n");
    let file = keep(root, "city", "Bonn");
    let entry = listed(root).remove(0);
    put(root, ANNA, "---\ncity: Ulm\n---\n");
    assert_eq!(give(root, &entry, Answer::Take), Err(Refused::Changed));
    assert_eq!(give(root, &entry, Answer::Keep), Err(Refused::Changed));
    assert_eq!(read(root, ANNA), "---\ncity: Ulm\n---\n");
    // the list is old: the file changed after it was drawn
    let entry = listed(root).remove(0);
    let old = listed(root);
    let text = read(root, file.to_str().unwrap()).replace("Bonn", "Bern");
    put(root, file.to_str().unwrap(), &text);
    let out = answer(&TreeLock::default().hold(), root, Path::new("Book"), &old, &entry, Answer::Take, &mut Disk(root));
    assert_eq!(out, Err(Refused::Changed));
    assert_eq!(read(root, ANNA), "---\ncity: Ulm\n---\n");
    assert!(root.join(&file).exists());
}

/// A writer whose write does not reach the disk, as a buffer that could not be saved.
struct Lost<'a>(&'a Path);

impl Notes for Lost<'_> {
    fn change(&mut self, _: &TreeGuard, rel: &Path, change: &dyn Fn(&str) -> Option<String>) -> Result<Option<(String, String)>, String> {
        let before = std::fs::read_to_string(self.0.join(rel)).map_err(|e| e.to_string())?;
        Ok(change(&before).map(|after| (before, after)))
    }
}

// spec: PPL-064
#[test]
fn ppl_064_a_value_that_is_not_on_disk_keeps_its_waiting_file_and_a_crash_after_the_write_leaves_no_question() {
    let dir = TestDir::new("answer-lost");
    let root: &Path = &dir;
    put(root, ANNA, "---\ncity: Kiel\n---\n");
    let file = keep(root, "city", "Bonn");
    let entry = listed(root).remove(0);
    let out = answer(&TreeLock::default().hold(), root, Path::new("Book"), &listed(root), &entry, Answer::Take, &mut Lost(root));
    assert!(matches!(out, Err(Refused::Write(_))), "{out:?}");
    assert!(root.join(&file).exists());
    // the crash between the two writes: the note holds the value, the file is still there
    put(root, ANNA, "---\ncity: Bonn\n---\n");
    assert!(listed(root).is_empty());
}

// spec: PPL-068
#[test]
fn ppl_068_an_undo_after_a_later_edit_keeps_the_edit_and_brings_the_question_back() {
    let dir = TestDir::new("answer-undo-edit");
    let root: &Path = &dir;
    put(root, ANNA, "---\ncity: Kiel\n---\n");
    let file = keep(root, "city", "Bonn");
    let entry = listed(root).remove(0);
    let undone = give(root, &entry, Answer::Take).unwrap();
    let edited = "---\ncity: Bonn\n---\nMore.\n";
    put(root, ANNA, edited);
    assert!(!undo(&TreeLock::default().hold(), root, &undone, &mut Disk(root)).unwrap());
    assert_eq!(read(root, ANNA), edited);
    assert!(root.join(&file).exists(), "the value waits again");
}

// spec: PPL-064
#[test]
fn ppl_064_a_field_written_in_a_form_that_shale_leaves_alone_is_not_changed() {
    let dir = TestDir::new("answer-form");
    let root: &Path = &dir;
    let note = "---\ncity: Kiel # mine\n---\n";
    put(root, ANNA, note);
    let file = keep(root, "city", "Bonn");
    let entry = listed(root).remove(0);
    // (only "Keep" is offered for such a field, so nothing writes into it)
    assert_eq!(give(root, &entry, Answer::Take), Err(Refused::NotOffered));
    assert_eq!(read(root, ANNA), note);
    assert!(root.join(&file).exists());
}

/// Counts the writes; a note named in `fails` cannot be written.
struct Counted<'a> {
    disk: Disk<'a>,
    writes: Vec<PathBuf>,
    fails: &'a str,
}

impl Notes for Counted<'_> {
    fn change(&mut self, tree: &TreeGuard, rel: &Path, change: &dyn Fn(&str) -> Option<String>) -> Result<Option<(String, String)>, String> {
        if rel == Path::new(self.fails) {
            return Err("refused".into());
        }
        self.writes.push(rel.to_path_buf());
        self.disk.change(tree, rel, change)
    }
}

// spec: PPL-068
#[test]
fn ppl_068_an_undo_tried_again_accepts_a_note_that_is_as_before_already() {
    let dir = TestDir::new("answer-undo-twice");
    let root: &Path = &dir;
    put(root, ANNA, "---\ncity: Kiel\n---\n");
    let file = keep(root, "city", "Bonn");
    let entry = listed(root).remove(0);
    let undone = give(root, &entry, Answer::Take).unwrap();
    for _ in 0..2 {
        assert!(undo(&TreeLock::default().hold(), root, &undone, &mut Disk(root)).unwrap());
        assert_eq!(read(root, ANNA), "---\ncity: Kiel\n---\n");
        assert!(root.join(&file).exists());
    }
}

// spec: PPL-064, NAV-084
#[test]
fn ppl_064_two_values_of_one_field_are_not_both_taken() {
    let dir = TestDir::new("answer-twice");
    let root: &Path = &dir;
    put(root, ANNA, "---\ncity: Kiel\n---\n");
    keep(root, "city", "Bonn");
    keep(root, "city", "Ulm");
    let all = listed(root);
    assert_eq!(all.len(), 2);
    let done = answer_all(&TreeLock::default().hold(), root, &books(), &all, &all, Answer::Take, &mut Disk(root));
    assert_eq!(done.refused.iter().map(|(_, why)| why.clone()).collect::<Vec<_>>(), [Refused::Another]);
    assert_eq!(listed(root).len(), 1, "the value that was not taken still waits");
}

// spec: NAV-084
#[test]
fn nav_084_ten_answers_of_three_notes_write_each_note_once_and_a_failing_note_keeps_its_rows() {
    for fails in ["", "Book/C.md"] {
        let dir = TestDir::new("answer-many");
        let root: &Path = &dir;
        for (note, fields) in [("Book/A.md", 4), ("Book/B.md", 3), ("Book/C.md", 3)] {
            put(root, note, "---\ntype: person\n---\n");
            for i in 0..fields {
                let record = super::store::Record {
                    note: PathBuf::from(note),
                    identities: vec![],
                    field: format!("f{i}"),
                    source: "laptop".into(),
                    day: "2026-12-01".into(),
                    kind: super::store::Kind::Field { value: "v".into(), against: "x".into() },
                };
                super::store::add(&TreeLock::default().hold(), root, Path::new("Book"), &record).unwrap();
            }
        }
        let all = listed(root);
        assert_eq!(all.len(), 10);
        let mut notes = Counted { disk: Disk(root), writes: vec![], fails };
        let done = answer_all(&TreeLock::default().hold(), root, &books(), &all, &all, Answer::Take, &mut notes);
        let good = if fails.is_empty() { 3 } else { 2 };
        assert_eq!((notes.writes.len(), done.done.len()), (good, good), "{fails}");
        assert_eq!(done.refused.len(), if fails.is_empty() { 0 } else { 3 }, "{fails}");
        assert_eq!(listed(root).len(), if fails.is_empty() { 0 } else { 3 }, "{fails}");
    }
}

// spec: PPL-063, EDIT-478
#[test]
fn edit_478_adding_a_value_to_a_row_of_links_keeps_each_link_whole() {
    let dir = TestDir::new("answer-links");
    let root: &Path = &dir;
    put(root, ANNA, "---\nphones: [[Ben]], [[Carl]]\n---\nText.\n");
    keep(root, "phones", "\"2\"");
    let entry = listed(root).remove(0);
    give(root, &entry, Answer::Add).unwrap();
    assert_eq!(read(root, ANNA), "---\nphones: [\"[[Ben]]\", \"[[Carl]]\", \"2\"]\n---\nText.\n");
}

// spec: PPL-075, PPL-076
#[test]
fn ppl_076_a_row_answers_its_own_block_and_only_added_people_take_one_button() {
    let green = |name: &str| format!("> - <mark style=\"background: #c6efce;\">[[{name}]] (added 2026-12-14)</mark>\n");
    let note = format!("> [!group] [[Choir]]\n{}\ntext\n\n> [!group] [[Choir]]\n{}", green("Anna"), green("Ben"));
    let dir = TestDir::new("answer-two-blocks");
    let root: &Path = &dir;
    put(root, "Book/List.md", &note);
    let entries = listed(root);
    let nth: Vec<_> = entries
        .iter()
        .map(|e| match &e.what {
            What::Block { nth, .. } => *nth,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(nth, [Some((1, 2)), Some((2, 2))]);
    assert_eq!(offered(&entries[1]), [Answer::KeepList]);
    assert_eq!(label(&entries[1], Answer::KeepList), crate::i18n::tr("waiting-marks-ok"));
    assert_eq!(give(root, &entries[1], Answer::UpdateList), Err(Refused::NotOffered));
    give(root, &entries[1], Answer::KeepList).unwrap();
    assert_eq!(read(root, "Book/List.md"), note.replace(&green("Ben"), "> - [[Ben]]\n"));
}

// spec: PPL-075
#[test]
fn ppl_075_the_mark_of_an_added_person_says_why_it_is_there() {
    let line = "> - <mark style=\"background: #c6efce;\">[[Ben]] (added 2026-12-14)</mark> and more";
    let text = format!("> [!group] [[Choir]]\n{line}\n");
    let at = |s: &str| text.find(s).unwrap();
    let tip = crate::i18n::tr_args("group-added-tip", &[("group", "Choir"), ("date", "2026-12-14")]);
    assert_eq!(crate::people::groups::added_tip(&text, at("Ben")), Some(tip));
    assert_eq!(crate::people::groups::added_tip(&text, at("and more")), None);
    assert_eq!(crate::people::groups::added_tip(&text, at("[!group]")), None);
}

// spec: PPL-064, PPL-076
#[test]
fn ppl_076_a_row_listed_before_the_blocks_changed_takes_no_line_of_another_block() {
    let block = "> [!group] [[Choir]]\n> - ~~[[Cara]]~~ (removed 2026-12-14)\n";
    let dir = TestDir::new("answer-moved");
    let root: &Path = &dir;
    put(root, "Book/List.md", block);
    let old = listed(root);
    let row = old.iter().find(|e| matches!(e.what, What::Block { .. })).unwrap();
    // the same group inserted above, while the list on screen is the old one
    let now = format!("> [!group] [[Choir]]\n> - ~~[[Dana]]~~ (removed 2026-12-15)\n\n{block}");
    put(root, "Book/List.md", &now);
    let answered = answer(&TreeLock::default().hold(), root, Path::new("Book"), &old, row, Answer::UpdateList, &mut Disk(root));
    assert_eq!(answered, Err(Refused::Changed));
    assert_eq!(read(root, "Book/List.md"), now);
}
