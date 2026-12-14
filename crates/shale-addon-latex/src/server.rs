//! The helper's side of the protocol (EXT-220 to EXT-222, EXT-225, EXT-277): `serve` reads the host's requests (stdio for the helper binary, an
//! in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `engine/check`, `engine/compile`, `templates/build` (EXT-273) and `tasks/cancel`.
//!
//! The request loop is the SDK's (`shale_addon_sdk::threaded`, EXT-251): the compile runs on a thread of its own, so a ping or a `tasks/cancel` that arrives
//! meanwhile is answered at once. A cancel answers the compile with the outcome `cancelled` at once and sets the flag the runner ends the TeX program
//! with; the host ends the process after the grace of EXT-137 (EXT-225). The programs are started through the [`Programs`] the starter makes from the
//! options of the request, so a test serves with programs that replay logs. A set build (`templates/build`) is a job of the same kind: one job at a time, a second one is busy, and
//! the cancel of its key ends it with the outcome `cancelled`.

use crate::compile::compile_with;
use crate::runner::StdPrograms;
use crate::templates::{self, Job};
use crate::{ENGINE, ID};
use shale_addon_sdk::error::{internal, invalid, params, result};
use shale_addon_sdk::hello::{hello as build_hello, V1_1};
use shale_addon_sdk::threaded::{self, Call, Handled, Options, Outbox, Service};
use shale_source_protocol::framing::{Id, RpcError};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::Programs;
use shale_source_protocol::{compile_task_key, feature, methods, templates_task_key, EngineAccepts, EngineChecked, EngineCompile, EngineOutcome, EngineResult, Hello, LatexOptions, TaskProgress, TemplatesBuild, TemplatesResult};
use shale_source_protocol::{ENGINE_CHECK, ENGINE_COMPILE, TEMPLATES_BUILD};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// How long `lualatex --version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(30);

/// Makes the programs of a request from its options (`tex_bin`): the real ones, those of a test, or the confined ones of the host's in-process launcher (EXT-279). Each run
/// is given the cancel flag of the job by the caller (EXT-271).
pub type Starter = Arc<dyn Fn(&LatexOptions) -> Box<dyn Programs> + Send + Sync>;

/// Our `ssp/hello`: protocol 1.0 and 1.1 and the feature `engines` (EXT-004, EXT-221).
pub fn hello() -> Hello {
    build_hello(ID, env!("CARGO_PKG_VERSION"), "", &V1_1, &[feature::ENGINES])
}

/// What the job that is going on is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Compile,
    Templates,
}

impl Kind {
    /// The method whose request this kind answers.
    fn of(method: &str) -> Option<Kind> {
        match method {
            ENGINE_COMPILE => Some(Kind::Compile),
            TEMPLATES_BUILD => Some(Kind::Templates),
            _ => None,
        }
    }

    /// The key of the background task `tasks/cancel` names for this kind (EXT-225, EXT-273).
    fn key(self) -> String {
        match self {
            Kind::Compile => compile_task_key(ID, ENGINE),
            Kind::Templates => templates_task_key(ID, ENGINE),
        }
    }
}

/// A job that is going on: the request it answers, its kind and its cancel flag.
struct Active {
    id: Id,
    kind: Kind,
    cancel: Arc<AtomicBool>,
}

/// What the engine knows between two requests.
#[derive(Default)]
struct State {
    /// the compile that was accepted and has not ended or been cancelled
    active: Option<Active>,
    /// the compile requests that were accepted while another compile went on: `handle` refuses them
    busy: Vec<Id>,
}

/// What `handle` finds of the request it runs.
enum Claim {
    /// accepted while another compile went on
    Busy,
    /// a cancel took it and answered it already
    Gone,
    Mine(Arc<AtomicBool>),
}

/// The engine: the compile that is going on, and the outbox a cancel answers through.
pub(crate) struct Compiler {
    out: Arc<Outbox>,
    starter: Starter,
    state: Mutex<State>,
}

fn cancelled_result() -> EngineResult {
    let mut cancelled = EngineResult::failed("the compile was cancelled");
    cancelled.outcome = EngineOutcome::Cancelled;
    cancelled
}

impl Compiler {
    pub(crate) fn new(out: Arc<Outbox>, starter: Starter) -> Compiler {
        Compiler { out, starter, state: Mutex::new(State::default()) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `engine/check` (EXT-221): the version of LuaLaTeX, from `lualatex --version` of the folder the request names (`tex_bin`, an absolute path). A
    /// LuaLaTeX that cannot be started or does not say its version is not ready: the answer is an error that says why.
    fn check(&self, call: &Call) -> Handled {
        let Some(tex_bin) = call.params.get("tex_bin").and_then(|v| v.as_str()) else {
            return Handled::Answer(Err(invalid("engine/check of a LaTeX engine names the folder of the TeX programs as tex_bin")));
        };
        let opts = LatexOptions::new(tex_bin);
        if !std::path::Path::new(tex_bin).is_absolute() || tex_bin.contains(char::is_control) {
            return Handled::Answer(Err(invalid("tex_bin is not an absolute path")));
        }
        let programs = (self.starter)(&opts);
        let run = programs.run("lualatex", &[OsString::from("--version")], std::path::Path::new(tex_bin), &[], VERSION_TIMEOUT, &AtomicBool::new(false));
        let first = match run {
            Ok(r) if r.success() => r.tail.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from),
            Ok(_) => None,
            Err(e) => return Handled::Answer(Err(internal(format!("lualatex is not ready: it could not be started ({e})")))),
        };
        let Some(version) = first else { return Handled::Answer(Err(internal("lualatex is not ready: it did not say its version"))) };
        let checked = EngineChecked { version: version.chars().filter(|c| !c.is_control()).take(shale_source_protocol::MAX_ENGINE_VERSION).collect(), fonts: Vec::new() };
        Handled::Answer(checked.validate().map_err(internal).and_then(|()| result(&checked)))
    }

    /// Registers a compile on the reader thread, before its thread starts (EXT-225): a `tasks/cancel` that follows on the wire finds it, so
    /// no cancel is lost, and a second compile while one runs is marked busy.
    fn register(&self, id: &Id, kind: Kind) {
        let mut state = self.state();
        if state.active.is_some() {
            state.busy.push(id.clone());
        } else {
            state.active = Some(Active { id: id.clone(), kind, cancel: Arc::new(AtomicBool::new(false)) });
        }
    }

    fn claim(&self, id: &Id) -> Claim {
        let mut state = self.state();
        if let Some(at) = state.busy.iter().position(|b| b == id) {
            state.busy.remove(at);
            return Claim::Busy;
        }
        match &state.active {
            Some(a) if a.id == *id => Claim::Mine(Arc::clone(&a.cancel)),
            _ => Claim::Gone,
        }
    }

    /// The compile of `id` ended: whether it is still unanswered (a cancel answered it otherwise).
    fn release(&self, id: &Id) -> bool {
        let mut state = self.state();
        if matches!(&state.active, Some(a) if a.id == *id) {
            state.active = None;
            return true;
        }
        false
    }

    /// A request that makes no sense is answered with the error, unless a cancel answered it already.
    fn refuse(&self, id: &Id, error: RpcError) -> Handled {
        let was_busy = {
            let mut state = self.state();
            let before = state.busy.len();
            state.busy.retain(|b| b != id);
            state.busy.len() != before
        };
        if self.release(id) || was_busy {
            Handled::Answer(Err(error))
        } else {
            Handled::Replied
        }
    }

    /// `engine/compile` (EXT-222): the request is checked, the compile runs on this thread; its answer is sent when it is done, unless a cancel
    /// answered it already.
    fn compile(&self, call: &Call) -> Handled {
        let req: EngineCompile = match params(call.params.clone()) {
            Ok(r) => r,
            Err(e) => return self.refuse(&call.id, e),
        };
        if let Err(e) = req.validate_for(&EngineAccepts::Latex) {
            return self.refuse(&call.id, invalid(e));
        }
        if req.engine != ENGINE {
            return self.refuse(&call.id, invalid(format!("this add-on has no engine {:?}", req.engine)));
        }
        let cancel = match self.claim(&call.id) {
            Claim::Busy => return Handled::Answer(Err(internal("busy: a compile is going on"))),
            Claim::Gone => return Handled::Replied,
            Claim::Mine(cancel) => cancel,
        };
        let programs = (self.starter)(req.latex.as_ref().expect("validate_for checked the latex options"));
        let key = compile_task_key(ID, ENGINE);
        let progress = |step: &str| self.out.notify(methods::PROGRESS, TaskProgress { key: key.clone(), label: "Compiling".into(), step: Some(step.to_string()), cancellable: true });
        let mut done = catch_unwind(AssertUnwindSafe(|| compile_with(&req, cancel, &*programs, &progress))).unwrap_or_else(|_| EngineResult::failed("the compiler stopped unexpectedly"));
        if !self.release(&call.id) {
            return Handled::Replied;
        }
        if let Err(e) = done.validate_for(&EngineAccepts::Latex) {
            done = EngineResult::failed(&format!("the compile's answer is not valid: {e}"));
        }
        Handled::Answer(result(&done))
    }

    /// `templates/build` (EXT-273): the request is checked, the set is built on this thread and its progress is reported as `progress` notifications; the answer is sent when it is
    /// done, unless a cancel answered it already.
    fn templates(&self, call: &Call) -> Handled {
        let req: TemplatesBuild = match params(call.params.clone()) {
            Ok(r) => r,
            Err(e) => return self.refuse(&call.id, e),
        };
        if let Err(e) = req.validate() {
            return self.refuse(&call.id, invalid(e));
        }
        if req.engine != ENGINE {
            return self.refuse(&call.id, invalid(format!("this add-on has no engine {:?}", req.engine)));
        }
        let cancel = match self.claim(&call.id) {
            Claim::Busy => return Handled::Answer(Err(internal("busy: a job is going on"))),
            Claim::Gone => return Handled::Replied,
            Claim::Mine(cancel) => cancel,
        };
        let programs = (self.starter)(&req.latex);
        let key = templates_task_key(ID, ENGINE);
        let progress = |step: &str| self.out.notify(methods::PROGRESS, TaskProgress { key: key.clone(), label: "Building the template set".into(), step: Some(step.to_string()), cancellable: true });
        let job = Job { req: &req, programs: &*programs, cancel: &cancel, deadline: Instant::now() + Duration::from_secs(req.wall_seconds), progress: &progress };
        let mut done = catch_unwind(AssertUnwindSafe(|| templates::build(&job))).unwrap_or_else(|_| TemplatesResult::failed("the build of the template set stopped unexpectedly"));
        if !self.release(&call.id) {
            return Handled::Replied;
        }
        if let Err(e) = done.validate() {
            done = TemplatesResult::failed(&format!("the answer of the build is not valid: {e}"));
        }
        Handled::Answer(result(&done))
    }

    /// The host ended the connection: what still runs is told to stop.
    fn stop_all(&self) {
        if let Some(a) = &self.state().active {
            a.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Service for Compiler {
    fn hello(&self) -> Hello {
        hello()
    }

    fn accept(&self, call: &Call) {
        if let Some(kind) = Kind::of(&call.method) {
            self.register(&call.id, kind);
        }
    }

    fn handle(&self, call: Call) -> Handled {
        match call.method.as_str() {
            ENGINE_CHECK => self.check(&call),
            ENGINE_COMPILE => self.compile(&call),
            TEMPLATES_BUILD => self.templates(&call),
            _ => Handled::Unknown,
        }
    }

    /// `tasks/cancel`: the key of the task of the job that goes on ends it with the outcome `cancelled`, answered at once; any other key is not ours.
    fn cancel(&self, key: &str) {
        let taken = {
            let mut state = self.state();
            match state.active.as_ref().map(|a| a.kind) {
                Some(kind) if kind.key() == key => state.active.take(),
                _ => None,
            }
        };
        if let Some(active) = taken {
            active.cancel.store(true, Ordering::Relaxed);
            match active.kind {
                Kind::Compile => self.out.reply(active.id, result(&cancelled_result())),
                Kind::Templates => self.out.reply(active.id, result(&TemplatesResult::ended(EngineOutcome::Cancelled, "the build of the template set was cancelled"))),
            }
        }
    }
}

/// Serve the host until it closes the connection. `reader` and `writer` are the helper's stdin and stdout, or the ends of an in-process pipe. The helper's
/// working directory is its own data folder (EXT-022); it keeps nothing there.
pub fn serve<R: Read + Send + 'static, W: Write + Send + 'static>(reader: R, writer: W) -> Result<(), String> {
    serve_with(reader, writer, Arc::new(|opts: &LatexOptions| Box::new(StdPrograms::new(&opts.tex_bin)) as Box<dyn Programs>))
}

/// [`serve`] with the starter of the programs given (a test serves programs that replay logs).
pub fn serve_with<R: Read + Send + 'static, W: Write + Send + 'static>(reader: R, writer: W, starter: Starter) -> Result<(), String> {
    let out = Arc::new(Outbox::new(Box::new(writer)));
    let service = Arc::new(Compiler::new(Arc::clone(&out), starter));
    let options = Options { thread_name: "latex-compile".into(), stack_size: None };
    threaded::serve(reader, &out, &service, &options);
    service.stop_all();
    Ok(())
}
