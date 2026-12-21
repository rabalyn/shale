use super::compile::{Job, Slot};
use super::export::export as export_with;
use super::fonts::Selection;
use super::reads::Reads;
use super::template;
use test_dir::TestDir;

/// The engine of one compile of a test: the Typst add-on served in process, its folders below `dir` (a ticket serves one compile, so a test that compiles twice asks twice).
pub(super) fn engine(dir: &std::path::Path) -> Slot {
    super::test_engine::slot(&dir.join("engine-data"))
}

/// What the export may read, with `engine` to compile it.
pub(super) fn reads<'a>(dir: &'a std::path::Path, engine: &'a Slot) -> Reads<'a> {
    Reads { root: dir, web: &[], cancel: None, engine: Some(engine), vault: None, people: None }
}

/// A note through Typst in the default fonts.
fn export(text: &str, template: &template::Template, bib: Option<&str>, dir: &std::path::Path) -> Result<super::compile::Compiled, Vec<String>> {
    let engine = engine(dir);
    export_with(text, template, bib, dir, &reads(dir, &engine), &Selection::default(), None)
}

/// Compile the Typst source `source` alone.
fn compile_source(source: &str, dir: &std::path::Path, cancel: Option<&crate::busy::Cancel>) -> Result<super::compile::Compiled, Vec<String>> {
    let engine = engine(dir);
    super::compile::pdf(Job { source: source.into(), files: Default::default(), fonts: &[], packages: None, cancel, engine: Some(&engine) })
}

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

/// The names of the fonts of a PDF of Typst, whose font dictionaries are in compressed object streams: the `FontName`s and `BaseFont`s of the file and of
/// every stream that inflates.
pub(super) fn base_fonts(pdf: &[u8]) -> Vec<String> {
    let mut texts = vec![String::from_utf8_lossy(pdf).into_owned()];
    let mut at = 0;
    while let Some(start) = pdf[at..].windows(7).position(|w| w == b"stream\n") {
        let from = at + start + 7;
        let Some(len) = pdf[from..].windows(9).position(|w| w == b"endstream") else { break };
        if let Ok(inflated) = miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[from..from + len]) {
            texts.push(String::from_utf8_lossy(&inflated).into_owned());
        }
        at = from + len;
    }
    let mut names: Vec<String> = Vec::new();
    for text in &texts {
        for key in ["/BaseFont", "/FontName"] {
            for part in text.split(key).skip(1) {
                let name: String = part.trim_start().strip_prefix('/').unwrap_or("").chars().take_while(|c| !c.is_whitespace() && !"/>[]".contains(*c)).collect();
                if !name.is_empty() && !names.contains(&name) {
                    names.push(name);
                }
            }
        }
    }
    names
}

/// Export `note` through Typst in the fonts the environment has (ADR-0040): the PDF and its warnings.
fn typst_made(e: &crate::pdf::export_fonts_tests::Env, note: &str) -> crate::pdf::export_fonts::Made {
    let opts = crate::pdf::export::ExportOptions { typst: Some("thesis"), engine: Some(super::test_engine::fresh()), ..e.opts(crate::fonts::resolve::Values::default()) };
    e.export(note, &opts)
}

// spec: TYP-008
#[test]
fn typ_008_the_fonts_of_the_export_are_set_and_only_the_bundled_ones_are_embedded_otherwise() {
    use crate::pdf::export_fonts_tests::{family, Env, FOUR};
    // nothing asked: Libertinus Serif for the text (Typst's own default), the math font of Shale for the formula, Hack for code; no New Computer Modern, no DejaVu
    let e = Env::new("typst-default");
    let note = "---\ntitle: T\nauthor: A\n---\n# T\n\n## One\n\nText **bold** and `code` and $x^2$.\n\n```\nlet a = 1;\n```\n";
    let made = typst_made(&e, note);
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);
    let names = base_fonts(&made.bytes);
    assert!(names.iter().any(|n| n.contains("Libertinus")), "{names:?}");
    assert!(names.iter().any(|n| n.contains("STIXTwoMath")), "{names:?}");
    assert!(!names.iter().any(|n| n.contains("NewCM") || n.contains("DejaVu")), "{names:?}");
    // the text, the headings and the code font of the note, from the vault: the faces come from the family
    let e = Env::new("typst-chosen");
    family(&e.root.join("fonts"), "Test Serif", &FOUR);
    family(&e.system, "Test Sans", &[(400, false), (700, false)]);
    family(&e.root.join("fonts"), "Test Mono", &[(400, false)]);
    let note = "---\ntitle: T\nauthor: A\nprint-font: Test Serif\nprint-font-sans: Test Sans\nprint-font-mono: Test Mono\n---\n# T\n\n## One\n\nZplain **Zbold** *Zslant* and `Zcode`.\n";
    let made = typst_made(&e, note);
    assert!(made.warnings.is_empty(), "{:?}", made.warnings);
    let names = base_fonts(&made.bytes);
    for ps in ["TestSerif-400", "TestSerif-700", "TestSerif-400It", "TestSans-700", "TestMono-400"] {
        assert!(names.iter().any(|n| n.ends_with(ps)), "{ps} is embedded: {names:?}");
    }
    // a font that is not there is a warning of the resolver and the default is used
    let made = typst_made(&e, "---\ntitle: T\nauthor: A\nprint-font: No Such Font\n---\n# T\n\n## One\n\ntext\n");
    assert!(made.warnings.iter().any(|w| w.contains("No Such Font")), "{:?}", made.warnings);
    assert!(base_fonts(&made.bytes).iter().any(|n| n.contains("Libertinus")));
    // the words of the built-in PDF: serif is Liberation Serif
    let made = typst_made(&e, "---\ntitle: T\nauthor: A\nprint-font: serif\n---\n# T\n\n## One\n\ntext\n");
    assert!(base_fonts(&made.bytes).iter().any(|n| n.contains("LiberationSerif")), "{:?}", base_fonts(&made.bytes));
}

// spec: TYP-008
#[test]
fn typ_008_the_rules_come_behind_the_templates_show_rule_and_a_package_keeps_its_code_font() {
    use super::fonts::{insert_rules, Selection};
    let sel = Selection { text: Some("A".into()), sans: Some("B".into()), mono: Some("C".into()), ..Default::default() };
    let rules = sel.rules(true);
    assert!(rules.contains("#set text(font: (\"A\", \"Libertinus Serif\"))") && rules.contains("#show heading: set text(font: (\"B\", \"Libertinus Serif\"))"), "{rules}");
    assert!(rules.contains("#show raw: set text(font: (\"C\", \"Hack\"))") && rules.contains("#show math.equation: set text(font: (\"STIX Two Math\""), "{rules}");
    assert_eq!(insert_rules("#import \"t.typ\": t\n#show: t.with(\n  a: 1,\n)\nBody\n", "#set x\n"), "#import \"t.typ\": t\n#show: t.with(\n  a: 1,\n)\n#set x\n\nBody\n");
    // no role asked: the file templates of Shale set code in Hack, a package's own choice stays
    let none = Selection::default();
    assert!(none.rules(true).contains("#show raw: set text(font: \"Hack\")") && !none.rules(false).contains("raw"), "{}", none.rules(false));
    assert!(!none.rules(true).contains("#set text") && !none.rules(true).contains("heading"));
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
    let errors = compile_source("#import \"@preview/none:0.1.0\": x\n", dir.path(), None).err().expect("an error");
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
    let opts = |id| crate::pdf::export::ExportOptions { typst: Some(id), engine: Some(super::test_engine::fresh()), ..crate::pdf::export::ExportOptions::for_note() };
    let made = crate::pdf::export::export_note_until(&vault, std::path::Path::new("Note.md"), note, &opts("thesis"), None).unwrap_or_else(|e| panic!("{e}"));
    assert!(made.bytes.starts_with(b"%PDF-") && String::from_utf8_lossy(&made.bytes).contains("Typst"), "made by Typst");
    assert!(made.warnings.is_empty(), "the citation is in the bibliography: {:?}", made.warnings);
    let Err(err) = crate::pdf::export::export_note_until(&vault, std::path::Path::new("Note.md"), note, &opts("nope"), None) else { panic!("an error") };
    assert!(err.contains("no Typst template"), "{err}");
}

// spec: TYP-006
// spec: TYP-007
#[test]
fn typ_006_callouts_of_every_kind_and_the_lists_of_terms_compile() {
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

// spec: TYP-011
#[test]
fn typ_011_a_template_of_the_catalogue_is_imported_from_the_store_and_without_it_the_package_is_not_found() {
    use super::packages::Store;
    use super::packages_tests::{fixture_archive, fixture_entry, Fake};
    use crate::digest::sha256_hex;
    let dir = TestDir::new("typst-universe");
    let archive = fixture_archive();
    let entry = fixture_entry(&sha256_hex(&archive));
    let template = entry.template();
    let note = "---\ntitle: From a package\nauthor: Ada Lovelace\nmatriculation: 1234567\ndate: 2026-11-28\nlanguage: de\n---\n# From a package\n\n## One\n\nText with a formula $x^2$.\n";
    // the source imports the package by its pinned version and fills the arguments, the number bare
    let written = super::writer::write(note, &super::writer::Options { template, bib_file: "refs.bib", bib_keys: None });
    assert!(
        written.source.starts_with(
            "#import \"@preview/fixture-thesis:0.1.0\": thesis\n#show: thesis.with(\n  title: \"From a package\",\n  lang: \"de\",\n  author: \"Ada Lovelace\",\n  number: 1234567,\n  date: datetime(year: 2026, month: 11, day: 28),\n)\n"
        ),
        "{}",
        written.source
    );
    // not installed: the compiler does not find the package
    let empty = Store::new(dir.path().join("empty"));
    let (e1, e2, e3) = (engine(dir.path()), engine(dir.path()), engine(dir.path()));
    let errors = export_with(note, template, None, dir.path(), &reads(dir.path(), &e1), &Selection::default(), Some(&empty)).err().expect("an error");
    assert!(errors.iter().any(|e| e.contains("not found") || e.contains("fixture-thesis")), "{errors:?}");
    let errors = export_with(note, template, None, dir.path(), &reads(dir.path(), &e2), &Selection::default(), None).err().expect("an error without a store");
    assert!(!errors.is_empty());
    // installed through the store: the same note compiles with the package's function
    let store = Store::new(dir.path().join("store"));
    store.install(&entry, &Fake::new(archive), &std::sync::atomic::AtomicBool::new(false)).unwrap_or_else(|e| panic!("{e}"));
    let done = export_with(note, template, None, dir.path(), &reads(dir.path(), &e3), &Selection::default(), Some(&store)).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(done.pdf.starts_with(b"%PDF-") && done.warnings.is_empty(), "{:?}", done.warnings);
    // the message of an export of a template that is not installed names the button
    let said = super::packages::not_installed(&entry);
    assert!(said.contains("Fixture thesis") && said.contains("Install"), "{said}");
}

// spec: TYP-010
#[test]
fn typ_010_an_archive_of_the_registry_with_dot_slash_names_installs_and_compiles() {
    use super::packages::Store;
    use super::packages_tests::{fixture_entry, Fake, LIB, MANIFEST};
    use crate::digest::sha256_hex;
    use crate::unpack_tests::{tar_entry, tar_gz};
    let dir = TestDir::new("typst-dot-archive");
    // packages.typst.org packs the folder with `tar czf x.tar.gz .`: the first entry is "./", the others "./name"
    let archive = tar_gz(&[tar_entry("./", b'5', b""), tar_entry("./typst.toml", b'0', MANIFEST.as_bytes()), tar_entry("./lib.typ", b'0', LIB.as_bytes())]);
    let entry = fixture_entry(&sha256_hex(&archive));
    let store = Store::new(dir.path().join("store"));
    store.install(&entry, &Fake::new(archive), &std::sync::atomic::AtomicBool::new(false)).unwrap_or_else(|why| panic!("{why}"));
    assert!(store.installed(&entry) && store.dir(&entry.package).join("lib.typ").is_file());
    let note = "---\ntitle: Dots\nauthor: Ada Lovelace\nmatriculation: 1\n---\n# Dots\n\n## One\n\nText.\n";
    let engine = engine(dir.path());
    let done = export_with(note, entry.template(), None, dir.path(), &reads(dir.path(), &engine), &Selection::default(), Some(&store)).unwrap_or_else(|why| panic!("{why:?}"));
    assert!(done.pdf.starts_with(b"%PDF-"));
}

// spec: SYNC-099
#[test]
fn sync_099_a_picture_that_is_an_lfs_pointer_stops_the_typst_export_and_says_what_to_do() {
    let dir = TestDir::new("typst-pointer");
    std::fs::write(dir.path().join("plot.png"), crate::git::lfs::test_pointer(3_000_000)).unwrap();
    let errors = export("# T\n\n![[plot.png|The plot]]\n", &template::THESIS, None, dir.path()).err().expect("refused");
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].contains("“plot.png” is not downloaded (3 MB)") && errors[0].contains("download it in Shale"), "{errors:?}");
}

// spec: SEC-089, EXT-225
#[test]
fn sec_089_a_cancel_stops_the_compile_and_without_one_the_same_document_is_made() {
    let dir = TestDir::new("typst-cancel");
    let cancel = crate::busy::Cancel::default();
    cancel.cancel();
    let errors = compile_source("= A\n", dir.path(), Some(&cancel)).err().expect("cancelled");
    assert_eq!(errors, [crate::pdf::export::CANCELLED]);
    // without a cancel the same document is made
    assert!(compile_source("= A\n", dir.path(), None).is_ok());
}

// spec: EXT-221
#[test]
fn ext_221_an_export_without_an_engine_says_the_add_on_is_not_ready_and_a_ticket_serves_one_compile() {
    let dir = TestDir::new("typst-no-engine");
    let job = |engine| Job { source: "= A\n".into(), files: Default::default(), fonts: &[], packages: None, cancel: None, engine };
    let errors = super::compile::pdf(job(None)).err().expect("no engine");
    assert!(errors[0].contains("add-on is not ready"), "{errors:?}");
    let engine = engine(dir.path());
    assert!(super::compile::pdf(job(Some(&engine))).is_ok());
    let errors = super::compile::pdf(job(Some(&engine))).err().expect("the ticket was used");
    assert!(errors[0].contains("add-on is not ready"), "{errors:?}");
    // (the folders of the compile are gone: nothing is left below the data folder)
    let left: Vec<_> = std::fs::read_dir(dir.path().join("engine-data").join("shale").join("engines")).map(|d| d.flatten().collect()).unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}
