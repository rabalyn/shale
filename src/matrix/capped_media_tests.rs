//! Tests of `capped_media`: a stand-in homeserver (std sockets, as the other network tests) of the media endpoints
//! that sends bodies of any length, and a real SDK client that asks it.

use super::capped_media::{get, get_within, install, Limits, TOO_LARGE};
use crate::limits::MAX_CHAT_MEDIA_BYTES;
use matrix_sdk::media::{MediaFormat, MediaRequestParameters, MediaThumbnailSettings};
use matrix_sdk::ruma::events::room::MediaSource;
use matrix_sdk::ruma::{owned_mxc_uri, uint};
use matrix_sdk::Client;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CAP: u64 = MAX_CHAT_MEDIA_BYTES as u64;
/// What the stand-in server is ready to send when nobody stops it: far more than the cap.
const ENDLESS: u64 = CAP * 4;
/// How many times the stand-in server was asked to refresh the token (only one test asks).
static REFRESHES: AtomicU64 = AtomicU64::new(0);

/// A stand-in homeserver of the media endpoints (it says Matrix 1.1, so a client without a session may ask):
/// `/download/x.org/<name>` answers by the name, and counts the body bytes it managed to write.
struct Server {
    url: String,
    /// body bytes written, over all connections
    written: Arc<AtomicU64>,
    /// a connection that sent an endless body, or a length and no body, has ended (the client closed it)
    ended: Arc<AtomicBool>,
    /// the head of every request that came (lower-cased)
    heads: Arc<Mutex<Vec<String>>>,
}

/// What a stand-in server shares over its connections.
struct Shared {
    files: HashMap<&'static str, Vec<u8>>,
    /// where `redir-<name>` sends the client: `<this>/_matrix/media/v3/download/x.org/<name>`
    redirect_to: Option<String>,
    heads: Arc<Mutex<Vec<String>>>,
}

fn respond(mut stream: TcpStream, shared: &Shared, written: &AtomicU64, ended: &AtomicBool) {
    let files = &shared.files;
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read_exact(&mut byte).is_err() {
            return;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    shared.heads.lock().expect("heads").push(head.to_ascii_lowercase());
    let target = head.split_whitespace().nth(1).unwrap_or("").to_string();
    let name = target.rsplit('/').next().unwrap_or("").split('?').next().unwrap_or("").to_string();
    if target.contains("/versions") {
        let body = r#"{"versions":["v1.1"]}"#;
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        return;
    }
    // the refresh of the access token: the old one is dead, the new one is `NEW-TOKEN`
    if target.contains("/refresh") {
        let length = head.to_ascii_lowercase().split("content-length:").nth(1).and_then(|v| v.split_whitespace().next()?.parse::<usize>().ok()).unwrap_or(0);
        let mut body = vec![0u8; length];
        let _ = stream.read_exact(&mut body);
        let asked = String::from_utf8_lossy(&body).into_owned();
        // a refresh token that names how this refresh goes wrong (SEC-059)
        if asked.contains("REJECTED") {
            let body = r#"{"errcode":"M_UNKNOWN_TOKEN","error":"Refresh token is unknown"}"#;
            let _ = write!(stream, "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            return;
        }
        if asked.contains("BROKEN") {
            let body = r#"{"errcode":"M_UNKNOWN","error":"internal error"}"#;
            let _ = write!(stream, "HTTP/1.1 500 Internal Server Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            return;
        }
        if asked.contains("DROPPED") {
            return;
        }
        REFRESHES.fetch_add(1, Ordering::SeqCst);
        let body = r#"{"access_token":"NEW-TOKEN","refresh_token":"REFRESH-2"}"#;
        let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        return;
    }
    let block = vec![7u8; 64 * 1024];
    let endless = |stream: &mut TcpStream, chunked: bool| {
        let mut sent = 0;
        while sent < ENDLESS {
            let ok = if chunked { write!(stream, "{:x}\r\n", block.len()).and_then(|()| stream.write_all(&block)).and_then(|()| stream.write_all(b"\r\n")) } else { stream.write_all(&block) };
            if ok.is_err() {
                ended.store(true, Ordering::SeqCst);
                return;
            }
            sent += block.len() as u64;
            written.fetch_add(block.len() as u64, Ordering::SeqCst);
        }
    };
    if let (Some(real), Some(to)) = (name.strip_prefix("redir-"), &shared.redirect_to) {
        let _ = write!(stream, "HTTP/1.1 302 Found\r\nLocation: {to}/_matrix/media/v3/download/x.org/{real}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    match name.as_str() {
        // no Content-Length: the body ends when the connection does
        "endless" => {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n");
            endless(&mut stream, false);
        }
        // chunked, no length either
        "chunked" => {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n");
            endless(&mut stream, true);
        }
        // the head, and then nothing
        "stall" => {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nabc");
            let _ = stream.flush();
            std::thread::sleep(Duration::from_secs(5));
        }
        // not even a head
        "stall-head" => std::thread::sleep(Duration::from_secs(5)),
        // a file that only the new token may have: the old one gets a 401
        "fresh-only" => {
            if head.contains("Bearer NEW-TOKEN") {
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nfresh");
            } else {
                let body = r#"{"errcode":"M_UNKNOWN_TOKEN","error":"Access token has expired","soft_logout":true}"#;
                let _ = write!(stream, "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        }
        // a 401 that no refresh helps
        "always-401" => {
            let body = r#"{"errcode":"M_UNKNOWN_TOKEN","error":"nope"}"#;
            let _ = write!(stream, "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
        // a length far over the cap, and not a byte of body
        "huge-length" => {
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", CAP * 100);
            // the client never needs the body: it closes, and the read ends
            let mut rest = [0u8; 16];
            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
            let _ = stream.read(&mut rest);
            ended.store(true, Ordering::SeqCst);
        }
        other => match files.get(other) {
            Some(body) => {
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(body);
            }
            None => {
                let _ = write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        },
    }
}

fn stand_in(files: Vec<(&'static str, Vec<u8>)>) -> Server {
    stand_in_redirecting(files, None)
}

fn stand_in_redirecting(files: Vec<(&'static str, Vec<u8>)>, redirect_to: Option<String>) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let url = format!("http://{}", listener.local_addr().expect("an address"));
    let (written, ended) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let heads = Arc::new(Mutex::new(Vec::new()));
    let shared = Arc::new(Shared { files: files.into_iter().collect(), redirect_to, heads: heads.clone() });
    let (w, e) = (written.clone(), ended.clone());
    // the thread ends with the test process
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let (shared, w, e) = (shared.clone(), w.clone(), e.clone());
            std::thread::spawn(move || respond(stream, &shared, &w, &e));
        }
    });
    Server { url, written, ended, heads }
}

impl Server {
    /// Wait for the connection that sent an endless body to end.
    fn wait_ended(&self) {
        let until = Instant::now() + Duration::from_secs(20);
        while !self.ended.load(Ordering::SeqCst) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(self.ended.load(Ordering::SeqCst), "the connection was never closed by the client");
    }

    /// The most the server could write when the client stopped at the cap: the cap, and what the sockets between
    /// the two sides hold (a few MiB), far below what it was ready to send.
    fn assert_stopped_early(&self) {
        let written = self.written.load(Ordering::SeqCst);
        assert!(written < CAP + (32 << 20), "the server could write {written} bytes: the client did not stop at the cap");
        assert!(written < ENDLESS, "the whole endless body was written");
    }
}

fn run<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime").block_on(f)
}

async fn client(server: &Server) -> Client {
    let client = Client::builder().homeserver_url(&server.url).build().await.expect("a client");
    install(&client).await;
    client
}

/// A client with a session (so it sends `Authorization`), with or without a refresh token.
async fn signed_in(server: &Server, refresh_token: Option<&str>) -> Client {
    use matrix_sdk::authentication::matrix::MatrixSession;
    use matrix_sdk::{AuthSession, SessionMeta, SessionTokens};
    let client = Client::builder().homeserver_url(&server.url).handle_refresh_tokens().build().await.expect("a client");
    let meta = SessionMeta { user_id: matrix_sdk::ruma::UserId::parse("@a:x.org").expect("a user"), device_id: "DEVICE".into() };
    let tokens = SessionTokens { access_token: "OLD-TOKEN".into(), refresh_token: refresh_token.map(str::to_string) };
    client.restore_session(AuthSession::Matrix(MatrixSession { meta, tokens })).await.expect("a session");
    install(&client).await;
    client
}

fn file(name: &str) -> MediaRequestParameters {
    MediaRequestParameters { source: MediaSource::Plain(format!("mxc://x.org/{name}").into()), format: MediaFormat::File }
}

// spec: SEC-059
#[test]
fn sec_059_a_body_without_a_length_stops_at_the_cap_while_it_streams() {
    for name in ["endless", "chunked"] {
        let server = stand_in(vec![]);
        let got = run(async { get(&client(&server).await, &file(name), CAP, false).await });
        assert_eq!(got, Err(TOO_LARGE.to_string()), "{name}");
        server.wait_ended();
        server.assert_stopped_early();
    }
}

// spec: SEC-059
#[test]
fn sec_059_a_length_over_the_cap_is_refused_before_the_body_is_read() {
    let server = stand_in(vec![]);
    let got = run(async { get(&client(&server).await, &file("huge-length"), CAP, false).await });
    assert_eq!(got, Err(TOO_LARGE.to_string()));
    server.wait_ended();
    assert_eq!(server.written.load(Ordering::SeqCst), 0);
    // the cap of a call is its cap (the archive's): a file of 100 bytes is over a cap of 99 and not over 100
    let server = stand_in(vec![("small", vec![9u8; 100])]);
    run(async {
        let client = client(&server).await;
        assert_eq!(get(&client, &file("small"), 99, false).await, Err(TOO_LARGE.to_string()));
        assert_eq!(get(&client, &file("small"), 100, false).await.map(|b| b.len()), Ok(100), "exactly the cap is allowed");
    });
}

// spec: SEC-059
#[test]
fn sec_059_a_small_file_and_an_encrypted_one_arrive_intact_and_an_encrypted_one_over_the_cap_is_not_decrypted() {
    use matrix_sdk_base::crypto::AttachmentEncryptor;
    let plain: Vec<u8> = (0..5000u32).map(|n| (n % 251) as u8).collect();
    let mut source = std::io::Cursor::new(plain.clone());
    let mut encryptor = AttachmentEncryptor::new(&mut source);
    let mut cipher = Vec::new();
    encryptor.read_to_end(&mut cipher).expect("encrypted");
    let info = encryptor.finish();
    assert_ne!(cipher, plain);
    let encrypted = |name: &str| -> MediaSource {
        let mut description = serde_json::to_value(&info).expect("json");
        description["url"] = serde_json::json!(format!("mxc://x.org/{name}"));
        serde_json::from_value(serde_json::json!({ "file": description })).expect("an encrypted source")
    };
    let server_ok = stand_in(vec![("small", plain.clone()), ("cipher", cipher.clone())]);
    run(async {
        let client = client(&server_ok).await;
        assert_eq!(get(&client, &file("small"), CAP, false).await, Ok(plain.clone()));
        let request = MediaRequestParameters { source: encrypted("cipher"), format: MediaFormat::File };
        assert_eq!(get(&client, &request, CAP, false).await, Ok(plain.clone()), "the decrypted bytes");
        // the cap is on the ciphertext: a byte less than it is too large, and nothing is decrypted
        assert_eq!(get(&client, &request, cipher.len() as u64 - 1, false).await, Err(TOO_LARGE.to_string()));
        // a file that is not there says so in words
        let missing = get(&client, &file("nothing"), CAP, false).await.unwrap_err();
        assert!(missing.contains("404"), "{missing}");
    });
    // an endless ciphertext stops at the cap and is not decrypted
    let server = stand_in(vec![]);
    let got = run(async { get(&client(&server).await, &MediaRequestParameters { source: encrypted("endless"), format: MediaFormat::File }, CAP, false).await });
    assert_eq!(got, Err(TOO_LARGE.to_string()));
    server.wait_ended();
    server.assert_stopped_early();
}

// spec: SEC-059
#[test]
fn sec_059_a_thumbnail_goes_through_the_cap_too() {
    let server = stand_in(vec![]);
    let request = MediaRequestParameters { source: MediaSource::Plain(owned_mxc_uri!("mxc://x.org/endless")), format: MediaFormat::Thumbnail(MediaThumbnailSettings::new(uint!(64), uint!(64))) };
    let got = run(async { get(&client(&server).await, &request, CAP, false).await });
    assert_eq!(got, Err(TOO_LARGE.to_string()));
    server.wait_ended();
    server.assert_stopped_early();
}

// spec: SEC-059
#[test]
fn sec_059_a_fetch_with_no_cap_scope_is_held_to_the_chat_media_limit() {
    // a call of the SDK itself that names no cap (an avatar from the timeline, a fetch inside the SDK) falls back to
    // `MAX_CHAT_MEDIA_BYTES` (32 MB, the limit for loading a chat file, not the 25 MB one for sending one)
    let server = stand_in(vec![]);
    let got = run(async { client(&server).await.media().get_media_content(&file("endless"), false).await });
    assert!(got.is_err());
    server.wait_ended();
    server.assert_stopped_early();
    assert!(server.written.load(Ordering::SeqCst) >= CAP, "the client stopped before the limit");
}

// spec: SEC-059
#[test]
fn sec_059_a_file_cached_under_a_larger_cap_is_refused_to_a_request_with_a_smaller_cap() {
    let server = stand_in(vec![("cached", vec![3u8; 1000])]);
    run(async {
        let client = client(&server).await;
        // fills the SDK's cache (the large cap of an earlier request)
        assert_eq!(get(&client, &file("cached"), CAP, true).await.map(|b| b.len()), Ok(1000));
        let asked = server.heads.lock().expect("heads").len();
        // a request with a smaller cap is refused, whether the bytes come from the cache or the server
        assert_eq!(get(&client, &file("cached"), 999, true).await, Err(TOO_LARGE.to_string()));
        // a request within the cap still works, and is served from the cache (the server saw no new request for it)
        assert_eq!(get(&client, &file("cached"), 1000, true).await.map(|b| b.len()), Ok(1000));
        assert_eq!(server.heads.lock().expect("heads").len(), asked, "the server was asked again: the cache was not used");
    });
}

// spec: SEC-059
#[test]
fn sec_059_a_redirect_to_another_host_drops_the_token_and_the_cap_still_holds() {
    let b = stand_in(vec![("small", vec![5u8; 50])]);
    // `localhost` instead of `127.0.0.1`: another host name as well as another port, so reqwest treats it as cross-origin
    let b_url = b.url.replace("127.0.0.1", "localhost");
    let a = stand_in_redirecting(vec![], Some(b_url));
    run(async {
        let client = signed_in(&a, Some("REFRESH-1")).await;
        assert_eq!(get(&client, &file("redir-small"), CAP, false).await.map(|v| v.len()), Ok(50), "the redirect is followed");
        let sent = |s: &Server| s.heads.lock().expect("heads").iter().filter(|h| h.contains("/download/")).map(|h| h.contains("authorization: bearer old-token")).collect::<Vec<_>>();
        assert_eq!(sent(&a), vec![true], "the first server got the token");
        assert_eq!(sent(&b), vec![false], "the other host got no Authorization header");
        // the cap applies to the body of the host that the redirect led to
        assert_eq!(get(&client, &file("redir-endless"), CAP, false).await, Err(TOO_LARGE.to_string()));
        assert!(sent(&b).iter().all(|t| !t));
    });
    b.wait_ended();
    b.assert_stopped_early();
}

/// A client with a session built the way Shale builds it (`net::guarded`: its redirect policy and its resolver), for the account `key`.
async fn guarded_in(server: &Server, key: &str) -> Client {
    use matrix_sdk::authentication::matrix::MatrixSession;
    use matrix_sdk::{AuthSession, SessionMeta, SessionTokens};
    let (builder, _) = super::net::guarded(&server.url, false, &[], Some(key)).await.expect("a list");
    let client = builder.homeserver_url(&server.url).build().await.expect("a client");
    let meta = SessionMeta { user_id: matrix_sdk::ruma::UserId::parse("@a:x.org").expect("a user"), device_id: "DEVICE".into() };
    client.restore_session(AuthSession::Matrix(MatrixSession { meta, tokens: SessionTokens { access_token: "OLD-TOKEN".into(), refresh_token: None } })).await.expect("a session");
    install(&client).await;
    client
}

// spec: SEC-065, SEC-066
#[test]
fn sec_066_a_media_download_redirected_to_a_cdn_asks_once_and_after_allow_follows_without_the_token() {
    use crate::connector_hosts;
    connector_hosts::resolve_all();
    let key = "matrix/sec066-cdn";
    let cdn = stand_in(vec![("small", vec![5u8; 50])]);
    let cdn_url = cdn.url.replace("127.0.0.1", "localhost");
    let home = stand_in_redirecting(vec![], Some(cdn_url.clone()));
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime");
    let _g = rt.enter();
    rt.block_on(async {
        let client = guarded_in(&home, key).await;
        let words = get(&client, &file("redir-small"), CAP, false).await.unwrap_err();
        assert!(words.contains("Matrix") && words.contains("localhost") && words.contains("approve"), "the failure says what to approve: {words}");
        let q = connector_hosts::pending().filter(|q| q.key == key).expect("the question is posted");
        assert_eq!((q.connector.as_str(), q.from.host.as_str(), q.to.host.as_str(), q.with_body), ("Matrix", "127.0.0.1", "localhost", false), "a download has no body");
        assert!(cdn.heads.lock().expect("heads").is_empty(), "nothing was sent to the CDN");
        // Allow redirects: the next try follows, and the CDN gets no token
        connector_hosts::resolve(&q);
        connector_hosts::allow_redirects(key, &crate::http_curl::Origin::parse(&cdn_url).expect("an origin")).expect("kept");
        assert_eq!(get(&client, &file("redir-small"), CAP, false).await.map(|v| v.len()), Ok(50));
        let sent = |s: &Server| s.heads.lock().expect("heads").iter().filter(|h| h.contains("/download/")).map(|h| h.contains("authorization: bearer old-token")).collect::<Vec<_>>();
        assert_eq!((sent(&home), sent(&cdn)), (vec![true, true], vec![false]), "the homeserver got the token, the CDN did not");
    });
    connector_hosts::forget(key).expect("forgotten");
}

// spec: SEC-059
#[test]
fn sec_059_an_expired_token_without_a_refresh_token_says_to_sign_in_again() {
    let server = stand_in(vec![]);
    let err = run(async { get(&signed_in(&server, None).await, &file("fresh-only"), CAP, false).await.unwrap_err() });
    assert!(err.contains("the sign-in has expired; sign in again"), "{err}");
}

// spec: SEC-059
#[test]
fn sec_059_a_refresh_token_the_server_rejects_says_to_sign_in_again() {
    let server = stand_in(vec![]);
    let err = run(async { get(&signed_in(&server, Some("REJECTED")).await, &file("fresh-only"), CAP, false).await.unwrap_err() });
    assert!(err.contains("sign in again"), "{err}");
}

// spec: SEC-059
#[test]
fn sec_059_a_refresh_that_fails_on_the_server_or_the_network_does_not_say_to_sign_in_again() {
    let server = stand_in(vec![]);
    for token in ["BROKEN", "DROPPED"] {
        let limits = Limits { idle: Duration::from_millis(1500), base: Duration::from_secs(10), floor_rate: 1024 };
        let err = run(async { get_within(&signed_in(&server, Some(token)).await, &file("fresh-only"), CAP, limits).await.unwrap_err() });
        assert!(!err.contains("sign in again") && !err.contains("sign-in has expired"), "{token}: {err}");
        assert!(err.contains("could not be renewed"), "{token}: {err}");
    }
}

// spec: SEC-059
#[test]
fn sec_059_a_fetch_after_the_token_expired_refreshes_it_once_and_asks_again_once() {
    use matrix_sdk::authentication::matrix::MatrixSession;
    use matrix_sdk::{AuthSession, SessionMeta, SessionTokens};
    let server = stand_in(vec![]);
    run(async {
        let client = Client::builder().homeserver_url(&server.url).handle_refresh_tokens().build().await.expect("a client");
        let meta = SessionMeta { user_id: matrix_sdk::ruma::UserId::parse("@a:x.org").expect("a user"), device_id: "DEVICE".into() };
        let tokens = SessionTokens { access_token: "OLD-TOKEN".into(), refresh_token: Some("REFRESH-1".into()) };
        client.restore_session(AuthSession::Matrix(MatrixSession { meta, tokens })).await.expect("a session");
        install(&client).await;
        assert_eq!(get(&client, &file("fresh-only"), CAP, false).await, Ok(b"fresh".to_vec()));
        assert_eq!(REFRESHES.load(Ordering::SeqCst), 1, "one refresh");
        // a second ask uses the new token and needs none
        assert_eq!(get(&client, &file("fresh-only"), CAP, false).await, Ok(b"fresh".to_vec()));
        assert_eq!(REFRESHES.load(Ordering::SeqCst), 1, "still one refresh");
        // a 401 that stays after the refresh is an error, with one more refresh at most (no loop)
        let err = get(&client, &file("always-401"), CAP, false).await.unwrap_err();
        assert!(err.contains("401"), "{err}");
        assert_eq!(REFRESHES.load(Ordering::SeqCst), 2, "one refresh for that fetch, and no more");
    });
}

// spec: SEC-059
#[test]
fn sec_059_a_server_that_stalls_ends_the_fetch_with_a_time_limit_and_a_steady_one_is_not_cut() {
    let limits = Limits { idle: Duration::from_millis(300), base: Duration::from_secs(5), floor_rate: 1024 };
    let server = stand_in(vec![("small", vec![1u8; 100])]);
    run(async {
        let client = client(&server).await;
        for name in ["stall", "stall-head"] {
            let started = Instant::now();
            let err = get_within(&client, &file(name), CAP, limits).await.unwrap_err();
            assert!(err.contains("took too long"), "{name}: {err}");
            assert!(started.elapsed() < Duration::from_secs(4), "{name}: the limit came late");
        }
        assert_eq!(get_within(&client, &file("small"), CAP, limits).await.map(|b| b.len()), Ok(100));
    });
    // the whole fetch has a limit too, scaled to the cap: nothing at all is allowed when base and rate give none
    let none = Limits { idle: Duration::from_secs(30), base: Duration::ZERO, floor_rate: u64::MAX };
    let err = run(async { get_within(&client(&server).await, &file("stall"), CAP, none).await.unwrap_err() });
    assert!(err.contains("took too long"), "{err}");
}
