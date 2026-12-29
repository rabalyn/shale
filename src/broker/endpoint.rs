//! The endpoint of one sandbox run (SEC-072, ADR-0065 section 5.1 and 5.2): a Unix socket `broker.sock` in a private
//! folder (0700) made for this run, never an abstract socket and never TCP. The accept loop serves at most
//! `Limits::max_connections` connections at once; one more is answered with SOCKS reply 5 and logged. Dropping the
//! endpoint stops accepting, ends every connection and removes the folder.

use super::session::{self, Context, Settings};
use super::BrokerSpec;
use super::{UnixListener, UnixStream};
use crate::fsutil;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// The socket's name in the endpoint's folder.
const SOCKET_NAME: &str = "broker.sock";

/// How long the accept loop waits before it looks again for a connection or the end.
const ACCEPT_POLL: Duration = Duration::from_millis(5);

/// What a socket path may be at most: `sun_path` holds 104 bytes on macOS and 108 on Linux and Windows, with the closing NUL.
const fn sun_path_size() -> usize {
    if cfg!(target_os = "macos") {
        104
    } else {
        108
    }
}

/// What the program's address is longer than the path the broker binds: on Windows curl and git reach the socket as the device path
/// `/\?/C:/…` (ADR-0065 amendment "Windows proven"), four bytes more than `C:\…`; elsewhere the same path.
const ADDRESS_EXTRA: usize = if cfg!(windows) { 4 } else { 0 };

/// The connections that are being served.
#[derive(Default)]
struct Live {
    active: AtomicUsize,
    next: AtomicU64,
    /// a handle of each client socket, to shut it down when the endpoint ends
    sockets: Mutex<HashMap<u64, UnixStream>>,
}

/// A place taken by a connection; freed when the connection's thread ends, however it ends.
struct Slot {
    live: Arc<Live>,
    id: u64,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.live.sockets.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.id);
        self.live.active.fetch_sub(1, Ordering::AcqRel);
    }
}

/// One endpoint: made by [`Endpoint::bind`], accepting after [`Endpoint::start_accepting`], gone when dropped.
pub struct Endpoint {
    folder: PathBuf,
    path: PathBuf,
    ctx: Arc<Context>,
    live: Arc<Live>,
    listener: Option<UnixListener>,
    accept: Option<JoinHandle<()>>,
}

/// The longest name [`unique_name`] gives (#1248: the socket path must stay short): `e`, a counter and the nanoseconds, in hex. On
/// Windows `e` and a counter of at most four digits: a socket path there starts below the person's profile folder, and a longer name
/// left no room for a user name of more than ten characters (SEC-103).
const MAX_NAME_BYTES: usize = if cfg!(windows) { 1 + 4 } else { 1 + 16 + 1 + 8 };

/// A name for the endpoint's folder, new in the run's own folder (which is fresh for each run, so no process id is needed).
fn unique_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    if cfg!(windows) {
        // the broker process makes one endpoint, in a folder that is new for its run
        return format!("e{:x}", n & 0xffff);
    }
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    format!("e{n:x}-{nanos:x}")
}

/// The longest path the run's folder may have, so that the socket path (the folder, the endpoint's folder and
/// [`SOCKET_NAME`]) fits in a socket address with its closing zero byte (#1248).
pub const fn max_dir_bytes() -> usize {
    sun_path_size() - 1 - ADDRESS_EXTRA - (1 + MAX_NAME_BYTES) - (1 + SOCKET_NAME.len())
}

impl Endpoint {
    /// Make the folder and the socket for `spec`: the folder is new and private (a folder or link that is already there is
    /// never adopted), and a path that does not fit in a socket address is an error, never cut short. Nothing is accepted
    /// yet.
    pub fn bind(spec: &BrokerSpec, settings: Settings) -> Result<Endpoint, String> {
        spec.check()?;
        let folder = spec.dir.join(unique_name());
        let path = folder.join(SOCKET_NAME);
        let size = sun_path_size();
        if path.as_os_str().len() + ADDRESS_EXTRA >= size {
            return Err(format!("the socket path {} is {} bytes long, and a socket path may have at most {}", path.display(), path.as_os_str().len(), size - 1 - ADDRESS_EXTRA));
        }
        fsutil::create_private_dir_new(&folder).map_err(|e| format!("the broker's folder could not be made: {e}"))?;
        let bound = UnixListener::bind(&path).and_then(|l| l.set_nonblocking(true).map(|()| l));
        let listener = bound.map_err(|e| {
            let _ = std::fs::remove_dir_all(&folder);
            format!("the broker's socket could not be made: {e}")
        })?;
        let mut ctx = Context::new(&spec.who, spec.grant.0.clone(), spec.proxy.clone(), spec.budget, settings);
        ctx.job.clone_from(&spec.job);
        let ctx = Arc::new(ctx);
        Ok(Endpoint { folder, path, ctx, live: Arc::new(Live::default()), listener: Some(listener), accept: None })
    }

    /// Where the program connects.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The sandbox's process: only it and the processes below it are let in. The latest call counts; until the first, every
    /// connection is refused.
    pub fn set_peer(&self, sandbox: u32) {
        self.ctx.pid.store(sandbox, Ordering::Relaxed);
    }

    /// Begin to accept connections.
    pub fn start_accepting(&mut self) -> Result<(), String> {
        let listener = self.listener.take().ok_or_else(|| "the endpoint is already accepting".to_string())?;
        let (ctx, live) = (self.ctx.clone(), self.live.clone());
        let thread = std::thread::Builder::new().name("broker-accept".into()).spawn(move || accept_loop(&listener, &ctx, &live));
        self.accept = Some(thread.map_err(|e| format!("the broker could not start: {e}"))?);
        Ok(())
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.ctx.stop.store(true, Ordering::Relaxed);
        for socket in self.live.sockets.lock().unwrap_or_else(|e| e.into_inner()).values() {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
        if let Some(thread) = self.accept.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn accept_loop(listener: &UnixListener, ctx: &Arc<Context>, live: &Arc<Live>) {
    while !ctx.stop.load(Ordering::Relaxed) {
        match listener.accept() {
            // a socket that was accepted may inherit the listener's non-blocking mode (macOS)
            Ok((client, _)) => match client.set_nonblocking(false) {
                Ok(()) => admit(ctx, live, client),
                Err(_) => drop(client),
            },
            Err(_) => std::thread::sleep(ACCEPT_POLL),
        }
    }
}

/// Serve `client` on a thread of its own when a place is free, else turn it away.
fn admit(ctx: &Arc<Context>, live: &Arc<Live>, client: UnixStream) {
    if live.active.fetch_add(1, Ordering::AcqRel) >= ctx.limits.max_connections {
        live.active.fetch_sub(1, Ordering::AcqRel);
        session::turn_away(ctx, client, "too many connections at once");
        return;
    }
    let id = live.next.fetch_add(1, Ordering::Relaxed);
    if let Ok(handle) = client.try_clone() {
        live.sockets.lock().unwrap_or_else(|e| e.into_inner()).insert(id, handle);
    }
    let slot = Slot { live: live.clone(), id };
    let ctx = ctx.clone();
    // when the thread cannot be made the closure is dropped with the slot and the client, which frees the place
    let _ = std::thread::Builder::new().name("broker-session".into()).spawn(move || {
        let _slot = slot;
        session::run(&ctx, client);
    });
}
