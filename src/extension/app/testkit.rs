//! What the tests of the add-on state and of Settings → Add-ons share: an in-process source that stands in for a helper, launchers
//! that write down what they were asked for, and the installer over a folder of shipped helpers and a data folder with a
//! downloaded add-on (EXT-086).

use super::{AddonsApp, Env, Launchers};
use crate::extension::launch::{InProcessLauncher, Launcher, Link};
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::target::{Arch, Target};
use crate::extension::supervise::Timing;
use crate::update::kind::Os;
use serde_json::{json, Value};
use shale_source_protocol::framing::Message;
use shale_source_protocol::transport::PipeEndpoint;
use shale_source_protocol::{methods, Capabilities, ExtensionInfo, Hello, ProtocolVersion};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use test_dir::TestDir;

pub(crate) const VERSION: &str = "0.9.0";

pub(crate) fn linux() -> Target {
    Target { os: Os::Linux, arch: Arch::X86_64 }
}

pub(crate) fn quick() -> Timing {
    Timing {
        heartbeat: Duration::from_millis(40),
        heartbeat_timeout: Duration::from_millis(250),
        handshake_timeout: Duration::from_secs(30),
        backoff_base: Duration::from_millis(20),
        backoff_max: Duration::from_millis(200),
        crash_window: Duration::from_secs(600),
        max_restarts: 2,
        idle_timeout: Duration::from_secs(600),
        stop_grace: Duration::from_secs(5),
    }
}

pub(crate) fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn strings(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|s| (*s).to_string()).collect()
}

pub(crate) fn waker() -> crate::chat::Waker {
    Arc::new(|| {})
}

pub(crate) fn hello_of(id: &str) -> Hello {
    let mut h = Hello::new(vec![ProtocolVersion::new(1, 0)], &[]);
    h.extension = Some(ExtensionInfo { id: id.into(), version: "1".into(), manifest_hash: String::new() });
    h
}

/// What a fake add-on does besides answering the `hello` and the pings (EXT-091): it sends `on_invoke` when it is invoked, answers
/// `usage` with `usage`, and writes down every `usage/clear` and `tasks/cancel` it gets.
#[derive(Default)]
pub(crate) struct Script {
    pub(crate) on_invoke: Mutex<Vec<Message>>,
    pub(crate) usage: Mutex<Value>,
    pub(crate) seen: Mutex<Vec<(String, Value)>>,
}

impl Script {
    pub(crate) fn seen(&self, method: &str) -> Vec<Value> {
        self.seen.lock().unwrap().iter().filter(|(m, _)| m == method).map(|(_, p)| p.clone()).collect()
    }
}

/// A source that answers the `hello` and the pings, and that dies at once while `broken` is set.
pub(crate) fn source(id: String, broken: Arc<AtomicBool>, script: Arc<Script>, mut end: PipeEndpoint) {
    if broken.load(SeqCst) {
        return;
    }
    loop {
        let r = match end.recv() {
            Ok(Some(Message::Request(r))) => r,
            Ok(None) | Err(_) => return,
            _ => continue,
        };
        let reply = match r.method.as_str() {
            methods::HELLO => Message::ok(r.id, &hello_of(&id)),
            methods::PING => Message::ok(r.id, json!({})),
            methods::INVOKE => {
                for m in script.on_invoke.lock().unwrap().iter() {
                    let _ = end.send(m);
                }
                Message::ok(r.id, json!("done"))
            }
            methods::USAGE => Message::ok(r.id, script.usage.lock().unwrap().clone()),
            methods::USAGE_CLEAR | methods::TASKS_CANCEL => {
                script.seen.lock().unwrap().push((r.method.clone(), r.params.clone()));
                Message::ok(r.id, json!({}))
            }
            _ => Message::err(r.id, shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::METHOD_NOT_FOUND, "no such method")),
        };
        if end.send(&reply).is_err() {
            return;
        }
    }
}

pub(crate) struct Refusing;

impl Launcher for Refusing {
    fn launch(&mut self) -> io::Result<Link> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "the add-on is not started: this system cannot confine it (a test system)"))
    }
}

pub(crate) type Made = Arc<Mutex<Vec<(String, PathBuf, Capabilities)>>>;

/// Launchers that write down what they were asked for and run an in-process source.
pub(crate) struct TestLaunchers {
    made: Made,
    broken: Arc<AtomicBool>,
    script: Arc<Script>,
    refuse: bool,
}

impl Launchers for TestLaunchers {
    fn launcher(&self, id: &str, helper: PathBuf, caps: Capabilities) -> io::Result<Box<dyn Launcher>> {
        self.made.lock().unwrap().push((id.to_string(), helper, caps));
        if self.refuse {
            return Ok(Box::new(Refusing));
        }
        let (id, broken, script) = (id.to_string(), Arc::clone(&self.broken), Arc::clone(&self.script));
        Ok(Box::new(InProcessLauncher::new(move |end| source(id.clone(), Arc::clone(&broken), Arc::clone(&script), end))))
    }
}

pub(crate) struct Fixture {
    pub(crate) app: AddonsApp,
    pub(crate) made: Made,
    pub(crate) broken: Arc<AtomicBool>,
    pub(crate) script: Arc<Script>,
    pub(crate) data: PathBuf,
    pub(crate) dir: TestDir,
}

/// The data folder of a downloaded add-on `paper` 1.2.0 that may use the network, and the folder of the helpers that ship: `zammad`.
pub(crate) fn folders(dir: &TestDir) -> (PathBuf, PathBuf) {
    let (data, shipped) = (dir.join("data"), dir.join("shipped"));
    std::fs::create_dir_all(&shipped).unwrap();
    std::fs::write(shipped.join(linux().helper_name("zammad")), b"#!/bin/sh\n").unwrap();
    let program = data.join("shale").join("addon-programs").join("paper").join("1.2.0");
    std::fs::create_dir_all(&program).unwrap();
    std::fs::write(program.join(linux().helper_name("paper")), b"#!/bin/sh\n").unwrap();
    std::fs::write(program.join("manifest.toml"), "id = \"paper\"\nversion = \"1.2.0\"\ntargets = [\"x86_64-unknown-linux-gnu\"]\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n[capabilities]\nnetwork = true\noauth = true\n").unwrap();
    std::fs::write(data.join("shale").join("addons-state.json"), "{\"index_version\": 3, \"installed\": {\"paper\": \"1.2.0\"}}").unwrap();
    (data, shipped)
}

pub(crate) fn fixture(tag: &str, kind: Kind, timing: Timing, refuse: bool) -> Fixture {
    let dir = TestDir::new(&format!("addons-app-{tag}"));
    let (data, shipped) = folders(&dir);
    let made: Made = Arc::default();
    let broken = Arc::new(AtomicBool::new(false));
    let script = Arc::new(Script { usage: Mutex::new(json!([])), ..Script::default() });
    let launchers = TestLaunchers { made: Arc::clone(&made), broken: Arc::clone(&broken), script: Arc::clone(&script), refuse };
    let installer = installer(kind, crate::extension::package::store::Store::new(data.clone()), linux(), VERSION, shipped);
    let app = AddonsApp::new(Env { installer, launchers: Box::new(launchers), allow_experimental: true, timing, data_root: data.clone(), index_save_every: Duration::ZERO });
    Fixture { app, made, broken, script, data, dir }
}

pub(crate) fn plain(tag: &str) -> Fixture {
    fixture(tag, Kind::InApp, quick(), false)
}
