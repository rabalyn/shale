//! What the export dialog tells about the book properties of a note (BOOK-034, BOOK-035) and the reading order that is moved in the
//! dialog (BOOK-037, BOOK-038), without a window.

use crate::pdf::book::{self, Order, Warning};
use crate::vault::Vault;
use std::path::{Path, PathBuf};

fn vault_with(tag: &str, files: &[(&str, &str)]) -> (Vault, test_dir::TestDir) {
    let dir = test_dir::TestDir::with_name(&format!("book-order-{tag}"), "vault");
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

fn titles(plan: &book::Plan) -> Vec<String> {
    plan.lines().iter().map(|l| format!("{}{}", "  ".repeat(l.depth), l.title)).collect()
}

/// The folder of the report of the issue: its top note has the properties of a book but is no folder note.
const THESIS: &[(&str, &str)] =
    &[("T/261213_Abschlussarbeit (HsH).md", "---\nlatex-template: tuda/thesis\nsubtitle: Ein Versuch\norder: [01 Einleitung, 02 Versuch]\n---\nIntro.\n"), ("T/02 Versuch.md", "# Versuch\n"), ("T/01 Einleitung.md", "# Einleitung\n")];

// spec: BOOK-034
#[test]
fn book_034_a_folder_whose_book_properties_sit_in_a_note_that_is_not_the_folder_note_gets_the_warning() {
    let (v, _d) = vault_with("not-folder-note", THESIS);
    let note = PathBuf::from("T").join("261213_Abschlussarbeit (HsH).md");
    let expected = vec![Warning::NotFolderNote { note: note.clone(), name: "261213_Abschlussarbeit (HsH)".into(), keys: vec!["order".into(), "latex-template".into(), "subtitle".into()] }];
    assert_eq!(book::warnings(&v, Path::new("T"), None), expected, "the dialog of the folder");
    assert_eq!(book::warnings(&v, Path::new("T"), Some(&note)), expected, "the dialog of the note");
    let text = expected[0].text();
    assert!(text.contains("“261213_Abschlussarbeit (HsH)” has `order:`, `latex-template:`, `subtitle:` but isn't this folder's note") && text.contains("`folder-note: true`"), "{text}");
    // which note is the folder note does not change: the plan reads no order from it
    let plan = book::plan(&v, Path::new("T")).unwrap();
    assert_eq!(titles(&plan), ["01 Einleitung", "02 Versuch", "Abschlussarbeit (HsH)"].map(String::from), "ordinary chapters by name, the note among them");
    assert!(plan.note.is_none());
    // the other notes have none of it
    assert_eq!(book::warnings(&v, Path::new("T"), Some(&PathBuf::from("T").join("01 Einleitung.md"))), vec![]);
}

// spec: BOOK-034
#[test]
fn book_034_the_line_speaks_of_the_pdf_of_the_whole_folder_and_names_no_property_that_is_not_there() {
    let (v, _d) = vault_with("wording", &[("T/a.md", "---\nsubtitle: Ein Versuch\n---\nx\n"), ("T/b.md", "b\n")]);
    let a = PathBuf::from("T").join("a.md");
    let in_folder = book::warnings(&v, Path::new("T"), None);
    let in_note = book::warnings(&v, Path::new("T"), Some(&a));
    assert_eq!(in_folder, in_note, "the same line in both dialogs");
    let text = in_note[0].text();
    assert_eq!(text, "“a” has `subtitle:` but isn't this folder's note, so a PDF of the whole folder does not read it. Mark it with `folder-note: true` or name it like the folder.");
    assert!(!text.contains("template") && !text.contains("order") && !text.contains("not used"), "{text}");
}

// spec: BOOK-034
#[test]
fn book_034_a_chapter_that_names_its_part_has_no_line_in_a_folder_without_a_folder_note() {
    let (v, _d) = vault_with("part", &[("T/a.md", "a\n"), ("T/z.md", "z\n"), ("T/summary.md", "---\nthesis-part: abstract\n---\nx\n")]);
    assert_eq!(titles(&book::plan(&v, Path::new("T")).unwrap())[0], "summary", "the PDF of the folder reads the part: the abstract comes first");
    assert_eq!(book::warnings(&v, Path::new("T"), None), vec![]);
    assert_eq!(book::warnings(&v, Path::new("T"), Some(&PathBuf::from("T").join("summary.md"))), vec![]);
}

// spec: BOOK-034
#[test]
fn book_034_nothing_is_said_about_the_folder_note_a_chapter_that_names_its_part_or_a_standalone_note_of_the_top_folder() {
    // marked as the folder note: the properties are read
    let (v, _d) = vault_with("marked", &[("T/a.md", "---\nfolder-note: true\norder: [b, c]\nlatex-template: x/thesis\n---\nx\n"), ("T/b.md", "b\n"), ("T/c.md", "c\n")]);
    assert_eq!(book::warnings(&v, Path::new("T"), None), vec![]);
    // a folder note exists: a chapter's `thesis-part:` and template are its own business, but `order:` is not read from it
    let (v, _d) = vault_with("chapter", &[("T/index.md", "x\n"), ("T/abstract.md", "---\nthesis-part: abstract\nlatex-template: x/article\n---\nx\n"), ("T/other.md", "---\norder: [abstract]\n---\nx\n")]);
    let other = PathBuf::from("T").join("other.md");
    assert_eq!(book::warnings(&v, Path::new("T"), None), vec![Warning::NotFolderNote { note: other, name: "other".into(), keys: vec!["order".into()] }]);
    // a note alone in its folder with a template is an ordinary note
    let (v, _d) = vault_with("alone", &[("T/paper.md", "---\nlatex-template: x/article\n---\nx\n")]);
    assert_eq!(book::warnings(&v, Path::new("T"), None), vec![]);
    // the top folder: the dialog of a standalone note says nothing (BOOK-030), the vault's dialog does
    let (v, _d) = vault_with("top", &[("paper.md", "---\nlatex-template: x/article\n---\nx\n"), ("other.md", "o\n")]);
    assert_eq!(book::warnings(&v, Path::new(""), Some(Path::new("paper.md"))), vec![]);
    assert_eq!(book::warnings(&v, Path::new(""), None).len(), 1);
}

// spec: BOOK-035
#[test]
fn book_035_a_bibliography_that_names_a_missing_file_says_which_bib_files_are_there() {
    let (v, _d) = vault_with("bib", &[("T/T.md", "---\nbibliography: refs.bib\n---\nx\n"), ("T/a.md", "a\n"), ("T/literatur.bib", "@book{a, title = {A}}\n"), ("T/anderes.bib", "@book{b, title = {B}}\n")]);
    let top = PathBuf::from("T").join("T.md");
    let got = book::warnings(&v, Path::new("T"), None);
    assert_eq!(got, vec![Warning::MissingBibliography { note: top.clone(), file: "refs.bib".into(), found: vec!["anderes.bib".into(), "literatur.bib".into()] }]);
    assert_eq!(got[0].text(), "The bibliography “refs.bib” is not a file of the vault. The .bib files here: anderes.bib, literatur.bib.");
    assert_eq!(book::warnings(&v, Path::new("T"), Some(&top)), got, "the dialog of the note says it too");
    // no .bib file at all
    let (v, _d) = vault_with("nobib", &[("T/T.md", "---\nbibliography: [[refs.bib]]\n---\nx\n"), ("T/a.md", "a\n")]);
    let got = book::warnings(&v, Path::new("T"), None);
    assert!(matches!(&got[..], [Warning::MissingBibliography { file, found, .. }] if file == "refs.bib" && found.is_empty()), "{got:?}");
    assert!(got[0].text().ends_with("the folder has no .bib file."));
    // the file is there: nothing
    let (v, _d) = vault_with("ok", &[("T/T.md", "---\nbibliography: refs.bib\n---\nx\n"), ("T/a.md", "a\n"), ("T/refs.bib", "@book{a, title = {A}}\n")]);
    assert_eq!(book::warnings(&v, Path::new("T"), None), vec![]);
}

const FOLDERS: &[(&str, &str)] = &[
    ("B/index.md", "---\norder: [a, b, Sub, c]\n---\nx\n"),
    ("B/a.md", "# a\n"),
    ("B/b.md", "# b\n"),
    ("B/c.md", "# c\n"),
    ("B/Sub/Sub.md", "x\n"),
    ("B/Sub/s1.md", "# s1\n"),
    ("B/Sub/s2.md", "# s2\n"),
    ("B/Sub/s3.md", "# s3\n"),
    ("B/Hidden.md", "---\nexport: false\n---\nh\n"),
];

fn order_of(pairs: &[(&str, &[&str])]) -> Order {
    Order(pairs.iter().map(|(d, names)| (PathBuf::from(d), names.iter().map(|n| n.to_string()).collect())).collect())
}

// spec: BOOK-037
#[test]
fn book_037_an_order_that_is_not_saved_takes_the_place_of_the_folder_notes_and_the_plan_reordered_is_the_same() {
    let (v, _d) = vault_with("override", FOLDERS);
    let plan = book::plan(&v, Path::new("B")).unwrap();
    assert_eq!(plan.siblings(Path::new("B")), ["a", "b", "Sub", "c", "Hidden"]);
    assert_eq!(plan.siblings(Path::new("B/Sub")), ["s1", "s2", "s3"]);
    let order = order_of(&[("B", &["Sub", "c", "Hidden", "b", "a"]), ("B/Sub", &["s3", "s1", "s2"])]);
    let ordered = book::plan_ordered(&v, Path::new("B"), false, &order).unwrap();
    assert_eq!(titles(&ordered), ["Sub", "  s3", "  s1", "  s2", "c", "Hidden", "b", "a"]);
    let numbers: Vec<Option<String>> = ordered.lines().iter().map(|l| l.number.clone()).collect();
    assert_eq!(numbers, ["1", "1.1", "1.2", "1.3", "2", "", "3", "4"].map(|n| Some(n.to_string()).filter(|n| !n.is_empty())), "the numbers follow, what is left out keeps its place");
    // the dialog moves the lines of its plan without the vault: the same result
    let mut moved = plan.clone();
    for (dir, names) in &order.0 {
        moved.reorder(dir, names);
    }
    assert_eq!(moved, ordered);
    // another folder keeps what its note says
    let some = order_of(&[("B/Sub", &["s2", "s3", "s1"])]);
    let part = book::plan_ordered(&v, Path::new("B"), false, &some).unwrap();
    assert_eq!(titles(&part), ["a", "b", "Sub", "  s2", "  s3", "  s1", "c", "Hidden"]);
    // the lines say where they are
    let l = &plan.lines()[3];
    assert_eq!((l.parent.as_path(), l.name.as_str()), (Path::new("B/Sub"), "s1"));
    assert_eq!(plan.note_of(Path::new("B")), Some(PathBuf::from("B").join("index.md")));
    assert_eq!(plan.note_of(Path::new("B/Sub")), Some(PathBuf::from("B/Sub").join("Sub.md")));
    assert_eq!(plan.note_of(Path::new("B/Nowhere")), None);
}

// spec: BOOK-037, BOOK-038
#[test]
fn book_038_the_order_the_front_matter_writer_saves_is_the_order_that_the_reading_order_reads_again() {
    let (v, d) = vault_with("saved", FOLDERS);
    let order = order_of(&[("B", &["Sub", "c", "Hidden", "b", "a"])]);
    let want = titles(&book::plan_ordered(&v, Path::new("B"), false, &order).unwrap());
    let names = &order.0[Path::new("B")];
    let path = d.join("B").join("index.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let saved = crate::properties::write(&text, "order", &crate::properties::Value::List(names.clone()));
    assert!(saved.contains("order: [Sub, c, Hidden, b, a]") || saved.contains("- Sub"), "{saved}");
    std::fs::write(&path, saved).unwrap();
    let again = Vault::open(&d).unwrap();
    assert_eq!(titles(&book::plan(&again, Path::new("B")).unwrap()), want);
    // a folder without a folder note: a note made with only `order:` is its folder note, by its name
    let (v, d) = vault_with("created", &[("N/x.md", "# x\n"), ("N/y.md", "# y\n")]);
    assert_eq!(titles(&book::plan(&v, Path::new("N")).unwrap()), ["x", "y"]);
    std::fs::write(d.join("N").join("N.md"), crate::properties::write("", "order", &crate::properties::Value::List(vec!["y".into(), "x".into()]))).unwrap();
    let again = Vault::open(&d).unwrap();
    assert_eq!(titles(&book::plan(&again, Path::new("N")).unwrap()), ["y", "x"]);
}

// spec: BOOK-037
#[test]
fn book_037_the_export_follows_the_order_of_the_options_and_the_numbers_of_its_contents_with_it() {
    use crate::pdf::book_export::export_book;
    use crate::pdf::export::tests::{hex, page_streams};
    use crate::pdf::export::ExportOptions;
    let (v, _d) = vault_with("export", &[("B/index.md", "x\n"), ("B/a.md", "alphaword\n"), ("B/b.md", "bravoword\n"), ("B/c.md", "charlieword\n")]);
    let pages = |opts: &ExportOptions| -> Vec<&'static str> {
        let bytes = export_book(&v, Path::new("B"), opts, None).unwrap();
        let streams = page_streams(&bytes);
        let mut found: Vec<(usize, &'static str)> = ["alphaword", "bravoword", "charlieword"].into_iter().filter_map(|w| streams.iter().position(|s| s.contains(&hex(w))).map(|p| (p, w))).collect();
        found.sort();
        found.into_iter().map(|(_, w)| w).collect()
    };
    assert_eq!(pages(&ExportOptions::for_note()), ["alphaword", "bravoword", "charlieword"]);
    let order = order_of(&[("B", &["c", "a", "b"])]);
    assert_eq!(pages(&ExportOptions { order, ..ExportOptions::for_note() }), ["charlieword", "alphaword", "bravoword"]);
}
