//! One compile (TYP-003, EXT-222, EXT-224, EXT-225, EXT-226): a document becomes `out.pdf`, a mistake becomes diagnostics, a limit ends
//! the run, and a name outside the input folder is refused. The limits are counted (pages, bytes) or already passed (the deadline), so no test
//! waits for a clock (DEV-130).

use crate::compile::{civil_from_days, compile, compile_until, parse_date, OPTION_TODAY};
use crate::{folder::Folder, fonts};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{DiagnosticLevel, EngineCompile, EngineLimits, EngineOutcome, EngineResult, OUT_FILE};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;
use test_dir::TestDir;
use typst::foundations::Bytes;
use typst::text::Font;

/// A test folder with the files of `in/` written and an empty `out/`.
fn setup(tag: &str, files: &[(&str, &str)]) -> TestDir {
    let d = TestDir::new(tag);
    for (name, text) in files {
        let path = name.split('/').fold(d.join("in"), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    std::fs::create_dir_all(d.join("in")).unwrap();
    std::fs::create_dir_all(d.join("out")).unwrap();
    d
}

fn request(d: &TestDir, entry: &str) -> EngineCompile {
    let limits = EngineLimits { wall_seconds: 60, max_pages: 100, max_bytes: 50_000_000 };
    EngineCompile::new("run1", "typst", entry, d.join("in").to_str().unwrap(), d.join("out").to_str().unwrap(), &limits)
}

fn run(req: &EngineCompile) -> EngineResult {
    let result = compile(req, Arc::new(AtomicBool::new(false)));
    result.validate().unwrap();
    result
}

fn out_pdf(d: &TestDir) -> PathBuf {
    d.join("out").join(OUT_FILE)
}

fn first_error(r: &EngineResult) -> &str {
    &r.diagnostics.iter().find(|d| d.level == DiagnosticLevel::Error).expect("an error diagnostic").text
}

// spec: EXT-222, TYP-003
#[test]
fn ext_222_a_tiny_document_compiles_to_out_pdf_and_the_answer_names_the_file_and_the_pages() {
    let d = setup("typst-compile-tiny", &[("main.typ", "= Title\n\nHello $x^2 + y^2$ and `code`.\n")]);
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    assert_eq!(r.pages, Some(1));
    assert_eq!(r.files, [OUT_FILE]);
    let pdf = std::fs::read(out_pdf(&d)).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
}

// spec: EXT-222
#[test]
fn ext_222_a_document_that_includes_another_file_of_the_folder_compiles() {
    let d = setup("typst-compile-include", &[("main.typ", "#include \"part.typ\"\n"), ("part.typ", "Part text\n")]);
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
}

// spec: EXT-222
#[test]
fn ext_222_a_syntax_error_gives_a_failed_answer_with_the_file_the_line_and_no_pdf() {
    let d = setup("typst-compile-error", &[("main.typ", "hello\n#unknown_function()\n")]);
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(r.files.is_empty());
    assert_eq!(r.pages, None);
    let error = r.diagnostics.iter().find(|d| d.level == DiagnosticLevel::Error).expect("an error");
    assert_eq!(error.file.as_deref(), Some("main.typ"));
    assert_eq!(error.line, Some(2));
    assert!(error.text.contains("unknown_function"), "{}", error.text);
    assert!(!out_pdf(&d).exists(), "a failed compile leaves no file");
}

// spec: EXT-222
#[test]
fn ext_222_a_missing_entry_fails_with_a_diagnostic() {
    let d = setup("typst-compile-noentry", &[]);
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(!first_error(&r).is_empty());
    assert!(!out_pdf(&d).exists());
}

// spec: EXT-226
#[test]
fn ext_226_more_pages_than_the_limit_ends_the_run_with_the_outcome_limit_and_no_pdf() {
    let d = setup("typst-compile-pages", &[("main.typ", "one\n#pagebreak()\ntwo\n#pagebreak()\nthree\n")]);
    let mut req = request(&d, "main.typ");
    req.max_pages = 2;
    let r = run(&req);
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(first_error(&r).contains("3 pages"), "{}", first_error(&r));
    assert!(r.files.is_empty());
    assert!(!out_pdf(&d).exists());
    req.max_pages = 3;
    assert_eq!(run(&req).outcome, EngineOutcome::Done, "a document of exactly the limit is taken");
}

// spec: EXT-226
#[test]
fn ext_226_a_pdf_larger_than_the_byte_limit_ends_the_run_with_the_outcome_limit_and_no_pdf() {
    let d = setup("typst-compile-bytes", &[("main.typ", "Hello\n")]);
    let mut req = request(&d, "main.typ");
    req.max_bytes = 100;
    let r = run(&req);
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(first_error(&r).contains("bytes"), "{}", first_error(&r));
    assert!(!out_pdf(&d).exists());
}

// spec: EXT-225
#[test]
fn ext_225_a_run_past_its_deadline_ends_with_the_outcome_limit_and_no_pdf() {
    let d = setup("typst-compile-deadline", &[("main.typ", "Hello\n")]);
    // a deadline that has passed already: the world refuses the first file, so no clock is waited for
    let r = compile_until(&request(&d, "main.typ"), Instant::now(), Arc::new(AtomicBool::new(false)));
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(r.diagnostics[0].text.contains("too long"), "{:?}", r.diagnostics);
    assert!(!out_pdf(&d).exists());
}

// spec: EXT-225
#[test]
fn ext_225_a_cancelled_run_ends_with_the_outcome_cancelled_and_no_pdf() {
    let d = setup("typst-compile-cancel", &[("main.typ", "Hello\n")]);
    let r = compile(&request(&d, "main.typ"), Arc::new(AtomicBool::new(true)));
    r.validate().unwrap();
    assert_eq!(r.outcome, EngineOutcome::Cancelled);
    assert!(!out_pdf(&d).exists());
}

// spec: EXT-224
#[test]
fn ext_224_an_entry_outside_the_input_folder_is_refused_and_nothing_is_read_or_written() {
    let d = setup("typst-compile-outside", &[("main.typ", "Hello\n")]);
    std::fs::write(d.join("secret.typ"), "SECRET\n").unwrap();
    for entry in ["../secret.typ", "..", "sub/main.typ", "/etc/passwd", "a\\b.typ", ""] {
        let r = run(&request(&d, entry));
        assert_eq!(r.outcome, EngineOutcome::Failed, "{entry:?}");
        assert!(first_error(&r).contains("refused"), "{entry:?}: {}", first_error(&r));
        assert!(!out_pdf(&d).exists(), "{entry:?}");
    }
}

// spec: EXT-224
#[test]
fn ext_224_a_file_outside_the_input_folder_cannot_be_included() {
    let d = setup("typst-compile-include-out", &[("main.typ", "#include \"../secret.typ\"\n")]);
    std::fs::write(d.join("secret.typ"), "SECRET\n").unwrap();
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(!out_pdf(&d).exists());
}

// spec: EXT-224
#[cfg(unix)]
#[test]
fn ext_224_a_link_in_the_input_folder_is_not_read() {
    let d = setup("typst-compile-link", &[("main.typ", "#include \"link.typ\"\n")]);
    std::fs::write(d.join("secret.typ"), "SECRET\n").unwrap();
    std::os::unix::fs::symlink(d.join("secret.typ"), d.join("in").join("link.typ")).unwrap();
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(!out_pdf(&d).exists());
    std::os::unix::fs::symlink(d.join("secret.typ"), d.join("in").join("entry.typ")).unwrap();
    assert_eq!(run(&request(&d, "entry.typ")).outcome, EngineOutcome::Failed, "a link is no entry either");
}

// spec: EXT-224
#[test]
fn ext_224_a_folder_that_is_not_there_and_an_output_that_is_not_a_folder_fail_before_any_compile() {
    let d = setup("typst-compile-folders", &[("main.typ", "Hello\n")]);
    let mut req = request(&d, "main.typ");
    req.in_dir = d.join("missing").to_str().unwrap().to_string();
    assert_eq!(run(&req).outcome, EngineOutcome::Failed);
    let mut req = request(&d, "main.typ");
    req.out_dir = d.join("nothing").to_str().unwrap().to_string();
    let r = run(&req);
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(first_error(&r).contains("output folder"), "{}", first_error(&r));
}

// spec: EXT-226
#[test]
fn ext_226_an_existing_out_pdf_is_never_written_through() {
    let d = setup("typst-compile-existing", &[("main.typ", "Hello\n")]);
    std::fs::write(out_pdf(&d), "old").unwrap();
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert_eq!(std::fs::read(out_pdf(&d)).unwrap(), b"old");
}

// spec: EXT-223, TYP-010
#[test]
fn ext_223_a_package_the_host_mounted_is_imported_and_one_it_did_not_is_not_found() {
    let files = [
        ("main.typ", "#import \"@preview/demo:0.1.0\": greet\n#greet()\n"),
        ("packages/preview/demo/0.1.0/typst.toml", "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nentrypoint = \"lib.typ\"\n"),
        ("packages/preview/demo/0.1.0/lib.typ", "#let greet() = [Hello from a package]\n"),
        ("other.typ", "#import \"@preview/absent:1.0.0\": x\n"),
        ("local.typ", "#import \"@local/demo:0.1.0\": greet\n"),
    ];
    let d = setup("typst-compile-package", &files);
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    std::fs::remove_file(out_pdf(&d)).unwrap();
    assert_eq!(run(&request(&d, "other.typ")).outcome, EngineOutcome::Failed, "a package the host did not mount is not found");
    assert_eq!(run(&request(&d, "local.typ")).outcome, EngineOutcome::Failed, "only the namespace preview is read");
    assert!(!out_pdf(&d).exists());
}

// spec: EXT-223, TYP-008
#[test]
fn ext_223_the_fonts_of_the_folder_come_before_the_bundled_ones() {
    let d = setup("typst-compile-fonts", &[("main.typ", "Hello\n")]);
    let virgil = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/Virgil.otf");
    std::fs::create_dir_all(d.join("in").join("fonts")).unwrap();
    std::fs::copy(&virgil, d.join("in").join("fonts").join("Virgil.otf")).unwrap();
    std::fs::write(d.join("in").join("fonts").join("notes.txt"), "no font").unwrap();
    let folder = Folder::open(d.join("in").to_str().unwrap()).unwrap();
    let all = fonts::all(&folder);
    let chosen: Vec<Font> = Font::iter(Bytes::new(std::fs::read(&virgil).unwrap())).collect();
    assert!(!chosen.is_empty());
    assert_eq!(all.len(), fonts::bundled().len() + chosen.len(), "the chosen font is added and the file that is no font is not");
    assert_eq!(all[0].info().family, chosen[0].info().family);
    let r = run(&request(&d, "main.typ"));
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
}

// spec: EXT-221, TYP-008
#[test]
fn ext_221_the_bundled_fonts_are_libertinus_stix_and_hack() {
    let families = fonts::bundled_families();
    for wanted in ["Libertinus Serif", "STIX Two Math", "Hack"] {
        assert!(families.iter().any(|f| f == wanted), "{wanted} in {families:?}");
    }
    assert!(families.windows(2).all(|w| w[0] < w[1]), "sorted, each once");
}

// spec: EXT-222
#[test]
fn ext_222_the_option_today_sets_the_date_and_any_other_option_is_refused() {
    let d = setup("typst-compile-today", &[("main.typ", "#assert(datetime.today().year() == 2031)\n#assert(datetime.today().month() == 5)\n")]);
    let mut req = request(&d, "main.typ");
    req.options.insert(OPTION_TODAY.to_string(), "2031-05-06".into());
    assert_eq!(run(&req).outcome, EngineOutcome::Done);
    std::fs::remove_file(out_pdf(&d)).unwrap();
    req.options.insert(OPTION_TODAY.to_string(), "2030-05-06".into());
    assert_eq!(run(&req).outcome, EngineOutcome::Failed, "the assertion sees the other year");
    req.options.insert(OPTION_TODAY.to_string(), "yesterday".into());
    assert!(first_error(&run(&req)).contains("YYYY-MM-DD"));
    req.options.clear();
    req.options.insert("pdf_standard".to_string(), "a-2b".into());
    assert!(first_error(&run(&req)).contains("pdf_standard"));
}

// spec: EXT-222
#[test]
fn ext_222_another_engine_than_typst_is_refused() {
    let d = setup("typst-compile-engine", &[("main.typ", "Hello\n")]);
    let mut req = request(&d, "main.typ");
    req.engine = "latex".to_string();
    let r = run(&req);
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(first_error(&r).contains("latex"));
}

#[test]
fn the_calendar_gives_the_days_of_known_dates() {
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(11_017), (2000, 3, 1));
    assert_eq!(civil_from_days(19_782), (2024, 2, 29));
    assert_eq!(civil_from_days(-1), (1969, 12, 31));
    assert_eq!(parse_date("2024-02-29"), Some((2024, 2, 29)));
    for bad in ["2023-02-29", "2024-2-9", "24-02-09", "2024-02", "2024-02-09-01", "", "x"] {
        assert_eq!(parse_date(bad), None, "{bad:?}");
    }
}
