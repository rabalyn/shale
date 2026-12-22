//! The sign-in of a chat between the **real** Matrix add-on and the **real** host (EXT-171, #1599): the add-on's crate serves in this process, as on Windows
//! (EXT-178), behind the window's `Host`, `ChatServices` and `ProtocolChatBackend`, against the crate's pretend homeserver; the keyring is the tests' pretend
//! one. A fake on either side could say something else than the program it stands for, and did: the add-on sent `account/session` as a notification, which
//! the host drops, and no session ever reached the keyring.

#![cfg(test)]

use super::accounts_file::FileBook;
use super::backend::{BackendEnv, OpenUrl, ProtocolChatBackend};
use super::services::{features, ChatServices};
use super::session;
use super::testkit::{quick, wait_for, HostLink};
use crate::chat::backend::{AccountCmd, AccountEvent, AccountRow, RealBackend};
use crate::chat::{ChatAccountEntry, ChatSource, ChatUpdate};
use crate::extension::host::{Config, Host};
use crate::extension::launch::InProcessPipes;
use crate::extension::services::ServiceHandler;
use crate::extension::supervise::Timing;
use shale_addon_matrix::fake::{FakeHomeserver, ACCESS};
use shale_addon_matrix::net::SystemResolver;
use shale_source_protocol::{feature, Manifest};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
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
struct Run {
    _host: Arc<Host>,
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
        config.services = Some(ChatServices::new(super::MATRIX) as Arc<dyn ServiceHandler>);
        super::hosts::hosts_for(super::MATRIX).set_in_process();
        let data = dir.to_path_buf();
        let served = data.clone();
        let launcher = InProcessPipes::new(move |reader, writer| {
            if let Err(e) = shale_addon_matrix::server::serve_pretend(reader, Box::new(writer), served.clone(), Arc::new(SystemResolver { local: true })) {
                eprintln!("the add-on ended: {e}");
            }
        });
        let host = Arc::new(Host::new(config, Box::new(launcher)).expect("a host"));
        host.ensure_started();
        wait_for("the add-on to run", || host.negotiated().is_some());
        let link = Arc::new(HostLink { host: Arc::clone(&host), restarts: Arc::default(), addon: super::MATRIX.to_string() });
        let spool = Arc::new(crate::extension::services::spool::Spool::new(&data.join("spool")).expect("a spool"));
        let env = BackendEnv {
            addon: super::MATRIX.to_string(),
            link,
            inbox: Arc::default(),
            spool,
            book: Arc::new(FileBook::new(data.clone())),
            open_url: browser(),
            wake: Arc::new(|| {}),
            browser_wait: Duration::from_secs(120),
            dir: data.clone(),
        };
        Run { _host: host, backend: ProtocolChatBackend::new(env) }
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
    assert!(matches!(second.event("the restore"), AccountEvent::SignedIn { restored: true, .. }));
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
