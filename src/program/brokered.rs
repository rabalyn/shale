//! The connection broker of one confined run (SEC-067, SEC-071, SEC-072, ADR-0065 5.4, 5.6): `shale --broker`, started
//! confined before the program that needs the network, told what the program may reach, and ended with it. Unix only: on
//! Windows the fallback of ADR-0065 5.11 keeps today's network capability.
//!
//! The run is owned by the program's [`Command`] (its start hook holds it): the program announces its own process id to the
//! broker from the forked child, before it executes anything (so the broker lets in that process and its descendants, and
//! nothing is raced), and the broker ends when the command is dropped (its standard input closes). Keep the command until the
//! child has ended, as with the lease of an askpass run.

use super::Link;
use crate::broker::{self, BrokerSpec, GrantSpec, ProxySpec};
use std::io::{BufRead, BufReader, Read};
use std::os::fd::{AsRawFd, RawFd};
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
    /// the broker's standard input, which the program's start hook writes its process id to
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

/// The folders the endpoint's folder may go in, shortest-lived first: the user's runtime folder, the temp folder (on macOS
/// `/var/folders/…/T/`, often too long for a socket path), and `/tmp`, which is short on every Unix (#1248). Each gets a
/// folder of the user's own (`shale-broker-<uid>`, mode 0700, never adopted from someone else).
fn bases() -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = crate::userdirs::runtime_dir().into_iter().collect();
    bases.push(crate::userdirs::temp_dir());
    bases.push(PathBuf::from("/tmp"));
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
        let dir = root.join(format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::SeqCst)));
        if dir.as_os_str().len() > max {
            why = format!("{} is too long for a socket path ({} bytes, at most {max})", dir.display(), dir.as_os_str().len());
            continue;
        }
        crate::fsutil::create_private_dir_new(&dir).map_err(|e| format!("the folder of the connection broker's endpoint cannot be made ({e})"))?;
        return Ok(dir);
    }
    Err(format!("the folder of the connection broker's endpoint cannot be made: {why}"))
}

/// Whether curl and git can take `path` unchanged inside a proxy address: plain letters, digits and `/ . _ -`.
pub fn is_plain(path: &Path) -> bool {
    path.to_str().is_some_and(|t| t.starts_with('/') && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')))
}

fn spec_of(link: &Link, dir: &Path) -> BrokerSpec {
    let proxy = link.proxy.as_ref().map(|p| ProxySpec { host: p.host.clone(), port: p.port, authorization: p.authorization.clone() });
    BrokerSpec { dir: dir.to_path_buf(), who: link.who.clone(), grant: GrantSpec::from(&link.grant), proxy, budget: link.budget }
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
    if let Err(e) = broker::write_spec(&mut stdin, &spec_of(link, dir)) {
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
    if !endpoint.starts_with(dir) || !is_plain(&endpoint) {
        return Err(fail(&mut child, &mut stderr, "its endpoint is not a plain path inside its own folder".into()));
    }
    let peer_fd = stdin.as_raw_fd();
    Ok(Arc::new(Run { inner: Mutex::new(Inner { child, stdin: Some(stdin) }), dir: dir.to_path_buf(), endpoint, peer_fd }))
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

/// The line `peer <pid>` of the broker's protocol, written without allocating (it runs between the fork and the exec).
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

#[cfg(test)]
#[path = "brokered_tests.rs"]
mod tests;
