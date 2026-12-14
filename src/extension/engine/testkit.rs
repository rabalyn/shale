//! A tiny engine for the tests of the compile service (EXT-221 to EXT-226): an add-on `testengine` run in process over the pipe transport, scripted by a [`Script`], which records
//! what the host handed it in a [`Seen`]. It speaks the protocol as a real helper does: it answers `hello`, `engine/check` and `engine/compile`, reports progress, stops on
//! `tasks/cancel`, and leaves `out.pdf` in its output folder as the script says.
#![cfg(test)]

use crate::extension::engine::catalog::Engine;
use crate::extension::engine::run::Clock;
use crate::extension::launch::{InProcessLauncher, Launcher};
use serde_json::{json, Value};
use shale_source_protocol::framing::{Id, Message, Request, RpcError, METHOD_NOT_FOUND};
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{feature, methods, Capabilities, EngineChecked, EngineCompile, EngineDecl, ExtensionInfo, Hello, ProtocolVersion, TaskProgress, TemplatesBuild, ENGINE_CHECK, ENGINE_COMPILE, TEMPLATES_BUILD};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const ADDON: &str = "testengine";

/// The engine the tests run: its limits are the ones of `wall_seconds`, `max_pages` and `max_bytes`.
pub(crate) fn engine(wall_seconds: u64, max_pages: u64, max_bytes: u64) -> Engine {
    engine_accepting("typst", wall_seconds, max_pages, max_bytes)
}

/// The same engine for a LaTeX document (EXT-267): it accepts `latex` and its manifest asks for `programs` as well.
pub(crate) fn latex_engine(wall_seconds: u64, max_pages: u64, max_bytes: u64) -> Engine {
    let mut engine = engine_accepting("latex", wall_seconds, max_pages, max_bytes);
    engine.capabilities.programs = true;
    engine
}

fn engine_accepting(accepts: &str, wall_seconds: u64, max_pages: u64, max_bytes: u64) -> Engine {
    let decl: EngineDecl = serde_json::from_value(json!({
        "id": accepts, "name": "Test engine", "output": "pdf", "accepts": accepts,
        "limits": {"wall_seconds": wall_seconds, "max_pages": max_pages, "max_bytes": max_bytes}
    }))
    .unwrap();
    // (a manifest that asks for the network: the sandbox of a run does not give it, EXT-224)
    Engine { addon: ADDON.into(), addon_name: "Test engine".into(), decl, helper: Default::default(), capabilities: Capabilities { network: true, ..Capabilities::default() }, on: true }
}

/// What the helper leaves in its output folder before it answers.
#[derive(Clone)]
pub(crate) enum Out {
    Nothing,
    Bytes(Vec<u8>),
    /// `out.pdf` is a symbolic link to a file that is a PDF.
    Link,
    /// `out.pdf` and `main.log` (EXT-268), with these bytes.
    PdfAndLog(Vec<u8>, Vec<u8>),
    /// Only `main.log`, with these bytes: the compile failed.
    LogOnly(Vec<u8>),
}

/// What the helper does with `engine/compile`.
#[derive(Clone)]
pub(crate) enum Act {
    /// It leaves its output and answers `value` at once.
    Answer(Value),
    /// It waits for `tasks/cancel` and then answers `value`.
    AnswerAfterCancel(Value),
    /// It never answers; it answers pings and `tasks/cancel` and reads until the host ends it.
    Hang,
}

#[derive(Clone)]
pub(crate) struct Script {
    pub features: Vec<&'static str>,
    pub act: Act,
    pub out: Out,
    /// It sends one `progress` notification when it gets `engine/compile`.
    pub progress: bool,
    pub checked: EngineChecked,
    /// The files it leaves in `set/` of its output folder before it answers `templates/build` (EXT-273): `(relative path with /, bytes)`.
    pub set: Vec<(String, Vec<u8>)>,
}

impl Default for Script {
    fn default() -> Script {
        Script { features: vec![feature::ENGINES], act: Act::Hang, out: Out::Nothing, progress: false, checked: EngineChecked { version: "Test 1.0".into(), fonts: vec!["Test Sans".into()] }, set: Vec::new() }
    }
}

/// What the helper saw and did.
#[derive(Default)]
pub(crate) struct Seen {
    pub params: Mutex<Option<EngineCompile>>,
    /// The params of `templates/build` when one came.
    pub templates: Mutex<Option<TemplatesBuild>>,
    /// The names of the files below the input folder when the compile came, sorted, with `/`.
    pub input: Mutex<Vec<String>>,
    pub got_cancel: AtomicUsize,
    pub checks: AtomicUsize,
    /// The params of the last `engine/check`.
    pub check_params: Mutex<Option<Value>>,
    /// `engine/compile` has come: the helper is working.
    pub compiling: AtomicBool,
    /// The host is gone: the helper's connection ended.
    pub ended: AtomicBool,
}

/// The launcher of the test engine and what it will have seen.
pub(crate) fn launcher(script: Script) -> (Box<dyn Launcher>, Arc<Seen>) {
    let seen = Arc::new(Seen::default());
    let for_thread = Arc::clone(&seen);
    (Box::new(InProcessLauncher::new(move |end| serve(end, &script, &for_thread))), seen)
}

/// A clock that counts instead of timing (EXT-225, DEV-130): while the helper is compiling each look at it is one more second, before that it stands still. `looks` is how many
/// times the wait looked while the helper worked.
pub(crate) struct Ticks {
    seen: Arc<Seen>,
    n: AtomicU64,
}

impl Ticks {
    pub(crate) fn new(seen: &Arc<Seen>) -> Ticks {
        Ticks { seen: Arc::clone(seen), n: AtomicU64::new(0) }
    }

    pub(crate) fn looks(&self) -> u64 {
        self.n.load(Ordering::SeqCst)
    }
}

impl Clock for Ticks {
    fn elapsed(&self) -> Duration {
        if !self.seen.compiling.load(Ordering::SeqCst) {
            return Duration::ZERO;
        }
        Duration::from_secs(self.n.fetch_add(1, Ordering::SeqCst))
    }
}

impl Clock for Arc<Ticks> {
    fn elapsed(&self) -> Duration {
        self.as_ref().elapsed()
    }
}

fn input_names(dir: &str) -> Vec<String> {
    fn walk(base: &Path, at: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(base, &path, out);
            } else {
                out.push(path.strip_prefix(base).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"));
            }
        }
    }
    let mut names = Vec::new();
    walk(Path::new(dir), Path::new(dir), &mut names);
    names.sort();
    names
}

fn leave(out: &Out, out_dir: &str) {
    let path = Path::new(out_dir).join("out.pdf");
    match out {
        Out::Nothing => {}
        Out::Bytes(bytes) => std::fs::write(&path, bytes).unwrap(),
        Out::PdfAndLog(pdf, log) => {
            std::fs::write(&path, pdf).unwrap();
            std::fs::write(Path::new(out_dir).join("main.log"), log).unwrap();
        }
        Out::LogOnly(log) => std::fs::write(Path::new(out_dir).join("main.log"), log).unwrap(),
        Out::Link => {
            let target = Path::new(out_dir).join("decoy.pdf");
            std::fs::write(&target, b"%PDF-1.7 decoy").unwrap();
            crate::fsutil::must_link(&target, &path);
        }
    }
}

struct Peer<'a> {
    end: PipeEndpoint,
    seen: &'a Seen,
}

impl Peer<'_> {
    fn send(&mut self, m: &Message) {
        let _ = self.end.send(m);
    }

    /// Answers a request that is neither a check nor a compile; `tasks/cancel` is counted.
    fn misc(&mut self, r: Request) {
        let reply = match r.method.as_str() {
            methods::PING => Message::ok(r.id, json!({})),
            methods::TASKS_CANCEL => {
                self.seen.got_cancel.fetch_add(1, Ordering::SeqCst);
                Message::ok(r.id, json!({}))
            }
            other => Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        self.send(&reply);
    }

    /// Reads until `done` says so or the host is gone; false when the host is gone.
    fn read_until(&mut self, done: impl Fn(&Seen) -> bool) -> bool {
        while !done(self.seen) {
            match self.end.recv() {
                Ok(Some(Message::Request(r))) => self.misc(r),
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return false,
            }
        }
        true
    }

    fn compile(&mut self, r: Request, script: &Script) -> bool {
        let Ok(p) = serde_json::from_value::<EngineCompile>(r.params.clone()) else {
            self.send(&Message::err(r.id, RpcError::new(shale_source_protocol::framing::INVALID_PARAMS, "bad params")));
            return true;
        };
        *self.seen.input.lock().unwrap() = input_names(&p.in_dir);
        *self.seen.params.lock().unwrap() = Some(p.clone());
        self.job(r.id, script, &p.out_dir, (format!("{ADDON}/{}-compile", p.engine), "Compiling"))
    }

    /// `templates/build` (EXT-273): the params are kept, and the files of the script's `set` are left in `set/` of the output folder.
    fn templates(&mut self, r: Request, script: &Script) -> bool {
        let Ok(p) = serde_json::from_value::<TemplatesBuild>(r.params.clone()) else {
            self.send(&Message::err(r.id, RpcError::new(shale_source_protocol::framing::INVALID_PARAMS, "bad params")));
            return true;
        };
        *self.seen.input.lock().unwrap() = input_names(&p.in_dir);
        *self.seen.templates.lock().unwrap() = Some(p.clone());
        self.job(r.id, script, &p.out_dir, (format!("{ADDON}/{}-templates", p.engine), "Working"))
    }

    /// What a helper does with a job it was given: the script's `act`, with `progress` under the key and the label of `task`.
    fn job(&mut self, id: Id, script: &Script, out_dir: &str, task: (String, &str)) -> bool {
        let (key, label) = task;
        self.seen.compiling.store(true, Ordering::SeqCst);
        if script.progress {
            self.send(&Message::notification(methods::PROGRESS, TaskProgress { key, label: label.into(), step: None, cancellable: true }));
        }
        match &script.act {
            Act::Answer(value) => {
                leave(&script.out, out_dir);
                leave_set(&script.set, out_dir);
                self.send(&Message::ok(id, value));
                true
            }
            Act::AnswerAfterCancel(value) => {
                if !self.read_until(|s| s.got_cancel.load(Ordering::SeqCst) > 0) {
                    return false;
                }
                self.send(&Message::ok(id, value));
                true
            }
            Act::Hang => self.read_until(|_| false),
        }
    }
}

/// The files of a proposed set, below `set/` of the output folder.
fn leave_set(files: &[(String, Vec<u8>)], out_dir: &str) {
    for (rel, bytes) in files {
        let path = rel.split('/').fold(Path::new(out_dir).join("set"), |p, part| p.join(part));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
}

fn serve(end: PipeEndpoint, script: &Script, seen: &Arc<Seen>) {
    let mut peer = Peer { end, seen };
    while let Ok(Some(m)) = peer.end.recv() {
        let Message::Request(r) = m else { continue };
        match r.method.as_str() {
            methods::HELLO => {
                let mut hello = Hello::new(vec![ProtocolVersion::CURRENT], &script.features);
                hello.extension = Some(ExtensionInfo { id: ADDON.into(), version: "1".into(), manifest_hash: String::new() });
                peer.send(&Message::ok(r.id, hello));
            }
            ENGINE_CHECK => {
                seen.checks.fetch_add(1, Ordering::SeqCst);
                *seen.check_params.lock().unwrap() = Some(r.params.clone());
                peer.send(&Message::ok(r.id, &script.checked));
            }
            ENGINE_COMPILE => {
                if !peer.compile(r, script) {
                    break;
                }
            }
            TEMPLATES_BUILD => {
                if !peer.templates(r, script) {
                    break;
                }
            }
            _ => peer.misc(r),
        }
    }
    seen.ended.store(true, Ordering::SeqCst);
}
