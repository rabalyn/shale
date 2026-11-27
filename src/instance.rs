//! Only one Shale runs per user: a second one would send a queued mail again, undo the first
//! one's "sending" state and overwrite its settings. A second start does not just fail: it hands
//! its folder or file to the running Shale (DATA-015) over the user-only socket of
//! [`socket`] (CLI-015), which also answers the command line (CLI-016).

pub mod socket;

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// How long a start that finds the lock taken keeps trying before it says "already running". A
/// program started just before (git, gpg, the opener) holds a copy of the locked file from its
/// creation until it starts, a few milliseconds (5 ms at most in a test that started programs
/// without pause), so the lock can outlive the Shale that took it by that long.
pub const GRACE: Duration = Duration::from_millis(200);

/// Take the lock in `dir`, trying again for up to `grace` while it is taken. `Ok(Some(_))`: keep
/// the value until the process ends. `Ok(None)`: another Shale is running.
pub fn acquire(dir: &Path, grace: Duration) -> std::io::Result<Option<File>> {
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

/// What a start finds out about other running Shales.
pub enum Claim {
    /// this one is the only one: keep the lock until the process ends
    Owner(File),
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
    crate::userdirs::data_dir().unwrap_or_else(std::env::temp_dir).join("shale")
}

/// The version of the protocol of the socket (CLI-016): `shale/hello` tells it, and a command line
/// of another version says "restart Shale" instead of talking past it.
pub const PROTOCOL: u32 = 1;
/// What a line may be at most (CLI-016): a handful of paths.
const MAX_LINE: usize = 64 * 1024;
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
}

/// What the running Shale listens to: the paths that later starts handed over, one list per start.
pub struct Handover {
    rx: Receiver<Vec<PathBuf>>,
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
    shared: Arc<Shared>,
}

/// Start listening in `dir` (the owner calls this once, after it took the lock).
pub fn listen(dir: &Path) -> std::io::Result<Handover> {
    let mut listener = socket::bind(dir)?;
    let (paths, rx) = channel();
    let (clips_tx, clips) = channel();
    let shared = Arc::new(Shared::default());
    let outbox = Outbox { paths, clips: clips_tx, shared: shared.clone() };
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
    Ok(Handover { rx, clips, shared, dir: dir.to_path_buf(), thread: Some(thread) })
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
        }
    }
}

/// The next line without its end, `None` at the end of the connection, when it is slower than
/// the read timeout, or when the line is longer than [`MAX_LINE`] or not text.
fn read_line(reader: &mut impl BufRead) -> Option<String> {
    let mut line = Vec::new();
    reader.by_ref().take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line).ok()?;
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
}

impl Outbox {
    fn handle(&self, line: &str) -> Reply {
        let Ok(request) = serde_json::from_str::<serde_json::Value>(line) else { return Reply::Drop };
        let (Some("2.0"), Some(method)) = (request.get("jsonrpc").and_then(serde_json::Value::as_str), request.get("method").and_then(serde_json::Value::as_str)) else { return Reply::Drop };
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
                return Ok(serde_json::json!({ "protocol": PROTOCOL, "version": crate::update::CURRENT, "vault": vault }));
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
}

/// Ask the Shale of `dir` who it is.
pub fn hello(dir: &Path) -> Result<Running, CallError> {
    let v = call(dir, "shale/hello", serde_json::json!({}), HAND_OVER_WAIT)?;
    let (Some(protocol), Some(version)) = (v.get("protocol").and_then(serde_json::Value::as_u64), v.get("version").and_then(serde_json::Value::as_str)) else {
        return Err(CallError::Failed("the answer of Shale is not understood".into()));
    };
    Ok(Running { protocol: u32::try_from(protocol).unwrap_or(u32::MAX), version: version.to_string(), vault: v.get("vault").and_then(serde_json::Value::as_str).map(PathBuf::from) })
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

/// One request to the socket of the running Shale and its answer.
fn call(dir: &Path, method: &str, params: serde_json::Value, wait: Wait) -> Result<serde_json::Value, CallError> {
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
    let options = eframe::NativeOptions { viewport: already_running_window(), ..Default::default() };
    // a failure to open the window is not worth more than the message on stderr
    let _ = eframe::run_ui_native("Shale", options, |ui, _frame| {
        ui.add_space(8.0);
        ui.label(ALREADY_RUNNING);
        ui.add_space(12.0);
        if ui.button("Quit").clicked() {
            ui.ctx().send_viewport_cmd(eframe::egui::ViewportCommand::Close);
        }
    });
}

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
        assert!(matches!(claim(&dir, GRACE), Claim::Owner(_)), "the second start waited for the end of the first");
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
        let t = Instant::now();
        loop {
            let got = h.take();
            if !got.is_empty() || t.elapsed() > Duration::from_secs(3) {
                return got;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A connection to the socket of `dir` that talks lines, for what the client functions do not send.
    struct Raw(BufReader<socket::Stream>);

    impl Raw {
        fn new(dir: &Path) -> Raw {
            Raw::try_new(dir, Duration::from_secs(1)).expect("a connection")
        }

        fn try_new(dir: &Path, wait: Duration) -> Option<Raw> {
            let mut s = socket::connect(dir, wait).ok()?;
            s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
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
        let t = Instant::now();
        while !h.take_clips() {
            assert!(t.elapsed() < Duration::from_secs(3), "the ping arrived");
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
    fn cli_016_a_line_over_64_kib_is_dropped_and_one_of_that_size_is_taken() {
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
        assert!(t.elapsed() >= READ_TIMEOUT - Duration::from_millis(500) && t.elapsed() < READ_TIMEOUT + Duration::from_secs(3), "{:?}", t.elapsed());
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
        let t = Instant::now();
        while !served(&dir) {
            assert!(t.elapsed() < Duration::from_secs(3), "a place came free");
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
        let t = Instant::now();
        assert_eq!(hello(&dir), Err(CallError::NotRunning));
        assert!(!ping_clips(&dir));
        assert!(t.elapsed() < Duration::from_secs(2), "the host must not make its browser wait");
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
        assert_eq!(keys(&c.answer().unwrap()), ["protocol", "vault", "version"]);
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
