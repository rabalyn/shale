//! The one module that starts a program (EXT-277): the TeX programs of the folder `tex_bin` of the request, without a shell, with the cleaned
//! environment of SEC-060, in a process group of its own on Unix (so that a program that is stopped takes its children with it), with no console
//! window on Windows, a limit of time and the cancel flag. Everything else of the crate runs a program through the [`Programs`] trait, which a
//! test replaces with one that replays recorded logs, and which the host's in-process starter on Windows and macOS may replace too.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The variables of the helper's environment that the programs get (SEC-060): where things are (`PATH`, the home, the temporary folder, the TeX
/// trees the person named), the language and the clock; nothing else, so no token or key reaches a document's Lua.
pub const KEEP_ENV: [&str; 22] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TERM",
    "SOURCE_DATE_EPOCH",
    "FORCE_SOURCE_DATE",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "TEXMFHOME",
    "TEXMFLOCAL",
    "TEXMFCONFIG",
    "SystemRoot",
    "TEMP",
    "TMP",
    "USERPROFILE",
];

/// How many of the last output lines a run keeps (for the tail of a failure).
const KEEP_LINES: usize = 400;

/// How long to keep reading what a finished program left in its pipes.
const DRAIN: Duration = Duration::from_secs(2);

/// One program to run.
pub struct Job<'a> {
    /// The name of a program of the TeX folder (`lualatex`, `biber`, `kpsewhich`): plain letters, digits, `-` and `_`.
    pub program: &'a str,
    pub args: &'a [String],
    /// The folder the program runs in (the scratch folder).
    pub dir: &'a Path,
    /// Variables on top of the cleaned environment.
    pub env: &'a [(OsString, OsString)],
    /// The time the program may take; then it is ended with everything it started.
    pub limit: Duration,
    /// Set to end the program: the helper's cancel flag.
    pub cancel: &'a AtomicBool,
}

/// What a run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    /// The exit code (none: the program was ended by a signal, or by the helper).
    pub code: Option<i32>,
    /// The program ran longer than the limit and was ended.
    pub timed_out: bool,
    /// The cancel flag was set and the program was ended.
    pub cancelled: bool,
    /// The last lines of its output, standard output and standard error mixed, in order.
    pub tail: Vec<String>,
}

impl Run {
    pub fn success(&self) -> bool {
        self.code == Some(0) && !self.timed_out && !self.cancelled
    }

    /// The tail as text.
    pub fn tail_text(&self) -> String {
        self.tail.join("\n")
    }
}

/// Where the TeX programs run: the crate asks this trait and nothing else to start one.
pub trait Programs {
    /// Run the program and wait for it. Fails only when it cannot be started.
    fn run(&self, job: &Job<'_>) -> io::Result<Run>;
}

/// The programs of the folder `tex_bin`, as processes of this system.
pub struct StdPrograms {
    tex_bin: PathBuf,
}

impl StdPrograms {
    /// `tex_bin` is the absolute folder of the TeX programs (`LatexOptions::tex_bin`).
    pub fn new(tex_bin: &str) -> StdPrograms {
        StdPrograms { tex_bin: PathBuf::from(tex_bin) }
    }

    /// `PATH` with the TeX folder in front, so that `lualatex` finds `luatex` and its scripts.
    fn path(&self) -> OsString {
        let old = std::env::var_os("PATH").unwrap_or_default();
        std::env::join_paths(std::iter::once(self.tex_bin.clone()).chain(std::env::split_paths(&old))).unwrap_or_else(|_| self.tex_bin.clone().into_os_string())
    }

    fn command(&self, job: &Job<'_>) -> io::Result<Command> {
        if job.program.is_empty() || !job.program.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not the name of a program"));
        }
        let mut cmd = Command::new(self.tex_bin.join(job.program));
        cmd.args(job.args).current_dir(job.dir).env_clear();
        for name in KEEP_ENV {
            if let Some(value) = std::env::var_os(name) {
                cmd.env(name, value);
            }
        }
        cmd.env("PATH", self.path());
        cmd.envs(job.env.iter().map(|(k, v)| (k, v)));
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        Ok(cmd)
    }
}

/// Start the command; a script that was written a moment ago may still be open for writing in another thread of a test (ETXTBSY), so it is tried again.
fn spawn(cmd: &mut Command) -> io::Result<std::process::Child> {
    #[cfg(unix)]
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            #[cfg(unix)]
            Err(e) if e.raw_os_error() == Some(libc::ETXTBSY) && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

impl Programs for StdPrograms {
    fn run(&self, job: &Job<'_>) -> io::Result<Run> {
        let mut cmd = self.command(job)?;
        // killed with all it started when this function is left any other way than by the program's end
        let mut child = Reaper(spawn(&mut cmd)?);
        let (tx, rx) = mpsc::channel::<String>();
        let readers: Vec<_> = [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>), child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)]
            .into_iter()
            .flatten()
            .map(|pipe| {
                let tx = tx.clone();
                std::thread::spawn(move || read_lines(pipe, tx))
            })
            .collect();
        drop(tx);
        let deadline = Instant::now() + job.limit;
        let mut tail: VecDeque<String> = VecDeque::new();
        let mut run = Run::default();
        let mut ended = false;
        let mut ended_at: Option<Instant> = None;
        loop {
            let mut closed = false;
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(line) => {
                    if tail.len() == KEEP_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(line);
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => closed = true,
            }
            if !ended {
                if job.cancel.load(Ordering::SeqCst) {
                    kill_tree(&mut child);
                    run.cancelled = true;
                    ended = true;
                } else if Instant::now() >= deadline {
                    kill_tree(&mut child);
                    run.timed_out = true;
                    ended = true;
                } else if let Ok(Some(status)) = child.try_wait() {
                    run.code = status.code();
                    ended = true;
                }
                if ended {
                    ended_at = Some(Instant::now());
                }
            }
            if closed {
                if ended {
                    break;
                }
                // both pipes are closed but the program lives on: wait for it
                std::thread::sleep(Duration::from_millis(20));
            }
            // a grandchild that keeps a pipe open must not hold us for ever
            if ended_at.is_some_and(|t| t.elapsed() > DRAIN) {
                break;
            }
        }
        let _ = child.wait();
        // the readers end by themselves; one whose pipe a stray grandchild still holds is not waited for
        drop(readers);
        run.tail = tail.into();
        Ok(run)
    }
}

/// The program of a run: when it is dropped while the program still runs, it is killed with its whole process group and waited for.
struct Reaper(std::process::Child);

impl std::ops::Deref for Reaper {
    type Target = std::process::Child;
    fn deref(&self) -> &std::process::Child {
        &self.0
    }
}

impl std::ops::DerefMut for Reaper {
    fn deref_mut(&mut self) -> &mut std::process::Child {
        &mut self.0
    }
}

impl Drop for Reaper {
    fn drop(&mut self) {
        if let Ok(None) = self.0.try_wait() {
            kill_tree(&mut self.0);
            let _ = self.0.wait();
        }
    }
}

/// Send the lines of a pipe (split at `\n` and `\r`, empty ones left out) until it closes.
fn read_lines(mut pipe: Box<dyn Read + Send>, tx: mpsc::Sender<String>) {
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    let send = |bytes: &[u8]| bytes.is_empty() || tx.send(String::from_utf8_lossy(bytes).into_owned()).is_ok();
    loop {
        let n = match pipe.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&chunk[..n]);
        while let Some(i) = pending.iter().position(|&b| b == b'\n' || b == b'\r') {
            let line: Vec<u8> = pending.drain(..=i).collect();
            if !send(&line[..line.len() - 1]) {
                return;
            }
        }
        // a program that never ends its line must not fill the memory
        if pending.len() > 1 << 20 {
            let line = std::mem::take(&mut pending);
            if !send(&line) {
                return;
            }
        }
    }
    send(&pending);
}

/// Kill the program and everything it started.
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        // the program leads a process group of its own (`process_group(0)`): kill all of it
        if let Ok(pid) = i32::try_from(child.id()) {
            // SAFETY: `kill` with a negative process id signals a process group; the id is the child's, still unreaped.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill").args(["/PID", &child.id().to_string(), "/T", "/F"]).creation_flags(0x0800_0000).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
}
