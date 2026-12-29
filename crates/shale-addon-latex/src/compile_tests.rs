//! The compile of the LaTeX engine (EXT-268, EXT-277, TEX-004, TEX-043, TEX-057): the run loop with a fake that replays the logs LuaLaTeX really wrote (`testdata/`), what the
//! answer says (runs, limit, cancel, the cap of the log, the missing file), and the folders. No TeX is needed; the real LuaLaTeX is `env_tests.rs`.

use crate::compile::{compile, compile_until, compile_with};
use crate::fake_tests::{biber, exited, good, lua, Fake, Step, GOOD_LOG};
use shale_source_protocol::{EngineAccepts, EngineCompile, EngineLimits, EngineOutcome, EngineResult, LatexOptions, Ran, RanEnding, LOG_FILE, MAX_LOG_BYTES, OUT_FILE};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;
use test_dir::TestDir;

const MISSING_PACKAGE: &str = include_str!("../testdata/missing-package.log");
const UNDEFINED: &str = include_str!("../testdata/undefined-control-sequence.log");
const RERUN: &str = include_str!("../testdata/rerun-references.log");
const FONT_MISSING: &str = "./main.tex:21: Package fontspec Error: The font \"Foo Serif\" cannot be found.\n! Emergency stop.\n";
const PDF: (&str, &str) = ("main.pdf", "%PDF-1.5 fake pdf ....");

/// A compile of `main` as `main.tex`: the folders `in`, `out` and `bin` below a test folder; the scratch folder is not made (the helper makes it).
struct Setup {
    d: TestDir,
    req: EngineCompile,
}

fn setup(tag: &str, main: &str) -> Setup {
    let d = TestDir::new(&format!("latex-{tag}"));
    for name in ["in", "out", "bin"] {
        std::fs::create_dir_all(d.join(name)).unwrap();
    }
    std::fs::write(d.join("in").join("main.tex"), main).unwrap();
    let path = |name: &str| d.join(name).to_str().unwrap().to_string();
    let mut req = EngineCompile::new("run-1", "latex", "main.tex", &path("in"), &path("out"), &EngineLimits { wall_seconds: 600, max_pages: 2000, max_bytes: 1 << 29 });
    req.latex = Some(LatexOptions::new(&path("bin")));
    Setup { d, req }
}

/// The compile, and the check that its answer is one the host takes.
fn go(s: &Setup, fake: &Fake) -> EngineResult {
    let r = compile(&s.req, Arc::new(AtomicBool::new(false)), fake);
    r.validate_for(&EngineAccepts::Latex).unwrap_or_else(|e| panic!("{e}: {r:?}"));
    r
}

fn texts(r: &EngineResult) -> Vec<String> {
    r.diagnostics.iter().map(|d| d.text.clone()).collect()
}

// spec: EXT-277
#[test]
fn ext_277_an_error_in_a_file_that_tex_names_with_its_whole_path_has_the_path_below_the_input_folder() {
    let s = setup("whole-path", "x\n");
    let whole = Path::new(&s.req.in_dir).join("main.tex");
    let r = go(&s, &Fake::scripted(vec![lua(Box::leak(format!("{}:4: Undefined control sequence.\n", whole.display()).into_boxed_str()), &[], 1)]));
    let d = r.diagnostics.iter().find(|d| d.line.is_some()).expect("an error with a line");
    assert_eq!((d.file.as_deref(), d.line), (Some("main.tex"), Some(4)));
}

// spec: EXT-277
#[test]
fn ext_277_one_good_run_makes_out_pdf_and_main_log_and_says_runs_and_pages() {
    let s = setup("one", "\\documentclass{article}\n");
    let fake = Fake::scripted(vec![good()]);
    let r = go(&s, &fake);
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    assert_eq!((r.runs, r.pages, r.font_cache_built), (Some(1), Some(2), Some(false)));
    assert_eq!(r.files, [OUT_FILE, LOG_FILE]);
    assert_eq!(std::fs::read(s.d.join("out").join(OUT_FILE)).unwrap(), PDF.1.as_bytes());
    assert_eq!(std::fs::read_to_string(s.d.join("out").join(LOG_FILE)).unwrap(), GOOD_LOG);
    assert_eq!(fake.programs(), ["lualatex"]);
    let call = fake.calls().into_iter().find(|c| c.program == "lualatex").unwrap();
    assert_eq!(call.args, ["-interaction=nonstopmode", "-halt-on-error", "-file-line-error", "-no-shell-escape", "./main.tex"]);
    assert_eq!(call.dir, s.d.join("scratch"), "the compile runs in the scratch folder next to the output folder");
    assert_eq!(std::fs::read_to_string(s.d.join("scratch").join("main.tex")).unwrap(), "\\documentclass{article}\n", "main.tex was copied");
}

// spec: EXT-277
#[test]
fn ext_277_the_scratch_folder_of_the_request_is_the_one_used() {
    let mut s = setup("named", "x\n");
    let mine = s.d.join("mine");
    s.req.scratch_dir = Some(mine.to_str().unwrap().to_string());
    let fake = Fake::scripted(vec![good()]);
    assert_eq!(go(&s, &fake).outcome, EngineOutcome::Done);
    assert!(mine.join("main.tex").is_file() && !s.d.join("scratch").exists());
    assert_eq!(fake.calls().last().unwrap().dir, mine);
}

// spec: EXT-277
#[test]
fn ext_277_the_programs_get_the_search_paths_and_a_private_cache_in_the_scratch_folder() {
    let s = setup("env", "x\n");
    std::fs::create_dir_all(s.d.join("in").join("set").join("tex")).unwrap();
    let fake = Fake::scripted(vec![good()]);
    assert_eq!(go(&s, &fake).outcome, EngineOutcome::Done);
    let call = fake.calls().into_iter().find(|c| c.program == "lualatex").unwrap();
    let scratch = s.d.join("scratch");
    assert_eq!(call.var("TEXINPUTS").unwrap(), crate::folder::tex_inputs(&s.d.join("in")).unwrap().to_string_lossy());
    assert_eq!(call.var("BIBINPUTS").unwrap(), crate::folder::bib_inputs(&s.d.join("in")).unwrap().to_string_lossy());
    assert_eq!(call.var("openout_any").as_deref(), Some("p"));
    assert_eq!(call.var("max_print_line").as_deref(), Some("10000"), "a log line with a long path is not broken in two");
    for name in ["TEXMFVAR", "TEXMFCACHE"] {
        assert_eq!(call.var(name).unwrap(), scratch.join("texmf-var").to_string_lossy(), "{name}");
    }
    for name in ["TMPDIR", "TEMP", "TMP"] {
        assert_eq!(call.var(name).unwrap(), scratch.join("tmp").to_string_lossy(), "{name}");
    }
    assert!(scratch.join("texmf-var").is_dir() && scratch.join("tmp").is_dir());
}

// spec: EXT-277
#[test]
fn ext_277_the_cache_of_the_tex_trees_is_copied_never_linked() {
    let mut s = setup("cache", "x\n");
    let tree = s.d.join("tree");
    let names = tree.join("luatex-cache").join("generic").join("names");
    std::fs::create_dir_all(&names).unwrap();
    std::fs::write(names.join("luaotfload-names.lua"), "db").unwrap();
    s.req.latex.as_mut().unwrap().tex_trees = vec![tree.to_str().unwrap().to_string()];
    let fake = Fake::scripted(vec![good()]);
    assert_eq!(go(&s, &fake).outcome, EngineOutcome::Done);
    let copy = s.d.join("scratch").join("texmf-var").join("luatex-cache").join("generic").join("names").join("luaotfload-names.lua");
    assert_eq!(std::fs::read(&copy).unwrap(), b"db");
    std::fs::write(&copy, "changed").unwrap();
    assert_eq!(std::fs::read(names.join("luaotfload-names.lua")).unwrap(), b"db", "the cache of the TeX is left as it is");
}

// spec: EXT-277
#[test]
fn ext_277_the_log_asks_for_more_runs_and_the_font_cache_is_reported() {
    let s = setup("rerun", "x\n");
    let fake = Fake::scripted(vec![lua(RERUN, &[PDF], 0), good()]);
    let r = go(&s, &fake);
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    assert_eq!((r.runs, r.font_cache_built, r.pages), (Some(2), Some(true), Some(2)));
    assert_eq!(fake.programs(), ["lualatex", "lualatex"]);
}

// spec: EXT-277
#[test]
fn ext_277_at_most_max_runs_runs_are_made_and_the_stale_numbers_are_a_warning() {
    let mut s = setup("maxruns", "x\n");
    s.req.latex.as_mut().unwrap().max_runs = Some(2);
    let fake = Fake::always(lua(RERUN, &[PDF], 0));
    let r = go(&s, &fake);
    assert_eq!(r.outcome, EngineOutcome::Done);
    assert_eq!(r.runs, Some(2));
    assert_eq!(fake.programs().len(), 2);
    assert!(texts(&r).iter().any(|t| t.contains("may be stale")), "{:?}", texts(&r));
    assert!(r.diagnostics.iter().all(|d| d.level == shale_source_protocol::DiagnosticLevel::Warning));
}

// spec: EXT-277
#[test]
fn ext_277_biber_runs_when_the_bcf_has_citations_and_runs_follow_it() {
    let s = setup("biber", "x\n");
    const BCF: &str = "<bcf:citekey order=\"1\">shale</bcf:citekey><bcf:datasource type=\"file\" datatype=\"bibtex\">lit.bib</bcf:datasource>";
    let fake = Fake::scripted(vec![lua(GOOD_LOG, &[PDF, ("main.bcf", BCF)], 0), biber(0, "WARN - I didn't find a database entry for 'nokey' (section 0)"), good()]);
    let r = go(&s, &fake);
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    assert_eq!(fake.programs(), ["lualatex", "biber", "lualatex"]);
    assert_eq!(fake.calls().iter().find(|c| c.program == "biber").unwrap().args, ["main"]);
    assert_eq!(r.runs, Some(2));
    assert!(texts(&r).iter().any(|t| t == "citation key 'nokey' was not found in the bibliography"), "{:?}", texts(&r));
}

// spec: EXT-277, JOB-041
#[test]
fn job_041_the_compile_says_each_lualatex_run_and_biber_as_a_step() {
    let s = setup("steps", "x\n");
    const BCF: &str = "<bcf:citekey order=\"1\">shale</bcf:citekey><bcf:datasource type=\"file\" datatype=\"bibtex\">lit.bib</bcf:datasource>";
    let fake = Fake::scripted(vec![lua(GOOD_LOG, &[PDF, ("main.bcf", BCF)], 0), biber(0, ""), good()]);
    let heard = std::sync::Mutex::new(Vec::new());
    let r = compile_with(&s.req, Arc::new(AtomicBool::new(false)), &fake, &|step| heard.lock().unwrap().push(step.to_string()));
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    let max = s.req.latex.as_ref().unwrap().runs();
    assert_eq!(heard.into_inner().unwrap(), [format!("LuaLaTeX run 1 of up to {max}"), "biber".to_string(), format!("LuaLaTeX run 2 of up to {max}")]);
}

// spec: EXT-277
#[test]
fn ext_277_a_bibliography_outside_the_folders_is_refused_and_a_missing_biber_only_warns() {
    let s = setup("biber-bad", "x\n");
    const WEB: &str = "<bcf:citekey>k</bcf:citekey><bcf:datasource type=\"file\">https://example.org/x.bib</bcf:datasource>";
    let r = go(&s, &Fake::scripted(vec![lua(GOOD_LOG, &[PDF, ("main.bcf", WEB)], 0)]));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(texts(&r)[0].contains("cannot be used"), "{:?}", texts(&r));
    let s = setup("biber-gone", "x\n");
    const OK: &str = "<bcf:citekey>k</bcf:citekey><bcf:datasource type=\"file\">lit.bib</bcf:datasource>";
    let gone: Step = Box::new(|_| Err(std::io::Error::other("not found")));
    let r = go(&s, &Fake::scripted(vec![lua(GOOD_LOG, &[PDF, ("main.bcf", OK)], 0), gone]));
    assert_eq!(r.outcome, EngineOutcome::Done);
    assert!(texts(&r).iter().any(|t| t.starts_with("biber could not be started")), "{:?}", texts(&r));
}

// spec: EXT-277
#[test]
fn ext_277_a_missing_package_is_a_diagnostic_with_missing_set_and_the_log_is_left() {
    let s = setup("missing", "x\n");
    let r = go(&s, &Fake::scripted(vec![lua(MISSING_PACKAGE, &[], 1)]));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert_eq!((r.runs, r.pages, r.files.as_slice()), (Some(1), None, [LOG_FILE.to_string()].as_slice()));
    let d = r.diagnostics.iter().find(|d| d.missing.is_some()).expect("a diagnostic with missing");
    assert_eq!((d.missing.as_deref(), d.text.as_str()), (Some("nosuchpackage.sty"), "package nosuchpackage is missing"));
    assert!(!s.d.join("out").join(OUT_FILE).exists());
    assert_eq!(std::fs::read_to_string(s.d.join("out").join(LOG_FILE)).unwrap(), MISSING_PACKAGE);
}

// spec: EXT-277
#[test]
fn ext_277_an_error_has_its_file_and_line_and_no_control_character_reaches_the_host() {
    let s = setup("error", "x\n");
    let r = go(&s, &Fake::scripted(vec![lua(UNDEFINED, &[], 1)]));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    let d = r.diagnostics.iter().find(|d| d.line.is_some()).expect("an error with a line");
    assert_eq!((d.file.as_deref(), d.line, d.text.as_str()), (Some("err.tex"), Some(4), "Undefined control sequence."));
    let s = setup("control", "x\n");
    let r = go(&s, &Fake::scripted(vec![lua("! Bad\u{7}\u{1b}[31m thing.\n", &[], 1)]));
    assert!(r.diagnostics.iter().all(|d| !d.text.chars().any(char::is_control)), "{:?}", r.diagnostics);
    assert!(texts(&r).iter().any(|t| t.contains("Bad")));
}

// spec: EXT-277
#[test]
fn ext_277_a_font_the_host_asked_for_that_tex_cannot_find_is_taken_out_and_the_compile_runs_again() {
    let mut s = setup("font", "\\documentclass{article}\n\\setmainfont{Foo Serif}\n\\begin{document}\n");
    s.req.latex.as_mut().unwrap().font_overrides = vec!["\\setmainfont{Foo Serif}".to_string()];
    let fake = Fake::scripted(vec![lua(FONT_MISSING, &[], 1), good()]);
    let r = go(&s, &fake);
    assert_eq!(r.outcome, EngineOutcome::Done, "{:?}", r.diagnostics);
    assert_eq!(fake.programs(), ["lualatex", "lualatex"]);
    assert_eq!(std::fs::read_to_string(s.d.join("scratch").join("main.tex")).unwrap(), "\\documentclass{article}\n\\begin{document}\n");
    assert_eq!(std::fs::read_to_string(s.d.join("in").join("main.tex")).unwrap(), "\\documentclass{article}\n\\setmainfont{Foo Serif}\n\\begin{document}\n", "the input folder is not touched");
    assert!(texts(&r).iter().any(|t| t.contains("Foo Serif") && t.contains("template's font")), "{:?}", texts(&r));
    // a font that is not one of the lines is a failure
    let s = setup("font-own", "x\n");
    let r = go(&s, &Fake::scripted(vec![lua(FONT_MISSING, &[], 1)]));
    assert_eq!(r.outcome, EngineOutcome::Failed);
}

// spec: EXT-277
#[test]
fn ext_277_a_run_that_stops_without_a_word_is_run_again_once() {
    let s = setup("848", "x\n");
    let r = go(&s, &Fake::scripted(vec![lua("", &[], 1), good()]));
    assert_eq!(r.outcome, EngineOutcome::Done);
    assert!(texts(&r).iter().any(|t| t.contains("stopped without saying why once")), "{:?}", texts(&r));
    let s = setup("848-twice", "x\n");
    let r = go(&s, &Fake::scripted(vec![lua("", &[], 1), lua("", &[], 1)]));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(texts(&r).iter().any(|t| t.contains("without saying why, twice")), "{:?}", texts(&r));
}

// spec: EXT-277
#[test]
fn ext_277_a_program_that_cannot_be_started_or_a_compile_without_a_pdf_fails_with_a_word() {
    let s = setup("nostart", "x\n");
    let none: Step = Box::new(|_| Err(std::io::Error::other("no such file")));
    let r = go(&s, &Fake::scripted(vec![none]));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert!(texts(&r)[0].starts_with("lualatex could not be started"), "{:?}", texts(&r));
    let s = setup("nopdf", "x\n");
    let r = go(&s, &Fake::scripted(vec![lua(GOOD_LOG, &[], 0)]));
    assert_eq!(r.outcome, EngineOutcome::Failed);
    assert_eq!(texts(&r)[0], "LuaLaTeX made no PDF");
}

// spec: EXT-277
#[test]
fn ext_277_a_run_that_takes_too_long_is_the_outcome_limit_and_each_run_gets_the_run_limit() {
    let mut s = setup("timeout", "x\n");
    s.req.latex.as_mut().unwrap().run_seconds = Some(7);
    let slow: Step = Box::new(|_| Ok(Ran { ending: RanEnding::TimedOut, tail: String::new() }));
    let fake = Fake::scripted(vec![slow]);
    let r = go(&s, &fake);
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(texts(&r)[0].contains("ran for more than 7 seconds"), "{:?}", texts(&r));
    assert_eq!(fake.calls().iter().find(|c| c.program == "lualatex").unwrap().limit.as_secs(), 7);
    assert!(r.files.is_empty() || r.files == [LOG_FILE]);
}

// spec: EXT-277
#[test]
fn ext_277_the_wall_time_ends_the_compile_before_the_next_program_starts() {
    let s = setup("wall", "x\n");
    let fake = Fake::scripted(vec![good()]);
    let cancel = AtomicBool::new(false);
    let r = compile_until(&s.req, Instant::now(), &cancel, &fake);
    r.validate_for(&EngineAccepts::Latex).unwrap();
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(fake.programs().is_empty(), "no program ran");
    // the limit of a run is cut to what is left of the wall time
    let s = setup("wall-left", "x\n");
    let mut quick = s.req.clone();
    quick.wall_seconds = 5;
    let fake = Fake::scripted(vec![good()]);
    assert_eq!(compile(&quick, Arc::new(AtomicBool::new(false)), &fake).outcome, EngineOutcome::Done);
    assert!(fake.calls().iter().find(|c| c.program == "lualatex").unwrap().limit.as_secs() <= 5);
}

// spec: EXT-277
#[test]
fn ext_277_a_cancel_stops_before_the_next_run_and_after_a_run_that_was_ended() {
    let s = setup("cancel-before", "x\n");
    let fake = Fake::scripted(vec![good()]);
    let cancel = AtomicBool::new(true);
    let r = compile_until(&s.req, Instant::now() + std::time::Duration::from_secs(60), &cancel, &fake);
    r.validate_for(&EngineAccepts::Latex).unwrap();
    assert_eq!(r.outcome, EngineOutcome::Cancelled);
    assert!(fake.programs().is_empty());
    let s = setup("cancel-during", "x\n");
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let ended: Step = Box::new(move |_| {
        flag.store(true, Ordering::SeqCst);
        Ok(exited(0, ""))
    });
    let fake = Fake::scripted(vec![ended]);
    let r = compile_until(&s.req, Instant::now() + std::time::Duration::from_secs(60), &cancel, &fake);
    r.validate_for(&EngineAccepts::Latex).unwrap();
    assert_eq!(r.outcome, EngineOutcome::Cancelled);
    assert!(!s.d.join("out").join(OUT_FILE).exists());
}

// spec: EXT-271
#[test]
fn ext_271_a_run_that_the_starter_ended_as_cancelled_is_the_outcome_cancelled_even_when_the_flag_is_not_seen() {
    let s = setup("cancel-ending", "x\n");
    let ended: Step = Box::new(|_| Ok(Ran { ending: RanEnding::Cancelled, tail: String::new() }));
    let fake = Fake::scripted(vec![ended]);
    let r = go(&s, &fake);
    r.validate_for(&EngineAccepts::Latex).unwrap();
    assert_eq!(r.outcome, EngineOutcome::Cancelled);
    assert!(!s.d.join("out").join(OUT_FILE).exists());
}

// spec: EXT-277
#[test]
fn ext_277_the_log_is_capped_at_the_limit_and_keeps_the_tail() {
    let s = setup("logcap", "x\n");
    let big: Step = Box::new(|dir| {
        let log: String = (0..300_000).map(|i| format!("line {i:07}\n")).collect::<String>() + "Output written on main.pdf (1 page, 20 bytes).\n";
        std::fs::write(dir.join("main.log"), log)?;
        std::fs::write(dir.join("main.pdf"), PDF.1)?;
        Ok(exited(0, ""))
    });
    let r = go(&s, &Fake::scripted(vec![big]));
    assert_eq!(r.outcome, EngineOutcome::Done);
    let kept = std::fs::read(s.d.join("out").join(LOG_FILE)).unwrap();
    assert_eq!(kept.len() as u64, MAX_LOG_BYTES);
    assert!(kept.ends_with(b"Output written on main.pdf (1 page, 20 bytes).\n") && !kept.starts_with(b"line 0000000"), "the front was cut, the tail kept");
}

// spec: EXT-277
#[test]
fn ext_277_the_page_and_byte_limits_of_the_run_are_the_outcome_limit_and_leave_no_pdf() {
    let mut s = setup("pages", "x\n");
    s.req.max_pages = 1;
    let r = go(&s, &Fake::scripted(vec![good()]));
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(texts(&r)[0].contains("2 pages"), "{:?}", texts(&r));
    assert!(!s.d.join("out").join(OUT_FILE).exists());
    let mut s = setup("bytes", "x\n");
    s.req.max_bytes = 10;
    let r = go(&s, &Fake::scripted(vec![good()]));
    assert_eq!(r.outcome, EngineOutcome::Limit);
    assert!(!s.d.join("out").join(OUT_FILE).exists());
}

// spec: EXT-277
#[test]
fn ext_277_a_request_that_makes_no_sense_or_a_scratch_folder_that_is_not_new_is_refused_and_nothing_runs() {
    let s = setup("bad", "x\n");
    let fake = Fake::scripted(vec![good()]);
    let mut no_latex = s.req.clone();
    no_latex.latex = None;
    let mut other = s.req.clone();
    other.engine = "typst".into();
    let mut extra = s.req.clone();
    extra.options.insert("shell".into(), serde_json::json!("x"));
    let mut name = s.req.clone();
    name.entry = "main.sty".into();
    for (n, req) in [no_latex, other, extra, name].into_iter().enumerate() {
        let r = compile(&req, Arc::new(AtomicBool::new(false)), &fake);
        assert_eq!(r.outcome, EngineOutcome::Failed, "request {n}");
    }
    // a scratch folder that has main.tex already is not used
    std::fs::create_dir_all(s.d.join("scratch")).unwrap();
    std::fs::write(s.d.join("scratch").join("main.tex"), "old").unwrap();
    assert_eq!(compile(&s.req, Arc::new(AtomicBool::new(false)), &fake).outcome, EngineOutcome::Failed);
    assert!(fake.programs().is_empty());
}
