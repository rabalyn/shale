//! The template sets against the real LuaLaTeX of the container (`tests/tex-env/`, ignored unless
//! asked for: `cargo test -- --ignored tex_env`, `cargo test -- --ignored tex_import`): the pinned
//! tuda-ci archive of the test stack is imported as a local archive (docstrip runs in the
//! container, no network) and a document of every one of the 11 kinds is compiled from the set in
//! the vault, without a logo (the placeholder) and with one.

use super::compile::Options;
use super::compile_tests::container_engine;
use super::engine::Engine;
use super::import::*;
use super::install::{Handle, MIRROR_TRIES};
use super::pdf_text::pictures_drawn;
use super::sets::*;
use crate::git::TreeLock;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// Options for a compile in the container, through the LaTeX add-on in process (`test_addon`) with the TeX of `engine`: a fresh container builds the font database before it starts,
/// which takes long when the machine is busy, so a run may take much longer than in a window.
pub(super) fn patient(engine: &Engine) -> Options {
    Options { timeout: Duration::from_secs(900), compiler: super::test_addon::compiler(&mounted_root(), engine), ..Options::default() }
}

/// The folder the container mounts: the temporary root of the compiles. The vault lives in it
/// too, so the container sees the set's files at the same path.
pub(super) fn mounted_root() -> PathBuf {
    crate::fsutil::private_temp_root("shale-tex").unwrap()
}

pub(super) fn cached_archive() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tex-env/cache/tuda-ci.tar.gz");
    assert!(path.is_file(), "{} is not there: run tests/tex-env/tex-env.sh build", path.display());
    path
}

/// The import of `what` into `vault`, built by the real helper of the LaTeX add-on in process with the TeX of the container (`import_tests::real_helper`, EXT-273).
pub(super) fn request(vault: &Path, what: What, engine: Engine) -> Request {
    // (one run per try: the newest tuda-ci from CTAN may be fetched again from another mirror when the helper cannot read the archive of the first)
    let tries = if what == What::Ctan { MIRROR_TRIES } else { 1 };
    Request { vault: vault.to_path_buf(), what, helpers: (0..tries).map(|_| super::import_tests::real_helper(&mounted_root(), &engine)).collect(), tree: TreeLock::default(), tree_wait: Duration::from_secs(5) }
}

/// The vault with the imported set, made once for all tests of the run.
pub(super) fn imported_vault() -> &'static (PathBuf, Imported) {
    static VAULT: OnceLock<(PathBuf, Imported)> = OnceLock::new();
    VAULT.get_or_init(|| {
        let root = mounted_root();
        let vault = test_dir::TestDir::new_in(&root, "vault");
        let archive = cached_archive();
        let got = import(request(&vault, What::Local(archive), container_engine(&root)), &Handle::default(), &|| {}).unwrap_or_else(|e| panic!("the import failed: {e}"));
        (vault.keep(), got)
    })
}

pub(super) fn the_set() -> SetInfo {
    let (vault, _) = imported_vault();
    scan(vault).into_iter().find(|e| e.id == "tuda").expect("the set tuda").info.unwrap_or_else(|e| panic!("{e}"))
}

/// A small blue PNG, the stand-in for a department's logo: no real logo is in the repository.
pub(super) fn a_department_logo_png() -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(120, 40, image::Rgb([0, 90, 160])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    png.into_inner()
}

/// The imported set with a department logo in its slot (TEX-035), a copy of the vault's set in a
/// vault of its own, made once for all tests of the run.
pub(super) fn the_set_with_a_department_logo() -> SetInfo {
    static VAULT: OnceLock<PathBuf> = OnceLock::new();
    let own = VAULT.get_or_init(|| {
        let (vault, _) = imported_vault();
        let own = test_dir::TestDir::new_in(&mounted_root(), "vault-dept");
        std::fs::create_dir_all(own.join("templates")).unwrap();
        crate::unpack::copy_folder(&vault.join("templates"), &own.join("templates")).unwrap();
        let logo = own.join("department-source.png");
        std::fs::write(&logo, a_department_logo_png()).unwrap();
        let set = read_set("tuda", &own.join("templates/tex/tuda")).unwrap();
        assert_eq!(choose_department_logo(crate::git::TreeGuard::shared_test(), &own, &set, &logo).unwrap(), "department_logo.png");
        own.keep()
    });
    let set = read_set("tuda", &own.join("templates/tex/tuda")).unwrap();
    assert_eq!(set.department_logo.as_deref(), Some("department_logo.png"));
    set
}

/// A logo that is not the placeholder (another grey).
fn a_real_logo() -> Vec<u8> {
    String::from_utf8(placeholder_logo_pdf()).unwrap().replace("0.75 g", "0.20 g").into_bytes()
}

fn pdf_title_and_pages(pdf: Vec<u8>) -> (Option<String>, usize) {
    let doc = hayro::hayro_syntax::Pdf::new(pdf).unwrap_or_else(|e| panic!("not a readable PDF: {e:?}"));
    // a text string of a PDF: UTF-16 with a byte order mark, else (nearly) Latin-1
    let text = |b: &[u8]| match b.strip_prefix(&[0xFE, 0xFF]) {
        Some(utf16) => String::from_utf16_lossy(&utf16.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect::<Vec<_>>()),
        None => b.iter().map(|&c| c as char).collect(),
    };
    (doc.metadata().title.as_ref().map(|t| text(t)).filter(|t| !t.is_empty()), doc.pages().len())
}

// spec: TEX-006, TEX-021, TEX-005
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_the_pinned_tuda_ci_archive_is_imported_with_docstrip_and_every_class_of_the_kinds_exists() {
    crate::env_lock::hold();
    // the archive of the cache is the pinned one
    let bytes = std::fs::read(cached_archive()).unwrap();
    verify_sha256(&bytes, tuda().upstream.sha256.as_deref().unwrap()).expect("the cached archive is the pinned one");
    let (vault, got) = imported_vault();
    assert_eq!((got.id.as_str(), got.name.as_str(), got.kinds, got.replaced, got.logo_needed), ("tuda", "TU Darmstadt (tuda-ci)", 11, false, true));
    assert_eq!(got.version.as_deref(), Some("4.06"), "read from the class that docstrip made");
    let set = the_set();
    assert_eq!((set.kinds.len(), set.problems.len(), set.logo.clone()), (11, 0, LogoStatus::Missing), "{:?}", set.problems);
    for (id, kind) in &set.kinds {
        assert!(set.dir.join("tex").join(format!("{}.cls", kind.class)).is_file(), "kind {id}: class {} is not in tex/", kind.class);
    }
    // the generated files are in the set, the sources and the demos are not, and nothing of the logo
    for f in ["tudapub.cls", "tudabeamer.cls", "tudaletter.cls", "tudasciposter.cls", "tudacolors.def", "tudafonts.sty", "beamerthemeTUDa.sty", "tuda-a4paper.clo"] {
        assert!(set.dir.join("tex").join(f).is_file(), "{f}");
    }
    assert!(!set.dir.join("tex/tuda-ci.dtx").exists() && !set.dir.join("examples").exists() && !set.dir.join("logo").exists() && !set.dir.join("tex/tuda_logo.pdf").exists());
    assert_eq!(set.meta.source, Source::Local { path: cached_archive().to_string_lossy().into_owned() });
    let _ = vault;
}

/// Compile every kind of the set and say what failed.
fn compile_every_kind(set: &SetInfo, expect_placeholder: bool) {
    compile_every_kind_with(set, expect_placeholder, false);
}

/// The same, with or without the department logo in the sample documents.
fn compile_every_kind_with(set: &SetInfo, expect_placeholder: bool, department_logo: bool) {
    let root = mounted_root();
    let engine = container_engine(&root);
    let mut failed = vec![];
    for (id, kind) in &set.kinds {
        let doc = sample_document(kind, &set.settings, department_logo);
        match compile_with_set(set, &doc, &[], &patient(&engine)) {
            Err(e) => failed.push(format!("{id}: {e}\n{}\n--- the document:\n{doc}", e.log_tail)),
            Ok(out) => {
                if out.placeholder_logo != expect_placeholder {
                    failed.push(format!("{id}: placeholder_logo is {}", out.placeholder_logo));
                }
                let (title, pages) = pdf_title_and_pages(out.output.pdf);
                if pages == 0 {
                    failed.push(format!("{id}: the PDF has no page"));
                }
                // the title is in the PDF's metadata where the class sets it from \title
                if let Some(t) = title {
                    if !t.contains("Shale test page") && !matches!(id.as_str(), "letter") {
                        failed.push(format!("{id}: the PDF's title is {t:?}"));
                    }
                }
                eprintln!("kind {id}: {pages} page(s)");
            }
        }
    }
    assert!(failed.is_empty(), "{} of {} kinds failed:\n{}", failed.len(), set.kinds.len(), failed.join("\n=====\n"));
}

// spec: TEX-005, TEX-007, TEX-026, TEX-027
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_every_kind_of_the_imported_tuda_set_compiles_with_the_placeholder_logo() {
    crate::env_lock::hold();
    let set = the_set();
    assert_eq!(set.logo, LogoStatus::Missing, "no logo in the slot");
    compile_every_kind(&set, true);
    assert!(!set.dir.join("logo").exists(), "the placeholder is not written into the vault");
}

// spec: TEX-005, TEX-007, TEX-026, TEX-027
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_every_kind_of_the_imported_tuda_set_compiles_with_a_logo_in_the_slot_and_german_settings() {
    crate::env_lock::hold();
    // a copy of the vault's set with a logo, in German with another accent colour
    let (vault, _) = imported_vault();
    let root = mounted_root();
    let own = test_dir::TestDir::new_in(&root, "vault-logo");
    std::fs::create_dir_all(own.join("templates")).unwrap();
    crate::unpack::copy_folder(&vault.join("templates"), &own.join("templates")).unwrap();
    let logo = own.join("logo-source.pdf");
    std::fs::write(&logo, a_real_logo()).unwrap();
    let set = read_set("tuda", &own.join("templates/tex/tuda")).unwrap();
    assert_eq!(choose_logo(crate::git::TreeGuard::shared_test(), &own, &set, &logo).unwrap(), "tuda_logo.pdf");
    let mut set = read_set("tuda", &own.join("templates/tex/tuda")).unwrap();
    assert_eq!(set.logo, LogoStatus::Present("tuda_logo.pdf".into()));
    set.settings = SetSettings { accent: "3b".into(), language: Language::De, department: "Fachbereich Informatik & Co".into(), author: "Ada & Bob".into(), logo: set.settings.logo.clone(), department_logo: None, ..SetSettings::default() };
    compile_every_kind(&set, false);
}

// spec: TEX-035, TEX-027
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_every_kind_with_a_department_logo_compiles_and_the_pdf_shows_the_logo_where_the_kind_has_a_place() {
    crate::env_lock::hold();
    let set = the_set_with_a_department_logo();
    // an empty slot is no warning and no placeholder (the TU logo's is still the placeholder)
    let empty = the_set();
    assert!(empty.department_logo.is_none() && empty.department_logo_text().is_none());
    let engine = container_engine(&mounted_root());
    let mut failed = vec![];
    for (id, kind) in &set.kinds {
        let pictures = |department_logo: bool| {
            let doc = sample_document(kind, &set.settings, department_logo);
            match compile_with_set(&set, &doc, &[], &patient(&engine)) {
                Ok(out) => Ok(pictures_drawn(out.output.pdf)),
                Err(e) => Err(format!("{id} (department logo {department_logo}): {e}\n{}\n--- the document:\n{doc}", e.log_tail)),
            }
        };
        match (pictures(false), pictures(true)) {
            (Ok(without), Ok(with)) => {
                let has_place = !kind.department_logo.is_empty();
                eprintln!("kind {id}: {without} picture(s) without, {with} with the department logo");
                if has_place && with <= without || !has_place && with != without {
                    failed.push(format!("{id}: {without} pictures without the department logo and {with} with it (the kind has a place: {has_place})"));
                }
            }
            (a, b) => failed.extend([a.err(), b.err()].into_iter().flatten()),
        }
    }
    assert!(failed.is_empty(), "{} of {} kinds failed:\n{}", failed.len(), set.kinds.len(), failed.join("\n=====\n"));
    // the same, in German with another accent colour and a TeX special character in the settings
    let mut german = set.clone();
    german.settings = SetSettings { accent: "3b".into(), language: Language::De, department: "Fachbereich Informatik & Co".into(), author: "Ada & Bob".into(), ..set.settings.clone() };
    compile_every_kind_with(&german, true, true);
}

// spec: TEX-006
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_a_re_import_of_the_cached_archive_keeps_the_logo_and_the_settings() {
    crate::env_lock::hold();
    let root = mounted_root();
    let vault = test_dir::TestDir::new_in(&root, "vault-again");
    let req = || request(&vault, What::Local(cached_archive()), container_engine(&root));
    import(req(), &Handle::default(), &|| {}).unwrap();
    let dir = vault.join("templates/tex/tuda");
    std::fs::write(dir.join("settings.toml"), "accent = \"4c\"\nlanguage = \"de\"\n").unwrap();
    std::fs::create_dir_all(dir.join("logo")).unwrap();
    std::fs::write(dir.join("logo/tuda_logo.pdf"), a_real_logo()).unwrap();
    let again = import(req(), &Handle::default(), &|| {}).unwrap();
    assert!(again.replaced && again.kinds == 11);
    assert_eq!(std::fs::read_to_string(dir.join("settings.toml")).unwrap(), "accent = \"4c\"\nlanguage = \"de\"\n");
    assert_eq!(std::fs::read(dir.join("logo/tuda_logo.pdf")).unwrap(), a_real_logo());
    assert!(vault.join(".trash").is_dir(), "the old set is in the trash");
}

// spec: TEX-006
#[test]
#[ignore = "needs the network and the container: tests/tex-env/tex-env.sh build"]
fn tex_import_the_pinned_preset_is_downloaded_from_github_checked_by_its_sha_and_laid_out() {
    crate::env_lock::hold();
    let root = mounted_root();
    let vault = test_dir::TestDir::new_in(&root, "vault-github");
    let got = import(request(&vault, What::Catalogue(tuda()), container_engine(&root)), &Handle::default(), &|| {}).unwrap_or_else(|e| panic!("the preset import failed: {e}"));
    assert_eq!((got.id.as_str(), got.kinds, got.version.as_deref()), ("tuda", 11, Some("4.06")));
    let set = scan(&vault).remove(0).info.unwrap();
    assert_eq!(set.meta.source, tuda().source());
    assert!(set.dir.join("tex/tudapub.cls").is_file() && set.kinds.len() == 11);
    // the same files as the archive of the test stack gives
    let cached = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tex-env/cache/tuda-ci.tar.gz")).ok();
    if let Some(c) = cached {
        assert_eq!(crate::digest::sha256_hex(&c), tuda().upstream.sha256.clone().unwrap());
    }
}

// spec: TEX-006
#[test]
#[ignore = "needs the network and the container: tests/tex-env/tex-env.sh build"]
fn tex_import_the_newest_tuda_ci_from_ctan_is_imported_and_its_test_page_compiles() {
    crate::env_lock::hold();
    let root = mounted_root();
    let vault = test_dir::TestDir::new_in(&root, "vault-ctan");
    let engine = container_engine(&root);
    let got = import(request(&vault, What::Ctan, engine.clone()), &Handle::default(), &|| {}).unwrap_or_else(|e| panic!("the CTAN import failed: {e}"));
    assert_eq!((got.id.as_str(), got.kinds), ("tuda", 11));
    eprintln!("CTAN has tuda-ci {:?}", got.version);
    let set = scan(&vault).remove(0).info.unwrap();
    assert_eq!(set.meta.source, Source::Ctan { url: CTAN_URL.into() });
    assert_eq!(super::sets_ui::what_for(&set.meta), Some(What::Ctan));
    let (id, kind) = test_kind(&set).unwrap();
    let out = compile_with_set(&set, &sample_document(kind, &set.settings, false), &[], &patient(&engine)).unwrap_or_else(|e| panic!("kind {id}: {e}\n{}", e.log_tail));
    assert!(out.placeholder_logo && out.output.pdf.starts_with(b"%PDF"));
}

/// The TU Darmstadt entry of the catalogue: the pinned preset.
fn tuda() -> &'static super::catalogue::Entry {
    super::catalogue::entry("tuda").unwrap()
}

// spec: TEX-096
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_the_doctoral_cover_of_the_imported_tuda_set_is_english_for_an_english_set_and_german_for_a_german_one() {
    crate::env_lock::hold();
    let set = the_set();
    let kind = &set.kinds.iter().find(|(id, _)| id == "phd").unwrap().1;
    let engine = container_engine(&mounted_root());
    let cover = |language: Language| -> String {
        let settings = SetSettings { language, ..set.settings.clone() };
        let out = compile_with_set(&set, &sample_document(kind, &settings, false), &[], &patient(&engine)).unwrap_or_else(|e| panic!("{e}\n{}", e.log_tail));
        super::pdf_text::page_texts(out.output.pdf).into_iter().next().unwrap().chars().filter(|c| !c.is_whitespace()).collect()
    };
    let english = cover(Language::En);
    assert!(english.contains("Submitteddoctoralthesis") && english.contains("Dateofsubmission") && !english.contains("Vorgelegte") && !english.contains("Erlangung"), "{english}");
    let german = cover(Language::De);
    assert!(german.contains("Vorgelegte") && german.contains("Erlangung"), "{german}");
}

// spec: TEX-113, TEX-114
#[test]
#[ignore = "needs the container: tests/tex-env/tex-env.sh build"]
fn tex_env_every_kind_of_the_imported_tuda_set_compiles_a_small_note_with_only_the_fields_it_marks_as_required() {
    crate::env_lock::hold();
    let mut set = the_set();
    // nothing of the set's settings fills a box, so a field that the class needs and the manifest does not mark as required
    // is empty and the class says so (`You did not provide reviewer data for the title.`)
    set.settings.author.clear();
    set.settings.department.clear();
    let note = "---\ntitle: Only the required fields\nauthor: Ada Example\n---\n# First chapter\n\nA few words so that the page is not empty.\n\n## A section\n\nSome more words.\n";
    let (vault, _dir) = super::writer_tests::temp_vault("required-only", &[("Plan.md", note.as_bytes())]);
    let engine = container_engine(&mounted_root());
    let opts = crate::pdf::export::ExportOptions::for_note();
    let mut failed = vec![];
    for (id, kind) in &set.kinds {
        // the title and the author are in the note; the other required fields are given as the person types them into the dialog
        let given = super::catalogue_tests::fill_required_fields(kind);
        let request = super::writer::Request { vault: &vault, rel: Path::new("Plan.md"), text: note, opts: &opts, set: &set, kind, fields: &given, fonts: None };
        let doc = match super::writer::write(&request) {
            Ok(doc) => doc,
            Err(e) => {
                failed.push(format!("{id}: the writer stopped: {e}"));
                continue;
            }
        };
        let files: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
        match compile_with_set(&set, &doc.tex, &files, &patient(&engine)) {
            Err(e) => failed.push(format!("{id}: LuaLaTeX stopped: {e}\n{}\n--- the required fields of the kind: {:?}\n--- main.tex:\n{}", e.log_tail, given.keys().collect::<Vec<_>>(), doc.tex)),
            Ok(out) => {
                let (_, pages) = pdf_title_and_pages(out.output.pdf);
                if pages == 0 {
                    failed.push(format!("{id}: the PDF has no page"));
                }
                eprintln!("kind {id}: {pages} page(s) from the required fields {:?}", given.keys().collect::<Vec<_>>());
            }
        }
    }
    assert!(failed.is_empty(), "{} of {} kinds failed with only their required fields (mark what the class needs as `required = true`):\n{}", failed.len(), set.kinds.len(), failed.join("\n=====\n"));
}
