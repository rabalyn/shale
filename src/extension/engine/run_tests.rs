//! The run of an engine end to end in process with the test engine (EXT-221, EXT-224 to EXT-226): a helper that speaks the protocol is started, handed a prepared folder, waited for
//! with a counted clock, and its result is checked before it is taken.

use super::folder::{Confinement, InputFolder};
use super::run::{check, check_with, compile, Compile, EngineError, WallClock};
use super::testkit::{engine, latex_engine, launcher as fake, Act, Out, Script, Seen, Ticks, ADDON};
use crate::busy::Cancel;
use crate::extension::launch::Launcher;
use crate::ui_test_support::poll_until;
use serde_json::{json, Value};
use shale_source_protocol::{Diagnostic, DiagnosticLevel, EngineAccepts, EngineCheck, EngineCompile, EngineResult, LatexOptions, TaskProgress, LOG_FILE, MAX_LOG_BYTES, OUT_FILE};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use test_dir::TestDir;

const PDF: &[u8] = b"%PDF-1.7\n%test\n";

fn no_progress(_: &TaskProgress) {}

/// A folder with `main.typ` and the base of its run, for an engine with the limits `wall`, `pages` and `bytes`.
fn rig(tag: &str, limits: (u64, u64, u64)) -> (TestDir, Compile, PathBuf) {
    let dir = TestDir::new(tag);
    let mut input = InputFolder::create(&dir.join("data")).unwrap();
    input.put_text("main.typ", b"= Test").unwrap();
    let base = input.dirs().base.clone();
    (dir, Compile::new(engine(limits.0, limits.1, limits.2), input, Default::default()), base)
}

fn done(pages: u32) -> Value {
    serde_json::to_value(EngineResult::done(pages, Vec::new())).unwrap()
}

fn answering(value: Value, out: Out) -> Script {
    Script { act: Act::Answer(value), out, ..Script::default() }
}

fn rejected(r: Result<super::run::CompiledPdf, EngineError>) -> String {
    match r {
        Err(EngineError::Rejected(why)) => why,
        other => panic!("expected a rejection, got {other:?}"),
    }
}

// spec: EXT-226
#[test]
fn ext_226_a_finished_compile_gives_its_pdf_pages_and_warnings_and_the_folders_are_gone() {
    let (dir, mut job, base) = rig("engine-run-done", (60, 100, 1 << 20));
    let diagnostics = vec![Diagnostic { level: DiagnosticLevel::Warning, file: Some("main.typ".into()), line: Some(3), text: "see [[Private note]]\u{202e} and file:///etc/passwd\nmore".into(), missing: None }];
    let value = serde_json::to_value(EngineResult::done(2, diagnostics)).unwrap();
    let (launcher, seen) = fake(Script { progress: true, ..answering(value, Out::Bytes(PDF.to_vec())) });
    job.input.put_text("refs.bib", b"@book{a}").unwrap();
    let heard = Mutex::new(Vec::new());
    let pdf = compile(launcher, job, &Cancel::default(), &|p| heard.lock().unwrap().push(p.label.clone())).unwrap();
    assert_eq!((pdf.pdf.as_slice(), pdf.pages), (PDF, Some(2)));
    // every text of the helper went through remote_text: links inert, no control or bidi character, one line
    let text = &pdf.diagnostics[0].text;
    assert!(text.contains("\\[[Private note]]") && !text.contains("file:/") && !text.contains('\u{202e}') && !text.contains('\n'), "{text}");
    assert_eq!(heard.lock().unwrap().as_slice(), ["Compiling"]);
    // the helper was told the folders of the run, the entry and the limits, and saw only what was put in
    let p: EngineCompile = seen.params.lock().unwrap().clone().unwrap();
    assert_eq!((p.entry.as_str(), p.engine.as_str(), p.wall_seconds, p.max_pages, p.max_bytes), ("main.typ", "typst", 60, 100, 1 << 20));
    assert!(p.in_dir.ends_with("in") && p.out_dir.ends_with("out") && p.in_dir.starts_with(&*base.to_string_lossy()));
    assert_eq!(seen.input.lock().unwrap().as_slice(), ["main.typ", "refs.bib"]);
    // the folders of the run are removed when it ends
    assert!(!base.exists());
    drop(dir);
}

// spec: EXT-226
#[test]
fn ext_226_a_file_that_fails_a_check_is_dropped_with_a_message_and_the_folders_are_removed() {
    let big = [PDF, &[b'x'; 64]].concat();
    let cases = vec![
        ("none", answering(done(1), Out::Nothing), (60, 10, 1 << 20), "left none"),
        ("text", answering(done(1), Out::Bytes(b"just some text, not a PDF".to_vec())), (60, 10, 1 << 20), "not a PDF"),
        ("bytes", answering(done(1), Out::Bytes(big)), (60, 10, 16), "limit is 16"),
        ("pages", answering(done(5), Out::Bytes(PDF.to_vec())), (60, 3, 1 << 20), "5 pages and the limit is 3"),
        ("link", answering(done(1), Out::Link), (60, 10, 1 << 20), "link"),
        ("nothing-to-take", answering(json!({"outcome": "done", "files": []}), Out::Bytes(PDF.to_vec())), (60, 10, 1 << 20), "not one"),
    ];
    for (name, script, limits, expected) in cases {
        let (_dir, job, base) = rig(&format!("engine-run-refused-{name}"), limits);
        let (launcher, _) = fake(script);
        let why = rejected(compile(launcher, job, &Cancel::default(), &no_progress));
        assert!(why.contains(expected), "{name}: {why}");
        assert!(!base.exists(), "{name}: the folders of the run are removed");
    }
}

// spec: EXT-226
#[test]
fn ext_226_a_result_with_another_file_name_outcome_or_field_is_not_taken() {
    for (name, value) in [("file", json!({"outcome": "done", "files": ["evil.pdf"]})), ("outcome", json!({"outcome": "nope"})), ("field", json!({"outcome": "failed", "extra": 1})), ("shape", json!("done"))] {
        let (_dir, job, base) = rig(&format!("engine-run-bad-result-{name}"), (60, 10, 1 << 20));
        let (launcher, _) = fake(answering(value, Out::Bytes(PDF.to_vec())));
        let why = rejected(compile(launcher, job, &Cancel::default(), &no_progress));
        assert!(why.contains("result is not one"), "{name}: {why}");
        assert!(!base.exists());
    }
}

// spec: EXT-222
#[test]
fn ext_222_a_document_that_did_not_compile_gives_the_first_error_and_all_diagnostics() {
    let diag = |level, text: &str| Diagnostic { level, file: None, line: None, text: text.into(), missing: None };
    let value =
        serde_json::to_value(EngineResult { diagnostics: vec![diag(DiagnosticLevel::Warning, "unused"), diag(DiagnosticLevel::Error, "unknown variable"), diag(DiagnosticLevel::Error, "second")], ..EngineResult::failed("x") }).unwrap();
    let (_dir, job, base) = rig("engine-run-failed", (60, 10, 1 << 20));
    let (launcher, _) = fake(answering(value, Out::Nothing));
    match compile(launcher, job, &Cancel::default(), &no_progress) {
        Err(EngineError::Failed { message, diagnostics, .. }) => {
            assert_eq!(message, "unknown variable");
            assert_eq!(diagnostics.len(), 3);
        }
        other => panic!("{other:?}"),
    }
    assert!(!base.exists());
}

// spec: EXT-221
#[test]
fn ext_221_a_helper_without_the_engines_feature_is_not_asked_to_compile_and_the_reason_says_to_update_together() {
    let (_dir, job, base) = rig("engine-run-no-feature", (60, 10, 1 << 20));
    let (launcher, seen) = fake(Script { features: vec![], ..answering(done(1), Out::Bytes(PDF.to_vec())) });
    match compile(launcher, job, &Cancel::default(), &no_progress) {
        Err(EngineError::Start(why)) => assert!(why.contains("update the add-on and Shale together"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(seen.params.lock().unwrap().is_none(), "engine/compile was never sent");
    assert!(!base.exists());
    // engine/check is not sent either
    let (launcher, seen) = fake(Script { features: vec![], ..Script::default() });
    assert!(matches!(check(launcher, &engine(60, 10, 1 << 20), &Cancel::default(), &WallClock::start()), Err(EngineError::Start(_))));
    assert_eq!(seen.checks.load(Ordering::SeqCst), 0);
}

// spec: EXT-221
#[test]
fn ext_221_engine_check_asks_for_the_version_and_the_fonts_and_cleans_their_texts() {
    let checked = shale_source_protocol::EngineChecked { version: "Test 1.0\u{202e}".into(), fonts: vec!["Sans [[x]]\u{202e}".into(), "Serif".into()] };
    let (launcher, seen) = fake(Script { checked, ..Script::default() });
    let got = check(launcher, &engine(60, 10, 1 << 20), &Cancel::default(), &WallClock::start()).unwrap();
    assert_eq!(seen.checks.load(Ordering::SeqCst), 1);
    assert_eq!(got.version, "Test 1.0");
    assert_eq!(got.fonts, ["Sans \\[[x]]", "Serif"]);
}

// spec: EXT-268, EXT-221
#[test]
fn ext_268_engine_check_of_a_latex_engine_is_told_the_tex_folder_and_one_of_another_engine_is_not() {
    let bin = std::env::temp_dir().join("texlive-bin").display().to_string();
    let (launcher, seen) = fake(Script::default());
    let latex = latex_engine(60, 10, 1 << 20);
    check_with(launcher, &latex, &EngineCheck::latex(&latex.decl.id, &bin), &Cancel::default(), &WallClock::start()).unwrap();
    assert_eq!(seen.check_params.lock().unwrap().clone(), Some(json!({"engine": "latex", "tex_bin": bin})));
    // the plain check of another engine sends the engine alone
    let (launcher, seen) = fake(Script::default());
    check(launcher, &engine(60, 10, 1 << 20), &Cancel::default(), &WallClock::start()).unwrap();
    assert_eq!(seen.check_params.lock().unwrap().clone(), Some(json!({"engine": "typst"})));
    // params that do not fit the engine's input are refused before the helper is started
    for (engine, params) in [(latex_engine(60, 10, 1 << 20), EngineCheck::new("latex")), (engine(60, 10, 1 << 20), EngineCheck::latex("typst", &bin)), (latex_engine(60, 10, 1 << 20), EngineCheck::latex("latex", "relative/bin"))] {
        let (launcher, seen) = fake(Script::default());
        assert!(matches!(check_with(launcher, &engine, &params, &Cancel::default(), &WallClock::start()), Err(EngineError::Start(_))), "{params:?}");
        assert_eq!(seen.checks.load(Ordering::SeqCst), 0);
    }
}

/// A run that ends by the counted clock: the wall limit `wall` and the grace after Cancel `grace`, both in counted seconds.
struct Counted {
    _dir: TestDir,
    job: Compile,
    base: PathBuf,
    seen: Arc<Seen>,
    ticks: Arc<Ticks>,
    launcher: Box<dyn Launcher>,
}

fn counted(tag: &str, wall: u64, grace: u64, script: Script) -> Counted {
    let (dir, mut job, base) = rig(tag, (wall, 10, 1 << 20));
    let (launcher, seen) = fake(script);
    let ticks = Arc::new(Ticks::new(&seen));
    job.clock = Box::new(Arc::clone(&ticks));
    job.cancel_grace = Duration::from_secs(grace);
    Counted { _dir: dir, job, base, seen, ticks, launcher }
}

// spec: EXT-225
#[test]
fn ext_225_the_wall_limit_ends_the_helper_after_a_counted_budget_and_the_folders_are_discarded() {
    let c = counted("engine-run-limit", 3, 10, Script::default());
    match compile(c.launcher, c.job, &Cancel::default(), &no_progress) {
        Err(EngineError::Limit(why)) => assert!(why.contains("3 seconds") && why.contains("ended"), "{why}"),
        other => panic!("{other:?}"),
    }
    // the budget was counted, not timed: the wait looked 4 times while the helper worked (0, 1, 2 and then 3 seconds)
    assert_eq!(c.ticks.looks(), 4);
    // the helper was ended, not only waited for: its connection is gone
    poll_until("the helper has been ended", || c.seen.ended.load(Ordering::SeqCst));
    assert!(!c.base.exists());
}

// spec: EXT-225
#[test]
fn ext_225_cancel_sends_tasks_cancel_and_a_helper_that_stops_answers_cancelled() {
    let c = counted("engine-run-cancel", 600, 10, Script { act: Act::AnswerAfterCancel(json!({"outcome": "cancelled"})), progress: true, ..Script::default() });
    let cancel = Cancel::default();
    let result = compile(c.launcher, c.job, &cancel, &|_| cancel.cancel());
    assert_eq!(result, Err(EngineError::Cancelled));
    assert_eq!(c.seen.got_cancel.load(Ordering::SeqCst), 1);
    assert!(!c.base.exists());
}

// spec: EXT-225
#[test]
fn ext_225_a_helper_that_ignores_cancel_is_ended_after_the_counted_grace() {
    let c = counted("engine-run-ignore-cancel", 600, 2, Script { progress: true, ..Script::default() });
    let cancel = Cancel::default();
    let result = compile(c.launcher, c.job, &cancel, &|_| cancel.cancel());
    assert_eq!(result, Err(EngineError::Cancelled));
    assert!(c.ticks.looks() >= 3, "the grace of 2 counted seconds passed: {}", c.ticks.looks());
    poll_until("the helper has been ended", || c.seen.ended.load(Ordering::SeqCst));
    assert_eq!(c.seen.got_cancel.load(Ordering::SeqCst), 1, "tasks/cancel was sent once");
    assert!(!c.base.exists());
}

// spec: EXT-224
#[test]
fn ext_224_the_helper_reads_the_input_folder_and_writes_the_output_folder_with_no_network_even_when_its_manifest_asks_for_it() {
    let dir = TestDir::new("engine-run-sandbox");
    let input = InputFolder::create(&dir.join("data")).unwrap();
    let e = engine(60, 10, 1 << 20);
    assert!(e.capabilities.network, "the manifest of the test engine asks for the network");
    let c = Confinement::of(input.dirs());
    assert_eq!((c.capabilities.network, c.capabilities.programs), (false, false));
    let mut launcher = crate::extension::launch::ProcessLauncher::new(ADDON, PathBuf::from("shale-source-testengine"), dir.join("data")).unwrap().capabilities(c.capabilities);
    for read in c.read {
        launcher = launcher.reads(read);
    }
    for write in c.write {
        launcher = launcher.writes(write);
    }
    let policy = launcher.policy(&dir.join("data").join("work"));
    let absolute = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
    let (read_in, write_out) = (absolute(input.dirs().input()), absolute(input.dirs().output()));
    assert!(policy.read.contains(&read_in), "the input folder is read");
    assert!(!policy.write.contains(&read_in), "and never written");
    assert!(policy.write.contains(&write_out), "the output folder is written");
    assert!(!policy.network && policy.ports.is_empty());
}

// ---------------------------------------------------------------- the LaTeX engine (EXT-267, EXT-268, EXT-269)

/// A folder with `main.tex` and a scratch folder, for a `latex` engine with the TeX program folder `tex_bin` named by the compile; the base of its run.
fn latex_rig(tag: &str, latex: Option<LatexOptions>) -> (TestDir, Compile, PathBuf) {
    let dir = TestDir::new(tag);
    let mut input = InputFolder::create(&dir.join("data")).unwrap().with_scratch().unwrap();
    input.put_text("main.tex", b"\\documentclass{article}").unwrap();
    let base = input.dirs().base.clone();
    (dir, Compile::new(latex_engine(600, 100, 1 << 20), input, Default::default()).with_latex(latex), base)
}

/// An absolute path of this system for the TeX program folder, built the way the code builds it (DEV-049).
fn bin() -> String {
    std::env::temp_dir().join("texlive-bin").display().to_string()
}

fn tex_options(dir: &TestDir) -> LatexOptions {
    LatexOptions { max_runs: Some(2), tex_trees: vec![dir.join("texmf").display().to_string()], ..LatexOptions::new(&dir.join("tex-bin").display().to_string()) }
}

fn latex_done() -> Value {
    serde_json::to_value(EngineResult { runs: Some(2), font_cache_built: Some(true), files: vec![OUT_FILE.into(), LOG_FILE.into()], ..EngineResult::done(3, Vec::new()) }).unwrap()
}

// spec: EXT-269
#[test]
fn ext_269_a_latex_compile_names_main_tex_the_tex_options_and_a_scratch_folder_that_goes_with_the_run() {
    let dir = TestDir::new("engine-run-latex-wire");
    let options = tex_options(&dir);
    let (dir, job, base) = latex_rig("engine-run-latex", Some(options.clone()));
    let scratch = base.join("scratch");
    assert!(scratch.is_dir(), "the scratch folder is made with the others");
    let (launcher, seen) = fake(answering(latex_done(), Out::PdfAndLog(PDF.to_vec(), b"This is LuaTeX\n".to_vec())));
    let got = compile(launcher, job, &Cancel::default(), &no_progress).unwrap();
    let params = seen.params.lock().unwrap().clone().unwrap();
    let scratch_text = scratch.to_string_lossy().into_owned();
    assert_eq!((params.entry.as_str(), params.latex.as_ref(), params.scratch_dir.as_deref()), ("main.tex", Some(&options), Some(scratch_text.as_str())));
    assert_eq!(seen.input.lock().unwrap().as_slice(), ["main.tex"]);
    // the result: the log, the runs and the font cache come through (EXT-268)
    assert_eq!((got.pages, got.runs, got.font_cache_built, got.log.as_deref()), (Some(3), Some(2), Some(true), Some("This is LuaTeX\n")));
    assert!(!base.exists() && !scratch.exists(), "the scratch folder goes with the run");
    drop(dir);
}

// spec: EXT-268, EXT-269
#[test]
fn ext_268_a_failed_latex_compile_brings_its_log_and_a_log_over_the_limit_is_not_read() {
    let value = serde_json::to_value(EngineResult { files: vec![LOG_FILE.into()], ..EngineResult::failed("Undefined control sequence") }).unwrap();
    let (dir, job, _) = latex_rig("engine-run-latex-failed", Some(LatexOptions::new(&bin())));
    let (launcher, _) = fake(answering(value.clone(), Out::LogOnly(b"! Undefined control sequence.\n\x1b[31mred\x07".to_vec())));
    match compile(launcher, job, &Cancel::default(), &no_progress) {
        Err(EngineError::Failed { message, log, .. }) => {
            assert_eq!(message, "Undefined control sequence");
            assert_eq!(log.as_deref(), Some("! Undefined control sequence.\n[31mred"), "control characters but the line break are gone");
        }
        other => panic!("{other:?}"),
    }
    // a log over the limit is not read: the failure has none, and a finished compile still gives its PDF
    let (_big_dir, job, _) = latex_rig("engine-run-latex-big", Some(LatexOptions::new(&bin())));
    let big = vec![b'x'; usize::try_from(MAX_LOG_BYTES).unwrap() + 1];
    let (launcher, _) = fake(answering(value, Out::LogOnly(big.clone())));
    assert!(matches!(compile(launcher, job, &Cancel::default(), &no_progress), Err(EngineError::Failed { log: None, .. })));
    let (_done_dir, job, _) = latex_rig("engine-run-latex-big-done", Some(LatexOptions::new(&bin())));
    let (launcher, _) = fake(answering(latex_done(), Out::PdfAndLog(PDF.to_vec(), big)));
    let got = compile(launcher, job, &Cancel::default(), &no_progress).unwrap();
    assert_eq!((got.pdf.as_slice(), got.log), (PDF, None));
    drop(dir);
}

// spec: EXT-268, EXT-269
#[test]
fn ext_268_the_options_and_the_result_must_fit_the_kind_of_the_engine() {
    // a latex engine without the options, and a Typst engine with them, are not started
    let (_dir, job, base) = latex_rig("engine-run-latex-none", None);
    let (launcher, seen) = fake(answering(latex_done(), Out::Nothing));
    let err = rejected(compile(launcher, job, &Cancel::default(), &no_progress));
    assert!(err.contains("compile.latex"), "{err}");
    assert!(seen.params.lock().unwrap().is_none() && !base.exists());
    let (_dir, job, _) = rig("engine-run-typst-latex", (60, 10, 1 << 20));
    let (launcher, seen) = fake(answering(done(1), Out::Bytes(PDF.to_vec())));
    let err = rejected(compile(launcher, Compile { latex: Some(LatexOptions::new(&bin())), ..job }, &Cancel::default(), &no_progress));
    assert!(err.contains("compile.latex") && seen.params.lock().unwrap().is_none(), "{err}");
    // a Typst engine that names `main.log`, or says the runs, is refused, and its log is never read
    let (_dir, job, _) = rig("engine-run-typst-log", (60, 10, 1 << 20));
    assert_eq!(job.engine.decl.accepts, EngineAccepts::Typst);
    let (launcher, _) = fake(answering(latex_done(), Out::PdfAndLog(PDF.to_vec(), b"log".to_vec())));
    assert!(rejected(compile(launcher, job, &Cancel::default(), &no_progress)).contains("result"));
}

// spec: EXT-269
#[test]
fn ext_269_the_latex_helper_reads_the_tex_folders_read_only_and_writes_the_scratch_folder_with_no_network() {
    let dir = TestDir::new("engine-run-latex-sandbox");
    let input = InputFolder::create(&dir.join("data")).unwrap().with_scratch().unwrap();
    let latex = tex_options(&dir);
    let c = Confinement::latex(input.dirs(), crate::pdf::tex::confine::engine_read(&latex));
    assert_eq!((c.capabilities.network, c.capabilities.programs), (false, false), "`programs` of the manifest adds read paths and nothing else");
    let mut launcher = crate::extension::launch::ProcessLauncher::new(ADDON, PathBuf::from("shale-source-testengine"), dir.join("data")).unwrap().capabilities(c.capabilities);
    for read in c.read {
        launcher = launcher.reads(read);
    }
    for write in c.write {
        launcher = launcher.writes(write);
    }
    let policy = launcher.policy(&dir.join("data").join("work"));
    let absolute = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
    let (bin, tree) = (absolute(PathBuf::from(&latex.tex_bin)), absolute(PathBuf::from(&latex.tex_trees[0])));
    let (read_in, write_out, scratch) = (absolute(input.dirs().input()), absolute(input.dirs().output()), absolute(input.dirs().scratch()));
    assert!(policy.read.contains(&bin) && policy.read.contains(&tree) && policy.read.contains(&read_in), "the TeX program folder, the TeX trees and the input folder are read");
    assert!(!policy.write.contains(&bin) && !policy.write.contains(&tree) && !policy.write.contains(&read_in), "and none of them is written");
    assert!(policy.write.contains(&write_out) && policy.write.contains(&scratch), "the output and the scratch folder are written");
    assert!(!policy.network && policy.ports.is_empty());
}
