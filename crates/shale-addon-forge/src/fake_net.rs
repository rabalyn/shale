//! The pretend host of the tests (FRG-109, DEV-130): a [`Net`] that answers `http/request` from the pretend GitHub, counts the requests, records the notices and the waits
//! (it never waits), and can hold every request at a gate to count how many are on their way at once.

use crate::fake_server::FakeGithub;
use crate::net::Net;
use base64::Engine as _;
use serde_json::Value;
use shale_addon_sdk::testing::KeptAnswers;
use shale_source_protocol::framing::RpcError;
use shale_source_protocol::{HttpChunk, HttpRead, HttpRequest, HttpResponse, ProposeStatus, VaultPropose, VaultProposed, MAX_READ_CHUNK};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The longest a held request waits for the gate to open: a hang guard, never a timing.
const GATE_GUARD: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct FakeNet {
    server: Mutex<FakeGithub>,
    notices: Mutex<Vec<(String, Value)>>,
    waits: Mutex<Vec<Duration>>,
    held: Mutex<bool>,
    opened: Condvar,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
    proposals: Mutex<Vec<VaultPropose>>,
    refuse_proposals: Mutex<bool>,
    kept: Mutex<KeptAnswers>,
    reads: Mutex<Vec<u64>>,
    no_large: Mutex<bool>,
}

impl FakeNet {
    pub fn new() -> Arc<FakeNet> {
        Arc::new(FakeNet::default())
    }

    /// The pretend server, to set up and to look at.
    pub fn server<R>(&self, f: impl FnOnce(&mut FakeGithub) -> R) -> R {
        f(&mut lock(&self.server))
    }

    /// `METHOD path?query` of every request so far.
    pub fn requests(&self) -> Vec<String> {
        self.server(|s| s.requests.clone())
    }

    pub fn count(&self) -> usize {
        self.server(|s| s.requests.len())
    }

    pub fn notices(&self) -> Vec<(String, Value)> {
        lock(&self.notices).clone()
    }

    pub fn waits(&self) -> Vec<Duration> {
        lock(&self.waits).clone()
    }

    /// The host has no `http-read`: a body over 512 KiB is its error.
    pub fn without_large_answers(&self) {
        *lock(&self.no_large) = true;
    }

    /// The offset of every `http/read` so far.
    pub fn reads(&self) -> Vec<u64> {
        lock(&self.reads).clone()
    }

    /// The notes proposed with `vault/propose` so far, in order.
    pub fn proposals(&self) -> Vec<VaultPropose> {
        lock(&self.proposals).clone()
    }

    /// The host takes no more proposals: it answers them with an error.
    pub fn refuse_proposals(&self) {
        *lock(&self.refuse_proposals) = true;
    }

    /// Every request waits at the gate until [`FakeNet::open_gate`].
    pub fn close_gate(&self) {
        *lock(&self.held) = true;
    }

    pub fn open_gate(&self) {
        *lock(&self.held) = false;
        self.opened.notify_all();
    }

    /// How many requests are being answered now, and the most there were at once.
    pub fn in_flight(&self) -> usize {
        self.in_flight.load(Ordering::SeqCst)
    }

    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight.load(Ordering::SeqCst)
    }
}

impl Net for FakeNet {
    fn http(&self, request: &HttpRequest) -> Result<HttpResponse, RpcError> {
        let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_in_flight.fetch_max(now, Ordering::SeqCst);
        {
            let end = Instant::now() + GATE_GUARD;
            let mut held = lock(&self.held);
            while *held {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                held = self.opened.wait_timeout(held, left).map(|(h, _)| h).unwrap_or_else(|e| e.into_inner().0);
            }
        }
        let answer = self.server(|s| s.respond(request));
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        let answer = answer?;
        if base64::engine::general_purpose::STANDARD.decode(answer.body_base64.as_bytes()).is_ok_and(|body| body.len() <= MAX_READ_CHUNK) {
            return Ok(answer);
        }
        if *lock(&self.no_large) {
            return Err(RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, format!("the answer is bigger than {MAX_READ_CHUNK} bytes")));
        }
        Ok(lock(&self.kept).keep(answer))
    }

    fn read(&self, read: &HttpRead) -> Result<HttpChunk, RpcError> {
        lock(&self.reads).push(read.offset);
        lock(&self.kept).read(read)
    }

    fn notify(&self, method: &str, params: Value) {
        lock(&self.notices).push((method.to_string(), params));
    }

    fn propose(&self, proposal: &VaultPropose) -> Result<VaultProposed, RpcError> {
        if *lock(&self.refuse_proposals) {
            return Err(RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, "the write was not allowed"));
        }
        lock(&self.proposals).push(proposal.clone());
        Ok(VaultProposed { status: ProposeStatus::Queued, conflicts: 0, files_skipped: 0 })
    }

    fn wait(&self, duration: Duration) {
        lock(&self.waits).push(duration);
    }
}
