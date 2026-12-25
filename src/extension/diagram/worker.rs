//! The worker of one add-on (EXT-344, EXT-345, EXT-359, EXT-360): one thread, one helper process and one session per open diagram. It is the only thing that talks to the helper and the only
//! thing that reads its files, so everything that blocks happens here and never on the UI thread, and a session can reach nothing but its own folders.
//!
//! **The life of the helper (EXT-359).** It is started by the first diagram of the add-on and ended when the last session is closed (the add-on is idle then; a helper that is
//! not asked is not kept). It is started in the sandbox of an engine ([`Confinement::of`]: the run's input folder read-only, its output folder, no network, no vault, no program) and must
//! speak the feature `diagrams`; one that does not has its formats disabled with a message that names the feature ([`Disabled`](super::formats::Disabled)).
//!
//! **The restart rule (EXT-360).** A call gets at most **two attempts**. A call whose helper does not answer within its limit, or whose helper ends or cannot be started, is a failure of the
//! helper: the helper is ended (a hung one is killed), a new one is started, the session is **opened again from the bytes the host kept** (never from the disk, so a file that changed
//! meanwhile does not change the diagram under the person), and the call is made once more. When that fails too the error says so and the call is over; **nothing starts the helper again on
//! its own**, and the next call of the person starts afresh with its own two attempts. The other sessions are opened again lazily, by their next call (their bytes are kept as well). A helper
//! that died between two calls is noticed before the next one and is started again without that counting as a failure of the call. An answer that is an error, one that fails the
//! checks, and Cancel are not failures of the helper and are not tried again.

use super::error::{helper_said, DiagramError};
use super::files::{is_plain_name, read_output, Workspace};
use super::formats::Format;
use super::index_run::IndexRun;
use super::service::{Command, Opened, PageRead, Shared, Source};
use crate::busy::Cancel;
use crate::extension::engine::folder::Confinement;
use crate::extension::engine::run::{config_for, inert, limit_error, Waited, Watch};
use crate::extension::host::{Host, Status};
use serde_json::{json, Value};
use shale_source_protocol::framing::{RpcError, INTERNAL_ERROR};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, DiagramClose, DiagramOpen, DiagramOpened, DiagramPage, DiagramPageFile, DiagramPageInfo, DisplayPage, Negotiated, DIAGRAM_CLOSE, DIAGRAM_OPEN, DIAGRAM_PAGE, MAX_DISPLAY_LIST_BYTES, MAX_PICTURE_BYTES};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

mod edit;
mod index;

/// A helper that is running.
struct Live {
    host: Host,
    /// Which start of a helper this is: a session is open in one helper only.
    generation: u64,
    /// The key of the task the helper is asked to cancel.
    key: String,
}

impl Live {
    /// The helper is up and was started once by this host: a supervisor that started it again (after a crash) would have lost every session.
    fn healthy(&self) -> bool {
        self.host.status() == Status::Running && self.host.starts() == 1
    }
}

/// One open diagram.
struct State {
    format: Format,
    /// The suffix that matched, which the copy of the file is named after.
    file: String,
    /// The exact bytes the diagram was opened with (or last opened again with): what a restart opens from.
    kept: Vec<u8>,
    opened: Option<Opened>,
    /// The start of the helper this session is open in.
    open_in: Option<u64>,
    /// Opened for editing (EXT-477).
    editing: bool,
    /// An empty diagram is made instead of reading the file (EXT-514).
    new: bool,
    /// The revision the helper said last.
    revision: u64,
    /// The edits since `kept`, which a restart applies again (EXT-360).
    log: Vec<edit::Entry>,
    /// The bytes of the pages and saved files taken since the session was opened in the helper.
    outputs: u64,
}

/// What the wait of one answer came to, once the borrow of the helper is over.
enum Outcome {
    Answer(Result<Value, RpcError>, bool),
    Limit,
    GraceOver,
}

pub(super) struct Worker {
    shared: Arc<Shared>,
    rx: Receiver<Command>,
    space: Option<Workspace>,
    live: Option<Live>,
    generation: u64,
    sessions: BTreeMap<String, State>,
    /// The runs of `diagram/index` that wait or are under way, one batch at a time between the commands of the sessions (EXT-363).
    indexes: VecDeque<IndexRun>,
    /// How many folders for a batch were made (their names).
    batches: u64,
    /// A test asked the worker to end.
    #[cfg(test)]
    stopped: bool,
}

/// The host's own words for a helper that is not there, which no helper may use for an error of its own that makes it a dead one.
fn host_gave_up(e: &RpcError) -> bool {
    e.code == INTERNAL_ERROR && matches!(e.message.as_str(), "the add-on stopped" | "the add-on is restarting" | "the add-on keeps crashing" | "the add-on was refused")
}

fn died() -> DiagramError {
    DiagramError::Died("The add-on ended while it was working on the diagram.".to_string())
}

fn rejected_answer(why: &str) -> DiagramError {
    DiagramError::Rejected(format!("The add-on's answer is not one: {}", inert(why)))
}

/// The bytes of a diagram, at most `max` (EXT-360): a file of the vault is read with its size looked at before and while reading.
fn read_source(source: Source, max: u64) -> Result<Vec<u8>, DiagramError> {
    match source {
        Source::Bytes(bytes) if bytes.len() as u64 > max => Err(DiagramError::File(format!("The file is {} bytes and the limit of its format is {max}.", bytes.len()))),
        Source::Bytes(bytes) => Ok(bytes),
        Source::Path(path) => crate::limits::read_capped(&path, max).map_err(|e| DiagramError::File(format!("The file could not be read: {e}"))),
    }
}

/// A helper that negotiated the feature `diagrams` may be asked for diagrams (EXT-343).
fn require_diagrams(negotiated: Option<&Negotiated>, addon_name: &str) -> Result<(), DiagramError> {
    match negotiated {
        Some(n) if n.has(feature::DIAGRAMS) => Ok(()),
        Some(_) => Err(DiagramError::Feature(format!("{addon_name} does not speak the feature `diagrams`, which its file formats need: update the add-on and Shale together."))),
        None => Err(DiagramError::Start("The add-on did not say hello.".to_string())),
    }
}

impl Worker {
    pub(super) fn new(shared: Arc<Shared>, rx: Receiver<Command>) -> Worker {
        Worker {
            shared,
            rx,
            space: None,
            live: None,
            generation: 0,
            sessions: BTreeMap::new(),
            indexes: VecDeque::new(),
            batches: 0,
            #[cfg(test)]
            stopped: false,
        }
    }

    /// Serves the commands one after the other until nobody can send one any more; the helper and the folders go with the worker.
    pub(super) fn run(mut self) {
        // (the first worker of this process removes the run folders that earlier processes left behind, EXT-359)
        if !self.shared.swept.swap(true, Ordering::SeqCst) {
            super::files::sweep(&self.shared.data_root);
        }
        while let Some(command) = self.next_command() {
            self.handle(command);
            #[cfg(test)]
            if self.stopped {
                return;
            }
        }
    }

    /// The next command. While a run of `diagram/index` is under way the commands that wait come first, and one batch of the run is made when none waits, so a call of an open diagram
    /// waits for one small batch at most (EXT-363). None when nobody can send a command any more.
    fn next_command(&mut self) -> Option<Command> {
        loop {
            if self.indexes.is_empty() {
                return self.rx.recv().ok();
            }
            match self.rx.try_recv() {
                Ok(command) => return Some(command),
                Err(TryRecvError::Empty) => self.index_step(),
                Err(TryRecvError::Disconnected) => return None,
            }
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Index(run) => self.indexes.push_back(*run),
            Command::Open { session, format, suffix, editing, source, answer, cancel } => answer.send(self.open(session, *format, &suffix, editing, source, &cancel)),
            Command::Make { session, format, suffix, answer, cancel } => answer.send(self.make(session, *format, &suffix, &cancel)),
            Command::Edit { session, page, ops, answer, cancel } => answer.send(self.edit(&session, &page, &ops, &cancel)),
            Command::Rebase { session, base, steps, answer, cancel } => answer.send(self.rebase(&session, &base, &steps, &cancel)),
            Command::Build { session, now, way_back, answer, cancel } => answer.send(self.build(&session, &now, way_back, &cancel)),
            Command::Written { session, bytes, covered } => self.written(&session, &bytes, covered),
            Command::Reopen { session, source, answer, cancel } => answer.send(self.reopen(&session, source, &cancel)),
            Command::Page { session, page, answer, cancel } => answer.send(self.page(&session, &page, &cancel)),
            Command::Picture { session, file, bytes, answer, cancel } => answer.send(self.picture(&session, &file, bytes, &cancel)),
            Command::Close { session } => self.close(&session),
            #[cfg(test)]
            Command::Stop => self.stopped = true,
        }
    }

    fn open(&mut self, session: String, format: Format, suffix: &str, editing: bool, source: Source, cancel: &Cancel) -> Result<Opened, DiagramError> {
        if cancel.is_cancelled() {
            return Err(DiagramError::Cancelled);
        }
        let kept = read_source(source, format.decl.limits.max_bytes)?;
        let file = format!("diagram{suffix}");
        self.sessions.insert(session.clone(), State::new(format, file, kept, editing));
        match self.call(&session, cancel, |_| Ok(())) {
            Ok(()) => self.sessions.get(&session).and_then(|s| s.opened.clone()).ok_or(DiagramError::Closed),
            Err(e) => {
                self.close(&session);
                Err(e)
            }
        }
    }

    /// Opens the diagram again with new bytes. The helper forgets the old session first; when the new one fails the old bytes are the kept ones again.
    fn reopen(&mut self, session: &str, source: Source, cancel: &Cancel) -> Result<Opened, DiagramError> {
        if cancel.is_cancelled() {
            return Err(DiagramError::Cancelled);
        }
        let state = self.sessions.get(session).ok_or(DiagramError::Closed)?;
        if !state.log.is_empty() {
            return Err(DiagramError::Rejected("The diagram has changes that are not saved; it is not opened again.".to_string()));
        }
        let max = state.format.decl.limits.max_bytes;
        let bytes = read_source(source, max)?;
        self.close_in_helper(session);
        let old = {
            let state = self.sessions.get_mut(session).ok_or(DiagramError::Closed)?;
            state.open_in = None;
            std::mem::replace(&mut state.kept, bytes)
        };
        let result = self.call(session, cancel, |_| Ok(()));
        let state = self.sessions.get_mut(session).ok_or(DiagramError::Closed)?;
        match result {
            Ok(()) => state.opened.clone().ok_or(DiagramError::Closed),
            Err(e) => {
                state.kept = old;
                state.open_in = None;
                Err(e)
            }
        }
    }

    fn page(&mut self, session: &str, page: &str, cancel: &Cancel) -> Result<PageRead, DiagramError> {
        if cancel.is_cancelled() {
            return Err(DiagramError::Cancelled);
        }
        let state = self.sessions.get(session).ok_or(DiagramError::Closed)?;
        if !state.opened.as_ref().is_some_and(|o| o.pages.iter().any(|p| p.id == page)) {
            return Err(DiagramError::Rejected(format!("The diagram has no page {:?}.", inert(page))));
        }
        self.call(session, cancel, |w| w.page_once(session, page, cancel))
    }

    /// The page, after the session is open in a helper that is up.
    fn page_once(&mut self, session: &str, page: &str, cancel: &Cancel) -> Result<PageRead, DiagramError> {
        let params = DiagramPage { session: session.to_string(), page: page.to_string() };
        params.validate().map_err(|e| DiagramError::Rejected(format!("The page cannot be asked for: {e}")))?;
        let value = self.request(DIAGRAM_PAGE, json!(params), cancel)?;
        let file: DiagramPageFile = serde_json::from_value(value).map_err(|e| rejected_answer(&e.to_string()))?;
        file.validate().map_err(|e| rejected_answer(&e.to_string()))?;
        let dir = self.space.as_ref().ok_or(DiagramError::Closed)?.session_out(session);
        let bytes = read_output(&dir, &file.file, file.bytes, MAX_DISPLAY_LIST_BYTES).map_err(|e| DiagramError::Rejected(format!("The add-on's page was not taken: {}", inert(&e))))?;
        if let Some(state) = self.sessions.get_mut(session) {
            state.outputs = state.outputs.saturating_add(file.bytes);
        }
        // (the file is **not** removed here: the host never deletes, writes or creates a file by a path below `out/`, which the helper may write to and swap for a link; the file goes with the session)
        let parsed = DisplayPage::parse(&bytes).map_err(|e| DiagramError::Rejected(format!("The add-on's page is not a display list: {}", inert(&e.to_string()))))?;
        let max_items = self.sessions.get(session).map_or(0, |s| s.format.decl.limits.max_items);
        if parsed.items.len() as u64 > max_items {
            return Err(DiagramError::Rejected(format!("The add-on's page has {} items and the limit of its format is {max_items}.", parsed.items.len())));
        }
        // (what the helper could not draw on this page: inert like the notes of the file, and already bounded by the checks of `DiagramPageFile`)
        let notes = file.notes.iter().map(|n| inert(n)).collect();
        Ok(PageRead { page: parsed, notes })
    }

    /// A picture of the session's output folder: read by its plain name under the rules of the page, at most [`MAX_PICTURE_BYTES`], and without a call to the helper.
    fn picture(&self, session: &str, file: &str, bytes: u64, cancel: &Cancel) -> Result<Vec<u8>, DiagramError> {
        if cancel.is_cancelled() {
            return Err(DiagramError::Cancelled);
        }
        if !self.sessions.contains_key(session) {
            return Err(DiagramError::Closed);
        }
        let dir = self.space.as_ref().ok_or(DiagramError::Closed)?.session_out(session);
        read_output(&dir, file, bytes, MAX_PICTURE_BYTES).map_err(|e| {
            // (a look at the path to tell what the person has to do; it decides nothing about what is read)
            if is_plain_name(file) && std::fs::symlink_metadata(dir.join(file)).is_err() {
                return DiagramError::Gone("The picture is no longer there: the add-on was started again or the diagram was opened again. Ask for the page again.".to_string());
            }
            DiagramError::Rejected(format!("The picture was not taken: {}", inert(&e)))
        })
    }

    /// Closes the session: the helper is told, then its copy and its output are removed. A worker with no session left ends its helper (EXT-359).
    fn close(&mut self, session: &str) {
        self.close_in_helper(session);
        if let Some(space) = &self.space {
            space.drop_session(session);
        }
        self.sessions.remove(session);
        // (a run of `diagram/index` that is under way keeps the helper: it ends with the run, EXT-363)
        if self.sessions.is_empty() && self.indexes.is_empty() {
            self.live = None;
            self.space = None;
        }
    }

    /// `diagram/close`, when the session is open in the helper that is running; what the helper answers does not matter, a helper that does not answer is ended by the call.
    fn close_in_helper(&mut self, session: &str) {
        let open = self.sessions.get(session).and_then(|s| s.open_in);
        if open.is_none() || open != self.live.as_ref().map(|l| l.generation) {
            return;
        }
        let params = DiagramClose { session: session.to_string() };
        let _ = self.request(DIAGRAM_CLOSE, json!(params), &Cancel::default());
        if let Some(state) = self.sessions.get_mut(session) {
            state.open_in = None;
        }
    }

    /// `diagram/close` after an open that did not end well, when the helper is up and still the one the open was sent to; the answer is ignored.
    fn forget_in_helper(&mut self, session: &str) {
        if self.live.as_ref().is_some_and(Live::healthy) {
            let params = DiagramClose { session: session.to_string() };
            let _ = self.request(DIAGRAM_CLOSE, json!(params), &Cancel::default());
        }
    }

    /// The helper keeps every page and saved file it wrote, and the host deletes none of them by its path: a session that wrote more than the limit is closed, so that the next
    /// call opens it anew, with empty folders and the edits applied again. A save is one command of the worker, so none is under way here.
    fn renew_when_full(&mut self, session: &str) {
        let full = self.sessions.get(session).is_some_and(|s| s.outputs > self.shared.rules.superseded.max(4 * s.kept.len() as u64));
        if full {
            self.close_in_helper(session);
            if let Some(state) = self.sessions.get_mut(session) {
                state.open_in = None;
            }
        }
    }

    /// A call with the restart rule (see the top of this file): `op` runs once the helper is up and the session is open in it.
    fn call<T>(&mut self, session: &str, cancel: &Cancel, mut op: impl FnMut(&mut Worker) -> Result<T, DiagramError>) -> Result<T, DiagramError> {
        self.renew_when_full(session);
        match self.attempt(session, cancel, &mut op) {
            Err(first) if first.helper_failed() => {
                tracing::warn!("a diagram helper failed ({first}); it is started again once");
                self.live = None;
                match self.attempt(session, cancel, &mut op) {
                    Err(second) if second.helper_failed() => {
                        self.live = None;
                        Err(second.after_restart())
                    }
                    other => other,
                }
            }
            other => other,
        }
    }

    fn attempt<T>(&mut self, session: &str, cancel: &Cancel, op: &mut impl FnMut(&mut Worker) -> Result<T, DiagramError>) -> Result<T, DiagramError> {
        if cancel.is_cancelled() {
            return Err(DiagramError::Cancelled);
        }
        self.ensure_helper(session, cancel)?;
        self.ensure_open(session, cancel)?;
        op(self)
    }

    /// A helper that is up: the one that runs, or a new one in the sandbox of an engine that has said hello and speaks `diagrams`.
    fn ensure_helper(&mut self, session: &str, cancel: &Cancel) -> Result<(), DiagramError> {
        if self.live.as_ref().is_some_and(Live::healthy) {
            return Ok(());
        }
        self.live = None;
        let format = self.sessions.get(session).ok_or(DiagramError::Closed)?.format.clone();
        self.start_helper(&format, cancel)
    }

    /// A new helper for `format` in the sandbox of an engine, which has said hello and speaks `diagrams`: for a session, or for a run of `diagram/index`.
    fn start_helper(&mut self, format: &Format, cancel: &Cancel) -> Result<(), DiagramError> {
        if format.capabilities.network || format.capabilities.programs {
            tracing::warn!(addon = %format.addon, "the manifest of a file format asks for the network or for programs: a file format gets neither");
        }
        if self.space.is_none() {
            self.space = Some(Workspace::create(&self.shared.data_root).map_err(|e| DiagramError::Start(format!("The folder for the diagram could not be made ({e})")))?);
        }
        let dirs = self.space.as_ref().map(|s| s.dirs().clone()).ok_or(DiagramError::Closed)?;
        let c = Confinement::of(&dirs);
        let launcher = (self.shared.make)(&format.addon, format.helper.clone(), c.capabilities, c.read, c.write).map_err(|e| DiagramError::Start(format!("The add-on cannot be started: {e}")))?;
        let host = Host::new(config_for(&format.addon, feature::DIAGRAMS), launcher).map_err(|e| DiagramError::Start(format!("The add-on could not be started ({e})")))?;
        let clock = (self.shared.clock)();
        let watch = Watch { clock: clock.as_ref(), wall: self.shared.rules.call, grace: self.shared.rules.cancel_grace, cancel, progress: &|_| {} };
        watch.started_for(&host, |_| Ok(()))?;
        if let Err(e) = require_diagrams(host.negotiated().as_ref(), &format.addon_name) {
            if let DiagramError::Feature(why) = &e {
                self.shared.disabled.set(&format.addon, &format.version, why.clone());
            }
            return Err(e);
        }
        // (a helper that holds open diagrams is not stopped for being quiet: the sessions are its state)
        host.set_long_lived(true);
        self.generation += 1;
        self.live = Some(Live { host, generation: self.generation, key: format!("{}/diagram", format.addon) });
        Ok(())
    }

    /// The session is open in the helper that runs: `diagram/open` with the folders of the session and the bytes the host kept.
    fn ensure_open(&mut self, session: &str, cancel: &Cancel) -> Result<(), DiagramError> {
        let generation = self.live.as_ref().map(|l| l.generation).ok_or_else(died)?;
        if self.sessions.get(session).ok_or(DiagramError::Closed)?.open_in == Some(generation) {
            return Ok(());
        }
        let opened = match self.open_in_helper(session, cancel) {
            Ok(opened) => opened,
            Err(e) => {
                // (the helper may hold the session after an open that was cancelled, refused by the checks or failed: it is told to forget it; the answer does not matter)
                self.forget_in_helper(session);
                return Err(e);
            }
        };
        let state = self.sessions.get_mut(session).ok_or(DiagramError::Closed)?;
        state.revision = opened.revision;
        state.opened = Some(opened);
        state.open_in = Some(generation);
        state.outputs = 0;
        self.replay(session, cancel)
    }

    fn open_in_helper(&mut self, session: &str, cancel: &Cancel) -> Result<Opened, DiagramError> {
        let state = self.sessions.get(session).ok_or(DiagramError::Closed)?;
        let (format, file) = (state.format.clone(), state.file.clone());
        let (file_bytes, state_editing, state_new) = (state.kept.len() as u64, state.editing, state.new);
        let base: Arc<[u8]> = Arc::from(state.kept.as_slice());
        let space = self.space.as_ref().ok_or(DiagramError::Closed)?;
        let (input, output) = space.put_session(session, &file, &state.kept).map_err(|e| DiagramError::File(format!("The diagram could not be prepared for the add-on ({e})")))?;
        let params = DiagramOpen {
            session: session.to_string(),
            format: format.decl.id.clone(),
            in_dir: input.to_string_lossy().into_owned(),
            file: file.clone(),
            out_dir: output.to_string_lossy().into_owned(),
            editing: state_editing,
            new: state_new,
        };
        params.validate().map_err(|e| DiagramError::Rejected(format!("The diagram cannot be opened: {e}")))?;
        let value = self.request(DIAGRAM_OPEN, json!(params), cancel)?;
        let opened: DiagramOpened = serde_json::from_value(value).map_err(|e| rejected_answer(&e.to_string()))?;
        opened.validate_for(&format.decl, &file).map_err(|e| rejected_answer(&e.to_string()))?;
        Ok(Opened {
            pages: opened.pages.into_iter().map(|p| DiagramPageInfo { id: p.id, name: inert(&p.name) }).collect(),
            read_only: opened.read_only.as_deref().map(inert),
            notes: opened.notes.iter().map(|n| inert(n)).collect(),
            revision: opened.revision,
            file_bytes,
            base,
        })
    }

    /// One request to the helper, waited for with the clock of the call (EXT-360) and Cancel (EXT-225). A helper that does not answer in time, or does not answer Cancel in its
    /// grace, is ended; one that ended is dropped; an answer that is an error is the helper's words and no failure of the helper.
    fn request(&mut self, method: &str, params: Value, cancel: &Cancel) -> Result<Value, DiagramError> {
        self.request_within(method, params, cancel, self.shared.rules.call)
    }

    /// [`Worker::request`] with the time `wall` for the answer: a call over many files has the time of one call for each of them (EXT-360).
    fn request_within(&mut self, method: &str, params: Value, cancel: &Cancel, wall: Duration) -> Result<Value, DiagramError> {
        let outcome = {
            let live = self.live.as_ref().filter(|l| l.healthy()).ok_or_else(died)?;
            let clock = (self.shared.clock)();
            let watch = Watch { clock: clock.as_ref(), wall, grace: self.shared.rules.cancel_grace, cancel, progress: &|_| {} };
            let pending = live.host.request(method, params);
            match watch.answer(&live.host, &pending, &live.key) {
                (Waited::Answer(answer), asked) => Outcome::Answer(answer, asked),
                (Waited::Limit, _) => Outcome::Limit,
                (Waited::GraceOver, _) => Outcome::GraceOver,
            }
        };
        match outcome {
            Outcome::Limit => {
                self.live = None;
                Err(limit_error(wall).into())
            }
            Outcome::GraceOver => {
                self.live = None;
                Err(DiagramError::Cancelled)
            }
            Outcome::Answer(_, true) => Err(DiagramError::Cancelled),
            Outcome::Answer(Err(e), false) if host_gave_up(&e) || !self.live.as_ref().is_some_and(Live::healthy) => {
                self.live = None;
                Err(died())
            }
            Outcome::Answer(Err(e), false) => Err(helper_said(&e.message)),
            Outcome::Answer(Ok(value), false) => Ok(value),
        }
    }
}
