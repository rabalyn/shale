//! Building a template set from an archive (#1239, EXT-273, EXT-274): the method `templates/build` of a `latex` engine. The host fetched the archive (or has a folder of the person's)
//! and checked its SHA-256, and puts it into the read-only input folder; the helper, which has **no network** and never writes the vault (EXT-138, EXT-147), unpacks it with the
//! limits of this module, makes the class files with docstrip when the set ships only `.dtx` and `.ins`, lays the set out and leaves it in the folder `set/` of its output folder.
//! The host checks the proposed set (names, kinds of file, sizes, manifests) before it places it. Belongs to the protocol feature `engines`
//! ([`super::feature::ENGINES`]), like `engine/compile`; the progress is `progress` and the cancel `tasks/cancel`, as for a compile (EXT-225).
//!
//! * [`TemplatesBuild`] is the params, [`TemplatesResult`] the answer; [`SetSummary`] is what the helper says of the set it proposes.
//! * [`check_set_file`] is the one rule of what a file of a proposed set may be called and where it may be; the helper keeps to it and the host checks with it.

use super::engine::{Diagnostic, EngineOutcome, LatexOptions, MAX_DIAGNOSTICS, MAX_WALL_SECONDS};
use super::importers::plain_part;
use crate::validate::{check_id, check_len, check_text, fail, Validate, ValidationError, MAX_ID};
use serde::{Deserialize, Serialize};

/// `templates/build` (host to helper): one set is built; the answer is the [`TemplatesResult`] (EXT-273).
pub const TEMPLATES_BUILD: &str = "templates/build";
/// Every method name of the templates point.
pub const TEMPLATES_METHODS: [&str; 1] = [TEMPLATES_BUILD];

/// The folder of the output folder that holds the proposed set (EXT-273).
pub const SET_FOLDER: &str = "set";
/// The folder of the input folder that holds the person's folder of templates, for [`TemplateInput::Folder`] (EXT-273).
pub const INPUT_FOLDER: &str = "folder";

/// The most files of a proposed set, and of an unpacked archive (EXT-273).
pub const MAX_SET_FILES: usize = 20_000;
/// The most bytes of a proposed set, and of an unpacked archive (EXT-273).
pub const MAX_SET_BYTES: u64 = 256 << 20;
/// The most bytes of one file of a proposed set, and of one file of an archive (EXT-273).
pub const MAX_SET_FILE_BYTES: u64 = 64 << 20;
/// The most bytes of the archive file itself (EXT-273).
pub const MAX_ARCHIVE_BYTES: u64 = 256 << 20;
/// How much an archive may grow when it is unpacked: its unpacked size is at most this many times its own size, plus [`EXPANSION_SLACK`] (EXT-273).
pub const MAX_EXPANSION: u64 = 200;
/// What an archive may unpack to over [`MAX_EXPANSION`] times its size, so that a small archive of text is not a bomb (EXT-273).
pub const EXPANSION_SLACK: u64 = 8 << 20;
/// The longest relative path of a file of a set, in bytes (EXT-273).
pub const MAX_SET_PATH: usize = 240;
/// The deepest folder of a set (EXT-273).
pub const MAX_SET_DEPTH: usize = 16;
/// The most document kinds the summary may name (EXT-273).
pub const MAX_SET_KINDS: usize = 64;
/// The most TeX Live packages the summary may name (EXT-273).
pub const MAX_SET_PACKAGES: usize = 64;
/// The longest set id, in characters (EXT-273).
pub const MAX_SET_ID: usize = 64;
/// The folders at the top of a proposed set (EXT-273, EXT-274): the TeX files, the document kinds and the starter notes. The person's `logo/` is not proposed.
pub const SET_TOP_FOLDERS: [&str; 3] = ["tex", "kinds", "starters"];
/// The files at the top of a proposed set (EXT-273, EXT-274).
pub const SET_TOP_FILES: [&str; 3] = ["set.toml", "settings.toml", "README.md"];

/// File types a set never has (EXT-273, EXT-274): programs and scripts of the system. A template set is text, pictures and fonts for TeX.
pub const FORBIDDEN_SET_EXTENSIONS: [&str; 14] = ["exe", "dll", "so", "dylib", "bat", "cmd", "com", "msi", "scr", "ps1", "sh", "jar", "app", "appimage"];

/// The key of the background task of a set build of `addon/engine` (EXT-273), the name `tasks/cancel` carries.
pub fn templates_task_key(addon: &str, engine: &str) -> String {
    format!("{addon}/{engine}-templates")
}

/// Whether `rel` may be the path of a file of a proposed set (EXT-273, EXT-274): a relative path of plain parts with `/`, no `..`, no empty part, no backslash, drive, control character
/// or NUL, at most [`MAX_SET_PATH`] bytes and [`MAX_SET_DEPTH`] folders, and either one of [`SET_TOP_FILES`] or below one of [`SET_TOP_FOLDERS`].
pub fn check_set_file(rel: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("{rel:?} is not a file a template set may have ({why})"));
    if rel.is_empty() || rel.len() > MAX_SET_PATH {
        return bad("its name is empty or too long");
    }
    if rel.contains(['\\', ':']) || rel.chars().any(char::is_control) || rel.starts_with('/') {
        return bad("it is not a relative path of plain names");
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.ends_with(['.', ' '])) {
        return bad("a part of the path is empty, a dot or ends with a dot or a space");
    }
    if parts.len() > MAX_SET_DEPTH + 1 {
        return bad("it is nested too deep");
    }
    let allowed = if parts.len() == 1 { SET_TOP_FILES.contains(&parts[0]) } else { SET_TOP_FOLDERS.contains(&parts[0]) };
    if !allowed {
        return bad("it is not in tex, kinds or starters and no set.toml, settings.toml or README.md");
    }
    let last = parts[parts.len() - 1];
    if last.rsplit_once('.').is_some_and(|(_, ext)| FORBIDDEN_SET_EXTENSIONS.iter().any(|f| f.eq_ignore_ascii_case(ext))) {
        return bad("it is a program or a script");
    }
    Ok(())
}

/// Where a set came from, as `set.toml` says it (EXT-273): the host knows it, the helper writes it. The same words as the host's `Source`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum TemplateSource {
    /// A GitHub repository at a commit, tag or branch; `sha256` is the checksum that was checked.
    Github {
        repo: String,
        reference: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha256: Option<String>,
    },
    /// The newest version on CTAN.
    Ctan { url: String },
    /// A zip, a `.tar.gz` or a folder of this computer.
    Local { path: String },
    /// A pinned archive of the catalogue with the checksum it was checked against.
    Archive { url: String, sha256: String },
}

impl TemplateSource {
    fn texts(&self) -> Vec<&str> {
        match self {
            TemplateSource::Github { repo, reference, sha256 } => [repo.as_str(), reference.as_str()].into_iter().chain(sha256.as_deref()).collect(),
            TemplateSource::Ctan { url } => vec![url],
            TemplateSource::Local { path } => vec![path],
            TemplateSource::Archive { url, sha256 } => vec![url, sha256],
        }
    }
}

/// What the helper finds in the input folder (EXT-273).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum TemplateInput {
    /// The archive `file` (a `.zip` or a `.tar.gz`, a plain file name) of the input folder.
    Archive { file: String },
    /// The person's folder of templates, as the folder [`INPUT_FOLDER`] of the input folder.
    Folder,
    /// Nothing: the entry names everything (a set of TeX Live packages has nothing to fetch).
    Empty,
}

/// The params of `templates/build` (EXT-273). A field that is not listed here is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplatesBuild {
    /// The run, which `tasks/cancel` and the answer name.
    pub run: String,
    /// The id of the engine (the `id` of its declaration, not the key).
    pub engine: String,
    /// The read-only folder with the archive or the folder of templates.
    pub in_dir: String,
    /// The folder the helper leaves the set in, as [`SET_FOLDER`], and the only place it writes besides `scratch_dir`.
    pub out_dir: String,
    /// The writable scratch folder: the archive is unpacked there and docstrip runs there.
    pub scratch_dir: String,
    pub input: TemplateInput,
    /// The id of the catalogue entry the set is made of; none: the helper discovers what the files are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    pub source: TemplateSource,
    /// A name for a set that is no entry (a repository's name, a file's name), at most 128 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The day of the import, `YYYY-MM-DD`: the helper has no calendar of its own to trust.
    pub imported_at: String,
    /// Whether an archive that has one folder around everything is taken from inside that folder (GitHub's archives and CTAN's have one, a pinned zip has none).
    pub single_root: bool,
    /// The wall time of the build in seconds; the helper keeps to it as well as the host.
    pub wall_seconds: u64,
    /// Where the TeX programs are and how long one run may take: what docstrip needs (EXT-268).
    pub latex: LatexOptions,
}

fn plain_text(field: &str, text: &str, max: usize) -> Result<(), ValidationError> {
    if text.is_empty() || text.chars().any(char::is_control) {
        return Err(fail(field, "is empty or has a control character"));
    }
    check_text(field, text, max)
}

/// A file name that stays inside a folder: one part, no separator, no `..`, no control character, no drive.
fn plain_file(field: &str, name: &str) -> Result<(), ValidationError> {
    let bad = name.is_empty() || name.chars().count() > 128 || name == "." || name == ".." || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control);
    if bad {
        return Err(fail(field, "is not a plain file name inside the folder"));
    }
    Ok(())
}

/// A set or entry id: 1 to [`MAX_SET_ID`] characters of `a-z`, `0-9`, `.`, `_` and `-`, not starting with `.` or `-`.
pub fn check_set_id(field: &str, id: &str) -> Result<(), ValidationError> {
    let ok = !id.is_empty() && id.len() <= MAX_SET_ID && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-')) && !id.starts_with(['.', '-']);
    if ok {
        Ok(())
    } else {
        Err(fail(field, format!("{id:?} is not 1 to {MAX_SET_ID} characters of a-z, 0-9, . _ and - that do not start with . or -")))
    }
}

/// `YYYY-MM-DD` as digits and dashes.
fn day_shaped(day: &str) -> bool {
    let b = day.as_bytes();
    b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
}

impl Validate for TemplatesBuild {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("templates.run", &self.run)?;
        plain_part("templates.engine", &self.engine)?;
        for (field, dir) in [("templates.in_dir", &self.in_dir), ("templates.out_dir", &self.out_dir), ("templates.scratch_dir", &self.scratch_dir)] {
            plain_text(field, dir, MAX_ID * 4)?;
        }
        if let TemplateInput::Archive { file } = &self.input {
            plain_file("templates.input.file", file)?;
        }
        if let Some(entry) = &self.entry {
            check_set_id("templates.entry", entry)?;
        }
        if let Some(name) = &self.name {
            plain_text("templates.name", name, 128)?;
        }
        self.source.texts().into_iter().try_for_each(|t| plain_text("templates.source", t, 512))?;
        if !day_shaped(&self.imported_at) {
            return Err(fail("templates.imported_at", "is not a day as YYYY-MM-DD"));
        }
        if self.wall_seconds == 0 || self.wall_seconds > MAX_WALL_SECONDS {
            return Err(fail("templates.wall_seconds", format!("is {}, which is not between 1 and {MAX_WALL_SECONDS}", self.wall_seconds)));
        }
        self.latex.check()
    }
}

/// What the helper says of the set it proposes (EXT-273). The host checks it against the folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetSummary {
    /// The folder name below `templates/tex`.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The ids of the document kinds the set has (the files of `kinds/`); none for a set the catalogue knows nothing of.
    #[serde(default)]
    pub kinds: Vec<String>,
    /// How many files and how many bytes the proposed folder holds.
    pub files: u32,
    pub bytes: u64,
    /// The set needs a logo that the person supplies.
    #[serde(default)]
    pub logo_needed: bool,
    /// The TeX Live packages the templates need beyond Shale's own list.
    #[serde(default)]
    pub packages: Vec<String>,
}

impl Validate for SetSummary {
    fn validate(&self) -> Result<(), ValidationError> {
        check_set_id("set.id", &self.id)?;
        plain_text("set.name", &self.name, 128)?;
        if let Some(v) = &self.version {
            plain_text("set.version", v, 32)?;
        }
        check_len("set.kinds", self.kinds.len(), MAX_SET_KINDS)?;
        self.kinds.iter().try_for_each(|k| check_set_id("set.kinds", k))?;
        check_len("set.packages", self.packages.len(), MAX_SET_PACKAGES)?;
        self.packages.iter().try_for_each(|p| plain_text("set.packages", p, 64))?;
        if self.files as usize > MAX_SET_FILES || self.bytes > MAX_SET_BYTES {
            return Err(fail("set.files", format!("are more than {MAX_SET_FILES} files or {MAX_SET_BYTES} bytes")));
        }
        Ok(())
    }
}

/// The answer of `templates/build` (EXT-273). The set itself does not travel in it: it stays in the output folder as [`SET_FOLDER`]. A field that is not listed here is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TemplatesResult {
    pub outcome: EngineOutcome,
    #[serde(default)]
    pub diagnostics: Vec<Diagnostic>,
    /// The set that was proposed: there exactly when the outcome is `done`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<SetSummary>,
}

impl TemplatesResult {
    /// A failed build with one error text and no set.
    pub fn failed(text: &str) -> TemplatesResult {
        TemplatesResult::ended(EngineOutcome::Failed, text)
    }

    /// A build that ended with `outcome` (not `done`) and one error text.
    pub fn ended(outcome: EngineOutcome, text: &str) -> TemplatesResult {
        TemplatesResult { outcome, diagnostics: vec![Diagnostic { level: super::engine::DiagnosticLevel::Error, file: None, line: None, text: text.to_string(), missing: None }], set: None }
    }

    /// A finished build with the set it proposes.
    pub fn done(set: SetSummary) -> TemplatesResult {
        TemplatesResult { outcome: EngineOutcome::Done, diagnostics: Vec::new(), set: Some(set) }
    }

    /// The result with `f` applied to every text the helper wrote (EXT-017): the host passes `remote_text` here.
    pub fn map_texts(mut self, f: impl Fn(&str) -> String) -> TemplatesResult {
        for d in &mut self.diagnostics {
            d.text = f(&d.text);
            d.file = d.file.take().map(|file| f(&file));
        }
        if let Some(set) = &mut self.set {
            set.name = f(&set.name);
            set.version = set.version.take().map(|v| f(&v));
            set.packages = set.packages.iter().map(|p| f(p)).collect();
        }
        self
    }
}

impl Validate for TemplatesResult {
    fn validate(&self) -> Result<(), ValidationError> {
        if let EngineOutcome::Other(o) = &self.outcome {
            return Err(fail("templates.outcome", format!("{o:?} is not done, failed, cancelled or limit")));
        }
        check_len("templates.diagnostics", self.diagnostics.len(), MAX_DIAGNOSTICS)?;
        self.diagnostics.iter().try_for_each(Validate::validate)?;
        if self.diagnostics.iter().any(|d| d.missing.is_some()) {
            return Err(fail("diagnostic.missing", "is only for a compile"));
        }
        match (&self.outcome, &self.set) {
            (EngineOutcome::Done, Some(set)) => set.validate(),
            (EngineOutcome::Done, None) => Err(fail("templates.set", "is missing from a done build")),
            (_, Some(_)) => Err(fail("templates.set", "is only for a done build")),
            (_, None) => Ok(()),
        }
    }
}

#[cfg(test)]
#[path = "template_build_tests.rs"]
mod tests;
