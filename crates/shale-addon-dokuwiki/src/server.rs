//! The helper's side of the protocol (EXT-143, EXT-146): `serve` reads the host's requests (stdio for the helper binary, an in-process
//! pipe for the host's tests, EXT-008) and answers `ssp/hello`, `ssp/ping`, `importer/run`, `importer/entries` and `tasks/cancel`.
//!
//! The request loop is the SDK's (`shale_addon_sdk::threaded`, EXT-251): every request runs on a thread of its own, so a ping or a
//! `tasks/cancel` that arrives while the conversion runs is answered at once and a cancelled run stops at its next step (EXT-015,
//! EXT-146). The proposals wait in memory for the host to ask for them page by page.

use crate::import::{convert, Proposals, Run};
use serde_json::Value;
use shale_addon_sdk::error::{internal, invalid, params, result};
use shale_addon_sdk::hello::{hello as build_hello, V1_1};
use shale_addon_sdk::threaded::{self, Answer, Call, Handled, Options, Outbox, Service};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, Hello, ImporterEntries, ImporterPage, ImporterRun, Proposal, TaskProgress, PAGE_SIZE};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

/// The most bytes of the proposals of one page (a line of the protocol is at most 1 MiB, with room for the rest of the message).
const PAGE_BYTES: usize = 600 * 1024;

/// Our `ssp/hello`: protocol 1.0 and 1.1 and the feature `importers` (EXT-004).
pub fn hello() -> Hello {
    build_hello(crate::ID, env!("CARGO_PKG_VERSION"), "", &V1_1, &[feature::IMPORTERS])
}

/// The conversion's end of a run: the cancel flag of the SDK's outbox, and the progress notifications to the host.
struct Worker {
    out: Arc<Outbox>,
    task: String,
}

impl Run for Worker {
    fn cancelled(&self) -> bool {
        self.out.is_cancelled(&self.task)
    }

    fn progress(&mut self, step: &str) {
        self.out.notify(methods::PROGRESS, TaskProgress { key: self.task.clone(), label: "Importing a DokuWiki".into(), step: Some(step.to_string()), cancellable: true });
    }
}

/// What the helper keeps between two requests.
#[derive(Default)]
struct State {
    /// the proposals of the last run, which the pages are cut from
    entries: Vec<Proposal>,
    /// a run is going on
    running: bool,
}

/// Ends a run's claim on the state, also when the run's thread panics.
struct Running<'a>(&'a Importer);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.state().running = false;
    }
}

/// The importer: its state and the answers to its methods.
#[derive(Default)]
struct Importer {
    state: Mutex<State>,
}

/// The page that starts at entry `from`: at most [`PAGE_SIZE`] entries and [`PAGE_BYTES`] bytes (one entry at least).
fn page(entries: &[Proposal], from: usize) -> ImporterPage {
    let mut page = ImporterPage::default();
    let mut bytes = 0;
    let mut at = from;
    while let Some(entry) = entries.get(at) {
        let size = serde_json::to_string(entry).map_or(0, |s| s.len());
        if !page.entries.is_empty() && (page.entries.len() >= PAGE_SIZE || bytes + size > PAGE_BYTES) {
            break;
        }
        bytes += size;
        page.entries.push(entry.clone());
        at += 1;
    }
    page.next = (at < entries.len()).then(|| at.to_string());
    page
}

impl Importer {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `importer/run`: converts on this request's thread; the answer is the first page, or why not.
    fn run(&self, call: &Call) -> Answer {
        let run: ImporterRun = params(call.params.clone())?;
        {
            let mut state = self.state();
            if state.running {
                return Err(internal("busy: a run is going on"));
            }
            state.running = true;
            state.entries.clear();
        }
        let _claim = Running(self);
        // an older cancel of this task does not stop this run
        call.out.clear_cancel(&run.task);
        let mut worker = Worker { out: call.out.clone(), task: run.task.clone() };
        let done: Result<Proposals, String> = convert(Path::new(&run.input), Path::new(&run.output), &run.folder_name, &run.source_name, &run.left_out, &mut worker);
        let proposals = done.map_err(internal)?;
        let mut first = page(&proposals.entries, 0);
        first.summary = Some(proposals.summary);
        self.state().entries = proposals.entries;
        result(&first)
    }

    fn entries(&self, p: Value) -> Answer {
        let p: ImporterEntries = params(p)?;
        let from: usize = p.cursor.parse().map_err(|_| invalid("the cursor is not one this helper gave"))?;
        let state = self.state();
        if from == 0 || from >= state.entries.len() {
            return Err(invalid("the cursor is not one this helper gave"));
        }
        let page = page(&state.entries, from);
        page.validate().map_err(invalid)?;
        result(&page)
    }
}

impl Service for Importer {
    fn hello(&self) -> Hello {
        hello()
    }

    fn handle(&self, call: Call) -> Handled {
        match call.method.as_str() {
            methods::IMPORTER_RUN => Handled::Answer(self.run(&call)),
            methods::IMPORTER_ENTRIES => Handled::Answer(self.entries(call.params)),
            _ => Handled::Unknown,
        }
    }
}

/// Serve the host until it closes the connection. `reader` and `writer` are the helper's stdin and stdout, or the ends of an in-process
/// pipe. The helper's working directory is its own data folder (EXT-022); it keeps nothing there.
pub fn serve<R: Read + Send + 'static, W: Write + Send + 'static>(reader: R, writer: W) -> Result<(), String> {
    let out = Arc::new(Outbox::new(Box::new(writer)));
    let service = Arc::new(Importer::default());
    let options = Options { thread_name: "dokuwiki-import".into(), stack_size: None };
    threaded::serve(reader, &out, &service, &options);
    Ok(())
}
