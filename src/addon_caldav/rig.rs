//! The CalDAV add-on and the host's services for it (EXT-198): the add-on is started the way the host starts it, in a [`Mode`], its
//! `http/request` calls are answered by the host's own connection service with the account's login added, and the calls the host
//! makes of it are `ssp/hello`, `invoke` and `sync`. What the add-on sends as `changes` is kept.

use crate::connect::{ConnectAccount, Credentials};
use crate::extension::accounts::CALENDAR_NEEDS;
use crate::extension::app::runs::call_config;
use crate::extension::launch::{InProcessLauncher, Launcher};
use crate::extension::net::{NetAccount, NetService};
use crate::http_curl::server_grant;
use serde_json::{json, Value};
use shale_source_protocol::framing::{Id, Message, RpcError, INTERNAL_ERROR, METHOD_NOT_FOUND};
use shale_source_protocol::transport::Endpoint;
use shale_source_protocol::{methods, Changes, Collection, CollectionsResult, DeleteParams, Hello, Item, PutParams, SyncResult, WriteResult, ACTION_COLLECTIONS, ACTION_DELETE, ACTION_PUT};
use std::io::{Read, Write};
use std::sync::mpsc::channel;
use std::sync::Arc;
use test_dir::TestDir;

/// The id of the account of the tests.
pub(super) const ACCOUNT: &str = "Env";

/// How the add-on is run in a case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// On a thread of the test, over the in-process transport (EXT-008).
    InProcess,
    /// The real helper as a child process in the sandbox of the app (EXT-031, EXT-107); Linux only.
    #[cfg(target_os = "linux")]
    Sandbox,
}

type Wire = Endpoint<Box<dyn Read + Send>, Box<dyn Write + Send>>;

/// The add-on, started, with the host's services for one account.
pub(super) struct Rig {
    end: Option<Wire>,
    net: Arc<NetService>,
    child: Option<std::process::Child>,
    next: i64,
    server: String,
    user: String,
    /// every `changes` batch of the add-on, in order
    pub(super) changes: Vec<Changes>,
    _dir: TestDir,
}

/// The folder of the built helper: the one the host looks in for a shipped helper in a development build.
#[cfg(target_os = "linux")]
fn helper_path() -> std::path::PathBuf {
    let exe = std::env::current_exe().expect("the path of the test binary");
    let dir = crate::extension::app::shipped_dir(&exe, true);
    let helper = dir.join(format!("shale-source-{}", shale_addon_caldav::ID));
    let manifest = dir.join(crate::extension::package::installer::shipped_manifest_name(shale_addon_caldav::ID));
    assert!(helper.is_file() && manifest.is_file(), "the helper is not built: no {} and {}. Build it first: cargo build --locked -p shale-addon-caldav", helper.display(), manifest.display());
    helper
}

impl Rig {
    /// The add-on of `mode` with an account for `server` and the login `user` and `password`, after the hello that the calendar's
    /// own calls say (`call_config` with `CALENDAR_NEEDS`, #1454): what Shale does not announce, the suite does not have either.
    pub(super) fn new(mode: Mode, tag: &str, server: &str, user: &str, password: &str) -> Rig {
        let dir = TestDir::new(&format!("addon-caldav-{tag}"));
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let mut launcher: Box<dyn Launcher> = match mode {
            Mode::InProcess => Box::new(InProcessLauncher::new(|mut end| {
                let _ = shale_addon_caldav::server::serve(&mut end);
            })),
            #[cfg(target_os = "linux")]
            Mode::Sandbox => {
                let launcher = crate::extension::launch::ProcessLauncher::new(shale_addon_caldav::ID, helper_path(), data).expect("a launcher for the helper");
                Box::new(launcher.capabilities(shale_source_protocol::Capabilities::default()))
            }
        };
        let link = launcher.launch().unwrap_or_else(|e| panic!("the add-on did not start: {e}"));
        let mut rig = Rig { end: Some(Endpoint::new(link.reader, link.writer)), net: Arc::new(NetService::new()), child: link.process, next: 0, server: server.to_string(), user: user.to_string(), changes: Vec::new(), _dir: dir };
        rig.set_password(password);
        let ours = call_config(shale_addon_caldav::ID, &CALENDAR_NEEDS).hello();
        let theirs: Hello = serde_json::from_value(rig.call(methods::HELLO, serde_json::to_value(&ours).unwrap()).expect("the hello")).unwrap();
        assert_eq!(theirs.extension.as_ref().map(|e| e.id.as_str()), Some(shale_addon_caldav::ID));
        rig
    }

    /// The password of the login, as the host's credential builder gives it to the connection service (EXT-194): the add-on never sees it.
    pub(super) fn set_password(&mut self, password: &str) {
        let account = ConnectAccount { grant: server_grant("CalDAV server", &self.server).expect("a grant for the server"), credentials: Credentials::Basic { user: self.user.clone(), password: password.into() } };
        self.net.add_account(ACCOUNT, NetAccount { connect: account, streams: None });
    }

    /// The account as the host sends it (EXT-104): the login's server and its id, no secret.
    fn record(&self) -> Value {
        json!({"name": ACCOUNT, "url": self.server, "folder": "", "login": "env"})
    }

    /// A request to the add-on, answered with the host's services meanwhile, until its answer comes.
    pub(super) fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.next += 1;
        let id = self.next;
        let end = self.end.as_mut().expect("the add-on is running");
        end.send(&Message::request(id, method, params)).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
        let (tx, rx) = channel::<Message>();
        loop {
            match end.recv() {
                Ok(Some(Message::Response(r))) if r.id == Id::Number(id) => return r.outcome,
                Ok(Some(Message::Request(r))) => {
                    let reply = if NetService::handles(&r.method) {
                        self.net.handle(&r, &tx);
                        rx.recv().map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?
                    } else {
                        Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {}", r.method)))
                    };
                    end.send(&reply).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string()))?;
                }
                Ok(Some(Message::Notification(n))) if n.method == methods::CHANGES => {
                    if let Ok(c) = serde_json::from_value::<Changes>(n.params) {
                        self.changes.push(c);
                    }
                }
                Ok(Some(_)) => {}
                Ok(None) => return Err(RpcError::new(INTERNAL_ERROR, "the add-on closed the connection")),
                Err(e) => return Err(RpcError::new(INTERNAL_ERROR, e.to_string())),
            }
        }
    }

    /// `invoke` of an action of the account, with the answer as the add-on gave it.
    pub(super) fn invoke(&mut self, action: &str, params: Value) -> Result<Value, RpcError> {
        let record = self.record();
        self.call(methods::INVOKE, json!({"account": ACCOUNT, "action": action, "params": params, "record": record}))
    }

    /// The calendars of the account.
    pub(super) fn collections(&mut self) -> Result<Vec<Collection>, RpcError> {
        let v = self.invoke(ACTION_COLLECTIONS, json!({}))?;
        Ok(serde_json::from_value::<CollectionsResult>(v).expect("the protocol's answer").collections)
    }

    /// The check of the account: the lines it shows.
    pub(super) fn check(&mut self) -> Result<Vec<String>, RpcError> {
        let v = self.invoke("check", json!({}))?;
        Ok(v["lines"].as_array().expect("lines").iter().filter_map(|l| l.as_str().map(str::to_string)).collect())
    }

    /// A sync of `collection`; the `changes` it sent are in [`Rig::changes`] after those of earlier calls.
    pub(super) fn sync(&mut self, collection: &str, token: Option<&str>, manual: bool) -> Result<SyncResult, RpcError> {
        let mut params = json!({"account": ACCOUNT, "collection": collection, "record": self.record(), "manual": manual});
        if let Some(t) = token {
            params["token"] = json!(t);
        }
        let v = self.call(methods::SYNC, params)?;
        Ok(serde_json::from_value(v).expect("the protocol's answer"))
    }

    /// The batches a call sent: what `changes` holds from `from` on.
    pub(super) fn since(&self, from: usize) -> &[Changes] {
        &self.changes[from..]
    }

    /// Every item of the batches from `from` on.
    pub(super) fn items_since(&self, from: usize) -> Vec<Item> {
        self.since(from).iter().flat_map(|c| c.upserts.clone()).collect()
    }

    pub(super) fn put(&mut self, p: &PutParams) -> Result<WriteResult, RpcError> {
        let v = self.invoke(ACTION_PUT, serde_json::to_value(p).unwrap())?;
        Ok(serde_json::from_value(v).expect("the protocol's answer"))
    }

    pub(super) fn delete(&mut self, p: &DeleteParams) -> Result<WriteResult, RpcError> {
        let v = self.invoke(ACTION_DELETE, serde_json::to_value(p).unwrap())?;
        Ok(serde_json::from_value(v).expect("the protocol's answer"))
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        // the add-on ends when the host closes the connection; a helper that does not is stopped
        self.end = None;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
