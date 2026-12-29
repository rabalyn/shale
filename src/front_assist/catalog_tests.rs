//! What the lists of the properties hold (EDIT-485 to EDIT-490).

use super::catalog::BUILDS;
use super::sources::{Ctx, Keys, Shared, Values};
use crate::search_form::vocab::Vocab;
use crate::tag_assist::{complete, Candidate, Source};
use crate::vault::Vault;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use test_dir::TestDir;

fn vault(tag: &str, notes: &[(&str, &str)]) -> (Vault, TestDir) {
    let d = TestDir::new(&format!("catalog-{tag}"));
    for (rel, text) in notes {
        let path = rel.split('/').fold(d.to_path_buf(), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let v = Vault::open(&d).unwrap();
    (v, d)
}

/// The lists of the note `rel` of `v`, with the address book `People`.
fn lists(v: &Vault, rel: &str) -> (Keys, Values) {
    let shared = Arc::new(Shared::new(crate::app::property_table::ALL));
    shared.set_books(vec!["People".to_string()]);
    shared.set_vocab(Some(Arc::new(Vocab::of(&v.search_snapshot(), &AtomicBool::new(false)).unwrap())));
    let ctx = Ctx { root: v.root.clone(), rel: PathBuf::from(rel), shared };
    (Keys(ctx.clone()), Values(ctx))
}

fn offered(source: &dyn Source, text: &str) -> Vec<Candidate> {
    let Some((start, typed)) = source.query(text, text.len()) else { return Vec::new() };
    source.rank(&typed, &source.load_in(text, start))
}

fn labels(source: &dyn Source, text: &str) -> Vec<String> {
    offered(source, text).into_iter().map(|c| c.label).collect()
}

/// The note after the entry `label` of the list at its end was picked.
fn pick(source: &dyn Source, text: &str, label: &str) -> String {
    let (start, _) = source.query(text, text.len()).expect("the list opens");
    let item = offered(source, text).into_iter().find(|c| c.label == label).unwrap_or_else(|| panic!("{label} is offered in {:?}", labels(source, text)));
    let mut out = text.to_string();
    complete(&mut out, start..text.len(), &item);
    out
}

fn people() -> Vec<(&'static str, &'static str)> {
    vec![
        ("People/Anna.md", "---\nemail: anna@example.org\nrole: chair\n---\n"),
        ("People/Ben.md", "Ben\n"),
        ("People/Crew.md", "---\ntype: group\n---\n"),
        ("Extra/Carl.md", "---\ntype: person\nemail: carl@example.org\n---\n"),
        ("Extra/Ben.md", "---\ntype: contact\n---\n"),
        ("Other.md", "---\nmood: fine\nnote-of: Anna\nreach: dana@example.org\n---\n"),
    ]
}

// spec: EDIT-485, EDIT-486
#[test]
fn edit_486_what_fits_the_note_comes_first_with_its_description() {
    let (v, _d) = vault("names", &people());
    let (keys, _) = lists(&v, "Group.md");
    let shown = offered(&keys, "---\ntype: group\n");
    assert_eq!(shown[0].label, "members", "{:?}", shown.iter().map(|c| &c.label).collect::<Vec<_>>());
    assert_eq!(shown[0].detail, crate::i18n::tr("property-members"));
    assert!(shown.iter().any(|c| c.label == "mood"), "the vault's own names are there");
    assert!(shown.iter().any(|c| c.label == "status"), "and the rest of what Shale reads");
    assert!(shown.iter().all(|c| !["created", "modified", "synced", "color"].contains(&c.label.as_str())), "not what Shale writes itself");
    let position = |label: &str| shown.iter().position(|c| c.label == label).unwrap();
    assert!(position("mood") < position("status"), "the vault's before the rest");
    let (keys, _) = lists(&v, "People/New.md");
    assert!(labels(&keys, "---\n")[..5].contains(&"email".to_string()), "a note of an address book: the contact fields first");
    let (keys, _) = lists(&v, "Meeting.md");
    assert!(labels(&keys, "---\nevent: x\n")[..4].contains(&"attendees".to_string()), "a meeting note");
}

// spec: EDIT-487
#[test]
fn edit_487_the_values_open_at_once_and_enter_waits() {
    let (v, _d) = vault("values", &people());
    let (_, values) = lists(&v, "Group.md");
    assert!(values.enter_waits(), "nothing is marked: Enter and Tab stay the text's");
    let types = offered(&values, "---\ntype: ");
    assert!(["person", "group"].iter().all(|w| types.iter().any(|c| c.label == *w && !c.detail.is_empty())), "{types:?}");
    assert_eq!(labels(&values, "---\nmood: "), ["fine"], "no letter typed");
    assert_eq!(labels(&values, "---\npublish: "), ["true", "false"]);
    assert_eq!(values.query("---\nmood: fine\n", 10), None, "not in front of a word");
    let day = |offset: i64| {
        let (y, m, d) = crate::time::civil_from_days(crate::time::today() + offset);
        format!("{y:04}-{m:02}-{d:02}")
    };
    assert_eq!(&labels(&values, "---\ndue: ")[..2], [day(0), day(1)]);
}

// spec: EDIT-488
#[test]
fn edit_488_members_list_the_people_and_a_pick_writes_an_entry_that_is_read_back() {
    let (v, _d) = vault("people", &people());
    let (_, values) = lists(&v, "Group.md");
    let head = "---\ntype: group\nmembers: ";
    let mut names = labels(&values, head);
    names.sort();
    assert_eq!(names, ["Anna", "Ben", "Ben", "Carl"], "the persons of the address book and the notes that say they are one; no group");
    let first = pick(&values, head, "Anna");
    assert_eq!(first, "---\ntype: group\nmembers: \n  - \"[[Anna]]\"");
    let more = format!("{first}\n  - ");
    assert!(!labels(&values, &more).contains(&"Anna".to_string()), "listed already");
    let two = pick(&values, &more, "Carl");
    assert_eq!(two, format!("{more}\"[[Carl]]\""));
    let read = crate::markdown::front_matter_values(&format!("{two}\n---\n"));
    assert_eq!(read.iter().find(|(k, _)| k == "members").unwrap().1, ["[[Anna]]", "[[Carl]]"], "the reader sees the two entries");
    let bens: Vec<String> = offered(&values, head).into_iter().filter(|c| c.label == "Ben").map(|c| c.insert).collect();
    assert!(bens.iter().any(|i| i.contains("[[People/Ben|Ben]]")) && bens.iter().any(|i| i.contains("[[Extra/Ben|Ben]]")), "two notes of one name are told apart: {bens:?}");
    assert_eq!(pick(&values, "---\nowner: ", "Carl"), "---\nowner: \"[[Carl]]\"", "one person, no list");
}

// spec: EDIT-489
#[test]
fn edit_489_what_the_personal_data_check_holds_back_is_offered_only_where_it_stands() {
    let (v, _d) = vault("private", &people());
    let (_, values) = lists(&v, "New.md");
    assert_eq!(labels(&values, "---\nemail: "), Vec::<String>::new(), "an address of a contact");
    assert_eq!(labels(&values, "---\nreach: "), Vec::<String>::new(), "an address under another name");
    assert_eq!(labels(&values, "---\nnote-of: "), Vec::<String>::new(), "the name of a contact");
    assert_eq!(labels(&values, "---\nrole: "), ["chair"], "an ordinary word");
    assert_eq!(labels(&values, "Mail carl@example.org\n\n---\n"), Vec::<String>::new());
    let text = "---\nsee: carl@example.org\nemail: ";
    assert_eq!(labels(&values, text), ["carl@example.org"], "it stands in this note");
}

// spec: EDIT-490
#[test]
fn edit_490_ten_thousand_notes_are_listed_from_the_vocabulary_without_reading_a_file() {
    let d = TestDir::new("catalog-many");
    std::fs::create_dir_all(d.join("People")).unwrap();
    for i in 0..10_000 {
        std::fs::write(d.join("People").join(format!("P{i}.md")), "---\nrole: chair\n---\n").unwrap();
    }
    let v = Vault::open(&d).unwrap();
    let (_, values) = lists(&v, "Group.md");
    std::fs::remove_dir_all(d.join("People")).unwrap();
    let before = BUILDS.with(std::cell::Cell::get);
    assert_eq!(values.load_in("---\nmembers: ", 13).len(), 10_000, "from the vocabulary alone");
    assert_eq!(BUILDS.with(std::cell::Cell::get) - before, 1);
}
