//! The built-in thesis set of KOMA-Script (TEX-051): imported from Shale's assets without a
//! download, its kinds, settings and files, the kinds in the export dialog and the guided setup.
//! Against LuaLaTeX and biber: `thesis_env_tests.rs`.

use super::import::{import, Request, What};
use super::install::Handle;
use super::sets::{scan, KindManifest, Language, LogoStatus, Mapping, SetInfo, Source};
use super::sets_tests::vault;
use std::path::Path;

/// The thesis set imported into the vault `v`, and read from it.
pub(super) fn import_thesis(v: &Path) -> (super::import::Imported, SetInfo) {
    let req = Request { vault: v.to_path_buf(), what: What::Thesis, engine: None, tree: crate::gitsync::TreeLock::default(), tree_wait: std::time::Duration::from_millis(200) };
    let got = import(&req, &Handle::default(), &|| {}).unwrap_or_else(|e| panic!("the import failed: {e}"));
    let set = scan(v).into_iter().find(|e| e.id == "thesis").expect("the set thesis").info.unwrap_or_else(|e| panic!("{e}"));
    (got, set)
}

// spec: TEX-051, TEX-005, TEX-006
#[test]
fn tex_051_the_thesis_set_is_imported_from_the_assets_without_a_download() {
    let v = vault("tex051-import");
    // no TeX is needed and nothing is fetched: the files are Shale's own
    let (got, set) = import_thesis(&v);
    assert_eq!(got, super::import::Imported { id: "thesis".into(), name: "Thesis (KOMA-Script)".into(), version: Some("1.0".into()), kinds: 2, replaced: false, logo_needed: false, packages: vec![] });
    assert!(got.notice().contains("imported: 2 document kinds") && !got.notice().contains("logo"), "{}", got.notice());
    let dir = v.join("templates/tex/thesis");
    for file in ["set.toml", "settings.toml", "README.md", "tex/shale-thesis.sty", "kinds/thesis-book.toml", "kinds/thesis-report.toml"] {
        assert!(dir.join(file).is_file(), "{file} is in templates/tex/thesis");
    }
    assert!(!dir.join("logo").exists(), "the set needs no logo");
    assert_eq!(set.meta.source, Source::Builtin);
    assert_eq!((set.meta.name.as_str(), set.meta.version.as_deref(), set.meta.logo_file.as_deref()), ("Thesis (KOMA-Script)", Some("1.0"), None));
    assert_eq!(set.meta.imported_at, crate::mail::store::today_string());
    assert_eq!(set.logo, LogoStatus::NotNeeded);
    assert!(set.problems.is_empty(), "{:?}", set.problems);
    assert_eq!(set.kinds.iter().map(|(id, k)| (id.as_str(), k.class.as_str(), k.mapping)).collect::<Vec<_>>(), [("thesis-book", "scrbook", Mapping::Book), ("thesis-report", "scrreprt", Mapping::Book)]);
    assert!(Source::Builtin.describe().contains("built into Shale"));
    assert_eq!(super::sets_ui::what_for(&set.meta), Some(What::Thesis), "Update set imports it again from Shale");
    // a set that is there is updated: the person's settings stay, the old files go to the trash
    std::fs::write(dir.join("settings.toml"), "language = \"de\"\nauthor = \"Ada\"\n").unwrap();
    std::fs::write(dir.join("tex/shale-thesis.sty"), "% changed by hand\n").unwrap();
    let (again, set) = import_thesis(&v);
    assert!(again.replaced && again.notice().contains("updated"), "{again:?}");
    assert_eq!((set.settings.language, set.settings.author.as_str(), set.settings.font.as_str()), (Language::De, "Ada", ""), "the person's file is kept as it was");
    assert!(std::fs::read_to_string(dir.join("tex/shale-thesis.sty")).unwrap().contains("\\ProvidesPackage{shale-thesis}"), "the files of Shale are written again");
    assert!(v.join(".trash").is_dir(), "the old set is in the vault's trash");
    std::fs::remove_dir_all(&v).unwrap();
}

// spec: TEX-051, TEX-059, TEX-045, TEX-044
#[test]
fn tex_051_the_settings_of_the_set_have_the_citation_style_the_caption_places_and_the_fonts() {
    let v = vault("tex051-settings");
    let (_, set) = import_thesis(&v);
    let s = &set.settings;
    assert_eq!((s.citation_style.as_str(), s.table_caption.as_str(), s.figure_caption.as_str(), s.language), ("authoryear", "above", "below", Language::En));
    assert!(s.check().is_ok(), "{:?}", s.check());
    // the set's own fonts, in the place of TEX-059 (TeX Live fonts, found by name)
    assert_eq!((s.font.as_str(), s.font_sans.as_str(), s.font_mono.as_str()), ("XCharter", "Roboto", ""));
    let fonts = s.fonts();
    assert_eq!((fonts.text.as_deref(), fonts.sans.as_deref(), fonts.mono), (Some("XCharter"), Some("Roboto"), None));
    // everything the set needs is in the packages the managed TeX Live installs
    let packages = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/tex/packages.txt")).unwrap();
    let listed: Vec<&str> = packages.lines().filter(|l| !l.starts_with('#')).flat_map(|l| l.split_whitespace()).collect();
    for needed in ["koma-script", "xcharter", "roboto", "biblatex", "biber", "cleveref", "caption", "csquotes", "babel-german", "babel-english", "microtype", "glossaries-extra", "fontspec"] {
        assert!(listed.contains(&needed), "{needed} is in assets/tex/packages.txt");
    }
    let text = std::fs::read_to_string(v.join("templates/tex/thesis/settings.toml")).unwrap();
    for want in ["citation_style = \"authoryear\"", "table_caption = \"above\"", "figure_caption = \"below\"", "font = \"XCharter\"", "font_sans = \"Roboto\""] {
        assert!(text.contains(want), "{want} in {text}");
    }
    std::fs::remove_dir_all(&v).unwrap();
}

// spec: TEX-051, TEX-018
#[test]
fn tex_051_the_kinds_have_a_title_page_with_the_fields_and_load_what_they_need() {
    let v = vault("tex051-kinds");
    let (_, set) = import_thesis(&v);
    for (id, class) in [("thesis-book", "scrbook"), ("thesis-report", "scrreprt")] {
        let k: &KindManifest = &set.kinds.iter().find(|(i, _)| i == id).unwrap().1;
        assert_eq!(k.class, class);
        let fields: Vec<(&str, Option<&str>, bool)> = k.fields.iter().map(|f| (f.key.as_str(), f.command.as_deref(), f.required)).collect();
        assert_eq!(
            fields,
            [("title", Some("title"), true), ("subtitle", Some("subtitle"), false), ("author", Some("author"), true), ("supervisor", Some("supervisor"), false), ("institution", Some("institution"), false), ("date", Some("date"), false)],
            "{id}"
        );
        let head = super::sets::sample_document(k, &set.settings, false);
        assert!(head.contains("\\documentclass[a4paper,11pt,") && head.contains(&format!("]{{{class}}}")) && head.contains("toc=listof"), "{id}: {head}");
        // the language of the set (babel), the quotes, and the title page fields
        for want in ["\\usepackage[english]{babel}", "\\usepackage[autostyle]{csquotes}", "\\usepackage{shale-thesis}", "\\supervisor{Sample supervisor}", "\\institution{Sample institution}"] {
            assert!(head.contains(want), "{id}: {want} in {head}");
        }
        // no package that the thesis preamble of the writer adds itself (biblatex, cleveref, caption, glossaries)
        for not in ["biblatex", "cleveref", "{caption}", "glossaries"] {
            assert!(!head.contains(not), "{id}: {not} is the writer's (TEX-044, TEX-050) in {head}");
        }
        // the report class has no \frontmatter and \mainmatter: the preamble provides them
        assert_eq!(head.contains("\\providecommand{\\frontmatter}{\\pagenumbering{roman}}"), id == "thesis-report", "{id}");
        assert_eq!(head.contains("\\providecommand{\\mainmatter}{\\clearpage\\pagenumbering{arabic}}"), id == "thesis-report", "{id}");
    }
    let sty = std::fs::read_to_string(v.join("templates/tex/thesis/tex/shale-thesis.sty")).unwrap();
    for want in ["\\newcommand*{\\supervisor}", "\\newcommand*{\\institution}", "\\titlehead", "\\publishers", "Betreuer", "Supervisor"] {
        assert!(sty.contains(want), "{want} in shale-thesis.sty");
    }
    std::fs::remove_dir_all(&v).unwrap();
}

// spec: TEX-051, TEX-044, TEX-045, TEX-049
#[test]
fn tex_051_a_book_of_the_set_is_written_with_the_front_matter_the_thesis_preamble_and_the_set_fonts() {
    use super::book::{write_book, BookRequest};
    use super::fonts::FontInput;
    use super::writer_tests::fields;
    let v = vault("tex051-write");
    let (_, set) = import_thesis(&v);
    let (sample, dir) = super::thesis_tests::sample_vault("tex051-sample");
    let plan = crate::pdf::book::plan(&sample, Path::new("Thesis")).unwrap();
    let input = FontInput::default();
    for (id, class) in [("thesis-book", "scrbook"), ("thesis-report", "scrreprt")] {
        let kind = &set.kinds.iter().find(|(i, _)| i == id).unwrap().1;
        let got = write_book(&BookRequest {
            vault: &sample,
            plan: &plan,
            opts: &crate::pdf::export::ExportOptions::for_note(),
            set: &set,
            kind,
            fields: &fields(&[("author", "Ada"), ("supervisor", "Prof. Babbage"), ("institution", "Analytical University")]),
            fonts: Some(&input),
        })
        .unwrap_or_else(|e| panic!("{id}: {e}"));
        let tex = got.tex;
        assert!(tex.contains(&format!("]{{{class}}}")), "{id}: {tex}");
        // the title page fields, written after the class and the helpers
        for want in ["\\author{Ada}", "\\supervisor{Prof. Babbage}", "\\institution{Analytical University}"] {
            assert!(tex.contains(want), "{id}: {want} in {tex}");
        }
        // front, main and appendix matter, biblatex with biber, cleveref, the abbreviations
        for want in ["\\frontmatter\n\\maketitle", "\\mainmatter", "\\appendix", "backend=biber", "{cleveref}", "{glossaries-extra}"] {
            assert!(tex.contains(want), "{id}: {want} in {tex}");
        }
        // the set's font and the one package of each in the order the class, the kind and then the thesis preamble
        assert!(tex.find("\\documentclass").unwrap() < tex.find("{shale-thesis}").unwrap() && tex.find("{shale-thesis}").unwrap() < tex.find("{biblatex}").unwrap(), "{id}: {tex}");
        assert!(tex.matches("[autostyle]{csquotes}").count() == 1, "{id}: csquotes once: {tex}");
        assert!(tex.contains("\\setmainfont{XCharter}") && tex.contains("\\setsansfont{Roboto}") && !tex.contains("\\setmonofont"), "{id}: the fonts of the set (TEX-059): {tex}");
        // the set's caption places: table above, figure below
        assert!(tex.contains("\\captionsetup[table]{position=top}\\captionsetup[figure]{position=bottom}"), "{id}: {tex}");
        assert!(got.warnings.is_empty(), "{id}: {:?}", got.warnings);
    }
    let _ = std::fs::remove_dir_all(dir);
    std::fs::remove_dir_all(&v).unwrap();
}
