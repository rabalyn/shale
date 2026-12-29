//! The one call the rest of Shale makes (EXT-221, EXT-223 to EXT-226): [`ticket`] picks the engine of an installed add-on (on the window's thread, where the add-ons are) and
//! makes its input folder and its launcher, and [`Ticket::compile`] turns the filled folder into a checked PDF; [`check_job`] makes the question to an engine for its version and
//! fonts. A compile and a check run on the calling thread and wait (call them from a worker, never from the UI thread), report progress and stop on Cancel.

use crate::busy::Cancel;
use crate::extension::app::{system_launchers, AddonsApp};
use crate::extension::engine::catalog::{find, Engine, Missing};
use crate::extension::engine::folder::{Confinement, InputFolder};
use crate::extension::engine::run::{self, Compile, CompiledPdf, EngineError, WallClock};
use crate::extension::engine::templates::{self, Proposed, TemplatesJob, TemplatesRun};
use crate::extension::launch::Launcher;
use crate::pdf::tex::confine::{engine_read, latex_options, tex_bin};
use crate::pdf::tex::engine::Engine as TexEngine;
use crate::work_dir::WorkDir;
use serde_json::{Map, Value};
use shale_source_protocol::{Capabilities, EngineAccepts, EngineCheck, EngineChecked, LatexOptions, TaskProgress};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a compile is told besides its folder.
pub struct Run<'a> {
    /// The person's Cancel (EXT-225).
    pub cancel: &'a Cancel,
    /// Hears each `progress` notification of the helper (a label and a step), for the busy list.
    pub progress: &'a dyn Fn(&TaskProgress),
    /// What the engine reads besides the folder, for example `{"pdf_standard": "a-2b"}` (EXT-222).
    pub options: Map<String, Value>,
}

/// One compile that is ready to be filled and run: the engine that was picked, its input folder (made, empty, below the data folder) and the launcher of its helper with the
/// sandbox of EXT-224 for exactly that folder. It is made where the add-ons are (the window's thread, or the command line) and moves to the worker.
pub struct Ticket {
    engine: Engine,
    folder: InputFolder,
    launcher: Box<dyn Launcher>,
    /// What only a compile of a `latex` engine carries (EXT-268); [`LatexSource::ticket`] made it.
    latex: Option<LatexOptions>,
}

impl Ticket {
    pub fn new(engine: Engine, folder: InputFolder, launcher: Box<dyn Launcher>) -> Ticket {
        Ticket { engine, folder, launcher, latex: None }
    }

    /// This ticket with the options of a `latex` compile: what [`LatexSource::ticket`] makes (a test that has its own engine and launcher makes the same).
    pub fn with_latex(mut self, latex: LatexOptions) -> Ticket {
        self.latex = Some(latex);
        self
    }

    /// The options of a `latex` compile, to be changed before the compile (the runs, the limit of one run, the font lines of this document); none for a ticket of another engine.
    pub fn latex_mut(&mut self) -> Option<&mut LatexOptions> {
        self.latex.as_mut()
    }

    /// The input folder to fill (EXT-223).
    pub fn folder(&mut self) -> &mut InputFolder {
        &mut self.folder
    }

    /// Compiles the folder with the engine: the helper runs in the sandbox of EXT-224 with the input folder read-only and the output folder writable, ends at its wall limit
    /// (EXT-225) and gives its PDF only when the checks of EXT-226 pass. The folders of the run are removed when this returns, also for an error.
    pub fn compile(self, run: Run<'_>) -> Result<CompiledPdf, EngineError> {
        run::compile(self.launcher, Compile::new(self.engine, self.folder, run.options).with_latex(self.latex), run.cancel, run.progress)
    }

    /// Builds a template set from what the caller put into the input folder (EXT-273, EXT-274): the archive or the person's folder. The ticket must be one of [`LatexSource::ticket`] (the
    /// helper needs the TeX options for docstrip). The helper runs in the sandbox of EXT-224 with no network, ends at its wall limit and cannot write the vault; the set it proposes
    /// is checked by the host before it is given back, and it stays in the run's output folder until the [`Proposed`] is dropped, so place it first.
    pub fn build_templates(self, run: TemplatesRun, call: Run<'_>) -> Result<Proposed, EngineError> {
        let latex = self.latex.ok_or_else(|| EngineError::Start("A template set is built by the LaTeX engine: use a ticket of `latex_source`.".to_string()))?;
        templates::build(self.launcher, TemplatesJob::new(self.engine, self.folder, latex, run), call.cancel, call.progress)
    }
}

/// The engine of an installed add-on that accepts anything but `latex`, picked where the add-ons are (the window's thread, or the command line) and **usable on any thread**, as
/// [`LatexSource`] is: an export that reads its vault again (DATA-040) makes a ticket for each try.
#[derive(Clone)]
pub struct TicketSource {
    engine: Engine,
    data_root: PathBuf,
    make: MakeLauncher,
}

impl TicketSource {
    /// The input folder and the launcher of one run.
    pub fn ticket(&self) -> Result<Ticket, EngineError> {
        let folder = InputFolder::create(&self.data_root).map_err(|e| EngineError::Start(format!("The folder for the compile could not be made ({e})")))?;
        let c = Confinement::of(folder.dirs());
        let launcher = (self.make)(&self.engine.addon, self.engine.helper.clone(), c.capabilities, c.read, c.write).map_err(|e| EngineError::Start(format!("The add-on cannot be started: {e}")))?;
        Ok(Ticket::new(self.engine.clone(), folder, launcher))
    }
}

/// Picks the engine of an installed add-on that is switched on (`enabled` is the settings' list) and does `accepts`, as a [`TicketSource`]. `Missing` says that no engine can be
/// used and nothing was made (EXT-227): the caller shows the note with the button.
pub fn ticket_source(addons: &AddonsApp, enabled: &[String], accepts: &EngineAccepts) -> Result<TicketSource, EngineError> {
    if *accepts == EngineAccepts::Latex {
        return Err(EngineError::Start("A LaTeX compile needs the TeX programs named: use a ticket of `latex_source`.".to_string()));
    }
    let engine = addons.engine_for(accepts, enabled).map_err(EngineError::Missing)?;
    if engine.capabilities.network || engine.capabilities.programs {
        tracing::warn!(addon = %engine.addon, "the manifest of an engine asks for the network or for programs: an engine gets neither");
    }
    Ok(TicketSource { engine, data_root: addons.data_root().to_path_buf(), make: system_make(addons.data_root()) })
}

/// The launchers of this system over the data folder, as a [`MakeLauncher`].
fn system_make(data_root: &std::path::Path) -> MakeLauncher {
    let root = data_root.to_path_buf();
    Arc::new(move |id, helper, caps, read, write| system_launchers(&root).sink_launcher(id, helper, caps, read, write))
}

/// How the launcher of a run of an engine is made: the add-on's id, its helper, what its manifest allows, and the folders it may read and write (`AddonsApp::sink_launcher`).
pub type MakeLauncher = Arc<dyn Fn(&str, PathBuf, Capabilities, Vec<PathBuf>, Vec<PathBuf>) -> std::io::Result<Box<dyn Launcher>> + Send + Sync>;

/// The engine that accepts `latex` (EXT-269), picked where the add-ons are (the window's thread, or the command line) and **usable on any thread**: it holds what a ticket needs, not
/// the add-ons themselves, so a job of the export or of Settings makes its tickets itself, each with a run of its own (EXT-275).
#[derive(Clone)]
pub struct LatexSource {
    engine: Engine,
    data_root: PathBuf,
    make: MakeLauncher,
}

impl LatexSource {
    pub fn new(engine: Engine, data_root: PathBuf, make: MakeLauncher) -> LatexSource {
        LatexSource { engine, data_root, make }
    }

    /// The ticket of one `latex` run (a compile or the build of a template set): `latex` names the TeX program folder and the TeX trees, which go into the helper's sandbox as
    /// **read-only** paths (the manifest's capability `programs` means exactly that and nothing else, EXT-267), and the run gets a writable scratch folder next to its output
    /// folder. The network stays off.
    pub fn ticket(&self, latex: LatexOptions) -> Result<Ticket, EngineError> {
        if self.engine.capabilities.network {
            tracing::warn!(addon = %self.engine.addon, "the manifest of an engine asks for the network: an engine gets none");
        }
        let made = InputFolder::create(&self.data_root).and_then(InputFolder::with_scratch);
        let folder = made.map_err(|e| EngineError::Start(format!("The folder for the compile could not be made ({e})")))?;
        let c = Confinement::latex(folder.dirs(), engine_read(&latex));
        let launcher = (self.make)(&self.engine.addon, self.engine.helper.clone(), c.capabilities, c.read, c.write).map_err(|e| EngineError::Start(format!("The add-on cannot be started: {e}")))?;
        Ok(Ticket::new(self.engine.clone(), folder, launcher).with_latex(latex))
    }

    /// The data folder the folders of a run are made below.
    pub fn data_root(&self) -> &Path {
        &self.data_root
    }
}

/// The engine of an installed add-on that is switched on (`enabled` is the settings' list) and accepts `latex`, as a [`LatexSource`]. `Missing` says why none can be used and
/// nothing was made (EXT-227, EXT-275): the caller shows the note with the button. Runs no program and reads no file.
pub fn latex_source(addons: &AddonsApp, enabled: &[String]) -> Result<LatexSource, Missing> {
    let engine = addons.engine_for(&EngineAccepts::Latex, enabled)?;
    let root = addons.data_root().to_path_buf();
    // (as the runs of the sources are made)
    let make = system_make(&root);
    Ok(LatexSource::new(engine, root, make))
}

/// One `engine/check` that is ready to run: the engine and the launcher of its helper (EXT-221). It is made where the add-ons are and runs on a worker.
pub struct CheckJob {
    engine: Engine,
    launcher: Box<dyn Launcher>,
    /// The TeX a `latex` engine is asked about: the helper is told where its programs are (EXT-268).
    tex: Option<TexEngine>,
}

impl CheckJob {
    /// `engine/check`: the engine's version and the fonts it brings, every text through `remote_text` (EXT-017). A helper that does not speak the feature `engines` is an error
    /// with the reason of EXT-030.
    pub fn run(self, cancel: &Cancel) -> Result<EngineChecked, EngineError> {
        let Some(tex) = &self.tex else { return run::check(self.launcher, &self.engine, cancel, &WallClock::start()) };
        // `latex_options` asks `kpsewhich` where the TeX trees are, so this is a job for a worker
        let work = WorkDir::new().map_err(|e| EngineError::Start(format!("No temporary folder for the check ({e})")))?;
        let latex = latex_options(tex, work.path(), std::env::var_os("PATH").as_deref()).map_err(EngineError::Start)?;
        run::check_with(self.launcher, &self.engine, &EngineCheck::latex(&self.engine.decl.id, &latex.tex_bin), cancel, &WallClock::start())
    }
}

/// The `engine/check` of the engine with the key `<addon-id>/<id>` (EXT-221). An engine of an add-on that is off is not asked: `Missing` says so. An engine that accepts `latex` is
/// asked about `tex`, the TeX in use (its programs' folder goes into the question, EXT-268, and into the helper's read set, EXT-269); any other engine is asked with `None`.
pub fn check_job(addons: &AddonsApp, enabled: &[String], key: &str, tex: Option<&TexEngine>) -> Result<CheckJob, EngineError> {
    let engines = addons.engines(enabled);
    let engine = find(&engines, key).ok_or(EngineError::Missing(Missing::NotInstalled))?;
    if !engine.on {
        return Err(EngineError::Missing(Missing::Off { addon: engine.addon.clone(), addon_name: engine.addon_name.clone() }));
    }
    let (read, tex) = match (&engine.decl.accepts, tex) {
        (EngineAccepts::Latex, Some(tex)) => {
            let bin = tex_bin(tex, std::env::var_os("PATH").as_deref()).map_err(|why| EngineError::Start(format!("The TeX cannot be asked: {why}")))?;
            (engine_read(&LatexOptions::new(&bin)), Some(tex.clone()))
        }
        (EngineAccepts::Latex, None) => return Err(EngineError::Start("A LaTeX engine is asked about the TeX that is in use, and none is.".to_string())),
        _ => (Vec::new(), None),
    };
    let confinement = Confinement { capabilities: Capabilities::default(), read, write: Vec::new() };
    let launcher = launcher(addons, &engine.addon, engine.helper.clone(), confinement)?;
    Ok(CheckJob { engine: engine.clone(), launcher, tex })
}

fn launcher(addons: &AddonsApp, addon: &str, helper: std::path::PathBuf, c: Confinement) -> Result<Box<dyn Launcher>, EngineError> {
    addons.sink_launcher(addon, helper, c.capabilities, c.read, c.write).map_err(|e| EngineError::Start(format!("The add-on cannot be started: {e}")))
}

/// The options of a Typst compile: only `today` is read, as `YYYY-MM-DD` (the local date, because the core exports use local time); the helper refuses any other key.
pub fn today_option(date: &str) -> Result<Map<String, Value>, String> {
    let b = date.as_bytes();
    let shaped = b.len() == 10 && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
    if !shaped {
        return Err(format!("{date:?} is not a date as YYYY-MM-DD"));
    }
    Ok(Map::from_iter([("today".to_string(), Value::String(date.to_string()))]))
}
