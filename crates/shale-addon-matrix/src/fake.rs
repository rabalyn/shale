//! The pretend servers of the crate's tests, which the host's tests use too (feature `fake`, EXT-179, the shape of caldav's and Zammad's): a homeserver on this
//! computer that answers one JSON text ([`PretendServer`]), one with the sign-in flows of the older single sign-on, `whoami` and `logout` ([`FakeHomeserver`]),
//! and a pretend browser ([`Browser`]) that does what a person does with the sign-in address.

use crate::browser::Browser as BrowserSeam;
use crate::net::BoxFuture;
use serde_json::{json, Value};
use shale_source_protocol::{ChatSecret, RedirectAnswer, RedirectGive};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// A homeserver on 127.0.0.1 that answers every request with one JSON text (`versions`), or none at all
/// (`silent`: it takes the connection and never answers). It stops when dropped.
pub struct PretendServer {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PretendServer {
    pub fn start(body: &'static str) -> PretendServer {
        Self::serve(Some(body))
    }

    pub fn silent() -> PretendServer {
        Self::serve(None)
    }

    fn serve(body: Option<&'static str>) -> PretendServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut held = Vec::new();
            while !stopped.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let Some(body) = body else {
                            held.push(stream);
                            continue;
                        };
                        std::thread::spawn(move || {
                            // the request, up to its blank line
                            let (mut seen, mut buf) = (Vec::new(), [0u8; 1024]);
                            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                                match stream.read(&mut buf) {
                                    Ok(0) | Err(_) => return,
                                    Ok(n) => seen.extend_from_slice(&buf[..n]),
                                }
                            }
                            let answer = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                            let _ = stream.write_all(answer.as_bytes());
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        PretendServer { port, stop, thread: Some(thread) }
    }

    /// The address of the homeserver, as a person would type it.
    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// An address where nothing listens.
    pub fn closed_address() -> String {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        format!("http://127.0.0.1:{port}")
    }
}

impl Drop for PretendServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub const ACCESS: &str = "FAKE-ACCESS-TOKEN-1";
pub const LOGIN_TOKEN: &str = "FAKE-LOGIN-TOKEN-1";

/// What the pretend homeserver was asked and how it is set up.
#[derive(Default)]
pub struct FakeState {
    /// The login flows it offers: with `m.login.sso`, or passwords only.
    pub password_only: AtomicBool,
    /// The logout fails (the server is "down").
    pub logout_fails: AtomicBool,
    pub revoked: AtomicBool,
    pub whoami_calls: AtomicUsize,
    /// How many requests came with the access token of the sign-in.
    pub with_token: AtomicUsize,
    /// The bodies of the logins it took (the login token is in them).
    pub logins: Mutex<Vec<Value>>,
}

/// A Matrix homeserver on 127.0.0.1 with no account service: the flows `m.login.sso` and `m.login.token`, a
/// single sign-on page that approves at once, one user, `whoami` and `logout`. It stops when dropped.
pub struct FakeHomeserver {
    port: u16,
    pub state: Arc<FakeState>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeHomeserver {
    pub fn start() -> FakeHomeserver {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (state, stop) = (Arc::new(FakeState::default()), Arc::new(AtomicBool::new(false)));
        let (served, stopped) = (state.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let served = served.clone();
                        std::thread::spawn(move || answer(stream, &served));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        FakeHomeserver { port, state, stop, thread: Some(thread) }
    }

    pub fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
}

impl Drop for FakeHomeserver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One request: read it, answer it, close.
fn answer(mut stream: TcpStream, state: &FakeState) {
    let _ = stream.set_nonblocking(false);
    let (mut seen, mut buf) = (Vec::new(), [0u8; 4096]);
    let split = loop {
        if let Some(at) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => seen.extend_from_slice(&buf[..n]),
        }
    };
    let head = String::from_utf8_lossy(&seen[..split]).into_owned();
    let length = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse::<usize>().ok())).unwrap_or(0);
    let mut body = seen[split + 4..].to_vec();
    while body.len() < length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
        }
    }
    let mut first = head.lines().next().unwrap_or("").split(' ');
    let (method, target) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let bearer = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.trim().to_string()));
    if bearer.as_deref() == Some(&format!("Bearer {ACCESS}")) {
        state.with_token.fetch_add(1, Ordering::SeqCst);
    }
    let json_reply = |status: &str, value: Value, extra: &str| format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{value}", value.to_string().len());
    let unknown = json!({ "errcode": "M_UNKNOWN_TOKEN", "error": "Unknown access token", "soft_logout": false });
    let tail = path.trim_start_matches("/_matrix/client");
    let reply = match (method, tail) {
        ("GET", "/versions") => json_reply("200 OK", json!({ "versions": ["v1.11"], "unstable_features": {} }), ""),
        ("GET", "/v3/login") if state.password_only.load(Ordering::Relaxed) => json_reply("200 OK", json!({ "flows": [{ "type": "m.login.password" }] }), ""),
        ("GET", "/v3/login") => json_reply("200 OK", json!({ "flows": [{ "type": "m.login.sso" }, { "type": "m.login.token" }] }), ""),
        ("GET", "/v3/login/sso/redirect") => {
            let redirect = matrix_sdk::reqwest::Url::parse(&format!("http://x/?{query}")).unwrap().query_pairs().find(|(k, _)| k == "redirectUrl").map(|(_, v)| v.into_owned()).unwrap_or_default();
            let sep = if redirect.contains('?') { '&' } else { '?' };
            format!("HTTP/1.1 302 Found\r\nLocation: {redirect}{sep}loginToken={LOGIN_TOKEN}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        }
        ("POST", "/v3/login") => {
            let login: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let ok = login["type"] == "m.login.token" && login["token"] == LOGIN_TOKEN;
            state.logins.lock().unwrap().push(login);
            if ok {
                json_reply("200 OK", json!({ "user_id": "@alice:fake.test", "access_token": ACCESS, "device_id": "FAKEDEVICE" }), "")
            } else {
                json_reply("403 Forbidden", json!({ "errcode": "M_FORBIDDEN", "error": "Invalid login token" }), "")
            }
        }
        ("GET", "/v3/account/whoami") => {
            state.whoami_calls.fetch_add(1, Ordering::SeqCst);
            if bearer.as_deref() == Some(&format!("Bearer {ACCESS}")) && !state.revoked.load(Ordering::SeqCst) {
                json_reply("200 OK", json!({ "user_id": "@alice:fake.test", "device_id": "FAKEDEVICE" }), "")
            } else {
                json_reply("401 Unauthorized", unknown, "")
            }
        }
        // a refusal that is no reason to try again (a 500 would be retried with a back-off)
        ("POST", "/v3/logout") if state.logout_fails.load(Ordering::Relaxed) => json_reply("403 Forbidden", json!({ "errcode": "M_FORBIDDEN", "error": "the server does not log out today" }), ""),
        ("POST", "/v3/logout") => {
            let known = bearer.as_deref() == Some(&format!("Bearer {ACCESS}")) && !state.revoked.swap(true, Ordering::SeqCst);
            if known {
                json_reply("200 OK", json!({}), "")
            } else {
                json_reply("401 Unauthorized", unknown, "")
            }
        }
        _ => json_reply("404 Not Found", json!({ "errcode": "M_UNRECOGNIZED", "error": "Unrecognized request" }), ""),
    };
    let _ = stream.write_all(reply.as_bytes());
}

/// A plain GET to an address on this computer, the way a browser makes the last step of a sign-in.
fn get_local(url: &str) -> String {
    let parsed = matrix_sdk::reqwest::Url::parse(url).unwrap();
    let port = parsed.port().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let path = format!("{}?{}", parsed.path(), parsed.query().unwrap_or(""));
    write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer
}

/// The `redirectUrl` of a single sign-on address.
pub fn redirect_of(sso_url: &str) -> String {
    let parsed = matrix_sdk::reqwest::Url::parse(sso_url).unwrap();
    parsed.query_pairs().find(|(k, _)| k == "redirectUrl").map(|(_, v)| v.into_owned()).unwrap()
}

/// What the pretend browser does with the address it is given.
#[derive(Clone, Copy)]
pub enum Browse {
    /// Sign in at the single sign-on page, after a wrong answer (wrong state, a login token of another) that must be ignored.
    Approve,
    /// The person says no.
    Deny,
    /// Nothing: the person never comes back.
    Nothing,
}

/// The pretend browser: it counts the addresses it was given and does what a person does with them, as the program's [`Browser`](BrowserSeam) would.
/// The state of the answer is the program's own ([`HOST_STATE`]).
pub struct Browser {
    how: Browse,
    opened: Arc<AtomicUsize>,
    pub addresses: Arc<Mutex<Vec<String>>>,
}

/// The `state` the pretend program puts where the crate's `{state}` stands.
const HOST_STATE: &str = "HOSTSTATE";

impl Browser {
    pub fn new(how: Browse) -> Arc<Browser> {
        Arc::new(Browser { how, opened: Arc::new(AtomicUsize::new(0)), addresses: Arc::new(Mutex::new(Vec::new())) })
    }

    pub fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }
}

impl BrowserSeam for Browser {
    fn redirect_uri(&self) -> Result<String, String> {
        // nobody listens here: the pretend browser never connects to it
        Ok("http://127.0.0.1:9/".to_string())
    }

    fn open_and_give<'a>(&'a self, url: String, give: RedirectGive, cancel: Arc<AtomicBool>, timeout: Duration) -> BoxFuture<'a, Result<RedirectAnswer, String>> {
        Box::pin(async move {
            self.opened.fetch_add(1, Ordering::SeqCst);
            self.addresses.lock().unwrap().push(url.clone());
            match self.how {
                Browse::Deny => Err("The sign-in was cancelled in the browser.".to_string()),
                Browse::Nothing => {
                    let started = std::time::Instant::now();
                    loop {
                        if cancel.load(Ordering::SeqCst) {
                            return Err("The sign-in was cancelled.".to_string());
                        }
                        if started.elapsed() > timeout {
                            return Err("The sign-in took too long and was given up. Try again.".to_string());
                        }
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
                Browse::Approve => {
                    let url = url.replace("{state}", HOST_STATE);
                    let answer = tokio::task::spawn_blocking(move || get_local(&url)).await.map_err(|e| e.to_string())?;
                    let location = answer.lines().find_map(|l| l.strip_prefix("Location: ")).ok_or_else(|| format!("no redirect from the single sign-on page: {answer}"))?.trim().to_string();
                    let parsed = matrix_sdk::reqwest::Url::parse(&location).map_err(|e| e.to_string())?;
                    let get = |name: &str| parsed.query_pairs().find(|(k, _)| k == name).map(|(_, v)| v.into_owned());
                    if get("state").as_deref() != Some(HOST_STATE) {
                        return Err("the state does not match".to_string());
                    }
                    let secret = |v: Option<String>| v.map(|t| ChatSecret::new(&t));
                    Ok(match give {
                        RedirectGive::LoginToken => RedirectAnswer { code: None, state: Some(HOST_STATE.into()), login_token: secret(get("loginToken")), redirect_uri: Some(redirect_of_location(&location)) },
                        _ => RedirectAnswer { code: secret(get("code")), state: Some(HOST_STATE.into()), login_token: None, redirect_uri: Some(redirect_of_location(&location)) },
                    })
                }
            }
        })
    }
}

fn redirect_of_location(location: &str) -> String {
    location.split('?').next().unwrap_or_default().to_string()
}

/// The services of a program that tests the crate: the given sessions (what the host keeps stays when a handle ends), the pretend browser and the open network of this computer.
pub fn test_services(folder: &std::path::Path, browser: &Arc<Browser>, sessions: &Arc<crate::sessions::Handover>) -> crate::Services {
    crate::Services { sessions: sessions.clone(), browser: browser.clone(), net: crate::net::Network::open(folder.to_path_buf()), records: Arc::new(crate::records::FolderRecords(folder.to_path_buf())) }
}
