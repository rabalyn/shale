//! One accepted connection (SEC-071 to SEC-075, SEC-077), from the peer check to the last byte:
//!
//! 1. the peer must be the sandbox's process or below it ([`super::peer`]);
//! 2. the SOCKS request ([`super::socks`]);
//! 3. the host is normalised (a number-like text or a zone id is refused) and checked against the grant, a literal only
//!    against a literal entry (SEC-073);
//! 4. the name is resolved once and every answer checked: the grant's own server may be on this computer or its network,
//!    any other host only on the public internet (the rule of `connect::stream::checked_addresses`); the connection goes
//!    only to those addresses (or, with an upstream proxy, to the proxy, which is checked like an own server);
//! 5. the answer to the program, then the first bytes of the program are read and checked (SNI or Host, [`super::sni`]);
//! 6. the bytes are moved ([`super::splice`]).
//!
//! Every connection ends in one line of the connection log: allowed (with bytes and the time), refused (with the reason)
//! or closed by a limit. The line names the host and the port the program asked for, never a path.

use super::socks::{self, Request};
use super::UnixStream;
use super::{peer, sni, splice, LogLine, ProxySpec};
use crate::connlog::{Line, Verdict};
use crate::grant::Grant;
use crate::http_curl::normalize_host;
use crate::netguard;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The time limits and the most connections of one endpoint (SEC-072): the numbers of `netlimits`; a test sets smaller ones.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub connect: Duration,
    pub idle: Duration,
    pub handshake: Duration,
    pub max_connections: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        use crate::netlimits as n;
        Limits { connect: n::CONNECT_TIMEOUT, idle: n::IDLE_TIMEOUT, handshake: n::HANDSHAKE_TIMEOUT, max_connections: n::MAX_CONNECTIONS }
    }
}

/// How a name becomes addresses (`netguard::system_resolve` outside tests).
pub type Resolver = Arc<dyn Fn(&str, u16) -> Vec<IpAddr> + Send + Sync>;

/// Where the line of a connection goes: the broker process prints it on its standard output (`log <json>`), because it
/// has no data folder; a test collects it.
pub type Emit = Arc<dyn Fn(&LogLine) + Send + Sync>;

/// What an endpoint needs besides its spec: the limits, the resolver and whether strangers are held to the public
/// internet (`netguard::enforced()`, which a test turns off for its servers on this computer).
#[derive(Clone)]
pub struct Settings {
    pub limits: Limits,
    pub resolve: Resolver,
    pub enforce: bool,
    pub emit: Emit,
}

impl Settings {
    /// The real ones.
    pub fn system() -> Settings {
        Settings { limits: Limits::default(), resolve: Arc::new(netguard::system_resolve), enforce: netguard::enforced(), emit: Arc::new(print_line) }
    }
}

/// Print one line of the log for the app process, which writes it (`broker::forward_log`). A whole line goes out in one
/// call, so lines of two connections do not mix.
fn print_line(line: &LogLine) {
    if let Ok(json) = serde_json::to_string(line) {
        println!("log {json}");
    }
}

/// What every connection of one endpoint shares.
pub struct Context {
    pub who: String,
    pub grant: Grant,
    pub proxy: Option<ProxySpec>,
    pub limits: Limits,
    pub resolve: Resolver,
    pub enforce: bool,
    /// the bytes both ways this run may move, and what it has moved
    budget: u64,
    used: AtomicU64,
    /// the sandbox's process (0 until it is known)
    pub pid: AtomicU32,
    /// Windows: the name of the sandbox's job object, whose processes are let in ([`super::peer`])
    pub job: Option<String>,
    /// the endpoint ends: every connection ends with it
    pub stop: AtomicBool,
    /// where the line of each connection goes
    emit: Emit,
}

impl Context {
    pub fn new(who: &str, grant: Grant, proxy: Option<ProxySpec>, budget: u64, settings: Settings) -> Context {
        Context {
            who: who.to_string(),
            grant,
            proxy,
            limits: settings.limits,
            resolve: settings.resolve,
            enforce: settings.enforce,
            budget,
            used: AtomicU64::new(0),
            pid: AtomicU32::new(0),
            job: None,
            stop: AtomicBool::new(false),
            emit: settings.emit,
        }
    }

    /// Count `n` bytes against the budget of the run; `false` when that is more than it has left.
    pub fn take(&self, n: u64) -> bool {
        let before = self.used.try_update(Ordering::Relaxed, Ordering::Relaxed, |u| Some(u.saturating_add(n))).unwrap_or(u64::MAX);
        before.saturating_add(n) <= self.budget
    }
}

/// How a connection ended, for its line of the log.
struct Done {
    host: String,
    port: u16,
    verdict: Verdict,
    sent: u64,
    received: u64,
}

impl Done {
    fn refused(host: &str, port: u16, why: impl Into<String>) -> Done {
        Done { host: host.to_string(), port, verdict: Verdict::Refused(why.into()), sent: 0, received: 0 }
    }
}

/// One line of the log, to where the endpoint sends them.
fn record(ctx: &Context, line: &Line<'_>) {
    (ctx.emit)(&LogLine::of(line));
}

/// Serve one accepted connection to its end and write its line of the log.
pub fn run(ctx: &Context, client: UnixStream) {
    let started = Instant::now();
    let done = handle(ctx, client);
    record(ctx, &Line { who: &ctx.who, host: &done.host, port: done.port, verdict: done.verdict, sent: done.sent, received: done.received, duration: started.elapsed() });
}

/// A connection the endpoint turned away before it was served (all places taken): the answer and the log line.
pub fn turn_away(ctx: &Context, mut client: UnixStream, why: &str) {
    let _ = socks::reply(&mut client, socks::REFUSED);
    record(ctx, &Line { who: &ctx.who, host: "-", port: 0, verdict: Verdict::Refused(why.to_string()), sent: 0, received: 0, duration: Duration::ZERO });
}

fn handle(ctx: &Context, mut client: UnixStream) -> Done {
    if let Err(why) = peer::check(&client, ctx.pid.load(Ordering::Relaxed), ctx.job.as_deref()) {
        return Done::refused("-", 0, why);
    }
    let request = match socks::handshake(&mut client, ctx.limits.handshake) {
        Ok(r) => r,
        Err(why) => return Done::refused("-", 0, why),
    };
    let (host, port) = (request.host.clone(), request.port);
    let server = match open_upstream(ctx, &request) {
        Ok(s) => s,
        Err(no) => {
            let _ = socks::reply(&mut client, no.code);
            return Done::refused(&host, port, no.why);
        }
    };
    if socks::reply(&mut client, socks::SUCCEEDED).is_err() {
        return Done::refused(&host, port, "the program went away before the connection was handed over");
    }
    let first = match sni::first_bytes(&mut client, &host, port, ctx.limits.handshake) {
        Ok(first) => first,
        Err(why) => return Done::refused(&host, port, why),
    };
    let out = splice::run(ctx, client, server, &first);
    let verdict = out.closed.map_or(Verdict::Allowed, Verdict::Closed);
    Done { host, port, verdict, sent: out.sent, received: out.received }
}

/// A connection the broker will not make: the SOCKS reply code and the reason.
struct No {
    code: u8,
    why: String,
}

fn not_allowed(why: String) -> No {
    No { code: socks::NOT_ALLOWED, why }
}

/// The connection to the server of `request`, or why not (SEC-071, SEC-073).
fn open_upstream(ctx: &Context, request: &Request) -> Result<TcpStream, No> {
    let host = normalize_host(&request.host).map_err(|e| not_allowed(format!("{e}: that is no server name or address in its usual form")))?;
    ctx.grant.check(&host, request.port).map_err(not_allowed)?;
    match &ctx.proxy {
        Some(proxy) => via_proxy(ctx, proxy, &host, request.port),
        None => {
            let addrs = checked_addresses(ctx, &host, request.port)?;
            connect_any(&addrs, request.port, ctx.limits.connect)
        }
    }
}

/// Whether the normalised host is an address in its text.
fn is_literal(host: &str) -> bool {
    host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok()
}

/// The addresses a connection to `host` goes to, resolved once (SEC-073): the account's own server may be on this
/// computer or its network, any other host only on the public internet. A refused or empty answer is the reason.
fn checked_addresses(ctx: &Context, host: &str, port: u16) -> Result<Vec<IpAddr>, No> {
    let resolve: &dyn Fn(&str, u16) -> Vec<IpAddr> = &*ctx.resolve;
    let gone = |why: String| No { code: socks::HOST_UNREACHABLE, why };
    if ctx.grant.is_own(host, port) || !ctx.enforce {
        let addrs = netguard::own_addresses(host, port, resolve).map_err(not_allowed)?;
        return if addrs.is_empty() { Err(gone(format!("the server name {host} could not be found"))) } else { Ok(addrs) };
    }
    netguard::pin_public(host, port, resolve).map_err(|why| if why.contains("could not be found") { gone(why) } else { not_allowed(why) })
}

/// Connect to the first of `addrs` that answers within `timeout`, and to no other address.
fn connect_any(addrs: &[IpAddr], port: u16, timeout: Duration) -> Result<TcpStream, No> {
    let mut last = None;
    for ip in addrs {
        match TcpStream::connect_timeout(&SocketAddr::new(*ip, port), timeout) {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Err(e) => last = Some(e),
        }
    }
    // the reply says what a curl exit code did before (7, 28): refused, no answer in time, or another failure to connect
    let code = match last.as_ref().map(std::io::Error::kind) {
        Some(std::io::ErrorKind::ConnectionRefused) => socks::REFUSED,
        Some(std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => socks::TTL_EXPIRED,
        _ => socks::NETWORK_UNREACHABLE,
    };
    Err(No { code, why: format!("the connection could not be made: {}", last.map_or_else(|| "no address".to_string(), |e| e.to_string())) })
}

/// The connection through the person's upstream proxy (ADR-0065 section 5.9): the proxy is checked like an own server,
/// the `CONNECT` for the checked host is sent here and the proxy's credentials never leave this process. An address in
/// the request is checked by the address rules as without a proxy; a name is the proxy's to resolve.
fn via_proxy(ctx: &Context, proxy: &ProxySpec, host: &str, port: u16) -> Result<TcpStream, No> {
    if is_literal(host) {
        checked_addresses(ctx, host, port)?;
    }
    let resolve: &dyn Fn(&str, u16) -> Vec<IpAddr> = &*ctx.resolve;
    let addrs = netguard::own_addresses(&proxy.host, proxy.port, resolve).map_err(not_allowed)?;
    if addrs.is_empty() {
        return Err(No { code: socks::HOST_UNREACHABLE, why: "the proxy's name could not be found".to_string() });
    }
    let mut stream = connect_any(&addrs, proxy.port, ctx.limits.connect)?;
    proxy_connect(&mut stream, proxy, host, port, ctx.limits.connect).map_err(|why| No { code: socks::NETWORK_UNREACHABLE, why })?;
    Ok(stream)
}

/// Ask the proxy for a tunnel to `host:port` and expect `200`. Reads the answer a byte at a time up to its empty line, so
/// no byte of the tunnel is taken.
fn proxy_connect(stream: &mut TcpStream, proxy: &ProxySpec, host: &str, port: u16, limit: Duration) -> Result<(), String> {
    let mut ask = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if let Some(auth) = &proxy.authorization {
        if auth.contains(['\r', '\n']) {
            return Err("the proxy's credentials are not a header value".to_string());
        }
        ask.push_str(&format!("Proxy-Authorization: {auth}\r\n"));
    }
    ask.push_str("\r\n");
    let end = Instant::now() + limit;
    stream.set_write_timeout(Some(limit)).map_err(|e| e.to_string())?;
    stream.write_all(ask.as_bytes()).map_err(|e| format!("the proxy could not be written to: {e}"))?;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= 8192 {
            return Err("the proxy's answer is longer than 8 KiB".to_string());
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("the proxy did not answer in time".to_string());
        }
        stream.set_read_timeout(Some(left)).map_err(|e| e.to_string())?;
        match stream.read(&mut byte) {
            Ok(1) => head.push(byte[0]),
            Ok(_) => return Err("the proxy closed the connection".to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("the proxy could not be read from: {e}")),
        }
    }
    let line = head.split(|b| *b == b'\r').next().unwrap_or_default();
    let status = std::str::from_utf8(line).ok().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("?");
    if line.starts_with(b"HTTP/1.") && status == "200" {
        stream.set_read_timeout(None).and_then(|()| stream.set_write_timeout(None)).map_err(|e| e.to_string())
    } else {
        Err(format!("the proxy did not open the connection (it answered {})", status.chars().take(3).collect::<String>()))
    }
}
