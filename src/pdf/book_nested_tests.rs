//! A folder that is a book of its own inside a book (BOOK-026, #748), and the bibliography a book
//! finds by itself (BOOK-027): left out by default, a part of its own with its own bibliography,
//! front matter and appendix when the export includes it.

use crate::pdf::book::{self, Nested};
use crate::pdf::export::ExportOptions;
use crate::vault::Vault;
use std::path::Path;

const OUTER_BIB: &str = "@book{c, author = {Zimmer, Cora}, title = {Gamma}, date = {2022}, publisher = {R}}\n";

/// A guide with a thesis folder inside it: the guide has a bibliography of its own, so has the thesis.
fn guide(tag: &str, thesis_note: &str) -> (Vault, test_dir::TestDir) {
    let files = [
        ("Guide/index.md", "---\ntitle: The Guide\norder: [Intro, Thesis, Zebra]\nbibliography: outer.bib\n---\nGuide words.\n"),
        ("Guide/Intro.md", "# Intro\n\nGuide chapter cites [@c].\n"),
        ("Guide/Zebra.md", "# Zebra\n\nAfter the thesis.\n"),
        ("Guide/outer.bib", OUTER_BIB),
        ("Guide/Thesis/Thesis.md", thesis_note),
        ("Guide/Thesis/Abstract.md", "---\nthesis-part: abstract\n---\nNested abstract text.\n"),
        ("Guide/Thesis/Chapter.md", "# Chapter\n\nNested cites [@a].\n"),
        ("Guide/Thesis/Extra.md", "---\nthesis-part: appendix\n---\n# Extra\n\nNested appendix text.\n"),
        ("Guide/Thesis/refs.bib", crate::pdf::thesis_tests::BIB),
    ];
    let dir = test_dir::TestDir::with_name(&format!("book-nested-{tag}"), "vault");
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

const THESIS: &str = "---\ntitle: The Thesis\nbibliography: refs.bib\n---\nThesis words.\n";

fn opts(include_books: bool) -> ExportOptions {
    ExportOptions { title: false, toc: true, toc_break: false, page_numbers: false, include_books, ..ExportOptions::for_note() }
}

fn export(v: &Vault, dir: &str, include_books: bool) -> (String, Vec<String>) {
    let m = crate::pdf::book_export::export_book_made(v, Path::new(dir), &opts(include_books), None).unwrap();
    (crate::pdf::thesis_tests::drawn(&m.bytes), m.warnings)
}

// spec: BOOK-026
#[test]
fn book_026_a_folder_note_with_a_book_property_makes_a_book_of_its_own_and_an_enclosing_book_leaves_it_out() {
    for note in ["---\nbibliography: refs.bib\n---\nx\n", "---\nthesis-part: abstract\n---\nx\n", "---\nlatex-template: tuda\n---\nx\n"] {
        assert!(book::is_book_note(note), "{note}");
    }
    assert!(!book::is_book_note("---\ntitle: Plain\norder: [a]\nexport: false\n---\nx\n"), "export: false is no book");
    let (v, _d) = guide("left-out", THESIS);
    let plan = book::plan(&v, Path::new("Guide")).unwrap();
    let lines = plan.lines();
    let line = |t: &str| lines.iter().find(|l| l.title == t).unwrap();
    assert_eq!((line("The Thesis").book, line("The Thesis").left_out, line("The Thesis").number.clone()), (true, true, None), "greyed, a book of its own, no number");
    assert_eq!(line("Zebra").number.as_deref(), Some("2"), "the next chapter does not count it");
    assert!(plan.notes().iter().all(|n| !n.starts_with("Guide/Thesis")), "{:?}", plan.notes());
    let part = |plan: &book::Plan| {
        plan.items.iter().find_map(|i| match i {
            book::Item::Part(p) => Some(p.nested),
            _ => None,
        })
    };
    assert_eq!(part(&plan), Some(Nested::LeftOut));
    // the export prints none of it: no text, no citation, no entry of its bibliography
    let (t, warnings) = export(&v, "Guide", false);
    assert!(warnings.is_empty(), "{warnings:?}");
    for gone in ["Nested", "Thesis words", "Meier"] {
        assert!(!t.contains(gone), "{gone} is in {t}");
    }
    assert!(t.contains("Guide chapter") && t.contains("After the thesis.") && t.contains("Zimmer"), "{t}");
    // the thesis folder as a book of its own works as before
    let (t, warnings) = export(&v, "Guide/Thesis", false);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(t.contains("Nested abstract text.") && t.contains("Nested cites") && t.contains("Meier") && !t.contains("Guide chapter"), "{t}");
    // a folder without a book property is an ordinary part
    let (v, _d) = guide("plain", "---\ntitle: Plain part\n---\nPlain words.\n");
    let plan = book::plan(&v, Path::new("Guide")).unwrap();
    assert_eq!(part(&plan), Some(Nested::No));
    assert!(plan.notes().iter().any(|n| n.starts_with("Guide/Thesis")));
}

// spec: BOOK-026
#[test]
fn book_026_export_false_on_the_folder_note_still_hides_only_its_text() {
    let (v, _d) = guide("export-false", "---\ntitle: Plain part\nexport: false\n---\nHidden words.\n");
    let (t, _) = export(&v, "Guide", false);
    assert!(!t.contains("Hidden words.") && t.contains("Nested abstract text.") && t.contains("Nested cites"), "the folder is not left out: {t}");
}

// spec: BOOK-026
#[test]
fn book_026_the_box_prints_the_book_of_its_own_as_a_part_with_its_own_front_matter_appendix_and_bibliography() {
    let (v, _d) = guide("included", THESIS);
    let plan = book::plan_with(&v, Path::new("Guide"), true).unwrap();
    assert_eq!(
        plan.lines().iter().map(|l| format!("{}{} {}", "  ".repeat(l.depth), l.number.clone().unwrap_or_default(), l.title)).collect::<Vec<_>>(),
        ["1 Intro", "2 The Thesis", "  – Abstract", "  2.1 Chapter", "  A Extra", "3 Zebra"],
        "its front matter first, its appendix last, numbered inside the part"
    );
    let (t, warnings) = export(&v, "Guide", true);
    assert!(warnings.is_empty(), "the thesis cites its own keys, the guide its own: {warnings:?}");
    let at = |s: &str| t.rfind(s).unwrap_or_else(|| panic!("{s} is not in {t}"));
    // in the order of the part
    let order = ["Guide chapter", "Thesis words.", "Nested abstract text.", "Nested cites", "Nested appendix text.", "Meier", "After the thesis.", "Zimmer"];
    let places: Vec<usize> = order.iter().map(|s| at(s)).collect();
    assert!(places.windows(2).all(|w| w[0] < w[1]), "{order:?} at {places:?} in {t}");
    // each bibliography has the entries its own book cites, once, and the thesis's is at the end of the part
    assert_eq!((t.matches("Meier, Anna").count(), t.matches("Zimmer, Cora").count()), (1, 1), "{t}");
    assert_eq!(t.matches("References").count(), 4, "two headings and two lines of the contents: {t}");
    assert!(!t.contains("[@"), "{t}");
}

// spec: BOOK-026
#[test]
fn book_026_a_nested_book_with_a_folder_note_that_is_not_printed_still_has_its_own_bibliography() {
    let (v, _d) = guide("hidden-note", "---\nexport: false\nbibliography: refs.bib\n---\nHidden words.\n");
    let (t, warnings) = export(&v, "Guide", true);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!t.contains("Hidden words.") && t.contains("Nested cites") && t.contains("Meier"), "{t}");
}

// spec: BOOK-026, BOOK-012
#[test]
fn book_026_the_user_guide_book_leaves_out_the_thesis_sample_and_the_sample_alone_is_still_a_book() {
    let guide = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/userguide");
    let v = Vault::open(&guide).unwrap();
    let plan = book::plan(&v, Path::new("")).unwrap();
    let line = plan.lines().into_iter().find(|l| l.title == "Writing a thesis from plain notes").expect("the sample is in the reading order");
    assert_eq!((line.book, line.left_out), (true, true));
    assert!(plan.notes().iter().all(|n| !n.starts_with("Thesis sample")), "{:?}", plan.notes());
    // the PDF has none of the sample's text or its bibliography (the guide names the sample's keys in its own text, so look for an entry)
    let bytes = crate::pdf::book_export::export_book(&v, Path::new(""), &ExportOptions::for_note(), None).unwrap();
    let t = crate::pdf::thesis_tests::drawn(&bytes);
    assert!(!t.contains("Knuth, Donald E.") && !t.contains("I declare that"), "the sample's bibliography and front matter are not in the guide's book");
    // the sample's own book: the plan is the same as before and lists its chapters
    let alone = book::plan(&v, Path::new("Thesis sample")).unwrap();
    assert!(alone.lines().iter().any(|l| l.title == "Introduction" && !l.left_out), "{:?}", alone.lines());
}

// spec: BOOK-027
#[test]
fn book_027_the_only_bib_file_of_the_folder_is_used_when_nothing_names_one() {
    let files = [("B/B.md", "---\ntitle: Bib book\n---\nTop [@b].\n"), ("B/One.md", "# One\n\nCited [@a].\n"), ("B/refs.bib", crate::pdf::thesis_tests::BIB)];
    let dir = test_dir::TestDir::with_name("book-only-bib", "vault");
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let v = Vault::open(&dir).unwrap();
    assert_eq!(book::picked_bibliography(&v, Path::new("B")).as_deref(), Some(Path::new("B/refs.bib")));
    let (t, warnings) = export(&v, "B", false);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(t.contains("Meier") && t.contains("Schulz") && !t.contains("[@"), "{t}");
    // two files: no guess; a property or the vault's default: that one is used
    std::fs::write(dir.join("B/more.bib"), OUTER_BIB).unwrap();
    let v = Vault::open(&dir).unwrap();
    assert_eq!(book::picked_bibliography(&v, Path::new("B")), None);
    let (_, warnings) = export(&v, "B", false);
    assert!(warnings.iter().any(|w| w.contains("no bibliography is in effect")), "{warnings:?}");
    std::fs::write(dir.join("B/B.md"), "---\nbibliography: refs.bib\n---\nTop [@b].\n").unwrap();
    let v = Vault::open(&dir).unwrap();
    assert_eq!(book::picked_bibliography(&v, Path::new("B")), None, "the property names it");
}

/// The pages (counted from 0) the links of a PDF go to, in the order of the file.
fn link_pages(bytes: &[u8]) -> Vec<usize> {
    let raw = String::from_utf8_lossy(bytes);
    let mut ids = Vec::new();
    for (at, _) in raw.match_indices(" 0 obj\n<< /Type /Page /Parent") {
        let start = raw[..at].rfind('\n').map_or(0, |n| n + 1);
        ids.push(raw[start..at].trim().parse::<usize>().unwrap());
    }
    let mut pages = Vec::new();
    for (at, _) in raw.match_indices("/Subtype /Link") {
        let rest = &raw[at..];
        let Some(d) = rest.find("/Dest [") else { continue };
        let id: usize = rest[d + 7..].split(' ').next().unwrap().parse().unwrap();
        pages.extend(ids.iter().position(|p| *p == id));
    }
    pages
}

// spec: BOOK-026
#[test]
fn book_026_a_label_and_a_citation_key_that_two_books_have_link_inside_their_own_part() {
    // the same label `sec:x` and the same key `k` in the guide and in the thesis: each reference goes to its own book's place
    let bib = |title: &str| format!("@book{{k, author = {{Meier, Anna}}, title = {{{title}}}, date = {{2020}}, publisher = {{P}}}}\n");
    let files = [
        ("Guide/index.md", "---\ntitle: The Guide\norder: [Intro, Thesis]\nbibliography: outer.bib\n---\nGuide words.\n".to_string()),
        ("Guide/Intro.md", "# Intro\n\n## Alphaplace {#sec:x}\n\nGuide sees @sec:x and [@k].\n".to_string()),
        ("Guide/outer.bib", bib("Guideentry")),
        ("Guide/Thesis/Thesis.md", "---\ntitle: The Thesis\nbibliography: refs.bib\n---\nThesis words.\n".to_string()),
        ("Guide/Thesis/Chapter.md", "# Chapter\n\n## Betaplace {#sec:x}\n\nThesis sees @sec:x and [@k].\n".to_string()),
        ("Guide/Thesis/refs.bib", bib("Thesisentry")),
    ];
    let dir = test_dir::TestDir::with_name("book-nested-links", "vault");
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let v = Vault::open(&dir).unwrap();
    let m = crate::pdf::book_export::export_book_made(&v, Path::new("Guide"), &opts(true), None).unwrap();
    assert!(m.warnings.is_empty(), "{:?}", m.warnings);
    let pages = crate::pdf::thesis_tests::drawn_pages(&m.bytes);
    let to = link_pages(&m.bytes);
    // the heading and the entry of the thesis are the places its reference and its citation go to, not the guide's
    for want in ["Betaplace", "Alphaplace", "Thesisentry", "Guideentry"] {
        let page = pages.iter().position(|p| p.contains(want) && !p.contains("Contents")).unwrap_or_else(|| panic!("{want} has no page of its own: {pages:?}"));
        assert!(to.contains(&page), "no link goes to {want} (page {page}); the links go to {to:?}, text on pages {pages:?}");
    }
}

// spec: BOOK-029, BOOK-026
#[test]
fn book_029_the_folder_export_of_the_command_line_reads_print_include_books_of_the_folder_note() {
    let (v, d) = guide("cli-include", THESIS);
    drop(v);
    let index = d.join("Guide/index.md");
    let plain = std::fs::read_to_string(&index).unwrap();
    let printed = |name: &str| {
        let file = d.join("out").join(name);
        crate::pdf::book_export::export_folder(d.path(), Path::new("Guide"), &file, false, None, None).unwrap();
        crate::pdf::thesis_tests::drawn(&std::fs::read(&file).unwrap())
    };
    // without the property the book of its own is left out
    assert!(!printed("off.pdf").contains("Nested abstract text."));
    // with it the book is a part, as the dialog's box prints it; `false` leaves it out again
    std::fs::write(&index, plain.replace("bibliography: outer.bib\n", "bibliography: outer.bib\nprint-include-books: true\n")).unwrap();
    assert!(printed("on.pdf").contains("Nested abstract text."));
    std::fs::write(&index, plain.replace("bibliography: outer.bib\n", "bibliography: outer.bib\nprint-include-books: false\n")).unwrap();
    assert!(!printed("false.pdf").contains("Nested abstract text."));
    // the text of the top folder note is what the property is read from; a folder that is no book has none
    assert!(crate::pdf::book_export::top_note_text(&Vault::open(d.path()).unwrap(), Path::new("Guide")).contains("print-include-books: false"));
    assert_eq!(crate::pdf::book_export::top_note_text(&Vault::open(d.path()).unwrap(), Path::new("Nowhere")), "");
}
