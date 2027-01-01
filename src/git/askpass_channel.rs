//! The private channel between git's askpass helper and the Shale that started git (SEC-054,
//! SEC-055, SYNC-054).
//!
//! The helper is the Shale executable itself, so a program that starts it with the marker
//! variable would otherwise get the token. Instead the helper never reads the keyring: it asks the
//! Shale that started the git run, over a socket that only this user can
//! use ([`super::askpass_socket`]), and that Shale answers only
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

use super::askpass_socket::{self as socket, Stream};
use super::credentials::Prompt;
use crate::secret::Secret;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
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
/// How long the helper waits for its answer: the Shale that started git may have to ask a credential helper of the person first.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);
/// The most connections that are served at once.
const MAX_CONNECTIONS: usize = 8;
/// The most a line of a request or an answer may hold.
const LINE_LIMIT: u64 = 8 * 1024;

type Lookup = dyn Fn(&str, &str) -> Option<Secret> + Send + Sync;
/// What answers the questions of one run in place of the keyring ([`lease_with`]).
pub type Answers = dyn Fn(&Prompt) -> Option<Secret> + Send + Sync;

/// What one git run may ask for.
struct Run {
    /// The only server it may ask for (`https://host[:port]`); None: any server with a token.
    server: Option<String>,
    left: u32,
    /// Who answers this run, when it isn't the keyring.
    answers: Option<Arc<Answers>>,
    /// Whose questions are answered: only the processes of the run, when it is told ([`Lease::belongs_to`]).
    process: Option<Arc<OnceLock<Process>>>,
    /// Set when a secret is handed out to the run ([`Lease::answered`]).
    gave: Arc<AtomicBool>,
    /// Tests: the fake keyring of this run's git environment ([`Lease::keyring_of`]).
    #[cfg(test)]
    keyring: Option<Arc<Lookup>>,
}

/// The program of a run as Shale started it, and its job on Windows.
struct Process {
    id: u32,
    job: Option<String>,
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
    process: Option<Arc<OnceLock<Process>>>,
    gave: Arc<AtomicBool>,
}

/// 128 random bits from the operating system, in hex. No random numbers: no nonce.
fn new_nonce() -> std::io::Result<String> {
    let bytes = crate::random::random_bytes(16).map_err(|e| std::io::Error::other(e.to_string()))?;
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
        self.lease_for(server, answers, None)
    }

    fn lease_for(self: &Arc<Broker>, server: Option<&str>, left: u32, answers: Option<Arc<Answers>>) -> std::io::Result<Lease> {
        let nonce = new_nonce()?;
        let process = answers.is_some().then(Arc::default);
        let gave = Arc::new(AtomicBool::new(false));
        self.runs.lock().unwrap_or_else(PoisonError::into_inner).insert(
            nonce.clone(),
            Run {
                server: server.map(str::to_string),
                left,
                answers,
                process: process.clone(),
                gave: Arc::clone(&gave),
                #[cfg(test)]
                keyring: None,
            },
        );
        Ok(Lease { broker: Arc::clone(self), nonce, process, gave })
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
        if let Some(answers) = run.answers.clone() {
            run.left -= 1;
            let gave = Arc::clone(&run.gave);
            // it may start git, which asks this channel in its turn
            drop(runs);
            let secret = answers(&asked);
            if secret.is_some() {
                gave.store(true, Ordering::SeqCst);
            }
            return secret;
        }
        #[cfg(test)]
        let token = match &run.keyring {
            Some(keyring) => super::credentials::answer(prompt, &**keyring)?,
            None => super::credentials::answer(prompt, &self.lookup)?,
        };
        #[cfg(not(test))]
        let token = super::credentials::answer(prompt, &self.lookup)?;
        run.left -= 1;
        run.gave.store(true, Ordering::SeqCst);
        Some(token)
    }

    /// Whether the question comes from a process of the run of `nonce`, for a run that says which they are.
    fn is_from_the_run(&self, nonce: &str, stream: &Stream) -> bool {
        let Some(process) = self.runs.lock().unwrap_or_else(PoisonError::into_inner).get(nonce).map(|r| r.process.clone()) else { return false };
        let Some(process) = process else { return true };
        // the program can ask before Shale, which has just started it, has said so
        let start = std::time::Instant::now();
        while process.get().is_none() && start.elapsed() < READ_TIMEOUT {
            std::thread::sleep(Duration::from_millis(5));
        }
        process.get().is_some_and(|p| socket::is_of_run(stream, p.id, p.job.as_deref()))
    }

    fn serve(&self, stream: Stream) {
        let mut reader = BufReader::new(stream);
        if reader.get_mut().set_read_timeout(Some(READ_TIMEOUT)).is_err() {
            return;
        }
        let (Some(nonce), Some(prompt)) = (read_line(&mut reader), read_line(&mut reader)) else { return };
        if !self.is_from_the_run(&nonce, reader.get_ref()) {
            return;
        }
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
    /// The socket file of the channel.
    pub fn socket(&self) -> PathBuf {
        socket::path_in(self.broker.dir())
    }

    /// The run was started as process `id`, in the job named `job` on Windows: only its processes get an answer from now on, and none before.
    pub fn belongs_to(&self, id: u32, job: Option<String>) {
        if let Some(process) = &self.process {
            let _ = process.set(Process { id, job });
        }
    }

    /// Whether a secret was handed out to this run. Set before the answer is sent, so git never has one that is not marked.
    pub fn answered(&self) -> bool {
        self.gave.load(Ordering::SeqCst)
    }

    /// The environment that lets a git run, and the helper it starts, reach the channel.
    pub fn env(&self) -> [(OsString, OsString); 2] {
        [(CHANNEL_ENV.into(), self.broker.dir().as_os_str().to_os_string()), (NONCE_ENV.into(), self.nonce.clone().into())]
    }
}

#[cfg(test)]
impl Lease {
    /// Tests: a run whose git environment names a keyring file (`SHALE_TEST_KEYRING`, lines `server user token`) gets its tokens from
    /// that file, read here on every system. One that names a fake `secret-tool` (`PATH` and `FAKE_SECRET_DIR`, tests/askpass/) gets them
    /// from that one, as the helper read them before the channel.
    pub(crate) fn keyring_of(&self, env: &[(OsString, OsString)]) {
        let get = |k: &str| env.iter().rev().find(|(key, _)| key == k).map(|(_, v)| v.clone());
        if let Some(file) = get("SHALE_TEST_KEYRING") {
            return self.set_keyring(Arc::new(move |server: &str, user: &str| {
                let kept = crate::fsutil::read_to_string(Path::new(&file)).ok()?;
                kept.lines().find_map(|line| line.strip_prefix(server)?.strip_prefix(' ')?.strip_prefix(user)?.strip_prefix(' ').map(Secret::new))
            }));
        }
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
        self.set_keyring(keyring);
    }

    fn set_keyring(&self, keyring: Arc<Lookup>) {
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

/// The folder that holds the sockets of the channel, one folder per process or transfer below it: the user's own in the first of the
/// folders of the connection broker's endpoint ([`crate::program::socket_bases`]) where the path of a socket is not too long for the
/// system. The socket is then where the policy of a remote operation names it (SEC-060, which hides `/tmp` and the temp folder and
/// shows only that folder): a socket that the system moves elsewhere would be out of its reach.
pub fn root() -> std::io::Result<PathBuf> {
    let mut why = std::io::Error::other("no temporary folder is short enough for the path of a socket");
    for base in crate::program::socket_bases() {
        match crate::fsutil::private_temp_root_in(&base, ROOT_PREFIX) {
            Ok(root) if socket::is_in(&root.join("0".repeat(16))) => return Ok(root),
            Ok(_) => {}
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// The right of a git run that this process starts to ask for a token, with the socket of this
/// process (started when no lease is alive). Err when there is no socket or no random number: the
/// run then starts without the right, and the helper answers nothing.
pub fn lease() -> std::io::Result<Lease> {
    current()?.lease(None, RUN_ANSWERS)
}

/// The right of a git run to ask for the user name and the password of `server` (`https://host[:port]`), which `answers` gives (SEC-122),
/// over a socket of its own.
pub fn lease_with(server: &str, answers: Arc<Answers>) -> std::io::Result<Lease> {
    let own = Broker::start(root()?.join(&new_nonce()?[..16]), |_, _| None)?;
    own.lease_for(Some(server), RUN_ANSWERS, Some(answers))
}

/// The channel of this process, started when no lease is alive.
fn current() -> std::io::Result<Arc<Broker>> {
    let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(match current.upgrade() {
        Some(b) => b,
        None => {
            let root = root()?;
            let b = Broker::start(root.join(&new_nonce()?[..16]), crate::secrets::git_token)?;
            *current = Arc::downgrade(&b);
            b
        }
    })
}

/// The helper's side: ask the Shale that started git for the token of `prompt`. None when the
/// Shale refuses, is gone, or does not answer.
pub fn ask(dir: &Path, nonce: &str, prompt: &str) -> Option<Secret> {
    if nonce.is_empty() || nonce.contains(['\n', '\r']) || prompt.contains(['\n', '\r']) {
        return None;
    }
    let mut stream = socket::connect(dir, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(ANSWER_TIMEOUT)).ok()?;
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
