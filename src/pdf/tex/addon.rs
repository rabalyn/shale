//! The LaTeX add-on as the LaTeX export sees it (EXT-275, ADR-0078, #1239). The export knows no add-ons: to compile it hands a [`Job`] to the [`Compiler`] that its options carry
//! ([`Slot`]), and to build a template set it hands a [`BuildRun`] to a [`Builder`]; both are made by the [`LatexAddon`] the window keeps in [`Ready`]. The implementation is
//! `latex_engine` (the shell layer, as `typst_engine` is for Typst): one ticket of the installed LaTeX add-on, an input folder filled from the job, a helper in a sandbox with no
//! network and no access to the vault. Without the add-on [`Ready`] is the note with the button that opens its page (EXT-187, EXT-227), and nothing here runs.

use super::compile::{CompileError, CompileOutput, Options};
use super::engine::Engine;
use crate::busy::Cancel;
use crate::pdf::export_dialog::EngineNote;
use shale_source_protocol::{SetSummary, TaskProgress, TemplateRecipe, TemplateSource};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The id of the LaTeX add-on, whose page the note's button opens (EXT-235). `latex_engine` checks that it is the add-on's own.
pub const ADDON_ID: &str = "latex";

/// The folders of a template set that a compile searches (EXT-276): its `tex/`, and its `logo/` when it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetFolders {
    pub tex: PathBuf,
    pub logo: Option<PathBuf>,
    /// The vault the set is in: its folders are linked into the compile as one state of it (DATA-040).
    pub vault: PathBuf,
}

/// Everything one compile is made of: `main.tex`, the files it uses, the template set, and how to compile.
pub struct Job<'a> {
    /// The text of `main.tex`.
    pub source: &'a str,
    /// The pictures, the font files and the like the writer made, by their names in the folder (written, not linked: the writer has their bytes).
    pub files: &'a [(&'a str, &'a [u8])],
    /// The template set the document is compiled against.
    pub set: Option<SetFolders>,
    /// A set without a logo in its slot: the file name and the bytes of the placeholder, which go next to `main.tex` and never into the vault.
    pub placeholder_logo: Option<(String, Vec<u8>)>,
    pub opts: &'a Options,
}

/// Compiles a prepared job to a PDF: one use, then it is gone (a ticket of the add-on owns the folders of its run and removes them).
pub trait Compiler: Send {
    fn compile(self: Box<Self>, job: &Job<'_>) -> Result<CompileOutput, CompileError>;
}

/// A compiler on its way to the worker that compiles: the options of an export are cloned and the compile is made once, so the first to [`Slot::take`] it gets it.
#[derive(Clone, Default)]
pub struct Slot(Arc<Mutex<Option<Box<dyn Compiler>>>>);

impl Slot {
    pub fn new(compiler: impl Compiler + 'static) -> Slot {
        Slot(Arc::new(Mutex::new(Some(Box::new(compiler)))))
    }

    /// The compiler, once; none when it was taken or there never was one.
    pub fn take(&self) -> Option<Box<dyn Compiler>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
    }
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Slot")
    }
}

/// What the build of a template set is given to read (EXT-273): the host fetched it, the helper reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildInput {
    /// An archive file of this computer (the download, or the person's file).
    Archive(PathBuf),
    /// A folder of this computer (the person's folder).
    Folder(PathBuf),
    /// Nothing: a set of TeX Live packages has nothing to fetch.
    Empty,
}

/// What the host asks of one build of a template set (EXT-273): the input and what `set.toml` should say of where the set came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildRun {
    pub input: BuildInput,
    /// The recipe of the catalogue entry the set is made of; none: the helper discovers what the files are.
    pub recipe: Option<TemplateRecipe>,
    /// For a set that is no entry: the recipes it may be recognised as (`catalogue::recognisable`). Empty for an entry.
    pub known: Vec<TemplateRecipe>,
    pub source: TemplateSource,
    /// A name for a set that is no entry (a repository's name, a file's name).
    pub name: Option<String>,
    /// The day of the import, `YYYY-MM-DD`.
    pub imported_at: String,
    /// The archive has one folder around everything, which is stepped into.
    pub single_root: bool,
}

/// Why a build did not give a set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// The person cancelled.
    Cancelled,
    /// The helper could not read the archive as an archive (damaged, cut off): another copy of it may do (EXT-273).
    Broken(String),
    /// Any other reason, in words.
    Failed(String),
}

/// A set the helper proposed and the host checked (EXT-274): it is in the output folder of the run, which goes when this is dropped, so place it (copy it) first.
pub struct Proposed {
    pub summary: SetSummary,
    dir: PathBuf,
    /// (what keeps the folder of the run alive)
    _folder: Box<dyn std::any::Any + Send>,
}

impl Proposed {
    /// The set at `dir`, which stays as long as `folder` is alive.
    pub fn new(summary: SetSummary, dir: PathBuf, folder: impl std::any::Any + Send) -> Proposed {
        Proposed { summary, dir, _folder: Box::new(folder) }
    }

    /// The folder of the proposed set.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

impl std::fmt::Debug for Proposed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proposed").field("summary", &self.summary).field("dir", &self.dir).finish()
    }
}

/// Builds one template set: one use (a ticket is used up by one run). `progress` hears the helper's `progress` notifications; Cancel ends the run.
pub trait Builder: Send {
    fn build(self: Box<Self>, run: BuildRun, cancel: &Cancel, progress: &dyn Fn(&TaskProgress)) -> Result<Proposed, BuildError>;
}

/// The installed LaTeX add-on, made where the add-ons are and usable on any thread: it makes the compilers and the builders, each with a run of its own.
pub trait LatexAddon: Send + Sync {
    /// The compiler of one compile with the TeX `tex`; it needs no program run (the TeX trees come from the look for the TeX, [`Engine::tex_trees`]). `Err` says why not.
    fn compiler(&self, tex: &Engine) -> Result<Slot, String>;

    /// The builder of one template set. A set needs a TeX only to make class files with docstrip: without one (`None`) the build still reads an archive that has them ready.
    fn builder(&self, tex: Option<&Engine>) -> Result<Box<dyn Builder>, String>;
}

impl std::fmt::Debug for dyn LatexAddon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LatexAddon")
    }
}

/// The name of the archive in the input folder of a build (EXT-273).
pub const ARCHIVE_NAME: &str = "archive";

/// The LaTeX add-on, shared by the jobs that use it.
pub type Addon = Arc<dyn LatexAddon>;

/// The add-on when it can be used, else the note that says why with the button that opens its page (EXT-275). The window keeps it up to date.
pub type Ready = Result<Addon, EngineNote>;

/// The state before the window has looked: not installed, which is what the note says until it knows better.
pub fn not_installed() -> EngineNote {
    EngineNote { addon: ADDON_ID.to_string(), name: "LaTeX".to_string(), off: false }
}
