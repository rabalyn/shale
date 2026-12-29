//! The run of an engine (EXT-221, EXT-224 to EXT-226): one `engine/compile` or one `engine/check`, from the host's side. The helper is started by the launcher it is given (a sandbox
//! with the input folder read-only and the output folder writable, EXT-224), asked, and waited for with a clock the caller controls; at the wall limit the helper is **ended**
//! (EXT-225), not only waited for. The result is checked before anything of it is taken (EXT-226): every text through `remote_text`, the file `out.pdf` by its kind, size, start and
//! page count. Whatever happens, the folders of the run are removed when the run ends.

use crate::busy::Cancel;
use crate::extension::check::Incoming;
use crate::extension::engine::catalog::{require_feature, Engine, Missing};
use crate::extension::engine::folder::InputFolder;
use crate::extension::host::{Config, Host, Pending};
use crate::extension::launch::Launcher;
use crate::remote_text::{neutralise, plain_name};
use serde_json::{json, Map, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{
    compile_task_key, feature, methods, Diagnostic, DiagnosticLevel, EngineAccepts, EngineCheck, EngineChecked, EngineCompile, EngineLimits, EngineOutcome, EngineResult, LatexOptions, Negotiated, TaskCancel, TaskProgress, ENGINE_CHECK,
    ENGINE_COMPILE, LOG_FILE, MAIN_LATEX, MAIN_TYPST, MAX_LOG_BYTES, OUT_FILE,
};
use std::fmt;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long the helper has after Cancel before the host ends it (EXT-225, as the grace of EXT-137).
pub const CANCEL_GRACE: Duration = Duration::from_secs(10);

/// How long the helper has to end after its input is closed before it is killed: the end of a run is quick, a compile has nothing left to say.
const END_GRACE: Duration = Duration::from_millis(500);

/// The wall time of `engine/check`: it only names a version and the fonts.
const CHECK_SECONDS: u64 = 30;

/// How often the loop looks at the helper's notifications, at Cancel and at the clock.
const TICK: Duration = Duration::from_millis(50);

/// The time of a run, as the wait sees it. The real one is the wall clock; a test passes one that counts (EXT-225, DEV-130): the wait asks it once per turn.
pub trait Clock: Send {
    /// How long the run has taken so far.
    fn elapsed(&self) -> Duration;
}

/// The wall clock, from the moment it is made.
pub struct WallClock(Instant);

impl WallClock {
    pub fn start() -> WallClock {
        WallClock(Instant::now())
    }
}

impl Clock for WallClock {
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }
}

/// What a compile gives back: the checked PDF, the pages when the engine said them, and its diagnostics (the warnings of a finished compile). A `latex` engine may also give the
/// text of its log, how many runs it made and whether it built the font cache (EXT-268); another engine gives none of the three.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledPdf {
    pub pdf: Vec<u8>,
    pub pages: Option<u32>,
    pub diagnostics: Vec<Diagnostic>,
    pub log: Option<String>,
    pub runs: Option<u8>,
    pub font_cache_built: Option<bool>,
}

/// Why no PDF came out, in words a person can read. Every text of the add-on in it has gone through `remote_text` (EXT-017).
#[derive(Debug, Clone, PartialEq)]
pub enum EngineError {
    /// No engine can be used: not installed or switched off (EXT-227).
    Missing(Missing),
    /// The helper did not start or speak the feature `engines` (EXT-221, EXT-224).
    Start(String),
    /// The document did not compile: `message` is the first error, `diagnostics` all of them, `log` the text of the log of a `latex` engine when it left one that passed the checks
    /// of EXT-268.
    Failed { message: String, diagnostics: Vec<Diagnostic>, log: Option<String> },
    /// The person cancelled.
    Cancelled,
    /// A template build: the helper could not read the archive as an archive (damaged, cut off, no archive), so another copy of it may do (EXT-273).
    BrokenArchive(String),
    /// The wall limit passed, or the engine said it stopped at one of its limits, and the helper was ended (EXT-225).
    Limit(String),
    /// The helper's answer or its file did not pass the checks of the host (EXT-226).
    Rejected(String),
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::Missing(m) => write!(f, "{m}"),
            EngineError::Start(why) | EngineError::Limit(why) | EngineError::Rejected(why) | EngineError::BrokenArchive(why) => write!(f, "{why}"),
            EngineError::Failed { message, .. } => write!(f, "{message}"),
            EngineError::Cancelled => write!(f, "Cancelled."),
        }
    }
}

/// Everything one compile needs besides the helper's launcher.
pub struct Compile {
    pub engine: Engine,
    /// The prepared folder; the run removes it when it ends.
    pub input: InputFolder,
    /// What the engine reads besides the folder (EXT-222).
    pub options: Map<String, Value>,
    /// What only a compile of a `latex` engine carries (EXT-268); the engine must accept `latex` exactly when this is `Some` ([`EngineCompile::validate_for`]).
    pub latex: Option<LatexOptions>,
    /// How long the helper has after Cancel (EXT-225): [`CANCEL_GRACE`], less in a test.
    pub cancel_grace: Duration,
    pub clock: Box<dyn Clock>,
}

impl Compile {
    pub fn new(engine: Engine, input: InputFolder, options: Map<String, Value>) -> Compile {
        Compile { engine, input, options, latex: None, cancel_grace: CANCEL_GRACE, clock: Box::new(WallClock::start()) }
    }

    /// This compile with the options of a `latex` compile.
    pub fn with_latex(mut self, latex: Option<LatexOptions>) -> Compile {
        self.latex = latex;
        self
    }
}

/// What the wait of the answer came to.
pub(crate) enum Waited {
    Answer(Result<Value, shale_source_protocol::framing::RpcError>),
    /// The wall limit passed: the helper has to be ended.
    Limit,
    /// The helper was asked to cancel and did not answer in the grace.
    GraceOver,
}

/// What the wait looks at: the clock, the limit, the grace, the person's Cancel and where the helper's progress goes.
pub(crate) struct Watch<'a> {
    pub(crate) clock: &'a dyn Clock,
    pub(crate) wall: Duration,
    pub(crate) grace: Duration,
    pub(crate) cancel: &'a Cancel,
    pub(crate) progress: &'a dyn Fn(&TaskProgress),
}

impl Watch<'_> {
    fn hear(&self, host: &Host) {
        for incoming in host.drain() {
            if let Incoming::Progress(p) = incoming {
                (self.progress)(&p);
            }
        }
    }

    /// Waits for the hello of the helper; Cancel and the wall limit end the wait. The helper must speak the feature `engines` (EXT-221).
    pub(super) fn started(&self, host: &Host) -> Result<(), EngineError> {
        self.started_for(host, require_feature)
    }

    /// [`Watch::started`] for a helper of another feature: `require` says whether what the helper negotiated is enough (the diagram sessions ask for `diagrams`, EXT-343).
    pub(crate) fn started_for(&self, host: &Host, require: fn(Option<&Negotiated>) -> Result<(), String>) -> Result<(), EngineError> {
        let ping = host.request(methods::PING, json!({}));
        loop {
            match ping.wait(TICK) {
                Some(Ok(_)) => break,
                Some(Err(e)) => return Err(EngineError::Start(format!("the add-on did not start: {}", plain_name(&e.message)))),
                None if self.cancel.is_cancelled() => return Err(EngineError::Cancelled),
                None if self.clock.elapsed() >= self.wall => return Err(limit_error(self.wall)),
                None => {}
            }
        }
        require(host.negotiated().as_ref()).map_err(EngineError::Start)
    }

    /// Waits for the answer of `pending`, passing the helper's progress on and sending `tasks/cancel` once when the person cancels. Returns what the wait came to and whether Cancel
    /// was asked. The clock is asked once per turn.
    pub(crate) fn answer(&self, host: &Host, pending: &Pending, key: &str) -> (Waited, bool) {
        let mut asked: Option<Duration> = None;
        loop {
            self.hear(host);
            let now = self.clock.elapsed();
            if now >= self.wall {
                return (Waited::Limit, asked.is_some());
            }
            if asked.is_some_and(|at| now.saturating_sub(at) > self.grace) {
                return (Waited::GraceOver, true);
            }
            if asked.is_none() && self.cancel.is_cancelled() {
                asked = Some(now);
                let _ = host.request(methods::TASKS_CANCEL, json!(TaskCancel { key: key.to_string() }));
            }
            if let Some(answer) = pending.wait(TICK) {
                // (what the helper said before its answer is in the queue before the answer is)
                self.hear(host);
                return (Waited::Answer(answer), asked.is_some());
            }
        }
    }
}

pub(crate) fn limit_error(wall: Duration) -> EngineError {
    EngineError::Limit(format!("The add-on took longer than {} seconds and was ended.", wall.as_secs()))
}

pub(crate) fn config(addon: &str) -> Config {
    config_for(addon, feature::ENGINES)
}

/// The configuration of a helper that is offered the one feature `name` (the diagram sessions offer `diagrams`, EXT-343).
pub(crate) fn config_for(addon: &str, name: &str) -> Config {
    let mut config = Config::new(addon, std::sync::Arc::new(|| {}));
    config.features = vec![name.to_string()];
    // a compile has nothing left to say when its input is closed: a helper that does not end is killed soon (EXT-225)
    config.timing.stop_grace = END_GRACE;
    config
}

/// The text of the first error of `diagnostics`, else `otherwise`.
pub(super) fn first_error(diagnostics: &[Diagnostic], otherwise: &str) -> String {
    diagnostics.iter().find(|d| d.level == DiagnosticLevel::Error).map(|d| d.text.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| otherwise.to_string())
}

/// The text of the add-on as the host shows it: one line, its links and file addresses inert (EXT-017, EXT-226).
pub(crate) fn inert(text: &str) -> String {
    plain_name(&neutralise(text))
}

/// One compile (EXT-221, EXT-224 to EXT-226): the helper is started by `launcher`, asked `engine/compile` with the folders of the input, waited for, ended, and its result checked.
/// `progress` hears each `progress` notification of the helper. The folders of the run are removed when this returns, whatever it returns.
pub fn compile(launcher: Box<dyn Launcher>, job: Compile, cancel: &Cancel, progress: &dyn Fn(&TaskProgress)) -> Result<CompiledPdf, EngineError> {
    let limits = job.engine.decl.limits;
    let dirs = job.input.dirs().clone();
    let accepts = job.engine.decl.accepts.clone();
    let entry = if accepts == EngineAccepts::Latex { MAIN_LATEX } else { MAIN_TYPST };
    let mut params = EngineCompile::new(job.input.run(), &job.engine.decl.id, entry, &dirs.input().to_string_lossy(), &dirs.output().to_string_lossy(), &limits);
    params.options = job.options.clone();
    params.latex = job.latex.clone();
    params.scratch_dir = job.input.scratch().map(|d| d.to_string_lossy().into_owned());
    params.validate_for(&accepts).map_err(|e| EngineError::Rejected(format!("the compile was not started: {e}")))?;
    let watch = Watch { clock: job.clock.as_ref(), wall: Duration::from_secs(limits.wall_seconds), grace: job.cancel_grace, cancel, progress };
    let (waited, asked) = {
        let host = Host::new(config(&job.engine.addon), launcher).map_err(|e| EngineError::Start(format!("the add-on could not be started ({e})")))?;
        watch.started(&host)?;
        let pending = host.request(ENGINE_COMPILE, json!(params));
        watch.answer(&host, &pending, &compile_task_key(&job.engine.addon, &job.engine.decl.id))
        // (the helper is ended here, with the host: its input is closed and, when it does not end, it is killed)
    };
    match waited {
        Waited::Limit => Err(limit_error(watch.wall)),
        Waited::GraceOver => Err(EngineError::Cancelled),
        Waited::Answer(Err(e)) => Err(if asked { EngineError::Cancelled } else { EngineError::Failed { message: inert(&e.message), diagnostics: Vec::new(), log: None } }),
        Waited::Answer(Ok(value)) => take(value, asked, &accepts, &limits, &dirs.output()),
    }
}

/// The helper's result as the host takes it (EXT-226): decoded, checked, every text through `remote_text`, and for a finished compile the file.
fn take(value: Value, asked: bool, accepts: &EngineAccepts, limits: &EngineLimits, out_dir: &Path) -> Result<CompiledPdf, EngineError> {
    let result: EngineResult = serde_json::from_value(value).map_err(|e| EngineError::Rejected(format!("The add-on's result is not one: {}", inert(&e.to_string()))))?;
    result.validate_for(accepts).map_err(|e| EngineError::Rejected(format!("The add-on's result is not one: {}", inert(&e.to_string()))))?;
    let result = result.map_texts(inert);
    if asked {
        return Err(EngineError::Cancelled);
    }
    // (the log is the failure view's, for every outcome; only an engine that accepts `latex` may name one, and `validate_for` has refused any other)
    let log = (*accepts == EngineAccepts::Latex && result.files.iter().any(|f| f == LOG_FILE)).then(|| log_text(out_dir)).flatten();
    match result.outcome {
        EngineOutcome::Done => match output(out_dir, limits, result.pages) {
            Ok(pdf) => Ok(CompiledPdf { pdf, pages: result.pages, diagnostics: result.diagnostics, log, runs: result.runs, font_cache_built: result.font_cache_built }),
            Err(why) => Err(EngineError::Rejected(format!("The file {OUT_FILE} was not taken: {why}."))),
        },
        EngineOutcome::Cancelled => Err(EngineError::Cancelled),
        EngineOutcome::Limit => Err(EngineError::Limit(first_error(&result.diagnostics, "The engine stopped at one of its limits."))),
        // (an outcome that is none of the four was refused by `validate`)
        _ => Err(EngineError::Failed { message: first_error(&result.diagnostics, "The document did not compile."), diagnostics: result.diagnostics, log }),
    }
}

/// The text of `main.log` of the output folder, when it passes (EXT-268): a plain file and not a link, at most [`MAX_LOG_BYTES`] (the size is looked at **before** the file is read),
/// its text neutralised as every text of the add-on (EXT-017) and without control characters but the line break and the tab. A log that does not pass is left out: it only helps to
/// explain a failure and never decides one.
fn log_text(out_dir: &Path) -> Option<String> {
    let path = out_dir.join(LOG_FILE);
    let meta = std::fs::symlink_metadata(&path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_LOG_BYTES {
        return None;
    }
    let bytes = crate::fsutil::read(&path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    Some(neutralise(&text.chars().filter(|c| !c.is_control() || matches!(*c, '\n' | '\t')).collect::<String>()))
}

/// `out.pdf` of the output folder, when it passes (EXT-226): it exists, is a plain file and not a link, is at most `max_bytes`, starts with `%PDF-` and, when the engine said the
/// pages, has at most `max_pages`. The helper has ended when this runs, so the file does not change under the check.
fn output(out_dir: &Path, limits: &EngineLimits, pages: Option<u32>) -> Result<Vec<u8>, String> {
    let path = out_dir.join(OUT_FILE);
    let meta = std::fs::symlink_metadata(&path).map_err(|_| "the engine said it was done and left none".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err("it is a link or not a file".to_string());
    }
    if meta.len() > limits.max_bytes {
        return Err(format!("it is {} bytes and the limit is {}", meta.len(), limits.max_bytes));
    }
    if let Some(n) = pages.filter(|n| u64::from(*n) > limits.max_pages) {
        return Err(format!("it has {n} pages and the limit is {}", limits.max_pages));
    }
    let bytes = crate::fsutil::read(&path).map_err(|e| e.to_string())?;
    if !bytes.starts_with(b"%PDF-") {
        return Err("it is not a PDF".to_string());
    }
    Ok(bytes)
}

/// `engine/check` (EXT-221): the engine's version and the fonts it brings. The helper has no folder to read or write; its texts go through `remote_text`. `clock` and `grace` are
/// as in [`Compile`]; the wall limit is 30 seconds.
pub fn check(launcher: Box<dyn Launcher>, engine: &Engine, cancel: &Cancel, clock: &dyn Clock) -> Result<EngineChecked, EngineError> {
    check_with(launcher, engine, &EngineCheck::new(&engine.decl.id), cancel, clock)
}

/// [`check`] with the params of the question given: a `latex` engine is told the folder of the TeX programs (EXT-268), and params that do not fit the engine's input are refused
/// before the helper is started.
pub fn check_with(launcher: Box<dyn Launcher>, engine: &Engine, params: &EngineCheck, cancel: &Cancel, clock: &dyn Clock) -> Result<EngineChecked, EngineError> {
    params.validate_for(&engine.decl.accepts).map_err(|e| EngineError::Start(format!("The question to the engine is not valid: {e}")))?;
    let watch = Watch { clock, wall: Duration::from_secs(CHECK_SECONDS), grace: Duration::from_secs(2), cancel, progress: &|_| {} };
    let host = Host::new(config(&engine.addon), launcher).map_err(|e| EngineError::Start(format!("the add-on could not be started ({e})")))?;
    watch.started(&host)?;
    let pending = host.request(ENGINE_CHECK, json!(params));
    match watch.answer(&host, &pending, &compile_task_key(&engine.addon, &engine.decl.id)).0 {
        Waited::Answer(Ok(value)) => {
            let checked: EngineChecked = serde_json::from_value(value).map_err(|e| EngineError::Rejected(format!("The add-on's answer is not one: {}", inert(&e.to_string()))))?;
            checked.validate().map_err(|e| EngineError::Rejected(format!("The add-on's answer is not one: {}", inert(&e.to_string()))))?;
            Ok(EngineChecked { version: inert(&checked.version), fonts: checked.fonts.iter().map(|f| inert(f)).collect() })
        }
        Waited::Answer(Err(e)) => Err(EngineError::Failed { message: inert(&e.message), diagnostics: Vec::new(), log: None }),
        Waited::Limit => Err(limit_error(watch.wall)),
        Waited::GraceOver => Err(EngineError::Cancelled),
    }
}
