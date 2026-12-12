//! The one call the rest of Shale makes (EXT-221, EXT-223 to EXT-226): [`compile`] turns a prepared [`InputFolder`] into a checked PDF by the engine of an installed add-on, and
//! [`check_engine`] asks an engine for its version and fonts. Both run on the calling thread and wait (call them from a worker, never from the UI thread), report progress and
//! stop on Cancel.

use crate::busy::Cancel;
use crate::extension::app::AddonsApp;
use crate::extension::engine::catalog::{find, Missing};
use crate::extension::engine::folder::{Confinement, InputFolder};
use crate::extension::engine::run::{self, Compile, CompiledPdf, EngineError, WallClock};
use crate::extension::launch::Launcher;
use serde_json::{Map, Value};
use shale_source_protocol::{Capabilities, EngineAccepts, EngineChecked, TaskProgress};

/// What a compile is told besides its folder.
pub struct Run<'a> {
    /// The person's Cancel (EXT-225).
    pub cancel: &'a Cancel,
    /// Hears each `progress` notification of the helper (a label and a step), for the busy list.
    pub progress: &'a dyn Fn(&TaskProgress),
    /// What the engine reads besides the folder, for example `{"pdf_standard": "a-2b"}` (EXT-222).
    pub options: Map<String, Value>,
}

/// Compiles `input` with the engine of an installed add-on that is switched on (`enabled` is the settings' list) and does `accepts`: the helper runs in the sandbox of EXT-224 with
/// the input folder read-only and the output folder writable, ends at its wall limit (EXT-225) and gives its PDF only when the checks of EXT-226 pass. The folders of the run are
/// removed when this returns, also for an error. `EngineError::Missing` says that no engine can be used (EXT-227): ask [`AddonsApp::engine_for`] before the folder is made when
/// a note with a button is to be shown.
pub fn compile(addons: &AddonsApp, enabled: &[String], accepts: &EngineAccepts, input: InputFolder, run: Run<'_>) -> Result<CompiledPdf, EngineError> {
    let engine = addons.engine_for(accepts, enabled).map_err(EngineError::Missing)?;
    let confinement = Confinement::of(input.dirs());
    let launcher = launcher(addons, &engine.addon, engine.helper.clone(), confinement)?;
    run::compile(launcher, Compile::new(engine, input, run.options), run.cancel, run.progress)
}

/// `engine/check` of the engine with the key `<addon-id>/<id>` (EXT-221): its version and the fonts it brings. An engine of an add-on that is off is not asked.
pub fn check_engine(addons: &AddonsApp, enabled: &[String], key: &str, cancel: &Cancel) -> Result<EngineChecked, EngineError> {
    let engines = addons.engines(enabled);
    let engine = find(&engines, key).ok_or(EngineError::Missing(Missing::NotInstalled))?;
    if !engine.on {
        return Err(EngineError::Missing(Missing::Off { addon: engine.addon.clone(), addon_name: engine.addon_name.clone() }));
    }
    let confinement = Confinement { capabilities: Capabilities::default(), read: Vec::new(), write: Vec::new() };
    let launcher = launcher(addons, &engine.addon, engine.helper.clone(), confinement)?;
    run::check(launcher, engine, cancel, &WallClock::start())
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
