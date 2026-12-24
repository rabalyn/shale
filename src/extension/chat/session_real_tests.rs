//! The sign-in of a chat between the **real** Matrix add-on and the **real** host (EXT-171, #1599): the add-on's crate serves in this process, as on Windows
//! (EXT-178), behind the window's `Host`, `ChatServices` and `ProtocolChatBackend`, against the crate's pretend homeserver; the keyring is the tests' pretend
//! one. A fake on either side could say something else than the program it stands for, and did: the add-on sent `account/session` as a notification, which
//! the host drops, and no session ever reached the keyring.

#![cfg(test)]

use super::accounts_file::FileBook;
use super::backend::{BackendEnv, OpenUrl, ProtocolChatBackend};
use super::cli;
use super::services::{features, ChatServices};
use super::session;
use super::source::ChatLink;
use super::testkit::{quick, wait_for, HostLink};
use crate::chat::backend::{AccountCmd, AccountEvent, AccountRow, RealBackend};
use crate::chat::{ChatAccountEntry, ChatSource, ChatUpdate};
use crate::extension::check::Incoming;
use crate::extension::host::{Config, Host, Pending, Status};
use crate::extension::launch::InProcessPipes;
use crate::extension::services::device_state::DeviceStore;
use crate::extension::services::ServiceHandler;
use crate::extension::supervise::Timing;
use serde_json::{json, Value};
use shale_addon_matrix::fake::{FakeHomeserver, ACCESS};
use shale_addon_matrix::net::SystemResolver;
use shale_source_protocol::{feature, ChatNotice, ChatSupport, Manifest, CHAT_OPEN};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use test_dir::TestDir;

/// A GET to an address on this computer; the whole answer.
fn get(url: &str) -> Result<String, String> {
    let rest = url.strip_prefix("http://").ok_or("not an address of this computer")?;
    let (at, path) = rest.split_once('/').unwrap_or((rest, ""));
    let mut stream = TcpStream::connect(at).map_err(|e| e.to_string())?;
    write!(stream, "GET /{path} HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n").map_err(|e| e.to_string())?;
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    Ok(answer)
}

/// What the person's browser does: the single sign-on page sends it back to the host's listener.
fn browser() -> OpenUrl {
    Arc::new(|url: &str| {
        let url = url.to_string();
        std::thread::spawn(move || {
            if let Ok(answer) = get(&url) {
                if let Some(location) = answer.lines().find_map(|l| l.strip_prefix("Location: ")) {
                    let _ = get(location.trim());
                }
            }
        });
        Ok(())
    })
}

/// One run of the program: the host with the real add-on behind it, and the backend of its accounts.
/// The host's link, which notes the ids of the accounts it was told of.
struct Noting(HostLink, Arc<Mutex<Vec<String>>>);

impl ChatLink for Noting {
    fn request(&self, method: &str, params: Value) -> Pending {
        self.0.request(method, params)
    }
    fn start(&self) {
        self.0.start();
    }
    fn status(&self) -> Status {
        self.0.status()
    }
    fn restart(&self) {
        self.0.restart();
    }
    fn generation(&self) -> u64 {
        self.0.generation()
    }
    fn support(&self) -> ChatSupport {
        self.0.support()
    }
    fn allow_account(&self, id: &str) {
        self.1.lock().unwrap().push(id.to_string());
        self.0.allow_account(id);
    }
}

struct Run {
    ids: Arc<Mutex<Vec<String>>>,
    link: Arc<dyn ChatLink>,
    host: Arc<Host>,
    backend: ProtocolChatBackend,
}

impl Run {
    fn start(dir: &Path) -> Run {
        let manifest: Manifest = toml::from_str(shale_addon_matrix::MANIFEST).expect("the add-on's manifest");
        let mut config = Config::new(super::MATRIX, Arc::new(|| {}));
        // (heartbeats that a loaded machine cannot trip)
        config.timing = Timing { heartbeat_timeout: Duration::from_secs(120), ..quick() };
        config.features = features(super::MATRIX, Some(&manifest)).iter().map(|f| (*f).to_string()).collect();
        assert!(config.features.iter().any(|f| f == feature::SESSION_SECRET));
        let services = ChatServices::new(super::MATRIX);
        services.keep_state(DeviceStore::new(dir, super::MATRIX, &manifest.state));
        config.features.push(feature::DEVICE_STATE.to_string());
        config.services = Some(services as Arc<dyn ServiceHandler>);
        super::hosts::hosts_for(super::MATRIX).set_in_process();
        // (the add-on's folder where the app has it: the core finds its store from there)
        let data = crate::extension::launch::work_dir(dir, super::MATRIX);
        std::fs::create_dir_all(&data).expect("the add-on's folder");
        let served = data.clone();
        let exchange = data.join("exchange");
        let handed = exchange.clone();
        let launcher = InProcessPipes::new(move |reader, writer| {
            if let Err(e) = shale_addon_matrix::server::serve_pretend(reader, Box::new(writer), served.clone(), handed.clone(), Arc::new(SystemResolver { local: true })) {
                eprintln!("the add-on ended: {e}");
            }
        });
        let host = Arc::new(Host::new(config, Box::new(launcher)).expect("a host"));
        host.ensure_started();
        wait_for("the add-on to run", || host.negotiated().is_some());
        let ids = Arc::default();
        let link: Arc<dyn ChatLink> = Arc::new(Noting(HostLink { host: Arc::clone(&host), restarts: Arc::default(), addon: super::MATRIX.to_string() }, Arc::clone(&ids)));
        let spool = Arc::new(crate::extension::services::spool::Spool::exchange(&exchange).expect("a spool"));
        let env = BackendEnv {
            addon: super::MATRIX.to_string(),
            link: Arc::clone(&link),
            inbox: Arc::default(),
            spool,
            book: Arc::new(FileBook::new(data.clone())),
            open_url: browser(),
            wake: Arc::new(|| {}),
            browser_wait: Duration::from_secs(120),
            dir: data.clone(),
        };
        Run { ids, link, host, backend: ProtocolChatBackend::new(env) }
    }

    fn event(&self, what: &str) -> AccountEvent {
        let mut found = None;
        wait_for(what, || {
            found = self.backend.poll_accounts().into_iter().find(|e| !matches!(e, AccountEvent::Progress(_)));
            found.is_some()
        });
        found.expect("waited for it")
    }

    fn sign_in(&self, server: &str) -> AccountRow {
        self.backend.account(AccountCmd::SignIn { target: server.to_string(), legacy: false });
        match self.event("the sign-in") {
            AccountEvent::SignedIn { account, restored: false } => account,
            other => panic!("signed in: {other:?}"),
        }
    }

    fn source(&self, row: &AccountRow) -> Box<dyn ChatSource> {
        let entry = ChatAccountEntry { id: row.id.clone(), user_id: row.user_id.clone(), homeserver: row.homeserver.clone(), display_name: "Alice".into(), ..Default::default() };
        self.backend.connect(&entry)
    }
}

// spec: EXT-171, EXT-176
#[test]
fn ext_171_a_sign_in_of_the_real_add_on_reaches_the_keyring_and_the_next_start_opens_the_account_with_it() {
    let (dir, server) = (TestDir::new("chat-real-session"), FakeHomeserver::start());
    let first = Run::start(dir.path());
    let row = first.sign_in(&server.address().replace("127.0.0.1", "localhost"));
    let kept = session::read(super::MATRIX, &row.id).expect("the keyring answers").expect("the sign-in is in the keyring");
    assert_eq!(kept.access_token.expose(), ACCESS);
    drop(first);

    // the next start: the host and the add-on are new, the keyring and the data folder are the same
    let asked = server.state.with_token.load(Ordering::SeqCst);
    let second = Run::start(dir.path());
    second.backend.account(AccountCmd::Restore);
    let restored = second.event("the restore");
    assert!(matches!(restored, AccountEvent::SignedIn { restored: true, .. }), "{restored:?}");
    let mut source = second.source(&row);
    wait_for("the add-on to talk to the server with the kept session", || {
        for update in source.poll() {
            if let ChatUpdate::Error(why) = update {
                assert!(!why.contains("sign-in"), "{why}");
            }
        }
        server.state.with_token.load(Ordering::SeqCst) > asked
    });
    session::clear(super::MATRIX, &row.id);
}

fn localhost(server: &FakeHomeserver) -> String {
    server.address().replace("127.0.0.1", "localhost")
}

// spec: EXT-171, CHAT-230 (#1604)
#[test]
fn chat_230_a_sign_in_that_fails_after_the_keyring_took_it_leaves_no_entry_and_the_signed_in_account_keeps_its_own() {
    let (dir, server) = (TestDir::new("chat-real-half"), FakeHomeserver::start());
    let run = Run::start(dir.path());
    let first = run.sign_in(&localhost(&server));
    // the add-on keeps the session and then cannot record the account: its list is damaged
    let list = dir.path().join("shale").join("addon-state").join(super::MATRIX).join("none.none").join("accounts.json");
    assert!(list.exists(), "the add-on's list is where the test damages it");
    std::fs::write(&list, "{ not json").unwrap();
    run.backend.account(AccountCmd::SignIn { target: localhost(&server), legacy: false });
    assert!(matches!(run.event("the failed sign-in"), AccountEvent::Failed { .. }));
    let ids = run.ids.lock().unwrap().clone();
    let failed: Vec<&String> = ids.iter().filter(|id| **id != first.id).collect();
    assert!(!failed.is_empty());
    for id in failed {
        assert_eq!(crate::secrets::addon_secret(super::MATRIX, id, session::TOKENS).map(|_| ()), None, "tokens of {id}");
        assert_eq!(crate::secrets::addon_secret(super::MATRIX, id, session::STORE_KEY).map(|_| ()), None, "store key of {id}");
    }
    assert!(session::read(super::MATRIX, &first.id).expect("the keyring answers").is_some(), "the signed-in account keeps its session");
    session::clear(super::MATRIX, &first.id);
}

// spec: EXT-171 (#1604)
#[test]
fn ext_171_a_command_of_the_real_add_on_that_fails_is_told_to_its_account_and_the_host_takes_it() {
    let dir = TestDir::new("chat-real-failure");
    let run = Run::start(dir.path());
    run.link.allow_account("matrix-gone");
    // (opening a room is answered at once, and the add-on then finds that there is no chat of such an account)
    let asked = json!({"account": "matrix-gone", "timeline": {"room": "!r:x"}});
    run.link.request(CHAT_OPEN, asked).wait(Duration::from_secs(120)).expect("an answer").expect("the command is taken");
    let mut told = None;
    wait_for("the failure to arrive", || {
        told = run.host.drain().into_iter().find_map(|i| match i {
            Incoming::Chat(n) => match n.notice {
                ChatNotice::Error { message } => Some((n.account, message)),
                _ => None,
            },
            _ => None,
        });
        told.is_some()
    });
    let (account, message) = told.expect("waited for it");
    assert_eq!(account, "matrix-gone");
    assert!(message.contains("not running"), "{message}");
}

// spec: EXT-182, EXT-172 (#1604)
#[test]
fn ext_182_the_versions_of_a_server_are_asked_of_the_real_add_on_and_the_real_host_lets_it_reach_the_server() {
    let (dir, server) = (TestDir::new("chat-real-versions"), FakeHomeserver::start());
    let run = Run::start(dir.path());
    let env = cli::Env {
        addon: super::MATRIX.to_string(),
        link: Arc::clone(&run.link),
        dir: dir.path().to_path_buf(),
        spool: dir.path().join("spool-command"),
        book: Arc::new(FileBook::new(dir.path().to_path_buf())),
        open_url: browser(),
        patience: Duration::from_secs(120),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run_to([localhost(&server)], &env, &mut out, &mut err, Duration::from_secs(120));
    assert_eq!((code, String::from_utf8_lossy(&err).as_ref()), (0, ""), "{}", String::from_utf8_lossy(&out));
}
