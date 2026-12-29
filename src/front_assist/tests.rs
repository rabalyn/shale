//! The lists of the front matter without a window (EDIT-310 to EDIT-314, #1295): where they open, what each value source lists, and what a
//! pick writes.

use super::context::{typing_at, Spot, Typing};
use super::known::fixed_values;
use super::sources::{Ctx, Keys, Shared, Values};
use crate::search_form::vocab::Vocab;
use crate::tag_assist::{complete, Candidate, Source};
use crate::vault::Vault;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use test_dir::TestDir;

/// A kind with two fields: `type` lists choices, `author` does not.
const KIND: &str = "name = \"Thesis\"\nmapping = \"book\"\nclass = \"my\"\n\n[[fields]]\nkey = \"degree\"\nlabel = \"Degree\"\ncommand = \"Degree\"\nchoices = [\"BA\", \"MA\"]\n\n[[fields]]\nkey = \"supervisor\"\nlabel = \"Supervisor\"\ncommand = \"Supervisor\"\n";
const SET: &str = "name = \"My set\"\nversion = \"1.0\"\nimported_at = \"2026-12-14\"\n\n[source]\nkind = \"local\"\npath = \"set.zip\"\n";

fn write(dir: &Path, rel: &str, text: &str) {
    let path = rel.split('/').fold(dir.to_path_buf(), |p, part| p.join(part));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    crate::fsutil::write_atomic(&path, text.as_bytes()).unwrap();
}

/// A vault: notes with properties, a book folder, two `.bib` files and a LaTeX template set.
fn vault(tag: &str) -> (Vault, TestDir) {
    let d = TestDir::new(&format!("front-{tag}"));
    write(&d, "a.md", "---\nstatus: draft\npriority: 1\n---\n");
    write(&d, "b.md", "---\nstatus: draft\nstatus_note: x\n---\n");
    write(&d, "c.md", "---\nstatus: done\ncreated: 2026-01-01\nauthor: Ada\n---\n");
    write(&d, "q.md", "---\nsubtitle: \"Part: one\"\nplain: yes\n---\n");
    write(&d, "refs.bib", "@book{a, title = {A}}\n");
    write(&d, "book/index.md", "---\ntitle: Book\n---\n");
    write(&d, "book/Intro.md", "# Intro\n");
    write(&d, "book/Method.md", "# Method\n");
    write(&d, "book/2 Lists.md", "# Lists\n");
    write(&d, "book/10 Tables.md", "# Tables\n");
    write(&d, "book/README.md", "# Read me\n");
    write(&d, "book/sub/Deep.md", "# Deep\n");
    write(&d, "book/_hidden/Secret.md", "# Secret\n");
    write(&d, "book/.git/x.md", "# x\n");
    write(&d, "book/pic.png", "x");
    write(&d, "book/own.bib", "@book{b, title = {B}}\n");
    write(&d, "templates/tex/mine/set.toml", SET);
    write(&d, "templates/tex/mine/tex/my.cls", "\\ProvidesClass{my}");
    write(&d, "templates/tex/mine/kinds/thesis.toml", KIND);
    write(&d, "templates/tex/mine/kinds/note.toml", "name = \"Short note\"\nmapping = \"article\"\nclass = \"my\"\n");
    let v = Vault::open(&d).unwrap();
    (v, d)
}

/// The lists of the note `rel` of `v`, with the vocabulary of the vault in.
fn lists(v: &Vault, rel: &str) -> (Keys, Values) {
    let shared = Arc::new(Shared::new(crate::app::property_table::ALL));
    shared.set_vocab(Some(Arc::new(Vocab::of(&v.search_snapshot(), &AtomicBool::new(false)).unwrap())));
    let ctx = Ctx { root: v.root.clone(), rel: PathBuf::from(rel), shared };
    (Keys(ctx.clone()), Values(ctx))
}

/// The entries of `source` for the name typed at the end of `text`, as the list shows them (label and detail).
fn listed(source: &dyn Source, text: &str) -> Vec<(String, String)> {
    let (start, typed) = source.query(text, text.len()).expect("the list opens");
    let all = source.load_in(text, start);
    source.rank(&typed, &all).into_iter().map(|c| (c.label, c.detail)).collect()
}

fn labels(source: &dyn Source, text: &str) -> Vec<String> {
    listed(source, text).into_iter().map(|(l, _)| l).collect()
}

/// Pick the entry `label` for the name typed at the end of `text`: the text.
fn pick(source: &dyn Source, text: &str, label: &str) -> String {
    let (start, typed) = source.query(text, text.len()).expect("the list opens");
    let all = source.load_in(text, start);
    let item: Candidate = source.rank(&typed, &all).into_iter().find(|c| c.label == label).unwrap_or_else(|| panic!("{label} is not listed"));
    let mut out = text.to_string();
    complete(&mut out, start..text.len(), &item);
    out
}

fn at(text: &str) -> Option<Typing> {
    typing_at(text, text.len())
}

// spec: EDIT-310
#[test]
fn edit_310_the_cursor_is_found_in_a_name_a_value_a_flow_list_and_a_list_item() {
    assert_eq!(at("---\nor"), Some(Typing { start: 4, typed: "or".into(), spot: Spot::Key }));
    assert_eq!(at("---\nstatus: x\n"), Some(Typing { start: 14, typed: String::new(), spot: Spot::Key }), "an empty line is a place for a name");
    assert_eq!(at("---\norder: "), Some(Typing { start: 11, typed: String::new(), spot: Spot::Value("order".into()) }));
    assert_eq!(at("---\norder: [").map(|t| (t.start, t.typed)), Some((12, String::new())));
    assert_eq!(at("---\norder: [a, In").map(|t| (t.start, t.typed)), Some((15, "In".into())));
    assert_eq!(at("---\norder: [a,In").map(|t| (t.start, t.typed)), Some((14, "In".into())));
    assert_eq!(at("---\norder:\n  - a\n  - In"), Some(Typing { start: 21, typed: "In".into(), spot: Spot::Value("order".into()) }));
    assert_eq!(at("---\nOrder: ").map(|t| t.spot), Some(Spot::Value("order".into())), "the name in lower case, as the reader of the front matter has it");
    assert_eq!(at("---\nauthor: Ada Lo").map(|t| t.typed), Some("Ada Lo".into()), "a value with a space");
    assert_eq!(at("---\norder: [a]"), None, "a closed list");
    assert_eq!(at("---\nauthor: \"Ad"), None, "a quoted value");
    assert_eq!(at("---\nauthor: Ada # who"), None, "a comment");
    assert_eq!(at("---\ntemplate:\n  kind: ins"), None, "the template block has its own help (EDIT-297)");
    assert_eq!(at("---\ntemplate:\n  kind:\n    - ins"), None);
    assert_eq!(at("---\ntitle: x\n---\nor"), None, "the body");
    assert_eq!(at("---\norder:x"), None, "no space after the colon");
    assert_eq!(at("or"), None, "no front matter");
}

// spec: EDIT-310
#[test]
fn edit_310_no_list_opens_while_the_cursor_is_inside_what_is_written_already() {
    let (v, _d) = vault("inside");
    let (keys, values) = lists(&v, "Note.md");
    let text = "---\nmodified: 2026-11-16\nstatus: open\nauthors: [Anna, Ben]\n---\n";
    let after = |word: &str| text.find(word).expect("in the note") + word.len();
    assert_eq!(keys.query(text, after("\nm")), None, "a click into a written name");
    assert_eq!(values.query(text, after("status: op")), None, "a click into a written value");
    assert!(values.query(text, after("status: open")).is_some(), "at the end of the value");
    assert!(values.query(text, after("[Anna")).is_some(), "at the end of a word of a flow list");
}

// spec: EDIT-310
#[test]
fn edit_310_nothing_is_suggested_outside_the_front_matter() {
    let (v, _d) = vault("outside");
    let (keys, values) = lists(&v, "book/index.md");
    for text in ["order: [", "or", "# Title\n\norder: [", "---\ntitle: x\n---\norder: [", "---\ntitle: x\n---\nlat", "text\n---\nstatus: dr", "```\n---\nor", "# Title\n", "---\ntitle: x\n---\n"] {
        assert_eq!(keys.query(text, text.len()), None, "{text:?}");
        assert_eq!(values.query(text, text.len()), None, "{text:?}");
    }
    assert!(keys.query("---\nor", 6).is_some() && values.query("---\norder: [", 12).is_some(), "the same words in the front matter open the lists");
}

// spec: EDIT-310
#[test]
fn edit_310_the_names_are_the_vaults_most_used_first_then_the_book_keys_and_not_the_ones_the_note_has() {
    let (v, _d) = vault("names");
    let (keys, _) = lists(&v, "a.md");
    let all = keys.load_in("---\ntitle: x\n", 0);
    let names: Vec<&str> = all.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(&names[..2], ["status", "author"], "most used first: status (3 notes), then the ones of one note by name");
    assert!(names.iter().position(|n| *n == "author").unwrap() < names.iter().position(|n| *n == "priority").unwrap());
    assert!(!names.contains(&"created"), "a time stamp is no property to add");
    assert!(!names.contains(&"title"), "the note has it");
    assert_eq!(names.iter().filter(|n| **n == "status").count(), 1);
    for book in &["order", "latex-template", "bibliography", "folder-note", "export"] {
        assert!(names.contains(book), "{book} is a book key");
    }
    assert!(names.iter().position(|n| *n == "status_note").unwrap() < names.iter().position(|n| *n == "order").unwrap(), "the vault's own before the book keys");
    // what is typed picks, and the pick writes the name with its colon
    assert_eq!(labels(&keys, "---\nlatex"), ["latex-template"]);
    assert_eq!(pick(&keys, "---\nlatex", "latex-template"), "---\nlatex-template: ");
    assert_eq!(labels(&keys, "---\nstat"), ["status", "status_note", "start"]);
    assert!(labels(&keys, "---\ntags: [a]\nthesis-p").contains(&"thesis-part".to_string()));
    // without the vocabulary nothing is listed yet (the list opens when it has come)
    let wait = Keys(Ctx { root: v.root.clone(), rel: "a.md".into(), shared: Arc::new(Shared::default()) });
    assert!(wait.load_in("---\n", 0).is_empty());
}

// spec: EDIT-311
#[test]
fn edit_311_order_lists_the_notes_and_folders_of_this_folder_that_it_does_not_list_yet() {
    let (v, _d) = vault("order");
    let (_, values) = lists(&v, "book/index.md");
    let all = ["2 Lists", "10 Tables", "Intro", "Method", "sub"];
    assert_eq!(labels(&values, "---\norder: ["), all, "natural order; no hidden folder, no folder note, no picture, not the note itself");
    assert_eq!(labels(&values, "---\norder: [Intro, "), ["2 Lists", "10 Tables", "Method", "sub"], "listed ones are left out");
    assert_eq!(labels(&values, "---\norder:\n  - Method\n  - Intro\n  - "), ["2 Lists", "10 Tables", "sub"], "in a list of its own");
    assert_eq!(labels(&values, "---\norder: [2 Lists, 10 Tables, Intro, Method, sub, "), Vec::<String>::new());
    assert_eq!(labels(&values, "---\norder: Me"), ["Method"]);
    assert_eq!(pick(&values, "---\norder: [Intro, Me", "Method"), "---\norder: [Intro, Method");
    // the top of the vault: no `exports` and `templates`
    write(v.root.as_path(), "exports/x.md", "x");
    write(v.root.as_path(), "Top.md", "x");
    let (_, top) = lists(&v, "a.md");
    let names = labels(&top, "---\norder: [");
    assert!(names.contains(&"book".to_string()) && names.contains(&"Top".to_string()) && !names.contains(&"a".to_string()), "{names:?}");
    assert!(!names.contains(&"exports".to_string()) && !names.contains(&"templates".to_string()), "{names:?}");
}

// spec: EDIT-311
#[test]
fn edit_311_latex_template_lists_the_set_and_kind_pairs_with_the_name_of_the_kind() {
    let (v, _d) = vault("pairs");
    let (_, values) = lists(&v, "book/index.md");
    assert_eq!(listed(&values, "---\nlatex-template: "), [("mine/note".to_string(), "Short note".to_string()), ("mine/thesis".to_string(), "Thesis".to_string())]);
    assert_eq!(pick(&values, "---\nlatex-template: min", "mine/thesis"), "---\nlatex-template: mine/thesis");
    assert_eq!(labels(&values, "---\nlatex-template: mine/th"), ["mine/thesis"]);
}

// spec: EDIT-312
#[test]
fn edit_312_bibliography_lists_the_bib_files_of_the_vault_this_folders_first() {
    let (v, _d) = vault("bib");
    let (_, values) = lists(&v, "book/index.md");
    assert_eq!(labels(&values, "---\nbibliography: "), [Path::new("book").join("own.bib"), PathBuf::from("refs.bib")].map(|p| crate::vault::rel_to_string(&p)), "this folder's file first");
    let (_, top) = lists(&v, "a.md");
    assert_eq!(labels(&top, "---\nbibliography: ")[0], "refs.bib", "the top folder's file first for a note there");
    assert_eq!(pick(&values, "---\nbibliography: re", "refs.bib"), "---\nbibliography: refs.bib");
}

// spec: EDIT-313
#[test]
fn edit_313_with_a_template_set_the_keys_are_the_fields_of_its_kind_with_the_label_and_a_field_lists_its_choices() {
    let (v, _d) = vault("fields");
    let (keys, values) = lists(&v, "book/index.md");
    let text = "---\nlatex-template: mine/thesis\nsuper";
    assert_eq!(listed(&keys, text), [("supervisor".to_string(), "Supervisor".to_string())], "the label of the manifest is the hint");
    assert_eq!(labels(&keys, "---\nlatex-template: mine/thesis\ndegr"), ["degree"]);
    assert_eq!(keys.load_in(text, 0)[0].label, "degree", "the fields come before the vault's properties");
    assert!(!labels(&keys, "---\nlatex-template: mine/note\nsuperv").contains(&"supervisor".to_string()), "another kind has other fields");
    assert!(!labels(&keys, "---\nlatex-template: nope/thesis\ndegr").contains(&"degree".to_string()), "no such set");
    assert!(!labels(&keys, "---\nlatex-template: ../thesis\ndegr").contains(&"degree".to_string()), "no path out of the sets");
    // the choices of a field: all of them when nothing is typed
    assert_eq!(labels(&values, "---\nlatex-template: mine/thesis\ndegree: "), ["BA", "MA"]);
    assert_eq!(pick(&values, "---\nlatex-template: mine/thesis\ndegree: M", "MA"), "---\nlatex-template: mine/thesis\ndegree: MA");
    assert_eq!(labels(&values, "---\nlatex-template: mine/thesis\nsupervisor: Ad"), Vec::<String>::new(), "a field without choices lists what the vault has: nothing here");
    let empty = "---\nlatex-template: mine/thesis\nsupervisor: ";
    assert!(labels(&values, empty).is_empty(), "a field without choices lists what the vault has: nothing here");
}

// spec: EDIT-314
#[test]
fn edit_314_a_known_property_lists_its_known_values_and_tags_are_left_to_the_tag_list() {
    let (v, _d) = vault("known");
    let (_, values) = lists(&v, "book/index.md");
    assert_eq!(labels(&values, "---\ncitation-style: "), ["numeric", "authoryear", "alphabetic", "ieee", "apa"]);
    assert_eq!(labels(&values, "---\nlanguage: "), ["en", "de"]);
    assert_eq!(labels(&values, "---\nfloat-numbering: [c"), ["chapter", "continuous"]);
    assert_eq!(labels(&values, "---\nthesis-part: "), ["abstract", "declaration", "preface", "appendix"]);
    assert_eq!(labels(&values, "---\nexport: "), ["true", "false"]);
    assert_eq!(values.query("---\ntags: [a, ", 14), None, "tags are the tag list's (EDIT-120)");
    assert_eq!(values.query("---\ntags:\n  - a", 16), None);
    assert_eq!(pick(&values, "---\nlanguage: d", "de"), "---\nlanguage: de");
}

// spec: EDIT-314
#[test]
fn edit_314_any_other_property_lists_the_values_other_notes_have_most_used_first() {
    let (v, _d) = vault("vault");
    let (_, values) = lists(&v, "book/index.md");
    let all: Vec<String> = values.load_in("---\nstatus: d", 12).into_iter().map(|c| c.label).collect();
    assert_eq!(all, ["todo", "doing", "done", "draft"], "the words of the boards first, then what the other notes have");
    assert_eq!(labels(&values, "---\nstatus: dr"), ["draft"]);
    assert_eq!(labels(&values, "---\nstatus: [x, dra"), ["draft"]);
    assert_eq!(labels(&values, "---\nstatus:\n  - dr"), ["draft"]);
    assert_eq!(pick(&values, "---\nstatus: dra", "draft"), "---\nstatus: draft");
    assert!(labels(&values, "---\ncreated: 2").is_empty(), "a time stamp has no values listed");
    assert!(labels(&values, "---\nnothing: x").is_empty());
}

// spec: EDIT-314
#[test]
fn edit_314_a_value_that_yaml_would_read_otherwise_is_written_in_quotes() {
    let (v, _d) = vault("quote");
    let (_, values) = lists(&v, "a.md");
    assert_eq!(pick(&values, "---\nsubtitle: Pa", "Part: one"), "---\nsubtitle: \"Part: one\"");
    assert_eq!(pick(&values, "---\nplain: ye", "yes"), "---\nplain: yes");
}

// spec: EDIT-310, EDIT-314
#[test]
fn edit_314_the_known_words_are_the_words_the_readers_know() {
    for style in fixed_values("citation-style").unwrap() {
        assert!(crate::bibliography::format::Style::named(&style).is_some(), "{style}");
    }
    for part in fixed_values("thesis-part").unwrap() {
        assert!(crate::markdown::labels::Part::named(&part).is_some(), "{part}");
    }
    for lang in fixed_values("language").unwrap() {
        let text = format!("---\nlanguage: {lang}\n---\n");
        assert_eq!(crate::thesis::Lang::property(&text).map(|l| l.locale()), Some(if lang == "de" { "de-DE" } else { "en-US" }));
    }
    for word in fixed_values("float-numbering").unwrap() {
        assert!(["chapter", "continuous"].contains(&word.as_str()));
    }
    assert!(fixed_values("status").is_none() && fixed_values("order").is_none());
}

// spec: EDIT-310
#[test]
fn edit_310_an_empty_line_lists_every_name_with_no_letter_typed_and_the_note_s_own_are_left_out() {
    let (v, _d) = vault("empty-line");
    let (keys, values) = lists(&v, "a.md");
    let text = "---\ntitle: x\n";
    assert_eq!(keys.query(text, text.len()), Some((text.len(), String::new())), "the list opens at once");
    assert_eq!(values.query(text, text.len()), None);
    let shown = labels(&keys, text);
    assert_eq!(shown.len(), keys.load_in(text, text.len()).len(), "all of them, none cut: the list scrolls");
    assert!(shown.len() > 10, "more names than the ten of a list of values: {shown:?}");
    assert_eq!(&shown[..2], ["status", "author"], "the vault's, most used first");
    for name in ["priority", "order", "latex-template", "bibliography"] {
        assert!(shown.contains(&name.to_string()), "{name}");
    }
    assert!(!shown.contains(&"title".to_string()), "the note has it");
    // not in front of a word that is written already, and not at the closing line
    assert_eq!(keys.query("---\ntitle: x\n---\n", 14), None, "the closing line");
    assert_eq!(keys.query("---\ntitle: x\n", 4), None, "a line that has its name");
    assert_eq!(keys.query("---\n\ntitle: x\n", 4).map(|q| q.0), Some(4), "an empty line above one");
    // a pick of a name writes it with its colon
    assert_eq!(pick(&keys, "---\n", "order"), "---\norder: ");
}

// spec: EDIT-310
#[test]
fn edit_310_typing_filters_the_names_fuzzily_best_first() {
    let (v, _d) = vault("fuzzy");
    let (keys, _) = lists(&v, "a.md");
    assert!(labels(&keys, "---\nltp").contains(&"latex-template".to_string()), "the letters in order");
    assert_eq!(labels(&keys, "---\nstat")[0], "status", "a prefix before a match inside a name");
    assert_eq!(labels(&keys, "---\ntexpl")[0], "latex-template");
    assert!(labels(&keys, "---\nzzzz").is_empty());
}

// spec: EDIT-310, EDIT-313
#[test]
fn edit_313_an_empty_line_lists_the_fields_of_the_kind_first() {
    let (v, _d) = vault("empty-fields");
    let (keys, _) = lists(&v, "book/index.md");
    let shown = labels(&keys, "---\nlatex-template: mine/thesis\n");
    assert_eq!(&shown[..2], ["degree", "supervisor"]);
}
