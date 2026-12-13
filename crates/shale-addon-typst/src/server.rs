//! The helper's side of the protocol (EXT-220 to EXT-222, EXT-225): `serve` reads the host's requests (stdio for the helper binary, an
//! in-process pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `engine/check`, `engine/compile` and `tasks/cancel`.
//!
//! The request loop is the SDK's (`shale_addon_sdk::threaded`, EXT-251): the compile runs on a thread of its own (with the large stack Typst
//! needs), so a ping or a `tasks/cancel` that arrives meanwhile is answered at once. A cancel answers the compile with the outcome
//! `cancelled` at once and the world refuses the compiler its next file; Typst cannot be interrupted, so the host ends the process after the
//! grace of EXT-137 (EXT-225), which also ends a document that only computes.

use crate::compile::compile;
use crate::fonts::bundled_families;
use crate::{COMPILER_VERSION, ENGINE, ID};
use shale_addon_sdk::error::{internal, invalid, params, result};
use shale_addon_sdk::hello::{hello as build_hello, V1_1};
use shale_addon_sdk::threaded::{self, Call, Handled, Options, Outbox, Service};
use shale_source_protocol::framing::Id;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{compile_task_key, feature, EngineChecked, EngineCompile, EngineOutcome, EngineResult, Hello};
use shale_source_protocol::{ENGINE_CHECK, ENGINE_COMPILE};
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The stack of the compile thread: Typst recurses deeply on a deeply nested document.
const COMPILE_STACK: usize = 16 * 1024 * 1024;

/// Our `ssp/hello`: protocol 1.0 and 1.1 and the feature `engines` (EXT-004, EXT-221).
pub fn hello() -> Hello {
    build_hello(ID, env!("CARGO_PKG_VERSION"), "", &V1_1, &[feature::ENGINES])
}

/// A compile that is going on: the request it answers, the number that tells it from another and its cancel flag.
struct Active {
    id: Id,
    seq: u64,
    cancel: Arc<AtomicBool>,
}

/// The engine: the compiles that are going on, and the outbox a cancel answers through.
struct Compiler {
    out: Arc<Outbox>,
    active: Mutex<Vec<Active>>,
    /// how many compiles were started: the number of the next one
    started: AtomicU64,
}

impl Compiler {
    fn active(&self) -> MutexGuard<'_, Vec<Active>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `engine/check` (EXT-221): the compiler's version and the families of the fonts the add-on brings.
    fn check(&self) -> Handled {
        let checked = EngineChecked { version: COMPILER_VERSION.to_string(), fonts: bundled_families() };
        Handled::Answer(checked.validate().map_err(internal).and_then(|()| result(&checked)))
    }

    /// `engine/compile` (EXT-222): the request is checked, the compile runs on this thread; its answer is sent when it is done, unless a cancel
    /// answered it already.
    fn compile(&self, call: &Call) -> Handled {
        let req: EngineCompile = match params(call.params.clone()) {
            Ok(r) => r,
            Err(e) => return Handled::Answer(Err(e)),
        };
        if let Err(e) = req.validate() {
            return Handled::Answer(Err(invalid(e)));
        }
        if req.engine != ENGINE {
            return Handled::Answer(Err(invalid(format!("this add-on has no engine {:?}", req.engine))));
        }
        let seq = self.started.fetch_add(1, Ordering::Relaxed) + 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.active().push(Active { id: call.id.clone(), seq, cancel: Arc::clone(&cancel) });
        let mut done = catch_unwind(AssertUnwindSafe(|| compile(&req, cancel))).unwrap_or_else(|_| EngineResult::failed("the compiler stopped unexpectedly"));
        let unanswered = {
            let mut active = self.active();
            let before = active.len();
            active.retain(|a| a.seq != seq);
            active.len() != before
        };
        if !unanswered {
            return Handled::Replied;
        }
        if let Err(e) = done.validate() {
            done = EngineResult::failed(&format!("the compile's answer is not valid: {e}"));
        }
        Handled::Answer(result(&done))
    }

    /// The host ended the connection: what still compiles is told to stop.
    fn stop_all(&self) {
        for a in self.active().iter() {
            a.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl Service for Compiler {
    fn hello(&self) -> Hello {
        hello()
    }

    fn handle(&self, call: Call) -> Handled {
        match call.method.as_str() {
            ENGINE_CHECK => self.check(),
            ENGINE_COMPILE => self.compile(&call),
            _ => Handled::Unknown,
        }
    }

    /// `tasks/cancel`: the key of the compile task ends the compile with the outcome `cancelled`, answered at once; any other key is not ours.
    fn cancel(&self, key: &str) {
        if key != compile_task_key(ID, ENGINE) {
            return;
        }
        let ended = std::mem::take(&mut *self.active());
        for active in ended {
            active.cancel.store(true, Ordering::Relaxed);
            let mut cancelled = EngineResult::failed("the compile was cancelled");
            cancelled.outcome = EngineOutcome::Cancelled;
            self.out.reply(active.id, result(&cancelled));
        }
    }
}

/// Serve the host until it closes the connection. `reader` and `writer` are the helper's stdin and stdout, or the ends of an in-process
/// pipe. The helper's working directory is its own data folder (EXT-022); it keeps nothing there.
pub fn serve<R: Read + Send + 'static, W: Write + Send + 'static>(reader: R, writer: W) -> Result<(), String> {
    let out = Arc::new(Outbox::new(Box::new(writer)));
    let service = Arc::new(Compiler { out: Arc::clone(&out), active: Mutex::new(Vec::new()), started: AtomicU64::new(0) });
    let options = Options { thread_name: "typst-compile".into(), stack_size: Some(COMPILE_STACK) };
    threaded::serve(reader, &out, &service, &options);
    service.stop_all();
    Ok(())
}
