//! The engine contribution point (#1026, ADR-0073, EXT-220 to EXT-222): what the manifest's `[[engines]]` declares and the messages of one
//! compile. An engine is a **compile service**: the host prepares a read-only input folder (EXT-223) and the helper turns it into one file in
//! an output folder. It is a pure function: no vault, no Markdown, no network, no credential. Belongs to the protocol feature `engines`
//! ([`super::feature::ENGINES`]); the methods are used only when both sides list it.
//!
//! * [`EngineDecl`] is one `[[engines]]` entry (EXT-220); [`check_engines`] checks the whole table.
//! * [`EngineCompile`] is the params of `engine/compile` and [`EngineResult`] its answer, the shape named `engine/result` (EXT-222).
//! * [`EngineChecked`] is the answer of `engine/check` (EXT-221).

use super::importers::{plain_part, MAX_LABEL};
use crate::validate::{check_id, check_key, check_len, check_text, fail, Validate, ValidationError, MAX_ID};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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
    /// What an engine takes (EXT-220): only `typst` is known.
    EngineAccepts {
        Typst = "typst",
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
        if self.accepts != EngineAccepts::Typst {
            return Err(fail("engines.accepts", format!("{:?} is not an input this Shale knows (only \"typst\")", self.accepts.as_str())));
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

/// The key of the background task of a compile of `addon/engine` (EXT-225), the name `tasks/cancel` carries.
pub fn compile_task_key(addon: &str, engine: &str) -> String {
    format!("{addon}/{engine}-compile")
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
        }
    }
}

/// A file name that stays inside a folder: one part, no separator, no `..`, no control character, no drive.
fn check_entry(field: &str, name: &str) -> Result<(), ValidationError> {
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
        for (field, dir) in [("compile.in_dir", &self.in_dir), ("compile.out_dir", &self.out_dir)] {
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
        Ok(())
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
}

impl EngineResult {
    /// A failed compile with one error text and no file.
    pub fn failed(text: &str) -> EngineResult {
        EngineResult { outcome: EngineOutcome::Failed, pages: None, diagnostics: vec![Diagnostic { level: DiagnosticLevel::Error, file: None, line: None, text: text.to_string() }], files: Vec::new() }
    }

    /// A finished compile of `pages` pages with `out.pdf` in the output folder.
    pub fn done(pages: u32, diagnostics: Vec<Diagnostic>) -> EngineResult {
        EngineResult { outcome: EngineOutcome::Done, pages: Some(pages), diagnostics, files: vec![OUT_FILE.to_string()] }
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
        Ok(())
    }
}

impl Validate for EngineResult {
    fn validate(&self) -> Result<(), ValidationError> {
        if let EngineOutcome::Other(o) = &self.outcome {
            return Err(fail("result.outcome", format!("{o:?} is not done, failed, cancelled or limit")));
        }
        check_len("result.diagnostics", self.diagnostics.len(), MAX_DIAGNOSTICS)?;
        self.diagnostics.iter().try_for_each(Validate::validate)?;
        if let Some(bad) = self.files.iter().find(|f| f.as_str() != OUT_FILE) {
            return Err(fail("result.files", format!("{bad:?} is not a file an engine may leave (only {OUT_FILE:?})")));
        }
        let wanted = usize::from(self.outcome == EngineOutcome::Done);
        if self.files.len() != wanted {
            return Err(fail("result.files", if wanted == 1 { format!("a done compile has exactly one file, {OUT_FILE}") } else { "only a done compile has a file".to_string() }));
        }
        Ok(())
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
