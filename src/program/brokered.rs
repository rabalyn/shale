//! The connection broker of one confined run (SEC-067, SEC-071, SEC-072, ADR-0065 5.4, 5.6): `shale --broker`, started
//! confined before the program that needs the network, told what the program may reach, and ended with it.
//!
//! Unix: the run is owned by the program's [`Command`] (its start hook holds it): the program announces its own process id to the
//! broker from the forked child, before it executes anything (so the broker lets in that process and its descendants, and
//! nothing is raced), and the broker ends when the command is dropped (its standard input closes). Keep the command until the
//! child has ended, as with the lease of an askpass run.
//!
//! Windows (#1250) has no hook between the fork and the exec, and a broker at the low level can neither list nor open the processes of an
//! AppContainer: Shale draws a secret name for the run's job object, the command is marked with [`RUN_VAR`] (that name), and the trampoline
//! makes the job under it (and refuses a name that is taken); the broker lets in the processes of that job ([`crate::broker::peer`]). A process outside
//! the job is never let in, so the broker needs no process id; the run waits in a list, and [`crate::program::spawn`] ends it when the
//! started trampoline ends ([`end_with`]). The trampoline takes the mark out of the program's environment, so the program never sees the name.

use super::Link;
use crate::broker::{self, BrokerSpec, GrantSpec, ProxySpec};
#[cfg(target_os = "linux")]
use crate::sandbox::confine_exec;
use std::io::{BufRead, BufReader, Read};
#[cfg(unix)]
use std::os::fd::{AsRawFd, RawFd};
#[cfg(target_os = "linux")]
use std::os::fd::{FromRawFd, OwnedFd};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{mpsc, Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The longest the broker has to say `ready` (a guard against a hang, never a measure of speed).
const READY_LIMIT: Duration = Duration::from_secs(60);
/// The longest the end of the broker is waited for before it is killed.
const END_LIMIT: Duration = Duration::from_secs(10);
/// How many names are tried for the folder of one endpoint before it is given up (SEC-104).
const MAX_NAMES: u32 = 1000;

struct Inner {
    child: Child,
    stdin: Option<ChildStdin>,
}

/// One running broker and its endpoint folder; ended and removed when dropped.
pub struct Run {
    inner: Mutex<Inner>,
    dir: PathBuf,
    /// the socket of the endpoint
    pub endpoint: PathBuf,
    /// Windows: the name of the job the trampoline makes, whose processes the broker lets in (#1250)
    #[cfg(windows)]
    job: String,
    /// the broker's standard input, which the program's start hook writes its process id to
    #[cfg(unix)]
    peer_fd: RawFd,
}

impl Drop for Run {
    fn drop(&mut self) {
        let inner = self.inner.get_mut().unwrap_or_else(PoisonError::into_inner);
        drop(inner.stdin.take());
        stop(&mut inner.child);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Wait for `child` to end after its standard input closed, and kill it when it does not.
fn stop(child: &mut Child) {
    let until = Instant::now() + END_LIMIT;
    while Instant::now() < until {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The folders the endpoint's folder (and that of git's askpass channel) may go in, shortest-lived first: the user's runtime folder, the temp folder (on macOS
/// `/var/folders/…/T/`, often too long for a socket path), and `/tmp`, which is short on every Unix (#1248). Each gets a
/// folder of the user's own (`shale-broker-<uid>`, mode 0700, never adopted from someone else).
#[cfg(unix)]
pub fn bases() -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = crate::userdirs::runtime_dir().into_iter().collect();
    bases.push(crate::userdirs::temp_dir());
    bases.push(PathBuf::from("/tmp"));
    bases
}

/// On Windows the temporary folder of the person (`%TEMP%`), which is on a drive with a letter: the address curl and git connect to is
/// the device path of it (ADR-0065 amendment "Windows proven"). The process's own `%TEMP%` comes last, as `/tmp` does on Unix: it is
/// the same folder outside the tests, whose home folder of their own is often too long for a socket path.
#[cfg(windows)]
pub fn bases() -> Vec<PathBuf> {
    let mut bases = vec![crate::userdirs::temp_dir()];
    let own = std::env::temp_dir();
    if !bases.contains(&own) {
        bases.push(own);
    }
    bases
}

/// A fresh private folder for one endpoint, short enough for a socket path.
fn make_dir() -> Result<PathBuf, String> {
    make_dir_in(&bases())
}

/// [`make_dir`] in the first of `bases` where the socket path fits; the error of the last one when none does.
fn make_dir_in(bases: &[PathBuf]) -> Result<PathBuf, String> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let max = crate::broker::max_dir_bytes();
    let mut why = String::from("there is no folder for it");
    for base in bases {
        let root = match crate::fsutil::private_temp_root_in(base, "shale-broker") {
            Ok(root) => root,
            Err(e) => {
                why = format!("{} cannot be used ({e})", base.display());
                continue;
            }
        };
        match create_numbered(&root, &NEXT, max)? {
            Numbered::Made(dir) => return Ok(dir),
            Numbered::TooLong(dir) => why = format!("{} is too long for a socket path ({} bytes, at most {max})", dir.display(), dir.as_os_str().len()),
        }
    }
    Err(format!("the folder of the connection broker's endpoint cannot be made: {why}"))
}

/// What [`create_numbered`] gave.
#[derive(Debug, PartialEq)]
enum Numbered {
    Made(PathBuf),
    /// the next name is longer than a socket path takes
    TooLong(PathBuf),
}

/// A new private folder `<process number>-<counter>` below `root`. A name that is there (a Shale with the same process number that
/// was killed left it, or a live one has it) is passed over for the next number, at most [`MAX_NAMES`] times; **an existing folder is
/// never adopted, emptied or removed** (SEC-104).
fn create_numbered(root: &Path, next: &AtomicU64, max: usize) -> Result<Numbered, String> {
    for _ in 0..MAX_NAMES {
        let dir = root.join(format!("{}-{}", std::process::id(), next.fetch_add(1, Ordering::SeqCst)));
        if dir.as_os_str().len() > max {
            return Ok(Numbered::TooLong(dir));
        }
        match crate::fsutil::create_private_dir_new(&dir) {
            Ok(()) => return Ok(Numbered::Made(dir)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("the folder of the connection broker's endpoint cannot be made ({e})")),
        }
    }
    Err(format!("the folder of the connection broker's endpoint cannot be made: {MAX_NAMES} names in {} are taken; remove the folders that no running Shale uses", root.display()))
}

/// Whether `path` can be named to the programs that connect to it (SEC-103): text without control characters, absolute; on Windows
/// on a drive with a letter (`C:\…`; no share and no device path) and without a character no file name there has. Every other
/// character is allowed, because each program gets the path quoted for it: curl and git percent-encoded
/// ([`crate::sandbox::curl::socket_url_path`]), ssh's shell in quotes ([`crate::sandbox::policies::git::relay_ssh_command`]); the
/// sandboxes take a path as data.
pub fn is_usable(path: &Path) -> bool {
    path.to_str().is_some_and(|t| usable_text(t, cfg!(windows)))
}

/// [`is_usable`] for the text of a path of Windows or of Unix.
fn usable_text(t: &str, windows: bool) -> bool {
    if t.chars().any(char::is_control) {
        return false;
    }
    if windows {
        let b = t.as_bytes();
        b.len() > 3 && b[0].is_ascii_alphabetic() && &b[1..3] == b":\\" && !t[3..].contains([':', '"', '*', '?', '<', '>', '|', '/'])
    } else {
        t.starts_with('/')
    }
}

/// Whether `endpoint` is below the run's folder `dir`, by names alone (no `..`). The broker makes its path from the text of `dir`
/// that it was told, so both have the same form (a short Windows name stays short, `/var` stays `/var`).
fn is_inside(endpoint: &Path, dir: &Path) -> bool {
    endpoint.strip_prefix(dir).is_ok_and(|rest| rest.components().next().is_some() && rest.components().all(|c| matches!(c, std::path::Component::Normal(_))))
}

/// Why the endpoint the broker names is not used, if it is not.
fn refuse_endpoint(endpoint: &Path, dir: &Path) -> Option<String> {
    if !is_inside(endpoint, dir) {
        Some(format!("its endpoint {} is not inside its own folder {}", endpoint.display(), dir.display()))
    } else if !is_usable(endpoint) {
        Some(format!("the path of its endpoint, {}, cannot be given to a program", endpoint.display()))
    } else {
        None
    }
}

fn spec_of(link: &Link, dir: &Path, job: Option<String>) -> BrokerSpec {
    let proxy = link.proxy.as_ref().map(|p| ProxySpec { host: p.host.clone(), port: p.port, authorization: p.authorization.clone() });
    BrokerSpec { dir: dir.to_path_buf(), who: link.who.clone(), grant: GrantSpec::from(&link.grant), proxy, budget: link.budget, job }
}

/// Start the broker `exe` (Shale's own program, `--broker`) confined, hand it the spec of `link` and wait for its endpoint. Any
/// failure is an error with the reason and leaves nothing running: the program must not run with a network then (ADR-0065 5.6).
pub fn start_with(exe: &Path, link: &Link) -> Result<Arc<Run>, String> {
    let dir = make_dir()?;
    start_in(exe, link, &dir).inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&dir);
    })
}

fn start_in(exe: &Path, link: &Link, dir: &Path) -> Result<Arc<Run>, String> {
    #[cfg(windows)]
    let job = job_name()?;
    let policy = crate::sandbox::policies::broker::policy(exe, dir);
    let mut cmd = super::confined(exe, &policy);
    cmd.arg("--broker").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = super::spawn(&mut cmd).map_err(|e| format!("the connection broker could not be started ({}: {e})", exe.display()))?;
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        stop(&mut child);
        return Err("the connection broker has no pipes to talk through".into());
    };
    let fail = |child: &mut Child, stderr: &mut dyn Read, why: String| {
        let _ = child.kill();
        let _ = child.wait();
        let mut said = String::new();
        let _ = stderr.take(2048).read_to_string(&mut said);
        let said = said.trim();
        if said.is_empty() {
            format!("the connection broker did not start: {why}")
        } else {
            format!("the connection broker did not start: {why} ({said})")
        }
    };
    let mut stderr = stderr;
    #[cfg(windows)]
    let spec = spec_of(link, dir, Some(job.clone()));
    #[cfg(unix)]
    let spec = spec_of(link, dir, None);
    if let Err(e) = broker::write_spec(&mut stdin, &spec) {
        return Err(fail(&mut child, &mut stderr, e.to_string()));
    }
    // `read_ready` takes over the reader it is given, so the thread that reads the broker's standard output hands it the first line (the
    // answer) and goes on alone: every later line is `log <json>`, which goes to the connection log (SEC-077)
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("broker-out".into())
        .spawn(move || {
            let mut lines = BufReader::new(stdout).lines().map_while(Result::ok);
            if let Some(first) = lines.next() {
                let _ = tx.send(format!("{first}\n").into_bytes());
            }
            drop(tx);
            lines.for_each(|line| broker::forward_log(&line));
        })
        .map_err(|e| format!("the connection broker's output cannot be read ({e})"))?;
    let endpoint = match broker::read_ready(Handed { rx, buf: Vec::new(), at: 0 }, READY_LIMIT) {
        Ok(path) => path,
        Err(e) => return Err(fail(&mut child, &mut stderr, e)),
    };
    if let Some(why) = refuse_endpoint(&endpoint, dir) {
        return Err(fail(&mut child, &mut stderr, why));
    }
    #[cfg(windows)]
    let run = Run { inner: Mutex::new(Inner { child, stdin: Some(stdin) }), dir: dir.to_path_buf(), endpoint, job };
    #[cfg(unix)]
    let run = Run::new(child, stdin, dir, endpoint).map_err(|e| format!("the connection broker did not start: {e}"))?;
    Ok(Arc::new(run))
}

#[cfg(unix)]
impl Run {
    /// The run of a broker that has started. On Linux its pipe is put clear of the low descriptors first (the broker is stopped when
    /// that fails).
    fn new(mut child: Child, stdin: ChildStdin, dir: &Path, endpoint: PathBuf) -> std::io::Result<Run> {
        #[cfg(target_os = "linux")]
        let stdin = match above_payload(stdin) {
            Ok(stdin) => stdin,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        #[cfg(not(target_os = "linux"))]
        let _ = &mut child;
        let peer_fd = stdin.as_raw_fd();
        Ok(Run { inner: Mutex::new(Inner { child, stdin: Some(stdin) }), dir: dir.to_path_buf(), endpoint, peer_fd })
    }
}

/// The first line of the broker's answer, handed from the thread that reads its output to `read_ready`.
struct Handed {
    rx: Receiver<Vec<u8>>,
    buf: Vec<u8>,
    at: usize,
}

impl Read for Handed {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.buf.len() {
            match self.rx.recv() {
                Ok(next) => (self.buf, self.at) = (next, 0),
                Err(_) => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

/// The broker's standard input on a descriptor above [`confine_exec::PAYLOAD_FD`]. In the forked child the standard streams take the
/// numbers 0 to 2 and the start hook of the confinement puts the policy on `PAYLOAD_FD`: a pipe on one of them would be replaced
/// before the process id is written to it.
#[cfg(target_os = "linux")]
fn above_payload(pipe: ChildStdin) -> std::io::Result<ChildStdin> {
    if pipe.as_raw_fd() > confine_exec::PAYLOAD_FD {
        return Ok(pipe);
    }
    // SAFETY: `fcntl` takes an open descriptor and integers
    let fd = unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_DUPFD_CLOEXEC, confine_exec::PAYLOAD_FD + 1) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the system call returned a new descriptor that nothing else owns
    Ok(ChildStdin::from(unsafe { OwnedFd::from_raw_fd(fd) }))
}

/// The line `peer <pid>` of the broker's protocol, written without allocating (it runs between the fork and the exec).
#[cfg(unix)]
fn peer_line(pid: u32, buf: &mut [u8; 24]) -> usize {
    let head = b"peer ";
    buf[..head.len()].copy_from_slice(head);
    let mut digits = [0u8; 10];
    let (mut n, mut at) = (pid, digits.len());
    loop {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    let mut len = head.len();
    for &d in &digits[at..] {
        buf[len] = d;
        len += 1;
    }
    buf[len] = b'\n';
    len + 1
}

/// The start of `cmd` tells the broker its process id (`peer <pid>`) from the forked child, before the program is executed, and
/// keeps `run` alive until `cmd` is dropped. A broker that cannot be told makes the start fail: no program runs unannounced.
#[cfg(unix)]
pub fn attach(cmd: &mut Command, run: &Arc<Run>) {
    // the program leads a process group of its own: the broker, which cannot read `/proc` in its sandbox, lets in the processes of that
    // group (`broker::peer`), so a program that starts others (git and its remote helper, ssh) can connect
    std::os::unix::process::CommandExt::process_group(cmd, 0);
    let (fd, keep) = (run.peer_fd, Arc::clone(run));
    // SAFETY: only `getpid` and `write` run between the fork and the exec (no allocation, no lock); `keep` is only held
    unsafe {
        cmd.pre_exec(move || {
            let _ = &keep;
            let mut buf = [0u8; 24];
            let len = peer_line(libc::getpid() as u32, &mut buf);
            if libc::write(fd, buf.as_ptr().cast(), len) == len as isize {
                Ok(())
            } else {
                Err(std::io::Error::last_os_error())
            }
        });
    }
}

/// The variable that marks a command of a brokered run on Windows: its value is the name of the run's job. [`crate::program::spawn`] reads it from the
/// command (it is never inherited from Shale's own environment) and the trampoline takes it out before the program starts.
#[cfg(windows)]
pub const RUN_VAR: &str = "SHALE_BROKER_JOB";

/// The runs whose command has not ended yet, found by their job.
#[cfg(windows)]
static RUNS: Mutex<Vec<Arc<Run>>> = Mutex::new(Vec::new());

/// A fresh secret name for the job of one run, in the session's own namespace: `Local\shale-run-<32 hex digits>`.
#[cfg(windows)]
fn job_name() -> Result<String, String> {
    let bytes = crate::random::random_bytes(16).map_err(|e| format!("the connection broker's run has no name: {e}"))?;
    Ok(bytes.iter().fold(String::from("Local\\shale-run-"), |mut name, b| {
        name.push_str(&format!("{b:02x}"));
        name
    }))
}

/// Windows: mark `cmd` as a command of `run` and keep `run` until the process it starts has ended ([`end_with`]). A command that is
/// never started keeps its broker until Shale ends (its standard input closes then).
#[cfg(windows)]
pub fn attach(cmd: &mut Command, run: &Arc<Run>) {
    cmd.env(RUN_VAR, &run.job);
    RUNS.lock().unwrap_or_else(PoisonError::into_inner).push(Arc::clone(run));
}

/// The run of `cmd`: `None` for a command that is not marked, an error for one whose run has ended (its broker is gone, so the program
/// would have no network: it is not started, ADR-0065 5.6).
#[cfg(windows)]
pub fn run_of(cmd: &Command) -> Result<Option<Arc<Run>>, String> {
    let Some(Some(job)) = cmd.get_envs().find(|(k, _)| *k == std::ffi::OsStr::new(RUN_VAR)).map(|(_, v)| v) else { return Ok(None) };
    let runs = RUNS.lock().unwrap_or_else(PoisonError::into_inner);
    runs.iter().find(|r| std::ffi::OsStr::new(&r.job) == job).cloned().map(Some).ok_or_else(|| "the connection broker of this run has ended, so the program is not started again".to_string())
}

/// Windows: end `run` when its program, `child` (the trampoline), has ended. The broker needs no process id: it lets in the processes of
/// the run's job, which the trampoline makes before the program starts. An error when the child cannot be watched: the caller ends it then.
#[cfg(windows)]
pub fn end_with(run: &Arc<Run>, child: &std::process::Child) -> Result<(), String> {
    use std::os::windows::io::AsHandle;
    let waiter = child.as_handle().try_clone_to_owned().map_err(|e| format!("the started program cannot be watched ({e})"))?;
    let run = Arc::clone(run);
    std::thread::Builder::new()
        .name("broker-run".into())
        .spawn(move || {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: the handle is this thread's own copy and stays open for the wait
            unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(waiter.as_raw_handle(), windows_sys::Win32::System::Threading::INFINITE) };
            RUNS.lock().unwrap_or_else(PoisonError::into_inner).retain(|r| !Arc::ptr_eq(r, &run));
        })
        .map(drop)
        .map_err(|e| format!("the end of the program cannot be waited for ({e})"))
}
#[cfg(test)]
#[path = "brokered_tests.rs"]
mod tests;
