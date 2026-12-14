//! The one call the rest of Shale makes (EXT-221, EXT-223 to EXT-226): [`ticket`] picks the engine of an installed add-on (on the window's thread, where the add-ons are) and
//! makes its input folder and its launcher, and [`Ticket::compile`] turns the filled folder into a checked PDF; [`check_job`] makes the question to an engine for its version and
//! fonts. A compile and a check run on the calling thread and wait (call them from a worker, never from the UI thread), report progress and stop on Cancel.

use crate::busy::Cancel;
use crate::extension::app::AddonsApp;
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
    /// What only a compile of a `latex` engine carries (EXT-268); `ticket_latex` made it.
    latex: Option<LatexOptions>,
}

impl Ticket {
    pub fn new(engine: Engine, folder: InputFolder, launcher: Box<dyn Launcher>) -> Ticket {
        Ticket { engine, folder, launcher, latex: None }
    }

    /// This ticket with the options of a `latex` compile: what `ticket_latex` makes, for a test that has its own engine and launcher. (Gated for tests: lane L4b of #1239 removes the gate if it needs it.)
    #[cfg(test)]
    pub fn with_latex(mut self, latex: LatexOptions) -> Ticket {
        self.latex = Some(latex);
        self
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

    /// Builds a template set from what the caller put into the input folder (EXT-273, EXT-274): the archive or the person's folder. The ticket must be one of `ticket_latex` (the
    /// helper needs the TeX options for docstrip). The helper runs in the sandbox of EXT-224 with no network, ends at its wall limit and cannot write the vault; the set it proposes
    /// is checked by the host before it is given back, and it stays in the run's output folder until the [`Proposed`] is dropped, so place it first.
    pub fn build_templates(self, run: TemplatesRun, call: Run<'_>) -> Result<Proposed, EngineError> {
        let latex = self.latex.ok_or_else(|| EngineError::Start("A template set is built by the LaTeX engine: use `ticket_latex`.".to_string()))?;
        templates::build(self.launcher, TemplatesJob::new(self.engine, self.folder, latex, run), call.cancel, call.progress)
    }
}

/// Picks the engine of an installed add-on that is switched on (`enabled` is the settings' list) and does `accepts`, and makes its input folder and its launcher. `Missing` says
/// that no engine can be used and nothing was made (EXT-227): the caller shows the note with the button.
pub fn ticket(addons: &AddonsApp, enabled: &[String], accepts: &EngineAccepts) -> Result<Ticket, EngineError> {
    if *accepts == EngineAccepts::Latex {
        return Err(EngineError::Start("A LaTeX compile needs the TeX programs named: use `ticket_latex`.".to_string()));
    }
    let engine = addons.engine_for(accepts, enabled).map_err(EngineError::Missing)?;
    if engine.capabilities.network || engine.capabilities.programs {
        tracing::warn!(addon = %engine.addon, "the manifest of an engine asks for the network or for programs: an engine gets neither");
    }
    let folder = InputFolder::create(addons.data_root()).map_err(|e| EngineError::Start(format!("The folder for the compile could not be made ({e})")))?;
    let launcher = launcher(addons, &engine.addon, engine.helper.clone(), Confinement::of(folder.dirs()))?;
    Ok(Ticket::new(engine, folder, launcher))
}

/// Like [`ticket`] for the engine that accepts `latex` (EXT-269): `latex` names the TeX program folder and the TeX trees, which go into the helper's sandbox as **read-only** paths (the
/// manifest's capability `programs` means exactly that and nothing else, EXT-267), and the run gets a writable scratch folder next to its output folder. The network stays off.
/// *Gated for tests until the LaTeX export calls it (lane L4b of #1239 removes the gate with its call, so that the build has no dead code before).*
#[cfg(test)]
pub fn ticket_latex(addons: &AddonsApp, enabled: &[String], latex: LatexOptions) -> Result<Ticket, EngineError> {
    let engine = addons.engine_for(&EngineAccepts::Latex, enabled).map_err(EngineError::Missing)?;
    if engine.capabilities.network {
        tracing::warn!(addon = %engine.addon, "the manifest of an engine asks for the network: an engine gets none");
    }
    let made = InputFolder::create(addons.data_root()).and_then(InputFolder::with_scratch);
    let folder = made.map_err(|e| EngineError::Start(format!("The folder for the compile could not be made ({e})")))?;
    let launcher = launcher(addons, &engine.addon, engine.helper.clone(), Confinement::latex(folder.dirs(), engine_read(&latex)))?;
    Ok(Ticket { engine, folder, launcher, latex: Some(latex) })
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
