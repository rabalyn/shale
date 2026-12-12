//! The bytes of one allowed connection (SEC-072): two threads, program to server and server to program, over streams
//! that are split because TLS stays in the program. Nothing is looked at; the bytes are counted toward the run's budget,
//! and a connection with nothing moving either way for the idle time is closed. An end of one side is passed on as a
//! half-close, so a request that is all sent can still be answered.

use super::session::Context;
use super::wire::is_timeout;
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How the connection ended.
pub struct Outcome {
    /// bytes from the program to the server, and from the server to the program
    pub sent: u64,
    pub received: u64,
    /// the limit that ended it, in words; none when the two sides ended it themselves
    pub closed: Option<String>,
}

const IDLE_REASON: &str = "idle: no data moved for the idle time limit";
const BUDGET_REASON: &str = "the byte budget of this run is used up";
const STOP_REASON: &str = "the sandbox ended";

/// How often a waiting read looks at the clock and at the end of the sandbox.
fn poll_for(idle: Duration) -> Duration {
    idle.clamp(Duration::from_millis(1), Duration::from_millis(100))
}

struct Shared<'a> {
    ctx: &'a Context,
    start: Instant,
    /// when bytes last moved, in milliseconds since `start`
    last_ms: AtomicU64,
    sent: AtomicU64,
    received: AtomicU64,
    closed: Mutex<Option<String>>,
    over: AtomicBool,
    client: UnixStream,
    server: TcpStream,
}

impl Shared<'_> {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn idle(&self) -> bool {
        let idle = u64::try_from(self.ctx.limits.idle.as_millis()).unwrap_or(u64::MAX);
        self.now_ms().saturating_sub(self.last_ms.load(Ordering::Relaxed)) >= idle
    }

    /// End both directions at once, saying why when a limit did it (the first reason stays).
    fn finish(&self, why: Option<&str>) {
        if let Some(why) = why {
            self.closed.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| why.to_string());
        }
        self.over.store(true, Ordering::Relaxed);
        let _ = self.client.shutdown(Shutdown::Both);
        let _ = self.server.shutdown(Shutdown::Both);
    }

    /// Count `data` and write it on; `false` (and the connection is ended) when the budget is used up or the other end
    /// is gone.
    fn pass(&self, data: &[u8], to: &mut impl Write, up: bool) -> bool {
        if !self.ctx.take(u64::try_from(data.len()).unwrap_or(u64::MAX)) {
            self.finish(Some(BUDGET_REASON));
            return false;
        }
        if let Err(e) = to.write_all(data) {
            self.finish(is_timeout(&e).then_some(IDLE_REASON));
            return false;
        }
        let n = u64::try_from(data.len()).unwrap_or(u64::MAX);
        (if up { &self.sent } else { &self.received }).fetch_add(n, Ordering::Relaxed);
        self.last_ms.store(self.now_ms(), Ordering::Relaxed);
        true
    }

    /// Copy `from` to `to` until `from` ends (then `half` tells the other side) or the connection is over.
    fn pump(&self, from: &mut impl Read, to: &mut impl Write, up: bool, half: &dyn Fn()) {
        let mut buf = vec![0u8; 16 * 1024];
        while !self.over.load(Ordering::Relaxed) {
            if self.ctx.stop.load(Ordering::Relaxed) {
                self.finish(Some(STOP_REASON));
                return;
            }
            match from.read(&mut buf) {
                Ok(0) => {
                    half();
                    return;
                }
                Ok(n) => {
                    if !self.pass(&buf[..n], to, up) {
                        return;
                    }
                }
                Err(e) if is_timeout(&e) => {
                    if self.idle() {
                        self.finish(Some(IDLE_REASON));
                        return;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => {
                    self.finish(None);
                    return;
                }
            }
        }
    }
}

/// The four ends of the two streams: one to read and one to write on each, and the ones that shut down.
struct Ends {
    client_read: UnixStream,
    client_write: UnixStream,
    server_read: TcpStream,
    server_write: TcpStream,
}

fn split(ctx: &Context, client: &UnixStream, server: &TcpStream) -> io::Result<Ends> {
    let poll = poll_for(ctx.limits.idle);
    let ends = Ends { client_read: client.try_clone()?, client_write: client.try_clone()?, server_read: server.try_clone()?, server_write: server.try_clone()? };
    ends.client_read.set_read_timeout(Some(poll))?;
    ends.server_read.set_read_timeout(Some(poll))?;
    ends.client_write.set_write_timeout(Some(ctx.limits.idle))?;
    ends.server_write.set_write_timeout(Some(ctx.limits.idle))?;
    Ok(ends)
}

/// Move the bytes of `client` and `server` both ways, after sending the `first` bytes that were read ahead to the server.
/// Returns when both sides have ended or a limit has.
pub fn run(ctx: &Context, client: UnixStream, server: TcpStream, first: &[u8]) -> Outcome {
    let Ok(mut ends) = split(ctx, &client, &server) else {
        return Outcome { sent: 0, received: 0, closed: Some("the connection could not be set up".to_string()) };
    };
    let shared = Shared { ctx, start: Instant::now(), last_ms: AtomicU64::new(0), sent: AtomicU64::new(0), received: AtomicU64::new(0), closed: Mutex::new(None), over: AtomicBool::new(false), client, server };
    if shared.pass(first, &mut ends.server_write, true) {
        std::thread::scope(|scope| {
            let up = std::thread::Builder::new().spawn_scoped(scope, || {
                shared.pump(&mut ends.client_read, &mut ends.server_write, true, &|| {
                    let _ = shared.server.shutdown(Shutdown::Write);
                })
            });
            match up {
                Ok(_) => shared.pump(&mut ends.server_read, &mut ends.client_write, false, &|| {
                    let _ = shared.client.shutdown(Shutdown::Write);
                }),
                Err(_) => shared.finish(Some("the connection could not be set up")),
            }
        });
    }
    shared.finish(None);
    let closed = shared.closed.lock().unwrap_or_else(|e| e.into_inner()).clone();
    Outcome { sent: shared.sent.load(Ordering::Relaxed), received: shared.received.load(Ordering::Relaxed), closed }
}
