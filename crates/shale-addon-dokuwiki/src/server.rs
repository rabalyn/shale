//! The helper's side of the protocol (EXT-143, EXT-146): `serve` reads the host's requests (stdio for the helper binary, an in-process
//! pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `importer/run`, `importer/entries` and `tasks/cancel`.
//!
//! The conversion runs on a thread of its own, so a ping or a `tasks/cancel` that arrives meanwhile is answered at once and a cancelled
//! run stops at its next step (EXT-015, EXT-146). The proposals wait in memory for the host to ask for them page by page.

use crate::import::{convert, Proposals, Run};
use serde_json::{json, Value};
use shale_source_protocol::framing::{read_message, write_message, FrameError, Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NO_COMMON_VERSION};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, negotiate, ExtensionInfo, Hello, ImporterEntries, ImporterPage, ImporterRun, Proposal, ProtocolVersion, TaskCancel, TaskProgress, PAGE_SIZE};
use std::io::{BufReader, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// The most bytes of the proposals of one page (a line of the protocol is at most 1 MiB, with room for the rest of the message).
const PAGE_BYTES: usize = 600 * 1024;

/// Our `ssp/hello`: protocol 1.0 and 1.1 and the feature `importers` (EXT-004).
pub fn hello() -> Hello {
    let mut h = Hello::new(vec![ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)], &[feature::IMPORTERS]);
    h.extension = Some(ExtensionInfo { id: crate::ID.into(), version: env!("CARGO_PKG_VERSION").into(), manifest_hash: String::new() });
    h
}

/// What the main loop hears: the host's lines, and what the conversion says.
enum Event {
    Message(Message),
    Unreadable,
    Closed,
    Progress(String),
    Done(Result<Proposals, String>),
}

/// The conversion's end of a run: the cancel flag the main loop sets, and the channel to the main loop.
struct Worker {
    cancel: Arc<AtomicBool>,
    events: Sender<Event>,
}

impl Run for Worker {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn progress(&mut self, step: &str) {
        let _ = self.events.send(Event::Progress(step.to_string()));
    }
}

fn invalid(e: impl std::fmt::Display) -> RpcError {
    RpcError::new(INVALID_PARAMS, e.to_string())
}

/// The state of the helper between two messages.
struct Server {
    events: Sender<Event>,
    /// the proposals of the last run, which the pages are cut from
    entries: Vec<Proposal>,
    cancel: Arc<AtomicBool>,
    /// the key of the task of the running run, which `progress` and `tasks/cancel` name
    task: String,
    /// the id of the `importer/run` request that is being worked on
    running: Option<Id>,
}

impl Server {
    /// The page that starts at entry `from`: at most [`PAGE_SIZE`] entries and [`PAGE_BYTES`] bytes (one entry at least).
    fn page(&self, from: usize) -> ImporterPage {
        let mut page = ImporterPage::default();
        let mut bytes = 0;
        let mut at = from;
        while let Some(entry) = self.entries.get(at) {
            let size = serde_json::to_string(entry).map_or(0, |s| s.len());
            if !page.entries.is_empty() && (page.entries.len() >= PAGE_SIZE || bytes + size > PAGE_BYTES) {
                break;
            }
            bytes += size;
            page.entries.push(entry.clone());
            at += 1;
        }
        page.next = (at < self.entries.len()).then(|| at.to_string());
        page
    }

    fn hello(&self, params: Value) -> Result<Value, RpcError> {
        let theirs: Hello = serde_json::from_value(params).map_err(invalid)?;
        let ours = hello();
        negotiate(&ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))?;
        serde_json::to_value(ours).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))
    }

    /// Starts the conversion on a thread; the answer is sent when it is done ([`Server::done`]).
    fn start(&mut self, id: Id, params: Value) -> Option<Message> {
        let run: ImporterRun = match serde_json::from_value(params) {
            Ok(r) => r,
            Err(e) => return Some(Message::err(id, invalid(e))),
        };
        if self.running.is_some() {
            return Some(Message::err(id, RpcError::new(INTERNAL_ERROR, "busy: a run is going on")));
        }
        self.cancel.store(false, Ordering::Relaxed);
        self.entries.clear();
        self.task = run.task.clone();
        self.running = Some(id.clone());
        let mut worker = Worker { cancel: Arc::clone(&self.cancel), events: self.events.clone() };
        let events = self.events.clone();
        let spawned = std::thread::Builder::new().name("dokuwiki-import".into()).spawn(move || {
            let done = convert(Path::new(&run.input), Path::new(&run.output), &run.folder_name, &run.source_name, &run.left_out, &mut worker);
            let _ = events.send(Event::Done(done));
        });
        match spawned {
            Ok(_) => None,
            Err(e) => {
                self.running = None;
                Some(Message::err(id, RpcError::new(INTERNAL_ERROR, e.to_string())))
            }
        }
    }

    /// The conversion ended: the first page, or why not.
    fn done(&mut self, result: Result<Proposals, String>) -> Option<Message> {
        let id = self.running.take()?;
        match result {
            Ok(p) => {
                self.entries = p.entries;
                let mut page = self.page(0);
                page.summary = Some(p.summary);
                Some(Message::ok(id, page))
            }
            Err(why) => Some(Message::err(id, RpcError::new(INTERNAL_ERROR, why))),
        }
    }

    fn entries(&self, params: Value) -> Result<Value, RpcError> {
        let p: ImporterEntries = serde_json::from_value(params).map_err(invalid)?;
        let from: usize = p.cursor.parse().map_err(|_| invalid("the cursor is not one this helper gave"))?;
        if from == 0 || from >= self.entries.len() {
            return Err(invalid("the cursor is not one this helper gave"));
        }
        let page = self.page(from);
        page.validate().map_err(invalid)?;
        serde_json::to_value(page).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))
    }

    fn cancel(&self, params: Value) -> Result<Value, RpcError> {
        let c: TaskCancel = serde_json::from_value(params).map_err(invalid)?;
        if c.key == self.task {
            self.cancel.store(true, Ordering::Relaxed);
        }
        Ok(json!({}))
    }

    /// The answer to a request, or none while a run is going on (it answers when it is done).
    fn handle(&mut self, r: Request) -> Option<Message> {
        let outcome = match r.method.as_str() {
            methods::HELLO => self.hello(r.params),
            methods::PING => Ok(json!({})),
            methods::TASKS_CANCEL => self.cancel(r.params),
            methods::IMPORTER_RUN => return self.start(r.id, r.params),
            methods::IMPORTER_ENTRIES => self.entries(r.params),
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        Some(match outcome {
            Ok(v) => Message::ok(r.id, v),
            Err(e) => Message::err(r.id, e),
        })
    }
}

/// Reads the host's lines on a thread of its own, so that the main loop can hear a ping and a cancel while the conversion runs.
fn read_lines<R: Read + Send + 'static>(reader: R, events: Sender<Event>) -> std::io::Result<()> {
    std::thread::Builder::new().name("dokuwiki-reader".into()).spawn(move || {
        let mut reader = BufReader::new(reader);
        loop {
            let event = match read_message(&mut reader) {
                Ok(Some(m)) => Event::Message(m),
                Ok(None) | Err(FrameError::Io(_)) => Event::Closed,
                Err(_) => Event::Unreadable,
            };
            let end = matches!(event, Event::Closed);
            if events.send(event).is_err() || end {
                break;
            }
        }
    })?;
    Ok(())
}

/// Serve the host until it closes the connection. `reader` and `writer` are the helper's stdin and stdout, or the ends of an in-process
/// pipe. The helper's working directory is its own data folder (EXT-022); it keeps nothing there.
pub fn serve<R: Read + Send + 'static, W: Write>(reader: R, mut writer: W) -> Result<(), String> {
    let (events, inbox): (Sender<Event>, Receiver<Event>) = channel();
    read_lines(reader, events.clone()).map_err(|e| e.to_string())?;
    let mut server = Server { events, entries: Vec::new(), cancel: Arc::new(AtomicBool::new(false)), task: String::new(), running: None };
    let mut send = |m: &Message| write_message(&mut writer, m).map_err(|e| e.to_string());
    while let Ok(event) = inbox.recv() {
        let reply = match event {
            Event::Closed => {
                server.cancel.store(true, Ordering::Relaxed);
                return Ok(());
            }
            Event::Unreadable => None,
            Event::Progress(step) => Some(Message::notification(methods::PROGRESS, TaskProgress { key: server.task.clone(), label: "Importing a DokuWiki".into(), step: Some(step), cancellable: true })),
            Event::Done(result) => server.done(result),
            Event::Message(Message::Request(r)) => server.handle(r),
            Event::Message(_) => None,
        };
        if let Some(m) = reply {
            send(&m)?;
        }
    }
    Ok(())
}
