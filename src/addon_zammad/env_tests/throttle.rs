// spec: EXT-109
//! A small proxy in front of the stack that answers the first `refuse` requests with `429` (and `Retry-After` when given) and forwards
//! the rest, one request per connection (ZAM-006). The account's address points at it, so the requests of the add-on, which the host
//! sends, meet it.

use super::PORT;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub(super) struct Throttle {
    pub(super) port: u16,
    pub(super) refused: Arc<AtomicUsize>,
    pub(super) forwarded: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Throttle {
    pub(super) fn start(refuse: usize, retry_after: Option<&'static str>) -> Throttle {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (refused, forwarded, stop) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicBool::new(false)));
        let (r, f, s) = (refused.clone(), forwarded.clone(), stop.clone());
        std::thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((conn, _)) => {
                        let (r, f) = (r.clone(), f.clone());
                        std::thread::spawn(move || Throttle::serve(conn, refuse, retry_after, &r, &f));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Throttle { port, refused, forwarded, stop }
    }

    pub(super) fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn serve(mut conn: TcpStream, refuse: usize, retry_after: Option<&str>, refused: &AtomicUsize, forwarded: &AtomicUsize) {
        conn.set_nonblocking(false).unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 4096];
        while !head.windows(4).any(|w| w == b"\r\n\r\n") {
            match conn.read(&mut buf) {
                Ok(0) | Err(_) => return,
                Ok(n) => head.extend_from_slice(&buf[..n]),
            }
        }
        if refused.load(Ordering::SeqCst) < refuse {
            refused.fetch_add(1, Ordering::SeqCst);
            let extra = retry_after.map(|s| format!("Retry-After: {s}\r\n")).unwrap_or_default();
            let _ = conn.write_all(format!("HTTP/1.1 429 Too Many Requests\r\n{extra}Content-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            return;
        }
        forwarded.fetch_add(1, Ordering::SeqCst);
        // the request again, asking the server to close the connection when it has answered
        let text = String::from_utf8_lossy(&head).into_owned();
        let mut request: Vec<&str> = text.split("\r\n").filter(|l| !l.to_ascii_lowercase().starts_with("connection:")).collect();
        let at = request.iter().position(|l| l.is_empty()).unwrap_or(request.len());
        request.insert(at, "Connection: close");
        let Ok(mut upstream) = TcpStream::connect(("127.0.0.1", PORT)) else { return };
        if upstream.write_all(request.join("\r\n").as_bytes()).is_err() {
            return;
        }
        let _ = std::io::copy(&mut upstream, &mut conn);
    }
}

impl Drop for Throttle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}
