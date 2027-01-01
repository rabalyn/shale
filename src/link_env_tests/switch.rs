//! A proxy between the host and a server of a stack whose way can be switched while it runs: it passes every request on, refuses to, or passes
//! a writing request on and swallows the answer. It notes every request that reached the server.

use super::proxy::{answer_of, closing, request_of};
use std::io::{self, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Through,
    /// the connection ends before anything reaches the server
    Down,
    /// the server gets a writing request and nobody gets its answer
    LoseWrites,
    /// the proxy itself ends
    Over,
}

struct State {
    way: Mutex<Way>,
    /// method and path of the requests that reached the server
    reached: Mutex<Vec<String>>,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) struct Switch {
    port: u16,
    state: Arc<State>,
}

impl Switch {
    pub(super) fn start(upstream: &'static str) -> Switch {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the proxy");
        let port = listener.local_addr().expect("the address of the proxy").port();
        let state = Arc::new(State { way: Mutex::new(Way::Through), reached: Mutex::default() });
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            for client in listener.incoming().flatten() {
                let way = *lock(&shared.way);
                if way == Way::Over {
                    break;
                }
                let state = Arc::clone(&shared);
                // (a connection that breaks is the business of the two ends)
                std::thread::spawn(move || pass(client, upstream, way, &state).ok());
            }
        });
        Switch { port, state }
    }

    pub(super) fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub(super) fn set(&self, way: Way) {
        *lock(&self.state.way) = way;
    }

    /// The requests that reached the server since the last call.
    pub(super) fn take(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.state.reached))
    }
}

impl Drop for Switch {
    fn drop(&mut self) {
        self.set(Way::Over);
        // (wakes the loop, which then ends)
        // pattern-ok: only wakes the waiting accept; when nobody listens any more there is nothing to wake
        TcpStream::connect(("127.0.0.1", self.port)).ok();
    }
}

fn pass(mut client: TcpStream, upstream: &str, way: Way, state: &State) -> io::Result<()> {
    let (request, body) = request_of(&mut client)?;
    if way == Way::Down {
        return Ok(());
    }
    let line = request.lines().next().unwrap_or_default();
    let named: Vec<&str> = line.split(' ').take(2).collect();
    lock(&state.reached).push(named.join(" "));
    let (answer, rest) = answer_of(upstream, &request, &body)?;
    if way == Way::LoseWrites && !line.starts_with("GET ") {
        return Ok(());
    }
    client.write_all(closing(&answer, &[]).as_bytes())?;
    client.write_all(&rest)
}
