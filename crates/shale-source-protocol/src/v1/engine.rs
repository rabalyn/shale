//! The engine contribution point (#1026, ADR-0073, EXT-220 to EXT-222): what the manifest's `[[engines]]` declares and the messages of one
//! compile. An engine is a **compile service**: the host prepares a read-only input folder (EXT-223) and the helper turns it into one file in
//! an output folder. It is a pure function: no vault, no Markdown, no network, no credential. Belongs to the protocol feature `engines`
//! ([`super::feature::ENGINES`]); the methods are used only when both sides list it.
//!
//! * [`EngineDecl`] is one `[[engines]]` entry (EXT-220); [`check_engines`] checks the whole table.
//! * [`EngineCompile`] is the params of `engine/compile` and [`EngineResult`] its answer, the shape named `engine/result` (EXT-222).
//! * [`EngineChecked`] is the answer of `engine/check` (EXT-221).
//! * [`LatexOptions`] are what only a compile of a `latex` engine carries, and the result may then say more (EXT-267, EXT-268, #1239).

use super::importers::{plain_part, MAX_LABEL};
use super::model::Capabilities;
use crate::validate::{check_id, check_key, check_len, check_text, fail, Validate, ValidationError, MAX_ID};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::{Component, Path};

/// `engine/check` (host to helper): the engine's version and the fonts it brings (EXT-221).
pub const ENGINE_CHECK: &str = "engine/check";
/// `engine/compile` (host to helper): one compile; the answer is the [`EngineResult`] (EXT-222).
pub const ENGINE_COMPILE: &str = "engine/compile";
/// `engine/result`: the name of the answer of `engine/compile` ([`EngineResult`], EXT-222). It is listed with the methods so that the host and the helper
/// name the message the same way; the host sends no request of this name.
pub const ENGINE_RESULT: &str = "engine/result";
/// Every method name of the engine point.
pub const ENGINE_METHODS: [&str; 3] = [ENGINE_CHECK, ENGINE_COMPILE, ENGINE_RESULT];

/// The one file an engine leaves in its output folder (EXT-222, EXT-226).
pub const OUT_FILE: &str = "out.pdf";
/// The name of the file the host puts the document to compile in, in the input folder (EXT-223).
pub const MAIN_TYPST: &str = "main.typ";

/// The name of the file the host puts a LaTeX document to compile in, in the input folder (EXT-267).
pub const MAIN_LATEX: &str = "main.tex";
/// The log a `latex` engine may leave in its output folder besides `out.pdf`, for the failure view (EXT-268).
pub const LOG_FILE: &str = "main.log";
/// The most bytes of [`LOG_FILE`]; the host checks the size of the file against it (EXT-268).
pub const MAX_LOG_BYTES: u64 = 2 << 20;

/// How many `[[engines]]` a manifest may declare (EXT-220).
pub const MAX_ENGINES: usize = 4;
/// The most diagnostics of one result (EXT-222).
pub const MAX_DIAGNOSTICS: usize = 200;
/// The longest diagnostic text, in characters (EXT-222).
pub const MAX_DIAGNOSTIC_TEXT: usize = 2000;
/// The longest file name of a diagnostic, in characters (EXT-222).
pub const MAX_DIAGNOSTIC_FILE: usize = 256;
/// The most fonts `engine/check` may list (EXT-221).
pub const MAX_FONTS: usize = 512;
/// The longest name of a font, in characters (EXT-221).
pub const MAX_FONT_NAME: usize = 128;
/// The longest version text of `engine/check`, in characters (EXT-221).
pub const MAX_ENGINE_VERSION: usize = 64;
/// The most entries of `options` of a compile (EXT-222).
pub const MAX_OPTIONS: usize = 32;
/// The most bytes of `options` of a compile as JSON (EXT-222).
pub const MAX_OPTIONS_BYTES: usize = 4096;

/// The most runs of LuaLaTeX one compile may make, and the default (EXT-268).
pub const MAX_LATEX_RUNS: u8 = 4;
/// The limit of one run of the TeX programs when `run_seconds` is not given, in seconds (EXT-268).
pub const DEFAULT_RUN_SECONDS: u64 = 120;
/// The ceiling of `run_seconds` in seconds (EXT-268).
pub const MAX_RUN_SECONDS: u64 = 300;
/// The most lines of `font_overrides` (EXT-268).
pub const MAX_FONT_OVERRIDES: usize = 16;
/// The longest line of `font_overrides`, in characters (EXT-268).
pub const MAX_FONT_OVERRIDE_LINE: usize = 256;
/// The most entries of `tex_trees` (EXT-268).
pub const MAX_TEX_TREES: usize = 16;

/// The wall time a run has when nothing more specific is asked: the 60 seconds of SEC-089.
pub const DEFAULT_WALL_SECONDS: u64 = 60;
/// The ceiling of `wall_seconds` of a manifest (EXT-220); a larger value makes the manifest invalid.
pub const MAX_WALL_SECONDS: u64 = 600;
/// The ceiling of `max_pages` of a manifest (EXT-220).
pub const MAX_PAGES: u64 = 5000;
/// The ceiling of `max_bytes` of a manifest (EXT-220).
pub const MAX_PDF_BYTES: u64 = 1 << 30;

open_enum! {
    /// What an engine makes (EXT-220): only `pdf` is known.
    EngineOutput {
        Pdf = "pdf",
    }
}

open_enum! {
    /// What an engine takes (EXT-220, EXT-267): `typst` and `latex` are known.
    EngineAccepts {
        Typst = "typst",
        Latex = "latex",
    }
}

/// What an engine may use at most, as its manifest says (EXT-220); the host runs it with these values, each at most its ceiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineLimits {
    /// The wall time of one compile in seconds; at the end of it the host ends the helper (EXT-225).
    pub wall_seconds: u64,
    /// The most pages of the result.
    pub max_pages: u64,
    /// The most bytes of the result file.
    pub max_bytes: u64,
}

impl EngineLimits {
    /// Each limit is at least 1 and at most its ceiling; `prefix` names the field in the error.
    fn check(&self, prefix: &str) -> Result<(), ValidationError> {
        for (name, value, ceiling) in [("wall_seconds", self.wall_seconds, MAX_WALL_SECONDS), ("max_pages", self.max_pages, MAX_PAGES), ("max_bytes", self.max_bytes, MAX_PDF_BYTES)] {
            if value == 0 || value > ceiling {
                return Err(fail(&format!("{prefix}.{name}"), format!("is {value}, which is not between 1 and {ceiling}")));
            }
        }
        Ok(())
    }
}

/// One `[[engines]]` entry of a manifest (EXT-220). The key is `<addon-id>/<id>` (EXT-043).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineDecl {
    pub id: String,
    /// Plain text, at most 80 characters.
    pub name: String,
    pub output: EngineOutput,
    pub accepts: EngineAccepts,
    pub limits: EngineLimits,
}

impl Validate for EngineDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        plain_part("engines.id", &self.id)?;
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_LABEL || self.name.chars().any(char::is_control) {
            return Err(fail("engines.name", format!("is not plain text of 1 to {MAX_LABEL} characters")));
        }
        if self.output != EngineOutput::Pdf {
            return Err(fail("engines.output", format!("{:?} is not an output this Shale knows (only \"pdf\")", self.output.as_str())));
        }
        if matches!(self.accepts, EngineAccepts::Other(_)) {
            return Err(fail("engines.accepts", format!("{:?} is not an input this Shale knows (only \"typst\" and \"latex\")", self.accepts.as_str())));
        }
        self.limits.check("engines.limits")
    }
}

/// The engines of a manifest, checked: at most [`MAX_ENGINES`], each valid, no id twice (EXT-220).
pub fn check_engines(list: &[EngineDecl]) -> Result<(), ValidationError> {
    check_len("manifest.engines", list.len(), MAX_ENGINES)?;
    for (i, d) in list.iter().enumerate() {
        d.validate()?;
        if list[..i].iter().any(|o| o.id == d.id) {
            return Err(fail("engines.id", format!("{:?} is declared twice", d.id)));
        }
    }
    Ok(())
}

/// The capability `programs` of a manifest with engines (EXT-267): it is allowed only when every engine accepts `latex`, and then it means that the TeX bin folder
/// and the TeX trees are in the helper's read set. A manifest without engines is not the business of this check.
pub fn check_engine_programs(capabilities: &Capabilities, engines: &[EngineDecl]) -> Result<(), ValidationError> {
    if capabilities.programs && engines.iter().any(|e| e.accepts != EngineAccepts::Latex) {
        return Err(fail("capabilities.programs", "is allowed for an engine only when it accepts \"latex\""));
    }
    Ok(())
}

/// The key of the background task of a compile of `addon/engine` (EXT-225), the name `tasks/cancel` carries.
pub fn compile_task_key(addon: &str, engine: &str) -> String {
    format!("{addon}/{engine}-compile")
}

/// What only a compile of a `latex` engine carries (EXT-268): how the TeX programs are run and where they are. A field that is not listed here is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatexOptions {
    /// The most runs of LuaLaTeX, 1 to [`MAX_LATEX_RUNS`]; none means [`MAX_LATEX_RUNS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u8>,
    /// The limit of one run of a TeX program in seconds, 1 to [`MAX_RUN_SECONDS`]; none means [`DEFAULT_RUN_SECONDS`]. The helper enforces it; `wall_seconds` still ends the whole compile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_seconds: Option<u64>,
    /// Lines of the font setup the host asks for when a compile is repeated with other fonts: at most [`MAX_FONT_OVERRIDES`] lines of at most
    /// [`MAX_FONT_OVERRIDE_LINE`] characters, each without a control character.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub font_overrides: Vec<String>,
    /// The folder of the TeX programs: one absolute path without `..`, which the helper puts in front of its PATH.
    pub tex_bin: String,
    /// The TeX trees (the folders `kpsewhich` names): at most [`MAX_TEX_TREES`] absolute paths without `..`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tex_trees: Vec<String>,
}

impl LatexOptions {
    /// The options with the folder of the TeX programs and every other field at its default.
    pub fn new(tex_bin: &str) -> LatexOptions {
        LatexOptions { max_runs: None, run_seconds: None, font_overrides: Vec::new(), tex_bin: tex_bin.to_string(), tex_trees: Vec::new() }
    }

    /// The most runs of LuaLaTeX of this compile.
    pub fn runs(&self) -> u8 {
        self.max_runs.unwrap_or(MAX_LATEX_RUNS)
    }

    /// The limit of one run in seconds.
    pub fn run_limit_seconds(&self) -> u64 {
        self.run_seconds.unwrap_or(DEFAULT_RUN_SECONDS)
    }

    /// The checks of the options as they are (a build of templates, #1239, EXT-273, carries them too).
    pub(super) fn check(&self) -> Result<(), ValidationError> {
        if let Some(n) = self.max_runs {
            if n == 0 || n > MAX_LATEX_RUNS {
                return Err(fail("compile.latex.max_runs", format!("is {n}, which is not between 1 and {MAX_LATEX_RUNS}")));
            }
        }
        if let Some(n) = self.run_seconds {
            if n == 0 || n > MAX_RUN_SECONDS {
                return Err(fail("compile.latex.run_seconds", format!("is {n}, which is not between 1 and {MAX_RUN_SECONDS}")));
            }
        }
        check_len("compile.latex.font_overrides", self.font_overrides.len(), MAX_FONT_OVERRIDES)?;
        if self.font_overrides.iter().any(|l| l.is_empty() || l.chars().count() > MAX_FONT_OVERRIDE_LINE || l.chars().any(char::is_control)) {
            return Err(fail("compile.latex.font_overrides", format!("has an empty line, a line longer than {MAX_FONT_OVERRIDE_LINE} characters or a control character")));
        }
        check_absolute("compile.latex.tex_bin", &self.tex_bin)?;
        check_len("compile.latex.tex_trees", self.tex_trees.len(), MAX_TEX_TREES)?;
        self.tex_trees.iter().try_for_each(|t| check_absolute("compile.latex.tex_trees", t))
    }
}

/// An absolute path of this system without a `..` part and without a control character.
fn check_absolute(field: &str, path: &str) -> Result<(), ValidationError> {
    if path.is_empty() || path.chars().any(char::is_control) {
        return Err(fail(field, "is empty or has a control character"));
    }
    check_text(field, path, MAX_ID * 4)?;
    let p = Path::new(path);
    if !p.is_absolute() || p.components().any(|c| c == Component::ParentDir) {
        return Err(fail(field, "is not an absolute path without \"..\""));
    }
    Ok(())
}

/// The params of `engine/check` (EXT-221, EXT-268): the engine asked, and for an engine that accepts `latex` the absolute folder of the TeX programs, which the helper runs
/// `lualatex --version` from (it has no other way to know where the person's TeX is). A field that is not listed here is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineCheck {
    pub engine: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tex_bin: Option<String>,
}

impl EngineCheck {
    /// The params of a check of the engine `engine` with no TeX folder (a `typst` engine).
    pub fn new(engine: &str) -> EngineCheck {
        EngineCheck { engine: engine.to_string(), tex_bin: None }
    }

    /// The params of a check of a `latex` engine that runs the TeX programs of the folder `tex_bin`.
    pub fn latex(engine: &str, tex_bin: &str) -> EngineCheck {
        EngineCheck { engine: engine.to_string(), tex_bin: Some(tex_bin.to_string()) }
    }

    /// The checks of [`Validate`] and that the params fit the engine's input: a `latex` engine is given its TeX folder, any other is not.
    pub fn validate_for(&self, accepts: &EngineAccepts) -> Result<(), ValidationError> {
        self.validate()?;
        match (accepts, &self.tex_bin) {
            (EngineAccepts::Latex, None) => Err(fail("check.tex_bin", "is missing for an engine that accepts \"latex\"")),
            (EngineAccepts::Latex, Some(_)) => Ok(()),
            (_, Some(_)) => Err(fail("check.tex_bin", "is only for an engine that accepts \"latex\"")),
            (_, None) => Ok(()),
        }
    }
}

impl Validate for EngineCheck {
    fn validate(&self) -> Result<(), ValidationError> {
        plain_part("check.engine", &self.engine)?;
        self.tex_bin.as_deref().map_or(Ok(()), |bin| check_absolute("check.tex_bin", bin))
    }
}

/// The params of `engine/compile` (EXT-222). The folders are the host's: `in_dir` is read-only, `out_dir` is the run's own and the only place the helper writes.
/// A field that is not listed here is refused (EXT-222).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineCompile {
    /// The run, which the answer and `tasks/cancel` name.
    pub run: String,
    /// The id of the engine (the `id` of its declaration, not the key).
    pub engine: String,
    /// The file to compile: a file name inside `in_dir`, never a path.
    pub entry: String,
    pub in_dir: String,
    pub out_dir: String,
    /// The limits of this run: the manifest's (EXT-220) as the host cut them; the helper keeps to them as well.
    pub wall_seconds: u64,
    pub max_pages: u64,
    pub max_bytes: u64,
    /// What the engine reads besides the folder, for example `{"pdf_standard": "a-2b"}`: plain keys, at most [`MAX_OPTIONS`] of them and
    /// [`MAX_OPTIONS_BYTES`] bytes as JSON.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub options: Map<String, Value>,
    /// The options of a `latex` compile (EXT-268); a compile for another engine has none ([`EngineCompile::validate_for`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latex: Option<LatexOptions>,
    /// The writable scratch folder of a `latex` compile (EXT-269): next to the output folder, the host's own and removed by it with the run. The helper writes the aux files, the log
    /// and the reruns there and copies its font cache there, because the input folder stays read-only. A compile for another engine has none ([`EngineCompile::validate_for`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scratch_dir: Option<String>,
}

impl EngineCompile {
    /// The params of a compile of the file `entry` with the limits `limits` and no options.
    pub fn new(run: &str, engine: &str, entry: &str, in_dir: &str, out_dir: &str, limits: &EngineLimits) -> EngineCompile {
        EngineCompile {
            run: run.to_string(),
            engine: engine.to_string(),
            entry: entry.to_string(),
            in_dir: in_dir.to_string(),
            out_dir: out_dir.to_string(),
            wall_seconds: limits.wall_seconds,
            max_pages: limits.max_pages,
            max_bytes: limits.max_bytes,
            options: Map::new(),
            latex: None,
            scratch_dir: None,
        }
    }

    /// The checks of [`Validate`] and that the options fit the engine's input: a `typst` compile has no `latex` options, a `latex` compile has them (EXT-268).
    pub fn validate_for(&self, accepts: &EngineAccepts) -> Result<(), ValidationError> {
        self.validate()?;
        if self.scratch_dir.is_some() && *accepts != EngineAccepts::Latex {
            return Err(fail("compile.scratch_dir", "is only for an engine that accepts \"latex\""));
        }
        match (accepts, &self.latex) {
            (EngineAccepts::Latex, None) => Err(fail("compile.latex", "is missing for an engine that accepts \"latex\"")),
            (EngineAccepts::Latex, Some(_)) => Ok(()),
            (_, Some(_)) => Err(fail("compile.latex", "is only for an engine that accepts \"latex\"")),
            (_, None) => Ok(()),
        }
    }
}

/// A file name that stays inside a folder: one part, no separator, no `..`, no control character, no drive.
pub(super) fn check_entry(field: &str, name: &str) -> Result<(), ValidationError> {
    let bad = name.is_empty() || name.chars().count() > 128 || name == "." || name == ".." || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control);
    if bad {
        return Err(fail(field, "is not a plain file name inside the folder"));
    }
    Ok(())
}

impl Validate for EngineCompile {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("compile.run", &self.run)?;
        plain_part("compile.engine", &self.engine)?;
        check_entry("compile.entry", &self.entry)?;
        let scratch = self.scratch_dir.as_ref().map(|d| ("compile.scratch_dir", d));
        for (field, dir) in [("compile.in_dir", &self.in_dir), ("compile.out_dir", &self.out_dir)].into_iter().chain(scratch) {
            if dir.is_empty() || dir.chars().any(char::is_control) {
                return Err(fail(field, "is empty or has a control character"));
            }
            check_text(field, dir, MAX_ID * 4)?;
        }
        EngineLimits { wall_seconds: self.wall_seconds, max_pages: self.max_pages, max_bytes: self.max_bytes }.check("compile")?;
        check_len("compile.options", self.options.len(), MAX_OPTIONS)?;
        self.options.keys().try_for_each(|key| check_key("compile.options", key))?;
        // (a map of JSON values always serializes)
        if serde_json::to_string(&self.options).is_ok_and(|text| text.len() > MAX_OPTIONS_BYTES) {
            return Err(fail("compile.options", format!("is longer than {MAX_OPTIONS_BYTES} bytes")));
        }
        self.latex.as_ref().map_or(Ok(()), LatexOptions::check)
    }
}

open_enum! {
    /// How a compile ended (EXT-222). Any other word is refused.
    EngineOutcome {
        /// The file `out.pdf` is in the output folder.
        Done = "done",
        /// The document did not compile: the diagnostics say why.
        Failed = "failed",
        /// The helper stopped because of `tasks/cancel`.
        Cancelled = "cancelled",
        /// The helper stopped at one of the limits of the run.
        Limit = "limit",
    }
}

open_enum! {
    /// The level of a diagnostic (EXT-222). Any other word is refused.
    DiagnosticLevel {
        Error = "error",
        Warning = "warning",
    }
}

/// One message of the compiler (EXT-222). Every text is the add-on's (`remote_text`, EXT-017): the host makes it safe before it shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Diagnostic {
    pub level: DiagnosticLevel,
    /// A file of the input folder, as a relative path with `/`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The line in `file`, counted from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub text: String,
    /// The file a `latex` engine could not find (`x.sty`): a plain file name, so that the host can offer the package (EXT-268).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

/// The answer of `engine/compile`, the message `engine/result` (EXT-222). The PDF itself does not travel in it: it stays in the output folder as `out.pdf`,
/// named by `files`. A field that is not listed here is refused (EXT-222).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EngineResult {
    pub outcome: EngineOutcome,
    /// The pages of the document, when the engine knows them (the host checks them against `max_pages`, EXT-226).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
    /// `["out.pdf"]` for `done`, empty for the other outcomes.
    #[serde(default)]
    pub files: Vec<String>,
    /// How many runs of LuaLaTeX the compile made, 1 to [`MAX_LATEX_RUNS`]; only a `latex` engine says it (EXT-268).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs: Option<u8>,
    /// Whether the compile built the font cache, which takes long the first time; only a `latex` engine says it (EXT-268).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_cache_built: Option<bool>,
}

impl EngineResult {
    /// A failed compile with one error text and no file.
    pub fn failed(text: &str) -> EngineResult {
        EngineResult {
            outcome: EngineOutcome::Failed,
            pages: None,
            diagnostics: vec![Diagnostic { level: DiagnosticLevel::Error, file: None, line: None, text: text.to_string(), missing: None }],
            files: Vec::new(),
            runs: None,
            font_cache_built: None,
        }
    }

    /// A finished compile of `pages` pages with `out.pdf` in the output folder.
    pub fn done(pages: u32, diagnostics: Vec<Diagnostic>) -> EngineResult {
        EngineResult { outcome: EngineOutcome::Done, pages: Some(pages), diagnostics, files: vec![OUT_FILE.to_string()], runs: None, font_cache_built: None }
    }

    /// The result with `f` applied to every text the helper wrote (each diagnostic's text and file): the host passes `remote_text` here (EXT-017, EXT-222).
    pub fn map_texts(mut self, f: impl Fn(&str) -> String) -> EngineResult {
        for d in &mut self.diagnostics {
            d.text = f(&d.text);
            d.file = d.file.take().map(|file| f(&file));
        }
        self
    }
}

impl Validate for Diagnostic {
    fn validate(&self) -> Result<(), ValidationError> {
        if let DiagnosticLevel::Other(l) = &self.level {
            return Err(fail("diagnostic.level", format!("{l:?} is not \"error\" or \"warning\"")));
        }
        if self.text.chars().count() > MAX_DIAGNOSTIC_TEXT {
            return Err(fail("diagnostic.text", format!("is longer than {MAX_DIAGNOSTIC_TEXT} characters")));
        }
        if let Some(file) = &self.file {
            if file.chars().count() > MAX_DIAGNOSTIC_FILE || file.chars().any(char::is_control) {
                return Err(fail("diagnostic.file", format!("is longer than {MAX_DIAGNOSTIC_FILE} characters or has a control character")));
            }
        }
        if self.line == Some(0) {
            return Err(fail("diagnostic.line", "counts from 1"));
        }
        if let Some(missing) = &self.missing {
            check_entry("diagnostic.missing", missing)?;
        }
        Ok(())
    }
}

impl EngineResult {
    /// The checks of [`Validate`] for the result of an engine that accepts `accepts`: only a `latex` engine may name `main.log` among its files, say `runs` and
    /// `font_cache_built`, or put `missing` in a diagnostic (EXT-268).
    pub fn validate_for(&self, accepts: &EngineAccepts) -> Result<(), ValidationError> {
        self.check(*accepts == EngineAccepts::Latex)
    }

    fn check(&self, latex: bool) -> Result<(), ValidationError> {
        if let EngineOutcome::Other(o) = &self.outcome {
            return Err(fail("result.outcome", format!("{o:?} is not done, failed, cancelled or limit")));
        }
        check_len("result.diagnostics", self.diagnostics.len(), MAX_DIAGNOSTICS)?;
        self.diagnostics.iter().try_for_each(Validate::validate)?;
        if !latex {
            if self.diagnostics.iter().any(|d| d.missing.is_some()) {
                return Err(fail("diagnostic.missing", "is only for an engine that accepts \"latex\""));
            }
            if self.runs.is_some() || self.font_cache_built.is_some() {
                return Err(fail("result.runs", "and font_cache_built are only for an engine that accepts \"latex\""));
            }
        }
        if self.runs.is_some_and(|n| n == 0 || n > MAX_LATEX_RUNS) {
            return Err(fail("result.runs", format!("is not between 1 and {MAX_LATEX_RUNS}")));
        }
        if let Some(bad) = self.files.iter().find(|f| f.as_str() != OUT_FILE && !(latex && f.as_str() == LOG_FILE)) {
            return Err(fail("result.files", if latex { format!("{bad:?} is not a file an engine may leave (only {OUT_FILE:?} and {LOG_FILE:?})") } else { format!("{bad:?} is not a file an engine may leave (only {OUT_FILE:?})") }));
        }
        let pdfs = self.files.iter().filter(|f| f.as_str() == OUT_FILE).count();
        let logs = self.files.len() - pdfs;
        if pdfs != usize::from(self.outcome == EngineOutcome::Done) {
            return Err(fail("result.files", if self.outcome == EngineOutcome::Done { format!("a done compile has exactly one {OUT_FILE}") } else { "only a done compile has a file".to_string() }));
        }
        if logs > 1 {
            return Err(fail("result.files", format!("names {LOG_FILE} twice")));
        }
        Ok(())
    }
}

impl Validate for EngineResult {
    /// The checks for an engine that accepts `typst`; [`EngineResult::validate_for`] knows the other kinds.
    fn validate(&self) -> Result<(), ValidationError> {
        self.check(false)
    }
}

/// The answer of `engine/check` (EXT-221): which compiler this is and the fonts it brings itself. Every text is the add-on's (`remote_text`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineChecked {
    pub version: String,
    #[serde(default)]
    pub fonts: Vec<String>,
}

impl Validate for EngineChecked {
    fn validate(&self) -> Result<(), ValidationError> {
        if self.version.chars().count() > MAX_ENGINE_VERSION || self.version.chars().any(char::is_control) {
            return Err(fail("check.version", format!("is longer than {MAX_ENGINE_VERSION} characters or has a control character")));
        }
        check_len("check.fonts", self.fonts.len(), MAX_FONTS)?;
        if self.fonts.iter().any(|f| f.chars().count() > MAX_FONT_NAME || f.chars().any(char::is_control)) {
            return Err(fail("check.fonts", format!("has a name longer than {MAX_FONT_NAME} characters or with a control character")));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
