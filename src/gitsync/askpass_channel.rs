//! The private channel between git's askpass helper and the Shale that started git (SEC-054,
//! SEC-055, SYNC-054).
//!
//! The helper is the Shale executable itself, so a program that starts it with the marker
//! variable would otherwise get the token. Instead the helper never reads the keyring: it asks the
//! Shale that started the git run, over a socket (a named pipe on Windows) that only this user can
//! use ([`crate::instance::socket`]), and that Shale answers only
//!
//! - for the **nonce** of a git run that is still going: [`lease`] makes a random one per run, the
//!   run's environment carries it with the place of the socket ([`Lease::env`]), and it is gone
//!   when the lease ends (the run is over, the [`super::GitCommand`] is dropped);
//! - for a password prompt of the host that run is allowed to ask for, if it names one;
//! - at most as often as the run may ask ([`RUN_ANSWERS`]; git asks again for each of its
//!   programs, such as git-lfs).
//!
//! Whichever Shale process started git (the window, or a command line without one) serves its own
//! runs: the socket lives while a lease of this process does, and the keyring is read here.

use crate::instance::socket::{self, Stream};
use crate::secret::Secret;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;
use zeroize::Zeroizing;

/// The folder of the socket, in the environment of one git run.
pub const CHANNEL_ENV: &str = "SHALE_GIT_ASKPASS_CHANNEL";
/// The nonce of one git run.
pub const NONCE_ENV: &str = "SHALE_GIT_ASKPASS_NONCE";
/// The prefix of the folder that holds the sockets of the channel (`<runtime folder>/shale-askpass-<uid>/<one per process>`).
pub const ROOT_PREFIX: &str = "shale-askpass";
/// How many passwords one git run may ask for.
pub const RUN_ANSWERS: u32 = 8;
/// A connection that sends nothing for this long is closed.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// The most connections that are served at once.
const MAX_CONNECTIONS: usize = 8;
/// The most a line of a request or an answer may hold.
const LINE_LIMIT: u64 = 8 * 1024;

type Lookup = dyn Fn(&str, &str) -> Option<Secret> + Send + Sync;

/// What one git run may ask for.
struct Run {
    /// The only server it may ask for (`https://host[:port]`); None: any server with a token.
    server: Option<String>,
    left: u32,
    /// Tests: the fake keyring of this run's git environment ([`Lease::keyring_of`]).
    #[cfg(test)]
    keyring: Option<Arc<Lookup>>,
}

/// The socket of this process and the runs it serves.
pub struct Broker {
    dir: PathBuf,
    runs: Mutex<HashMap<String, Run>>,
    lookup: Box<Lookup>,
    connections: AtomicUsize,
}

/// The right of one git run to ask; it ends with the value.
pub struct Lease {
    broker: Arc<Broker>,
    nonce: String,
}

/// 128 random bits from the operating system, in hex. No random numbers: no nonce.
fn new_nonce() -> std::io::Result<String> {
    let bytes = crate::mail::oauth::random_bytes(16).map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Broker {
    /// Listen in the new folder `dir` and answer with `lookup` (server, user) → token.
    pub fn start(dir: PathBuf, lookup: impl Fn(&str, &str) -> Option<Secret> + Send + Sync + 'static) -> std::io::Result<Arc<Broker>> {
        let listener = socket::bind(&dir)?;
        let broker = Arc::new(Broker { dir, runs: Mutex::new(HashMap::new()), lookup: Box::new(lookup), connections: AtomicUsize::new(0) });
        let weak = Arc::downgrade(&broker);
        std::thread::Builder::new().name("askpass-channel".into()).spawn(move || accept_loop(&weak, listener))?;
        Ok(broker)
    }

    /// Let one git run ask for `answers` passwords of `server` (any server when None).
    pub fn lease(self: &Arc<Broker>, server: Option<&str>, answers: u32) -> std::io::Result<Lease> {
        let nonce = new_nonce()?;
        self.runs.lock().unwrap_or_else(PoisonError::into_inner).insert(
            nonce.clone(),
            Run {
                server: server.map(str::to_string),
                left: answers,
                #[cfg(test)]
                keyring: None,
            },
        );
        Ok(Lease { broker: Arc::clone(self), nonce })
    }

    /// The place of the socket, for the environment of the run.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Tests: how many runs may ask.
    #[cfg(test)]
    pub(crate) fn live_runs(&self) -> usize {
        self.runs.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// The answer to one request: the token, or None for every refusal.
    fn answer(&self, nonce: &str, prompt: &str) -> Option<Secret> {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        let run = runs.get_mut(nonce).filter(|r| r.left > 0)?;
        let asked = super::credentials::parse_prompt(prompt)?;
        if run.server.as_deref().is_some_and(|s| s != asked.server) {
            return None;
        }
        #[cfg(test)]
        let token = match &run.keyring {
            Some(keyring) => super::credentials::answer(prompt, &**keyring)?,
            None => super::credentials::answer(prompt, &self.lookup)?,
        };
        #[cfg(not(test))]
        let token = super::credentials::answer(prompt, &self.lookup)?;
        run.left -= 1;
        Some(token)
    }

    fn serve(&self, stream: Stream) {
        let mut reader = BufReader::new(stream);
        if reader.get_mut().set_read_timeout(Some(READ_TIMEOUT)).is_err() {
            return;
        }
        let (Some(nonce), Some(prompt)) = (read_line(&mut reader), read_line(&mut reader)) else { return };
        let mut out: Zeroizing<Vec<u8>> = Zeroizing::new(Vec::new());
        if let Some(token) = self.answer(&nonce, &prompt) {
            // a token that holds a line break cannot be told apart from the end of the answer
            if !token.expose().contains(['\n', '\r']) {
                out.extend_from_slice(token.expose().as_bytes());
            }
        }
        out.push(b'\n');
        let _ = reader.get_mut().write_all(&out).and_then(|()| reader.get_mut().flush());
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        // the thread waits for a connection: this one lets it see that the broker is gone
        let _ = socket::connect(&self.dir, Duration::from_millis(100));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Lease {
    /// The environment that lets a git run, and the helper it starts, reach the channel.
    pub fn env(&self) -> [(OsString, OsString); 2] {
        [(CHANNEL_ENV.into(), self.broker.dir().as_os_str().to_os_string()), (NONCE_ENV.into(), self.nonce.clone().into())]
    }
}

#[cfg(test)]
impl Lease {
    /// Tests: a run whose git environment names a fake `secret-tool` (`PATH` and `FAKE_SECRET_DIR`,
    /// tests/askpass/) gets its tokens from that one, as the helper read them before the channel.
    pub(crate) fn keyring_of(&self, env: &[(OsString, OsString)]) {
        let get = |k: &str| env.iter().rev().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        let (Some(path), Some(dir)) = (get("PATH"), get("FAKE_SECRET_DIR")) else { return };
        let Some(tool) = std::env::split_paths(&path).map(|d| d.join("secret-tool")).find(|t| t.is_file()) else { return };
        let keyring: Arc<Lookup> = Arc::new(move |server: &str, user: &str| {
            let o = std::process::Command::new(&tool)
                .args(["lookup", "application", "shale-git", "server", server, "user", user])
                .env("FAKE_SECRET_DIR", &dir)
                .stdin(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .output()
                .ok()?;
            (o.status.success() && !o.stdout.is_empty()).then(|| Secret::new(&String::from_utf8_lossy(&o.stdout)))
        });
        if let Some(run) = self.broker.runs.lock().unwrap_or_else(PoisonError::into_inner).get_mut(&self.nonce) {
            run.keyring = Some(keyring);
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.broker.runs.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.nonce);
    }
}

fn accept_loop(broker: &Weak<Broker>, mut listener: socket::Listener) {
    loop {
        let stream = match listener.accept() {
            Ok(Some(stream)) => stream,
            Ok(None) => continue,
            Err(_) => {
                if broker.strong_count() == 0 {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        let Some(b) = broker.upgrade() else { return };
        if b.connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            b.connections.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        std::thread::spawn(move || {
            b.serve(stream);
            b.connections.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

/// One line of a request or an answer, without its line break; None for no line, a line without
/// break or one that is too long.
fn read_line(reader: &mut BufReader<Stream>) -> Option<String> {
    let mut line = String::new();
    let n = reader.by_ref().take(LINE_LIMIT).read_line(&mut line).ok()?;
    (n > 0 && line.ends_with('\n')).then(|| line.trim_end_matches(['\n', '\r']).to_string())
}

/// The broker of this process while a lease of it lives.
static CURRENT: Mutex<Weak<Broker>> = Mutex::new(Weak::new());

/// The folder that holds the sockets of the channel, one folder per process below it: the private folder of the runtime or temp
/// folder, or, when a socket there would have a path too long for the system (a long `TMPDIR`), the same below `/tmp`. The
/// socket is then where the policy of a remote operation names it (SEC-060, which hides `/tmp` and the temp folder and
/// shows only that folder): a socket that the system moves elsewhere would be out of its reach.
pub fn root() -> std::io::Result<PathBuf> {
    let root = crate::fsutil::private_temp_root(ROOT_PREFIX)?;
    if socket::is_in(&root.join("0".repeat(16))) {
        return Ok(root);
    }
    crate::fsutil::private_temp_root_in(Path::new("/tmp"), ROOT_PREFIX)
}

/// The right of a git run that this process starts to ask for a token, with the socket of this
/// process (started when no lease is alive). Err when there is no socket or no random number: the
/// run then starts without the right, and the helper answers nothing.
pub fn lease() -> std::io::Result<Lease> {
    let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    let broker = match current.upgrade() {
        Some(b) => b,
        None => {
            let root = root()?;
            let b = Broker::start(root.join(&new_nonce()?[..16]), crate::secrets::git_token)?;
            *current = Arc::downgrade(&b);
            b
        }
    };
    broker.lease(None, RUN_ANSWERS)
}

/// The helper's side: ask the Shale that started git for the token of `prompt`. None when the
/// Shale refuses, is gone, or does not answer.
pub fn ask(dir: &Path, nonce: &str, prompt: &str) -> Option<Secret> {
    if nonce.is_empty() || nonce.contains(['\n', '\r']) || prompt.contains(['\n', '\r']) {
        return None;
    }
    let mut stream = socket::connect(dir, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(READ_TIMEOUT)).ok()?;
    stream.write_all(format!("{nonce}\n{prompt}\n").as_bytes()).ok()?;
    stream.flush().ok()?;
    let mut reader = BufReader::new(stream);
    let mut line = Zeroizing::new(String::new());
    reader.by_ref().take(LINE_LIMIT).read_line(&mut line).ok()?;
    let token = line.trim_end_matches(['\n', '\r']);
    (!token.is_empty() && line.ends_with('\n')).then(|| Secret::new(token))
}

/// [`ask`] with the channel and the nonce of the environment this process was started in; None
/// without them.
pub fn ask_from_env(prompt: &str) -> Option<Secret> {
    let dir = std::env::var_os(CHANNEL_ENV).filter(|d| !d.is_empty())?;
    let nonce = std::env::var(NONCE_ENV).ok()?;
    ask(Path::new(&dir), &nonce, prompt)
}
