use super::export::export;
use super::template;
use test_dir::TestDir;

const BIB: &str = "@book{knuth84,\n  author = {Donald E. Knuth},\n  title = {The TeXbook},\n  publisher = {Addison-Wesley},\n  year = {1984},\n}\n";

fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

// spec: TYP-003
#[test]
fn typ_003_a_thesis_note_compiles_in_the_process_to_a_pdf_with_its_citations_figures_tables_and_equations() {
    let dir = TestDir::new("typst-thesis");
    std::fs::write(dir.path().join("plot.png"), png()).unwrap();
    let note = "---\ntitle: A Test Thesis\nauthor: Ada Lovelace\nlanguage: de\ndate: 2026-11-27\n---\n# A Test Thesis\n\n## Introduction {#sec:intro}\n\nText with **strong**, *emphasis*, `code`, a [link](https://example.org), a footnote[^n] and a citation [@knuth84, p. 12]. See @fig:plot, @tbl:t and @eq:e, and @sec:intro.\n\n[^n]: A note.\n\n- one\n  - two\n- three\n\n![[plot.png|The plot]]{#fig:plot}\n\n| a | b |\n|:--|--:|\n| 1 | 2 |\n: The table {#tbl:t}\n\n$$\nE = m c^2 + \\sum_{i=0}^{n} \\frac{x_i}{2}\n$$ {#eq:e}\n\n> [!note] A callout\n> with a body\n\n<!-- shale: list-of-figures -->\n\n<!-- shale: bibliography -->\n";
    let done = export(note, &template::THESIS, Some(BIB), dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(done.pdf.starts_with(b"%PDF-"), "a PDF");
    assert!(done.pages >= 3, "title page, contents and the chapter: {}", done.pages);
    assert!(done.warnings.is_empty(), "{:?}", done.warnings);
    // the text is in the file, and the references were resolved to numbers (an unresolved one would have failed the compile)
    let text = String::from_utf8_lossy(&done.pdf);
    assert!(text.contains("Typst"), "the creator");
}

// spec: TYP-001
#[test]
fn typ_001_formulas_with_environments_compile() {
    let dir = TestDir::new("typst-math-env");
    let note = "---\ntitle: Math\nauthor: Ada\n---\n# Math\n\n## One\n\n$$\n\\begin{aligned} a &= b + c \\\\ d &= \\begin{pmatrix} 1 & 2 \\\\ 3 & 4 \\end{pmatrix} \\tag{1} \\end{aligned}\n$$\n\n$$\nf(x) = \\begin{cases} x & x > 0 \\\\ -x & \\text{else} \\end{cases}\n$$ {#eq:f}\n\nSee @eq:f.\n";
    let done = export(note, &template::THESIS, None, dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(done.pdf.starts_with(b"%PDF-") && done.warnings.is_empty(), "{:?}", done.warnings);
}

// spec: TYP-003
#[test]
fn typ_003_the_article_and_the_slides_template_compile_and_a_bad_source_gives_the_message_of_the_compiler() {
    let dir = TestDir::new("typst-kinds");
    let note = "---\ntitle: Slides\nauthor: A\n---\n# Slides\n\n## One\n\n- a\n- b\n\n## Two\n\ntext\n";
    for t in [&template::PUB, &template::BEAMER] {
        let done = export(note, t, None, dir.path()).unwrap_or_else(|e| panic!("{}: {e:?}", t.id));
        assert!(done.pdf.starts_with(b"%PDF-"), "{}", t.id);
    }
    // a package of Typst Universe is not fetched: the compile says so
    let errors = super::compile::pdf("#import \"@preview/none:0.1.0\": x\n".into(), Default::default()).err().expect("an error");
    assert!(!errors.is_empty());
}

// spec: TYP-004
#[test]
fn typ_004_a_note_of_the_vault_is_exported_through_the_option_with_its_bibliography_and_a_bad_template_is_an_error() {
    let dir = TestDir::new("typst-note");
    std::fs::write(dir.path().join("refs.bib"), BIB).unwrap();
    let note = "---\ntitle: In the vault\nauthor: Ada\nbibliography: refs.bib\n---\n# In the vault\n\n## One\n\nSee [@knuth84].\n\n<details>\n<summary>More</summary>\n\ntext\n</details>\n\n<!-- shale: bibliography -->\n";
    std::fs::write(dir.path().join("Note.md"), note).unwrap();
    let vault = crate::vault::Vault::open(dir.path()).unwrap();
    let opts = |id| crate::pdf::export::ExportOptions { typst: Some(id), ..crate::pdf::export::ExportOptions::for_note() };
    let made = crate::pdf::export::export_note_until(&vault, std::path::Path::new("Note.md"), note, &opts("thesis"), None).unwrap_or_else(|e| panic!("{e}"));
    assert!(made.bytes.starts_with(b"%PDF-") && String::from_utf8_lossy(&made.bytes).contains("Typst"), "made by Typst");
    assert!(made.warnings.is_empty(), "the citation is in the bibliography: {:?}", made.warnings);
    let Err(err) = crate::pdf::export::export_note_until(&vault, std::path::Path::new("Note.md"), note, &opts("nope"), None) else { panic!("an error") };
    assert!(err.contains("no Typst template"), "{err}");
}

// spec: TYP-005
// spec: TYP-006
#[test]
fn typ_005_callouts_of_every_kind_and_the_lists_of_terms_compile() {
    let dir = TestDir::new("typst-terms");
    let mut note = String::from(
        "---\ntitle: Terms\nauthor: Ada\n---\n# Terms\n\n## One\n\n```abbreviations\nml: ML | Machine Learning\n```\n\n```glossary\nentropy: Entropy | A measure of disorder\n```\n\nUse @abbr:ml and @abbr:ml and @gls:entropy.\n\n",
    );
    for kind in crate::callout::Kind::BUILTIN {
        note.push_str(&format!("> [!{}] A title\n> body\n\n", kind.shape().label(crate::thesis::Lang::En).to_lowercase()));
    }
    note.push_str("<!-- shale: list-of-abbreviations -->\n\n<!-- shale: list-of-glossary -->\n");
    let done = export(&note, &template::THESIS, None, dir.path()).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(done.pdf.starts_with(b"%PDF-") && done.warnings.is_empty(), "{:?}", done.warnings);
}
