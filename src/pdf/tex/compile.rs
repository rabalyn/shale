//! Compiling a document with LuaLaTeX and biber (TEX-004): what the export hands to the LaTeX add-on and what comes back. The run loop itself (LuaLaTeX as often as the log asks for,
//! biber, the log turned into problems, the private font cache, the sandbox) is the add-on's (`crates/shale-addon-latex`, EXT-277, ADR-0078); this file has the options of a
//! compile, the [`Job`] the export prepares, and the shape of what a failure looks like to the person ([`CompileError`], [`Problem`]).

use super::addon::{Job, Slot};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::fonts::FontOverride;

/// The most runs of LuaLaTeX for one document.
pub const MAX_RUNS: u32 = 4;

/// How long one run of LuaLaTeX or biber may take.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(120);

/// How to compile.
#[derive(Clone, Debug)]
pub struct Options {
    /// The time one run of LuaLaTeX or biber may take (the add-on keeps to it, up to its own ceiling).
    pub timeout: Duration,
    /// The most runs of LuaLaTeX.
    pub max_runs: u32,
    /// Bibliography files (`.bib`) linked into the input folder under their own names, for `\addbibresource` (TEX-043).
    pub bib_files: Vec<PathBuf>,
    /// Set to stop the compile: the add-on is asked to cancel and ends the running program and everything it started.
    pub cancel: Option<Arc<AtomicBool>>,
    /// The font lines of `main.tex` that the writer added (TEX-054). When LuaLaTeX stops because fontspec cannot find one of these fonts, the add-on takes the lines of the
    /// missing fonts out and starts again, once for each (TEX-057).
    pub fonts: Vec<FontOverride>,
    /// Says which step the compile is at ("LuaLaTeX run 2 of up to 4", "biber") on the busy task it runs under (JOB-041).
    pub progress: Option<crate::busy::Labeller>,
    /// The compiler that makes the PDF: one ticket of the LaTeX add-on, made where the add-ons are (`latex_engine`). Without one the compile says the add-on is not ready.
    pub compiler: Slot,
}

impl Default for Options {
    fn default() -> Self {
        Options { timeout: RUN_TIMEOUT, max_runs: MAX_RUNS, bib_files: vec![], cancel: None, fonts: vec![], progress: None, compiler: Slot::default() }
    }
}

/// What a compile made.
#[derive(Debug)]
pub struct CompileOutput {
    pub pdf: Vec<u8>,
    /// How many times LuaLaTeX ran.
    pub runs: u32,
    /// The font names database was built in this compile (the first run after an install is slow).
    pub font_cache_built: bool,
    /// What the export should say without failing: a citation key biber did not find, biber missing (the PDF has no bibliography), numbers that may be stale after the last
    /// run (TEX-043).
    pub warnings: Vec<String>,
}

/// One problem found in a log or in what biber said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
    /// The file, from `-file-line-error`.
    pub file: Option<String>,
    pub line: Option<u32>,
    /// The file TeX could not find (`foo.sty`).
    pub missing: Option<String>,
}

impl Problem {
    /// "main.tex:12: Undefined control sequence." or "package foo is missing".
    pub fn text(&self) -> String {
        let what = match &self.missing {
            Some(m) => missing_text(m),
            None => self.message.clone(),
        };
        match (&self.file, self.line) {
            (Some(f), Some(l)) => format!("{}:{l}: {what}", f.trim_start_matches("./")),
            _ => what,
        }
    }
}

/// What TeX and luaotfload say when a font cannot be loaded although it is named right: the installation's fonts or its font names database are incomplete (#362). Compared in
/// lower case.
const FONT_LOADING: [&str; 2] = ["not loadable", "metric data not found"];

impl Problem {
    /// Whether this is a font that could not be loaded (`Font \TU/lmr/m/n/10.95=[lmroman10-regular]:+tlig; not loadable: …`), not a font that does not exist (fontspec's
    /// "cannot be found").
    pub fn is_font_loading(&self) -> bool {
        let m = self.message.to_lowercase();
        FONT_LOADING.iter().any(|p| m.contains(p))
    }
}

/// "package foo is missing" for `foo.sty`.
fn missing_text(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    match file.rsplit_once('.').map(|(_, e)| e) {
        Some("sty") => format!("package {stem} is missing"),
        Some("cls") => format!("class {stem} is missing"),
        _ => format!("file {file} is missing"),
    }
}

/// Why a compile failed: a headline, the problems, and the end of the log.
#[derive(Debug)]
pub struct CompileError {
    pub headline: String,
    pub problems: Vec<Problem>,
    pub log_tail: String,
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.headline)?;
        for p in &self.problems {
            write!(f, "\n- {}", p.text())?;
        }
        if self.font_problem() {
            write!(f, "\n{FONT_HINT}")?;
        }
        Ok(())
    }
}

/// What a font-loading problem means, in plain words (#362).
pub const FONT_HINT: &str =
    "A font could not be loaded: the fonts of this TeX installation or its font names database look incomplete. `luaotfload-tool --update --force` rebuilds the database, and Settings → LaTeX can install TeX Live again.";

impl CompileError {
    /// A failure with a headline and nothing else: no problem, no log.
    pub fn said(headline: impl Into<String>) -> CompileError {
        CompileError { headline: headline.into(), problems: vec![], log_tail: String::new() }
    }

    /// Whether a problem is a font that could not be loaded (see [`Problem::is_font_loading`]).
    pub fn font_problem(&self) -> bool {
        self.problems.iter().any(Problem::is_font_loading)
    }
}

/// A file name that is safe on the command line: no folders, no leading `-` or `\`, and only letters, digits, `_`, `-` and `.`.
pub fn valid_main_name(name: &str) -> bool {
    name.ends_with(".tex") && name.len() > 4 && !name.starts_with(['-', '.']) && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// The separator of TeX's search paths (kpathsea's `ENV_SEP`): `;` on Windows, `:` elsewhere.
pub const SEARCH_PATH_SEP: char = if cfg!(windows) { ';' } else { ':' };

/// The debug setting `SHALE_TEX_FAILED_LOGS=<folder>`: a failed compile copies its log there (the tail of 2 MB the add-on gives back, EXT-268), so a failure that does not come
/// again can still be read (#327).
pub const FAILED_LOGS_VAR: &str = "SHALE_TEX_FAILED_LOGS";

/// Write `log` into `folder` as `<pid>-<n>-main.log` (the folder is made when needed). Errors are ignored: keeping a log must never change what a compile reports.
pub fn keep_failed_log(folder: &Path, log: &str) {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    if std::fs::create_dir_all(folder).is_err() {
        return;
    }
    let to = folder.join(format!("{}-{}-main.log", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
    let _ = crate::fsutil::create_new(&to, log.as_bytes());
}

/// What the export says when no compiler was made for it (a window or a command that made none).
pub const NO_COMPILER: &str = "The LaTeX add-on is not ready: close this dialog and try again";

/// Compile the job to a PDF with the compiler of its options: one add-on run (EXT-267). After a failure its log is kept when `SHALE_TEX_FAILED_LOGS` names a folder (done by the
/// compiler, which has the log).
pub fn compile(job: &Job<'_>) -> Result<CompileOutput, CompileError> {
    let compiler = job.opts.compiler.take().ok_or_else(|| CompileError::said(NO_COMPILER))?;
    compiler.compile(job)
}

/// The small document of the check in Settings → LaTeX (and of the font cache after an install): the fonts and packages the templates stand on, and a bibliography, so that
/// LuaLaTeX and biber are both tried.
pub const TEST_DOCUMENT: &str = "\\documentclass{scrartcl}\n\\usepackage{fontspec}\n\\setmainfont{XCharter}\n\\setsansfont{Roboto}\n\\usepackage[backend=biber]{biblatex}\n\\addbibresource{test.bib}\n\\begin{document}\n\\section{Shale}\nHello from \\textsf{LuaLaTeX}. \\cite{shale}\n\\printbibliography\n\\end{document}\n";

/// The bibliography of [`TEST_DOCUMENT`].
pub const TEST_BIB: &str = "@book{shale,\n  author = {Lovelace, Ada},\n  title = {Notes},\n  year = {1843},\n}\n";

/// Compile the test document with `compiler`.
pub fn compile_test_document(compiler: Slot) -> Result<CompileOutput, CompileError> {
    let opts = Options { compiler, ..Options::default() };
    compile(&Job { source: TEST_DOCUMENT, files: &[("test.bib", TEST_BIB.as_bytes())], set: None, placeholder_logo: None, opts: &opts })
}
