//! The calls the tab of a diagram makes (EXT-344, EXT-345, EXT-359, EXT-360), all **non-blocking**: [`Diagrams::open`] and the methods of a [`Session`] send a command to the worker of the
//! add-on and return a [`Reply`] at once, which the window polls once per frame ([`Reply::poll`]); the worker's waker says when there is something to poll. Everything that blocks (reading the
//! file, the helper's start, each call, reading the helper's files) runs on the worker thread of the add-on, never on the UI thread, and no lock is held across a call: the only lock is the
//! map of the workers, held for the time it takes to clone a channel's sender.
//!
//! The parts: `worker` (one thread and one helper process per add-on, one session per open diagram, the restart rule), `files` (the folders and the safe reading), `formats` (the registry),
//! `reload` (when to open again) and `error`.

use super::error::DiagramError;
use super::formats::{Disabled, Format, Match};
use super::index_run::Slow;
use super::worker::Worker;
use crate::busy::Cancel;
use crate::chat::Waker;
use crate::extension::engine::call::MakeLauncher;
use crate::extension::engine::run::{Clock, WallClock};
use shale_source_protocol::{DiagramPageInfo, DisplayPage, EditOp};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, SendError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The limit of one call to a helper, in seconds (EXT-360); `diagram/index` and `diagram/relink` would have it per file.
pub const CALL_SECONDS: u64 = 10;

/// How the time of a call is told: a new clock for each call. The real one is the wall clock; a test passes one that counts (DEV-130).
pub type ClockMaker = Arc<dyn Fn() -> Box<dyn Clock> + Send + Sync>;

/// How often a thread that waits for a reply looks at its cancel flag.
const WAIT_STEP: Duration = Duration::from_millis(25);

/// The limits of a call.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// How long a call (and the start of the helper) may take before the helper is ended (EXT-360).
    pub call: Duration,
    /// How long a helper has after Cancel before it is ended.
    pub cancel_grace: Duration,
    /// How many bytes of pages and saved files one start of a session may write before it is opened anew, which removes them (at least four times the file).
    pub superseded: u64,
}

impl Default for Rules {
    fn default() -> Rules {
        Rules { call: Duration::from_secs(CALL_SECONDS), cancel_grace: Duration::from_secs(2), superseded: 64 << 20 }
    }
}

/// What every worker shares.
pub(super) struct Shared {
    pub(super) data_root: PathBuf,
    pub(super) make: MakeLauncher,
    pub(super) waker: Waker,
    pub(super) clock: ClockMaker,
    pub(super) rules: Rules,
    pub(super) disabled: Disabled,
    pub(super) slow: Slow,
    pub(super) next: AtomicU64,
    /// The run folders of earlier processes have been looked at ([`super::files::sweep`]).
    pub(super) swept: AtomicBool,
}

/// Where the bytes of a diagram come from.
#[derive(Debug, Clone)]
pub enum Source {
    /// A file of the vault, which the worker reads (never more than the limit of the format, checked before and while reading, EXT-360). Nothing ever writes it.
    Path(PathBuf),
    /// Bytes the caller has read already (an embed or an export reads the file once, digests it for its cache and hands the same bytes over, EXT-362; the tab names the file and the worker
    /// reads it). The limit of the format is checked on them as on a file.
    Bytes(Vec<u8>),
}

/// A page as `diagram/page` gave it: the display list, and what the add-on says it could not draw on **this page** (made inert and bounded as the notes of [`Opened`] are, EXT-345). It
/// reads as the display list it holds.
#[derive(Debug, Clone)]
pub struct PageRead {
    pub page: DisplayPage,
    pub notes: Vec<String>,
}

impl std::ops::Deref for PageRead {
    type Target = DisplayPage;
    fn deref(&self) -> &DisplayPage {
        &self.page
    }
}

/// What `diagram/open` answered, checked (EXT-344). Every text is made inert (`remote_text`, EXT-017).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub pages: Vec<DiagramPageInfo>,
    /// Why the diagram is read-only; a file of a read-only suffix always has a reason.
    pub read_only: Option<String>,
    pub notes: Vec<String>,
    pub revision: u64,
    /// The size of the file the helper was given.
    pub file_bytes: u64,
    /// The very bytes the helper was given: what an edit starts from, so that a write can be checked against them (EXT-356).
    pub base: Arc<[u8]>,
}

/// What `diagram/edit` answered (EXT-349).
#[derive(Debug, Clone, PartialEq)]
pub struct Edited {
    /// The ops that undo the edit, in the order to apply them.
    pub inverse: Vec<EditOp>,
}

/// A file the add-on made of the edited diagram, which the host has read back and compared (EXT-355).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub bytes: Arc<[u8]>,
    /// How many edits since the base the file holds.
    pub covered: usize,
    /// Why this file must not take the place of the original, though it shows what is on screen (EXT-366); it may be written to a new name.
    pub refused: Option<String>,
}

/// A request to a worker.
pub(super) enum Command {
    Open {
        session: String,
        format: Box<Format>,
        suffix: String,
        editing: bool,
        source: Source,
        answer: Answer<Opened>,
        cancel: Cancel,
    },
    Reopen {
        session: String,
        source: Source,
        answer: Answer<Opened>,
        cancel: Cancel,
    },
    Page {
        session: String,
        page: String,
        answer: Answer<PageRead>,
        cancel: Cancel,
    },
    Picture {
        session: String,
        file: String,
        bytes: u64,
        answer: Answer<Vec<u8>>,
        cancel: Cancel,
    },
    Close {
        session: String,
    },
    /// The bytes of an empty diagram (EXT-514).
    Make {
        session: String,
        format: Box<Format>,
        suffix: String,
        answer: Answer<Arc<[u8]>>,
        cancel: Cancel,
    },
    Edit {
        session: String,
        page: String,
        ops: Vec<EditOp>,
        answer: Answer<Edited>,
        cancel: Cancel,
    },
    /// The file of the edited diagram (EXT-355, EXT-366).
    Rebase {
        session: String,
        base: Arc<[u8]>,
        steps: Vec<(String, Vec<EditOp>)>,
        answer: Answer<Option<(usize, String)>>,
        cancel: Cancel,
    },
    Build {
        session: String,
        now: String,
        way_back: bool,
        answer: Answer<Built>,
        cancel: Cancel,
    },
    /// The file of [`Command::Build`] is in the vault: it is what a restart opens from now.
    Written {
        session: String,
        bytes: Arc<[u8]>,
        covered: usize,
    },
    /// A run of `diagram/index` over many files, served one batch at a time between the other commands (EXT-363, [`super::index_run`]).
    Index(Box<super::index_run::IndexRun>),
    /// A test ends the worker, as a panic would.
    #[cfg(test)]
    Stop,
}

/// The sending half of a [`Reply`].
pub(super) struct Answer<T> {
    tx: Sender<Result<T, DiagramError>>,
    waker: Waker,
}

impl<T> Answer<T> {
    /// Gives the answer and wakes the window.
    pub(super) fn send(self, result: Result<T, DiagramError>) {
        let _ = self.tx.send(result);
        (self.waker)();
    }
}

/// An answer that comes later. The window polls it once per frame; it never blocks.
pub struct Reply<T> {
    rx: Receiver<Result<T, DiagramError>>,
    cancel: Cancel,
    finished: bool,
}

impl<T> Reply<T> {
    /// The answer when it is there (once; later calls give none), none while the worker is at it. A worker that ended without an answer is an error.
    pub fn poll(&mut self) -> Option<Result<T, DiagramError>> {
        if self.finished {
            return None;
        }
        let got = match self.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err(DiagramError::Closed),
        };
        self.finished = true;
        Some(got)
    }

    /// Waits for the answer on the calling thread, which is **not the window's** (an export, a job of an embed): it gives the answer, or `Cancelled` when `cancelled` says so (the call is
    /// then cancelled, EXT-225), or `Timeout` after `give_up_after` (a guard against a hang: every call has its own limit, EXT-360, so this is long). A reply that was polled has none.
    pub fn wait(&mut self, cancelled: &dyn Fn() -> bool, give_up_after: Duration) -> Result<T, DiagramError> {
        if self.finished {
            return Err(DiagramError::Closed);
        }
        let started = std::time::Instant::now();
        loop {
            if cancelled() {
                self.cancel();
                self.finished = true;
                return Err(DiagramError::Cancelled);
            }
            if started.elapsed() > give_up_after {
                self.cancel();
                self.finished = true;
                return Err(DiagramError::Timeout("The add-on did not answer in time.".to_string()));
            }
            match self.rx.recv_timeout(WAIT_STEP) {
                Ok(answer) => {
                    self.finished = true;
                    return answer;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    self.finished = true;
                    return Err(DiagramError::Closed);
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    /// The person's Cancel: the call stops at its next step (a call that is running is asked to stop, and the helper is ended when it does not, EXT-225).
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
}

/// A reply and its answer, with the person's Cancel between them.
fn make_reply<T>(waker: &Waker) -> (Answer<T>, Reply<T>, Cancel) {
    let (tx, rx) = channel();
    let cancel = Cancel::default();
    (Answer { tx, waker: Arc::clone(waker) }, Reply { rx, cancel: cancel.clone(), finished: false }, cancel)
}

/// One open diagram. The calls of a session reach its own folders only; dropping it closes it (`diagram/close`, then its copy and its output are removed).
pub struct Session {
    id: String,
    tx: Sender<Command>,
    waker: Waker,
    closed: bool,
}

impl Session {
    /// The id of the session, which the helper knows it by.
    #[cfg(test)]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// `diagram/page`: the display list of the page `page` (an id of [`Opened::pages`]), read from the session's own output folder and checked (EXT-345, EXT-348).
    pub fn page(&self, page: &str) -> Reply<PageRead> {
        let (answer, reply, cancel) = make_reply(&self.waker);
        self.send(Command::Page { session: self.id.clone(), page: page.to_string(), answer, cancel });
        reply
    }

    /// The bytes of the picture `file` of an item (`Picture::file`, with its `bytes`), read from the session's output folder under the rules of the display list, at most 64 MiB. Only on request.
    ///
    /// **Ask for the pictures when the page arrives.** The output folder of a session is emptied whenever the diagram is opened again in a helper (after [`Session::reopen`], or after a helper that failed
    /// was started again), so a picture of a page read before is gone then: the answer is [`DiagramError::Gone`], and the tab asks for the page again (`Session::page`), which makes the helper write its pictures
    /// anew, and then for the pictures.
    pub fn picture(&self, file: &str, bytes: u64) -> Reply<Vec<u8>> {
        let (answer, reply, cancel) = make_reply(&self.waker);
        self.send(Command::Picture { session: self.id.clone(), file: file.to_string(), bytes, answer, cancel });
        reply
    }

    /// Opens the diagram again with new bytes (the file changed on disk, [`super::reload::decide`]): the helper is asked to close the session and open it again, and the host keeps the new bytes for a
    /// restart. When this fails the old bytes are kept and the diagram is still the old one.
    pub fn reopen(&self, source: Source) -> Reply<Opened> {
        let (answer, reply, cancel) = make_reply(&self.waker);
        self.send(Command::Reopen { session: self.id.clone(), source, answer, cancel });
        reply
    }

    /// Brings the session to `base` and `steps` (page and ops), whatever it held: it is opened again in the helper and the steps are applied one by one (EXT-360). Used when the
    /// window cannot tell whether an edit was made.
    pub fn rebase(&self, base: Arc<[u8]>, steps: Vec<(String, Vec<EditOp>)>) -> Reply<Option<(usize, String)>> {
        let (answer, reply, cancel) = make_reply(&self.waker);
        self.send(Command::Rebase { session: self.id.clone(), base, steps, answer, cancel });
        reply
    }

    /// `diagram/edit` (EXT-349). The worker keeps what was applied, to replay it when the helper has to be started again (EXT-360).
    pub fn edit(&self, page: &str, ops: Vec<EditOp>) -> Reply<Edited> {
        let (answer, reply, cancel) = make_reply(&self.waker);
        self.send(Command::Edit { session: self.id.clone(), page: page.to_string(), ops, answer, cancel });
        reply
    }

    /// The file the diagram is now, checked by the host (EXT-355); with `way_back` also that undoing every edit gives the bytes it started from (EXT-366).
    pub fn build(&self, now: String, way_back: bool) -> Reply<Built> {
        let (answer, reply, cancel) = make_reply(&self.waker);
        self.send(Command::Build { session: self.id.clone(), now, way_back, answer, cancel });
        reply
    }

    /// The file `built` is in the vault.
    pub fn written(&self, built: &Built) {
        self.send(Command::Written { session: self.id.clone(), bytes: Arc::clone(&built.bytes), covered: built.covered });
    }

    /// Closes the diagram now (the same as dropping it).
    pub fn close(mut self) {
        self.end();
    }

    fn send(&self, command: Command) {
        // (a worker that has ended answers nothing: the reply says so)
        let _ = self.tx.send(command);
    }

    fn end(&mut self) {
        if !std::mem::replace(&mut self.closed, true) {
            self.send(Command::Close { session: self.id.clone() });
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.end();
    }
}

/// A session being opened: use `session` for the later calls and poll `reply` for the answer of `diagram/open`.
pub struct Opening {
    pub session: Session,
    pub reply: Reply<Opened>,
}

/// The diagram sessions of the window: one worker, with its helper process, per add-on (EXT-359).
pub struct Diagrams {
    pub(super) shared: Arc<Shared>,
    workers: Mutex<HashMap<String, Sender<Command>>>,
    /// The workers' threads, which a test joins before it removes their folders.
    #[cfg(test)]
    threads: WorkerThreads,
}

/// See [`Diagrams::worker_threads`].
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct WorkerThreads(Arc<Mutex<Vec<RunningWorker>>>);

/// The thread of a worker, and what tells it to stop.
#[cfg(test)]
type RunningWorker = (std::thread::JoinHandle<()>, Sender<Command>);

#[cfg(test)]
impl WorkerThreads {
    /// Ends the workers and waits for their threads. They are told to stop: the page source of the embeds, which is one for the process, may still hold a sender,
    /// so a worker would not end by itself when the window is gone.
    pub(crate) fn stop(&self) {
        let threads = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        for (thread, tx) in threads {
            let _ = tx.send(Command::Stop);
            let _ = thread.join();
        }
    }
}

impl Diagrams {
    /// The service over `data_root` (`userdirs::data_dir()`): `make` makes the launcher of a helper (the sandbox of EXT-031 with the folders it may read and write), `waker` is called when a
    /// reply is ready.
    pub fn new(data_root: PathBuf, make: MakeLauncher, waker: Waker) -> Diagrams {
        let shared = Shared {
            data_root,
            make,
            waker,
            clock: Arc::new(|| Box::new(WallClock::start()) as Box<dyn Clock>),
            rules: Rules::default(),
            disabled: Disabled::default(),
            slow: Slow::default(),
            next: AtomicU64::new(1),
            swept: AtomicBool::new(false),
        };
        Diagrams {
            shared: Arc::new(shared),
            workers: Mutex::new(HashMap::new()),
            #[cfg(test)]
            threads: WorkerThreads::default(),
        }
    }

    /// The service with the launchers of this system, as the engines have them.
    pub fn system(data_root: &Path, waker: Waker) -> Diagrams {
        let root = data_root.to_path_buf();
        let launch_root = root.clone();
        let make: MakeLauncher = Arc::new(move |id, helper, caps, read, write| crate::extension::app::system_launchers(&launch_root).format_launcher(id, helper, caps, read, write));
        Diagrams::new(root, make, waker)
    }

    /// The service with the clock of a test and its limits (DEV-130: time is counted, never waited for).
    #[cfg(test)]
    pub(super) fn with_clock(mut self, clock: ClockMaker, rules: Rules) -> Diagrams {
        let shared = Arc::get_mut(&mut self.shared).expect("the service has not been shared yet");
        shared.clock = clock;
        shared.rules = rules;
        self
    }

    /// The add-ons whose helper did not negotiate the feature `diagrams` (EXT-343): pass it to [`Formats::list`](super::formats::Formats::list), so that their formats stay disabled.
    pub fn disabled(&self) -> &Disabled {
        &self.shared.disabled
    }

    /// Opens the diagram `source` of the format that `found` names (from [`Formats::format_for`](super::formats::Formats::format_for)). The worker of the add-on is started with the first diagram, reads the
    /// file, starts the helper if it is not running, copies the bytes into the helper's input folder and calls `diagram/open`.
    pub fn open(&self, found: Match<'_>, source: Source) -> Opening {
        self.open_as(found, source, false)
    }

    /// [`Diagrams::open`] for a diagram that may be edited: the add-on keeps what it needs to write the file again (EXT-477).
    pub fn open_for_editing(&self, found: Match<'_>, source: Source) -> Opening {
        let editing = !found.read_only;
        self.open_as(found, source, editing)
    }

    /// The bytes of an empty diagram of `format`, made and checked by the worker of its add-on (EXT-514); `suffix` is that of the new file. The worker writes
    /// nothing of the vault: the caller does.
    pub fn make(&self, format: &Format, suffix: &str) -> Reply<Arc<[u8]>> {
        let session = format!("s{}", self.shared.next.fetch_add(1, Ordering::Relaxed));
        let (answer, reply, cancel) = make_reply(&self.shared.waker);
        self.send_to_worker(&format.addon, Command::Make { session, format: Box::new(format.clone()), suffix: suffix.to_string(), answer, cancel });
        reply
    }

    fn open_as(&self, found: Match<'_>, source: Source, editing: bool) -> Opening {
        let id = format!("s{}", self.shared.next.fetch_add(1, Ordering::Relaxed));
        let (answer, reply, cancel) = make_reply(&self.shared.waker);
        let command = Command::Open { session: id.clone(), format: Box::new(found.format.clone()), suffix: found.suffix.to_string(), editing, source, answer, cancel };
        let tx = self.send_to_worker(&found.format.addon, command);
        Opening { session: Session { id, tx, waker: Arc::clone(&self.shared.waker), closed: false }, reply }
    }

    /// Sends `command` to the worker of `addon` and returns the sender that took it. A worker whose thread has ended (a panic, a thread that could not be started) answers nothing for
    /// ever and would leave the add-on dead until Shale restarts, so when the send fails the worker is replaced and the command (which the error gives back) is sent once more.
    pub(super) fn send_to_worker(&self, addon: &str, command: Command) -> Sender<Command> {
        let tx = self.worker_of(addon);
        match tx.send(command) {
            Ok(()) => tx,
            Err(SendError(command)) => {
                let fresh = self.start_worker(addon);
                let _ = fresh.send(command);
                fresh
            }
        }
    }

    /// The threads of the workers, kept by a test that waits for them after the service is gone.
    #[cfg(test)]
    pub(crate) fn worker_threads(&self) -> WorkerThreads {
        self.threads.clone()
    }

    /// The worker of `addon` that is stopped, for a test: its sender, which a test polls until the thread is gone.
    #[cfg(test)]
    pub(super) fn stop_worker(&self, addon: &str) -> Sender<Command> {
        let tx = self.worker_of(addon);
        let _ = tx.send(Command::Stop);
        tx
    }

    /// The sender of the worker of `addon`, which is started when there is none.
    fn worker_of(&self, addon: &str) -> Sender<Command> {
        let existing = self.workers.lock().unwrap_or_else(|e| e.into_inner()).get(addon).cloned();
        existing.unwrap_or_else(|| self.start_worker(addon))
    }

    /// A new worker for `addon`, which takes the place of the one in the map (if there is one).
    fn start_worker(&self, addon: &str) -> Sender<Command> {
        let (tx, rx) = channel();
        let worker = Worker::new(Arc::clone(&self.shared), rx);
        // (a thread that cannot be started drops the channel's reader: the next send fails and the worker is replaced once more)
        let spawned = std::thread::Builder::new().name("diagram-worker".into()).spawn(move || worker.run());
        #[cfg(test)]
        self.threads.0.lock().unwrap_or_else(|e| e.into_inner()).extend(spawned.map(|thread| (thread, tx.clone())));
        #[cfg(not(test))]
        let _ = spawned;
        self.workers.lock().unwrap_or_else(|e| e.into_inner()).insert(addon.to_string(), tx.clone());
        tx
    }
}
