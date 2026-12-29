//! A folder as a book through Typst (TYP-005, #815): the source it writes, and the PDF Typst makes of it.

use super::book::{export_book, write_book};
use crate::pdf::export::ExportOptions;
use crate::vault::Vault;
use std::path::Path;
use test_dir::TestDir;

const BIB: &str = "@book{knuth84,\n  author = {Donald E. Knuth},\n  title = {The TeXbook},\n  publisher = {Addison-Wesley},\n  year = {1984},\n}\n";
const OWN_BIB: &str = "@book{own,\n  author = {Ada Lovelace},\n  title = {Notes},\n  publisher = {Taylor},\n  year = {1843},\n}\n";

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A thesis folder with front matter, chapters, a part with a chapter, an appendix, an embedded note, a picture and a bibliography, and a
/// book of its own inside it (BOOK-026) that has its own bibliography, labels and appendix.
fn vault(tag: &str, own_bib: &str) -> (Vault, TestDir) {
    let files: [(&str, &str); 12] = [
        ("Book/index.md", "---\ntitle: The Book\nauthor: Ada Lovelace\nbibliography: refs.bib\n---\nFolder note text.\n"),
        ("Book/refs.bib", BIB),
        ("Book/Abstract.md", "---\nthesis-part: abstract\n---\nAbstract words.\n"),
        ("Book/Intro.md", "# Intro {#sec:intro}\n\nSee [@knuth84, p. 12] and @sec:methods.\n\n![[plot.png|The plot]]{#fig:plot}\n\nSee @fig:plot.\n"),
        ("Book/Methods.md", "# Methods {#sec:methods}\n\n## Details\n\nBack to @sec:intro.\n\n![[Snippet]]\n"),
        ("Book/Part/index.md", "Part folder text.\n"),
        ("Book/Part/Inner.md", "# Inner\n\nInner text.\n"),
        ("Book/Appendix.md", "---\nthesis-part: appendix\n---\n# Appendix\n\nAppendix words.\n"),
        ("Book/Own/index.md", "---\ntitle: Own Book\nbibliography: own.bib\n---\nOwn folder text.\n"),
        ("Book/Own/Chapter.md", "# Chapter {#sec:intro}\n\nCites [@own] and @sec:intro.\n"),
        ("Book/Own/own.bib", own_bib),
        ("Shared/Snippet.md", "Embedded words.\n"),
    ];
    let dir = TestDir::with_name(&format!("typst-book-{tag}"), "vault");
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::write(dir.join("Book/plot.png"), png()).unwrap();
    (Vault::open(&dir).unwrap(), dir)
}

fn opts(include_books: bool) -> ExportOptions {
    ExportOptions { typst: Some("thesis"), include_books, engine: Some(super::test_engine::fresh()), ..ExportOptions::for_note() }
}

/// The position of `needle` in `source`, which must be there.
fn at(source: &str, needle: &str) -> usize {
    source.find(needle).unwrap_or_else(|| panic!("{needle:?} is not in\n{source}"))
}

// spec: TYP-005, BOOK-028
#[test]
fn typ_005_a_book_has_its_chapters_in_order_the_front_matter_first_the_appendix_last_and_the_folder_notes_text_before_them() {
    let (v, _d) = vault("order", OWN_BIB);
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    let s = &w.source;
    // the template is called with the folder note's properties
    assert!(s.contains("title: \"The Book\"") && s.contains("author: \"Ada Lovelace\""), "{s}");
    // the reading order: the folder note's text, the front matter (roman page numbers), the chapters of the book, the parts, the appendix
    let order = ["#set page(numbering: \"i\")", "Folder note text.", "Abstract words.", "#set page(numbering: \"1\")", "== Intro", "== Methods", "= Part", "Part folder text.", "== Inner", "shale-appendix(2)", "== Appendix"];
    let places: Vec<usize> = order.iter().map(|n| at(s, n)).collect();
    assert!(places.windows(2).all(|p| p[0] < p[1]), "{order:?} in this order: {places:?}\n{s}");
    // the headings of a chapter's note are below its heading, the appendix has letters and leaves the chapters' numbers alone
    assert!(s.contains("=== Details"), "{s}");
    // the front matter is not numbered, the folder notes' headings are neither numbered nor in the contents
    assert!(s.contains("#set heading(numbering: none)\n== Abstract"), "{s}");
    assert!(s.contains("#set heading(numbering: none, outlined: false)"), "{s}");
    // a book of its own is left out unless the export includes it (BOOK-026)
    assert!(!s.contains("Own folder text.") && !s.contains("#cite(<own>"), "{s}");
}

// spec: TYP-005
#[test]
fn typ_005_labels_embeds_pictures_and_citations_work_over_the_whole_book_with_one_bibliography() {
    let (v, _d) = vault("labels", OWN_BIB);
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    let s = &w.source;
    // a chapter's title line carried the label, the references of other chapters point at it
    assert!(s.contains("== Intro <sec:intro>") && s.contains("== Methods <sec:methods>"), "{s}");
    assert!(s.contains("#ref(<sec:methods>)") && s.contains("#ref(<sec:intro>)") && s.contains("#ref(<fig:plot>)"), "{s}");
    // the embedded note is written out (LINK-019), the picture of the chapter's folder is in the files, named by its place in the book
    assert!(s.contains("Embedded words.") && !s.contains("Snippet"), "{s}");
    let picture = w.files.keys().find(|k| k.ends_with("/plot.png")).unwrap_or_else(|| panic!("{:?}", w.files.keys().collect::<Vec<_>>()));
    assert!(s.contains(&format!("image(\"{picture}\"")), "{s}");
    // one bibliography, at the end, with the book's file
    assert_eq!(s.matches("#bibliography(").count(), 1, "{s}");
    assert!(at(s, "#bibliography(") > at(s, "== Inner"));
    assert!(s.contains("#cite(<knuth84>, supplement: [p. 12])"), "{s}");
    assert_eq!(w.files.get("refs.bib").map(|b| String::from_utf8_lossy(b.text()).contains("knuth84")), Some(true));
    assert!(w.warnings.is_empty(), "{:?}", w.warnings);
}

// spec: TYP-005, BOOK-026
#[test]
fn typ_005_a_book_of_its_own_is_a_part_with_labels_of_its_own_and_shares_the_one_bibliography() {
    let (v, _d) = vault("nested", OWN_BIB);
    let w = write_book(&v, Path::new("Book"), &opts(true), None).unwrap();
    let s = &w.source;
    assert!(s.contains("Own folder text."), "{s}");
    // the label `sec:intro` is in two books: the second one's is namespaced, and its reference points at its own
    assert!(s.contains("== Intro <sec:intro>"), "{s}");
    assert!(s.contains("Chapter <sec:b1-intro>") && s.contains("#ref(<sec:b1-intro>)"), "{s}");
    // its citation is in the one bibliography, whose file holds the keys of both books
    assert!(s.contains("#cite(<own>)"), "{s}");
    let bib = String::from_utf8_lossy(w.files.get("refs.bib").unwrap().text()).into_owned();
    assert!(bib.contains("knuth84") && bib.contains("@book{own"), "{bib}");
    assert_eq!(s.matches("#bibliography(").count(), 1);
}

// spec: TYP-005, BOOK-026
#[test]
fn typ_005_a_key_that_two_books_define_differently_is_an_error_that_names_it() {
    let (v, _d) = vault("duplicate", "@book{knuth84,\n  author = {Someone Else},\n  title = {Another},\n  publisher = {P},\n  year = {2000},\n}\n");
    let err = write_book(&v, Path::new("Book"), &opts(true), None).expect_err("an error");
    assert!(err.contains("knuth84") && err.contains("two bibliographies"), "{err}");
    // without the book of its own there is only one bibliography: no error
    assert!(write_book(&v, Path::new("Book"), &opts(false), None).is_ok());
}

// spec: TYP-005
#[test]
fn typ_005_the_pdf_of_a_folder_is_made_in_the_process_as_a_thesis_and_as_an_article_and_slides_are_refused() {
    let (v, _d) = vault("pdf", OWN_BIB);
    for (id, include) in [("thesis", false), ("thesis", true), ("pub", true)] {
        let made = export_book(&v, Path::new("Book"), &ExportOptions { typst: Some(id), ..opts(include) }, None).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(made.bytes.starts_with(b"%PDF-") && String::from_utf8_lossy(&made.bytes).contains("Typst"), "{id}");
        assert!(made.warnings.is_empty(), "{id}: {:?}", made.warnings);
    }
    let err = export_book(&v, Path::new("Book"), &ExportOptions { typst: Some("beamer"), ..opts(false) }, None).expect_err("an error");
    assert!(err.contains("slides take a single note"), "{err}");
    // the export is dispatched from the book export of the dialog and the command line
    let made = crate::pdf::book_export::export_book_made(&v, Path::new("Book"), &opts(false), None).unwrap();
    assert!(String::from_utf8_lossy(&made.bytes).contains("Typst"), "made by Typst, not by the built-in writer");
}

// spec: TYP-005
#[test]
fn typ_005_progress_counts_the_notes_and_cancel_stops_the_export_before_a_pdf_is_made() {
    let (v, _d) = vault("cancel", OWN_BIB);
    let progress = crate::pdf::book_export::Progress::default();
    export_book(&v, Path::new("Book"), &opts(false), Some(&progress)).unwrap();
    let (done, total) = (progress.done.load(std::sync::atomic::Ordering::SeqCst), progress.total.load(std::sync::atomic::Ordering::SeqCst));
    assert!(total >= 6 && done == total, "{done} of {total}");
    let stopped = crate::pdf::book_export::Progress::default();
    stopped.cancel.cancel();
    let err = export_book(&v, Path::new("Book"), &opts(false), Some(&stopped)).expect_err("stopped");
    assert_eq!(err, crate::pdf::export::CANCELLED);
}

// spec: TYP-005, EDIT-186
#[test]
fn typ_005_images_from_the_web_are_printed_with_the_box_and_stay_links_without_it() {
    let dir = TestDir::with_name("typst-book-web", "vault");
    let url = "https://example.invalid/hit.png";
    std::fs::create_dir_all(dir.join("Web")).unwrap();
    std::fs::write(dir.join("Web/index.md"), "---\ntitle: Web\nauthor: Ada\n---\nText.\n").unwrap();
    std::fs::write(dir.join("Web/One.md"), format!("# One\n\n![Sea]({url})\n\nAn inline ![Sea]({url}) one.\n")).unwrap();
    let cache = dir.join("web-cache");
    let _web_dir = crate::web_images::testing::set_job_dir(&cache);
    crate::web_images::testing::cache_picture(&cache, url);
    let v = Vault::open(&dir).unwrap();
    let off = write_book(&v, Path::new("Web"), &opts(false), None).unwrap();
    assert!(off.source.contains(&format!("#link(\"{url}\")")) && !off.source.contains("image("), "{}", off.source);
    let on = write_book(&v, Path::new("Web"), &ExportOptions { web_images: true, ..opts(false) }, None).unwrap();
    assert!(on.source.matches("image(\"s").count() == 2 && !on.source.contains(url), "{}", on.source);
    assert_eq!(on.files.keys().filter(|k| k.contains("web-")).count(), 1, "one file, printed twice: {:?}", on.files.keys().collect::<Vec<_>>());
    let made = export_book(&v, Path::new("Web"), &ExportOptions { web_images: true, ..opts(false) }, None).unwrap();
    assert!(made.bytes.starts_with(b"%PDF-") && made.warnings.is_empty(), "{:?}", made.warnings);
}

/// A book whose chapters link each other, a note outside it and a book of its own that is left out (BOOK-026).
fn linked(tag: &str) -> (Vault, TestDir) {
    let files = [
        ("Book/index.md", "---\ntitle: Linked\n---\nFolder note text, see [[A]].\n"),
        ("Book/A.md", "# A\n\nTo [[B]], [[B|the other]], [[B#Sec]], [[A]], [[Elsewhere]] and [[Own]].\n"),
        ("Book/B.md", "# B {#sec:bee}\n\n## Sec\n\nBack to [[A]] and [[#Sec]].\n"),
        ("Book/Own/index.md", "---\ntitle: Own Book\nbibliography: own.bib\n---\nOwn text.\n"),
        ("Book/Own/own.bib", OWN_BIB),
        ("Shared/Elsewhere.md", "Outside the book.\n"),
    ];
    let dir = TestDir::with_name(&format!("typst-links-{tag}"), "vault");
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    (Vault::open(&dir).unwrap(), dir)
}

// spec: TYP-013, TYP-005, BOOK-028
#[test]
fn typ_013_a_link_to_a_note_of_the_book_is_a_link_to_its_chapter_and_the_pdf_is_made() {
    let (v, _d) = linked("chapters");
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    let s = &w.source;
    // the chapter that had a label keeps it; the other one has one of its own, by its place in the reading order
    assert!(s.contains("\n= B <sec:bee>"), "{s}");
    let a = s.lines().find(|l| l.starts_with("= A <shale-")).unwrap_or_else(|| panic!("{s}"));
    let a_label = &a["= A ".len()..];
    // [[B]], [[B|the other]] and [[B#Sec]] go to chapter B; [[A]] (in A, in B and in the folder note's text) to chapter A; [[#Sec]] to its own chapter B
    assert!(s.contains("#link(<sec:bee>)[B]") && s.contains("#link(<sec:bee>)[the other]"), "{s}");
    assert_eq!(s.matches("#link(<sec:bee>)").count(), 4, "{s}");
    assert_eq!(s.matches(&format!("#link({a_label})")).count(), 3, "{s}");
    // the pdf is made: every label a link names is there
    let made = export_book(&v, Path::new("Book"), &opts(false), None).unwrap_or_else(|e| panic!("{e}"));
    assert!(made.bytes.starts_with(b"%PDF-"));
}

// spec: TYP-013
#[test]
fn typ_013_a_link_to_a_note_outside_the_book_or_in_a_left_out_book_prints_its_text() {
    let (v, _d) = linked("outside");
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    let s = &w.source;
    assert!(s.contains("Elsewhere and Own.") && !s.contains("[Elsewhere]") && !s.contains("[Own]"), "{s}");
    // a single note has no chapters: the text
    let note = crate::pdf::typst::writer::write("See [[A]].\n", &crate::pdf::typst::writer::Options { template: &crate::pdf::typst::template::THESIS, bib_file: "refs.bib", bib_keys: None });
    assert!(note.source.contains("See A.") && !note.source.contains("#link("), "{}", note.source);
}

// spec: SYNC-099
#[test]
fn sync_099_a_picture_that_is_an_lfs_pointer_stops_the_typst_book_and_says_what_to_do() {
    let (v, d) = vault("pointer", OWN_BIB);
    std::fs::write(d.join("Book/plot.png"), crate::git::lfs::test_pointer(5_000_000)).unwrap();
    let e = write_book(&v, Path::new("Book"), &opts(false), None).expect_err("refused");
    assert!(e.contains("“plot.png” is not downloaded (5 MB)") && e.contains("download it in Shale"), "{e}");
}

// spec: OWN-020, TYP-005
#[test]
fn own_020_the_source_of_a_typst_book_holds_no_version_of_the_person_not_even_in_the_chapter_that_embeds_the_note_and_a_refused_note_is_named() {
    let dir = TestDir::with_name("typst-book-own020", "vault");
    for (name, text) in [
        ("Book/index.md", "---\ntitle: Handbook\n---\nIntro text\n"),
        ("Book/A.md", "# A\n\ntext of a\n\n<!-- shale: mine -->\n## h\nSECRET\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n"),
        ("Book/B.md", "# B\n\n![[A#h]]\n\n![[A]]\n"),
    ] {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let v = Vault::open(&dir).unwrap();
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    let every_file = format!("{}\n{}", w.source, w.warnings.join("\n"));
    assert!(!every_file.contains("SECRET") && !w.source.contains("shale: check") && w.source.contains("text of a"), "{}", w.source);
    assert!(w.warnings.iter().any(|x| x.contains("of your versions") && x.contains("not exported")), "{:?}", w.warnings);
    std::fs::write(dir.join("Book/C.md"), "# C\n\n<!-- shale: mine -->\nSECRET\n").unwrap();
    let v = Vault::open(&dir).unwrap();
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    assert!(!w.source.contains("SECRET"), "{}", w.source);
    assert!(w.warnings.iter().any(|x| x.contains("C.md") && x.contains("line 3")), "{:?}", w.warnings);
}

// spec: PDF-051
#[test]
fn pdf_051_a_raw_tag_with_an_address_is_not_in_the_source_of_a_typst_book_and_the_warning_is_one_line_for_the_note() {
    use crate::markdown::html_out_tests::{KEPT, NOTE, PRIVATE_BITS};
    let dir = TestDir::with_name("typst-book-pdf051", "vault");
    for (name, text) in [("Book/index.md", "Intro words\n"), ("Book/One.md", NOTE)] {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let v = Vault::open(&dir).unwrap();
    // (taking `raw_html_out` out of `typst::book` leaves every address)
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    for bit in PRIVATE_BITS {
        assert!(!w.source.contains(bit), "{bit} is in the Typst source: {}", w.source);
    }
    for word in KEPT {
        assert!(w.source.contains(word), "{word} is not in the Typst source: {}", w.source);
    }
    let said: Vec<&String> = w.warnings.iter().filter(|x| x.contains("not a web address")).collect();
    assert!(said.len() == 1 && said[0].contains("One.md") && said[0].contains("lines 3, 5, 7, 9"), "{:?}", w.warnings);
}

// spec: EDIT-316
#[test]
fn edit_316_no_comment_mark_pairs_across_the_notes_of_a_typst_book() {
    use crate::block_cuts_tests::cross_note::*;
    let dir = TestDir::with_name("typst-book-e316", "vault");
    for (name, text) in [("E.md", E), ("E2.md", E2), ("Book/index.md", "Intro words\n"), ("Book/One.md", HOST_ONE), ("Book/Two.md", HOST_TWO)] {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let v = Vault::open(&dir).unwrap();
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    check("the Typst book", &|word| w.source.contains(word), &|word| w.source.contains(word));
}

// spec: BOOK-028, #1488
#[test]
fn book_028_a_note_that_cannot_be_read_is_no_chapter_of_the_typst_book_and_the_warnings_name_it_once() {
    let dir = TestDir::with_name("typst-book-unreadable", "vault");
    std::fs::create_dir_all(dir.join("Book")).unwrap();
    std::fs::write(dir.join("Book/Alpha.md"), "# Alpha\n\nalpha words\n").unwrap();
    std::fs::write(dir.join("Book/Bad.md"), crate::markdown::export_unreadable_tests::DAMAGED).unwrap();
    let v = Vault::open(&dir).unwrap();
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    assert!(w.source.contains("alpha words") && !w.source.contains("nderungen") && !w.source.contains("SECRETTEXT"), "{}", w.source);
    // (removing `plan.unreadable_warnings` in `typst::book::write_book` leaves the note out without a word)
    assert_eq!(w.warnings.iter().filter(|x| x.contains("“Book/Bad.md”")).count(), 1, "{:?}", w.warnings);
}

// spec: TYP-005, TYP-006
#[test]
fn typ_006_a_book_with_a_group_block_in_one_note_and_an_attendee_list_in_another_gives_the_colours_once() {
    let dir = TestDir::with_name("typst-book-groups", "vault");
    std::fs::create_dir_all(dir.join("Book")).unwrap();
    std::fs::write(dir.join("Book/One.md"), "# One\n\n> [!group] Team A\n> - Anna\n").unwrap();
    std::fs::write(dir.join("Book/Two.md"), "# Two\n\n> [!attendees]\n> - [ ] Ben\n").unwrap();
    let v = Vault::open(&dir).unwrap();
    let w = write_book(&v, Path::new("Book"), &opts(false), None).unwrap();
    assert_eq!(w.source.matches("\n  attendees: (bar:").count(), 1, "{}", w.source);
}
