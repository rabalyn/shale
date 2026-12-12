//! A folder as a book through Typst: its abbreviations, its glossary and its fonts (TYP-007, TYP-008, #815).

use super::book::{export_book, write_book};
use crate::pdf::export::ExportOptions;
use crate::vault::Vault;
use std::path::Path;
use test_dir::TestDir;

fn opts() -> ExportOptions {
    ExportOptions { typst: Some("thesis"), engine: Some(super::test_engine::fresh()), ..ExportOptions::for_note() }
}

// spec: TYP-007
#[test]
fn typ_007_the_abbreviations_of_all_the_chapters_of_a_book_are_one_list_and_the_first_use_is_the_books() {
    let dir = TestDir::new("typst-book-terms");
    let book = dir.path().join("Book");
    std::fs::create_dir_all(&book).unwrap();
    std::fs::write(book.join("Book.md"), "---\ntitle: Terms\nauthor: Ada\n---\n").unwrap();
    std::fs::write(book.join("One.md"), "# One\n\nBefore the block @abbr:ml.\n\n```abbreviations\nml: ML | Machine Learning\n```\n\n```glossary\nentropy: Entropy | A measure of disorder\n```\n").unwrap();
    std::fs::write(book.join("Two.md"), "# Two\n\nAgain @abbr:ml and @gls:entropy and @abbr:nope.\n\n<!-- shale: list-of-abbreviations -->\n\n<!-- shale: list-of-glossary -->\n").unwrap();
    let v = Vault::open(dir.path()).unwrap();
    let w = write_book(&v, Path::new("Book"), &opts(), None).unwrap();
    // defined in the first chapter: the first use of the book is written out, the next chapter has the short form
    assert!(w.source.contains("Before the block Machine Learning (ML).") && w.source.contains("Again ML and Entropy and \\@abbr:nope."), "{}", w.source);
    assert!(w.source.contains("#heading(numbering: none)[List of Abbreviations]") && w.source.contains("[#strong[ML]], [Machine Learning],") && w.source.contains("[#strong[Entropy]], [A measure of disorder],"), "{}", w.source);
    assert!(w.warnings.iter().any(|m| m.contains("@abbr:nope")), "{:?}", w.warnings);
    let made = export_book(&v, Path::new("Book"), &opts(), None).unwrap();
    assert!(made.bytes.starts_with(b"%PDF-"));
}

// spec: EDIT-192
#[test]
fn edit_192_a_malformed_label_in_a_chapter_of_a_typst_book_is_a_warning_naming_the_note() {
    let dir = TestDir::new("typst-book-label");
    let book = dir.path().join("Book");
    std::fs::create_dir_all(&book).unwrap();
    std::fs::write(book.join("Book.md"), "---\ntitle: Labels\nauthor: Ada\n---\n").unwrap();
    std::fs::write(book.join("One.md"), "# One\n\n![[plot.png|A]]{#fig:good}\n").unwrap();
    std::fs::write(book.join("Two.md"), "# Two\n\n![[plot.png]]{#fig: A caption with spaces}\n").unwrap();
    let v = Vault::open(dir.path()).unwrap();
    let w = write_book(&v, Path::new("Book"), &opts(), None).unwrap();
    let hits: Vec<&String> = w.warnings.iter().filter(|m| m.contains("is no label")).collect();
    assert_eq!(hits.len(), 1, "{:?}", w.warnings);
    assert!(hits[0].starts_with("{#fig: A caption with spaces} in the note “Two” is no label"), "{hits:?}");
}

// spec: TYP-008
#[test]
fn typ_008_a_book_has_the_fonts_of_its_top_note_and_a_chapters_own_font_is_a_warning() {
    use crate::fonts::resolve::Values;
    use crate::pdf::export_fonts_tests::{family, Env, FOUR};
    let e = Env::new("typst-book-fonts");
    family(&e.root.join("fonts"), "Test Serif", &FOUR);
    family(&e.root.join("fonts"), "Test Sans", &[(400, false)]);
    let book = e.root.join("Book");
    std::fs::create_dir_all(&book).unwrap();
    std::fs::write(book.join("Book.md"), "---\ntitle: Fonts\nauthor: Ada\nprint-font: Test Serif\n---\n").unwrap();
    std::fs::write(book.join("One.md"), "# One\n\nZplain **Zbold**.\n").unwrap();
    std::fs::write(book.join("Two.md"), "---\nprint-font: Test Sans\n---\n# Two\n\ntext\n").unwrap();
    let v = Vault::open(&e.root).unwrap();
    let options = ExportOptions { typst: Some("thesis"), engine: Some(super::test_engine::fresh()), ..e.opts(Values::default()) };
    let w = write_book(&v, Path::new("Book"), &options, None).unwrap();
    assert!(w.source.contains("#set text(font: (\"Test Serif\", \"Libertinus Serif\"))"), "{}", w.source);
    assert!(w.warnings.iter().any(|m| m.contains("Two") || m.contains("print-font")), "a chapter's own font is said: {:?}", w.warnings);
    let made = export_book(&v, Path::new("Book"), &options, None).unwrap();
    let names = super::compile_tests::base_fonts(&made.bytes);
    assert!(names.iter().any(|n| n.ends_with("TestSerif-700")) && !names.iter().any(|n| n.contains("TestSans")), "{names:?}");
}
