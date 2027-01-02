//! Only one Shale runs per user: a second one would send a queued mail again, undo the first
//! one's "sending" state and overwrite its settings. A second start does not just fail: it hands
//! its folder or file to the running Shale (DATA-015) over the user-only socket of
//! [`socket`] (CLI-015), which also answers the command line (CLI-016).

pub mod socket;
mod start;

#[cfg(test)]
pub use start::args_after_wait;
#[cfg(all(target_os = "linux", test))]
pub use start::exec_again;
#[cfg(target_os = "linux")]
pub use start::go_on_after_wait;
pub use start::{decide, run_started, wait_for_old, who_holds, Found, Start, Step, Waited, Who};

use crate::actions::remote::{failure_of, outcome_of, reply_json, Call, Event, Request};
use crate::actions::{Failure, Outcome};
use crate::busy::{Busy, Cancel};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// How long a start that finds the lock taken keeps trying before it says "already running". A
/// program started just before (git, gpg, the opener) holds a copy of the locked file from its
/// creation until it starts, a few milliseconds (5 ms at most in a test that started programs
/// without pause), so the lock can outlive the Shale that took it by that long.
pub const GRACE: Duration = Duration::from_millis(200);

/// Take the lock in `dir`, trying again for up to `grace` while it is taken. `Ok(Some(_))`: keep
/// the value until the process ends. `Ok(None)`: another Shale is running.
pub fn acquire(dir: &Path, grace: Duration) -> std::io::Result<Option<crate::fsutil::FileLock>> {
    let path = dir.join("instance.lock");
    let start = Instant::now();
    loop {
        if let Some(lock) = crate::fsutil::try_lock_file(&path)? {
            return Ok(Some(lock));
        }
        if start.elapsed() >= grace {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

static OWNER: AtomicBool = AtomicBool::new(false);

/// This process holds the lock of the single instance (`main` says so when the claim succeeded). What only one Shale may write, such as the post
/// that is being written (SOC-085), is written only then.
pub fn mark_owner() {
    OWNER.store(true, Ordering::SeqCst);
}

/// Does this process hold the lock of the single instance (see [`mark_owner`])?
pub fn is_owner() -> bool {
    OWNER.load(Ordering::SeqCst)
}

/// What a start finds out about other running Shales.
pub enum Claim {
    /// this one is the only one: keep the lock until the process ends
    Owner(crate::fsutil::FileLock),
    /// another Shale holds the lock
    AlreadyRunning,
    /// the lock could not be checked (broken data folder): start anyway, say why
    Unchecked(std::io::Error),
}

/// How long a start after an update's "Restart now" waits for the old Shale to end (UPD-019).
pub const RESTART_WAIT: Duration = Duration::from_secs(20);

/// `acquire` as `main` uses it (waiting up to `grace` for a Shale that is ending): every outcome is a way to go on.
pub fn claim(dir: &Path, grace: Duration) -> Claim {
    match acquire(dir, grace) {
        Ok(Some(lock)) => Claim::Owner(lock),
        Ok(None) => Claim::AlreadyRunning,
        Err(e) => Claim::Unchecked(e),
    }
}

/// The folder of the lock: next to the mail store, under the user's data folder.
pub fn default_dir() -> std::path::PathBuf {
    crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale")
}

/// The version of the protocol of the socket (CLI-016): `shale/hello` tells it, and a command line
/// of another version says "restart Shale" instead of talking past it.
pub const PROTOCOL: u32 = 1;
/// What a line may be at most (CLI-016): a command with the files it names (`import files *.eml`).
const MAX_LINE: usize = 1024 * 1024;
/// What the answer of a command may be at most: the list of a big vault's findings.
const MAX_REPLY: usize = 64 * 1024 * 1024;
/// How long a connection may take to send a line (CLI-016).
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// How many connections are served at once (CLI-016); more are closed.
const MAX_CONNECTIONS: usize = 8;
/// How long a second start keeps trying to reach the first (which may just be starting up).
const REACH: Duration = Duration::from_secs(2);

/// What the window shares with the threads of the socket.
#[derive(Default)]
struct Shared {
    /// the vault that is open, for `shale/hello` (CLI-004)
    vault: Mutex<Option<PathBuf>>,
    /// set by the window on its first frame, so a message can wake it
    wake: OnceLock<eframe::egui::Context>,
    /// the `Handover` was dropped: the thread of the socket ends
    closed: AtomicBool,
    /// the busy registry of the window, for `tasks/list` and `tasks/cancel` (CLI-016, CLI-026)
    busy: OnceLock<Busy>,
    /// how many `shale mcp` processes hold a connection (CLI-029): the window shows it
    mcp: AtomicUsize,
}

/// What the running Shale listens to: the paths that later starts handed over, one list per start.
pub struct Handover {
    rx: Receiver<Vec<PathBuf>>,
    /// the commands of the command line that the window runs (CLI-035)
    calls: Receiver<Call>,
    /// the pings of the native host: a clip was stored in the spool (CLIP-067)
    clips: Receiver<()>,
    shared: Arc<Shared>,
    /// where the socket is, so that the end of this value can wake the thread that waits on it
    dir: PathBuf,
    /// the thread that accepts connections
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Handover {
    /// The lists of paths that arrived since the last call (an empty list: just "come forward").
    pub fn take(&self) -> Vec<Vec<PathBuf>> {
        self.rx.try_iter().collect()
    }

    /// Whether the native host told this Shale since the last call that a clip waits in the spool (CLIP-067).
    pub fn take_clips(&self) -> bool {
        self.clips.try_iter().count() > 0
    }

    /// The commands that arrived since the last call (`actions/run`, CLI-035): the window runs them and answers each
    /// through its [`Call`].
    pub fn take_calls(&self) -> Vec<Call> {
        self.calls.try_iter().collect()
    }

    /// How many AI tools are connected through `shale mcp` (CLI-029).
    pub fn mcp_clients(&self) -> usize {
        self.shared.mcp.load(Ordering::SeqCst)
    }

    /// The busy registry that `tasks/list` and `tasks/cancel` look at (a handle: clones share it).
    pub fn attach_busy(&self, busy: &Busy) {
        let _ = self.shared.busy.set(busy.clone());
    }

    /// The data folder this listens in (where the vault locks and `instance.lock` are).
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Give the listener the window to wake.
    pub fn attach(&self, ctx: &eframe::egui::Context) {
        let _ = self.shared.wake.set(ctx.clone());
    }

    /// Say which vault is open (`None`: none), for the commands that ask (`shale/hello`, CLI-004).
    pub fn set_vault(&self, vault: Option<&Path>) {
        let mut open = self.shared.vault.lock().unwrap_or_else(PoisonError::into_inner);
        if open.as_deref() != vault {
            *open = vault.map(Path::to_path_buf);
        }
    }
}

impl Drop for Handover {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        // the thread waits for a connection: this one lets it see that it is over, and the socket is closed when this ends
        if let Some(thread) = self.thread.take() {
            for _ in 0..20 {
                let _ = socket::connect(&self.dir, Duration::from_millis(100));
                if thread.is_finished() {
                    let _ = thread.join();
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

/// What the threads of the socket send to the window.
#[derive(Clone)]
struct Outbox {
    paths: Sender<Vec<PathBuf>>,
    clips: Sender<()>,
    calls: Sender<Call>,
    shared: Arc<Shared>,
}

/// Start listening in `dir` (the owner calls this once, after it took the lock).
pub fn listen(dir: &Path) -> std::io::Result<Handover> {
    let mut listener = socket::bind(dir)?;
    let (paths, rx) = channel();
    let (clips_tx, clips) = channel();
    let (calls_tx, calls) = channel();
    let shared = Arc::new(Shared::default());
    let outbox = Outbox { paths, clips: clips_tx, calls: calls_tx, shared: shared.clone() };
    let thread = std::thread::spawn(move || {
        let live = Arc::new(AtomicUsize::new(0));
        while !outbox.shared.closed.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok(Some(stream)) => {
                    if live.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                        live.fetch_sub(1, Ordering::SeqCst);
                        continue;
                    }
                    let (outbox, live) = (outbox.clone(), live.clone());
                    std::thread::spawn(move || {
                        serve(stream, &outbox);
                        live.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                // a connection of another user
                Ok(None) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    });
    Ok(Handover { rx, calls, clips, shared, dir: dir.to_path_buf(), thread: Some(thread) })
}

/// An AI tool is connected (`shale mcp`, CLI-029) as long as this lives; the window is woken at both ends.
struct McpPresent(Arc<Shared>);

impl McpPresent {
    fn new(shared: Arc<Shared>) -> McpPresent {
        shared.mcp.fetch_add(1, Ordering::SeqCst);
        McpPresent(shared).wake()
    }

    fn wake(self) -> McpPresent {
        if let Some(ctx) = self.0.wake.get() {
            ctx.request_repaint();
        }
        self
    }
}

impl Drop for McpPresent {
    fn drop(&mut self) {
        self.0.mcp.fetch_sub(1, Ordering::SeqCst);
        if let Some(ctx) = self.0.wake.get() {
            ctx.request_repaint();
        }
    }
}

/// One connection: lines of JSON-RPC until it ends, is too slow or sends what is not (CLI-016).
fn serve(stream: socket::Stream, outbox: &Outbox) {
    let mut reader = BufReader::new(stream);
    if reader.get_mut().set_read_timeout(Some(READ_TIMEOUT)).is_err() {
        return;
    }
    while let Some(line) = read_line(&mut reader) {
        match outbox.handle(&line) {
            Reply::Drop => return,
            Reply::Nothing => {}
            Reply::Send(v) => {
                if reader.get_mut().write_all(format!("{v}\n").as_bytes()).is_err() {
                    return;
                }
            }
            Reply::Hold(id) => {
                let _present = McpPresent::new(outbox.shared.clone());
                let ok = serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": { "ok": true } });
                if reader.get_mut().write_all(format!("{ok}\n").as_bytes()).is_ok() {
                    outbox.hold(&mut reader);
                }
                return;
            }
            Reply::Run(id, request) => {
                if !outbox.run_command(&mut reader, &id, request) {
                    return;
                }
            }
        }
    }
}

/// The next line without its end, `None` at the end of the connection, when it is slower than
/// the read timeout, or when the line is longer than [`MAX_LINE`] or not text.
fn read_line(reader: &mut impl BufRead) -> Option<String> {
    read_line_up_to(reader, MAX_LINE)
}

fn read_line_up_to(reader: &mut impl BufRead, limit: usize) -> Option<String> {
    let mut line = Vec::new();
    reader.by_ref().take(limit as u64 + 1).read_until(b'\n', &mut line).ok()?;
    if line.pop() != Some(b'\n') {
        return None;
    }
    String::from_utf8(line).ok()
}

/// What to do after a line.
enum Reply {
    /// close the connection without an answer
    Drop,
    /// a notification: no answer
    Nothing,
    Send(serde_json::Value),
    /// a command for the window (`actions/run`): the answer comes when it is done, after lines of progress
    Run(serde_json::Value, Request),
    /// `mcp/connect`: answered, then the connection is kept open until the other end closes it
    Hold(serde_json::Value),
}

/// How often a command that waits for the window looks at its connection (CLI-018): a command that was
/// stopped with Ctrl-C closes it.
const WATCH: Duration = Duration::from_millis(50);

impl Outbox {
    /// Keep a connection that has nothing more to say until the other end closes it, or the window is gone.
    fn hold(&self, reader: &mut BufReader<socket::Stream>) {
        if reader.get_mut().set_read_timeout(Some(Duration::from_millis(250))).is_err() {
            return;
        }
        while !self.shared.closed.load(Ordering::SeqCst) {
            match reader.fill_buf() {
                Ok([]) => return,
                Ok(bytes) => {
                    let n = bytes.len();
                    reader.consume(n);
                }
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return,
            }
        }
    }

    /// Hand the command to the window and stream what it says back: `actions/progress` notifications, then the answer
    /// (CLI-016, CLI-035). The end of the connection meanwhile cancels the command (CLI-018). `false`: the connection is over.
    fn run_command(&self, reader: &mut BufReader<socket::Stream>, id: &serde_json::Value, request: Request) -> bool {
        let (events, rx) = channel();
        let cancel = Cancel::default();
        let answer = |reader: &mut BufReader<socket::Stream>, v: serde_json::Value| reader.get_mut().write_all(format!("{v}\n").as_bytes()).is_ok();
        let failed = |why: &str| serde_json::json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": why } });
        if self.calls.send(Call { request, events, cancel: cancel.clone() }).is_err() {
            answer(reader, failed("the window is closing"));
            return false;
        }
        if let Some(ctx) = self.shared.wake.get() {
            ctx.request_repaint();
        }
        // a look at the connection must not wait long
        if reader.get_mut().set_read_timeout(Some(Duration::from_millis(1))).is_err() {
            cancel.cancel();
            return false;
        }
        let end = loop {
            match rx.recv_timeout(WATCH) {
                Ok(Event::Progress(line)) => {
                    if !answer(reader, serde_json::json!({ "jsonrpc": "2.0", "method": "actions/progress", "params": { "message": line } })) {
                        break None;
                    }
                }
                Ok(Event::Done(Ok(outcome))) => break Some(serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": reply_json(&outcome) })),
                Ok(Event::Done(Err(failure))) => {
                    let mut doc = crate::cli::output::error_doc(&failure);
                    doc["jsonrpc"] = "2.0".into();
                    doc["id"] = id.clone();
                    break Some(doc);
                }
                Err(RecvTimeoutError::Disconnected) => break Some(failed("the window ended the command without an answer")),
                Err(RecvTimeoutError::Timeout) => {
                    if self.shared.closed.load(Ordering::SeqCst) {
                        break Some(failed("the window is closing"));
                    }
                }
            }
            // end of the connection: nobody waits for the answer any more
            if matches!(reader.fill_buf(), Ok([])) {
                break None;
            }
        };
        let Some(end) = end else {
            cancel.cancel();
            return false;
        };
        answer(reader, end) && reader.get_mut().set_read_timeout(Some(READ_TIMEOUT)).is_ok()
    }

    fn handle(&self, line: &str) -> Reply {
        let Ok(request) = serde_json::from_str::<serde_json::Value>(line) else { return Reply::Drop };
        let (Some("2.0"), Some(method)) = (request.get("jsonrpc").and_then(serde_json::Value::as_str), request.get("method").and_then(serde_json::Value::as_str)) else { return Reply::Drop };
        if method == "mcp/connect" {
            return request.get("id").map_or(Reply::Nothing, |id| Reply::Hold(id.clone()));
        }
        if method == "actions/run" {
            let Some(id) = request.get("id") else { return Reply::Nothing };
            return match request.get("params").ok_or("params must be the command".to_string()).and_then(Request::from_json) {
                Ok(command) => Reply::Run(id.clone(), command),
                Err(why) => Reply::Send(serde_json::json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32602, "message": why } })),
            };
        }
        let result = self.call(method, request.get("params"));
        let Some(id) = request.get("id") else { return Reply::Nothing };
        Reply::Send(match result {
            Ok(result) => serde_json::json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err((code, message)) => serde_json::json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
        })
    }

    fn call(&self, method: &str, params: Option<&serde_json::Value>) -> Result<serde_json::Value, (i64, &'static str)> {
        let sent = match method {
            "shale/hello" => {
                let vault = self.shared.vault.lock().unwrap_or_else(PoisonError::into_inner).clone();
                return Ok(serde_json::json!({ "protocol": PROTOCOL, "version": crate::update::CURRENT, "vault": vault, "pid": std::process::id(), "started": run_started() }));
            }
            "actions/list" => return Ok(actions_list()),
            "tasks/list" => {
                let busy = self.shared.busy.get().ok_or((-32000, "the window has no list of tasks"))?;
                let now = Instant::now();
                let tasks: Vec<_> = busy.list_at(now).iter().map(|t| serde_json::json!({ "id": t.id, "label": t.label, "seconds": now.saturating_duration_since(t.started).as_secs(), "cancellable": t.cancellable })).collect();
                return Ok(serde_json::json!({ "tasks": tasks }));
            }
            "tasks/cancel" => {
                let busy = self.shared.busy.get().ok_or((-32000, "the window has no list of tasks"))?;
                let id = params.and_then(|p| p.get("id")).and_then(serde_json::Value::as_u64).ok_or((-32602, "id must be the number of a task"))?;
                return Ok(serde_json::json!({ "cancelled": busy.cancel(id) }));
            }
            "window/open" => {
                let paths = params.and_then(|p| p.get("paths")).and_then(serde_json::Value::as_array).ok_or((-32602, "paths must be a list of strings"))?;
                self.paths.send(paths.iter().filter_map(|p| p.as_str().map(PathBuf::from)).collect()).is_ok()
            }
            "clips/notify" => self.clips.send(()).is_ok(),
            _ => return Err((-32601, "method not found")),
        };
        if !sent {
            return Err((-32000, "the window is closing"));
        }
        if let Some(ctx) = self.shared.wake.get() {
            ctx.request_repaint();
        }
        Ok(serde_json::json!({ "ok": true }))
    }
}

/// The catalogue of the commands (`actions/list`, CLI-016): what the table says of each.
fn actions_list() -> serde_json::Value {
    serde_json::json!({ "actions": crate::cli::table::COMMANDS.iter().map(crate::cli::table::Command::catalogue).collect::<Vec<_>>() })
}

/// Why a call did not get its answer.
#[derive(Debug, PartialEq, Eq)]
pub enum CallError {
    /// nobody listens: no Shale runs (or it is another user's)
    NotRunning,
    /// the other end answered with an error, or not at all, or not in the protocol
    Failed(String),
}

/// What `shale/hello` tells about the running Shale (CLI-016).
#[derive(Debug, PartialEq, Eq)]
pub struct Running {
    pub protocol: u32,
    pub version: String,
    /// the vault the window has open
    pub vault: Option<PathBuf>,
    /// the process id of that Shale and the start of its run (seconds since 1970): a Shale from before them leaves both out
    pub pid: Option<u32>,
    pub started: Option<u64>,
}

/// Ask the Shale of `dir` who it is.
pub fn hello(dir: &Path) -> Result<Running, CallError> {
    let v = call(dir, "shale/hello", serde_json::json!({}), HAND_OVER_WAIT)?;
    let (Some(protocol), Some(version)) = (v.get("protocol").and_then(serde_json::Value::as_u64), v.get("version").and_then(serde_json::Value::as_str)) else {
        return Err(CallError::Failed("the answer of Shale is not understood".into()));
    };
    Ok(Running {
        protocol: u32::try_from(protocol).unwrap_or(u32::MAX),
        version: version.to_string(),
        vault: v.get("vault").and_then(serde_json::Value::as_str).map(PathBuf::from),
        pid: v.get("pid").and_then(serde_json::Value::as_u64).and_then(|p| u32::try_from(p).ok()),
        started: v.get("started").and_then(serde_json::Value::as_u64),
    })
}

/// Hand `paths` (made absolute here, the other Shale has another working folder) to the Shale
/// that runs. `true` when it took them. Tries for a moment: the first Shale may not have opened
/// its socket yet, and a socket left by a crash has nobody behind it.
pub fn hand_over(dir: &Path, paths: &[PathBuf]) -> bool {
    let paths: Vec<String> = paths.iter().map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()).to_string_lossy().into_owned()).collect();
    let start = Instant::now();
    loop {
        if call(dir, "window/open", serde_json::json!({ "paths": paths }), HAND_OVER_WAIT).is_ok() {
            return true;
        }
        if start.elapsed() >= REACH {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// One task of the window's busy registry (`tasks/list`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskRow {
    pub id: u64,
    pub label: String,
    /// how long it has run
    pub seconds: u64,
    pub cancellable: bool,
}

/// What the Shale of `dir` is busy with (CLI-026).
pub fn tasks(dir: &Path) -> Result<Vec<TaskRow>, CallError> {
    let v = call(dir, "tasks/list", serde_json::json!({}), HAND_OVER_WAIT)?;
    let rows = v.get("tasks").and_then(serde_json::Value::as_array).ok_or_else(|| CallError::Failed("the answer of Shale is not understood".into()))?;
    Ok(rows.iter().filter_map(|t| Some(TaskRow { id: t.get("id")?.as_u64()?, label: t.get("label")?.as_str()?.to_string(), seconds: t.get("seconds")?.as_u64()?, cancellable: t.get("cancellable")?.as_bool()? })).collect())
}

/// How a command that was sent to the window ended: the outcome, or the failure with its exit code; an `Err` is a
/// connection that did not work (CLI-035).
pub type Sent = Result<Result<Outcome, Failure>, CallError>;

/// Send the command `request` to the Shale of `dir` and wait for it (CLI-035): every line of progress goes to `progress`
/// as it arrives. It has no time limit (a sync takes what it takes); the command's Ctrl-C ends the connection, and the
/// window cancels the command then (CLI-018).
pub fn run_action(dir: &Path, request: &Request, progress: &mut dyn FnMut(&str)) -> Sent {
    let mut stream = socket::connect(dir, HAND_OVER_WAIT.0).map_err(|e| if e.kind() == std::io::ErrorKind::PermissionDenied { CallError::Failed(e.to_string()) } else { CallError::NotRunning })?;
    let failed = |e: std::io::Error| CallError::Failed(e.to_string());
    stream.set_read_timeout(None).map_err(failed)?;
    let line = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "actions/run", "params": request.to_json() });
    stream.write_all(format!("{line}\n").as_bytes()).map_err(failed)?;
    let mut reader = BufReader::new(stream);
    loop {
        let line = read_line_up_to(&mut reader, MAX_REPLY).ok_or_else(|| CallError::Failed("Shale ended the connection without an answer".into()))?;
        let mut answer: serde_json::Value = serde_json::from_str(&line).map_err(|e| CallError::Failed(format!("the answer of Shale is not understood: {e}")))?;
        if answer.get("id").is_none() {
            if let Some(message) = answer.pointer("/params/message").and_then(serde_json::Value::as_str) {
                progress(message);
            }
            continue;
        }
        if let Some(error) = answer.get("error") {
            // an error with an exit code is the command's own; one without is the connection's (an unknown method, a bad request)
            return if error.pointer("/data/exit").is_some() { Ok(Err(failure_of(error))) } else { Err(CallError::Failed(error.get("message").and_then(serde_json::Value::as_str).unwrap_or("an error").to_string())) };
        }
        let result = answer.get_mut("result").map(serde_json::Value::take).ok_or_else(|| CallError::Failed("the answer of Shale has no result".into()))?;
        return outcome_of(&result).map(Ok).map_err(CallError::Failed);
    }
}

/// Tell the running Shale that a clip waits in the spool (CLIP-067), by the same socket a second start
/// hands over its paths on: one try, quickly (the native host must answer its browser at once), `true`
/// when it was told. A Shale that is not running, or does not answer, is not an error: it finds the
/// clip at its next look at the spool.
pub fn ping_clips(dir: &Path) -> bool {
    call(dir, "clips/notify", serde_json::json!({}), PING_WAIT).is_ok()
}

/// How long one try waits to connect and for the answer: (connect, answer).
type Wait = (Duration, Duration);
const HAND_OVER_WAIT: Wait = (Duration::from_secs(1), Duration::from_secs(2));
const PING_WAIT: Wait = (Duration::from_millis(300), Duration::from_millis(500));

/// Tell the Shale of `dir` that an AI tool is connected through `shale mcp` (CLI-029): the connection is kept open, and the
/// window shows the AI tool until it is dropped. `None`: no Shale runs, or it does not answer.
pub fn mcp_connect(dir: &Path) -> Option<socket::Stream> {
    let mut stream = socket::connect(dir, HAND_OVER_WAIT.0).ok()?;
    stream.set_read_timeout(Some(HAND_OVER_WAIT.1)).ok()?;
    let request = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "mcp/connect" });
    stream.write_all(format!("{request}\n").as_bytes()).ok()?;
    // (the answer says the window knows; BufReader keeps nothing: the connection has no more lines)
    let mut reader = BufReader::new(stream);
    read_line(&mut reader)?;
    Some(reader.into_inner())
}

#[cfg(test)]
thread_local! {
    static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times this thread tried to reach the socket of a running Shale: a test counts the tries instead of timing them (DEV-130).
#[cfg(test)]
pub(crate) fn calls_made() -> usize {
    CALLS.with(std::cell::Cell::get)
}

/// One request to the socket of the running Shale and its answer.
fn call(dir: &Path, method: &str, params: serde_json::Value, wait: Wait) -> Result<serde_json::Value, CallError> {
    #[cfg(test)]
    CALLS.with(|c| c.set(c.get() + 1));
    let mut stream = socket::connect(dir, wait.0).map_err(|e| if e.kind() == std::io::ErrorKind::PermissionDenied { CallError::Failed(e.to_string()) } else { CallError::NotRunning })?;
    let failed = |e: std::io::Error| CallError::Failed(e.to_string());
    stream.set_read_timeout(Some(wait.1)).map_err(failed)?;
    let request = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    stream.write_all(format!("{request}\n").as_bytes()).map_err(failed)?;
    let line = read_line(&mut BufReader::new(stream)).ok_or_else(|| CallError::Failed("Shale did not answer".into()))?;
    let mut answer: serde_json::Value = serde_json::from_str(&line).map_err(|e| CallError::Failed(format!("the answer of Shale is not understood: {e}")))?;
    if let Some(e) = answer.get("error") {
        return Err(CallError::Failed(e.get("message").and_then(serde_json::Value::as_str).unwrap_or("an error").to_string()));
    }
    answer.get_mut("result").map(serde_json::Value::take).ok_or_else(|| CallError::Failed("the answer of Shale has no result".into()))
}

pub const ALREADY_RUNNING: &str = "Shale is already running. Only one Shale can run at a time, so that mail is never sent twice and settings are not overwritten. Switch to the window that is open.";

/// The small "already running" window, with the app icon (NAV-031).
pub fn already_running_window() -> eframe::egui::ViewportBuilder {
    eframe::egui::ViewportBuilder::default().with_title("Shale").with_app_id("shale").with_icon(crate::icon()).with_inner_size([460.0, 170.0]).with_resizable(false)
}

/// A tiny window that tells the person, so a double click on the icon is not silent.
pub fn show_already_running() {
    eprintln!("{ALREADY_RUNNING}");
    show_message(ALREADY_RUNNING, "Quit");
}

/// The small window of [`show_already_running`] with `text` and one button `button` that closes it; a start that must say something before it ends uses it too. A failure to
/// open the window is not worth more than the message on stderr, which the caller prints.
pub fn show_message(text: &str, button: &str) {
    let options = eframe::NativeOptions { viewport: already_running_window(), ..Default::default() };
    let (text, button) = (text.to_string(), button.to_string());
    let _ = eframe::run_ui_native("Shale", options, move |ui, _frame| {
        ui.add_space(8.0);
        ui.label(&text);
        ui.add_space(12.0);
        if ui.button(&button).clicked() {
            ui.ctx().send_viewport_cmd(eframe::egui::ViewportCommand::Close);
        }
    });
}

#[cfg(test)]
mod start_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// A data folder of its own for one test, removed at the end.
    fn new_dir() -> test_dir::TestDir {
        test_dir::TestDir::new("instance-test")
    }

    // spec: DATA-012
    #[test]
    fn a_second_instance_is_refused_until_the_first_has_ended() {
        let dir = new_dir();
        let first = acquire(&dir, Duration::ZERO).unwrap();
        assert!(first.is_some());
        assert!(acquire(&dir, Duration::ZERO).unwrap().is_none());
        drop(first);
        // a program that another test started at this moment may still hold a copy for a few ms
        assert!(acquire(&dir, GRACE).unwrap().is_some());
    }

    // spec: DATA-012
    #[test]
    #[cfg(unix)]
    fn the_first_start_owns_and_the_second_is_told_another_is_running() {
        let dir = new_dir();
        let Claim::Owner(first) = claim(&dir, GRACE) else { panic!("the first start must be the owner") };
        assert!(matches!(claim(&dir, GRACE), Claim::AlreadyRunning), "a second start while the first runs");
        assert!(matches!(claim(&dir, GRACE), Claim::AlreadyRunning), "and a third");
        // two folders are two users: they do not disturb each other
        let other = new_dir();
        assert!(matches!(claim(&other, GRACE), Claim::Owner(_)));
        drop(first);
        assert!(matches!(claim(&dir, GRACE), Claim::Owner(_)), "the lock is free when the owner has ended");
    }

    // spec: DATA-012
    #[test]
    fn a_lock_that_is_still_held_after_the_grace_time_means_already_running() {
        let dir = new_dir();
        let Claim::Owner(_first) = claim(&dir, GRACE) else { panic!("the first start must be the owner") };
        let t = Instant::now();
        assert!(matches!(claim(&dir, GRACE), Claim::AlreadyRunning));
        assert!(t.elapsed() >= GRACE, "the second start tried for the whole grace time");
    }

    // spec: DATA-012
    #[test]
    fn a_lock_given_back_within_the_grace_time_is_taken() {
        let dir = new_dir();
        let Claim::Owner(first) = claim(&dir, GRACE) else { panic!("the first start must be the owner") };
        let ender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(first);
        });
        // a long grace time, so that no load of the machine ends it before the thread gives the lock back (DEV-130)
        assert!(matches!(claim(&dir, test_dir::HANG_GUARD), Claim::Owner(_)), "the second start waited for the end of the first");
        ender.join().unwrap();
    }

    // spec: DATA-012
    #[test]
    #[cfg(unix)]
    fn a_lock_file_left_by_a_crashed_instance_is_taken_over() {
        let dir = new_dir();
        std::fs::create_dir_all(&dir).unwrap();
        // what a crash leaves: the file, with a process number in it, and nobody holding the lock
        std::fs::write(dir.join("instance.lock"), "4194303\n").unwrap();
        assert!(matches!(claim(&dir, GRACE), Claim::Owner(_)), "a stale file does not keep anyone out");
        // and a crash of a real owner: its process ends without cleaning up
        let exe = std::env::current_exe().unwrap();
        let crashed = std::process::Command::new(&exe).args(["--exact", "instance::tests::helper_that_takes_the_lock_and_dies", "--nocapture"]).env("SHALE_TEST_LOCK_DIR", &dir).status().unwrap();
        assert!(crashed.success(), "the helper process ran");
        assert!(matches!(claim(&dir, GRACE), Claim::Owner(_)), "the lock went away with the process");
    }

    /// Not a test by itself: the helper process of the test above takes the lock and ends without
    /// giving it back (when run on its own, it does nothing).
    #[test]
    fn helper_that_takes_the_lock_and_dies() {
        if let Some(dir) = std::env::var_os("SHALE_TEST_LOCK_DIR") {
            let lock = acquire(std::path::Path::new(&dir), Duration::ZERO).unwrap();
            assert!(lock.is_some());
            std::mem::forget(lock);
        }
    }

    // spec: DATA-012, NET-004
    #[test]
    fn a_data_folder_that_cannot_be_used_does_not_keep_shale_from_starting() {
        let base = new_dir();
        let dir = base.join("not-a-folder");
        std::fs::write(&dir, "a file where the folder should be").unwrap();
        let Claim::Unchecked(e) = claim(&dir, GRACE) else { panic!("the lock cannot be checked in a file") };
        assert!(!e.to_string().is_empty());
        // the same when the folder is below a file
        assert!(matches!(claim(&dir.join("deeper"), GRACE), Claim::Unchecked(_)));
    }

    /// A message from a second start, as the running one gets it.
    fn deliver(dir: &Path, paths: &[&str]) -> bool {
        hand_over(dir, &paths.iter().map(PathBuf::from).collect::<Vec<_>>())
    }

    fn wait_for(h: &Handover) -> Vec<Vec<PathBuf>> {
        let end = Instant::now() + test_dir::HANG_GUARD;
        loop {
            let got = h.take();
            if !got.is_empty() || Instant::now() > end {
                return got;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A connection to the socket of `dir` that talks lines, for what the client functions do not send.
    struct Raw(BufReader<socket::Stream>);

    impl Raw {
        fn new(dir: &Path) -> Raw {
            Raw::try_new(dir, test_dir::HANG_GUARD).expect("a connection")
        }

        fn try_new(dir: &Path, wait: Duration) -> Option<Raw> {
            let mut s = socket::connect(dir, wait).ok()?;
            // (macOS answers EINVAL when the other end has closed already, as it does with a connection too many)
            s.set_read_timeout(Some(test_dir::HANG_GUARD)).ok()?;
            Some(Raw(BufReader::new(s)))
        }

        fn send(&mut self, line: &str) {
            // (a connection that was closed on us refuses the write: the missing answer says it)
            let _ = self.0.get_mut().write_all(format!("{line}\n").as_bytes());
        }

        /// The next answer, `None` when the connection was closed without one.
        fn answer(&mut self) -> Option<serde_json::Value> {
            read_line(&mut self.0).map(|l| serde_json::from_str(&l).unwrap())
        }
    }

    // spec: DATA-015
    #[test]
    fn a_second_start_hands_its_paths_to_the_running_one_in_order() {
        let dir = new_dir();
        let Claim::Owner(_lock) = claim(&dir, GRACE) else { panic!("owner") };
        let h = listen(&dir).unwrap();
        assert!(deliver(&dir, &["/vault/a", "/vault/a/Note ü.md"]));
        assert!(deliver(&dir, &[]));
        let mut got = wait_for(&h);
        if got.len() < 2 {
            got.extend(wait_for(&h));
        }
        // made absolute by the sender: on Windows `/vault/a` gets the current drive
        let abs = |p: &str| std::path::absolute(p).unwrap();
        assert_eq!(got, vec![vec![abs("/vault/a"), abs("/vault/a/Note ü.md")], vec![]]);
    }

    // spec: DATA-015
    #[test]
    fn a_relative_path_is_made_absolute_by_the_sender() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        assert!(hand_over(&dir, &[PathBuf::from("notes/x.md")]));
        let got = wait_for(&h);
        assert!(got[0][0].is_absolute() && got[0][0].ends_with("notes/x.md"), "{got:?}");
    }

    // spec: DATA-015, CLIP-067
    #[test]
    fn a_ping_of_the_native_host_reaches_the_window_once() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        assert!(!h.take_clips());
        assert!(ping_clips(&dir));
        let end = Instant::now() + test_dir::HANG_GUARD;
        while !h.take_clips() {
            assert!(Instant::now() < end, "the ping arrived");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!h.take_clips(), "once");
        assert!(h.take().is_empty(), "a ping is no hand-over");
    }

    // spec: CLI-016
    #[test]
    fn cli_016_hello_tells_the_protocol_the_version_and_the_open_vault() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        let none = hello(&dir).unwrap();
        assert_eq!((none.protocol, none.version.as_str(), none.vault.clone()), (PROTOCOL, crate::update::CURRENT, None));
        let vault = std::path::absolute("/some/vault").unwrap();
        h.set_vault(Some(&vault));
        assert_eq!(hello(&dir).unwrap().vault, Some(vault));
        h.set_vault(None);
        assert_eq!(hello(&dir).unwrap().vault, None);
    }

    // spec: CLI-016
    #[test]
    fn cli_016_requests_are_answered_in_order_on_one_connection_and_a_notification_gets_no_answer() {
        let dir = new_dir();
        let _h = listen(&dir).unwrap();
        let mut c = Raw::new(&dir);
        c.send(r#"{"jsonrpc":"2.0","id":7,"method":"shale/hello"}"#);
        c.send(r#"{"jsonrpc":"2.0","method":"clips/notify"}"#);
        c.send(r#"{"jsonrpc":"2.0","id":"x","method":"nope"}"#);
        c.send(r#"{"jsonrpc":"2.0","id":9,"method":"window/open","params":{"paths":"not a list"}}"#);
        let a = c.answer().unwrap();
        assert_eq!((&a["id"], &a["result"]["protocol"]), (&7.into(), &PROTOCOL.into()));
        let a = c.answer().unwrap();
        assert_eq!((&a["id"], &a["error"]["code"]), (&"x".into(), &(-32601).into()));
        let a = c.answer().unwrap();
        assert_eq!((&a["id"], &a["error"]["code"]), (&9.into(), &(-32602).into()));
    }

    // spec: CLI-016
    #[test]
    fn cli_016_a_line_that_is_not_json_rpc_closes_the_connection_without_an_answer() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        for line in ["not json", r#"{"paths":["/x"]}"#, r#"{"jsonrpc":"1.0","id":1,"method":"clips/notify"}"#, r#"{"jsonrpc":"2.0","id":1}"#, r#"[1,2]"#] {
            let mut c = Raw::new(&dir);
            c.send(line);
            assert_eq!(c.answer(), None, "no answer for {line}");
        }
        assert!(h.take().is_empty() && !h.take_clips(), "nothing reached the window");
    }

    // spec: CLI-016
    #[test]
    fn cli_016_a_line_over_1_mib_is_dropped_and_one_of_that_size_is_taken() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        // the longest line: exactly MAX_LINE bytes of JSON
        let head = r#"{"jsonrpc":"2.0","id":1,"method":"window/open","params":{"paths":["/x"],"pad":""#;
        let tail = r#""}}"#;
        let pad = "p".repeat(MAX_LINE - head.len() - tail.len());
        let mut c = Raw::new(&dir);
        c.send(&format!("{head}{pad}{tail}"));
        assert_eq!(c.answer().unwrap()["result"]["ok"], true);
        assert_eq!(wait_for(&h).len(), 1);
        // one byte more
        let mut c = Raw::new(&dir);
        c.send(&format!("{head}{pad}p{tail}"));
        assert_eq!(c.answer(), None);
        assert!(h.take().is_empty());
    }

    // spec: CLI-016
    #[test]
    fn cli_016_a_connection_that_sends_nothing_is_closed_after_the_read_timeout() {
        let dir = new_dir();
        let _h = listen(&dir).unwrap();
        let mut c = Raw::new(&dir);
        let t = Instant::now();
        assert_eq!(c.answer(), None, "closed without an answer");
        assert!(t.elapsed() >= READ_TIMEOUT - Duration::from_millis(500), "{:?}", t.elapsed());
        assert!(t.elapsed() < READ_TIMEOUT + Duration::from_secs(30), "a guard against a hang, DEV-130: {:?}", t.elapsed());
    }

    // spec: CLI-016
    #[test]
    fn cli_016_a_ninth_connection_is_refused_and_one_is_free_again_when_another_ends() {
        let dir = new_dir();
        let _h = listen(&dir).unwrap();
        let hello = r#"{"jsonrpc":"2.0","id":1,"method":"shale/hello"}"#;
        let mut held: Vec<Raw> = (0..MAX_CONNECTIONS).map(|_| Raw::new(&dir)).collect();
        // every one of them is served (the answer proves the thread runs)
        for c in &mut held {
            c.send(hello);
            assert!(c.answer().is_some());
        }
        let served = |dir: &Path| {
            Raw::try_new(dir, Duration::from_millis(300)).is_some_and(|mut c| {
                c.send(hello);
                c.answer().is_some()
            })
        };
        // the ninth is closed without an answer (or, with a pipe, finds no instance to connect to)
        assert!(!served(&dir), "a ninth connection is not served");
        held.pop();
        let end = Instant::now() + test_dir::HANG_GUARD;
        while !served(&dir) {
            assert!(Instant::now() < end, "a place came free");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    // spec: DATA-015
    #[test]
    fn a_data_folder_nobody_listens_in_means_the_hand_over_fails_and_a_leftover_socket_too() {
        let dir = new_dir();
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(hello(&dir), Err(CallError::NotRunning));
        assert!(!ping_clips(&dir));
        // what a crash leaves: the socket of a Shale that is gone
        drop(listen(&dir).unwrap());
        // one try for each, no waiting for a Shale to come up (the tries are counted, not timed, DEV-130)
        let before = calls_made();
        assert_eq!(hello(&dir), Err(CallError::NotRunning));
        assert!(!ping_clips(&dir));
        assert_eq!(calls_made() - before, 2, "the host must not make its browser wait: one try each");
    }

    /// The window of a test: the first command that arrives is handed to `f` on a thread of its own.
    fn answer_with(h: Handover, f: impl FnOnce(Call) + Send + 'static) -> std::thread::JoinHandle<Handover> {
        std::thread::spawn(move || {
            let end = Instant::now() + test_dir::HANG_GUARD;
            loop {
                if let Some(call) = h.take_calls().pop() {
                    f(call);
                    return h;
                }
                assert!(Instant::now() < end, "a command arrived");
                std::thread::sleep(Duration::from_millis(5));
            }
        })
    }

    /// Ask the Shale of `dir` to stop a task; whether it could be stopped.
    fn cancel_task(dir: &Path, id: u64) -> Result<bool, CallError> {
        let v = call(dir, "tasks/cancel", serde_json::json!({ "id": id }), HAND_OVER_WAIT)?;
        Ok(v.get("cancelled").and_then(serde_json::Value::as_bool).unwrap_or(false))
    }

    /// The commands that the Shale of `dir` knows.
    fn actions(dir: &Path) -> Result<serde_json::Value, CallError> {
        call(dir, "actions/list", serde_json::json!({}), HAND_OVER_WAIT)
    }

    fn typed(args: &[&str]) -> Request {
        match crate::cli::parse::parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>()) {
            crate::cli::parse::Parsed::Command(inv) => Request::of(&inv, &std::path::absolute(".").unwrap()),
            other => panic!("{other:?}"),
        }
    }

    // spec: CLI-016, CLI-035
    #[test]
    fn cli_035_progress_comes_line_by_line_before_the_answer_and_a_failure_keeps_its_exit() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        let window = answer_with(h, |call| {
            call.progress("one");
            call.progress("two");
            call.done(Ok(crate::actions::Outcome { text: "done".into(), exit: Some(crate::cli::exit::Exit::Partly), ..Default::default() }));
        });
        let mut lines = Vec::new();
        let sent = run_action(&dir, &typed(&["vault", "check"]), &mut |l| lines.push(l.to_string())).unwrap().unwrap();
        assert_eq!((lines, sent.text.as_str(), sent.exit()), (vec!["one".to_string(), "two".to_string()], "done", crate::cli::exit::Exit::Partly));
        let h = window.join().unwrap();
        let window = answer_with(h, |call| call.done(Err(Failure::new(crate::cli::exit::Exit::Busy, "held"))));
        assert_eq!(run_action(&dir, &typed(&["vault", "check"]), &mut |_| {}).unwrap().unwrap_err(), Failure::new(crate::cli::exit::Exit::Busy, "held"));
        window.join().unwrap();
    }

    // spec: CLI-018
    #[test]
    fn cli_018_a_command_that_ends_its_connection_cancels_the_command_in_the_window() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        let (seen, rx) = channel();
        let window = answer_with(h, move |call| {
            let end = Instant::now() + test_dir::HANG_GUARD;
            while !call.cancel.is_cancelled() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            seen.send(call.cancel.is_cancelled()).unwrap();
        });
        let mut c = Raw::new(&dir);
        let line = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "actions/run", "params": typed(&["vault", "check"]).to_json() });
        c.send(&line.to_string());
        std::thread::sleep(Duration::from_millis(100));
        drop(c);
        assert_eq!(rx.recv_timeout(test_dir::HANG_GUARD), Ok(true), "Ctrl-C of the command cancels it");
        window.join().unwrap();
    }

    // spec: CLI-016
    #[test]
    fn cli_016_a_command_that_is_not_a_command_gets_an_error_and_none_reaches_the_window() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        let mut c = Raw::new(&dir);
        c.send(r#"{"jsonrpc":"2.0","id":1,"method":"actions/run","params":{"id":"vault.check"}}"#);
        assert_eq!(c.answer().unwrap()["error"]["code"], -32602);
        c.send(r#"{"jsonrpc":"2.0","id":2,"method":"actions/run"}"#);
        assert_eq!(c.answer().unwrap()["error"]["code"], -32602);
        // a request that is no action of the table is told by the window, as a failure with its exit
        assert!(h.take_calls().is_empty());
    }

    // spec: CLI-016
    #[test]
    fn cli_016_a_window_that_closes_while_a_command_waits_ends_it_with_an_error() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        let sent = std::thread::spawn({
            let dir = dir.to_path_buf();
            move || run_action(&dir, &typed(&["vault", "check"]), &mut |_| {})
        });
        let end = Instant::now() + test_dir::HANG_GUARD;
        while h.take_calls().is_empty() {
            assert!(Instant::now() < end, "the command arrived");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(h);
        let Err(CallError::Failed(why)) = sent.join().unwrap() else { panic!("an error") };
        assert!(why.contains("closing") || why.contains("without an answer"), "{why}");
    }

    // spec: CLI-016
    #[test]
    fn cli_016_the_catalogue_names_every_command_and_the_tasks_are_listed_and_cancelled() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        let listed = actions(&dir).unwrap();
        let ids: Vec<&str> = listed["actions"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
        assert_eq!(ids, crate::cli::table::COMMANDS.iter().map(|c| c.id).collect::<Vec<_>>());
        // no list of tasks before the window gave its registry
        assert_eq!(tasks(&dir), Err(CallError::Failed("the window has no list of tasks".into())));
        let busy = Busy::default();
        h.attach_busy(&busy);
        assert_eq!(tasks(&dir), Ok(vec![]));
        let mut task = busy.begin(crate::busy::Key::new("a"), "Working…").unwrap();
        let cancel = task.cancellable();
        let _plain = busy.begin(crate::busy::Key::new("b"), "Plain…").unwrap();
        let rows = tasks(&dir).unwrap();
        assert_eq!(rows.iter().map(|r| (r.label.as_str(), r.cancellable)).collect::<Vec<_>>(), [("Working…", true), ("Plain…", false)]);
        assert!(cancel_task(&dir, rows[0].id).unwrap() && cancel.is_cancelled());
        assert!(!cancel_task(&dir, rows[1].id).unwrap(), "a task that cannot be stopped says so");
        let mut c = Raw::new(&dir);
        c.send(r#"{"jsonrpc":"2.0","id":1,"method":"tasks/cancel","params":{}}"#);
        assert_eq!(c.answer().unwrap()["error"]["code"], -32602);
    }

    // spec: CLI-017
    #[test]
    fn cli_017_no_method_takes_or_gives_a_secret_and_there_is_no_file_with_one() {
        let dir = new_dir();
        let h = listen(&dir).unwrap();
        h.set_vault(Some(Path::new("/v")));
        let mut c = Raw::new(&dir);
        c.send(r#"{"jsonrpc":"2.0","id":1,"method":"shale/hello"}"#);
        let keys = |a: &serde_json::Value| -> Vec<String> {
            let mut k: Vec<String> = a["result"].as_object().unwrap().keys().cloned().collect();
            k.sort();
            k
        };
        // (the process id and the start of the run: no secret, and what a start from the crash window needs to know which run it is, CRASH-007)
        assert_eq!(keys(&c.answer().unwrap()), ["pid", "protocol", "started", "vault", "version"]);
        // a token in the parameters is not looked at, and no method answers with more than it did
        c.send(r#"{"jsonrpc":"2.0","id":2,"method":"window/open","params":{"paths":[],"token":"x"}}"#);
        assert_eq!(keys(&c.answer().unwrap()), ["ok"]);
        c.send(r#"{"jsonrpc":"2.0","id":3,"method":"clips/notify","params":{"token":"x"}}"#);
        assert_eq!(keys(&c.answer().unwrap()), ["ok"]);
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().all(|n| n == "ctl.sock"), "the folder holds the socket and nothing else: {names:?}");
    }

    // spec: DATA-015
    #[test]
    fn no_file_of_a_port_or_a_secret_is_made() {
        let dir = new_dir();
        let _h = listen(&dir).unwrap();
        assert!(!dir.join("instance.port").exists());
    }

    // spec: DATA-012
    #[test]
    fn the_lock_lives_under_the_users_data_folder() {
        assert!(default_dir().ends_with("shale"));
        assert!(ALREADY_RUNNING.contains("already running"));
    }
}
