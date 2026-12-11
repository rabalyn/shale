//! A recording proxy for the env tests (EXT-142, #1196): a TCP forwarder in the test process that sits between the add-on and the XWiki of `tests/xwiki-env/`
//! and keeps every request line it forwards, so a test can say which requests the add-on sent, not only what the server holds afterwards. It reads no
//! log of the container (Tomcat's access log is not switched on in the image), needs no extra container and no port but one the system hands out, and
//! behaves the same under podman and Docker.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// The methods whose lines are taken for the start of a request.
const METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE", "OPTIONS"];

/// A proxy that forwards to `127.0.0.1:<upstream>` and records the requests. It stops when it is dropped.
pub(crate) struct Recorder {
    addr: SocketAddr,
    /// what each connection sent to the server, in the order of the connections
    seen: Arc<Mutex<Vec<Vec<u8>>>>,
    stop: Arc<AtomicBool>,
    accept: Option<JoinHandle<()>>,
}

impl Recorder {
    /// Starts the proxy on a port the system hands out, forwarding to the XWiki at `upstream`.
    pub(crate) fn start(upstream: u16) -> Recorder {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("the recorder binds a free port");
        let addr = listener.local_addr().unwrap();
        let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (seen_in, stop_in) = (seen.clone(), stop.clone());
        let accept = std::thread::spawn(move || {
            for client in listener.incoming() {
                if stop_in.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(client) = client else { continue };
                let Ok(server) = TcpStream::connect(("127.0.0.1", upstream)) else { continue };
                let index = {
                    let mut all = seen_in.lock().unwrap_or_else(|e| e.into_inner());
                    all.push(Vec::new());
                    all.len() - 1
                };
                forward(client, server, seen_in.clone(), index);
            }
        });
        Recorder { addr, seen, stop, accept: Some(accept) }
    }

    /// The port to put into the URL of the server.
    pub(crate) fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Every request forwarded so far as (method, target), in the order the connections were made and in the order of each connection. A line of a request body
    /// that looks like a request line is counted too, which can only make a "nothing was sent" check stricter.
    pub(crate) fn requests(&self) -> Vec<(String, String)> {
        let all = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        all.iter()
            .flat_map(|bytes| String::from_utf8_lossy(bytes).lines().filter_map(request_line).collect::<Vec<_>>())
            .collect()
    }
}

/// `METHOD target HTTP/1.x` as (method, target).
fn request_line(line: &str) -> Option<(String, String)> {
    let mut parts = line.trim_end_matches('\r').split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    (METHODS.contains(&method) && version.starts_with("HTTP/") && parts.next().is_none()).then(|| (method.to_string(), target.to_string()))
}

/// Copies both ways between `client` and `server` on threads of their own; what the client sends is recorded in `seen[index]` before it is passed on, so the
/// request is on record before the server can answer it.
fn forward(client: TcpStream, server: TcpStream, seen: Arc<Mutex<Vec<Vec<u8>>>>, index: usize) {
    let (Ok(mut from_client), Ok(mut to_client)) = (client.try_clone(), client.try_clone()) else { return };
    let (Ok(mut to_server), Ok(mut from_server)) = (server.try_clone(), server.try_clone()) else { return };
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = from_client.read(&mut buf) {
            if n == 0 {
                break;
            }
            seen.lock().unwrap_or_else(|e| e.into_inner())[index].extend_from_slice(&buf[..n]);
            if to_server.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = to_server.shutdown(Shutdown::Write);
    });
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut from_server, &mut to_client);
        let _ = to_client.shutdown(Shutdown::Write);
    });
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // wakes the accept loop, which sees the flag
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-142
    #[test]
    fn ext_142_the_recorder_forwards_a_request_unchanged_and_lists_its_request_line() {
        let upstream = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let upstream_port = upstream.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut conn, _) = upstream.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 256];
            while !got.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = conn.read(&mut buf).unwrap();
                assert!(n > 0, "the request ended early");
                got.extend_from_slice(&buf[..n]);
            }
            conn.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").unwrap();
            got
        });
        let recorder = Recorder::start(upstream_port);
        let mut client = TcpStream::connect(("127.0.0.1", recorder.port())).unwrap();
        client.write_all(b"DELETE /rest/wikis/xwiki/spaces/S/pages/P HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).unwrap();
        assert!(answer.starts_with("HTTP/1.1 204"), "{answer}");
        assert_eq!(server.join().unwrap(), b"DELETE /rest/wikis/xwiki/spaces/S/pages/P HTTP/1.1\r\nHost: x\r\n\r\n", "the server got the bytes as they were sent");
        assert_eq!(recorder.requests(), [("DELETE".to_string(), "/rest/wikis/xwiki/spaces/S/pages/P".to_string())]);
    }

    // spec: EXT-142
    #[test]
    fn ext_142_a_line_that_is_no_request_line_is_not_taken_for_one() {
        assert_eq!(request_line("PUT /a HTTP/1.1\r"), Some(("PUT".to_string(), "/a".to_string())));
        for line in ["Host: x", "PUT /a", "put /a HTTP/1.1", "DELETE /a b HTTP/1.1", ""] {
            assert_eq!(request_line(line), None, "{line:?}");
        }
    }
}
