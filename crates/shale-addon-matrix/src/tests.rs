//! Tests of the Matrix thread (CHAT-003, CHAT-004, CHAT-007) against pretend servers on the local machine.

use super::*;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

const WAIT: Duration = Duration::from_secs(20);

/// A homeserver on 127.0.0.1 that answers every request with one JSON text (`versions`), or none at all
/// (`silent`: it takes the connection and never answers). It stops when dropped.
pub(super) struct PretendServer {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PretendServer {
    pub(super) fn start(body: &'static str) -> PretendServer {
        Self::serve(Some(body))
    }

    pub(super) fn silent() -> PretendServer {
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
    pub(super) fn address(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// An address where nothing listens.
    pub(super) fn closed_address() -> String {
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

/// What a test of the thread gives it: a folder that is never written to, pretend servers on this computer, no browser and no keyring.
pub(super) fn config() -> Config {
    let dir = std::env::temp_dir().join(format!("shale-matrix-tests-{}", std::process::id()));
    Config::for_test(dir.clone(), WAIT, crate::testkit::services(&dir))
}

const VERSIONS: &str = "{\"versions\":[\"v1.5\",\"v1.1\"],\"unstable_features\":{}}";

/// The answer to a request to `server` that answers.
fn versions_of(server: &PretendServer) -> Event {
    Event::ServerVersions { server: server.address(), versions: vec!["v1.1".into(), "v1.5".into()] }
}

// spec: CHAT-003
#[test]
fn chat_003_a_command_is_answered_from_the_matrix_thread_and_the_window_is_told() {
    let threads = Arc::new(Mutex::new(Vec::new()));
    let told = threads.clone();
    let handle = MatrixHandle::spawn(config(), move || told.lock().unwrap().push(std::thread::current().name().map(str::to_string))).unwrap();
    assert_eq!(handle.recv_timeout(Duration::from_millis(100)), None, "nothing arrives before a command");
    let server = PretendServer::start(VERSIONS);
    handle.send(Command::ServerVersions { server: server.address() });
    assert_eq!(handle.recv_timeout(WAIT), Some(versions_of(&server)));
    handle.send(Command::ServerVersions { server: server.address() });
    assert_eq!(handle.recv_timeout(WAIT), Some(versions_of(&server)), "the next command is answered too");
    assert_eq!(*threads.lock().unwrap(), vec![Some("shale-matrix".to_string()); 2], "the window is told from the one thread");
    assert_ne!(std::thread::current().name(), Some("shale-matrix"));
}

// spec: CHAT-003
#[test]
fn chat_003_a_slow_command_does_not_hold_up_the_next_one() {
    let (silent, quick) = (PretendServer::silent(), PretendServer::start(VERSIONS));
    let handle = MatrixHandle::spawn(config(), || {}).unwrap();
    handle.send(Command::ServerVersions { server: silent.address() });
    handle.send(Command::ServerVersions { server: quick.address() });
    assert_eq!(handle.recv_timeout(WAIT), Some(versions_of(&quick)), "the answer of the second request passes the first, which waits");
    assert_eq!(handle.recv_timeout(Duration::from_millis(100)), None);
}

// spec: CHAT-004
#[test]
fn chat_004_dropping_the_handle_ends_the_thread_also_while_a_request_waits() {
    struct Gone(Arc<AtomicUsize>);
    impl Drop for Gone {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    let (silent, quick) = (PretendServer::silent(), PretendServer::start(VERSIONS));
    let ended = Arc::new(AtomicUsize::new(0));
    let gone = Gone(ended.clone());
    let handle = MatrixHandle::spawn(config(), move || {
        let _ = &gone;
    })
    .unwrap();
    handle.send(Command::ServerVersions { server: silent.address() });
    handle.send(Command::ServerVersions { server: quick.address() });
    assert_eq!(handle.recv_timeout(WAIT), Some(versions_of(&quick)), "the first request is under way");
    assert_eq!(ended.load(Ordering::SeqCst), 0, "the thread runs while the handle lives");
    let started = Instant::now();
    drop(handle);
    assert!(started.elapsed() < Duration::from_secs(10), "the end does not wait for the server");
    assert_eq!(ended.load(Ordering::SeqCst), 1, "the thread is over when the drop returns: it let go of what it held");
}

// spec: CHAT-007
#[test]
fn chat_007_the_versions_of_a_server_come_back_and_a_dead_server_is_reported_in_words() {
    let server = PretendServer::start(VERSIONS);
    let handle = MatrixHandle::spawn(config(), || {}).unwrap();
    handle.send(Command::ServerVersions { server: server.address() });
    assert_eq!(handle.recv_timeout(WAIT), Some(versions_of(&server)), "oldest first");
    handle.send(Command::ServerVersions { server: PretendServer::closed_address() });
    match handle.recv_timeout(WAIT) {
        Some(Event::Failed { command, message }) => {
            assert_eq!(command, "server versions");
            assert!(!message.is_empty());
        }
        other => panic!("{other:?}"),
    }
}

// spec: SEC-052
#[test]
fn sec_052_a_homeserver_that_is_not_https_is_refused_unless_it_is_on_this_computer() {
    let dir = test_dir::TestDir::new("matrix-https");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let e = rt.block_on(hub::build_client(&Network::open(dir.path().to_path_buf()), hub::Source::Homeserver("http://matrix.example.org"), &dir.join("plain"), "a passphrase", false)).expect_err("plain http is refused");
    assert!(e.contains("matrix.example.org") && e.contains("https"), "{e}");
    assert!(rt.block_on(hub::build_client(&Network::open(dir.path().to_path_buf()), hub::Source::Homeserver("https://matrix.example.org"), &dir.join("secure"), "a passphrase", false)).is_ok());
}

// spec: CHAT-423
#[test]
fn chat_423_the_sdks_cache_of_media_follows_the_retention_policy_from_the_moment_the_client_is_built() {
    let dir = test_dir::TestDir::new("matrix-media-policy");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    // no server is asked: the homeserver is only an address
    let policy = rt.block_on(async {
        let client = hub::build_client(&Network::open(dir.path().to_path_buf()), hub::Source::Homeserver("http://127.0.0.1:9"), &dir.join("account"), "a passphrase", false).await.unwrap();
        client.media().media_retention_policy().await.unwrap()
    });
    assert_eq!(policy, hub::media_policy());
    let day = Duration::from_secs(24 * 60 * 60);
    assert_eq!((policy.max_cache_size, policy.max_file_size), (Some(1 << 30), Some(64 << 20)));
    assert_eq!((policy.last_access_expiry, policy.cleanup_frequency), (Some(30 * day), Some(day)));
}

/// The rows of the databases of a store that are not the cache of media, by file and table. Their rows, not their
/// bytes: the SDK's client keeps working in the background (it checkpoints the write-ahead log into the file and grows
/// it by pages whenever it likes, and renews the leases of its locks, #820), which changes the bytes of a file and the
/// time of a lock, none of the data (so the tables of the locks are left out).
fn store_rows_but_media(dir: &std::path::Path) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut rows = std::collections::BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".sqlite3") || name.starts_with("matrix-sdk-media") {
            continue;
        }
        let db = rusqlite::Connection::open_with_flags(e.path(), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let tables: Vec<String> = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name <> 'lease_locks'").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        for table in tables {
            let mut stmt = db.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let columns = stmt.column_count();
            let mut lines: Vec<String> = stmt.query_map([], |r| Ok((0..columns).map(|i| format!("{:?}", r.get_ref(i).unwrap())).collect::<Vec<_>>().join("|"))).unwrap().map(Result::unwrap).collect();
            lines.sort();
            rows.insert(format!("{name}/{table}"), lines);
        }
    }
    rows
}

// spec: CHAT-426, CHAT-423
#[test]
fn chat_426_clearing_the_media_cache_empties_that_cache_only_and_keeps_the_store_and_the_policy() {
    use matrix_sdk::media::{MediaFormat, MediaRequestParameters};
    use matrix_sdk::ruma::events::room::MediaSource;
    use matrix_sdk_base::media::store::IgnoreMediaRetentionPolicy;
    let dir = test_dir::TestDir::new("matrix-media-clear");
    let store = dir.join("account");
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let request = |n: u32| MediaRequestParameters { source: MediaSource::Plain(format!("mxc://x.org/file{n}").into()), format: MediaFormat::File };
    let (before_rows, freed, cached_after, kept, policy) = rt.block_on(async {
        let client = hub::build_client(&Network::open(dir.path().to_path_buf()), hub::Source::Homeserver("http://127.0.0.1:9"), &store, "a passphrase", false).await.unwrap();
        {
            let media = client.media_store().lock().await.unwrap();
            for n in 0..3 {
                media.add_media_content(&request(n), vec![7u8; 300_000], IgnoreMediaRetentionPolicy::No).await.unwrap();
            }
            // the SDK's send queue keeps its files whatever the policy says
            media.add_media_content(&request(9), vec![8u8; 1_000], IgnoreMediaRetentionPolicy::Yes).await.unwrap();
        }
        let before = client.get_store_sizes().await.unwrap().media_store.unwrap();
        assert!(before > 900_000, "the files are in the cache: {before}");
        let before_rows = store_rows_but_media(&store);
        let freed = hub::clear_media_cache(&client).await.unwrap();
        let media = client.media_store().lock().await.unwrap();
        let mut cached_after = vec![];
        for n in [0, 1, 2] {
            cached_after.push(media.get_media_content(&request(n)).await.unwrap().is_some());
        }
        let kept = media.get_media_content(&request(9)).await.unwrap().is_some();
        drop(media);
        (before_rows, freed, cached_after, kept, client.media().media_retention_policy().await.unwrap())
    });
    assert!(freed > 800_000, "the file of the cache got smaller: {freed}");
    assert_eq!(cached_after, [false, false, false], "every cached file is gone");
    assert!(kept, "a file the send queue needs stays");
    assert_eq!(policy, hub::media_policy(), "the retention policy of CHAT-423 is back");
    // the state, the event cache and the crypto store (when there is one) hold the rows they held
    let after_rows = store_rows_but_media(&store);
    assert!(after_rows.keys().any(|n| n.starts_with("matrix-sdk-state")) && after_rows.keys().any(|n| n.starts_with("matrix-sdk-event-cache")), "{:?}", after_rows.keys());
    let changed: Vec<&String> = after_rows.keys().chain(before_rows.keys()).filter(|n| before_rows.get(*n) != after_rows.get(*n)).collect();
    assert!(changed.is_empty(), "tables of the store whose rows changed: {changed:?}");
}
