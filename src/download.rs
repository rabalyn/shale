//! Downloading a file with `curl` (the way the CalDAV client does its HTTP): no `.curlrc`, a size
//! limit, a timeout, and a flag that stops it. Shared by the TeX Live install (TEX-002), the git installer, the Typst
//! packages and the update check (UPD-003); all run it in a background job.
//!
//! `curl` follows no redirect itself (`--max-redirs 0`, SEC-066): the redirect core (`http_redirect::follow`) reads each
//! `Location`, resolves and checks the next host (the connection broker connects to a public address, SEC-071) and lets only https follow, so a release asset or
//! a TeX mirror (hosts nobody can list in advance) is reached, and an address on this computer or its network is not.

use crate::grant::Grant;
use crate::http_curl::{self, BytesResponse};
use crate::http_redirect::{self, Hop, HttpError, Plan, Sent};
use crate::netguard;
use crate::pdf::tex::proc::{self, Ending};
use crate::sandbox::Target;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// One download.
pub struct Request<'a> {
    pub url: &'a str,
    /// The most bytes curl accepts.
    pub max_bytes: u64,
    /// How long the whole download may take, all redirects together.
    pub timeout: Duration,
    /// `http://` is accepted for `url` (a pretend server in a test); otherwise only `https://`.
    /// A redirect may only lead to https either way.
    pub allow_http: bool,
    /// Request headers (`Accept: …`), never secrets: they are command line arguments.
    pub headers: &'a [&'a str],
}

/// The curl protocol list for a hop to `url`: https, and http too when the request allows it and the address is http.
fn protos(r: &Request, url: &str) -> &'static str {
    if r.allow_http && url.starts_with("http://") {
        "=http,https"
    } else {
        "=https"
    }
}

/// What curl prints after the answer of one hop: the status and the address of its `Location`.
const MARK: &str = "shale-hop ";

/// The curl command of one hop that writes the file `to` (without the arguments that name the file and the address). Confined
/// (SEC-060): the system and the certificates to read, no home, the folder of `to` to write in. Where there is a connection broker
/// (SEC-071) curl has no network and goes through the broker's endpoint, which resolves and checks the hop's host (public addresses
/// only for a stranger); where there is no broker (Windows) there is no network and the error says so. Keep the command until curl ended.
fn command(r: &Request, hop: &Hop, to: &Path, left: Duration) -> Result<Command, String> {
    let fetch = crate::sandbox::curl::Fetch { url: hop.url, output_dir: to.parent(), timeout: left, max_bytes: Some(r.max_bytes), read_also: &[] };
    let (mut c, endpoint) = crate::sandbox::curl::confined_curl(&fetch, hop.pin.target, "download")?;
    c.args(["-q", "-sS", "-g", "-f", "--path-as-is", "--max-redirs", "0", "--proto", protos(r, hop.url), "--proto-redir", protos(r, hop.url), "--connect-timeout", "20", "--max-filesize"]).arg(r.max_bytes.to_string());
    c.args(crate::sandbox::curl::proxy_args(&endpoint));
    c.arg("-w").arg(format!("\n{MARK}%{{http_code}} %{{redirect_url}}\n"));
    for h in r.headers {
        c.arg("-H").arg(h);
    }
    Ok(c)
}

/// Who may be reached: a server of this computer or its network that the person named (a local mirror) is its own, with
/// no other host allowed; any other address may lead to hosts nobody can list in advance (a mirror, the host of a release
/// asset), public ones only, with no login (SEC-050, SEC-066).
fn grant_for(url: &str) -> Grant {
    let Ok(origin) = http_curl::check_url(url) else { return Grant::any() };
    let ips = netguard::own_addresses(&origin.host, origin.port, &netguard::system_resolve).unwrap_or_default();
    if !ips.is_empty() && netguard::most_internal(&ips).is_ok_and(|kind| kind != Target::Public) {
        if let Ok(own) = Grant::new().own_url(url) {
            return own;
        }
    }
    Grant::any()
}

/// One request of the download: curl writes the answer to `to` and says the status and where it leads.
fn fetch_hop(cancel: &AtomicBool, r: &Request, hop: &Hop, to: &Path, started: Instant) -> Result<Sent, String> {
    if hop.url != r.url && !r.allow_http && !hop.url.starts_with("https://") {
        return Err(format!("the server sent the download on to {}, which is not an https address", hop.url));
    }
    let left = r.timeout.checked_sub(started.elapsed()).filter(|d| !d.is_zero()).ok_or("the download took too long and was stopped")?;
    let mut c = command(r, hop, to, left)?;
    c.arg("-o").arg(to).arg(hop.url);
    let run = proc::run(c, left, Some(cancel), |_| {}).map_err(|e| format!("could not run curl ({e}) — is curl installed?"))?;
    match run.ending {
        Ending::Cancelled => Err("cancelled".into()),
        Ending::TimedOut => Err("the download took too long and was stopped".into()),
        Ending::Exited(Some(0)) => {
            let line = run.tail.iter().rev().map(|l| l.trim()).find_map(|l| l.strip_prefix(MARK)).unwrap_or("");
            let (code, location) = line.split_once(' ').unwrap_or((line, ""));
            let status: u16 = code.trim().parse().unwrap_or(0);
            let location = Some(location.trim().to_string()).filter(|l| !l.is_empty());
            let answer = BytesResponse { status, body: Vec::new(), url: hop.url.to_string(), etag: None, content_type: None, date: None, retry_after: None, x_headers: Vec::new(), set_cookies: Vec::new() };
            Ok((answer, location))
        }
        Ending::Exited(_) => Err(format!("the download of {} failed: {}", hop.url, run.tail_text())),
    }
}

/// Download `r.url` to the file `to`; the address the file came from (after the redirects) is given back. The error
/// says in words what went wrong ("cancelled" when `cancel` was set).
pub fn fetch_to_file(cancel: &AtomicBool, r: &Request, to: &Path) -> Result<String, String> {
    if crate::limits::url_has_glob(r.url) {
        return Err("the address contains [ ] { } characters".into());
    }
    let grant = grant_for(r.url);
    let plan = Plan { method: "GET", url: r.url, body: "", upload: None, grant: &grant, follow: true };
    let started = Instant::now();
    let mut send = |hop: &Hop| -> Result<Sent, HttpError> { Ok(fetch_hop(cancel, r, hop, to, started)?) };
    let (answer, _) = http_redirect::follow(&plan, &http_redirect::SYSTEM, &mut send)?;
    if (200..300).contains(&answer.status) {
        Ok(answer.url)
    } else {
        Err(format!("the download of {} failed: the server answered {}", answer.url, answer.status))
    }
}

/// Download `r.url` to the file `to`. The error says in words what went wrong ("cancelled" when `cancel` was set).
pub fn to_file(cancel: &AtomicBool, r: &Request, to: &Path) -> Result<(), String> {
    fetch_to_file(cancel, r, to).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req<'a>(url: &'a str, allow_http: bool) -> Request<'a> {
        Request { url, max_bytes: 10, timeout: Duration::from_secs(5), allow_http, headers: &[] }
    }

    // spec: UPD-003, UPD-021, SEC-066
    #[test]
    fn http_is_accepted_only_when_the_request_allows_it_and_redirects_only_lead_to_https() {
        for (url, allow, expected) in [("https://example.org/a", false, "=https"), ("https://example.org/a", true, "=https"), ("http://127.0.0.1:1/a", false, "=https"), ("http://127.0.0.1:1/a", true, "=http,https")] {
            assert_eq!(protos(&req(url, allow), url), expected, "{url} {allow}");
        }
        let pin = http_redirect::Pin { target: Target::Public };
        let hop = Hop { method: "GET", url: "https://example.org/a", body: "", upload: None, credentials: false, pin: &pin };
        // where there is no broker (Windows, #1250) there is no network and no command (SEC-067)
        let args: Vec<String> = match command(&req("https://example.org/a", false), &hop, Path::new("out"), Duration::from_secs(5)) {
            Ok(c) => c.get_args().map(|a| a.to_string_lossy().into_owned()).collect(),
            Err(why) => {
                assert!(!crate::sandbox::BROKERED, "{why}");
                assert_eq!(why, crate::program::NO_BROKER);
                return;
            }
        };
        assert!(args.windows(2).any(|w| w == ["--proto-redir", "=https"]) && args.contains(&"-q".to_string()), "{args:?}");
        // curl follows nothing itself (SEC-066), and it is given the broker's socket and never an address (SEC-071)
        assert!(args.windows(2).any(|w| w == ["--max-redirs", "0"]) && !args.contains(&"-L".to_string()), "{args:?}");
        assert!(!args.contains(&"--resolve".to_string()) && args.iter().any(|a| a.starts_with("socks5h://localhost/")), "{args:?}");
    }

    // spec: UPD-003, UPD-021
    #[test]
    fn a_refused_http_address_fails_in_words_and_writes_nothing() {
        let dir = test_dir::TestDir::new("download");
        let to = dir.join("out");
        let e = to_file(&AtomicBool::new(false), &req("http://127.0.0.1:9/a", false), &to).unwrap_err();
        assert!(e.contains("failed") || e.contains("curl") || e.contains(crate::program::NO_BROKER), "{e}");
        assert!(!to.exists());
    }

    // spec: SEC-067
    #[cfg(windows)]
    #[test]
    fn sec_067_a_download_on_windows_has_no_network_and_says_why() {
        let dir = test_dir::TestDir::new("download-nobroker");
        let e = to_file(&AtomicBool::new(false), &req("http://127.0.0.1:9/a", true), &dir.join("out")).unwrap_err();
        assert!(e.contains(crate::program::NO_BROKER), "{e}");
    }

    // spec: UPD-021
    #[cfg(unix)]
    #[test]
    fn a_file_bigger_than_the_size_limit_is_refused_and_a_silent_server_ends_at_the_timeout() {
        use std::io::Write;
        // a server that announces 100 bytes and sends them
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/a", listener.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (mut s, _) = crate::test_net::accept(&listener).unwrap();
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{}", "x".repeat(100)).as_bytes());
        });
        let dir = test_dir::TestDir::new("download-s");
        let to = dir.join("out");
        let e = to_file(&AtomicBool::new(false), &req(&url, true), &to).unwrap_err();
        assert!(e.contains("failed"), "{e}");
        server.join().unwrap();
        // a server that accepts and then says nothing: the timeout stops the download
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/a", listener.local_addr().unwrap().port());
        let held = std::thread::spawn(move || crate::test_net::accept(&listener).map(|(s, _)| s));
        let e = to_file(&AtomicBool::new(false), &Request { timeout: Duration::from_millis(500), ..req(&url, true) }, &to).unwrap_err();
        assert!(e.contains("took too long"), "{e}");
        drop(held);
    }

    // spec: UPD-003, UPD-021
    #[cfg(unix)]
    #[test]
    fn a_cancel_flag_stops_a_download_that_gets_no_answer() {
        use std::sync::Arc;
        // a server that accepts and then says nothing
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}/a", listener.local_addr().unwrap().port());
        let (accepted, was_accepted) = std::sync::mpsc::channel();
        let held = std::thread::spawn(move || {
            let s = crate::test_net::accept(&listener).map(|(s, _)| s);
            let _ = accepted.send(());
            s
        });
        let dir = test_dir::TestDir::new("download-c");
        let to = dir.join("out");
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            // the server has the connection and says nothing: now the user cancels
            if was_accepted.recv().is_ok() {
                flag.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        });
        let e = to_file(&cancel, &Request { timeout: Duration::from_secs(60), ..req(&url, true) }, &to).unwrap_err();
        assert_eq!(e, "cancelled");
        drop(held);
    }
}
