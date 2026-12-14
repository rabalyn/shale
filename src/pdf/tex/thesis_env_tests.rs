//! The sample thesis against the real LuaLaTeX and biber of the container (`tests/tex-env/`,
//! ignored unless asked for: `cargo test -- --ignored tex_env`): TEX-048.

use super::book::{write_book, BookRequest};
use super::compile_tests::container_engine;
use super::pdf_text::page_texts;
use super::sets::*;
use super::sets_env_tests::{mounted_root, patient};
use super::thesis_tests::{sample_in, three_chapters};
use super::writer_tests::fields;
use crate::pdf::export::ExportOptions;

/// A set with one book kind of KOMA-Script, which the image has: the thesis syntax does not depend on
/// the templates of a university, so the test needs no download.
fn thesis_set() -> SetInfo {
    thesis_set_in(Language::De)
}

/// The same set with the language of its class.
fn thesis_set_in(language: Language) -> SetInfo {
    let kind = KindManifest::parse(
        "name = \"Book\"\nmapping = \"book\"\nclass = \"scrbook\"\npreamble = [\"\\\\usepackage[{language}]{babel}\"]\n[[fields]]\nkey = \"title\"\ncommand = \"title\"\nrequired = true\n[[fields]]\nkey = \"author\"\ncommand = \"author\"\n",
    )
    .unwrap();
    let meta = SetMeta { name: "Thesis".into(), version: None, imported_at: "2026-11-25".into(), source: Source::Local { path: "x".into() }, logo_file: None, catalogue: None, packages: vec![], accent: None };
    let settings = SetSettings { language, ..SetSettings::default() };
    // the helper stages the folders of the set into its compile: a set with an empty `tex/` (the thesis class is the one of TeX Live)
    let dir = super::sets_env_tests::mounted_root().join("thesis-test-set");
    std::fs::create_dir_all(dir.join("tex")).unwrap();
    SetInfo { id: "thesis".into(), dir, meta, settings, kinds: vec![("book".into(), kind)], problems: vec![], logo: LogoStatus::NotNeeded, department_logo: None }
}

/// What the PDF text of the sample thesis (squashed) says, whatever the class: the numbers per
/// chapter, the citations and the bibliography, the lists, the front matter, the appendix and the
/// abbreviations (TEX-044 to TEX-050).
pub(super) fn check_sample_text(text: &str, tex: &str) {
    // a class that hyphenates breaks words at the end of a line: compare without hyphens
    let unhyphenated = text.replace('-', "");
    for want in [
        // numbers per chapter, in the language of the note
        "Abbildung1.1",
        "Abbildung2.1",
        "Tabelle1.1",
        "Tabelle2.1",
        "Gleichung(1.1)",
        "Gleichung(2.1)",
        "f(x)={",
        "(2.2)",
        "Abschnitt2.1",
        // citations as the style writes them, and the bibliography with its entries
        "(Lamport1994,S.12)",
        "Literaturverzeichnis",
        "LiterateProgramming",
        "Addison-Wesley",
        // the lists
        "Abbildungsverzeichnis",
        "Tabellenverzeichnis",
        "ErgebnissedesLaufs",
        "Laufzeiten",
        "ada@host.org",
        // the front matter and the appendix (TEX-049): the declaration's text, the appendix chapter and its figure
        "Zusammenfassung",
        "EidesstattlicheErklärung",
        "Ichhabediese",
        "AbbildungA.1",
        "AnhangA",
        "ZusätzlicheDaten",
        // the abbreviations and the glossary (TEX-050): the long form with the short one at the first use, the lists of all the entries
        "DasVerfahrenheißtMaschinellesLernen(ML)undläuftaufderCentralProcessingUnit(CPU);spätergenügtMLundCPU.DieEntropiesteigt.",
        "Abkürzungsverzeichnis",
        "CentralProcessingUnit",
        "Glossar",
        "EinMaßfürdieUnordnung",
    ] {
        assert!(unhyphenated.contains(&want.replace('-', "")), "{want} is not in the PDF text:\n{text}\n--- main.tex:\n{tex}");
    }
}

// spec: TEX-050, TEX-048, TEX-049, TEX-044, TEX-045, TEX-046, TEX-047, TEX-043
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_thesis_sample_compiles_and_every_reference_resolves() {
    crate::env_lock::hold();
    let set = thesis_set();
    let mut opts = ExportOptions::for_note();
    opts.thesis.list_of_figures = true;
    opts.thesis.list_of_tables = true;
    let doc = sample_in(&set, "book", &opts);
    let engine = container_engine(&mounted_root());
    let owned: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let out = compile_with_set(&set, &doc.tex, &owned, &patient(&engine)).unwrap_or_else(|e| panic!("LuaLaTeX failed: {e}\n{}\n--- main.tex:\n{}", e.log_tail, doc.tex));
    assert!(out.output.warnings.iter().all(|w| !w.contains("stale")), "the numbers settled: {:?}", out.output.warnings);
    let pages: Vec<String> = page_texts(out.output.pdf).iter().map(|p| p.chars().filter(|c| !c.is_whitespace()).collect()).collect();
    let text: String = pages.concat();
    check_sample_text(&text, &doc.tex);
    assert!(!text.contains("??") && !text.contains("Rerun"), "an unresolved reference or citation:\n{text}");
    assert_eq!(text.matches("MaschinellesLernen(ML)").count(), 1, "the long form with the short one only at the first use, not in the list:\n{text}");
    assert_eq!(text.matches("Abkürzungsverzeichnis").count(), 2, "the heading and its line of the contents:\n{text}");
    // roman page numbers before chapter 1 (the title page is i), and chapter 1 is page 1 (TEX-049)
    let at = |what: &str| pages.iter().position(|p| p.contains(what)).unwrap_or_else(|| panic!("{what} is on no page:\n{pages:?}"));
    let (summary, declaration) = (at("DieseArbeitzeigt"), at("Ichhabediese"));
    // (the contents also name the chapter: the page that begins with it is the chapter's)
    let intro = pages.iter().position(|p| p.starts_with("1.01Introduction")).unwrap_or_else(|| panic!("no page starts with chapter 1:\n{pages:?}"));
    assert!(summary < intro && declaration < intro, "{summary} {declaration} {intro}");
    for page in [summary, declaration] {
        assert!(pages[page].ends_with(&crate::pdf::write::roman(page + 1)), "page {} ends with its roman number: {}", page + 1, pages[page]);
    }
    assert!(pages[intro].starts_with("1.01Introduction") && pages[intro].ends_with('1'), "chapter 1 is page 1: {}", pages[intro]);
}

// spec: BOOK-020, BOOK-021
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_three_chapter_book_has_numbers_per_chapter_cross_references_and_one_bibliography() {
    crate::env_lock::hold();
    let set = thesis_set_in(Language::En);
    let (v, _dir) = three_chapters("book-env", "citation-style: numeric\n", &[]);
    let plan = crate::pdf::book::plan(&v, std::path::Path::new("Thesis")).unwrap();
    let kind = &set.kinds[0].1;
    let doc = write_book(&BookRequest { vault: &v, plan: &plan, opts: &ExportOptions::for_note(), set: &set, kind, fields: &fields(&[("author", "Ada")]), fonts: None }).unwrap_or_else(|e| panic!("{e}"));
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let engine = container_engine(&mounted_root());
    let owned: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let out = compile_with_set(&set, &doc.tex, &owned, &patient(&engine)).unwrap_or_else(|e| panic!("LuaLaTeX failed: {e}\n{}\n--- main.tex:\n{}", e.log_tail, doc.tex));
    assert!(out.output.warnings.iter().all(|w| !w.contains("stale")), "the numbers settled: {:?}", out.output.warnings);
    let text: String = page_texts(out.output.pdf).concat().chars().filter(|c| !c.is_whitespace()).collect();
    for want in [
        // numbers per chapter in reading order, and the references of one chapter to the labels of the others
        "Figure1.1:Firstplot",
        "Figure2.1:Secondplot",
        "Table3.1:Runsoftheday",
        "(3.1)",
        "SeeFigure2.1,andTable3.1ofChapter3.",
        "BacktoFigure1.1and1.1,",
        "BackinChapter2,Equation(3.1)andFigure2.1.SeeSection3.1.",
        // `knuth1984` is cited first (by the top note), so it is [1] in the numeric style
        "Thebookstartswith[1].",
        "Cited[2].",
        "References",
        "LiterateProgramming",
    ] {
        assert!(text.contains(want), "{want} is not in the PDF text:\n{text}\n--- main.tex:\n{}", doc.tex);
    }
    assert_eq!(text.matches("LiterateProgramming").count(), 1, "an entry is printed once, however often it is cited:\n{text}");
    assert_eq!(text.matches("Addison-Wesley").count(), 1, "{text}");
    assert!(!text.contains("??") && !text.contains("Rerun"), "an unresolved reference or citation:\n{text}");
}

// spec: TEX-051, TEX-059, TEX-049, TEX-048, TEX-050, TEX-047, TEX-044, TEX-045
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_the_koma_thesis_set_compiles_the_sample_thesis_with_both_kinds() {
    use super::fonts::FontInput;
    use super::pdf_text::font_names;
    crate::env_lock::hold();
    // the set as a person has it: imported from Shale's assets into a vault the container sees, in German
    let root = mounted_root();
    let vault = test_dir::TestDir::new_in(&root, "vault-koma");
    let (_, mut set) = super::thesis_set_tests::import_thesis(&vault);
    set.settings.language = Language::De;
    let engine = container_engine(&root);
    for (id, class) in [("thesis-book", "scrbook"), ("thesis-report", "scrreprt")] {
        let (v, _dir) = super::thesis_tests::sample_vault("koma-sample");
        let plan = crate::pdf::book::plan(&v, std::path::Path::new("Thesis")).unwrap();
        let mut opts = ExportOptions::for_note();
        opts.thesis.list_of_figures = true;
        opts.thesis.list_of_tables = true;
        let kind = &set.kinds.iter().find(|(i, _)| i == id).unwrap().1;
        let given = fields(&[("author", "Ada Lovelace"), ("supervisor", "Prof. Babbage"), ("institution", "Analytical University")]);
        let doc = write_book(&BookRequest { vault: &v, plan: &plan, opts: &opts, set: &set, kind, fields: &given, fonts: Some(&FontInput::default()) }).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(doc.tex.contains(&format!("]{{{class}}}")) && doc.tex.contains("\\setmainfont{XCharter}"), "{id}:\n{}", doc.tex);
        let owned: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        let out = compile_with_set(&set, &doc.tex, &owned, &super::compile::Options { fonts: doc.fonts.clone(), ..patient(&engine) }).unwrap_or_else(|e| panic!("{id}: LuaLaTeX failed: {e}\n{}\n--- main.tex:\n{}", e.log_tail, doc.tex));
        assert!(out.output.warnings.is_empty() && doc.warnings.is_empty(), "{id}: {:?} {:?}", out.output.warnings, doc.warnings);
        let fonts = font_names(&out.output.pdf);
        assert!(fonts.iter().any(|n| n.contains("XCharter")) && fonts.iter().any(|n| n.contains("Roboto")), "{id}: the fonts of the set are embedded: {fonts:?}");
        let pages: Vec<String> = page_texts(out.output.pdf).iter().map(|p| p.chars().filter(|c| !c.is_whitespace()).collect()).collect();
        // KOMA-Script hyphenates: the text is compared without the hyphens of broken words
        let text: String = pages.concat().replace('-', "");
        // references resolved, the bibliography, the lists and the abbreviations (the same text as with the TU set)
        check_sample_text(&text, &doc.tex);
        assert!(!text.contains("??") && !text.contains("Rerun"), "{id}: an unresolved reference or citation:\n{text}");
        assert_eq!(text.matches("MaschinellesLernen(ML)").count(), 1, "{id}: the long form with the short one only at the first use:\n{text}");
        // the lists are lines of the contents (`toc=listof`, glossaries-extra `toc`) and have their pages
        let contents = pages.iter().find(|p| p.starts_with("Inhaltsverzeichnis")).unwrap_or_else(|| panic!("{id}: no contents page:\n{pages:?}"));
        for list in ["Abkürzungsverzeichnis", "Glossar", "Abbildungsverzeichnis", "Tabellenverzeichnis", "Literaturverzeichnis"] {
            assert_eq!(text.matches(list).count(), 2, "{id}: {list} is a line of the contents and a heading, no more (no running head on a blank page):\n{pages:?}");
            assert!(contents.contains(list), "{id}: {list} is a line of the contents:\n{pages:?}");
        }
        // no empty page: every page has text beyond its page number and a running head
        for (n, p) in pages.iter().enumerate() {
            let words = p.trim_end_matches(|c: char| "ivxlc".contains(c) || c.is_ascii_digit());
            assert!(words.chars().count() > 24, "{id}: page {} is empty but for a running head: {p}\n{pages:?}", n + 1);
        }
        // the title page: the title, the author, the supervisor with its word in the language, the institution; it is page i
        for want in ["Samplethesis", "AdaLovelace", "Betreuer:Prof.Babbage", "AnalyticalUniversity"] {
            assert!(pages[0].contains(want), "{id}: {want} on the title page: {}", pages[0]);
        }
        // the front matter has roman page numbers (the chapter is 1, its note is called "01 Introduction"), chapter 1 is page 1, the appendix chapter is lettered A
        let at = |what: &str| pages.iter().position(|p| p.contains(what)).unwrap_or_else(|| panic!("{id}: {what} is on no page:\n{pages:?}"));
        let (summary, declaration) = (at("DieseArbeitzeigt"), at("Ichhabediese"));
        let intro = pages.iter().position(|p| p.starts_with("101Introduction")).unwrap_or_else(|| panic!("{id}: no page starts with chapter 1:\n{pages:?}"));
        assert!(0 < summary && summary < intro && declaration < intro, "{id}: {summary} {declaration} {intro}");
        for page in [summary, declaration] {
            assert!(pages[page].ends_with(&crate::pdf::write::roman(page + 1)), "{id}: page {} ends with its roman number: {}", page + 1, pages[page]);
        }
        assert!(pages[intro].ends_with('1') && pages[intro - 1].ends_with(&crate::pdf::write::roman(intro)), "{id}: chapter 1 is page 1, the page before it is roman: {} / {}", pages[intro], pages[intro - 1]);
        let appendix = pages.iter().position(|p| p.starts_with("AZusätzlicheDaten")).unwrap_or_else(|| panic!("{id}: no page starts with the appendix chapter A:\n{pages:?}"));
        assert!(appendix > intro, "{id}: the appendix is after the chapters");
    }
}

/// The sample thesis of the user guide (`docs/userguide/Thesis sample`) written as a book of the kind `kind_id` of `set` and compiled:
/// the text of each page of its PDF without spaces, and the document. The export and the compile have no warning.
fn compile_guide_sample(set: &SetInfo, kind_id: &str, given: &[(&str, &str)], fonts: Option<&super::fonts::FontInput>) -> (Vec<String>, String) {
    let (v, dir) = super::thesis_tests::guide_sample_vault("guide-sample-env");
    let plan = crate::pdf::book::plan(&v, std::path::Path::new("Thesis sample")).unwrap();
    let opts = ExportOptions::for_note();
    let kind = &set.kinds.iter().find(|(i, _)| i == kind_id).unwrap().1;
    let doc = write_book(&BookRequest { vault: &v, plan: &plan, opts: &opts, set, kind, fields: &fields(given), fonts }).unwrap_or_else(|e| panic!("{kind_id}: {e}"));
    drop(dir);
    let engine = container_engine(&mounted_root());
    let owned: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let out = compile_with_set(set, &doc.tex, &owned, &super::compile::Options { fonts: doc.fonts.clone(), ..patient(&engine) }).unwrap_or_else(|e| panic!("{kind_id}: LuaLaTeX failed: {e}\n{}\n--- main.tex:\n{}", e.log_tail, doc.tex));
    assert!(out.output.warnings.is_empty() && doc.warnings.is_empty(), "{kind_id}: {:?} {:?}", out.output.warnings, doc.warnings);
    (page_texts(out.output.pdf).iter().map(|p| p.chars().filter(|c| !c.is_whitespace()).collect()).collect(), doc.tex)
}

/// What the PDF of the guide's sample thesis says, whatever the set: the numbers per chapter, the citations and the
/// bibliography, the abbreviations, the front matter before chapter 1 with roman page numbers and the lettered appendix.
fn check_guide_sample(id: &str, pages: &[String], tex: &str) {
    // a class that hyphenates breaks words at the end of a line: compare without hyphens
    let text: String = pages.concat().replace('-', "").replace(".:", ":");
    for want in [
        "Figure3.1:Writingspeedofeachwriterinbothconditions(inventeddata)",
        "Table3.1:Writingspeedinbothconditions(inventeddata)",
        "TableA.1:Writingspeedofeachwriterinwordsperminute(inventeddata)",
        "(2.1)",
        "(2.2)",
        // the citations as the style writes them, and the bibliography with its entries
        "(Knuth1984,p.97)",
        "References",
        "LiterateProgramming",
        "HowtoTakeSmartNotes",
        // the abbreviations, once with the long form, and the front matter and the appendix
        "PortableDocumentFormat(PDF)",
        "Abstract",
        "Declarationofauthorship",
        "Aboutthissample",
        "Rawdata",
    ] {
        assert!(text.contains(want), "{id}: {want} is not in the PDF text:\n{text}\n--- main.tex:\n{tex}");
    }
    assert!(!text.contains("??") && !text.contains("Rerun"), "{id}: an unresolved reference or citation:\n{text}");
    assert_eq!(text.matches("PortableDocumentFormat(PDF)").count(), 1, "{id}: the long form with the short one only at the first use:\n{text}");
    // the front matter has roman page numbers, chapter 1 is page 1
    let at = |what: &str| pages.iter().position(|p| p.replace('-', "").contains(what)).unwrap_or_else(|| panic!("{id}: {what} is on no page:\n{pages:?}"));
    let (summary, declaration, intro) = (at("Thissamplethesisasksasmallquestion"), at("IdeclarethatIwrote"), at("Athesisisalongtextwithashortlist"));
    assert!(0 < summary && summary < declaration && declaration < intro, "{id}: {summary} {declaration} {intro}");
    for page in [summary, declaration] {
        assert!(pages[page].ends_with(&crate::pdf::write::roman(page + 1)), "{id}: page {} ends with its roman number: {}", page + 1, pages[page]);
    }
    assert!(pages[intro].ends_with('1'), "{id}: chapter 1 is page 1: {}", pages[intro]);
}

// spec: DEV-059
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_the_guide_sample_thesis_compiles_with_the_koma_set() {
    use super::fonts::FontInput;
    crate::env_lock::hold();
    let root = mounted_root();
    let vault = test_dir::TestDir::new_in(&root, "guide-koma");
    let (_, mut set) = super::thesis_set_tests::import_thesis(&vault);
    set.settings.language = Language::En;
    for id in ["thesis-book", "thesis-report"] {
        let (pages, tex) = compile_guide_sample(&set, id, &[("author", "Ada Example")], Some(&FontInput::default()));
        check_guide_sample(id, &pages, &tex);
        // no empty page: every page has text beyond its page number and a running head
        for (n, p) in pages.iter().enumerate() {
            let words = p.trim_end_matches(|c: char| "ivxlc".contains(c) || c.is_ascii_digit());
            assert!(words.chars().count() > 24, "{id}: page {} is empty but for a running head: {p}\n{pages:?}", n + 1);
        }
        assert!(pages[0].contains("Writingathesisfromplainnotes") && pages[0].contains("AdaExample") && pages[0].contains("ExampleUniversity"), "{id}: the title page: {}", pages[0]);
    }
}

// spec: DEV-059
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_the_guide_sample_thesis_compiles_with_tuda() {
    crate::env_lock::hold();
    let set = super::sets_env_tests::the_set();
    let (pages, tex) = compile_guide_sample(&set, "thesis", &[("department", "ce"), ("reviewer", "Prof. Sample Supervisor")], None);
    check_guide_sample("tuda thesis", &pages, &tex);
}

/// A book of two chapters that refer to each other, to a section and to an equation, compiled with the headings numbered or
/// not: the text of its PDF without spaces, what the compile says, and the `main.tex`.
fn compile_referring_book(numbered: bool) -> (String, Vec<String>, String) {
    use super::writer_tests::temp_vault;
    let set = thesis_set_in(Language::En);
    let files: [(&str, &[u8]); 3] = [
        ("Book/Book.md", b"---\ntitle: The Book\norder: [One, Two]\nlanguage: en\n---\nThe book starts with @sec:one.\n"),
        ("Book/One.md", b"# One {#sec:one}\n\nSee @sec:two.\n\n$$ a = b $$ {#eq:e}\n"),
        ("Book/Two.md", b"# Two {#sec:two}\n\n## Inner {#sec:inner}\n\nBack to @sec:one, @sec:inner and @eq:e.\n"),
    ];
    let (_, dir) = temp_vault(if numbered { "refs-env-on" } else { "refs-env-off" }, &[]);
    for (name, bytes) in &files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let v = crate::vault::Vault::open(&dir).unwrap();
    let plan = crate::pdf::book::plan(&v, std::path::Path::new("Book")).unwrap();
    let opts = ExportOptions { numbered_headings: numbered, ..ExportOptions::for_note() };
    let doc = write_book(&BookRequest { vault: &v, plan: &plan, opts: &opts, set: &set, kind: &set.kinds[0].1, fields: &fields(&[("author", "Ada")]), fonts: None }).unwrap_or_else(|e| panic!("{e}"));
    let engine = container_engine(&mounted_root());
    let owned: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let out = compile_with_set(&set, &doc.tex, &owned, &patient(&engine)).unwrap_or_else(|e| panic!("LuaLaTeX failed: {e}\n{}\n--- main.tex:\n{}", e.log_tail, doc.tex));
    let text: String = page_texts(out.output.pdf).concat().chars().filter(|c| !c.is_whitespace()).collect();
    (text, out.output.warnings, doc.tex)
}

// spec: BOOK-032, BOOK-014, BOOK-020
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_book_refers_to_its_chapters_by_number_when_numbered_and_by_title_when_not() {
    crate::env_lock::hold();
    // numbered: the contents have the chapters' numbers, a reference prints the word and the number, the equations count per chapter
    let (text, warnings, tex) = compile_referring_book(true);
    for want in ["1One", "2Two", "Thebookstartswith", "SeeChapter2.", "Chapter1,Section2.1", "(1.1)"] {
        assert!(text.contains(want), "{want} is not in the PDF text:\n{text}\n--- main.tex:\n{tex}");
    }
    assert!(!text.contains("??") && !text.contains("Rerun") && !warnings.iter().any(|w| w.contains("undefined") || w.contains("stale")), "an unresolved reference: {warnings:?}\n{text}\n{tex}");
    // not numbered: no `??`, the title where the number would be, no `0.1`, and the equations count on
    let (text, warnings, tex) = compile_referring_book(false);
    for want in ["Thebookstartswith", "SeeTwo.", "BacktoOne,Inner", "(1)"] {
        assert!(text.contains(want), "{want} is not in the PDF text:\n{text}\n--- main.tex:\n{tex}");
    }
    assert!(
        !text.contains("??") && !text.contains("0.1") && !text.contains("Rerun") && !warnings.iter().any(|w| w.contains("undefined") || w.contains("stale")),
        "an unresolved reference or a count within a chapter without number: {warnings:?}\n{text}\n{tex}"
    );
}
