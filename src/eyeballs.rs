//! One way to connect to a list of checked addresses (SEC-099, RFC 8305 "Happy Eyeballs" version 2, section 5): the
//! addresses are tried with the families interleaved, a new attempt starts 250 ms after the previous one while the earlier
//! ones keep running (at once when one failed), and the first to connect wins. A dead IPv6 route no longer costs the whole
//! connect timeout before the working IPv4 address is tried. Only the given addresses are connected to: they were
//! resolved and checked before (SEC-066, SEC-073), and nothing here looks anything up.

use std::io;
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long an attempt runs alone before the next address is tried as well (RFC 8305 section 5, "Connection Attempt
/// Delay").
pub const ATTEMPT_DELAY: Duration = Duration::from_millis(250);

/// `addrs` with the address families alternating, the family of the first address first, and the order within a family
/// kept (RFC 8305 section 4).
pub fn interleave(addrs: &[IpAddr]) -> Vec<IpAddr> {
    let Some(first) = addrs.first() else { return Vec::new() };
    let (same, other): (Vec<IpAddr>, Vec<IpAddr>) = addrs.iter().partition(|a| a.is_ipv4() == first.is_ipv4());
    let mut out = Vec::with_capacity(addrs.len());
    let (mut same, mut other) = (same.into_iter(), other.into_iter());
    loop {
        match (same.next(), other.next()) {
            (None, None) => return out,
            (a, b) => out.extend(a.into_iter().chain(b)),
        }
    }
}

/// Connect to the first of `addrs` (at `port`) that answers, within `total` for all attempts together, and to no other
/// address.
pub fn connect(addrs: &[IpAddr], port: u16, total: Duration) -> io::Result<TcpStream> {
    let connector: Arc<Connector<TcpStream>> = Arc::new(|addr, timeout| TcpStream::connect_timeout(&addr, timeout));
    connect_with(addrs, port, total, ATTEMPT_DELAY, connector)
}

/// How one address is connected to, within a time: `TcpStream::connect_timeout`, or a pretend in a test.
type Connector<T> = dyn Fn(SocketAddr, Duration) -> io::Result<T> + Send + Sync;

/// [`connect`] with the connector and the attempt delay given. An attempt still running when another one wins ends at its
/// own time limit and drops what it made.
fn connect_with<T: Send + 'static>(addrs: &[IpAddr], port: u16, total: Duration, delay: Duration, connector: Arc<Connector<T>>) -> io::Result<T> {
    let order = interleave(addrs);
    if order.is_empty() {
        return Err(io::Error::new(io::ErrorKind::AddrNotAvailable, "no address"));
    }
    let deadline = Instant::now() + total;
    let (tx, rx) = mpsc::channel::<io::Result<T>>();
    let mut next = 0;
    let mut running = 0usize;
    let mut last: Option<io::Error> = None;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(timed_out(running));
        }
        if next < order.len() {
            let (tx, connector, addr) = (tx.clone(), connector.clone(), SocketAddr::new(order[next], port));
            std::thread::spawn(move || {
                let _ = tx.send(connector(addr, left));
            });
            next += 1;
            running += 1;
        }
        let start_next_at = if next < order.len() { Instant::now() + delay } else { deadline }.min(deadline);
        loop {
            match rx.recv_timeout(start_next_at.saturating_duration_since(Instant::now())) {
                Ok(Ok(stream)) => return Ok(stream),
                Ok(Err(e)) => {
                    running -= 1;
                    last = Some(e);
                    if next < order.len() {
                        break;
                    }
                    if running == 0 {
                        return Err(last.take().expect("set above"));
                    }
                }
                Err(_) => {
                    if next < order.len() && Instant::now() < deadline {
                        break;
                    }
                    if Instant::now() >= deadline {
                        return Err(timed_out(running));
                    }
                }
            }
        }
    }
}

fn timed_out(running: usize) -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, format!("no address answered in time ({running} still trying)"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    const V6A: &str = "2001:db8::1";
    const V6B: &str = "2001:db8::2";
    const V4A: &str = "192.0.2.1";
    const V4B: &str = "192.0.2.2";
    /// Long enough that no test reaches it; a test that did not start the next attempt would wait for it.
    const NEVER: Duration = Duration::from_secs(3600);

    fn ips(list: &[&str]) -> Vec<IpAddr> {
        list.iter().map(|s| s.parse().unwrap()).collect()
    }

    /// A connector that answers per address (`Ok(name)` connects, `Err` fails, a missing address never answers until the
    /// test ends) and records which addresses it was asked for, in order.
    struct Pretend {
        asked: Mutex<Vec<SocketAddr>>,
        answers: Vec<(IpAddr, Option<io::ErrorKind>)>,
        /// Dropped at the end of the test: the attempts that never answer then return.
        release: Mutex<mpsc::Receiver<()>>,
    }

    fn pretend(answers: &[(&str, Option<io::ErrorKind>)]) -> (Arc<Pretend>, mpsc::Sender<()>) {
        let (hold, release) = mpsc::channel();
        let answers = answers.iter().map(|(a, k)| (a.parse().unwrap(), *k)).collect();
        (Arc::new(Pretend { asked: Mutex::new(Vec::new()), answers, release: Mutex::new(release) }), hold)
    }

    fn connector(p: &Arc<Pretend>) -> Arc<Connector<SocketAddr>> {
        let p = p.clone();
        Arc::new(move |addr, _| {
            p.asked.lock().unwrap().push(addr);
            match p.answers.iter().find(|(a, _)| *a == addr.ip()) {
                Some((_, None)) => Ok(addr),
                Some((_, Some(kind))) => Err(io::Error::new(*kind, "pretend")),
                None => {
                    let _ = p.release.lock().unwrap().recv();
                    Err(io::Error::new(io::ErrorKind::TimedOut, "pretend hang"))
                }
            }
        })
    }

    // spec: SEC-099
    #[test]
    fn sec_099_the_families_alternate_and_the_first_family_stays_first() {
        assert_eq!(interleave(&ips(&[V6A, V6B, V4A, V4B])), ips(&[V6A, V4A, V6B, V4B]));
        assert_eq!(interleave(&ips(&[V4A, V6A, V6B])), ips(&[V4A, V6A, V6B]));
        assert_eq!(interleave(&ips(&[V6A, V6B])), ips(&[V6A, V6B]));
        assert_eq!(interleave(&ips(&[V4A, V4B, V6A])), ips(&[V4A, V6A, V4B]));
        assert!(interleave(&[]).is_empty());
    }

    // spec: SEC-099
    #[test]
    fn sec_099_an_address_that_never_answers_does_not_hold_back_the_next_one() {
        let (p, _hold) = pretend(&[(V4A, None)]);
        let got = connect_with(&ips(&[V6A, V4A]), 443, NEVER, Duration::from_millis(1), connector(&p)).unwrap();
        assert_eq!(got, SocketAddr::new(V4A.parse().unwrap(), 443));
        assert_eq!(p.asked.lock().unwrap().len(), 2);
    }

    // spec: SEC-099
    #[test]
    fn sec_099_a_refused_address_starts_the_next_attempt_at_once() {
        let (p, _hold) = pretend(&[(V6A, Some(io::ErrorKind::ConnectionRefused)), (V4A, None)]);
        // the delay is an hour: only the failure of the first attempt can have started the second
        let got = connect_with(&ips(&[V6A, V4A]), 80, NEVER, NEVER, connector(&p)).unwrap();
        assert_eq!(got.ip(), V4A.parse::<IpAddr>().unwrap());
        assert_eq!(*p.asked.lock().unwrap(), vec![SocketAddr::new(V6A.parse().unwrap(), 80), SocketAddr::new(V4A.parse().unwrap(), 80)]);
    }

    // spec: SEC-099
    #[test]
    fn sec_099_the_attempts_follow_the_interleaved_order_and_stop_at_the_first_success() {
        let (p, _hold) = pretend(&[(V6A, Some(io::ErrorKind::ConnectionRefused)), (V4A, Some(io::ErrorKind::ConnectionRefused)), (V6B, None), (V4B, None)]);
        let got = connect_with(&ips(&[V6A, V6B, V4A, V4B]), 25, NEVER, NEVER, connector(&p)).unwrap();
        assert_eq!(got.ip(), V6B.parse::<IpAddr>().unwrap());
        assert_eq!(*p.asked.lock().unwrap(), ips(&[V6A, V4A, V6B]).into_iter().map(|ip| SocketAddr::new(ip, 25)).collect::<Vec<_>>());
    }

    // spec: SEC-099
    #[test]
    fn sec_099_when_every_address_fails_the_error_is_the_last_one() {
        let (p, _hold) = pretend(&[(V6A, Some(io::ErrorKind::NetworkUnreachable)), (V4A, Some(io::ErrorKind::ConnectionRefused))]);
        let err = connect_with(&ips(&[V6A, V4A]), 80, NEVER, NEVER, connector(&p)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::ConnectionRefused);
        assert_eq!(p.asked.lock().unwrap().len(), 2);
    }

    // spec: SEC-099
    #[test]
    fn sec_099_addresses_that_never_answer_end_as_timed_out_within_the_total() {
        let (p, _hold) = pretend(&[]);
        let err = connect_with(&ips(&[V6A, V4A]), 80, Duration::from_millis(100), Duration::from_millis(1), connector(&p)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert_eq!(p.asked.lock().unwrap().len(), 2);
    }

    // spec: SEC-099
    #[test]
    fn sec_099_only_the_given_addresses_and_the_given_port_are_tried() {
        let given = ips(&[V6A, V4A, V4B]);
        let (p, _hold) = pretend(&[(V6A, Some(io::ErrorKind::ConnectionRefused)), (V4A, Some(io::ErrorKind::ConnectionRefused)), (V4B, Some(io::ErrorKind::ConnectionRefused))]);
        let _ = connect_with(&given, 8443, NEVER, NEVER, connector(&p));
        let asked = p.asked.lock().unwrap();
        assert_eq!(asked.len(), given.len());
        assert!(asked.iter().all(|a| a.port() == 8443 && given.contains(&a.ip())));
        let (p, _hold) = pretend(&[]);
        assert_eq!(connect_with(&[], 80, NEVER, NEVER, connector(&p)).unwrap_err().kind(), io::ErrorKind::AddrNotAvailable);
        assert!(p.asked.lock().unwrap().is_empty());
    }

    // spec: SEC-099
    #[test]
    fn sec_099_the_real_connect_reaches_a_listener() {
        let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stream = connect(&[std::net::Ipv4Addr::LOCALHOST.into()], port, Duration::from_secs(10)).unwrap();
        assert_eq!(stream.peer_addr().unwrap().port(), port);
    }
}
