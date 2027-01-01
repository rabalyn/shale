//! The connection broker for confined programs (SEC-071 to SEC-077, ADR-0065): a separate small process, `shale --broker`,
//! that holds the sandbox's network rights and nothing else. A confined program (`curl`, `git`, `ssh`) has no network and
//! no resolver; it speaks SOCKS5 to a Unix socket in a private folder, and the broker alone checks the host list and the
//! address rules, resolves once, connects, looks at the first bytes (SNI or Host), moves the bytes and logs the
//! connection. The broker holds no keyring access, token or account password; the only secret it may get is the system
//! proxy's credentials.
//!
//! **The protocol of the process** (ADR-0065, amendment of 2026-12-12), on its standard input and output, one line each:
//! 1. the parent writes the [`BrokerSpec`] as one line of JSON ([`write_spec`]);
//! 2. the broker makes the endpoint and answers `ready <path>` (or `error <reason>` and a failing exit);
//! 3. the parent writes `peer <pid>`, the sandbox's process ([`write_peer`]), at any time after `ready`, again if the
//!    process changes (the latest counts); until the first, every connection is refused; only that process and the ones
//!    below it are let in;
//!    every connection ends in a line `log <json>` ([`LogLine`]) on standard output, which the parent passes to
//!    [`forward_log`], because the broker is confined and cannot write the log itself;
//! 4. the end of standard input ends the broker, its endpoint and every connection.
//!
//! `shale --relay <path> %h %p` ([`relay_main`]) is ssh's `ProxyCommand`: a SOCKS5 client to the endpoint that then copies
//! standard input and output. Windows has the same broker over its own Unix sockets ([`afunix`], ADR-0065 amendment "Windows proven").

#[cfg(windows)]
pub(crate) mod afunix;
mod endpoint;
pub use endpoint::max_dir_bytes;
pub(crate) mod peer;
mod session;
mod sni;
mod socks;
mod splice;
#[cfg(test)]
mod tests;
mod wire;

use crate::connlog::{self, Line, Verdict};
use crate::grant::Grant;
#[cfg(windows)]
pub(crate) use afunix::{UnixListener, UnixStream};
use endpoint::Endpoint;
use serde::{Deserialize, Serialize};
use session::Settings;
use std::io::{self, BufRead, BufReader, Read, Write};
#[cfg(unix)]
pub(crate) use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// What a grant needs to be made again in the broker process: the grant itself, which is plain data, so the round trip is
/// exact.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GrantSpec(pub Grant);

impl From<&Grant> for GrantSpec {
    fn from(grant: &Grant) -> GrantSpec {
        GrantSpec(grant.clone())
    }
}

impl From<Grant> for GrantSpec {
    fn from(grant: Grant) -> GrantSpec {
        GrantSpec(grant)
    }
}

/// One line of the connection log as the broker process sends it (`log <json>` on its standard output): the broker is
/// confined and has no data folder, so the app process writes the line (`forward_log`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    pub who: String,
    pub host: String,
    pub port: u16,
    /// `allowed`, `refused` or `closed`
    pub verdict: String,
    /// why, for `refused` and `closed`
    pub reason: Option<String>,
    pub sent: u64,
    pub received: u64,
    pub ms: u64,
}

impl LogLine {
    fn of(line: &Line<'_>) -> LogLine {
        let (verdict, reason) = match &line.verdict {
            Verdict::Allowed => ("allowed", None),
            Verdict::Refused(why) => ("refused", Some(why.clone())),
            Verdict::Closed(why) => ("closed", Some(why.clone())),
        };
        LogLine { who: line.who.into(), host: line.host.into(), port: line.port, verdict: verdict.into(), reason, sent: line.sent, received: line.received, ms: u64::try_from(line.duration.as_millis()).unwrap_or(u64::MAX) }
    }
}

/// The app process's half: one line of the broker's standard output. A `log <json>` line is written to the connection log
/// (SEC-077); any other line, or one that is not understood, is ignored.
pub fn forward_log(line: &str) {
    let Some(json) = line.trim_end().strip_prefix("log ") else { return };
    let Ok(l) = serde_json::from_str::<LogLine>(json) else { return };
    let why = l.reason.unwrap_or_default();
    let verdict = match l.verdict.as_str() {
        "allowed" => Verdict::Allowed,
        "refused" => Verdict::Refused(why),
        "closed" => Verdict::Closed(why),
        _ => return,
    };
    connlog::record(&Line { who: &l.who, host: &l.host, port: l.port, verdict, sent: l.sent, received: l.received, duration: Duration::from_millis(l.ms) });
}

/// The upstream proxy of the person's system (ADR-0065 section 5.9). The broker connects to it and sends the `CONNECT`
/// itself; its credentials stay in the broker.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxySpec {
    pub host: String,
    pub port: u16,
    /// the whole value of the `Proxy-Authorization` header (`Basic ...`), when the proxy wants one
    pub authorization: Option<String>,
}

impl std::fmt::Debug for ProxySpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProxySpec").field("host", &self.host).field("port", &self.port).field("authorization", &self.authorization.as_ref().map(|_| "<hidden>")).finish()
    }
}

/// What the broker is told on its standard input, as one line of JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokerSpec {
    /// an existing folder of this run, absolute; the endpoint's private folder is made inside it
    pub dir: PathBuf,
    /// who asked, as the connection log names it (the program's name, or a connector key)
    pub who: String,
    pub grant: GrantSpec,
    pub proxy: Option<ProxySpec>,
    /// the bytes the run may move in all, both ways (`netlimits::RUN_BUDGET` is the usual number)
    pub budget: u64,
    /// Windows: the name of the job object the sandbox's trampoline makes, whose processes are let in (#1250); none elsewhere
    #[serde(default)]
    pub job: Option<String>,
}

impl BrokerSpec {
    /// Whether the spec can be served: an absolute folder, and credentials that are one header value.
    fn check(&self) -> Result<(), String> {
        if !self.dir.is_absolute() {
            return Err("the folder for the endpoint is not an absolute path".to_string());
        }
        match self.proxy.as_ref().and_then(|p| p.authorization.as_deref()) {
            Some(a) if a.contains(['\r', '\n']) => Err("the proxy's credentials are not one header value".to_string()),
            _ => Ok(()),
        }
    }
}

/// The longest line of the protocol that is read.
const MAX_LINE: u64 = 1 << 20;

/// The parent's half: send the spec as one line.
pub fn write_spec<W: Write>(out: &mut W, spec: &BrokerSpec) -> io::Result<()> {
    let mut line = serde_json::to_string(spec).map_err(io::Error::other)?;
    line.push('\n');
    out.write_all(line.as_bytes())?;
    out.flush()
}

/// The parent's half: send the sandbox's process id. The app writes the same line without allocating between the fork and
/// the exec (`program/brokered.rs`, `peer_line`); this is the reference its test compares with.
#[cfg(test)]
pub fn write_peer<W: Write>(out: &mut W, pid: u32) -> io::Result<()> {
    out.write_all(format!("peer {pid}\n").as_bytes())?;
    out.flush()
}

/// The parent's half: read the broker's answer (its standard output), waiting at most `deadline`: the path of the
/// endpoint, or why there is none. The reader is taken over, because the wait happens on a thread of its own.
pub fn read_ready<R: Read + Send + 'static>(from: R, deadline: Duration) -> Result<PathBuf, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::Builder::new().name("broker-ready".into()).spawn(move || {
        let mut line = String::new();
        let got = BufReader::new(from.take(MAX_LINE)).read_line(&mut line);
        let _ = tx.send(got.map(|n| (n, line)));
    });
    reader.map_err(|e| format!("the broker's answer could not be waited for: {e}"))?;
    match rx.recv_timeout(deadline) {
        Ok(Ok((0, _))) => Err("the broker ended before it was ready".to_string()),
        Ok(Ok((_, line))) => parse_ready(line.trim_end_matches(['\r', '\n'])),
        Ok(Err(e)) => Err(format!("the broker's answer could not be read: {e}")),
        Err(_) => Err("the broker was not ready in time".to_string()),
    }
}

fn parse_ready(line: &str) -> Result<PathBuf, String> {
    if let Some(path) = line.strip_prefix("ready ") {
        return Ok(PathBuf::from(path));
    }
    Err(line.strip_prefix("error ").map_or_else(|| "the broker's answer was not understood".to_string(), |why| format!("the broker could not start: {why}")))
}

/// One line of standard input, at most [`MAX_LINE`] bytes.
fn read_line_capped<R: BufRead>(input: &mut R, what: &str) -> Result<String, String> {
    let mut line = String::new();
    let n = input.take(MAX_LINE).read_line(&mut line).map_err(|e| format!("{what} could not be read: {e}"))?;
    if n == 0 || !line.ends_with('\n') {
        return Err(format!("standard input ended or was too long before {what}"));
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn read_spec<R: BufRead>(input: &mut R) -> Result<BrokerSpec, String> {
    let line = read_line_capped(input, "the broker's instructions")?;
    // the error says where, never what: the line may hold the proxy's credentials
    serde_json::from_str(&line).map_err(|e| format!("the broker's instructions are not understood (line {} column {})", e.line(), e.column()))
}

/// The process id of a `peer <pid>` line.
fn parse_peer(line: &str) -> Option<u32> {
    line.strip_prefix("peer ").and_then(|n| n.trim().parse::<u32>().ok()).filter(|pid| *pid != 0)
}

/// The broker over `input` and `out` (standard input and output in the process): bind, say `ready`, learn the sandbox's
/// process, serve until the end of `input`, then end everything. `Ok` after a normal end.
pub(crate) fn serve<R: BufRead, W: Write>(mut input: R, out: &mut W, settings: Settings) -> Result<(), String> {
    let spec = read_spec(&mut input)?;
    let mut endpoint = Endpoint::bind(&spec, settings)?;
    let path = endpoint.path().to_str().filter(|p| !p.contains(['\r', '\n'])).ok_or_else(|| "the endpoint's path is not text".to_string())?;
    writeln!(out, "ready {path}").and_then(|()| out.flush()).map_err(|e| format!("the answer could not be written: {e}"))?;
    endpoint.start_accepting()?;
    // `peer <pid>` lines come at any time (a spawn that is tried again writes another); the latest is the sandbox's process,
    // and until the first every connection is refused. The end of the input is the end of the sandbox.
    while let Ok(line) = read_line_capped(&mut input, "a line of the parent") {
        if let Some(pid) = parse_peer(&line) {
            endpoint.set_peer(pid);
        }
    }
    Ok(())
}

/// `shale --broker`: the exit code of the process.
pub fn broker_main() -> i32 {
    let stdin = io::stdin();
    // not locked: the sessions print their log lines on the same output
    let mut out = io::stdout();
    match serve(stdin.lock(), &mut out, Settings::system()) {
        Ok(()) => 0,
        Err(why) => {
            let _ = writeln!(out, "error {}", why.replace(['\r', '\n'], " ")).and_then(|()| out.flush());
            1
        }
    }
}

/// `shale --relay <path> <host> <port>`: ssh's `ProxyCommand`. The exit code of the process.
pub fn relay_main(path: &Path, host: &str, port: u16) -> i32 {
    match relay(path, host, port, io::stdin(), &mut io::stdout()) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("shale --relay: {why}");
            1
        }
    }
}

/// Connect to the endpoint at `path`, ask for `host` and `port` by name (the name is the broker's to resolve, so no
/// lookup happens here), then copy `input` to the server and the server to `output` until the server ends.
fn relay<R: Read + Send + 'static, W: Write>(path: &Path, host: &str, port: u16, mut input: R, output: &mut W) -> Result<(), String> {
    let mut sock = UnixStream::connect(path).map_err(|e| format!("the broker's endpoint {} could not be reached: {e}", path.display()))?;
    socks::connect(&mut sock, host, port)?;
    let mut up = sock.try_clone().map_err(|e| e.to_string())?;
    // the program's side ends the server's input; when the server ends first, the process ends with the output
    std::thread::Builder::new()
        .name("relay-up".into())
        .spawn(move || {
            let mut buf = vec![0u8; 16 * 1024];
            loop {
                match input.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        if up.write_all(&buf[..n]).is_err() {
                            break;
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = up.shutdown(std::net::Shutdown::Write);
        })
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        match sock.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => output.write_all(&buf[..n]).and_then(|()| output.flush()).map_err(|e| e.to_string())?,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("the connection broke: {e}")),
        }
    }
}

/// The modes of the broker's program (ADR-0065): `shale --broker` ([`broker_main`]) and `shale --relay <socket> <host> <port>`
/// ([`relay_main`], ssh's `ProxyCommand`); `None` when `args` (without the program name) ask for neither.
pub fn mode(args: &[std::ffi::OsString]) -> Option<i32> {
    match args.first().and_then(|a| a.to_str()) {
        Some("--broker") if args.len() == 1 => Some(broker_main()),
        Some("--relay") => match args {
            [_, socket, host, port] => match (host.to_str(), port.to_str().and_then(|p| p.parse::<u16>().ok())) {
                (Some(host), Some(port)) => Some(relay_main(Path::new(socket), host, port)),
                _ => Some(relay_usage()),
            },
            _ => Some(relay_usage()),
        },
        _ => None,
    }
}

fn relay_usage() -> i32 {
    eprintln!("usage: shale --relay <socket> <host> <port>");
    2
}

/// In a test build the test program is the broker's program, as it is the confining image (`sandbox/confine_exec.rs`): `Command`
/// starts `current_exe()` with `--broker` or `--relay`, and the test harness would refuse the option. The function sits in the
/// table of initializers the loader runs before `main` (`.init_array` on Linux, `__mod_init_func` on macOS), so it looks at the
/// arguments before the harness does (on Windows the table of the C runtime, `.CRT$XCU`, as for the trampoline in `sandbox/windows.rs`).
#[cfg(test)]
#[used]
#[cfg_attr(target_os = "linux", link_section = ".init_array")]
#[cfg_attr(target_os = "macos", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
static TEST_IMAGE: extern "C" fn() = test_image;

#[cfg(test)]
extern "C" fn test_image() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(code) = mode(&args) {
        std::process::exit(code);
    }
}
