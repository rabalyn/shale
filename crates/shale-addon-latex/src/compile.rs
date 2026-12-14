//! One compile (EXT-267, EXT-268, EXT-277; the run loop moved from the host's `pdf/tex/compile.rs`, #1239): `main.tex` of the input folder becomes `out.pdf`
//! in the output folder, under the limits of the run, and the answer is the [`EngineResult`] with the diagnostics of the log.
//!
//! The helper works in the scratch folder: `main.tex` is copied there and LuaLaTeX runs there, then biber when the `.bcf` of a run asks for it, then
//! LuaLaTeX again while the log (or a watched file) asks for it, at most [`LatexOptions::runs`] runs (a run that stopped on a font the host asked for, or
//! that was cut off without a word, does not count). Each program gets at most `run_seconds`, the whole compile at most `wall_seconds`. A
//! cancel is looked at between two runs, and the runner ends the program that runs.

use crate::confine::{self, unsafe_datasource};
use crate::folder::{self, valid_main_name};
use crate::log::{self, Problem};
use crate::ENGINE;
use shale_source_protocol::{
    Diagnostic, DiagnosticLevel, EngineAccepts, EngineCompile, EngineOutcome, EngineResult, LatexOptions, LOG_FILE, MAX_DIAGNOSTICS, MAX_DIAGNOSTIC_FILE, MAX_DIAGNOSTIC_TEXT, MAX_LATEX_RUNS, MAX_LOG_BYTES, OUT_FILE,
};
use shale_source_protocol::{Programs, Ran as Output, RanEnding};
use std::collections::hash_map::DefaultHasher;
use std::ffi::OsString;
use std::hash::{Hash, Hasher};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The files of a run that the next run reads without LaTeX saying so: the table of contents, the lists of figures and tables, the bookmarks of the PDF
/// and the navigation of slides. A run that changes one of them (or makes it) needs another run, as `latexmk` sees it.
const WATCHED: [&str; 6] = ["toc", "lof", "lot", "out", "nav", "snm"];

/// The arguments of every LuaLaTeX run: nothing stops for input, the first error stops the run, errors carry `file:line`, and no program can be started
/// from the document. The file is named with its folder (`./main.tex`): TeX does not search for it, so it is the copy in the scratch folder that is read (the input folder is on
/// `TEXINPUTS` before the working folder, and has a `main.tex` of its own, which the retry without a missing font, TEX-057, did not change).
pub fn lualatex_args(main_tex: &str) -> Vec<String> {
    ["-interaction=nonstopmode", "-halt-on-error", "-file-line-error", "-no-shell-escape"].into_iter().map(String::from).chain([format!("./{main_tex}")]).collect()
}

/// The text with every control character a space, at most `max` characters: what the host gets is the add-on's text (`remote_text`, EXT-017) and it
/// makes it safe again, but the helper sends no control character.
fn clean(text: &str, max: usize) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(max).collect()
}

/// A request that was refused, or a folder that could not be prepared: a failed result, and nothing ran.
fn refused(text: &str) -> EngineResult {
    EngineResult::failed(&clean(text, MAX_DIAGNOSTIC_TEXT))
}

/// How the run loop ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ending {
    /// LuaLaTeX (and biber) are done: whether there is a PDF is for the caller to see.
    Finished,
    Failed,
    Limit,
    Cancelled,
}

/// What the run loop did.
#[derive(Debug)]
pub struct Ran {
    pub ending: Ending,
    /// What went wrong, in a line (empty for `Finished`).
    pub headline: String,
    pub problems: Vec<Problem>,
    /// How many times LuaLaTeX ran.
    pub runs: u32,
    /// The font names database was built in this compile (the first run after an install is slow).
    pub font_cache_built: bool,
    /// What the compile says without failing: a citation key biber did not find, biber missing, numbers that may be stale after the last run.
    pub warnings: Vec<String>,
}

impl Ran {
    fn new() -> Ran {
        Ran { ending: Ending::Finished, headline: String::new(), problems: vec![], runs: 0, font_cache_built: false, warnings: vec![] }
    }

    fn end(mut self, ending: Ending, headline: impl Into<String>, problems: Vec<Problem>) -> Ran {
        self.ending = ending;
        self.headline = headline.into();
        self.problems = problems;
        self
    }
}

/// What the run loop needs of the compile.
pub struct Context<'a> {
    pub programs: &'a dyn Programs,
    pub work: &'a Path,
    pub main_tex: &'a str,
    pub opts: &'a LatexOptions,
    /// The environment of the programs (`confine::prepare`).
    pub env: Vec<(OsString, OsString)>,
    pub deadline: Instant,
    pub cancel: &'a AtomicBool,
    /// Says which step the compile is at ("LuaLaTeX run 2 of up to 4", "biber"), for the task the person sees (JOB-041).
    pub progress: &'a dyn Fn(&str),
}

impl Context<'_> {
    fn stem(&self) -> &str {
        self.main_tex.strip_suffix(".tex").unwrap_or(self.main_tex)
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// The time the next program may take: the limit of one run, or what is left of the whole compile; none when nothing is left.
    fn limit(&self) -> Option<Duration> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        (!left.is_zero()).then(|| left.min(Duration::from_secs(self.opts.run_limit_seconds())))
    }

    fn run(&self, program: &str, args: &[String], limit: Duration) -> std::io::Result<Output> {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        self.programs.run(program, &args, self.work, &self.env, limit, self.cancel)
    }

    fn read(&self, extension: &str) -> Option<Vec<u8>> {
        std::fs::read(self.work.join(format!("{}.{extension}", self.stem()))).ok()
    }

    fn read_log(&self) -> String {
        self.read("log").map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
    }

    /// What the watched files of the work folder hold now, one hash each (none for a file that is not there).
    fn watched_state(&self) -> Vec<Option<u64>> {
        WATCHED.iter().map(|e| self.read(e).map(|b| hash_of(&b))).collect()
    }
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut h = DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// The compile stopped with fontspec's "cannot be found" for a font of the lines the host asked for: write `main.tex` again without those lines
/// (TEX-057). The warnings for the fonts taken out; none when the error is another one, or names a font that is not one of the lines (the template's own).
fn drop_missing_fonts(ctx: &Context, lines: &mut Vec<String>, log_text: &str) -> Option<Vec<String>> {
    let missing = log::missing_fonts(log_text);
    if missing.is_empty() {
        return None;
    }
    let path = ctx.work.join(ctx.main_tex);
    let source = String::from_utf8_lossy(&std::fs::read(&path).ok()?).into_owned();
    let (text, warnings) = log::without_missing(&source, lines, &missing)?;
    std::fs::write(&path, text.as_bytes()).ok()?;
    // every retry takes out at least one line, so there are at most as many as the lines
    lines.retain(|l| text.contains(&format!("{l}\n")));
    Some(warnings)
}

/// What the biber step of [`run_loop`] came to.
enum BiberStep {
    /// biber ran and ended well: the document is run again
    Ran,
    /// biber is not there: no bibliography, but the document is still made
    Missing,
    /// the compile ends here
    Stop(Ending, String, Vec<Problem>),
}

/// Run biber on the control file `bcf` of the last run (the step of the loop that follows a changed control file).
fn biber_step(ctx: &Context, ran: &mut Ran, bcf: &[u8]) -> BiberStep {
    // biber reads the files of the control file only from the folders it is given, and fetches none from the web (SEC-037)
    if let Some(name) = unsafe_datasource(bcf) {
        return BiberStep::Stop(Ending::Failed, format!("the bibliography {name:?} cannot be used: only files of the template and bibliography folders are read"), vec![]);
    }
    let Some(limit) = ctx.limit() else {
        return BiberStep::Stop(Ending::Limit, "the compile reached its time limit".into(), vec![]);
    };
    (ctx.progress)("biber");
    let b = match ctx.run("biber", &[ctx.stem().to_string()], limit) {
        Ok(b) => b,
        Err(e) => {
            ran.warnings.push(format!("biber could not be started ({e}): the PDF has no bibliography. Install biber next to LuaLaTeX, or use the TeX Live that Shale installs."));
            return BiberStep::Missing;
        }
    };
    if ctx.cancelled() || b.ending == RanEnding::Cancelled {
        return BiberStep::Stop(Ending::Cancelled, "the compile was cancelled".into(), vec![]);
    }
    if b.ending == RanEnding::TimedOut {
        return BiberStep::Stop(Ending::Limit, format!("biber ran for more than {} seconds and was stopped", limit.as_secs()), vec![]);
    }
    if !b.success() {
        let mut problems = log::biber_problems(&b.tail);
        if problems.is_empty() {
            problems.push(Problem::plain("biber stopped without saying why"));
        }
        return BiberStep::Stop(Ending::Failed, format!("biber stopped with an error (its log is {}.blg)", ctx.stem()), problems);
    }
    for w in log::biber_warnings(&b.tail) {
        if !ran.warnings.contains(&w) {
            ran.warnings.push(w);
        }
    }
    BiberStep::Ran
}

/// LuaLaTeX and biber until the log is content (the loop of `latexmk`): see the module comment.
pub fn run_loop(ctx: &Context) -> Ran {
    let mut ran = Ran::new();
    let max_runs = u32::from(ctx.opts.runs());
    let mut bcf_seen: Option<u64> = None;
    let mut biber_usable = true;
    // fontspec's "cannot be found" is answered by compiling without the fonts it names, once for each line there is (TEX-057)
    let mut font_lines = ctx.opts.font_overrides.clone();
    let mut font_retries = 0u32;
    // a run that ended without an error line is run again once (#848)
    let mut unexplained_seen = false;
    let args = lualatex_args(ctx.main_tex);
    loop {
        // between two runs is a safe point for Cancel
        if ctx.cancelled() {
            return ran.end(Ending::Cancelled, "the compile was cancelled", vec![]);
        }
        let Some(limit) = ctx.limit() else {
            return ran.end(Ending::Limit, "the compile reached its time limit", vec![]);
        };
        ran.runs += 1;
        (ctx.progress)(&format!("LuaLaTeX run {} of up to {}", ran.runs, max_runs));
        let watched_before = ctx.watched_state();
        let run = match ctx.run("lualatex", &args, limit) {
            Ok(run) => run,
            Err(e) => return ran.end(Ending::Failed, format!("lualatex could not be started ({e}); check the TeX settings"), vec![]),
        };
        let log_text_full = ctx.read_log();
        ran.font_cache_built |= log::built_font_cache(&log_text_full);
        let log_text = if log_text_full.is_empty() { run.tail.clone() } else { log_text_full.clone() };
        if ctx.cancelled() || run.ending == RanEnding::Cancelled {
            return ran.end(Ending::Cancelled, "the compile was cancelled", vec![]);
        }
        if run.ending == RanEnding::TimedOut {
            let headline = format!("LuaLaTeX ran for more than {} seconds and was stopped", limit.as_secs());
            let problems = log::problems(&log_text);
            return ran.end(Ending::Limit, headline, problems);
        }
        if !run.success() {
            let mut problems = log::problems(&log_text);
            if !font_lines.is_empty() {
                if let Some(made) = drop_missing_fonts(ctx, &mut font_lines, &log_text) {
                    font_retries += 1;
                    ran.warnings.extend(made);
                    continue;
                }
            }
            if problems.is_empty() {
                // an exit with no error line in the log: under a heavy load a run is cut off now and then, so it is run once more (#848); a second one
                // says what is known about it
                let code = match run.ending {
                    RanEnding::Exited(code) => code,
                    RanEnding::TimedOut | RanEnding::Cancelled => None,
                };
                let said = log::unexplained_note(code, &log_text_full, &run.tail);
                if !unexplained_seen {
                    unexplained_seen = true;
                    font_retries += 1;
                    ran.warnings.push(format!("LuaLaTeX stopped without saying why once and was run again ({said})"));
                    continue;
                }
                problems.push(Problem::plain(format!("LuaLaTeX stopped without saying why, twice ({said})")));
            }
            return ran.end(Ending::Failed, "LuaLaTeX stopped with an error", problems);
        }
        let mut again = log::asks_rerun(&log_text_full) || watched_before != ctx.watched_state();
        let bcf = ctx.read("bcf").filter(|b| log::bcf_has_citations(b));
        if let (Some(bcf), true) = (bcf, biber_usable) {
            let h = hash_of(&bcf);
            if bcf_seen != Some(h) {
                bcf_seen = Some(h);
                match biber_step(ctx, &mut ran, &bcf) {
                    BiberStep::Ran => again = true,
                    BiberStep::Missing => biber_usable = false,
                    BiberStep::Stop(ending, headline, problems) => return ran.end(ending, headline, problems),
                }
            }
        }
        if !again {
            return ran;
        }
        // the run that stopped on a missing font was not one of the runs the references need
        if ran.runs >= max_runs + font_retries {
            ran.warnings.push(format!("LuaLaTeX was run {} times and still asked for another run: the numbers and references in the PDF may be stale", ran.runs));
            return ran;
        }
    }
}

/// Compile under the limits of the run: its own wall time from now, and `cancel` (set by `tasks/cancel`).
pub fn compile(req: &EngineCompile, cancel: Arc<AtomicBool>, programs: &dyn Programs) -> EngineResult {
    compile_with(req, cancel, programs, &|_| {})
}

/// [`compile`] that says each step it comes to (`progress`, JOB-041).
pub fn compile_with(req: &EngineCompile, cancel: Arc<AtomicBool>, programs: &dyn Programs, progress: &dyn Fn(&str)) -> EngineResult {
    compile_steps(req, Instant::now() + Duration::from_secs(req.wall_seconds), &cancel, programs, progress)
}

/// [`compile`] with the `deadline` it has to be over at (a test gives one that has passed already, so that no test waits for the clock).
pub fn compile_until(req: &EngineCompile, deadline: Instant, cancel: &AtomicBool, programs: &dyn Programs) -> EngineResult {
    compile_steps(req, deadline, cancel, programs, &|_| {})
}

fn compile_steps(req: &EngineCompile, deadline: Instant, cancel: &AtomicBool, programs: &dyn Programs, progress: &dyn Fn(&str)) -> EngineResult {
    if let Err(e) = req.validate_for(&EngineAccepts::Latex) {
        return refused(&format!("the compile request is refused: {e}"));
    }
    if req.engine != ENGINE {
        return refused(&format!("this add-on has no engine {:?}", clean(&req.engine, 64)));
    }
    let Some(opts) = req.latex.as_ref() else { return refused("the compile request has no latex options") };
    if let Some(key) = req.options.keys().next() {
        return refused(&format!("the option {:?} is not one this engine reads", clean(key, 64)));
    }
    if !valid_main_name(&req.entry) {
        return refused(&format!("{:?} is not a usable file name", clean(&req.entry, 64)));
    }
    let (in_dir, out_dir) = (Path::new(&req.in_dir), Path::new(&req.out_dir));
    if !std::fs::symlink_metadata(in_dir).is_ok_and(|m| m.is_dir()) {
        return refused("the input folder is not a folder");
    }
    if !std::fs::symlink_metadata(out_dir).is_ok_and(|m| m.is_dir()) {
        return refused("the output folder is not a folder");
    }
    let Some(scratch) = folder::scratch_dir(req.scratch_dir.as_deref(), out_dir) else { return refused("the output folder has no place for a scratch folder next to it") };
    if let Err(e) = folder::stage(in_dir, &req.entry, &scratch) {
        return refused(&e);
    }
    let (inputs, bib) = match folder::tex_inputs(in_dir).and_then(|i| folder::bib_inputs(in_dir).map(|b| (i, b))) {
        Ok(both) => both,
        Err(e) => return refused(&e),
    };
    let env = match confine::prepare(programs, &scratch, opts, inputs, bib, cancel) {
        Ok(env) => env,
        Err(e) => return refused(&format!("the scratch folder could not be prepared ({e})")),
    };
    let ctx = Context { programs, work: &scratch, main_tex: &req.entry, opts, env, deadline, cancel, progress };
    let ran = run_loop(&ctx);
    finish(&ctx, &ran, req, out_dir)
}

/// The log of the compile (its tail, at most [`MAX_LOG_BYTES`]) as `main.log` in the output folder; whether there is one now.
fn copy_log(ctx: &Context, out_dir: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(ctx.work.join(format!("{}.log", ctx.stem()))) else { return false };
    let Ok(len) = file.metadata().map(|m| m.len()) else { return false };
    if len > MAX_LOG_BYTES && file.seek(SeekFrom::Start(len - MAX_LOG_BYTES)).is_err() {
        return false;
    }
    let mut bytes = Vec::new();
    if file.take(MAX_LOG_BYTES).read_to_end(&mut bytes).is_err() {
        return false;
    }
    write_new(&out_dir.join(LOG_FILE), &bytes).is_ok()
}

/// A file that is there already (a link planted in the folder, a leftover) is never written through.
fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::OpenOptions::new().write(true).create_new(true).open(path).and_then(|mut f| f.write_all(bytes).and_then(|()| f.flush()))
}

/// A file name of a diagnostic: relative, with no drive and no `..`, and not too long.
fn plain_file(file: &str) -> bool {
    !file.is_empty() && file.chars().count() <= MAX_DIAGNOSTIC_FILE && !file.starts_with(['/', '\\']) && !file.contains(':') && !file.chars().any(char::is_control) && file.split(['/', '\\']).all(|p| p != "..")
}

/// A missing file as the protocol takes it: a plain name of at most 128 characters.
fn plain_missing(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 128 && name != "." && name != ".." && !name.contains(['/', '\\', ':']) && !name.chars().any(char::is_control)
}

/// The diagnostic of a problem: the file (a file of the project) and the line of the log, and the file TeX could not find. TeX names a file
/// it found along the search path with its whole path: what lies below one of the `bases` (the work and the input folder) is made relative.
fn diagnostic(level: DiagnosticLevel, p: &Problem, bases: &[&Path]) -> Diagnostic {
    let relative = |f: &str| bases.iter().find_map(|b| Path::new(f).strip_prefix(b).ok()).and_then(Path::to_str).map_or_else(|| f.to_string(), String::from);
    let file = p.file.as_deref().map(relative).map(|f| f.trim_start_matches("./").to_string()).filter(|f| plain_file(f));
    let line = if file.is_some() { p.line.filter(|l| *l > 0) } else { None };
    Diagnostic { level, file, line, text: clean(&p.what(), MAX_DIAGNOSTIC_TEXT), missing: p.missing.clone().filter(|m| plain_missing(m)) }
}

fn text_diagnostic(level: DiagnosticLevel, text: &str) -> Diagnostic {
    Diagnostic { level, file: None, line: None, text: clean(text, MAX_DIAGNOSTIC_TEXT), missing: None }
}

/// The answer: the diagnostics of `ran`, the files, the runs and whether the font cache was built.
fn answer(outcome: EngineOutcome, pages: Option<u32>, ran: &Ran, mut diagnostics: Vec<Diagnostic>, files: Vec<String>) -> EngineResult {
    diagnostics.extend(ran.warnings.iter().map(|w| text_diagnostic(DiagnosticLevel::Warning, w)));
    diagnostics.truncate(MAX_DIAGNOSTICS);
    let runs = u8::try_from(ran.runs.min(u32::from(MAX_LATEX_RUNS))).ok().filter(|n| *n > 0);
    EngineResult { outcome, pages, diagnostics, files, runs, font_cache_built: Some(ran.font_cache_built) }
}

/// What the loop made, as the answer of the compile: the PDF checked against the limits and moved to the output folder, the log copied.
fn finish(ctx: &Context, ran: &Ran, req: &EngineCompile, out_dir: &Path) -> EngineResult {
    let has_log = copy_log(ctx, out_dir);
    let log_files = if has_log { vec![LOG_FILE.to_string()] } else { vec![] };
    let bases = [ctx.work, Path::new(&req.in_dir)];
    let errors = || -> Vec<Diagnostic> {
        let mut all = vec![text_diagnostic(DiagnosticLevel::Error, &ran.headline)];
        all.extend(ran.problems.iter().map(|p| diagnostic(DiagnosticLevel::Error, p, &bases)));
        all
    };
    match ran.ending {
        Ending::Cancelled => return answer(EngineOutcome::Cancelled, None, ran, errors(), log_files),
        Ending::Limit => return answer(EngineOutcome::Limit, None, ran, errors(), log_files),
        Ending::Failed => return answer(EngineOutcome::Failed, None, ran, errors(), log_files),
        Ending::Finished => {}
    }
    let pdf_path = ctx.work.join(format!("{}.pdf", ctx.stem()));
    let size = std::fs::symlink_metadata(&pdf_path).ok().filter(|m| m.is_file()).map(|m| m.len()).filter(|n| *n > 0);
    let Some(size) = size else {
        let log_text = ctx.read_log();
        let mut all = vec![text_diagnostic(DiagnosticLevel::Error, "LuaLaTeX made no PDF")];
        all.extend(log::problems(&log_text).iter().map(|p| diagnostic(DiagnosticLevel::Error, p, &bases)));
        return answer(EngineOutcome::Failed, None, ran, all, log_files);
    };
    let pages = log::pages_of(&ctx.read_log());
    if let Some(n) = pages.filter(|n| u64::from(*n) > req.max_pages) {
        return answer(EngineOutcome::Limit, None, ran, vec![text_diagnostic(DiagnosticLevel::Error, &format!("the document has {n} pages, more than the limit of {}", req.max_pages))], log_files);
    }
    if size > req.max_bytes {
        return answer(EngineOutcome::Limit, None, ran, vec![text_diagnostic(DiagnosticLevel::Error, &format!("the PDF has {size} bytes, more than the limit of {}", req.max_bytes))], log_files);
    }
    if ctx.cancelled() {
        return answer(EngineOutcome::Cancelled, None, ran, vec![text_diagnostic(DiagnosticLevel::Error, "the compile was cancelled")], log_files);
    }
    let copied = std::fs::File::open(&pdf_path).and_then(|mut from| {
        let mut to = std::fs::OpenOptions::new().write(true).create_new(true).open(out_dir.join(OUT_FILE))?;
        std::io::copy(&mut from, &mut to)?;
        to.flush()
    });
    if let Err(e) = copied {
        return answer(EngineOutcome::Failed, None, ran, vec![text_diagnostic(DiagnosticLevel::Error, &format!("{OUT_FILE} could not be written ({e})"))], log_files);
    }
    let mut files = vec![OUT_FILE.to_string()];
    files.extend(log_files);
    answer(EngineOutcome::Done, pages, ran, vec![], files)
}
